//! The Fit workspace: tabs over the always-visible parameter grid and Run on the left; the fit plot over the
//! residual plot on the right. The parameter grid edits the project; a fit runs on the project as compiled when
//! Run is pressed, and its result stays tied to that compiled problem (shown as out of date after later edits).

use crate::{num, plots};
use calib_core::{BootResult, Compiled, Effort, FitEvent, FitJob, FitSummary, Issue, Level, ModelInfo, ParamKind, PredCurve, ProfileResult, Project, Quick,
                 RunRecord, Step, Task, Verdict, VerdictKind};
use elegance::{Accent, Button, ButtonSize, Checkbox, SegmentedControl, TabBar};
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

const TABS: [&str; 4] = ["Results", "Uncertainty", "Predict", "Runs"];

pub(crate) struct FitResult {
    pub(crate) compiled: Arc<Compiled>,
    pub(crate) rev: u64,
    pub(crate) summary: FitSummary,
    /// The quick (Fisher) verdicts, correlations and covariance.
    pub(crate) quick: Result<Quick, String>,
    /// Each data set's share of the total error, in percent.
    pub(crate) shares: Vec<(usize, f64)>,
    pub(crate) profiles: Option<ProfileResult>,
    pub(crate) boot: Option<BootResult>,
    pub(crate) seed: u64,
    pub(crate) effort: usize,
}

impl FitResult {
    pub(crate) fn value(&self, id: &str) -> Option<f64> {
        let k = self.compiled.free.iter().position(|f| f.id == id)?;
        Some(self.compiled.free[k].unscale(self.summary.theta[k]))
    }
    /// The best verdict there is, and where it is from: the profile if one was run, else the quick one.
    pub(crate) fn verdict_from(&self, id: &str) -> Option<(Verdict, &'static str)> {
        let k = self.compiled.free.iter().position(|f| f.id == id)?;
        if let Some(p) = self.profiles.as_ref().and_then(|p| p.params.iter().find(|q| q.free_index == k)) { return Some((p.verdict, "profile")); }
        self.quick.as_ref().ok()?.verdicts.get(k).copied().flatten().map(|v| (v, "Fisher"))
    }
}

/// The Predict tab's choices and last result.
#[derive(Default)]
pub(crate) struct PredictState {
    pub(crate) run: usize,
    pub(crate) t_end: f64,
    pub(crate) dose: Option<f64>,
    pub(crate) use_boot: bool,
    pub(crate) result: Option<Result<Vec<PredCurve>, String>>,
}

#[derive(Default)]
pub struct FitWorkspace {
    pub(crate) tab: usize,
    filter: String,
    ticked_first: bool,
    job: Option<(FitJob, Arc<Compiled>)>,
    job_rev: u64,
    job_effort: usize,
    live: Option<(Arc<Compiled>, Vec<f64>)>,
    pub(crate) result: Option<FitResult>,
    pub(crate) dataset: usize,
    pub(crate) message: Option<String>,
    note: Option<String>,
    seed: u64,
    range_edit: Option<String>,
    ranges_open: bool,
    ranges_factor: f64,
    pub(crate) profile_task: Option<Task<ProfileResult>>,
    pub(crate) boot_task: Option<Task<BootResult>>,
    pub(crate) boot_n: usize,
    pub(crate) boot_parametric: bool,
    pub(crate) predict: PredictState,
    pub(crate) show_corr: bool,
    /// Runs ticked for comparison (indices into project.runs).
    pub(crate) runs_sel: Vec<usize>,
    /// An action the command palette asked for, done on the next frame.
    pub(crate) pending: Option<FitAction>,
    /// Why Run could not start, shown under the Run row until the cause is fixed.
    run_hint: Option<RunHint>,
}

/// Why a press of Run could not start a fit.
#[derive(Clone, Debug, PartialEq)]
enum RunHint { NothingTicked, Blocked(String) }

/// What the command palette can ask the Fit workspace to do.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum FitAction { Run, Stop, Suggest, Profiles, Bootstrap, Report, Tab(usize) }

impl FitWorkspace {
    /// Each data set's share of the total error at the last fit (empty before one).
    pub fn shares(&self) -> Vec<(usize, f64)> { self.result.as_ref().map_or(vec![], |r| r.shares.clone()) }

