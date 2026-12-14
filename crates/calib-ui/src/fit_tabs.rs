//! The Fit workspace's tabs beyond Results: Uncertainty (profiles, bootstrap), Predict (a run with a band), Runs
//! (history, compare, reuse); plus the correlation notes and the HTML report.

use crate::fit::{FitWorkspace, verdict_label};
use crate::{num, series_color};
use calib_core::uncertainty::{profiles, run_bootstrap};
use calib_core::{Band, ParamKind, Project, Task};
use egui_plot::{Legend, Line, LineStyle, Plot, Points};
use elegance::{Accent, Button, ButtonSize, Checkbox};
use std::sync::atomic::Ordering;

impl FitWorkspace {
    /// Profile every estimated model parameter (not the noise levels) of the last fit.
    pub(crate) fn start_profiles(&mut self, ctx: &egui::Context) {
        let Some(r) = &self.result else { self.message = Some("Run a fit first.".into()); return };
        if self.profile_task.as_ref().is_some_and(|t| t.is_running()) { return; }
        let (c, theta, wake, threads) = (r.compiled.clone(), r.summary.theta.clone(), ctx.clone(), r.threads);
        let which: Vec<usize> = c.free.iter().enumerate().filter(|(_, f)| f.kind == ParamKind::Model).map(|(k, _)| k).collect();
        self.profile_task = Some(Task::spawn(move |cb| profiles(&c, &theta, &which, threads, cb), move || wake.request_repaint()));
    }

    /// Bootstrap the last fit with the chosen number and kind of replicates.
    pub(crate) fn start_bootstrap(&mut self, ctx: &egui::Context) {
        let Some(r) = &self.result else { self.message = Some("Run a fit first.".into()); return };
        if self.boot_task.as_ref().is_some_and(|t| t.is_running()) { return; }
        let (c, theta, wake, threads) = (r.compiled.clone(), r.summary.theta.clone(), ctx.clone(), r.threads);
        let (n, kind, starts, seed) = (self.boot_n.max(10), self.boot_kind, self.boot_starts.max(1), r.seed);
        self.boot_task = Some(Task::spawn(move |cb| run_bootstrap(&c, &theta, n, kind, starts, seed, threads, cb), move || wake.request_repaint()));
    }

    /// Notes on strongly correlated parameters, and the correlation matrix on request.
    pub(crate) fn correlation(&mut self, ui: &mut egui::Ui) {
        let Some(r) = &self.result else { return };
        let Ok(q) = &r.quick else { return };
        let notes = r.compiled.correlation_notes(q);
        ui.add_space(4.0);
        for n in &notes { ui.colored_label(ui.visuals().warn_fg_color, n); }
    }

    pub(crate) fn save_report(&mut self, project: &Project) {
        let Some(r) = &self.result else { return };
        let Some(path) = rfd::FileDialog::new().add_filter("HTML", &["html"]).set_file_name("calibration-report.html").save_file() else { return };
        let html = calib_core::report::html(project, &r.compiled, &r.summary, r.quick.as_ref().ok(), r.profiles.as_ref(), r.boot.as_ref(), &r.how, r.seed, Some(r.threads),
                                              match self.band {
                                                  crate::fit::BandFrom::Off => None,
                                                  b => Some(calib_core::report::ReportBand { from_boot: b == crate::fit::BandFrom::Bootstrap, noise: self.band_noise }),
                                              });
        self.message = match std::fs::write(&path, html) {
            Ok(()) => Some(format!("Report saved to {}", path.display())),
            Err(e) => Some(format!("Could not save the report: {e}")),
        };
    }

    // -------------------------------------------------------------- Uncertainty

