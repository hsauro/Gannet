//! The Alternatives screen (M6): other models fitted to the same data and compared with the main one. Reached only
//! from the Model step's "Compare with other models..." or the command palette, so the standard workflow never
//! shows it. Left: the models. Middle: the selected alternative (its changes or its own text, what differs from
//! the main project, its parameters). Right: Fit all and the comparison.

use crate::{num, plots};
use calib_core::alternatives::{reaction_ids, AltProject};
use calib_core::{Alternative, Compiled, Comparison, Edit, EnsembleCurve, Member, ensemble_predict, ensemble_summary, FitEvent, FitJob, FitSummary, ModelFit, ModelInfo, ParamSetting, Project, Role, alt_project, compare};
use elegance::{Accent, Button, ButtonSize, Checkbox};
use std::sync::Arc;
use std::time::Duration;

/// A model's fit, waiting, running or done.
struct Planned { name: String, compiled: Arc<Compiled> }
struct Done { name: String, compiled: Arc<Compiled>, summary: FitSummary }

#[derive(Default)]
pub struct AltScreen {
    /// 0: the main model; k + 1: alternative k.
    sel: usize,
    queue: Vec<Planned>,
    running: Option<(Planned, FitJob)>,
    done: Vec<Done>,
    /// Models that could not be built for Fit all, and why.
    failed: Vec<String>,
    /// The project revision the fits belong to.
    fitted_rev: u64,
    comparison: Option<Result<Comparison, String>>,
    starts: usize,
    seed: u64,
    /// The project's fit settings when Fit all was pressed (the number of starts is this screen's own).
    settings: calib_core::FitSettings,
    plot_ds: usize,
    /// 0: the fits over the data; 1: the ensemble prediction.
    view: usize,
    pred_run: usize,
    pred_t_end: f64,
    pred_dose: Option<f64>,
    /// The ensemble prediction and its summary in words.
    pred: Option<Result<(Vec<EnsembleCurve>, String), String>>,
    /// The selected alternative as a project, for the revision and selection it was built at.
    preview: Option<(u64, usize, Result<AltProject, String>)>,
}

impl AltScreen {
    pub fn running(&self) -> bool { self.running.is_some() || !self.queue.is_empty() }

    /// Returns true if the project changed.
    pub fn show(&mut self, ui: &mut egui::Ui, project: &mut Project, info: &ModelInfo, main: Option<Result<Arc<Compiled>, String>>, rev: u64) -> bool {
        if self.starts == 0 { self.starts = 5; }
        self.poll(ui.ctx());
        let mut changed = false;
        self.sel = self.sel.min(project.alternatives.len());
        egui::Panel::left("calib_alt_list").resizable(true).default_size(260.0).min_size(200.0).show(ui, |ui| {
            changed |= self.list(ui, project, info);
        });
        egui::Panel::right("calib_alt_compare").resizable(true).default_size(ui.available_width() * 0.5).min_size(360.0).show(ui, |ui| {
            self.compare_panel(ui, project, info, &main, rev);
        });
        egui::CentralPanel::default().show(ui, |ui| {
            egui::ScrollArea::vertical().id_salt("calib_alt_edit").show(ui, |ui| { changed |= self.editor(ui, project, info, rev); });
        });
        changed
    }

