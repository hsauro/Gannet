//! The Fit workspace: summary bar; tabs over the always-visible parameter grid and Run on the left; the fit
//! plot over the residual plot on the right.

use crate::{num, plots};
use calib_core::{Demo, Effort, FitEvent, FitJob, FitSummary};
use elegance::{Accent, Button, ButtonSize, Checkbox, SegmentedControl, TabBar};
use std::time::Duration;

const TABS: [&str; 4] = ["Results", "Uncertainty", "Predict", "Runs"];

/// One row of the parameter grid. Values are in model units; `log` says the optimizer works in log10.
struct ParamRow {
    id: String,
    estimate: bool,
    start: f64,
    lower: f64,
    upper: f64,
    log: bool,
    fitted: Option<f64>,
}

impl ParamRow {
    fn to_scale(&self, v: f64) -> f64 { if self.log { v.log10() } else { v } }
    fn from_scale(&self, x: f64) -> f64 { if self.log { 10f64.powf(x) } else { x } }
}

pub struct FitWorkspace {
    demo: Result<Demo, String>,
    rows: Vec<ParamRow>,
    effort: usize,
    tab: usize,
    filter: String,
    ticked_first: bool,
    job: Option<FitJob>,
    summary: Option<FitSummary>,
    /// What the plots show: "start values" or "best fit so far" / "best fit".
    showing: &'static str,
    curves: Vec<Vec<[f64; 2]>>,
    residuals: Vec<Vec<[f64; 2]>>,
    message: Option<String>,
    seed: u64,
}

impl Default for FitWorkspace {
    fn default() -> Self { Self::new() }
}

impl FitWorkspace {
    pub fn new() -> Self {
        let demo = Demo::new();
        let rows = demo.as_ref().map(|d| d.params().into_iter().map(|(id, lower, upper, start)| ParamRow {
            id, estimate: true, start, lower, upper, log: true, fitted: None,
        }).collect()).unwrap_or_default();
        let mut w = FitWorkspace {
            demo, rows, effort: 1, tab: 0, filter: String::new(), ticked_first: false, job: None, summary: None,
            showing: "start values", curves: vec![], residuals: vec![], message: None, seed: 0,
        };
        w.show_theta(&w.start_theta(), "start values");
        w
    }

    fn start_theta(&self) -> Vec<f64> { self.rows.iter().filter(|r| r.estimate).map(|r| r.to_scale(r.start)).collect() }

    fn running(&self) -> bool { self.job.as_ref().is_some_and(|j| j.is_running()) }

    /// Recompute the curves and residuals at theta (free parameters on their scales).
    fn show_theta(&mut self, theta: &[f64], label: &'static str) {
        let Ok(demo) = &self.demo else { return };
        match demo.curves(theta).and_then(|c| Ok((c, demo.residuals(theta)?))) {
            Ok((c, r)) => { (self.curves, self.residuals, self.showing) = (c, r, label); }
            Err(e) => self.message = Some(format!("Simulation failed: {e}")),
        }
    }

    fn set_fitted(&mut self, theta: &[f64]) {
        let mut it = theta.iter();
        for r in self.rows.iter_mut().filter(|r| r.estimate) {
            if let Some(&x) = it.next() { r.fitted = Some(r.from_scale(x)); }
        }
    }

    fn run(&mut self, ctx: &egui::Context) {
        let Ok(demo) = &self.demo else { return };
        self.seed += 1;
        let wake_ctx = ctx.clone();
        self.summary = None;
        self.message = None;
        for r in &mut self.rows { r.fitted = None; }
        self.job = Some(FitJob::spawn(demo.problem.clone(), self.start_theta(), Effort::ALL[self.effort], self.seed,
                                      move || wake_ctx.request_repaint()));
    }

    fn poll(&mut self, ctx: &egui::Context) {
        let Some(job) = &mut self.job else { return };
        let events = job.poll();
        if job.is_running() { ctx.request_repaint_after(Duration::from_millis(100)); }
        for e in events {
            match e {
                FitEvent::Improved { theta, .. } => { self.set_fitted(&theta); self.show_theta(&theta, "best fit so far"); }
                FitEvent::Finished(s) => {
                    let theta = s.theta.clone();
                    self.set_fitted(&theta);
                    self.show_theta(&theta, "best fit");
                    self.summary = Some(s);
                }
                FitEvent::Failed(m) => self.message = Some(m),
            }
        }
    }

