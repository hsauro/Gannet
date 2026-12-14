//! Setup: a rail with three steps (Model, Data, Connect data to model), each with a status, and the selected
//! step's screen. What the Connect step shows grows with the data: column lines always; conditions from two data
//! sets on; input, group and start/read-out lines when the data have inputs or groups.

use crate::plots::{self, PlotSeries, XAxis};
use crate::{Editor, level_color, num, series_color};
use calib_core::data::{match_name, match_species};
use calib_core::{Compiled, CondSetting, TimedChange, Dataset, GroupSetting, Issue, Level, Measure, ModelInfo, NoiseChoice, Project, ReadOut, Role, StartChoice, Step};
use elegance::{Button, ButtonSize, Checkbox};
use std::sync::Arc;

pub struct Setup {
    pub(crate) step: Step,
    /// Set by the Model step's "Compare with other models..." link; the screens open Alternatives.
    pub(crate) open_alternatives: bool,
    /// Set by an offer of a guide; the screens start it.
    pub(crate) start_guide: Option<crate::guide::GuideKind>,
    /// a host command asked for from the start panel (open, ex0, ex1)
    pub(crate) host_request: Option<&'static str>,
    /// No offers of a guide: one is being followed, or the guides are turned off.
    pub(crate) no_guide_offer: bool,
    /// Selected data set (Data and Connect).
    sel: usize,
    paste_open: bool,
    paste_text: String,
    paste_name: String,
    message: Option<String>,
    sim_end: f64,
    sim: Option<Result<Vec<(String, Vec<[f64; 2]>)>, String>>,
    /// Data sets whose conditions list is open (Change...).
    cond_open: Vec<usize>,
}

impl Default for Setup {
    fn default() -> Self {
        Setup { step: Step::Model, open_alternatives: false, start_guide: None, host_request: None, no_guide_offer: false, sel: 0, paste_open: false, paste_text: String::new(), paste_name: "Pasted data".into(), message: None,
                sim_end: 10.0, sim: None, cond_open: vec![] }
    }
}

// the steps named by what to do in them, so a newcomer sees where to begin
const STEPS: [(Step, &str); 3] = [(Step::Model, "1  Model"), (Step::Data, "2  Data"), (Step::Connect, "3  Connect data to model")];

/// What Setup needs besides the project.
pub struct SetupCtx<'a> {
    pub info: &'a Result<ModelInfo, String>,
    pub issues: &'a [Issue],
    pub compiled: Option<Result<Arc<Compiled>, String>>,
    /// Each data set's share of the total error at the last fit, in percent.
    pub shares: &'a [(usize, f64)],
}

impl Setup {
    /// Returns true if the project changed.
    pub fn show(&mut self, ui: &mut egui::Ui, project: &mut Project, cx: SetupCtx, editor: Editor) -> bool {
        if self.step == Step::Fit { self.step = Step::Model; }
        let not_started = [project.model.trim().is_empty(), project.datasets.is_empty(), project.datasets.is_empty()];
        let compile_err = match &cx.compiled { Some(Err(e)) => Some(e.clone()), _ => None };
        egui::Panel::left("calib_rail").resizable(false).default_size(250.0).show(ui, |ui| self.rail(ui, cx.issues, not_started, compile_err.as_deref()));
        let mut changed = false;
        egui::CentralPanel::default().show(ui, |ui| {
            changed = match self.step {
                Step::Model => self.model(ui, project, cx.info, editor),
                Step::Data => self.data(ui, project, cx.info, cx.shares),
                _ => self.connect(ui, project, cx.info, cx.compiled, cx.shares),
            };
        });
        changed
    }

    fn rail(&mut self, ui: &mut egui::Ui, issues: &[Issue], not_started: [bool; 3], compile_err: Option<&str>) {
        ui.add_space(8.0);
        // what the rail is for: the labels alone did not say what to do
        ui.strong("Set up the fit");
        ui.weak("Three steps, in order. Click a step to work on it.");
        ui.add_space(8.0);
        const WHAT: [&str; 3] = ["The model to fit: write it, or open a model file.",
                                 "Your measurements: import a table or paste one.",
                                 "Usually done for you: columns named like the model's quantities connect themselves. \
                                  Look here when they are not, or to say what each experiment set."];
        for (k, (step, label)) in STEPS.into_iter().enumerate() {
            let mut worst = issues.iter().filter(|i| i.step == step).map(|i| i.level).max();
            if step == Step::Connect && compile_err.is_some() { worst = Some(Level::Error); }
            let color = match worst {
                _ if not_started[k] => ui.visuals().weak_text_color(),
                Some(Level::Error) => ui.visuals().error_fg_color,
                Some(Level::Warning) => ui.visuals().warn_fg_color,
                _ => egui::Color32::from_rgb(0x3f, 0xb9, 0x50),
            };
            ui.horizontal(|ui| {
                let (r, _) = ui.allocate_exact_size(egui::vec2(10.0, 10.0), egui::Sense::hover());
                ui.painter().circle_filled(r.center(), 5.0, color);
                if ui.selectable_label(self.step == step, egui::RichText::new(label).size(15.0)).clicked() { self.step = step; }
            });
            ui.horizontal(|ui| { ui.add_space(22.0); ui.add(egui::Label::new(egui::RichText::new(WHAT[k]).small().weak()).wrap()); });
            ui.add_space(8.0);
        }
        ui.weak("Dots: grey not started, green done, amber worth a look, red needs fixing. When the dots are green, \
            press Fit at the top to estimate the parameters.");
        ui.add_space(4.0);
        ui.separator();
        egui::ScrollArea::vertical().id_salt("calib_rail_issues").show(ui, |ui| {
            let mine: Vec<&Issue> = issues.iter().filter(|i| i.step == self.step).collect();
            if let (Step::Connect, Some(e)) = (self.step, compile_err) { ui.colored_label(ui.visuals().error_fg_color, format!("The problem cannot be built: {e}")); }
            else if mine.is_empty() { ui.weak("Nothing to fix here."); }
            for i in mine { ui.colored_label(level_color(ui, i.level), &i.text); ui.add_space(4.0); }
        });
    }