    fn list(&mut self, ui: &mut egui::Ui, project: &mut Project, info: &ModelInfo) -> bool {
        let mut changed = false;
        ui.heading("Models");
        ui.weak("Each is fitted to the same data and compared with the main model.");
        ui.add_space(6.0);
        if ui.selectable_label(self.sel == 0, "Main model (the one in Setup)").clicked() { self.sel = 0; }
        let mut remove = None;
        for (k, a) in project.alternatives.iter_mut().enumerate() {
            ui.horizontal(|ui| {
                changed |= ui.add(Checkbox::new(&mut a.enabled, "").hide_label()).on_hover_text("Include it in Fit all").changed();
                if ui.selectable_label(self.sel == k + 1, &a.name).on_hover_text(a.summary()).clicked() { self.sel = k + 1; }
                if ui.add(Button::new("x").size(ButtonSize::Small).outline()).on_hover_text("Remove this alternative").clicked() { remove = Some(k); }
            });
            ui.weak(format!("    {}", a.summary()));
        }
        if let Some(k) = remove { project.alternatives.remove(k); self.sel = 0; changed = true; }
        ui.add_space(8.0);
        let next = |project: &Project| format!("Model {}", (b'B' + project.alternatives.len() as u8).min(b'Z') as char);
        if ui.add(Button::new("+ Variant of the main model").size(ButtonSize::Small).outline())
            .on_hover_text("The main model with changes: a parameter fixed, a reaction removed").clicked() {
            let name = next(project);
            project.alternatives.push(Alternative::variant(&name));
            self.sel = project.alternatives.len();
            changed = true;
        }
        if ui.add(Button::new("+ A model of its own...").size(ButtonSize::Small).outline())
            .on_hover_text("A rival mechanism: its own Antimony text, starting from a copy of the main model").clicked() {
            let name = next(project);
            project.alternatives.push(Alternative::own_model(&name, &project.model));
            self.sel = project.alternatives.len();
            changed = true;
        }
        let _ = info;
        changed
    }

    fn editor(&mut self, ui: &mut egui::Ui, project: &mut Project, info: &ModelInfo, rev: u64) -> bool {
        let mut changed = false;
        if self.sel == 0 {
            ui.heading("Main model");
            ui.label("The model set up in Setup, with its data, connections and parameters. Every alternative is fitted to the same data and compared with it.");
            let ticked: Vec<&str> = project.params.iter().filter(|p| p.estimate && !p.generated()).map(|p| p.id.as_str()).collect();
            ui.weak(format!("Estimated: {}.", if ticked.is_empty() { "nothing ticked yet".to_string() } else { ticked.join(", ") }));
            let mut changed = false;
            if ticked.is_empty() {
                ui.add_space(6.0);
                if ui.add(Button::new("Tick what the data can inform (Suggest)").size(ButtonSize::Small).outline())
                    .on_hover_text("The same as Suggest in the Fit workspace; the alternatives follow these ticks by name").clicked() {
                    if let Ok(s) = calib_core::suggest_pick(project, info) {
                        for (id, _) in &s.picked { if let Some(p) = project.params.iter_mut().find(|p| &p.id == id) { p.estimate = true; } }
                        changed = true;
                    }
                }
            }
            return changed;
        }
        let k = self.sel - 1;
        let reactions = reaction_ids(&info.sbml);
        {
            let a = &mut project.alternatives[k];
            ui.horizontal(|ui| {
                ui.label("Name");
                changed |= ui.add(egui::TextEdit::singleline(&mut a.name).desired_width(220.0)).changed();
                changed |= ui.add(Checkbox::new(&mut a.enabled, "Include in Fit all")).changed();
            });
            ui.add_space(6.0);
            if a.is_variant() {
                ui.strong("Changes to the main model");
                let mut remove = None;
                for (j, e) in a.edits.iter_mut().enumerate() {
                    ui.horizontal(|ui| {
                        match e {
                            Edit::Fix { id, value } => {
                                egui::ComboBox::from_id_salt(("calib_alt_fix", k, j)).selected_text(id.as_str()).show_ui(ui, |ui| {
                                    for (p, v) in &info.params { if ui.selectable_label(id == p, p).clicked() { (*id, *value) = (p.clone(), *v); changed = true; } }
                                });
                                ui.label("fixed at");
                                let sp = (value.abs() * 0.01).max(1e-3);
                                changed |= ui.add(egui::DragValue::new(value).speed(sp).update_while_editing(false)
                                    .custom_formatter(|v, _| num(v))).changed();
                                ui.weak("(0 switches its term off)");
                            }
                            Edit::Remove { reaction } => {
                                ui.label("reaction");
                                egui::ComboBox::from_id_salt(("calib_alt_rm", k, j)).selected_text(reaction.as_str()).show_ui(ui, |ui| {
                                    for r in &reactions { if ui.selectable_label(reaction == r, r).clicked() { *reaction = r.clone(); changed = true; } }
                                });
                                ui.label("removed");
                            }
                        }
                        if ui.add(Button::new("x").size(ButtonSize::Small).outline()).clicked() { remove = Some(j); }
                    });
                }
                if let Some(j) = remove { a.edits.remove(j); changed = true; }
                ui.horizontal(|ui| {
                    if ui.add(Button::new("+ Fix a parameter").size(ButtonSize::Small).outline()).clicked() {
                        if let Some((p, v)) = info.params.iter().find(|(p, _)| !a.edits.iter().any(|e| matches!(e, Edit::Fix { id, .. } if id == p))) {
                            a.edits.push(Edit::Fix { id: p.clone(), value: *v });
                            changed = true;
                        }
                    }
                    if !reactions.is_empty() && ui.add(Button::new("+ Remove a reaction").size(ButtonSize::Small).outline()).clicked() {
                        a.edits.push(Edit::Remove { reaction: reactions[0].clone() });
                        changed = true;
                    }
                });
            } else {
                ui.horizontal(|ui| {
                    ui.strong("Its own model");
                    if ui.add(Button::new("Open Antimony file...").size(ButtonSize::Small).outline()).clicked() {
                        if let Some(path) = rfd::FileDialog::new().add_filter("Antimony", &["ant", "txt", "antimony"]).pick_file() {
                            if let Ok(t) = std::fs::read_to_string(path) { a.model = t; changed = true; }
                        }
                    }
                });
                let r = ui.add(egui::TextEdit::multiline(&mut a.model).code_editor().desired_width(f32::INFINITY).desired_rows(14));
                crate::text_context_menu(&r, &a.model, true);
                changed |= r.changed();
            }
        }
        // the alternative as a project: what differs from the main one, its connections and parameters
        if changed || !matches!(&self.preview, Some((r, s, _)) if *r == rev && *s == self.sel) {
            self.preview = Some((rev, self.sel, alt_project(project, info, &project.alternatives[k])));
        }
        ui.add_space(10.0);
        let Some((_, _, built)) = &self.preview else { return changed };
        let ap = match built {
            Err(e) => { ui.colored_label(ui.visuals().error_fg_color, e); return changed; }
            Ok(ap) => ap,
        };
        ui.strong("What differs from the main project");
        if ap.notes.is_empty() { ui.weak("Nothing else: the same data and connections, and the parameters follow the main model's settings."); }
        for n in &ap.notes { ui.label(format!("- {n}")); }
        changed |= connections(ui, project, k, ap);
        ui.add_space(10.0);
        ui.strong("Its parameters");
        ui.weak("Settings follow the main model's by name; a change here is kept for this alternative only.");
        changed |= params(ui, project, k, ap);
        changed
    }