    /// Draw the whole workspace into `ui`.
    pub fn show(&mut self, ui: &mut egui::Ui) {
        self.poll(ui.ctx());
        if let Err(e) = &self.demo {
            ui.colored_label(ui.visuals().error_fg_color, format!("The demo problem could not be built: {e}"));
            return;
        }
        egui::Panel::top("calib_summary").show(ui, |ui| self.summary_bar(ui));
        egui::Panel::left("calib_left").resizable(true).default_size(480.0).min_size(400.0).show(ui, |ui| {
            egui::Panel::bottom("calib_params").resizable(true).default_size(320.0).min_size(240.0).show(ui, |ui| self.parameters(ui));
            egui::CentralPanel::default().show(ui, |ui| self.tabs(ui));
        });
        egui::CentralPanel::default().show(ui, |ui| self.plots(ui));
    }

    fn summary_bar(&self, ui: &mut egui::Ui) {
        let Ok(d) = &self.demo else { return };
        let n_est = self.rows.iter().filter(|r| r.estimate).count();
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.strong("Demo problem");
            ui.weak(format!("1 data set - {} measurements - {} measured quantities - {n_est} parameters to estimate",
                            d.n_measurements(), d.outputs.len()));
        });
        ui.add_space(4.0);
    }

    fn tabs(&mut self, ui: &mut egui::Ui) {
        ui.add(TabBar::new(&mut self.tab, TABS));
        ui.add_space(8.0);
        egui::ScrollArea::vertical().id_salt("calib_tab_scroll").show(ui, |ui| match self.tab {
            0 => self.results(ui),
            1 => { ui.weak("Profiles and bootstrap come in M3."); }
            2 => { ui.weak("Predictions with uncertainty bands come in M3."); }
            _ => { ui.weak("Run history comes in M3."); }
        });
    }

    fn results(&mut self, ui: &mut egui::Ui) {
        if let Some(m) = &self.message { ui.colored_label(ui.visuals().warn_fg_color, m); ui.add_space(6.0); }
        if self.running() {
            ui.label("Fitting. The plot shows the best fit found so far.");
            return;
        }
        let Some(s) = &self.summary else {
            ui.label("Press Run to fit k1 and k2 to the demo data.");
            ui.weak("Start values can be changed in the grid below; the plot follows them.");
            return;
        };
        let found = format!("The best fit was found by {} of {} starts", s.n_at_best, s.objectives.len());
        if s.n_at_best >= 3 || s.n_at_best * 5 >= s.objectives.len() { ui.label(found); }
        else { ui.colored_label(ui.visuals().warn_fg_color, format!("{found}. Try a more thorough fit.")); }
        if s.stopped { ui.weak(format!("Stopped after {} of {} starts.", s.objectives.len(), s.n_starts)); }
        ui.add_space(6.0);
        egui::Grid::new("calib_result_grid").striped(true).num_columns(2).show(ui, |ui| {
            for r in self.rows.iter().filter(|r| r.estimate) {
                ui.label(&r.id);
                ui.label(r.fitted.map_or("-".into(), num));
                ui.end_row();
            }
            ui.label("objective (-log L)");
            ui.label(num(s.nllh));
            ui.end_row();
            ui.label("time");
            ui.label(format!("{:.1} s", s.elapsed.as_secs_f64()));
            ui.end_row();
        });
        ui.add_space(8.0);
        ui.weak("Final objective of each start, best first");
        plots::waterfall(ui, 140.0, &s.objectives);
    }

    fn parameters(&mut self, ui: &mut egui::Ui) {
        let running = self.running();
        ui.add_space(6.0);
        ui.heading("Parameters");
        ui.horizontal_wrapped(|ui| {
            let small = |t: &str| Button::new(t).size(ButtonSize::Small).outline();
            ui.add(small("Suggest").enabled(false)).on_disabled_hover_text("Comes in M1");
            if ui.add(small("Reset to model").enabled(!running)).clicked() {
                if let Ok(d) = &self.demo { for (r, (_, _, _, v)) in self.rows.iter_mut().zip(d.params()) { r.start = v; } }
                self.show_theta(&self.start_theta(), "start values");
            }
            let has_fit = self.rows.iter().any(|r| r.fitted.is_some());
            if ui.add(small("Use fitted as new start").enabled(!running && has_fit)).clicked() {
                for r in &mut self.rows { if let Some(f) = r.fitted { r.start = f; } }
            }
            ui.add(small("Set ranges...").enabled(false)).on_disabled_hover_text("Comes in M1");
        });
        ui.horizontal(|ui| {
            ui.add(egui::TextEdit::singleline(&mut self.filter).hint_text("filter").desired_width(140.0));
            ui.add(Checkbox::new(&mut self.ticked_first, "Ticked first"));
        });
        ui.add_space(4.0);

        // Effort, Run and progress pinned to the bottom of the panel; the grid takes the rest.
        egui::Panel::bottom("calib_run_row").show(ui, |ui| self.run_row(ui, running));
        egui::CentralPanel::default().show(ui, |ui| self.param_grid(ui, running));
    }

    fn param_grid(&mut self, ui: &mut egui::Ui, running: bool) {
        let mut order: Vec<usize> = (0..self.rows.len()).filter(|&i| self.rows[i].id.contains(self.filter.trim())).collect();
        if self.ticked_first { order.sort_by_key(|&i| !self.rows[i].estimate); }
        let mut start_changed = false;
        egui::ScrollArea::vertical().id_salt("calib_param_scroll").auto_shrink([false, false]).show(ui, |ui| {
            egui::Grid::new("calib_param_grid").striped(true).num_columns(6).spacing([14.0, 6.0]).show(ui, |ui| {
                for h in ["Est", "Parameter", "Start", "Range", "Fitted", "Verdict"] { ui.strong(h); }
                ui.end_row();
                for &i in &order {
                    let r = &mut self.rows[i];
                    // M0: the demo problem is compiled with both parameters estimated, so the tick is fixed.
                    ui.add_enabled(false, Checkbox::new(&mut r.estimate, "").hide_label()).on_disabled_hover_text("Choosing parameters comes in M1");
                    ui.label(&r.id);
                    let speed = (r.start.abs() * 0.01).max(1e-6);
                    let resp = ui.add_enabled(!running, egui::DragValue::new(&mut r.start).speed(speed).range(r.lower..=r.upper));
                    start_changed |= resp.changed();
                    ui.label(format!("{} - {}{}", num(r.lower), num(r.upper), if r.log { " (log)" } else { "" }));
                    ui.label(r.fitted.map_or("-".into(), num));
                    ui.weak("-").on_hover_text("Verdicts (well determined / one-sided / not determined) come in M1");
                    ui.end_row();
                }
            });
        });
        if start_changed {
            for r in &mut self.rows { r.fitted = None; }
            self.summary = None;
            self.show_theta(&self.start_theta(), "start values");
        }
    }

    fn run_row(&mut self, ui: &mut egui::Ui, running: bool) {
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            let labels: Vec<&str> = Effort::ALL.iter().map(|e| e.label()).collect();
            ui.add_enabled_ui(!running, |ui| ui.add(SegmentedControl::new(&mut self.effort, labels)));
            ui.add_space(8.0);
            if running {
                let stop = ui.add(Button::new("Stop").accent(Accent::Red).min_width(72.0));
                if stop.clicked() && !stop.double_clicked() { if let Some(j) = &self.job { j.cancel(); } }
            } else if ui.add(Button::new("Run").accent(Accent::Blue).min_width(72.0)).clicked() {
                self.run(ui.ctx());
            }
        });
        ui.add_space(4.0);
        if let Some(j) = &self.job {
            let p = &j.progress;
            let (done, total) = (p.starts_done.load(std::sync::atomic::Ordering::Relaxed), p.starts_total.load(std::sync::atomic::Ordering::Relaxed));
            let t = j.elapsed().as_secs();
            let state = if j.is_running() { if j.is_cancelled() { "Stopping" } else { "Start" } } else { "Done:" };
            ui.weak(format!("{state} {done} of {total} - best {} - {}:{:02} - {} evaluations",
                            num(p.best()), t / 60, t % 60, p.evaluations.load(std::sync::atomic::Ordering::Relaxed)));
        } else {
            ui.weak(format!("Ready. {} starts.", Effort::ALL[self.effort].starts()));
        }
    }

    fn plots(&mut self, ui: &mut egui::Ui) {
        let Ok(d) = &self.demo else { return };
        let names = d.outputs.clone();
        let observed: Vec<Vec<[f64; 2]>> = d.observed.iter().map(|o| o.points.clone()).collect();
        ui.horizontal(|ui| {
            ui.strong("Fit");
            ui.weak(format!("showing {}", self.showing));
        });
        let h = ui.available_height();
        plots::fit_plot(ui, (h * 0.64).max(160.0), &names, &observed, &self.curves);
        ui.add_space(6.0);
        ui.strong("Residuals");
        let h = ui.available_height();
        plots::residual_plot(ui, h.max(100.0), &names, &self.residuals);
    }
}