    // -------------------------------------------------------------- Model

    fn model(&mut self, ui: &mut egui::Ui, project: &mut Project, info: &Result<ModelInfo, String>, editor: Editor) -> bool {
        let mut changed = false;
        egui::Panel::right("calib_model_side").resizable(true).default_size(420.0).min_size(300.0).show(ui, |ui| {
            egui::ScrollArea::vertical().id_salt("calib_model_side_scroll").show(ui, |ui| self.model_side(ui, project, info));
        });
        egui::CentralPanel::default().show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.heading("Model");
                ui.add_space(12.0);
                // the first thing to press on an empty start screen: filled, as Import data file... is on Data
                if ui.add(Button::new("Open model file...").size(ButtonSize::Small)).on_hover_text("An Antimony file (.ant, .txt)").clicked() {
                    if let Some(path) = rfd::FileDialog::new().add_filter("Antimony", &["ant", "txt", "antimony"]).pick_file() {
                        match std::fs::read_to_string(&path) {
                            Ok(t) => { project.model = t; changed = true; }
                            Err(e) => self.message = Some(format!("{}: {e}", path.display())),
                        }
                    }
                }
                // the way to alternative models: quiet, for those who want it, and only once there is a model
                if info.is_ok() { ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    // before any alternative exists, the same way in with a guide
                    if project.alternatives.is_empty() && !self.no_guide_offer
                        && ui.add(egui::Link::new(egui::RichText::new("(step by step)").small()))
                            .on_hover_text("Open the guide that walks you through comparing two models").clicked() {
                        self.start_guide = Some(crate::guide::GuideKind::CompareTwo);
                    }
                    if ui.add(egui::Link::new(egui::RichText::new("Compare with other models...").small()))
                        .on_hover_text("Fit other models (variants of this one, or rival mechanisms) to the same data and compare them").clicked() {
                        self.open_alternatives = true;
                    }
                }); }
            });
            if let Some(m) = &self.message { ui.colored_label(ui.visuals().warn_fg_color, m); }
            ui.add_space(4.0);
            egui::ScrollArea::vertical().id_salt("calib_editor_scroll").show(ui, |ui| { changed |= editor(ui, &mut project.model); });
        });
        if changed { self.sim = None; }
        changed
    }

    fn model_side(&mut self, ui: &mut egui::Ui, project: &Project, info: &Result<ModelInfo, String>) {
        let info = match info {
            Ok(i) => i,
            Err(_) if project.model.trim().is_empty() && project.datasets.is_empty() => {
                // a blank project: one place that says where to start, so the File menu's Open, the examples and
                // the steps' own buttons are not a puzzle
                ui.heading("Where to start");
                ui.add_space(6.0);
                ui.strong("A new calibration");
                ui.label("Open your model with Open model file... at the top, or write it in Antimony in the editor. \
                    Then go on to step 2, Data.");
                ui.add_space(10.0);
                ui.strong("A project you saved before");
                if ui.add(Button::new("Open a saved project...").size(ButtonSize::Small).outline()).on_hover_text("A .calib file").clicked() {
                    self.host_request = Some("open");
                }
                ui.add_space(10.0);
                ui.strong("See how it works");
                ui.horizontal(|ui| {
                    if ui.add(Button::new("Example: time course").size(ButtonSize::Small).outline()).clicked() { self.host_request = Some("ex0"); }
                    if ui.add(Button::new("Example: dose response").size(ButtonSize::Small).outline()).clicked() { self.host_request = Some("ex1"); }
                });
                ui.add_space(10.0);
                ui.weak("Have a PEtab problem? Use File > Import PEtab...");
                if !self.no_guide_offer {
                    ui.add_space(8.0);
                    ui.weak("Or follow a guide, step by step:");
                    for k in crate::guide::GuideKind::ALL {
                        if ui.link(k.task()).clicked() { self.start_guide = Some(k); }
                    }
                }
                return;
            }
            Err(e) => {
                ui.colored_label(ui.visuals().error_fg_color, "The model has errors:");
                ui.label(egui::RichText::new(e).monospace());
                return;
            }
        };
        ui.colored_label(egui::Color32::from_rgb(0x3f, 0xb9, 0x50),
                         format!("Model OK: {} species, {} parameters that can be estimated.", info.species.len(), info.params.len()));
        if calib_core::model::is_sbml(&project.model) {
            ui.weak("This model is SBML (from a PEtab import). It is fitted as it is; to work on it as Antimony, open it in Hwacha.");
        }
        ui.add_space(8.0);
        ui.strong("Quick simulation");
        ui.horizontal(|ui| {
            ui.label("End time");
            ui.add(egui::DragValue::new(&mut self.sim_end).speed(0.5).range(1e-6..=1e9).custom_formatter(|v, _| crate::num(v)));
            if ui.add(Button::new("Simulate").size(ButtonSize::Small)).clicked() || self.sim.is_none() {
                self.sim = Some(info.simulate(self.sim_end, 300).map(|(t, cols)| {
                    cols.into_iter().map(|(id, v)| (id, t.iter().zip(v).map(|(&x, y)| [x, y]).collect())).collect()
                }));
            }
        });
        match &self.sim {
            Some(Ok(s)) => plots::line_plot(ui, "calib_quick_sim", 240.0, s),
            Some(Err(e)) => { ui.colored_label(ui.visuals().error_fg_color, format!("Simulation failed: {e}")); }
            None => {}
        }
        ui.add_space(8.0);
        egui::CollapsingHeader::new(format!("Species ({})", info.species.len())).default_open(true).show(ui, |ui| {
            egui::Grid::new("calib_species").striped(true).show(ui, |ui| {
                for (id, v) in &info.species { ui.label(id); ui.label(num(*v)); ui.end_row(); }
            });
        });
        egui::CollapsingHeader::new(format!("Parameters ({})", info.params.len())).default_open(true).show(ui, |ui| {
            egui::Grid::new("calib_model_params").striped(true).show(ui, |ui| {
                for (id, v) in &info.params { ui.label(id); ui.label(num(*v)); ui.end_row(); }
            });
        });
    }

    // -------------------------------------------------------------- Data

    fn data(&mut self, ui: &mut egui::Ui, project: &mut Project, info: &Result<ModelInfo, String>, shares: &[(usize, f64)]) -> bool {
        let mut changed = false;
        let species = info.as_ref().map(|i| i.species_ids()).unwrap_or_default();
        let params = info.as_ref().map(|i| i.param_ids()).unwrap_or_default();
        ui.horizontal(|ui| {
            ui.heading("Data");
            ui.add_space(12.0);
            if ui.add(Button::new("Import data file...").size(ButtonSize::Small)).on_hover_text("A CSV or TSV table").clicked() {
                if let Some(path) = rfd::FileDialog::new().add_filter("Data table", &["csv", "tsv", "txt", "dat"]).pick_file() {
                    let name = path.file_stem().map_or("Data".into(), |s| s.to_string_lossy().to_string());
                    let src = path.file_name().map_or(String::new(), |s| s.to_string_lossy().to_string());
                    match std::fs::read_to_string(&path).map_err(|e| e.to_string()).and_then(|t| Dataset::parse(&t, &name, &src)) {
                        Ok(mut d) => { d.guess_roles(&species, &params); project.datasets.push(d); self.sel = project.datasets.len() - 1; changed = true; self.message = None; }
                        Err(e) => self.message = Some(format!("{src}: {e}")),
                    }
                }
            }
            if ui.add(Button::new("Paste...").size(ButtonSize::Small).outline()).clicked() { self.paste_open = true; }
        });
        if let Some(m) = &self.message { ui.colored_label(ui.visuals().warn_fg_color, m); }
        changed |= self.paste_window(ui, project, &species, &params);
        if project.datasets.is_empty() {
            ui.add_space(24.0);
            ui.label("Import a CSV or TSV file, or paste a table. The first row names the columns.");
            ui.weak("Columns named like model species are connected automatically; a column named time (or t) is the time.");
            ui.weak("A column that sets an amount (a dose, an inhibitor) is an Input: each distinct value becomes a run.");
            return changed;
        }
        self.sel = self.sel.min(project.datasets.len() - 1);
        if project.datasets.len() >= 2 { changed |= self.dataset_list(ui, project, "calib_data_list", shares); }
        let d = &mut project.datasets[self.sel];
        let mut remove = false;
        egui::Panel::bottom("calib_data_preview").resizable(true).default_size(260.0).show(ui, |ui| {
            let (label, pts) = calib_core::compile::preview_points(d);
            // doses on a log axis when they span a wide range, as the fit plot shows them
            let xs: Vec<f64> = pts.iter().flat_map(|s| s.1.iter().map(|p| p[0])).collect();
            let (lo, hi) = (xs.iter().copied().fold(f64::INFINITY, f64::min), xs.iter().copied().fold(0.0, f64::max));
            let log = label != "time" && lo > 0.0 && hi / lo >= 20.0;
            let series: Vec<PlotSeries> = pts.into_iter().map(|(n, p)| PlotSeries { sd: vec![None; p.len()], name: n, data: p, curve: vec![], band: vec![] }).collect();
            let _ = plots::fit_plot(ui, "calib_data_plot", ui.available_height(), &series, &XAxis { label, log }, "value");
        });
        egui::CentralPanel::default().show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label("Name");
                changed |= ui.add(egui::TextEdit::singleline(&mut d.name).desired_width(200.0)).changed();
                ui.weak(format!("from {} - {} rows - {} values", d.source, d.n_rows(), d.n_values()));
                if ui.add(Button::new("Remove data set").size(ButtonSize::Small).outline()).clicked() { remove = true; }
            });
            if d.columns.iter().any(|c| c.guessed) { ui.weak("Roles were guessed from the column names. Check them in the second row."); }
            ui.add_space(4.0);
            changed |= role_grid(ui, d, &species, &params);
        });
        if remove {
            project.datasets.remove(self.sel);
            self.cond_open.clear();
            self.sel = self.sel.saturating_sub(1);
            changed = true;
        }
        changed
    }

    fn paste_window(&mut self, ui: &mut egui::Ui, project: &mut Project, species: &[String], params: &[String]) -> bool {
        let mut changed = false;
        let mut open = self.paste_open;
        egui::Window::new("Paste data").open(&mut open).default_size([520.0, 360.0]).show(ui.ctx(), |ui| {
            ui.label("Paste a table with a header row (comma, tab or semicolon separated).");
            ui.horizontal(|ui| { ui.label("Name"); ui.text_edit_singleline(&mut self.paste_name); });
            egui::ScrollArea::vertical().max_height(240.0).show(ui, |ui| {
                let r = ui.add(egui::TextEdit::multiline(&mut self.paste_text).code_editor().desired_rows(12).desired_width(f32::INFINITY));
                crate::text_context_menu(&r, &self.paste_text, true);
            });
            if ui.add(Button::new("Add data set")).clicked() {
                match Dataset::parse(&self.paste_text, &self.paste_name, "pasted") {
                    Ok(mut d) => {
                        d.guess_roles(species, params);
                        project.datasets.push(d);
                        self.sel = project.datasets.len() - 1;
                        (self.paste_open, self.paste_text, changed, self.message) = (false, String::new(), true, None);
                    }
                    Err(e) => self.message = Some(e),
                }
            }
        });
        self.paste_open &= open;
        changed
    }

    /// The data set list (shown from two data sets on): tick to include, click to select; what was different in
    /// each, and its share of the total error after a fit.
    fn dataset_list(&mut self, ui: &mut egui::Ui, project: &mut Project, id: &str, shares: &[(usize, f64)]) -> bool {
        let mut changed = false;
        let summaries = calib_core::condition_summaries(project);
        egui::Panel::left(id).resizable(true).default_size(230.0).show(ui, |ui| {
            ui.strong("Data sets");
            ui.add_space(4.0);
            for (i, d) in project.datasets.iter_mut().enumerate() {
                ui.horizontal(|ui| {
                    changed |= ui.add(Checkbox::new(&mut d.enabled, "").hide_label()).on_hover_text("Include in the fit").changed();
                    if ui.selectable_label(self.sel == i, &d.name).clicked() { self.sel = i; }
                    ui.weak(format!("{}", d.n_values())).on_hover_text("measured values");
                });
                ui.horizontal(|ui| {
                    ui.add_space(28.0);
                    ui.weak(&summaries[i]);
                    if let Some((_, s)) = shares.iter().find(|s| s.0 == i) {
                        let t = format!("{s:.0}% of the error");
                        if *s > 80.0 && shares.len() > 1 { ui.colored_label(ui.visuals().warn_fg_color, t).on_hover_text("This data set dominates the fit."); }
                        else { ui.weak(t); }
                    }
                });
                ui.add_space(2.0);
            }
        });
        changed
    }

    // -------------------------------------------------------------- Connect

    fn connect(&mut self, ui: &mut egui::Ui, project: &mut Project, info: &Result<ModelInfo, String>, compiled: Option<Result<Arc<Compiled>, String>>,
               shares: &[(usize, f64)]) -> bool {
        let mut changed = false;
        let species = info.as_ref().map(|i| i.species_ids()).unwrap_or_default();
        // each quantity a condition can set, with its value in the model (a new condition starts from it)
        let settable: Vec<(String, String, f64)> = info.as_ref().map(|i| i.settable().into_iter().map(|(id, l)| { let v = i.value_of(&id).unwrap_or(0.0); (id, l, v) }).collect()).unwrap_or_default();
        ui.heading("Connect data to model");
        if project.datasets.is_empty() { ui.label("Import data first (step 2)."); return false; }
        self.sel = self.sel.min(project.datasets.len() - 1);
        let several = project.datasets.len() >= 2;
        if several { changed |= self.dataset_list(ui, project, "calib_connect_list", shares); }
        let names: Vec<String> = project.datasets.iter().map(|d| d.name.clone()).collect();
        let sel = self.sel;
        egui::Panel::right("calib_connect_preview").resizable(true).default_size(ui.available_width() * 0.45).show(ui, |ui| {
            ui.strong("The model at the initial guesses, over the data");
            match compiled {
                None => { ui.weak("Fix the red items in Setup to see the model over the data."); }
                Some(Err(e)) => { ui.colored_label(ui.visuals().error_fg_color, e); }
                Some(Ok(c)) => {
                    let theta = c.start_theta();
                    for w in c.scale_warnings(&theta, &names) { ui.colored_label(ui.visuals().warn_fg_color, w); }
                    match plots::dataset_plots(&c, sel, &theta, None) {
                        Ok((ps, _, x)) => { let _ = plots::fit_plot(ui, "calib_connect_plot", ui.available_height(), &ps, &x, "concentration"); }
                        Err(e) => { ui.colored_label(ui.visuals().error_fg_color, format!("Simulation failed: {e}")); }
                    }
                }
            }
        });
        egui::CentralPanel::default().show(ui, |ui| {
            egui::ScrollArea::vertical().id_salt("calib_connect_scroll").show(ui, |ui| {
                let shares = project.share_names();
                let several_sets = project.datasets.len() > 1;
                let d = &mut project.datasets[sel];
                ui.add_space(4.0);
                ui.strong(&d.name);
                ui.add_space(6.0);
                // B. what was different from the model: with one data set too, since an experiment is often run at a
                // setting the model does not have (the ligand at 10 where the model has 0)
                changed |= self.conditions_line(ui, d, sel, &settable, &shares);
                changed |= inputs_and_groups(ui, d, sel, &settable, &shares);
                // C. how runs start and when values are read
                if d.needs_start_line() || d.time_column().is_none() || d.start == StartChoice::AtRestOther { changed |= start_readout_line(ui, d, sel, &settable, &shares); }
                ui.add_space(6.0);
                // A and D. what each column measures, and its errors
                changed |= measured_lines(ui, d, sel, &species, several_sets);
                if d.changes.is_empty() && d.readout == ReadOut::EachTime {
                    ui.add_space(6.0);
                    if ui.add(Button::new("Something changes during the run (a dose added later, a washout)...").size(ButtonSize::Small).outline())
                        .on_hover_text("Set a model quantity to a new value at a time during each run of this data set").clicked() {
                        let t = d.time_column().and_then(|c| c.values.iter().flatten().copied().filter(|t| *t > 0.0).reduce(f64::min)).unwrap_or(1.0);
                        // most often the quantity set for the run goes back to the model's value (a washout)
                        let set = d.conditions.iter().find(|c| !c.target.is_empty() && !c.unknown)
                            .and_then(|c| settable.iter().find(|s| s.0 == c.target))
                            .map_or_else(|| CondSetting::known("", 0.0), |s| CondSetting::known(&s.0, s.2));
                        d.changes.push(TimedChange { time: t, set });
                        changed = true;
                    }
                }
            });
        });
        changed
    }

    fn conditions_line(&mut self, ui: &mut egui::Ui, d: &mut Dataset, sel: usize, settable: &[(String, String, f64)], shares: &[(String, String)]) -> bool {
        let mut changed = false;
        let open = self.cond_open.contains(&sel) || !d.conditions.is_empty();
        ui.horizontal(|ui| {
            ui.label("Conditions:");
            // only what was set for the whole data set: inputs and groups have lines of their own below
            let set: Vec<String> = d.conditions.iter().filter(|c| !c.target.is_empty())
                .map(|c| if c.unknown { format!("{} unknown", c.target) } else { format!("{} {}", c.target, crate::num(c.value)) }).collect();
            ui.label(if set.is_empty() { "same as the model".to_string() } else { set.join(", ") });
            if !open && ui.add(Button::new("Change...").size(ButtonSize::Small).outline()).on_hover_text("Was anything different in this run?").clicked() {
                // open with the first row ready to fill in
                self.cond_open.push(sel);
                d.conditions.push(CondSetting::known("", 0.0));
                changed = true;
            }
        });
        if open {
            egui::Frame::group(ui.style()).show(ui, |ui| {
                ui.weak("What was different from the model in this data set:");
                changed |= cond_rows(ui, ("calib_cond", sel, String::new()), &mut d.conditions, settable, shares);
            });
        }
        ui.add_space(4.0);
        changed
    }
}