    fn compare_panel(&mut self, ui: &mut egui::Ui, project: &Project, info: &ModelInfo, main: &Option<Result<Arc<Compiled>, String>>, rev: u64) {
        ui.heading("Compare");
        ui.horizontal(|ui| {
            ui.label("Starts per model");
            ui.add_enabled(!self.running(), egui::DragValue::new(&mut self.starts).range(1..=200)).on_hover_text("Several starts per model: a comparison is no better than its worst fit");
            if self.running() {
                if ui.add(Button::new("Stop").size(ButtonSize::Small).outline()).clicked() {
                    self.queue.clear();
                    if let Some((_, j)) = &self.running { j.cancel(); }
                }
            } else if ui.add(Button::new("Fit all").accent(Accent::Blue)).on_hover_text("Fit the main model and every included alternative").clicked() {
                self.fit_all(ui.ctx(), project, info, main, rev);
            }
        });
        if let Some((p, j)) = &self.running {
            let pr = &j.progress;
            let (d, t) = (pr.starts_done.load(std::sync::atomic::Ordering::Relaxed), pr.starts_total.load(std::sync::atomic::Ordering::Relaxed));
            ui.weak(format!("Fitting {}: start {d} of {t}; {} more to go.", p.name, self.queue.len()));
        }
        for f in &self.failed { ui.colored_label(ui.visuals().error_fg_color, f); }
        let Some(cmp) = &self.comparison else {
            if !self.running() { ui.weak("Press Fit all to fit every model to the data and compare them."); }
            return;
        };
        if self.fitted_rev != rev { ui.colored_label(ui.visuals().warn_fg_color, "The models or the setup changed since these fits. Fit all again to update them."); }
        let cmp = match cmp {
            Err(e) => { ui.colored_label(ui.visuals().warn_fg_color, e); return; }
            Ok(c) => c,
        };
        ui.add_space(6.0);
        ui.label(egui::RichText::new(&cmp.verdict).strong());
        for w in &cmp.warnings { ui.colored_label(ui.visuals().warn_fg_color, w); }
        ui.add_space(6.0);
        egui::Grid::new("calib_alt_table").striped(true).num_columns(7).spacing([16.0, 6.0]).show(ui, |ui| {
            ui.strong("Model");
            ui.strong("Estimated").on_hover_text("Estimated values: parameters and error levels");
            ui.strong("-log L");
            ui.strong("AICc").on_hover_text("Akaike information criterion for small samples: fit against the number of estimated values. Lower is better.");
            ui.strong("Delta").on_hover_text("AICc above the best model's: under 2 no real difference, over 10 decisive");
            ui.strong("Weight").on_hover_text("Akaike weight: the support for each model among those compared");
            ui.strong("Not determined").on_hover_text("Parameters the data do not determine");
            ui.end_row();
            for r in &cmp.rows {
                ui.label(&r.name);
                ui.label(r.k.to_string());
                ui.label(num(r.nllh));
                ui.label(num(r.aicc));
                ui.label(format!("{:.1}", r.delta));
                ui.label(format!("{:.0}%", 100.0 * r.weight));
                ui.label(r.not_determined.to_string());
                ui.end_row();
            }
        });
        ui.add_space(8.0);
        let weights: Vec<(String, f64)> = cmp.rows.iter().map(|r| (r.name.clone(), r.weight)).collect();
        ui.horizontal(|ui| {
            ui.selectable_value(&mut self.view, 0, "Fits").on_hover_text("Each model's fit over the data");
            ui.selectable_value(&mut self.view, 1, "Ensemble prediction").on_hover_text("A prediction averaged over the models by their weights, with a band that includes their disagreement");
        });
        if self.view == 1 { self.ensemble_view(ui, project, &weights); return; }
        // the fits over the data, one data set at a time
        let names: Vec<String> = project.datasets.iter().map(|d| d.name.clone()).collect();
        self.plot_ds = self.plot_ds.min(names.len().saturating_sub(1));
        if names.len() > 1 {
            egui::ComboBox::from_id_salt("calib_alt_ds").selected_text(&names[self.plot_ds]).show_ui(ui, |ui| {
                for (i, n) in names.iter().enumerate() { ui.selectable_value(&mut self.plot_ds, i, n); }
            });
        }
        let mut data = vec![];
        let mut models = vec![];
        let mut axis = None;
        for d in &self.done {
            if let Ok((ps, _, x)) = plots::dataset_plots(&d.compiled, self.plot_ds, &d.summary.theta) {
                if data.is_empty() { data = ps.iter().map(|s| plots::PlotSeries { name: s.name.clone(), data: s.data.clone(), sd: s.sd.clone(), curve: vec![] }).collect(); axis = Some(x); }
                models.push((d.name.clone(), ps));
            }
        }
        if let Some(x) = axis { plots::compare_plot(ui, "calib_alt_plot", ui.available_height().max(220.0), &data, &models, &x, "concentration"); }
    }