    pub(crate) fn uncertainty(&mut self, ui: &mut egui::Ui, project: &Project) {
        if self.result.is_none() { ui.label("Run a fit first. Its uncertainty is checked here."); return; }
        let ctx = ui.ctx().clone();

        ui.strong("Profile likelihoods");
        ui.weak("Each parameter is moved step by step while the others are re-fitted. Where the fit gets clearly worse, the 95% interval ends. \
                 This replaces the quick verdicts with more reliable ones.");
        if task_row(ui, &self.profile_task, "Check with profiles", "walks") { self.start_profiles(&ctx); }
        let mut show = None;
        let mut run_again = false;
        if let Some(p) = self.result.as_ref().and_then(|r| r.profiles.as_ref()) {
            if let Some(d) = p.better { ui.colored_label(ui.visuals().warn_fg_color, format!("A profile found a fit {} better than this one: run a more thorough fit.", num(d))); }
            egui::Grid::new("calib_prof_table").striped(true).num_columns(3).spacing([20.0, 6.0]).show(ui, |ui| {
                ui.strong("Parameter"); ui.strong("95% interval"); ui.strong("Verdict"); ui.end_row();
                for v in &p.params {
                    ui.label(&v.label);
                    ui.label(format!("{} to {}", num(v.verdict.lower), num(v.verdict.upper)));
                    let l = verdict_label(ui, v.verdict.kind);
                    if let Some(n) = &v.note { l.on_hover_text(n); }
                    ui.end_row();
                }
            });
            for v in p.params.iter().filter(|v| v.note.is_some()) { ui.weak(format!("{}: {}", v.label, v.note.as_deref().unwrap_or(""))); }
            if ui.add(Button::new("Show the profile plots").size(ButtonSize::Small).outline()).on_hover_text("Under the fit plot, on the right").clicked() {
                show = Some(crate::lower_plot::View::Profiles);
            }
        }

        ui.add_space(12.0);
        ui.strong("Bootstrap");
        ui.weak("The fit is repeated on many new data sets, and the spread of the estimates gives the intervals. The data sets are \
                 made in one of three ways (hover over the menu).");
        ui.horizontal(|ui| {
            ui.label("Replicates");
            egui::ComboBox::from_id_salt("calib_boot_n").selected_text(self.boot_n.to_string()).show_ui(ui, |ui| {
                for n in [100, 200, 500, 1000] { ui.selectable_value(&mut self.boot_n, n, n.to_string()); }
            });
            egui::ComboBox::from_id_salt("calib_boot_kind").selected_text(self.boot_kind.label()).show_ui(ui, |ui| {
                for k in calib_core::BootKind::ALL {
                    let tip = match k {
                        calib_core::BootKind::Parametric => "Each data set is the fitted curve plus new random noise, drawn from a normal distribution of \
                            the size the fit estimated (or the data's own SDs). Assumes the noise is normal. The usual choice.",
                        calib_core::BootKind::Residuals => "Each data set is the fitted curve plus the fit's own residuals, drawn at random with \
                            replacement. Keeps the real shape of the noise (skewed, heavy-tailed) instead of assuming it is normal.",
                        calib_core::BootKind::Resampled => "Each data set is drawn from the measurements themselves, with replacement: some appear twice, \
                            some not at all. Assumes nothing about the noise, but is poor with few measurements.",
                    };
                    ui.selectable_value(&mut self.boot_kind, k, k.label()).on_hover_text(tip);
                }
            }).response.on_hover_text(self.boot_kind.describe());
            ui.add_space(12.0);
            ui.label("Starts per replicate");
            egui::ComboBox::from_id_salt("calib_boot_starts").selected_text(self.boot_starts.to_string()).show_ui(ui, |ui| {
                for s in [1, 3, 5, 10] { ui.selectable_value(&mut self.boot_starts, s, s.to_string()); }
            }).response.on_hover_text("Each replicate is fitted from the fit (1) or also from other points spread over the parameter \
                ranges, keeping the best. One start is quick, but on a harder model some replicates' fits stall or miss their best \
                point; they are left out, and since they are the ones the data constrain least, the intervals come out too \
                narrow. More starts take longer (5 starts took about twice as long as 1 on a 12-parameter model).");
        });
        if task_row(ui, &self.boot_task, "Run the bootstrap", "replicates") { self.start_bootstrap(&ctx); }
        if let Some(b) = self.result.as_ref().and_then(|r| r.boot.as_ref()) {
            ui.weak(format!("{} replicates used{}{}.", b.n_used, if b.n_failed > 0 { format!(", {} left out", b.n_failed) } else { String::new() },
                            if b.starts > 1 { format!(" ({} starts each)", b.starts) } else { String::new() }));
            // many left out: the intervals rest on the replicates that happened to fit, and are likely too narrow
            if b.n_failed * 20 > b.n_used + b.n_failed {
                let why: Vec<String> = b.left_out.iter().map(|(m, k)| format!("{m}: {k}")).collect();
                ui.colored_label(ui.visuals().warn_fg_color, format!("{} of {} replicates were left out ({}). Their fits did not \
                    finish, and they are the ones the data constrain least, so these intervals are likely too narrow.",
                    b.n_failed, b.n_used + b.n_failed, why.join("; ")));
                if b.starts < 5 && ui.add(Button::new("Run again with 5 starts per replicate").size(ButtonSize::Small).outline()).clicked() {
                    run_again = true;
                }
            }
            egui::Grid::new("calib_boot_table").striped(true).num_columns(3).spacing([20.0, 6.0]).show(ui, |ui| {
                ui.strong("Parameter"); ui.strong("Median"); ui.strong("95% interval"); ui.end_row();
                for v in &b.params {
                    ui.label(&v.label);
                    ui.label(num(v.median));
                    if v.at_bound {
                        ui.colored_label(ui.visuals().warn_fg_color, format!("{} to {} (at a bound)", num(v.lower), num(v.upper)))
                            .on_hover_text("The fit is at a bound: this interval can look narrower than it is. Check the profile.");
                    } else { ui.label(format!("{} to {}", num(v.lower), num(v.upper))); }
                    ui.end_row();
                }
            });
            if ui.add(Button::new("Show the bootstrap plots").size(ButtonSize::Small).outline()).on_hover_text("Under the fit plot, on the right").clicked() {
                show = Some(crate::lower_plot::View::Bootstrap);
            }
        }
        if let Some(v) = show { self.lower.view = v; self.lower.enlarged = false; }
        if run_again { self.boot_starts = 5; self.start_bootstrap(&ctx); }

        ui.add_space(16.0);
        egui::CollapsingHeader::new("Why is there no MCMC (Bayesian sampling) here?").id_salt("calib_no_mcmc").show(ui, |ui| {
            ui.label("MCMC samples the parameters in proportion to how well they fit the data. It was tested side by side \
                with profiles and the bootstrap on published models (the PEtab Benchmark Collection):");
            ui.label("  - Where the data determine a parameter, all three methods gave the same interval, but MCMC took \
                far longer: on a 15-parameter model, 2 hours 17 minutes against 3 minutes for the profiles.");
            ui.label("  - Where the data do not determine a parameter, the profile says so plainly. MCMC still reports \
                an interval, but it mostly reflects the parameter's limits, not the data.");
            ui.label("  - On larger models MCMC often never settles down, even after hours.");
            ui.label("So for how sure you can be of each parameter, use the profiles first and the bootstrap as a check.");
            ui.add_space(4.0);
            ui.label("To sample anyway, use the Python interface of roadrunner_nitro:");
            ui.code("result = fit.fit_model(model, data, ['k1', 'k2'])\ns = result.sample()\nprint(s)");
            ui.weak("The roadrunner_nitro manual, section 8.14 (Which method to use), gives the full comparison.");
        });
        let _ = project;
    }