/// Editable rows "[quantity] was [value] [ ] unknown - estimate it [remove]", and an Add button.
fn cond_rows(ui: &mut egui::Ui, salt: (&str, usize, String), conds: &mut Vec<CondSetting>, settable: &[(String, String, f64)], shares: &[(String, String)]) -> bool {
    let mut changed = false;
    let mut remove = None;
    for (k, c) in conds.iter_mut().enumerate() {
        ui.horizontal_wrapped(|ui| {
            let shown = settable.iter().find(|s| s.0 == c.target).map_or_else(|| if c.target.is_empty() { "(choose)".into() } else { c.target.clone() }, |s| s.1.clone());
            egui::ComboBox::from_id_salt((salt.0, salt.1, salt.2.clone(), k)).selected_text(shown).width(150.0).show_ui(ui, |ui| {
                for (id, label, v) in settable {
                    if ui.selectable_value(&mut c.target, id.clone(), label).changed() { if !c.unknown { c.value = *v; } changed = true; }
                }
            });
            ui.label("was");
            changed |= value_unknown_share(ui, (salt.0, salt.1, salt.2.clone(), k), c, shares);
            if ui.add(Button::new("x").size(ButtonSize::Small).outline()).on_hover_text("Remove this condition").clicked() { remove = Some(k); }
        });
    }
    if let Some(k) = remove { conds.remove(k); changed = true; }
    if ui.add(Button::new("+ Add").size(ButtonSize::Small).outline()).clicked() {
        conds.push(CondSetting::known("", 0.0));
        changed = true;
    }
    changed
}