    /// The ensemble prediction: a run, until when, at which dose; the weighted mean of the models' predictions with
    /// a band from their own uncertainty and their spread.
    fn ensemble_view(&mut self, ui: &mut egui::Ui, project: &Project, weights: &[(String, f64)]) {
        let Some(main) = self.done.first() else { return };
        let c = main.compiled.clone();
        if c.runs.is_empty() { ui.label("Nothing to predict."); return; }
        let names: Vec<String> = project.datasets.iter().map(|d| d.name.clone()).collect();
        self.pred_run = self.pred_run.min(c.runs.len() - 1);
        if self.pred_t_end <= 0.0 {
            let tmax = c.series.iter().flat_map(|s| s.points.iter().map(|p| p[0])).filter(|t| t.is_finite()).fold(0.0, f64::max);
            self.pred_t_end = if tmax > 0.0 { 2.0 * tmax } else { 10.0 };
        }
        ui.weak("Each model predicts the run; the predictions are averaged by the models' weights. The band adds each model's own uncertainty to how far the models disagree.");
        let mut changed = false;
        ui.horizontal(|ui| {
            ui.label("Run");
            egui::ComboBox::from_id_salt("calib_alt_run").selected_text(c.run_name(self.pred_run, &names)).width(200.0).show_ui(ui, |ui| {
                for k in 0..c.runs.len() { if ui.selectable_value(&mut self.pred_run, k, c.run_name(k, &names)).changed() { self.pred_dose = None; changed = true; } }
            });
            ui.label("until time");
            changed |= ui.add(egui::DragValue::new(&mut self.pred_t_end).speed(0.5).range(1e-6..=1e9).custom_formatter(|v, _| num(v))).changed();
            if let Some((name, _, _, d)) = &c.runs[self.pred_run].input {
                let mut v = self.pred_dose.unwrap_or(*d);
                ui.label(format!("with {name} ="));
                let sp = (v.abs() * 0.01).max(1e-3);
                if ui.add(egui::DragValue::new(&mut v).speed(sp).custom_formatter(|v, _| num(v))).changed() { self.pred_dose = Some(v); changed = true; }
            }
            if ui.add(Button::new("Predict").accent(Accent::Blue).size(ButtonSize::Small)).clicked() {
                let quick: Vec<Option<Vec<f64>>> = self.done.iter().map(|d| d.compiled.quick(&d.summary.theta).ok().map(|q| q.cov)).collect();
                let members: Vec<Member> = self.done.iter().zip(&quick).map(|(d, q)| Member {
                    name: &d.name, weight: weights.iter().find(|w| w.0 == d.name).map_or(0.0, |w| w.1),
                    compiled: &d.compiled, theta: &d.summary.theta, cov: q.as_deref(),
                }).collect();
                self.pred = Some(ensemble_predict(&members, self.pred_run, self.pred_t_end, self.pred_dose).map(|cs| { let s = ensemble_summary(&cs); (cs, s) }));
            }
        });
        if changed { self.pred = None; }
        match &self.pred {
            None => { ui.weak("Choose the run and press Predict."); }
            Some(Err(e)) => { ui.colored_label(ui.visuals().error_fg_color, e); }
            Some(Ok((curves, summary))) => {
                ui.label(egui::RichText::new(summary).strong());
                // the run's data, by column
                let r = &c.runs[self.pred_run];
                let data: Vec<(String, Vec<[f64; 2]>)> = c.series.iter().filter(|s| s.dataset == r.dataset && s.run == r.label && self.pred_dose.is_none())
                    .map(|s| (s.column.clone(), s.points.clone())).collect();
                plots::ensemble_plot(ui, "calib_alt_ensemble", ui.available_height().max(220.0), curves, &data);
            }
        }
    }