    // -------------------------------------------------------------- Predict

    pub(crate) fn predict_tab(&mut self, ui: &mut egui::Ui, project: &Project) {
        let Some(r) = &self.result else { ui.label("Run a fit first. Predictions use the fitted values."); return };
        let c = r.compiled.clone();
        if c.runs.is_empty() { ui.label("Nothing to predict."); return; }
        let names: Vec<String> = project.datasets.iter().map(|d| d.name.clone()).collect();
        let st = &mut self.predict;
        st.run = st.run.min(c.runs.len() - 1);
        if st.t_end <= 0.0 {
            let tmax = c.series.iter().flat_map(|s| s.points.iter().map(|p| p[0])).filter(|t| t.is_finite()).fold(0.0, f64::max);
            st.t_end = if tmax > 0.0 { 2.0 * tmax } else { 10.0 };
        }
        ui.label("Simulate a run with the fitted values, longer or at a new dose, with a 95% band.");
        ui.add_space(4.0);
        let mut changed = false;
        ui.horizontal(|ui| {
            ui.label("Run");
            egui::ComboBox::from_id_salt("calib_pred_run").selected_text(c.run_name(st.run, &names)).width(240.0).show_ui(ui, |ui| {
                for k in 0..c.runs.len() { if ui.selectable_value(&mut st.run, k, c.run_name(k, &names)).changed() { st.dose = None; changed = true; } }
            });
        });
        ui.horizontal(|ui| {
            ui.label("Until time");
            changed |= ui.add(egui::DragValue::new(&mut st.t_end).speed(0.5).range(1e-6..=1e9)).changed();
            if let Some((name, _, _, d)) = &c.runs[st.run].input {
                let mut v = st.dose.unwrap_or(*d);
                ui.label(format!("with {name} ="));
                let speed = (v.abs() * 0.01).max(1e-3);
                if ui.add(egui::DragValue::new(&mut v).speed(speed)).changed() { st.dose = Some(v); changed = true; }
            }
        });
        let has_boot = r.boot.is_some();
        ui.horizontal(|ui| {
            ui.label("Band from");
            if !has_boot { st.use_boot = false; }
            changed |= ui.radio_value(&mut st.use_boot, false, "the Fisher information").changed();
            changed |= ui.add_enabled(has_boot, egui::RadioButton::new(st.use_boot, "the bootstrap")).on_disabled_hover_text("Run the bootstrap first (Uncertainty tab)").clicked() && { st.use_boot = true; true };
        });
        if changed { st.result = None; }
        if ui.add(Button::new("Predict").accent(Accent::Blue).size(ButtonSize::Small)).clicked() {
            let band = if st.use_boot { r.boot.as_ref().map(|b| Band::Ensemble(&b.thetas)) } else { None };
            let res = match (band, &r.quick) {
                (Some(b), _) => c.predict(st.run, st.t_end, st.dose, &r.summary.theta, b),
                (None, Ok(q)) => c.predict(st.run, st.t_end, st.dose, &r.summary.theta, Band::Linear(&q.cov)),
                (None, Err(e)) => Err(format!("No Fisher information: {e}")),
            };
            st.result = Some(res);
        }
        match &st.result {
            None => {}
            Some(Err(e)) => { ui.colored_label(ui.visuals().error_fg_color, e); }
            Some(Ok(_)) => { ui.weak("The prediction is drawn on the right, with its 95% band dashed."); }
        }
    }