/// A condition's value: a number, or unknown (estimated), and for an unknown, this run's own or one shared value
/// (named A, B, ...). Returns true if it changed.
fn value_unknown_share(ui: &mut egui::Ui, salt: (&str, usize, String, usize), c: &mut CondSetting, shares: &[(String, String)]) -> bool {
    let mut changed = false;
    let speed = (c.value.abs() * 0.01).max(1e-3);
    changed |= ui.add_enabled(!c.unknown, egui::DragValue::new(&mut c.value).speed(speed).update_while_editing(false).custom_formatter(|v, _| crate::num(v))).changed();
    changed |= ui.add(Checkbox::new(&mut c.unknown, "unknown - estimate it")).changed();
    if !c.unknown && !c.shared.is_empty() { c.shared.clear(); changed = true; }
    if c.unknown && !c.target.is_empty() {
        let names: Vec<&str> = shares.iter().filter(|s| s.0 == c.target).map(|s| s.1.as_str()).collect();
        let shown = if c.shared.is_empty() { "only here".to_string() } else { format!("shared ({})", c.shared) };
        egui::ComboBox::from_id_salt((salt.0, salt.1, salt.2, salt.3, "share")).selected_text(shown).show_ui(ui, |ui| {
            if ui.selectable_label(c.shared.is_empty(), "only here: its own value").clicked() { c.shared.clear(); changed = true; }
            for n in &names {
                if ui.selectable_label(c.shared == *n, format!("shared ({n}): the same value as every run marked {n}")).clicked() { c.shared = n.to_string(); changed = true; }
            }
            let next = (b'A'..=b'Z').map(|b| (b as char).to_string()).find(|l| !names.contains(&l.as_str())).unwrap_or_else(|| "new".into());
            if ui.selectable_label(false, format!("new shared value ({next})")).clicked() { c.shared = next; changed = true; }
        }).response.on_hover_text("A shared unknown is one estimated value used by every run, in any data set, that marks this quantity unknown with the same name.");
    }
    changed
}