    fn fit_all(&mut self, ctx: &egui::Context, project: &Project, info: &ModelInfo, main: &Option<Result<Arc<Compiled>, String>>, rev: u64) {
        (self.done, self.failed, self.comparison, self.queue, self.pred) = (vec![], vec![], None, vec![], None);
        match main {
            Some(Ok(c)) => self.queue.push(Planned { name: "Main model".into(), compiled: c.clone() }),
            Some(Err(e)) => self.failed.push(format!("Main model: {e}")),
            None => self.failed.push("Main model: Setup still has red items.".into()),
        }
        if !project.params.iter().any(|p| p.estimate && !p.nuisance()) { self.failed.push("Main model: tick the parameters to estimate in the Fit workspace first.".into()); }
        for a in project.alternatives.iter().filter(|a| a.enabled) {
            match alt_project(project, info, a).and_then(|ap| calib_core::compile(&ap.project, &ap.info)) {
                Ok(c) => self.queue.push(Planned { name: a.name.clone(), compiled: Arc::new(c) }),
                Err(e) => self.failed.push(format!("{}: {e}", a.name)),
            }
        }
        (self.fitted_rev, self.settings) = (rev, project.fit.clone());
        self.queue.reverse();
        self.next(ctx);
    }

    fn next(&mut self, ctx: &egui::Context) {
        let Some(p) = self.queue.pop() else { self.finish(); return };
        self.seed += 1;
        let mut cfg = self.settings.config(self.seed);
        cfg.starts = self.starts;
        let wake = ctx.clone();
        let job = FitJob::spawn(p.compiled.problem.clone(), p.compiled.start_theta(), cfg, move || wake.request_repaint());
        self.running = Some((p, job));
    }