    fn running(&self) -> bool { self.job.as_ref().is_some_and(|j| j.0.is_running()) }

    /// Start a fit of the compiled project (Run, or the command palette).
    pub(crate) fn start_run(&mut self, ctx: &egui::Context, project: &Project, compiled: &Option<Result<Arc<Compiled>, String>>, rev: u64) {
        if self.running() { return; }
        if !project.params.iter().any(|p| p.estimate) { self.run_hint = Some(RunHint::NothingTicked); return; }
        if let Some(p) = project.params.iter().find(|p| p.estimate && !p.range_ok()) {
            self.run_hint = Some(RunHint::Blocked(format!("{} is ticked but has no usable range. Click its range in the grid to set one.", p.shown())));
            return;
        }
        let c = match compiled {
            Some(Ok(c)) => c,
            Some(Err(e)) => { self.run_hint = Some(RunHint::Blocked(format!("The problem cannot be built: {e}"))); return; }
            None => { self.run_hint = Some(RunHint::Blocked("Something in Setup still needs fixing (the red items).".into())); return; }
        };
        self.run_hint = None;
        self.seed += 1;
        self.message = None;
        let wake = ctx.clone();
        let effort = Effort::ALL[project.effort.min(2)];
        self.job = Some((FitJob::spawn(c.problem.clone(), c.start_theta(), effort, self.seed, move || wake.request_repaint()), c.clone()));
        (self.job_rev, self.job_effort) = (rev, project.effort);
        (self.profile_task, self.boot_task) = (None, None);
    }

    /// Do what the command palette asked. Returns true if the project changed.
    fn act(&mut self, a: FitAction, ctx: &egui::Context, project: &mut Project, info: &ModelInfo, compiled: &Option<Result<Arc<Compiled>, String>>, rev: u64) -> bool {
        match a {
            FitAction::Run => self.start_run(ctx, project, compiled, rev),
            FitAction::Stop => { if let Some((j, _)) = &self.job { j.cancel(); } }
            FitAction::Suggest => return self.suggest(project, info),
            FitAction::Profiles => { self.tab = 1; self.start_profiles(ctx); }
            FitAction::Bootstrap => { self.tab = 1; self.start_bootstrap(ctx); }
            FitAction::Report => self.save_report(project),
            FitAction::Tab(t) => self.tab = t,
        }
        false
    }

    /// Collect what the fit, profile and bootstrap threads finished. Returns true if the project changed (a run
    /// was recorded).
    fn poll(&mut self, ctx: &egui::Context, project: &mut Project) -> bool {
        let mut changed = false;
        if let Some((job, c)) = &mut self.job {
            let events = job.poll();
            if job.is_running() { ctx.request_repaint_after(Duration::from_millis(100)); }
            let c = c.clone();
            for e in events {
                match e {
                    FitEvent::Improved { theta, .. } => self.live = Some((c.clone(), theta)),
                    FitEvent::Finished(s) => {
                        let quick = c.quick(&s.theta);
                        let shares = c.error_share(&s.theta).unwrap_or_default();
                        project.runs.push(RunRecord {
                            when: calib_core::project::now_utc(), effort: Effort::ALL[self.job_effort.min(2)].label().into(), seed: self.seed,
                            objective: s.nllh, found_by: format!("{} of {} starts", s.n_at_best, s.objectives.len()),
                            values: c.free.iter().enumerate().map(|(k, f)| (f.id.clone(), f.label.clone(), f.unscale(s.theta[k]))).collect(),
                        });
                        changed = true;
                        self.result = Some(FitResult { compiled: c.clone(), rev: self.job_rev, summary: s, quick, shares, profiles: None, boot: None,
                                                       seed: self.seed, effort: self.job_effort });
                        self.predict.result = None;
                        self.live = None;
                    }
                    FitEvent::Failed(m) => { self.message = Some(m); self.live = None; }
                }
            }
        }
        if let Some(t) = &mut self.profile_task {
            if t.is_running() { ctx.request_repaint_after(Duration::from_millis(150)); }
            match t.take() {
                Some(Ok(p)) => { if let Some(r) = &mut self.result { r.profiles = Some(p); } }
                Some(Err(e)) => self.message = Some(format!("Profiles: {e}")),
                None => {}
            }
        }
        if let Some(t) = &mut self.boot_task {
            if t.is_running() { ctx.request_repaint_after(Duration::from_millis(150)); }
            match t.take() {
                Some(Ok(b)) => { if let Some(r) = &mut self.result { r.boot = Some(b); } }
                Some(Err(e)) => self.message = Some(format!("Bootstrap: {e}")),
                None => {}
            }
        }
        changed
    }