/// Changes during each run: "at time [4], [L] becomes [0]" rows, and + Add a change. Returns true if they changed.
fn change_rows(ui: &mut egui::Ui, sel: usize, changes: &mut Vec<TimedChange>, settable: &[(String, String, f64)], shares: &[(String, String)]) -> bool {
    let mut changed = false;
    let mut remove = None;
    for (k, ch) in changes.iter_mut().enumerate() {
        ui.horizontal_wrapped(|ui| {
            ui.label("at time");
            changed |= ui.add(egui::DragValue::new(&mut ch.time).speed(0.1).update_while_editing(false).custom_formatter(|v, _| crate::num(v))).on_hover_text("When the change happens, in the model's time units").changed();
            let c = &mut ch.set;
            let shown = settable.iter().find(|s| s.0 == c.target).map_or_else(|| if c.target.is_empty() { "(choose)".into() } else { c.target.clone() }, |s| s.1.clone());
            egui::ComboBox::from_id_salt(("calib_change", sel, k)).selected_text(shown).width(150.0).show_ui(ui, |ui| {
                for (id, label, v) in settable {
                    if ui.selectable_value(&mut c.target, id.clone(), label).changed() { if !c.unknown { c.value = *v; } changed = true; }
                }
            });
            ui.label("becomes");
            changed |= value_unknown_share(ui, ("calib_change_v", sel, String::new(), k), c, shares);
            if ui.add(Button::new("x").size(ButtonSize::Small).outline()).on_hover_text("Remove this change").clicked() { remove = Some(k); }
        });
    }
    if let Some(k) = remove { changes.remove(k); changed = true; }
    if ui.add(Button::new("+ Add a change").size(ButtonSize::Small).outline()).clicked() {
        let t = changes.last().map_or(1.0, |c| c.time);
        changes.push(TimedChange { time: t, set: CondSetting::known("", 0.0) });
        changed = true;
    }
    changed
}