    fn poll(&mut self, ctx: &egui::Context) {
        let Some((_, job)) = &mut self.running else { return };
        ctx.request_repaint_after(Duration::from_millis(150));
        for e in job.poll() {
            match e {
                FitEvent::Finished(s) => {
                    let (p, _) = self.running.take().unwrap();
                    self.done.push(Done { name: p.name, compiled: p.compiled, summary: s });
                    self.next(ctx);
                    return;
                }
                FitEvent::Failed(m) => {
                    let (p, _) = self.running.take().unwrap();
                    self.failed.push(format!("{}: the fit failed: {m}", p.name));
                    self.next(ctx);
                    return;
                }
                _ => {}
            }
        }
    }

    fn finish(&mut self) {
        self.running = None;
        if self.done.is_empty() { return; }
        let fits: Vec<ModelFit> = self.done.iter().map(|d| ModelFit::of(&d.name, &d.compiled, &d.summary)).collect();
        self.comparison = Some(compare(&fits));
    }
}

/// The columns connected differently in the alternative, each with a choice of its species or leaving it out.
fn connections(ui: &mut egui::Ui, project: &mut Project, k: usize, ap: &AltProject) -> bool {
    let mut changed = false;
    let species = ap.info.species_ids();
    for (d, ad) in project.datasets.clone().iter().zip(&ap.project.datasets) {
        for (c, ac) in d.columns.iter().zip(&ad.columns).filter(|(c, _)| c.role == Role::Measured) {
            let same = ac.role == Role::Measured && ac.target == c.target;
            if same { continue; }
            ui.horizontal(|ui| {
                ui.label(format!("{}: column {} is", d.name, c.name));
                let shown = if ac.role == Role::Measured { ac.target.clone() } else { "(left out)".into() };
                egui::ComboBox::from_id_salt(("calib_alt_conn", k, d.name.clone(), c.name.clone())).selected_text(shown).show_ui(ui, |ui| {
                    let alt = &mut project.alternatives[k];
                    let mut set = |t: &str| {
                        alt.connections.retain(|o| !(o.0 == d.name && o.1 == c.name));
                        alt.connections.push((d.name.clone(), c.name.clone(), t.to_string()));
                    };
                    for s in &species { if ui.selectable_label(false, s).clicked() { set(s); changed = true; } }
                    if ui.selectable_label(false, "(left out)").clicked() { set(""); changed = true; }
                });
            });
        }
    }
    changed
}

/// The alternative's model parameters: tick, initial guess and range; a change is kept as its own setting.
fn params(ui: &mut egui::Ui, project: &mut Project, k: usize, ap: &AltProject) -> bool {
    let mut changed = false;
    egui::Grid::new(("calib_alt_params", k)).striped(true).num_columns(6).spacing([14.0, 6.0]).show(ui, |ui| {
        for h in ["Est", "Parameter", "Initial guess", "Lower", "Upper", ""] { ui.strong(h); }
        ui.end_row();
        for q in ap.project.params.iter().filter(|q| !q.generated()) {
            let mut s: ParamSetting = q.clone();
            let own = project.alternatives[k].params.iter().any(|o| o.id == q.id);
            let new = !project.params.iter().any(|m| m.id == q.id);
            let mut edited = false;
            edited |= ui.add(Checkbox::new(&mut s.estimate, "").hide_label()).changed();
            ui.label(&s.id);
            for v in [&mut s.start, &mut s.lower, &mut s.upper] {
                let sp = (v.abs() * 0.01).max(1e-6);
                edited |= ui.add_sized([84.0, 24.0], egui::DragValue::new(v).speed(sp).update_while_editing(false).custom_formatter(|v, _| num(v))).changed();
            }
            ui.horizontal(|ui| {
                if new { ui.weak("new in this model"); }
                if own && ui.add(Button::new("Reset").size(ButtonSize::Small).outline()).on_hover_text("Back to the main model's setting").clicked() {
                    project.alternatives[k].params.retain(|o| o.id != q.id);
                    changed = true;
                }
            });
            ui.end_row();
            if edited {
                let a = &mut project.alternatives[k];
                a.params.retain(|o| o.id != s.id);
                a.params.push(s);
                changed = true;
            }
        }
    });
    changed
}