    /// Returns true if the project changed.
    pub fn show(&mut self, ui: &mut egui::Ui, project: &mut Project, info: &ModelInfo, compiled: Option<Result<Arc<Compiled>, String>>,
                rev: u64, issues: &[Issue]) -> bool {
        let mut changed = self.poll(ui.ctx(), project);
        if let Some(a) = self.pending.take() { changed |= self.act(a, &ui.ctx().clone(), project, info, &compiled, rev); }
        if self.ranges_factor == 0.0 { self.ranges_factor = 100.0; }
        if self.boot_n == 0 { (self.boot_n, self.boot_parametric) = (200, true); }
        egui::Panel::left("calib_left").resizable(true).default_size(520.0).min_size(420.0).show(ui, |ui| {
            egui::Panel::bottom("calib_params").resizable(true).default_size(460.0).min_size(430.0).show(ui, |ui| {
                changed = self.parameters(ui, project, info, compiled.clone(), rev, issues);
            });
            egui::CentralPanel::default().show(ui, |ui| { changed |= self.tabs(ui, project, rev); });
        });
        egui::CentralPanel::default().show(ui, |ui| self.plots(ui, project, compiled));
        changed |= self.windows(ui.ctx(), project);
        changed
    }

    fn tabs(&mut self, ui: &mut egui::Ui, project: &mut Project, rev: u64) -> bool {
        ui.add(TabBar::new(&mut self.tab, TABS));
        ui.add_space(8.0);
        let mut changed = false;
        egui::ScrollArea::vertical().id_salt("calib_tab_scroll").show(ui, |ui| match self.tab {
            0 => self.results(ui, project, rev),
            1 => self.uncertainty(ui, project),
            2 => self.predict_tab(ui, project),
            _ => { changed = self.runs_tab(ui, project); }
        });
        changed
    }

    fn results(&mut self, ui: &mut egui::Ui, project: &Project, rev: u64) {
        if let Some(m) = &self.message { ui.colored_label(ui.visuals().warn_fg_color, m); ui.add_space(6.0); }
        if self.running() { ui.label("Fitting. The plot shows the best fit found so far."); return; }
        let Some(r) = &self.result else {
            ui.label("Tick the parameters to estimate (or press Suggest), then press Run.");
            ui.weak("The plot shows the model at the start values. Change a start value and the plot follows.");
            return;
        };
        if r.rev != rev { ui.colored_label(ui.visuals().warn_fg_color, "The setup or the parameters changed since this fit. Run again to update it."); ui.add_space(4.0); }
        let s = &r.summary;
        let found = format!("The best fit was found by {} of {} starts", s.n_at_best, s.objectives.len());
        if s.n_at_best >= 3 || s.n_at_best * 5 >= s.objectives.len() { ui.label(found); }
        else { ui.colored_label(ui.visuals().warn_fg_color, format!("{found}. Try a more thorough fit.")); }
        if s.stopped { ui.weak(format!("Stopped after {} of {} starts.", s.objectives.len(), s.n_starts)); }
        ui.add_space(6.0);
        if let Err(e) = &r.quick { ui.colored_label(ui.visuals().warn_fg_color, format!("No quick verdicts: {e}")); }
        egui::Grid::new("calib_result_grid").striped(true).num_columns(3).spacing([16.0, 4.0]).show(ui, |ui| {
            ui.strong("Parameter"); ui.strong("Estimate (95% interval)"); ui.strong("Verdict"); ui.end_row();
            for f in &r.compiled.free {
                ui.label(&f.label);
                let v = r.value(&f.id).unwrap_or(f64::NAN);
                match r.verdict_from(&f.id) {
                    Some((vd, from)) => {
                        ui.label(format!("{} ({} to {})", num(v), num(vd.lower), num(vd.upper)));
                        verdict_label(ui, vd.kind).on_hover_text(format!("From the {from}"));
                    }
                    None => { ui.label(num(v)); ui.weak(if f.kind == ParamKind::Noise { "noise level" } else { "-" }); }
                }
                ui.end_row();
            }
        });
        ui.add_space(6.0);
        let n = r.compiled.def.measurements.len() as f64;
        let k = r.compiled.free.len() as f64;
        let aic = 2.0 * k + 2.0 * s.nllh;
        ui.weak(format!("-log L {}   AIC {}   BIC {}   {} measurements   {:.1} s", num(s.nllh), num(aic), num(k * n.ln() + 2.0 * s.nllh), n, s.elapsed.as_secs_f64()));
        if r.shares.len() > 1 {
            ui.add_space(4.0);
            ui.weak("Share of the total error per data set:");
            for (i, pct) in &r.shares {
                let name = project.datasets.get(*i).map_or("?", |d| d.name.as_str());
                let t = format!("  {name}: {pct:.0}%");
                if *pct > 80.0 { ui.colored_label(ui.visuals().warn_fg_color, format!("{t} (dominates the fit)")); } else { ui.weak(t); }
            }
        }
        self.correlation(ui);
        if ui.add(Button::new("Save report...").size(ButtonSize::Small).outline()).on_hover_text("A one-page HTML report of this fit").clicked() {
            self.save_report(project);
        }
        let Some(r) = &self.result else { return };
        let s = &r.summary;
        ui.add_space(8.0);
        ui.weak("Final objective of each start, best first");
        let h = (ui.clip_rect().bottom() - ui.cursor().top() - 8.0).clamp(90.0, 160.0);
        plots::waterfall(ui, h, &s.objectives);
    }