/// "Column EGF_ngml sets [EGF, starting amount] times [0.16]" for each Input column, and per-group conditions
/// for a Group column.
fn inputs_and_groups(ui: &mut egui::Ui, d: &mut Dataset, sel: usize, settable: &[(String, String, f64)], shares: &[(String, String)]) -> bool {
    let mut changed = false;
    for (k, c) in d.columns.iter_mut().enumerate().filter(|(_, c)| c.role == Role::Input) {
        ui.horizontal(|ui| {
            ui.label("Column");
            ui.strong(&c.name);
            ui.label("sets");
            let shown = settable.iter().find(|s| s.0 == c.sets).map_or_else(|| "(choose)".to_string(), |s| s.1.clone());
            let text = if c.sets.is_empty() { egui::RichText::new(shown).color(ui.visuals().error_fg_color) } else { egui::RichText::new(shown) };
            egui::ComboBox::from_id_salt(("calib_sets", sel, k)).selected_text(text).width(200.0).show_ui(ui, |ui| {
                for (id, label, _) in settable { changed |= ui.selectable_value(&mut c.sets, id.clone(), label).changed(); }
            });
            ui.label("times");
            changed |= ui.add(egui::DragValue::new(&mut c.factor).speed(0.01).range(1e-12..=1e12).custom_formatter(|v, _| crate::num(v))).on_hover_text("Unit conversion from the lab's units to the model's").changed();
        });
    }
    let groups = d.group_values();
    if let Some(gname) = d.group_column().map(|g| g.name.clone()) {
        ui.add_space(4.0);
        ui.label(format!("Column {gname} separates runs: {}. What was different in each:", groups.join(", ")));
        for g in &groups {
            if !d.group_settings.iter().any(|s| &s.value == g) { d.group_settings.push(GroupSetting { value: g.clone(), conditions: vec![] }); }
            let gs = d.group_settings.iter_mut().find(|s| &s.value == g).unwrap();
            egui::CollapsingHeader::new(format!("{g}: {}", if gs.conditions.is_empty() { "same as the rest".to_string() } else { format!("{} setting(s)", gs.conditions.len()) }))
                .id_salt(("calib_group", sel, g.clone())).show(ui, |ui| { changed |= cond_rows(ui, ("calib_gcond", sel, g.clone()), &mut gs.conditions, settable, shares); });
        }
    }
    changed
}

/// "Before each run, the system [is at rest, with the inputs at 0]. Values are read [at each time point]."
fn start_readout_line(ui: &mut egui::Ui, d: &mut Dataset, sel: usize, settable: &[(String, String, f64)], shares: &[(String, String)]) -> bool {
    let mut changed = false;
    ui.add_space(4.0);
    egui::Frame::group(ui.style()).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal_wrapped(|ui| {
            ui.label("Before each run, the system");
            let has_inputs = d.inputs().next().is_some();
            egui::ComboBox::from_id_salt(("calib_start", sel)).selected_text(d.start.label()).show_ui(ui, |ui| {
                changed |= ui.selectable_value(&mut d.start, StartChoice::ModelInitial, StartChoice::ModelInitial.label()).changed();
                if has_inputs { changed |= ui.selectable_value(&mut d.start, StartChoice::AtRestBaseline, StartChoice::AtRestBaseline.label()).changed(); }
                changed |= ui.selectable_value(&mut d.start, StartChoice::AtRestOwn, StartChoice::AtRestOwn.label()).changed();
                if ui.selectable_label(d.start == StartChoice::AtRestOther, "is at rest under other conditions (for example serum-starved)").clicked() && d.start != StartChoice::AtRestOther {
                    d.start = StartChoice::AtRestOther;
                    if d.preeq_conditions.is_empty() { d.preeq_conditions.push(CondSetting::known("", 0.0)); }
                    changed = true;
                }
                if ui.selectable_label(matches!(d.start, StartChoice::StartAt(_)), "starts at a time other than 0").clicked() {
                    if !matches!(d.start, StartChoice::StartAt(_)) { d.start = StartChoice::StartAt(0.0); changed = true; }
                }
            });
            if let StartChoice::StartAt(t) = &mut d.start { ui.label("t0 ="); changed |= ui.add(egui::DragValue::new(t).speed(0.1).custom_formatter(|v, _| crate::num(v))).changed(); }
            ui.label(".");
            ui.label("Values are read");
            let has_time = d.time_column().is_some();
            egui::ComboBox::from_id_salt(("calib_readout", sel)).selected_text(d.readout.label()).show_ui(ui, |ui| {
                if has_time { changed |= ui.selectable_value(&mut d.readout, ReadOut::EachTime, ReadOut::EachTime.label()).changed(); }
                if ui.selectable_label(matches!(d.readout, ReadOut::FixedTime(_)), "at a fixed time after the dose").clicked() {
                    if !matches!(d.readout, ReadOut::FixedTime(_)) { d.readout = ReadOut::FixedTime(10.0); changed = true; }
                }
                changed |= ui.selectable_value(&mut d.readout, ReadOut::SteadyState, ReadOut::SteadyState.label()).changed();
            });
            if let ReadOut::FixedTime(t) = &mut d.readout { ui.label("T ="); changed |= ui.add(egui::DragValue::new(t).speed(0.1).range(0.0..=1e12).custom_formatter(|v, _| crate::num(v))).changed(); }
            ui.label(".");
        });
        // the run-up's own conditions: what differs from the model while the system comes to rest
        if d.start == StartChoice::AtRestOther {
            ui.add_space(4.0);
            ui.weak("While coming to rest, different from the model (the run's own conditions apply after):");
            changed |= cond_rows(ui, ("calib_preeq", sel, String::new()), &mut d.preeq_conditions, settable, shares);
        }
        // changes during each run (a dose added later, a washout)
        if !d.changes.is_empty() {
            ui.add_space(4.0);
            ui.weak("During each run:");
            changed |= change_rows(ui, sel, &mut d.changes, settable, shares);
        }
    });
    changed
}

