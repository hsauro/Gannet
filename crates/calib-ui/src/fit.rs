//! The Fit workspace: tabs over the always-visible parameter grid and Run on the left; the fit plot over the
//! residual plot on the right. The parameter grid edits the project; a fit runs on the project as compiled when
//! Run is pressed, and its result stays tied to that compiled problem (shown as out of date after later edits).

use crate::lower_plot::{self, LowerAction, View};
use crate::{num, plots};
use calib_core::{BootResult, Compiled, FitEvent, FitJob, FitSummary, Issue, Level, ModelInfo, ParamKind, PredCurve, ProfileResult, Project, Quick,
                 RunRecord, Step, Task, Verdict, VerdictKind};
use elegance::{Accent, Button, ButtonSize, Checkbox, TabBar};
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

const TABS: [&str; 6] = ["Results", "Statistics", "Estimates", "Uncertainty", "Predict", "Runs"];
/// Tab indices the code jumps to.
pub(crate) const TAB_UNCERTAINTY: usize = 3;
pub(crate) const TAB_PREDICT: usize = 4;

pub(crate) struct FitResult {
    pub(crate) compiled: Arc<Compiled>,
    pub(crate) rev: u64,
    pub(crate) summary: FitSummary,
    /// The quick (Fisher) verdicts, correlations and covariance.
    pub(crate) quick: Result<Quick, String>,
    /// Each data set's share of the total error, in percent.
    pub(crate) shares: Vec<(usize, f64)>,
    /// Goodness of fit (sums of squares, RMSE, R-squared) overall and per measured quantity.
    pub(crate) stats: Result<calib_core::FitStats, String>,
    pub(crate) profiles: Option<ProfileResult>,
    pub(crate) boot: Option<BootResult>,
    pub(crate) seed: u64,
    /// How it ran ("5 starts, Levenberg-Marquardt").
    pub(crate) how: String,
    /// Worker threads it used (profiles and the bootstrap use the same).
    pub(crate) threads: usize,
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

/// Where the confidence band around the fitted curves comes from (Off: no band).
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum BandFrom { #[default] Off, Fisher, Bootstrap }

/// What a computed band belongs to: the data set, its source, the fit (its theta) and the bootstrap (its size).
#[derive(Clone, PartialEq)]
struct BandKey { dataset: usize, from: BandFrom, noise: bool, theta: Vec<u64>, boot: usize }

/// Curves with their bands, or why there is no band.
type BandResult = Result<Vec<(String, String, Vec<[f64; 4]>)>, String>;

#[derive(Default)]
pub struct FitWorkspace {
    pub(crate) tab: usize,
    filter: String,
    ticked_first: bool,
    job: Option<(FitJob, Arc<Compiled>)>,
    job_rev: u64,
    job_how: String,
    job_threads: usize,
    /// The Fit settings dialog is open, below its button.
    settings_open: bool,
    settings_pos: Option<egui::Pos2>,
    live: Option<(Arc<Compiled>, Vec<f64>)>,
    pub(crate) result: Option<FitResult>,
    pub(crate) dataset: usize,
    pub(crate) message: Option<String>,
    note: Option<String>,
    seed: u64,
    /// Where the Set ranges dialog opens (below its button).
    ranges_pos: Option<egui::Pos2>,
    ranges_open: bool,
    /// The prior window: which parameter (its id) and where it opens (beside the row).
    prior_edit: Option<(String, egui::Pos2)>,
    ranges_factor: f64,
    pub(crate) profile_task: Option<Task<ProfileResult>>,
    pub(crate) boot_task: Option<Task<BootResult>>,
    pub(crate) boot_n: usize,
    pub(crate) boot_kind: calib_core::BootKind,
    /// local fits per bootstrap replicate (0 before first use: 1)
    pub(crate) boot_starts: usize,
    pub(crate) predict: PredictState,
    /// Runs ticked for comparison (indices into project.runs).
    pub(crate) runs_sel: Vec<usize>,
    /// An action the command palette asked for, done on the next frame.
    pub(crate) pending: Option<FitAction>,
    /// Why Run could not start, shown under the Run row until the cause is fixed.
    run_hint: Option<RunHint>,
    /// Run once the project has been recompiled (Run pressed with nothing ticked, then "Suggest and run").
    run_queued: bool,
    /// Run although only measurement parameters (scale factors, backgrounds, errors) are ticked.
    run_anyway: bool,
    /// Set by an offer of a guide; the screens start it.
    pub(crate) start_guide: Option<crate::guide::GuideKind>,
    /// A guide is being followed, the guides are turned off, or the project has alternatives already: the offer of
    /// the guide is not shown.
    pub(crate) no_guide_offer: bool,
    /// Setup's warnings, repeated on the Results tab: a user who goes straight from the data to Fit sees them too.
    setup_warnings: Vec<String>,
    /// The plot under the fit plot: residuals, profiles or bootstrap, and its options.
    pub(crate) lower: crate::lower_plot::LowerState,
    /// The 95% confidence band around the fitted curves, and where it comes from.
    pub(crate) band: BandFrom,
    /// Widen the band by the measurement noise: a prediction interval (where new data would fall).
    pub(crate) band_noise: bool,
    /// The band last computed, for what: recomputed only when the fit, the data set or the source changes.
    band_cache: Option<(BandKey, BandResult)>,
    /// The widest band on the fit plot last frame: to say when it is too thin to see beside the curve's line.
    band_width: Option<plots::BandWidth>,
}

/// Why a press of Run could not start a fit.
#[derive(Clone, Debug, PartialEq)]
enum RunHint { NothingTicked, Blocked(String) }

/// What the command palette can ask the Fit workspace to do.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum FitAction { Run, Stop, Suggest, SuggestAndRun, Profiles, Bootstrap, Report, Settings, Tab(usize) }

impl FitWorkspace {
    /// Each data set's share of the total error at the last fit (empty before one).
    pub fn shares(&self) -> Vec<(usize, f64)> { self.result.as_ref().map_or(vec![], |r| r.shares.clone()) }

    fn running(&self) -> bool { self.job.as_ref().is_some_and(|j| j.0.is_running()) }

    /// Start a fit of the compiled project (Run, or the command palette).
    pub(crate) fn start_run(&mut self, ctx: &egui::Context, project: &Project, compiled: &Option<Result<Arc<Compiled>, String>>, rev: u64) {
        if self.running() { return; }
        // only scale factors, backgrounds or error parameters ticked: the model itself would not be fitted
        let model_ticked = project.params.iter().any(|p| p.estimate && !p.nuisance());
        if !model_ticked && !std::mem::take(&mut self.run_anyway) { self.run_hint = Some(RunHint::NothingTicked); return; }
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
        let cfg = project.fit.config(self.seed);
        self.job = Some((FitJob::spawn(c.problem.clone(), c.start_theta(), cfg, move || wake.request_repaint()), c.clone()));
        (self.job_rev, self.job_how, self.job_threads) = (rev, project.fit.summary(), cfg.threads);
        self.seed = cfg.seed;
        (self.profile_task, self.boot_task) = (None, None);
    }

    /// Do what the command palette asked. Returns true if the project changed.
    fn act(&mut self, a: FitAction, ctx: &egui::Context, project: &mut Project, info: &ModelInfo, compiled: &Option<Result<Arc<Compiled>, String>>, rev: u64) -> bool {
        match a {
            FitAction::Run => self.start_run(ctx, project, compiled, rev),
            FitAction::Stop => { if let Some((j, _)) = &self.job { j.cancel(); } }
            FitAction::Suggest => return self.suggest(project, info),
            FitAction::SuggestAndRun => { self.run_hint = None; self.run_queued = true; return self.suggest(project, info); }
            FitAction::Profiles => { self.tab = TAB_UNCERTAINTY; self.start_profiles(ctx); }
            FitAction::Bootstrap => { self.tab = TAB_UNCERTAINTY; self.start_bootstrap(ctx); }
            FitAction::Report => self.save_report(project),
            FitAction::Settings => { self.settings_open = true; self.settings_pos = None; }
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
                        let stats = c.fit_stats(&s.theta);
                        project.runs.push(RunRecord {
                            when: calib_core::project::now_utc(), effort: self.job_how.clone(), seed: self.seed,
                            objective: s.nllh, found_by: format!("{} of {} starts", s.n_at_best, s.objectives.len()),
                            values: c.free.iter().enumerate().map(|(k, f)| (f.id.clone(), f.label.clone(), f.unscale(s.theta[k]))).collect(),
                        });
                        changed = true;
                        // recording the run is a project change (one revision up), but not a change to the problem: the
                        // result belongs to the revision after it, so it does not show as out of date
                        self.result = Some(FitResult { compiled: c.clone(), rev: self.job_rev + 1, summary: s, quick, shares, stats, profiles: None, boot: None,
                                                       seed: self.seed, how: self.job_how.clone(), threads: self.job_threads });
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
                // show the new profiles once; after that the plot stays where the user puts it
                Some(Ok(p)) => { if let Some(r) = &mut self.result { r.profiles = Some(p); self.lower.view = crate::lower_plot::View::Profiles; } }
                Some(Err(e)) => self.message = Some(format!("Profiles: {e}")),
                None => {}
            }
        }
        if let Some(t) = &mut self.boot_task {
            if t.is_running() { ctx.request_repaint_after(Duration::from_millis(150)); }
            match t.take() {
                Some(Ok(b)) => { if let Some(r) = &mut self.result { r.boot = Some(b); self.lower.view = crate::lower_plot::View::Bootstrap; } }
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
        self.setup_warnings = issues.iter().filter(|i| i.level == calib_core::Level::Warning).map(|i| i.text.clone()).collect();
        // a run asked for together with Suggest starts the frame after, on the recompiled project
        if self.pending.is_none() && std::mem::take(&mut self.run_queued) { self.pending = Some(FitAction::Run); }
        if let Some(a) = self.pending.take() { changed |= self.act(a, &ui.ctx().clone(), project, info, &compiled, rev); }
        if self.ranges_factor == 0.0 { self.ranges_factor = 100.0; }
        if self.boot_n == 0 { self.boot_n = 200; }
        if self.boot_starts == 0 { self.boot_starts = 1; }
        egui::Panel::left("calib_left").resizable(true).default_size(780.0).min_size(460.0).show(ui, |ui| {
            // before the first fit the Results tab holds two lines, so the grid takes most of the height; after it,
            // the results need the room (each state keeps its own size when the user drags the divider)
            let (id, size) = if self.result.is_none() { ("calib_params_fresh", ui.available_height() * 0.72) } else { ("calib_params", (ui.available_height() * 0.45).max(330.0)) };
            egui::Panel::bottom(id).resizable(true).default_size(size).min_size(330.0).show(ui, |ui| {
                changed |= self.parameters(ui, project, info, compiled.clone(), rev, issues);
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
            1 => self.statistics_tab(ui, project),
            2 => self.estimates_tab(ui),
            TAB_UNCERTAINTY => self.uncertainty(ui, project),
            TAB_PREDICT => self.predict_tab(ui, project),
            _ => { changed = self.runs_tab(ui, project); }
        });
        changed
    }

    fn results(&mut self, ui: &mut egui::Ui, project: &Project, rev: u64) {
        if !self.setup_warnings.is_empty() {
            let warn = ui.visuals().warn_fg_color;
            ui.colored_label(warn, egui::RichText::new("Check in Setup:").strong());
            for w in &self.setup_warnings { ui.colored_label(warn, format!("- {w}")); }
            ui.add_space(6.0);
        }
        if let Some(m) = &self.message { ui.colored_label(ui.visuals().warn_fg_color, m); ui.add_space(6.0); }
        // what Suggest did, here rather than over the grid, which needs the height for its rows
        if let Some(n) = &self.note { ui.label(egui::RichText::new(format!("Suggest: {n}")).weak()); ui.add_space(6.0); }
        if self.running() { ui.label("Fitting. The plot shows the best fit found so far."); return; }
        let Some(r) = &self.result else {
            ui.label("Tick the parameters to estimate (or press Suggest), then press Run.");
            ui.weak("The plot shows the model at the initial guesses. Change an initial guess and the plot follows.");
            return;
        };
        if r.rev != rev { ui.colored_label(ui.visuals().warn_fg_color, "The setup or the parameters changed since this fit. Run again to update it."); ui.add_space(4.0); }
        let s = &r.summary;
        let n = s.objectives.len();
        let all_agree = s.n_at_best == n;
        if n == 1 {
            ui.label("The fit ran once, from the initial guesses. Run more starts (5 or more) to check that this is the best fit.");
        } else if all_agree {
            ui.colored_label(egui::Color32::from_rgb(0x3f, 0xb9, 0x50),
                format!("All {n} starts reached the same best fit: the result does not depend on where the fit started."));
        } else {
            let found = format!("The best fit was found by {} of {n} starts", s.n_at_best);
            if s.n_at_best >= 3 || s.n_at_best * 5 >= n { ui.label(found); }
            else { ui.colored_label(ui.visuals().warn_fg_color, format!("{found}. Try a more thorough fit.")); }
        }
        if s.stopped { ui.weak(format!("Stopped after {} of {} starts.", s.objectives.len(), s.n_starts)); }
        // the starts plot only says something when the starts disagree: right under the line it illustrates
        if !all_agree {
            let worst = s.objectives.last().copied().unwrap_or(s.nllh) - s.nllh;
            ui.add_space(4.0);
            ui.strong("How much worse each start ended than the best fit");
            plots::waterfall(ui, 120.0, &s.objectives);
            let rest = n - s.n_at_best;
            let others = if rest == 1 { format!("the other start stopped in another valley, {} worse", num(worst)) }
                else { format!("the other {rest} stopped in other valleys, up to {} worse", num(worst)) };
            ui.weak(format!("Each dot is one start, best first; 0 means it reached the best fit. {} of {n} starts did; {others} (in -log L).", s.n_at_best));
            if s.n_at_best < 3 && s.n_at_best * 5 < n {
                ui.colored_label(ui.visuals().warn_fg_color, "Few starts found the best fit: a more thorough fit may find a better one.");
            }
            ui.add_space(6.0);
        }

        ui.add_space(6.0);
        if let Err(e) = &r.quick { ui.colored_label(ui.visuals().warn_fg_color, quick_unavailable(&r.compiled, e)); }
        // +/- is about 2 standard errors (1.96, or Student's t when an error is estimated): the interval itself can be
        // uneven (log-scale parameters, range limits, profiles)
        let se = r.quick.as_ref().map_or(vec![None; r.compiled.free.len()], |q| r.compiled.std_errors(&r.summary.theta, q).0);
        let mult = r.quick.as_ref().map_or(1.96, |q| q.mult);
        egui::Grid::new("calib_result_grid").striped(true).num_columns(4).spacing([28.0, 8.0]).show(ui, |ui| {
            ui.strong("Parameter"); ui.strong("Estimate (95% interval)");
            ui.strong("+/-").on_hover_text("Half-width of a symmetric 95% interval: about 2 x the standard error (1.96 when the data give the errors, a little more when they are estimated from the data). The interval in brackets can be uneven: for log-scale parameters it is symmetric on the log scale, it is cut at the range limits, and profiles (Uncertainty tab) follow the data.");
            ui.strong("Verdict"); ui.end_row();
            for (k, f) in r.compiled.free.iter().enumerate() {
                ui.label(&f.label);
                let v = r.value(&f.id).unwrap_or(f64::NAN);
                let pm = |ui: &mut egui::Ui| match se[k] { Some(e) => { ui.label(num(mult * e)); } None => { ui.weak("-"); } };
                match r.verdict_from(&f.id) {
                    Some((vd, from)) => {
                        ui.label(format!("{} ({} to {})", num(v), num(vd.lower), num(vd.upper)));
                        pm(ui);
                        verdict_label(ui, vd.kind).on_hover_text(format!("From the {from}"));
                    }
                    None => { ui.label(num(v)); pm(ui); ui.weak(if f.kind == ParamKind::Noise { "noise level" } else { "-" }); }
                }
                ui.end_row();
            }
        });
        ui.add_space(6.0);
        if r.shares.len() > 1 {
            ui.add_space(4.0);
            ui.weak("Share of the total error per data set:");
            for (i, pct) in &r.shares {
                let name = project.datasets.get(*i).map_or("?", |d| d.name.as_str());
                let t = format!("  {name}: {pct:.0}%");
                if *pct > 80.0 { ui.colored_label(ui.visuals().warn_fg_color, format!("{t} (dominates the fit)")); } else { ui.weak(t); }
            }
        }
        // the fit statistics: below the estimates, in compact cards (lower is better for each); the rest is on the
        // Statistics and Estimates tabs
        let n = r.compiled.def.measurements.len();
        let k = r.compiled.free.len();
        let (aic, aicc, bic) = calib_core::tables::criteria(s.neg_log_lik(), n, k);
        ui.add_space(10.0);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            stat_chip(ui, "-log L", s.neg_log_lik(), "Negative log-likelihood at the best fit: how unlikely the data are under the fitted model. Lower is better.");
            stat_chip(ui, "AIC", aic, "Akaike information criterion: -2 log L plus 2 per estimated parameter. For comparing models fitted to the same data; lower is better.");
            stat_chip(ui, "AICc", aicc, "AIC corrected for small data sets. Prefer it to AIC when there are fewer than about 40 measurements per parameter.");
            stat_chip(ui, "BIC", bic, "Bayesian information criterion: penalises parameters more than AIC as the data grow. Lower is better.");
            // on the same row as the cards, so both stay in view without scrolling
            ui.add_space(8.0);
            if ui.add(Button::new("Save report...").size(ButtonSize::Small).outline()).on_hover_text("A one-page HTML report of this fit").clicked() {
                self.pending = Some(FitAction::Report);
            }
        });
        // the header counts the parameters ticked; the errors the program estimates are counted apart, so the two agree
        let errs = r.compiled.free.iter().filter(|f| f.kind == ParamKind::Noise).count();
        let what = if errs == 0 { format!("{k} estimated parameters") }
            else { format!("{} parameters and {errs} {} estimated", k - errs, if errs == 1 { "error level" } else { "error levels" }) };
        ui.weak(format!("{n} measurements, {what}, {:.1} s. More on the Statistics and Estimates tabs.", s.elapsed.as_secs_f64()));
        // once there is a fit: a quiet offer of the next question, for those who have it
        if r.rev == rev && !self.no_guide_offer {
            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                ui.weak("Would a simpler or a different model do as well?");
                if ui.link("Compare two models, step by step").clicked() { self.start_guide = Some(crate::guide::GuideKind::CompareTwo); }
            });
        }
        ui.add_space(6.0);
        self.correlation(ui);
    }

    fn parameters(&mut self, ui: &mut egui::Ui, project: &mut Project, info: &ModelInfo, compiled: Option<Result<Arc<Compiled>, String>>,
                  rev: u64, issues: &[Issue]) -> bool {
        let running = self.running();
        let mut changed = false;
        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            ui.heading("Parameters");
            ui.add_space(8.0);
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
            if ui.add(small("Use fitted as initial guess").enabled(!running && fitted.is_some())).clicked() {
                if let Some(r) = fitted { for p in &mut project.params { if let Some(v) = r.value(&p.id) { p.start = v; } } }
                changed = true;
            }
            let r = ui.add(small("Set ranges...").enabled(!running));
            if r.clicked() { (self.ranges_open, self.ranges_pos) = (true, Some(r.rect.left_bottom() + egui::vec2(0.0, 4.0))); }
            ui.add_space(8.0);
            ui.add(egui::TextEdit::singleline(&mut self.filter).hint_text("filter").desired_width(110.0));
            ui.add(Checkbox::new(&mut self.ticked_first, "Ticked first"))
                .on_hover_text("Show the parameters ticked to estimate at the top of the list. Only the order changes, not the fit.");
        });
        ui.add_space(2.0);
        egui::Panel::bottom("calib_run_row").show(ui, |ui| { changed |= self.run_row(ui, project, compiled, rev, issues); });
        egui::CentralPanel::default().show(ui, |ui| { changed |= self.param_grid(ui, project, running); });
        changed
    }

    pub(crate) fn suggest(&mut self, project: &mut Project, info: &ModelInfo) -> bool {
        match calib_core::suggest_pick(project, info) {
            Err(e) => { self.note = Some(format!("it failed: {e}")); false }
            Ok(s) => {
                let shown = |project: &Project, id: &str| project.param(id).map_or(id.to_string(), |p| p.shown().to_string());
                let mut yes = vec![];
                for (id, score) in &s.picked {
                    let Some(p) = project.params.iter_mut().find(|p| &p.id == id) else { continue };
                    p.estimate = true;
                    if !p.range_ok() && p.start > 0.0 { (p.lower, p.upper, p.log) = (p.start / 100.0, p.start * 100.0, true); }
                    yes.push(format!("{} ({})", p.shown(), if *score > 10.0 { "strong effect" } else { "clear effect" }));
                }
                // a parameter the data cannot tell apart from those ticked stays unticked, and is said so
                for (id, _) in &s.overlaps { if let Some(p) = project.params.iter_mut().find(|p| &p.id == id) { p.estimate = false; } }
                let mut parts = vec![if yes.is_empty() { "No parameter has a clear effect on the data at the initial guesses.".to_string() }
                                     else { format!("Ticked: {}.", yes.join(", ")) }];
                // the parameters the data cannot tell apart from those ticked, said once
                match s.overlaps.as_slice() {
                    [] => {}
                    [(id, with)] if with.len() == 1 => parts.push(format!(
                        "Not ticked: {}, which the data cannot tell apart from {} (only a combination of the two is known). To estimate it, untick {} or set it from other measurements.",
                        shown(project, id), shown(project, &with[0]), shown(project, &with[0]))),
                    many => {
                        let names: Vec<String> = many.iter().map(|o| shown(project, &o.0)).collect();
                        parts.push(format!("Not ticked: {}, which the data cannot tell apart from those ticked (only combinations are known).", join_and(&names)));
                    }
                }
                let weak: Vec<String> = s.weak.iter().map(|w| shown(project, w)).collect();
                if !weak.is_empty() && !yes.is_empty() { parts.push(format!("Little effect on the data: {}.", weak.join(", "))); }
                self.note = Some(parts.join(" "));
                true
            }
        }
    }

    fn param_grid(&mut self, ui: &mut egui::Ui, project: &mut Project, running: bool) -> bool {
        let mut changed = false;
        let mut order: Vec<usize> = (0..project.params.len()).filter(|&i| project.params[i].id.contains(self.filter.trim())).collect();
        if self.ticked_first { order.sort_by_key(|&i| !project.params[i].estimate); }
        let result = self.result.as_ref();
        // the Parameter column takes what the panel has to spare, so widening the panel widens the grid
        let name_w = (ui.available_width() - 640.0).clamp(90.0, 360.0);
        egui::ScrollArea::both().id_salt("calib_param_scroll").auto_shrink([false, false]).show(ui, |ui| {
            egui::Grid::new("calib_param_grid").striped(true).num_columns(8).spacing([18.0, 8.0]).show(ui, |ui| {
                let point = self.run_hint == Some(RunHint::NothingTicked);
                if point { ui.colored_label(ui.visuals().warn_fg_color, egui::RichText::new("Est").strong()).on_hover_text("Tick the parameters to estimate"); }
                else { ui.strong("Est"); }
                ui.allocate_ui(egui::vec2(name_w, 18.0), |ui| { ui.set_min_width(name_w); ui.strong("Parameter"); });
                for h in ["Initial guess", "Lower", "Upper", "Log", "Fitted", "Verdict"] { ui.strong(h); }
                ui.end_row();
                for &i in &order {
                    let p = &mut project.params[i];
                    changed |= ui.add_enabled(!running, Checkbox::new(&mut p.estimate, "").hide_label()).changed();
                    let full = p.shown().to_string();
                    // the name; right-click for the prior, and a marker (which opens the same window) when there is one
                    let mut open_prior = None;
                    ui.allocate_ui(egui::vec2(name_w, 18.0), |ui| {
                        ui.set_min_width(name_w);
                        ui.horizontal(|ui| {
                            let label_w = if p.prior.is_some() { (name_w - 56.0).max(40.0) } else { name_w };
                            let r = ui.scope(|ui| { ui.set_max_width(label_w); ui.add(egui::Label::new(&full).truncate().sense(egui::Sense::click())) }).inner
                                .on_hover_text(format!("{full}\nRight-click to add a prior: what is known about the value before the fit"));
                            if !running {
                                r.context_menu(|ui| {
                                    if ui.button(if p.prior.is_some() { "Change the prior..." } else { "Set a prior..." }).clicked() { open_prior = Some(r.rect.right_top()); }
                                    if p.prior.is_some() && ui.button("Remove the prior").clicked() { p.prior = None; changed = true; }
                                });
                            }
                            if let Some(pr) = p.prior {
                                let tag = ui.add(egui::Label::new(egui::RichText::new("prior").small().color(ui.visuals().hyperlink_color)).sense(egui::Sense::click()))
                                    .on_hover_text(format!("Prior: {}\nClick to change it", pr.describe()));
                                if tag.clicked() && !running { open_prior = Some(tag.rect.right_top()); }
                            }
                        });
                    });
                    if let Some(pos) = open_prior { self.prior_edit = Some((p.id.clone(), pos + egui::vec2(8.0, 0.0))); }
                    let speed = (p.start.abs() * 0.01).max(1e-6);
                    let range = p.range_ok().then(|| p.lower..=p.upper);
                    let mut dv = egui::DragValue::new(&mut p.start).speed(speed).custom_formatter(|v, _| num(v));
                    if let Some(r) = range { dv = dv.range(r); }
                    changed |= ui.add_enabled_ui(!running, |ui| ui.add_sized([96.0, 26.0], dv)).inner.on_hover_text("Where the fit starts from").changed();
                    // the range, edited in place; red with the reason when the optimizer could not use it
                    let bad = !p.range_ok();
                    let why = if p.lower >= p.upper { "Lower must be below upper." } else { "On a log scale both limits must be above 0." };
                    let red = ui.visuals().error_fg_color;
                    for (k, v) in [(0, &mut p.lower), (1, &mut p.upper)] {
                        let sp = (v.abs() * 0.01).max(1e-6);
                        let r = ui.scope(|ui| {
                            if bad { ui.visuals_mut().override_text_color = Some(red); }
                            ui.add_enabled_ui(!running, |ui| ui.add_sized([84.0, 26.0], egui::DragValue::new(v).speed(sp).custom_formatter(|v, _| num(v)))).inner
                        }).inner;
                        let r = if bad { r.on_hover_text(why) } else { r.on_hover_text(if k == 0 { "Lowest value the fit may try" } else { "Highest value the fit may try" }) };
                        changed |= r.changed();
                    }
                    changed |= ui.add_enabled(!running, Checkbox::new(&mut p.log, "").hide_label())
                        .on_hover_text("Search on a log scale: best for rate constants that may span several orders of magnitude").changed();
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
                        ui.weak(num(f.lower));
                        ui.weak(num(f.upper));
                        ui.weak(if f.log { "yes" } else { "" });
                        ui.label(r.value(&f.id).map_or("-".into(), num));
                        ui.weak("noise");
                        ui.end_row();
                    }
                }
            });
        });
        changed
    }

    fn run_row(&mut self, ui: &mut egui::Ui, project: &mut Project, compiled: Option<Result<Arc<Compiled>, String>>, rev: u64, issues: &[Issue]) -> bool {
        let running = self.running();
        let mut changed = false;
        let blocking: Vec<&Issue> = issues.iter().filter(|i| i.step == Step::Fit && i.level == Level::Error).collect();
        for i in &blocking { ui.colored_label(ui.visuals().error_fg_color, &i.text); }
        let ticked = project.params.iter().any(|p| p.estimate && !p.nuisance());
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            // the number of starts, beside Run: 1 for a quick look, then more to check it is the best fit
            ui.label("Starts");
            let f = &mut project.fit;
            changed |= ui.add_enabled_ui(!running, |ui| ui.add_sized([64.0, 26.0], egui::DragValue::new(&mut f.starts).speed(0.2).range(1..=1000)))
                .inner.on_hover_text("How many times the fit is run, each from a different starting point; the best result is kept. \
                    Start with 1 to see how a single fit does, then try more (5, 20, 50) to check that it is the best fit.").changed();
            for n in [1usize, 5, 20, 50] {
                let on = f.starts == n;
                let b = Button::new(n.to_string()).size(ButtonSize::Small);
                let b = if on { b.accent(Accent::Blue) } else { b.outline() };
                if ui.add(b.enabled(!running)).on_hover_text(format!("{n} start{}", if n == 1 { "" } else { "s" })).clicked() { f.starts = n; changed = true; }
            }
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
            let r = ui.add(Button::new("Fit settings...").size(ButtonSize::Small).outline().enabled(!running))
                .on_hover_text("Method, global search, random seed, threads, simulator tolerances");
            if r.clicked() { (self.settings_open, self.settings_pos) = (!self.settings_open, Some(r.rect.left_top())); }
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
                            let some = project.params.iter().any(|p| p.estimate);
                            ui.colored_label(warn, egui::RichText::new("Choose what to estimate first.").strong());
                            if some { ui.label("Only scale factors, backgrounds or error parameters are ticked, so the model's own parameters would stay as they are. Tick the ones to estimate in the Est column above, or let the program pick the ones your data can inform."); }
                            else { ui.label("Tick one or more parameters in the Est column above, or let the program pick the ones your data can inform."); }
                            ui.horizontal(|ui| {
                                if ui.add(Button::new("Suggest and run").accent(Accent::Blue).size(ButtonSize::Small))
                                    .on_hover_text("Tick the parameters the data can inform, then run the fit").clicked() { self.pending = Some(FitAction::SuggestAndRun); }
                                if some && ui.add(Button::new("Run anyway").size(ButtonSize::Small).outline())
                                    .on_hover_text("Fit only what is ticked, the model as it is").clicked() { (self.run_anyway, self.run_hint, self.pending) = (true, None, Some(FitAction::Run)); }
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
                // commas and words, not " - " (which read as minus signs: "best 82.01 - 0:00")
                let time = match t { 0 => "under 1 s".to_string(), 1..=59 => format!("{t} s"), _ => format!("{} min {:02} s", t / 60, t % 60) };
                let sims = p.evaluations.load(Ordering::Relaxed);
                let line = if !j.is_running() {
                    format!("Done: {done} of {total} starts, best objective {}, {time}, {sims} simulations", num(p.best()))
                } else {
                    let state = if j.is_cancelled() { "Stopping" } else { "Running" };
                    format!("{state}: {done} of {total} starts finished, best objective so far {}, {time}, {sims} simulations", num(p.best()))
                };
                ui.weak(line).on_hover_text("The objective measures how far the model is from the data: lower is better. A start is one \
                    fit from one starting point; a simulation is one run of the model.");
            }
            None => {
                let n = project.fit.starts.max(1);
                if n == 1 { ui.weak("Ready: the fit will run once, from the initial guesses. More starts check that it found the best fit."); }
                else { ui.weak(format!("Ready: the fit will run {n} times from different starting points and keep the best.")); }
            }
        }
        if project.fit != (calib_core::FitSettings { starts: project.fit.starts, ..Default::default() }) {
            ui.weak(format!("Settings: {}", project.fit.summary()));
        }
        ui.add_space(4.0);
        changed
    }

    fn plots(&mut self, ui: &mut egui::Ui, project: &Project, compiled: Option<Result<Arc<Compiled>, String>>) {
        if self.tab == TAB_PREDICT && self.prediction_plot(ui) { return; }
        // what to draw: the best so far while running, else the last fit, else the start values
        let (c, theta, what) = if let Some((c, th)) = &self.live { (c.clone(), th.clone(), "best fit so far") }
            else if let Some(r) = &self.result { (r.compiled.clone(), r.summary.theta.clone(), "best fit") }
            else if let Some(Ok(c)) = &compiled { (c.clone(), c.start_theta(), "initial guesses") }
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
            // the confidence band: only around a finished fit, which has its uncertainty
            if let Some(r) = self.result.as_ref().filter(|_| self.live.is_none()) {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if self.band != BandFrom::Off && r.boot.is_some() {
                        let label = |b: BandFrom| if b == BandFrom::Bootstrap { "from the bootstrap" } else { "from the Fisher information" };
                        egui::ComboBox::from_id_salt("calib_band_from").selected_text(label(self.band)).show_ui(ui, |ui| {
                            for b in [BandFrom::Fisher, BandFrom::Bootstrap] { ui.selectable_value(&mut self.band, b, label(b)); }
                        });
                    }
                    if self.band != BandFrom::Off {
                        ui.add(Checkbox::new(&mut self.band_noise, "+ noise")).on_hover_text(
                            "Add the measurement noise: the band then shows where a new measurement would fall, not only \
                             where the curve could lie. About 95 in 100 new measurements should land inside it.");
                    }
                    let mut on = self.band != BandFrom::Off;
                    if ui.add(Checkbox::new(&mut on, "95% band")).on_hover_text(
                        "Shade where the model curve could lie, given the uncertainty of the estimates. At each point, \
                         the curve is inside the band with 95% confidence; that does not promise the whole curve stays \
                         inside everywhere at once. Tick + noise to see where new data would fall instead.").changed() {
                        self.band = if on { BandFrom::Fisher } else { BandFrom::Off };
                    }
                });
            }
        });
        // the band, computed once per fit, data set and source
        let bands: Option<BandResult> = match (&self.result, self.band) {
            (Some(r), BandFrom::Fisher | BandFrom::Bootstrap) if self.live.is_none() => {
                let from = if self.band == BandFrom::Bootstrap && r.boot.is_some() { BandFrom::Bootstrap } else { BandFrom::Fisher };
                let key = BandKey { dataset: self.dataset, from, noise: self.band_noise, theta: r.summary.theta.iter().map(|v| v.to_bits()).collect(),
                                    boot: r.boot.as_ref().map_or(0, |b| b.thetas.len()) };
                if !matches!(&self.band_cache, Some((k, _)) if *k == key) {
                    let res = match (from, &r.boot, &r.quick) {
                        (BandFrom::Bootstrap, Some(b), _) => r.compiled.curve_bands(self.dataset, &r.summary.theta, calib_core::Band::Ensemble(&b.thetas), self.band_noise),
                        (_, _, Ok(q)) => r.compiled.curve_bands(self.dataset, &r.summary.theta, calib_core::Band::Linear(&q.cov), self.band_noise),
                        (_, _, Err(e)) => Err(format!("No band: the Fisher information is not available ({e}). Run the bootstrap for a band from it.")),
                    };
                    self.band_cache = Some((key, res));
                }
                self.band_cache.as_ref().map(|c| c.1.clone())
            }
            _ => None,
        };
        if let (Some(b), Some(r)) = (&bands, &self.result) {
            match b {
                Err(e) => { ui.colored_label(ui.visuals().warn_fg_color, e); }
                Ok(_) if self.band == BandFrom::Fisher || r.boot.is_none() => {
                    // parameters the data do not fix have no rows in the covariance: say so, rather than draw a band
                    // narrower than it should be
                    if let Ok(q) = &r.quick {
                        let left: Vec<&str> = r.compiled.free.iter().enumerate()
                            .filter(|(k, f)| f.kind != ParamKind::Noise && !q.keep.contains(k)).map(|(_, f)| f.label.as_str()).collect();
                        if !left.is_empty() {
                            ui.colored_label(ui.visuals().warn_fg_color, format!(
                                "The band leaves out {}: the data do not fix {}. The bootstrap's band includes {}.",
                                left.join(", "), if left.len() == 1 { "it" } else { "them" }, if left.len() == 1 { "it" } else { "them" }));
                        }
                    }
                }
                Ok(_) => {}
            }
            // the curve's line is 2 pixels wide: a band under 8 shows at most 3 either side of it, easily missed
            if let (Ok(_), Some(w)) = (b, self.band_width) {
                if w.pixels < 8.0 {
                    ui.weak(format!(
                        "The 95% band is too narrow to see beside the curves here: at most {} wide (+/- {}). The data pin the \
                         curves down closely. To see it, zoom in on the plot (Ctrl + mouse wheel, or drag a box with the \
                         right mouse button); a double-click resets the view.", num(w.value), num(w.value / 2.0)));
                }
            }
        }
        let data = plots::dataset_plots(&c, self.dataset, &theta, bands.as_ref().and_then(|b| b.as_ref().ok()).map(|v| v.as_slice()));
        let total = ui.available_height();
        if !self.lower.enlarged {
            match &data {
                Ok((ps, _, x)) => { self.band_width = plots::fit_plot(ui, "calib_fit_plot", (total * self.lower.split - 24.0).max(140.0), ps, x, "concentration"); }
                Err(e) => { ui.colored_label(ui.visuals().error_fg_color, format!("Simulation failed: {e}")); }
            }
            lower_plot::divider(ui, &mut self.lower, total);
        }
        lower_plot::header(ui, &mut self.lower, self.result.as_ref());
        // Save plot: the whole lower view (every profile, histogram or panel) drawn again off screen at its size
        if let (Some(pdf), Some(rect)) = (self.lower.save.take(), self.lower.last_rect) {
            let name = match self.lower.view { View::Residuals => "residuals", View::Profiles => "profiles", View::Bootstrap => "bootstrap" };
            let me = &*self;
            crate::export::save_as(ui.ctx(), rect.size(), name, pdf, &|ui| match me.lower.view {
                View::Residuals => { if let Ok((_, rs, x)) = &data { let h = ui.available_height(); plots::residual_plot(ui, "calib_residual_plot", h, rs, x); } }
                View::Profiles => { lower_plot::profiles(ui, &me.lower, me.result.as_ref(), None); }
                View::Bootstrap => { lower_plot::bootstrap(ui, &me.lower, me.result.as_ref(), None); }
            });
        }
        ui.add_space(4.0);
        // the area the lower plot takes, kept for its Save plot button (which saves the whole grid)
        let lower = ui.scope(|ui| match self.lower.view {
            View::Residuals => {
                if let Ok((_, rs, x)) = &data { plots::residual_plot(ui, "calib_residual_plot", ui.available_height().max(100.0), rs, x); }
                LowerAction::None
            }
            View::Profiles => lower_plot::profiles(ui, &self.lower, self.result.as_ref(), progress_of(&self.profile_task)),
            View::Bootstrap => lower_plot::bootstrap(ui, &self.lower, self.result.as_ref(), progress_of(&self.boot_task)),
        });
        self.lower.last_rect = Some(lower.response.rect);
        let act = lower.inner;
        let ctx = ui.ctx().clone();
        match act {
            LowerAction::RunProfiles => self.start_profiles(&ctx),
            LowerAction::RunBootstrap => self.start_bootstrap(&ctx),
            LowerAction::None => {}
        }
    }

    /// The Set ranges dialog, opened just below its button, and the Fit settings dialog, beside its button.
    fn windows(&mut self, ctx: &egui::Context, project: &mut Project) -> bool {
        let mut changed = false;
        if self.settings_open {
            let mut open = true;
            let mut w = egui::Window::new("Fit settings").open(&mut open).collapsible(false).resizable(false).default_width(460.0);
            if let Some(p) = self.settings_pos { w = w.pivot(egui::Align2::LEFT_BOTTOM).fixed_pos(p - egui::vec2(0.0, 6.0)); }
            w.show(ctx, |ui| { changed |= settings_ui(ui, &mut project.fit); });
            self.settings_open &= open;
        }
        if let Some((id, pos)) = self.prior_edit.clone() {
            let mut open = true;
            let mut close = false;
            match project.params.iter_mut().find(|p| p.id == id) {
                Some(p) => {
                    egui::Window::new(format!("Prior on {}", p.shown())).open(&mut open).collapsible(false)
                        .resizable(false).fixed_pos(pos).show(ctx, |ui| {
                            changed |= prior_editor(ui, p);
                            ui.add_space(6.0);
                            if ui.add(Button::new("Done").size(ButtonSize::Small)).clicked() { close = true; }
                        });
                }
                None => close = true,
            }
            if !open || close { self.prior_edit = None; }
        }
        if self.ranges_open {
            let mut open = true;
            let mut w = egui::Window::new("Set ranges").open(&mut open).collapsible(false).resizable(false);
            if let Some(pos) = self.ranges_pos { w = w.fixed_pos(pos); }
            w.show(ctx, |ui| {
                ui.label("For every ticked parameter with an initial guess above 0:");
                ui.horizontal(|ui| {
                    ui.label("range = initial guess /");
                    ui.add(egui::DragValue::new(&mut self.ranges_factor).range(1.5..=1e6).speed(1.0));
                    ui.label("to initial guess x the same, on a log scale");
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

/// A weak label that wraps at a readable width (in a grid cell, which would otherwise grow to fit it).
fn weak_wrapped(ui: &mut egui::Ui, text: &str) {
    ui.scope(|ui| { ui.set_max_width(330.0); ui.add(egui::Label::new(egui::RichText::new(text).weak()).wrap()); });
}

/// The Fit settings: what most users never need to change. Returns true if a setting changed.
fn settings_ui(ui: &mut egui::Ui, f: &mut calib_core::FitSettings) -> bool {
    use calib_core::{FitSettings, GlobalSearch, LocalMethod};
    let mut changed = false;
    egui::Grid::new("calib_fit_settings").num_columns(2).spacing([14.0, 10.0]).show(ui, |ui| {
        ui.label("Starts");
        changed |= ui.add(egui::DragValue::new(&mut f.starts).speed(0.2).range(1..=1000)).changed();
        ui.end_row();
        ui.label("Local method");
        egui::ComboBox::from_id_salt("calib_set_method").selected_text(f.method.label()).width(240.0).show_ui(ui, |ui| {
            for m in LocalMethod::ALL { changed |= ui.selectable_value(&mut f.method, m, m.label()).on_hover_text(m.help()).changed(); }
        });
        ui.end_row();
        ui.label("");
        weak_wrapped(ui, f.method.help());
        ui.end_row();
        ui.label("Global search first");
        egui::ComboBox::from_id_salt("calib_set_global").selected_text(f.global.label()).width(240.0).show_ui(ui, |ui| {
            for g in GlobalSearch::ALL { changed |= ui.selectable_value(&mut f.global, g, g.label()).changed(); }
        });
        ui.end_row();
        if f.global != GlobalSearch::None {
            ui.label("");
            weak_wrapped(ui, "The whole range is searched first; its best different results are then refined, one per start.");
            ui.end_row();
        }
        ui.label("Random seed");
        ui.horizontal(|ui| {
            let mut fixed = f.seed.is_some();
            if ui.checkbox(&mut fixed, "the same each run").on_hover_text("Fixed: every run uses the same starting points, so a fit can be repeated exactly").changed() {
                f.seed = if fixed { Some(1) } else { None };
                changed = true;
            }
            if let Some(v) = &mut f.seed { changed |= ui.add(egui::DragValue::new(v).speed(1.0)).changed(); }
        });
        ui.end_row();
        ui.label("Worker threads");
        ui.horizontal(|ui| {
            changed |= ui.add(egui::DragValue::new(&mut f.threads).speed(0.1).range(0..=256)
                .custom_formatter(|v, _| if v == 0.0 { "auto".into() } else { format!("{v}") })).changed();
            let cores = calib_core::cores();
            ui.weak(if f.threads == 0 { format!("automatic: {} of {cores} cores", calib_core::default_threads()) } else { format!("of {cores} cores") });
        });
        ui.end_row();
        ui.label("Simulator tolerances");
        ui.horizontal(|ui| {
            ui.label("relative");
            changed |= ui.add(egui::DragValue::new(&mut f.rtol).speed(0.0).range(1e-14..=1e-2).custom_formatter(|v, _| crate::num(v))).changed();
            ui.label("absolute");
            changed |= ui.add(egui::DragValue::new(&mut f.atol).speed(0.0).range(1e-18..=1e-2).custom_formatter(|v, _| crate::num(v))).changed();
        });
        ui.end_row();
    });
    ui.add_space(6.0);
    if ui.add(Button::new("Back to defaults").size(ButtonSize::Small).outline()).clicked() {
        *f = FitSettings { starts: f.starts, ..Default::default() };
        changed = true;
    }
    changed
}

/// A compact statistic: small label and value side by side in a low framed box.
fn stat_chip(ui: &mut egui::Ui, label: &str, v: f64, tip: &str) {
    let fill = ui.visuals().faint_bg_color;
    let stroke = ui.visuals().widgets.noninteractive.bg_stroke;
    egui::Frame::new().fill(fill).stroke(stroke).corner_radius(6.0).inner_margin(egui::Margin::symmetric(10, 4))
        .show(ui, |ui| {
            ui.set_min_width(120.0);
            ui.horizontal(|ui| {
                ui.weak(label);
                ui.label(egui::RichText::new(num(v)).strong().size(15.0));
            });
        }).response.on_hover_text(tip);
}

/// (done, total) of a running task, for the lower plot's progress line.
fn progress_of<T: Send + 'static>(t: &Option<Task<T>>) -> Option<(usize, usize)> {
    t.as_ref().filter(|t| t.is_running()).map(|t| (t.progress.starts_done.load(Ordering::Relaxed), t.progress.starts_total.load(Ordering::Relaxed)))
}

/// The prior of one parameter, edited in a menu beside its name: none, or one of the offered kinds with its two
/// numbers in plain words. Returns true if it changed.
fn prior_editor(ui: &mut egui::Ui, p: &mut calib_core::ParamSetting) -> bool {
    use calib_core::{PriorKind, PriorSetting};
    let mut changed = false;
    ui.set_max_width(420.0);
    ui.weak("What is known about the value before the fit, for example from the literature. The fit then weighs the data against it.");
    ui.add_space(4.0);
    let now = p.prior.map(|q| q.kind);
    if ui.radio(now.is_none(), "No prior (only the range)").clicked() && now.is_some() { p.prior = None; changed = true; }
    for k in PriorKind::OFFERED {
        if ui.radio(now == Some(k), k.label()).clicked() && now != Some(k) {
            p.prior = Some(PriorSetting::around(k, p.start));
            changed = true;
        }
    }
    if let Some(k) = now.filter(|k| !PriorKind::OFFERED.contains(k)) { let _ = ui.radio(true, k.label()); }
    if let Some(q) = &mut p.prior {
        ui.add_space(4.0);
        fn dv(v: &mut f64) -> egui::DragValue<'_> { let sp = (v.abs() * 0.01).max(1e-6); egui::DragValue::new(v).speed(sp).custom_formatter(|v, _| num(v)).update_while_editing(false) }
        ui.horizontal(|ui| match q.kind {
            PriorKind::Normal | PriorKind::Laplace => {
                ui.label("about");
                changed |= ui.add(dv(&mut q.a)).changed();
                ui.label(if q.kind == PriorKind::Normal { "give or take" } else { "scale" });
                changed |= ui.add(dv(&mut q.b).range(1e-300..=f64::MAX)).on_hover_text(if q.kind == PriorKind::Normal { "One standard deviation" } else { "The Laplace scale" }).changed();
            }
            PriorKind::LogNormal => {
                let (mut m, mut f) = q.median_factor();
                ui.label("about");
                let a = ui.add(dv(&mut m).range(1e-12..=1e12)).changed();
                ui.label("within a factor of");
                let b = ui.add(dv(&mut f).range(1.0001..=1e12)).on_hover_text("95% of the prior lies between the value / factor and the value x factor").changed();
                if a || b { q.set_median_factor(m, f); changed = true; }
            }
            PriorKind::Uniform => {
                ui.label("from");
                changed |= ui.add(dv(&mut q.a)).changed();
                ui.label("to");
                changed |= ui.add(dv(&mut q.b)).changed();
            }
            _ => {
                changed |= ui.add(dv(&mut q.a)).changed();
                ui.label(";");
                changed |= ui.add(dv(&mut q.b)).changed();
            }
        });
        match q.to_engine() {
            Ok(_) => { ui.weak(q.describe()); }
            Err(e) => { ui.colored_label(ui.visuals().error_fg_color, e); }
        }
        if !p.estimate { ui.colored_label(ui.visuals().warn_fg_color, "The prior only counts when the parameter is ticked for estimation."); }
    }
    changed
}

/// Why there are no quick (Fisher) verdicts, in plain words, and what to do instead.
pub(crate) fn quick_unavailable(c: &Compiled, e: &str) -> String {
    let prior = c.def.params.iter().filter(|p| p.estimate)
        .any(|p| p.prior.is_some_and(|q| !(q.is_normal() || q.is_uniform())));
    if prior {
        "No quick verdicts: they need priors of the normal or uniform kind. Check with profiles (Uncertainty tab) gives the intervals and verdicts.".into()
    } else {
        format!("No quick verdicts: {e}")
    }
}

/// "a", "a and b", "a, b and c".
fn join_and(v: &[String]) -> String {
    match v {
        [] => String::new(),
        [a] => a.clone(),
        [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
    }
}