    fn parameters(&mut self, ui: &mut egui::Ui, project: &mut Project, info: &ModelInfo, compiled: Option<Result<Arc<Compiled>, String>>,
                  rev: u64, issues: &[Issue]) -> bool {
        let running = self.running();
        let mut changed = false;
        ui.add_space(6.0);
        ui.heading("Parameters");
        ui.horizontal_wrapped(|ui| {
            let small = |t: &str| Button::new(t).size(ButtonSize::Small).outline();
            if ui.add(small("Suggest").enabled(!running)).on_hover_text("Tick the parameters the data can inform").clicked() {
                changed |= self.suggest(project, info);
            }
            if ui.add(small("Select all").enabled(!running)).clicked() {
                for p in &mut project.params { if p.range_ok() { p.estimate = true; } }
                changed = true;
            }
            if ui.add(small("Select none").enabled(!running)).clicked() { for p in &mut project.params { p.estimate = false; } changed = true; }
            if ui.add(small("Reset to model").enabled(!running)).clicked() {
                for p in &mut project.params { if let Some(v) = info.param_value(&p.id) { p.start = v; } }
                changed = true;
            }
            let fitted = self.result.as_ref();
            if ui.add(small("Use fitted as new start").enabled(!running && fitted.is_some())).clicked() {
                if let Some(r) = fitted { for p in &mut project.params { if let Some(v) = r.value(&p.id) { p.start = v; } } }
                changed = true;
            }
            if ui.add(small("Set ranges...").enabled(!running)).clicked() { self.ranges_open = true; }
        });
        if let Some(n) = &self.note { ui.weak(n); }
        ui.horizontal(|ui| {
            ui.add(egui::TextEdit::singleline(&mut self.filter).hint_text("filter").desired_width(140.0));
            ui.add(Checkbox::new(&mut self.ticked_first, "Ticked first"));
        });
        ui.add_space(4.0);
        egui::Panel::bottom("calib_run_row").show(ui, |ui| self.run_row(ui, project, compiled, rev, issues));
        egui::CentralPanel::default().show(ui, |ui| { changed |= self.param_grid(ui, project, running); });
        changed
    }