/// "Column S1 is [S1]" and "Errors: [choice]" for each Measured column.
fn measured_lines(ui: &mut egui::Ui, d: &mut Dataset, sel: usize, species: &[String], several_sets: bool) -> bool {
    let mut changed = false;
    let errs: Vec<(String, String)> = d.columns.iter().filter_map(|c| match &c.role { Role::Error { of } => Some((of.clone(), c.name.clone())), _ => None }).collect();
    let mut any = false;
    let mut relative = false;
    let gname = d.group_column().map(|g| g.name.clone());
    for (m, (k, c)) in d.columns.iter_mut().enumerate().filter(|(_, c)| c.role == Role::Measured).enumerate() {
        any = true;
        egui::Frame::group(ui.style()).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal_wrapped(|ui| {
                ui.label("Column");
                ui.colored_label(series_color(m, ui.visuals().dark_mode), egui::RichText::new(&c.name).strong());
                ui.label("is");
                if c.measure != Measure::Expression {
                    let shown = if c.target.is_empty() { "(not connected)".to_string() } else { c.target.clone() };
                    let missing = c.target.is_empty() || !species.contains(&c.target);
                    let text = if missing { egui::RichText::new(shown).color(ui.visuals().error_fg_color) } else { egui::RichText::new(shown) };
                    egui::ComboBox::from_id_salt(("calib_target", sel, k)).selected_text(text).show_ui(ui, |ui| {
                        let mut order = species.to_vec();
                        // the closest names first
                        order.sort_by_key(|s| (match_species(&c.name, std::slice::from_ref(s)).is_none(), s.to_ascii_lowercase()));
                        for s in order { changed |= ui.selectable_value(&mut c.target, s.clone(), s).changed(); }
                        changed |= ui.selectable_value(&mut c.target, String::new(), "(not connected)").changed();
                    });
                }
                egui::ComboBox::from_id_salt(("calib_measure", sel, k)).selected_text(c.measure.label()).show_ui(ui, |ui| {
                    for mm in [Measure::Is, Measure::Scaled, Measure::ScaledWithBackground, Measure::Expression] {
                        if ui.selectable_value(&mut c.measure, mm, mm.label()).changed() {
                            changed = true;
                            if mm == Measure::Expression && c.expr.trim().is_empty() { c.expr = c.target.clone(); }
                        }
                    }
                });
            });
            if c.measure == Measure::Expression {
                ui.horizontal(|ui| {
                    ui.label("Expression");
                    let r = ui.add(egui::TextEdit::singleline(&mut c.expr).code_editor().desired_width(260.0).hint_text("for example S1 + S2"));
                    crate::text_context_menu(&r, &c.expr, true);
                    // compile only when the user is done typing
                    if r.lost_focus() || (r.changed() && !r.has_focus()) { changed = true; }
                    if r.changed() { ui.ctx().request_repaint(); }
                });
                ui.weak("Model quantities with + - * / ^ and functions such as exp, ln, log10. For example ppERK + pERK, or 2*R/(R + Rp).");
            }
            if matches!(c.measure, Measure::Scaled | Measure::ScaledWithBackground) {
                let what = if c.measure == Measure::Scaled { "scale factor" } else { "scale factor and background" };
                match &gname {
                    // with a Group column: own, one per group (each blot or plate), or shared
                    Some(g) => {
                        let now = if c.share_scale { 2 } else if c.scale_per_group { 1 } else { 0 };
                        let labels = [format!("one {what} for this data set"), format!("one {what} per {g} (each blot or plate)"),
                                      format!("one {what} shared with every data set that has a column {}", c.name)];
                        ui.horizontal_wrapped(|ui| {
                            ui.label("Scale:");
                            egui::ComboBox::from_id_salt(("calib_scale_kind", sel, k)).selected_text(labels[now].clone()).show_ui(ui, |ui| {
                                for (j, l) in labels.iter().enumerate() {
                                    if ui.selectable_label(now == j, l).clicked() && now != j {
                                        (c.share_scale, c.scale_per_group) = (j == 2, j == 1);
                                        changed = true;
                                    }
                                }
                            });
                        });
                    }
                    None => {
                        changed |= ui.add(Checkbox::new(&mut c.share_scale, format!("Share the {what} with every data set that has a column {}", c.name))).changed();
                        ui.weak(format!("Otherwise this data set has its own {what} (as each blot or plate is scaled differently). It appears in the parameter grid."));
                    }
                }
            }
            egui::CollapsingHeader::new("More").id_salt(("calib_more", sel, k)).show(ui, |ui| {
                changed |= ui.add(Checkbox::new(&mut c.log_data, "Compare on a log scale (fold changes, log-normal data)")).changed();
                if c.log_data {
                    ui.horizontal(|ui| {
                        ui.label("Log:");
                        changed |= ui.radio_value(&mut c.log_natural, false, "log10").changed();
                        changed |= ui.radio_value(&mut c.log_natural, true, "natural (ln)").changed();
                    });
                    ui.weak("Values at or below 0 are left out. Errors are estimated on the log scale, unless \"from column\" is chosen: the error column is then read as an SD in the same log units.");
                }
            });
            ui.horizontal_wrapped(|ui| {
                ui.label("Errors:");
                let col = errs.iter().find(|(of, _)| *of == c.name).map(|(_, n)| n.clone());
                let now = c.noise_in_effect(col.is_some());
                // on a log scale the error column is used only when chosen explicitly (automatic means estimated)
                let now = if c.log_data && now == NoiseChoice::FromColumn && c.noise != NoiseChoice::FromColumn { NoiseChoice::Constant } else { now };
                relative |= now.is_relative();
                let unit = c.log_data.then(|| c.log_unit());
                let label = |n: NoiseChoice| if n == NoiseChoice::FromColumn {
                    match unit { Some(u) => format!("from column {} (an SD in {u} units)", col.clone().unwrap_or_default()), None => format!("from column {}", col.clone().unwrap_or_default()) }
                } else { n.label().to_string() };
                egui::ComboBox::from_id_salt(("calib_noise", sel, k)).selected_text(label(now)).show_ui(ui, |ui| {
                    for n in NoiseChoice::ALL {
                        if n == NoiseChoice::FromColumn && col.is_none() { continue; }
                        if ui.selectable_label(now == n, label(n)).clicked() { c.noise = n; c.use_error_column = true; changed = true; }
                    }
                });
                // an estimated error is shared by every data set measuring this quantity, unless this one has its own
                let estimated = (c.log_data && now != NoiseChoice::Formula) || matches!(now, NoiseChoice::Constant | NoiseChoice::Proportional | NoiseChoice::Combined | NoiseChoice::Robust);
                if several_sets && estimated {
                    changed |= ui.add(Checkbox::new(&mut c.own_error, "its own, separate from other data sets"))
                        .on_hover_text("Off: one estimated error for this quantity, shared by every data set that measures it. \
                            On: this data set gets an error of its own (another lab, instrument or batch).").changed();
                }
            });
            // the error as a formula: model quantities, numbers, and new names (estimated error parameters)
            if c.noise == NoiseChoice::Formula {
                ui.horizontal(|ui| {
                    ui.label("Error (SD) =");
                    let r = ui.add(egui::TextEdit::singleline(&mut c.noise_expr).code_editor().desired_width(260.0).hint_text("for example sa + sb * pERK"));
                    crate::text_context_menu(&r, &c.noise_expr, true);
                    // compile only when the user is done typing
                    if r.lost_focus() || (r.changed() && !r.has_focus()) { changed = true; }
                    if r.changed() { ui.ctx().request_repaint(); }
                });
                ui.weak("Model quantities, numbers and functions; each new name (for example sa, sb) is an estimated error parameter, listed in the parameter grid. A name used in two formulas is one parameter.");
            }
        });
        ui.add_space(4.0);
    }
    if relative {
        ui.horizontal(|ui| {
            ui.label("Weight multiplier for this data set's relative errors");
            changed |= ui.add(egui::DragValue::new(&mut d.weight).speed(0.05).range(1e-6..=1e6).custom_formatter(|v, _| crate::num(v))).changed();
        });
    }
    if !any { ui.label("This data set has no Measured column. Set the roles in step 2."); }
    changed
}