    /// The prediction, in the large plot area (while the Predict tab is open). Returns false if there is none.
    pub(crate) fn prediction_plot(&self, ui: &mut egui::Ui) -> bool {
        let (Some(r), Some(Ok(curves))) = (&self.result, &self.predict.result) else { return false };
        let c = &r.compiled;
        let st = &self.predict;
        let dark = ui.visuals().dark_mode;
        let run = &c.runs[st.run];
        // the run's own data, when the dose is unchanged and the data are along time
        let show_data = st.dose.is_none() && c.axis(run.dataset).label == "time";
        ui.horizontal(|ui| {
            ui.strong("Prediction");
            ui.weak(format!("with the fitted values{}", if st.use_boot { ", band from the bootstrap" } else { ", band from the Fisher information" }));
        });
        let shown_plot = Plot::new("calib_predict").height(ui.available_height()).legend(Legend::default()).x_axis_label("time").y_axis_label("value").show(ui, |pl| {
            for (i, pc) in curves.iter().enumerate() {
                let col = series_color(i, dark);
                let line = |v: &[f64]| -> Vec<[f64; 2]> { pc.times.iter().zip(v).filter(|(_, y)| y.is_finite()).map(|(&t, &y)| [t, y]).collect() };
                pl.line(Line::new(pc.column.clone(), line(&pc.value)).color(col).width(2.0));
                pl.line(Line::new(pc.column.clone(), line(&pc.lower)).color(col).style(LineStyle::dashed_dense()).width(1.0));
                pl.line(Line::new(pc.column.clone(), line(&pc.upper)).color(col).style(LineStyle::dashed_dense()).width(1.0));
                if show_data {
                    let pts: Vec<[f64; 2]> = c.series.iter().filter(|s| s.dataset == run.dataset && s.run == run.label && s.column == pc.column)
                        .flat_map(|s| s.points.iter().copied()).collect();
                    if !pts.is_empty() { pl.points(Points::new(pc.column.clone(), pts).color(col).radius(4.0).filled(true)); }
                }
            }
        });
        crate::export::menu(&shown_plot.response, "prediction", &|ui| { self.prediction_plot(ui); });
        true
    }