    pub(crate) fn suggest(&mut self, project: &mut Project, info: &ModelInfo) -> bool {
        match calib_core::suggest(project, info) {
            Err(e) => { self.note = Some(format!("Suggest failed: {e}")); false }
            Ok(s) => {
                let max = s.first().map_or(0.0, |x| x.1);
                let pick = |score: f64| score >= 1.0 && score >= 0.01 * max;
                let mut yes = vec![];
                let mut no = vec![];
                for (id, score) in &s {
                    let Some(p) = project.params.iter_mut().find(|p| &p.id == id) else { continue };
                    if pick(*score) {
                        p.estimate = true;
                        if !p.range_ok() && p.start > 0.0 { (p.lower, p.upper, p.log) = (p.start / 100.0, p.start * 100.0, true); }
                        yes.push(format!("{} ({})", p.shown(), if *score > 10.0 { "strong effect" } else { "clear effect" }));
                    } else {
                        no.push(p.shown().to_string());
                    }
                }
                self.note = Some(match (yes.is_empty(), no.is_empty()) {
                    (true, _) => "No parameter has a clear effect on the data at the start values.".into(),
                    (false, true) => format!("Ticked: {}.", yes.join(", ")),
                    (false, false) => format!("Ticked: {}. Little effect on the data: {}.", yes.join(", "), no.join(", ")),
                });
                true
            }
        }
    }

    fn param_grid(&mut self, ui: &mut egui::Ui, project: &mut Project, running: bool) -> bool {
        let mut changed = false;
        let mut order: Vec<usize> = (0..project.params.len()).filter(|&i| project.params[i].id.contains(self.filter.trim())).collect();
        if self.ticked_first { order.sort_by_key(|&i| !project.params[i].estimate); }
        let result = self.result.as_ref();
        egui::ScrollArea::both().id_salt("calib_param_scroll").auto_shrink([false, false]).show(ui, |ui| {
            egui::Grid::new("calib_param_grid").striped(true).num_columns(6).spacing([10.0, 6.0]).show(ui, |ui| {
                let point = self.run_hint == Some(RunHint::NothingTicked);
                if point { ui.colored_label(ui.visuals().warn_fg_color, egui::RichText::new("Est").strong()).on_hover_text("Tick the parameters to estimate"); }
                else { ui.strong("Est"); }
                for h in ["Parameter", "Start", "Range", "Fitted", "Verdict"] { ui.strong(h); }
                ui.end_row();
                for &i in &order {
                    let p = &mut project.params[i];
                    changed |= ui.add_enabled(!running, Checkbox::new(&mut p.estimate, "").hide_label()).changed();
                    let full = p.shown().to_string();
                    ui.allocate_ui(egui::vec2(150.0, 18.0), |ui| { ui.add(egui::Label::new(&full).truncate()).on_hover_text(&full); });
                    let speed = (p.start.abs() * 0.01).max(1e-6);
                    let range = p.range_ok().then(|| p.lower..=p.upper);
                    let mut dv = egui::DragValue::new(&mut p.start).speed(speed);
                    if let Some(r) = range { dv = dv.range(r); }
                    changed |= ui.add_enabled(!running, dv).changed();
                    let (text, bad) = if p.range_ok() { (format!("{} - {}{}", num(p.lower), num(p.upper), if p.log { " log" } else { "" }), false) }
                        else { ("set a range".to_string(), p.estimate) };
                    let rt = if bad { egui::RichText::new(text).color(ui.visuals().error_fg_color) } else { egui::RichText::new(text) };
                    if ui.add_enabled(!running, egui::Button::new(rt).frame(false)).on_hover_text("Click to edit the range").clicked() {
                        self.range_edit = Some(p.id.clone());
                    }
                    match result.and_then(|r| r.value(&p.id)) {
                        Some(v) => { ui.label(num(v)); }
                        None => { ui.weak("-"); }
                    }
                    match result.and_then(|r| r.verdict_from(&p.id)) { Some((v, from)) => { verdict_label(ui, v.kind).on_hover_text(format!("From the {from}")); } None => { ui.weak("-"); } }
                    ui.end_row();
                }
                // generated noise levels: estimated whenever errors are estimated
                if let Some(r) = result {
                    for f in r.compiled.free.iter().filter(|f| f.kind == ParamKind::Noise) {
                        let mut on = true;
                        ui.add_enabled(false, Checkbox::new(&mut on, "").hide_label()).on_disabled_hover_text("Estimated because the data have no error column");
                        ui.label(&f.label);
                        ui.weak("auto");
                        ui.weak(format!("{} - {} log", num(f.lower), num(f.upper)));
                        ui.label(r.value(&f.id).map_or("-".into(), num));
                        ui.weak("noise");
                        ui.end_row();
                    }
                }
            });
        });
        changed
    }