/// The data grid with a role chooser above every column. Returns true if a role changed.
fn role_grid(ui: &mut egui::Ui, d: &mut Dataset, species: &[String], params: &[String]) -> bool {
    let mut changed = false;
    let names: Vec<String> = d.columns.iter().map(|c| c.name.clone()).collect();
    let numeric: Vec<bool> = d.columns.iter().map(|c| c.numeric).collect();
    let mut new_time = None;
    let mut shape_changed = false;
    egui::ScrollArea::both().id_salt("calib_data_grid").auto_shrink([false, false]).show(ui, |ui| {
        egui::Grid::new("calib_role_grid").striped(true).spacing([16.0, 4.0]).show(ui, |ui| {
            for n in &names { ui.strong(n); }
            ui.end_row();
            for (k, c) in d.columns.iter_mut().enumerate() {
                let before = c.role.clone();
                let r = egui::ComboBox::from_id_salt(("calib_role", k)).selected_text(c.role.label()).width(120.0).show_ui(ui, |ui| {
                    if c.numeric {
                        ui.selectable_value(&mut c.role, Role::Time, "Time");
                        ui.selectable_value(&mut c.role, Role::Input, "Input (sets an amount)");
                    }
                    ui.selectable_value(&mut c.role, Role::Group, "Group (separates runs)");
                    if c.numeric {
                        ui.selectable_value(&mut c.role, Role::Measured, "Measured");
                        for (j, o) in names.iter().enumerate() {
                            if j != k && numeric[j] { ui.selectable_value(&mut c.role, Role::Error { of: o.clone() }, format!("Error of {o}")); }
                        }
                    }
                    ui.selectable_value(&mut c.role, Role::Ignore, "Ignore");
                });
                if c.guessed { r.response.on_hover_text("Guessed from the column name"); }
                if c.role != before {
                    (c.guessed, changed) = (false, true);
                    if c.role == Role::Measured && c.target.is_empty() { c.target = match_species(&c.name, species).unwrap_or_default(); }
                    if c.role == Role::Input && c.sets.is_empty() { c.sets = match_name(&c.name, params).or_else(|| match_species(&c.name, species)).unwrap_or_default(); }
                    if c.role == Role::Time { new_time = Some(k); }
                    shape_changed |= matches!(before, Role::Time | Role::Input) || matches!(c.role, Role::Time | Role::Input);
                }
            }
            ui.end_row();
            let n = d.n_rows();
            for r in 0..n.min(500) {
                for c in &d.columns {
                    if c.numeric { match c.values.get(r).copied().flatten() { Some(v) => ui.label(num(v)), None => ui.weak("") }; }
                    else { ui.label(c.cell(r)); }
                }
                ui.end_row();
            }
            if n > 500 { ui.weak(format!("... {} more rows", n - 500)); ui.end_row(); }
        });
    });
    // one Time column: an earlier one becomes Measured
    if let Some(k) = new_time {
        for (j, c) in d.columns.iter_mut().enumerate() { if j != k && c.role == Role::Time { c.role = Role::Measured; } }
    }
    // a Time or Input column came or went: the start and read-out that suit the data
    if shape_changed { d.default_start_readout(); }
    changed
}