    // -------------------------------------------------------------- Runs

    pub(crate) fn runs_tab(&mut self, ui: &mut egui::Ui, project: &mut Project) -> bool {
        let mut changed = false;
        if project.runs.is_empty() { ui.label("Every fit is kept here, with its settings and values, and saved with the project."); return false; }
        ui.weak("Newest first. Tick two runs to compare them.");
        let mut use_run = None;
        let mut remove = None;
        egui::Grid::new("calib_runs").striped(true).spacing([10.0, 4.0]).show(ui, |ui| {
            for h in ["", "When", "How", "-log L", "Found by", ""] { ui.strong(h); }
            ui.end_row();
            for k in (0..project.runs.len()).rev() {
                let run = &project.runs[k];
                let mut on = self.runs_sel.contains(&k);
                if ui.add(Checkbox::new(&mut on, "").hide_label()).changed() {
                    if on { self.runs_sel.push(k); if self.runs_sel.len() > 2 { self.runs_sel.remove(0); } } else { self.runs_sel.retain(|&x| x != k); }
                }
                ui.label(&run.when);
                ui.label(&run.effort);
                ui.label(num(run.objective));
                ui.label(&run.found_by);
                ui.horizontal(|ui| {
                    if ui.add(Button::new("Use as initial guess").size(ButtonSize::Small).outline()).on_hover_text("Set the initial guesses to this run's values").clicked() { use_run = Some(k); }
                    if ui.add(Button::new("x").size(ButtonSize::Small).outline()).on_hover_text("Remove this run").clicked() { remove = Some(k); }
                });
                ui.end_row();
            }
        });
        if let Some(k) = use_run {
            for (id, _, v) in &project.runs[k].values {
                if let Some(p) = project.params.iter_mut().find(|p| &p.id == id) { p.start = *v; }
            }
            self.message = Some(format!("Initial guesses set from the run of {}.", project.runs[k].when));
            changed = true;
        }
        if let Some(k) = remove { project.runs.remove(k); self.runs_sel.clear(); changed = true; }
        if self.runs_sel.len() == 2 {
            let (a, b) = (&project.runs[self.runs_sel[0]], &project.runs[self.runs_sel[1]]);
            ui.add_space(8.0);
            ui.strong("Comparison");
            egui::Grid::new("calib_runs_cmp").striped(true).spacing([14.0, 4.0]).show(ui, |ui| {
                ui.strong("Parameter"); ui.strong(&a.when); ui.strong(&b.when); ui.end_row();
                let mut ids: Vec<(&String, &String)> = a.values.iter().map(|v| (&v.0, &v.1)).collect();
                for v in &b.values { if !ids.iter().any(|x| x.0 == &v.0) { ids.push((&v.0, &v.1)); } }
                for (id, label) in ids {
                    let get = |r: &calib_core::RunRecord| r.values.iter().find(|v| &v.0 == id).map_or("-".into(), |v| num(v.2));
                    ui.label(label); ui.label(get(a)); ui.label(get(b)); ui.end_row();
                }
                ui.label("-log L"); ui.label(num(a.objective)); ui.label(num(b.objective)); ui.end_row();
            });
        }
        changed
    }
}


/// "Start" button (returns true when clicked), or progress and Stop while the task runs.
fn task_row<T: Send + 'static>(ui: &mut egui::Ui, task: &Option<Task<T>>, label: &str, unit: &str) -> bool {
    let mut start = false;
    ui.horizontal(|ui| match task.as_ref().filter(|t| t.is_running()) {
        Some(t) => {
            let (d, n) = (t.progress.starts_done.load(Ordering::Relaxed), t.progress.starts_total.load(Ordering::Relaxed));
            ui.spinner();
            ui.label(format!("{d} of {} {unit} - {:.0} s", if n > 0 { n.to_string() } else { "?".into() }, t.elapsed().as_secs_f64()));
            let stop = ui.add(Button::new(if t.is_cancelled() { "Stopping" } else { "Stop" }).accent(Accent::Red).size(ButtonSize::Small));
            if stop.clicked() { t.cancel(); }
        }
        None => { start = ui.add(Button::new(label).accent(Accent::Blue).size(ButtonSize::Small)).clicked(); }
    });
    start
}