    fn run_row(&mut self, ui: &mut egui::Ui, project: &mut Project, compiled: Option<Result<Arc<Compiled>, String>>, rev: u64, issues: &[Issue]) {
        let running = self.running();
        let blocking: Vec<&Issue> = issues.iter().filter(|i| i.step == Step::Fit && i.level == Level::Error).collect();
        for i in &blocking { ui.colored_label(ui.visuals().error_fg_color, &i.text); }
        let ticked = project.params.iter().any(|p| p.estimate);
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            let labels: Vec<&str> = Effort::ALL.iter().map(|e| e.label()).collect();
            ui.add_enabled_ui(!running, |ui| ui.add(SegmentedControl::new(&mut project.effort, labels)));
            ui.add_space(8.0);
            if running {
                let stop = ui.add(Button::new("Stop").accent(Accent::Red).min_width(72.0));
                if stop.clicked() && !stop.double_clicked() { if let Some((j, _)) = &self.job { j.cancel(); } }
            } else {
                // always clickable: if a fit cannot start, a press says why (a disabled button says nothing)
                if ui.add(Button::new("Run").accent(Accent::Blue).min_width(72.0)).clicked() {
                    self.start_run(ui.ctx(), project, &compiled, rev);
                }
            }
        });
        if let Some(Err(e)) = &compiled { ui.colored_label(ui.visuals().error_fg_color, e); }
        // the reason a press of Run did nothing, until it is fixed
        if self.run_hint == Some(RunHint::NothingTicked) && ticked { self.run_hint = None; }
        if let Some(h) = self.run_hint.clone() {
            ui.add_space(6.0);
            let warn = ui.visuals().warn_fg_color;
            egui::Frame::NONE.fill(warn.gamma_multiply(0.15)).stroke(egui::Stroke::new(1.0, warn)).corner_radius(6.0)
                .inner_margin(egui::Margin::same(8)).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    match h {
                        RunHint::NothingTicked => {
                            ui.colored_label(warn, egui::RichText::new("Choose what to estimate first.").strong());
                            ui.label("Tick one or more parameters in the Est column above, or let the program pick the ones your data can inform.");
                            ui.horizontal(|ui| {
                                if ui.add(Button::new("Suggest for me").accent(Accent::Blue).size(ButtonSize::Small)).clicked() { self.pending = Some(FitAction::Suggest); }
                                if ui.add(Button::new("Dismiss").size(ButtonSize::Small).outline()).clicked() { self.run_hint = None; }
                            });
                        }
                        RunHint::Blocked(why) => {
                            ui.colored_label(warn, egui::RichText::new("The fit cannot start yet.").strong());
                            ui.label(why);
                            if ui.add(Button::new("Dismiss").size(ButtonSize::Small).outline()).clicked() { self.run_hint = None; }
                        }
                    }
                });
        }
        ui.add_space(4.0);
        match &self.job {
            Some((j, _)) => {
                let p = &j.progress;
                let (done, total) = (p.starts_done.load(Ordering::Relaxed), p.starts_total.load(Ordering::Relaxed));
                let t = j.elapsed().as_secs();
                let state = if j.is_running() { if j.is_cancelled() { "Stopping" } else { "Start" } } else { "Done:" };
                ui.weak(format!("{state} {done} of {total} - best {} - {}:{:02} - {} evaluations", num(p.best()), t / 60, t % 60, p.evaluations.load(Ordering::Relaxed)));
            }
            None => { ui.weak(format!("Ready. {} starts.", Effort::ALL[project.effort.min(2)].starts())); }
        }
        ui.add_space(4.0);
    }

    fn plots(&mut self, ui: &mut egui::Ui, project: &Project, compiled: Option<Result<Arc<Compiled>, String>>) {
        if self.tab == 2 && self.prediction_plot(ui) { return; }
        // what to draw: the best so far while running, else the last fit, else the start values
        let (c, theta, what) = if let Some((c, th)) = &self.live { (c.clone(), th.clone(), "best fit so far") }
            else if let Some(r) = &self.result { (r.compiled.clone(), r.summary.theta.clone(), "best fit") }
            else if let Some(Ok(c)) = &compiled { (c.clone(), c.start_theta(), "start values") }
            else { ui.weak("Nothing to plot yet."); return; };
        let sets: Vec<(usize, String)> = project.enabled().map(|(i, d)| (i, d.name.clone())).collect();
        if !sets.iter().any(|s| s.0 == self.dataset) { self.dataset = sets.first().map_or(0, |s| s.0); }
        ui.horizontal(|ui| {
            ui.strong("Fit");
            ui.weak(format!("showing {what}"));
            if sets.len() > 1 {
                ui.add_space(12.0);
                let cur = sets.iter().find(|s| s.0 == self.dataset).map_or("", |s| s.1.as_str()).to_string();
                egui::ComboBox::from_id_salt("calib_plot_set").selected_text(cur).show_ui(ui, |ui| {
                    for (i, n) in &sets { ui.selectable_value(&mut self.dataset, *i, n); }
                });
            }
        });
        match plots::dataset_plots(&c, self.dataset, &theta) {
            Ok((ps, rs, x)) => {
                let h = ui.available_height();
                plots::fit_plot(ui, "calib_fit_plot", (h * 0.64).max(160.0), &ps, &x, "concentration");
                ui.add_space(6.0);
                ui.strong("Residuals");
                let h = ui.available_height();
                plots::residual_plot(ui, "calib_residual_plot", h.max(100.0), &rs, &x);
            }
            Err(e) => { ui.colored_label(ui.visuals().error_fg_color, format!("Simulation failed: {e}")); }
        }
    }

    /// The range editor of one parameter and the Set ranges dialog.
    fn windows(&mut self, ctx: &egui::Context, project: &mut Project) -> bool {
        let mut changed = false;
        if let Some(id) = self.range_edit.clone() {
            let mut open = true;
            egui::Window::new(format!("Range of {id}")).open(&mut open).collapsible(false).resizable(false).show(ctx, |ui| {
                if let Some(p) = project.params.iter_mut().find(|p| p.id == id) {
                    egui::Grid::new("calib_range_edit").show(ui, |ui| {
                        ui.label("Lower");
                        let (sl, su) = ((p.lower.abs() * 0.01).max(1e-9), (p.upper.abs() * 0.01).max(1e-9));
                        changed |= ui.add(egui::DragValue::new(&mut p.lower).speed(sl)).changed();
                        ui.end_row();
                        ui.label("Upper");
                        changed |= ui.add(egui::DragValue::new(&mut p.upper).speed(su)).changed();
                        ui.end_row();
                    });
                    changed |= ui.add(Checkbox::new(&mut p.log, "Search on a log scale (needs lower > 0)")).changed();
                    if !p.range_ok() { ui.colored_label(ui.visuals().error_fg_color, "Lower must be below upper (and above 0 on a log scale)."); }
                }
            });
            if !open { self.range_edit = None; }
        }
        if self.ranges_open {
            let mut open = true;
            egui::Window::new("Set ranges").open(&mut open).collapsible(false).resizable(false).show(ctx, |ui| {
                ui.label("For every ticked parameter with a start value above 0:");
                ui.horizontal(|ui| {
                    ui.label("range = start /");
                    ui.add(egui::DragValue::new(&mut self.ranges_factor).range(1.5..=1e6).speed(1.0));
                    ui.label("to start x the same, on a log scale");
                });
                if ui.add(Button::new("Apply")).clicked() {
                    let f = self.ranges_factor;
                    for p in project.params.iter_mut().filter(|p| p.estimate && p.start > 0.0) { (p.lower, p.upper, p.log) = (p.start / f, p.start * f, true); }
                    changed = true;
                    self.ranges_open = false;
                }
            });
            self.ranges_open &= open;
        }
        changed
    }
}

pub(crate) fn verdict_label(ui: &mut egui::Ui, k: VerdictKind) -> egui::Response {
    let c = match k {
        VerdictKind::Well => egui::Color32::from_rgb(0x3f, 0xb9, 0x50),
        VerdictKind::Poor | VerdictKind::LowerOnly | VerdictKind::UpperOnly => ui.visuals().warn_fg_color,
        VerdictKind::NotDetermined => ui.visuals().error_fg_color,
    };
    ui.colored_label(c, k.label())
}
