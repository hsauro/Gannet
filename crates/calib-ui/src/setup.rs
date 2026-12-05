//! Setup: a rail with three steps (Model, Data, Connect data to model), each with a status, and the selected
//! step's screen. Level 0 and 1: no conditions yet; each data set is a run under the model's own conditions.

use crate::plots::{self, PlotSeries};
use crate::{Editor, level_color, num, series_color};
use calib_core::data::match_species;
use calib_core::{Compiled, Dataset, Issue, Level, ModelInfo, Project, Role, Step};
use elegance::{Button, ButtonSize, Checkbox};
use std::sync::Arc;

pub struct Setup {
    step: Step,
    /// Selected data set (Data and Connect).
    sel: usize,
    paste_open: bool,
    paste_text: String,
    paste_name: String,
    message: Option<String>,
    sim_end: f64,
    sim: Option<Result<Vec<(String, Vec<[f64; 2]>)>, String>>,
}

impl Default for Setup {
    fn default() -> Self {
        Setup { step: Step::Model, sel: 0, paste_open: false, paste_text: String::new(), paste_name: "Pasted data".into(), message: None,
                sim_end: 10.0, sim: None }
    }
}

const STEPS: [(Step, &str); 3] = [(Step::Model, "1  Model"), (Step::Data, "2  Data"), (Step::Connect, "3  Connect data to model")];

impl Setup {
    /// Returns true if the project changed.
    pub fn show(&mut self, ui: &mut egui::Ui, project: &mut Project, info: &Result<ModelInfo, String>, issues: &[Issue],
                compiled: Option<Result<Arc<Compiled>, String>>, editor: Editor) -> bool {
        if self.step == Step::Fit { self.step = Step::Model; }
        let not_started = [project.model.trim().is_empty(), project.datasets.is_empty(), project.datasets.is_empty()];
        egui::Panel::left("calib_rail").resizable(false).default_size(250.0).show(ui, |ui| self.rail(ui, issues, not_started));
        let mut changed = false;
        egui::CentralPanel::default().show(ui, |ui| {
            changed = match self.step {
                Step::Model => self.model(ui, project, info, editor),
                Step::Data => self.data(ui, project, info),
                _ => self.connect(ui, project, info, compiled),
            };
        });
        changed
    }

    fn rail(&mut self, ui: &mut egui::Ui, issues: &[Issue], not_started: [bool; 3]) {
        ui.add_space(8.0);
        for (k, (step, label)) in STEPS.into_iter().enumerate() {
            let worst = issues.iter().filter(|i| i.step == step).map(|i| i.level).max();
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
            ui.add_space(4.0);
        }
        ui.separator();
        egui::ScrollArea::vertical().id_salt("calib_rail_issues").show(ui, |ui| {
            let mine: Vec<&Issue> = issues.iter().filter(|i| i.step == self.step).collect();
            if mine.is_empty() { ui.weak("Nothing to fix here."); }
            for i in mine { ui.colored_label(level_color(ui, i.level), &i.text); ui.add_space(4.0); }
        });
    }

    // -------------------------------------------------------------- Model

    fn model(&mut self, ui: &mut egui::Ui, project: &mut Project, info: &Result<ModelInfo, String>, editor: Editor) -> bool {
        let mut changed = false;
        egui::Panel::right("calib_model_side").resizable(true).default_size(420.0).min_size(300.0).show(ui, |ui| {
            egui::ScrollArea::vertical().id_salt("calib_model_side_scroll").show(ui, |ui| self.model_side(ui, info));
        });
        egui::CentralPanel::default().show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.heading("Model");
                ui.add_space(12.0);
                if ui.add(Button::new("Open Antimony file...").size(ButtonSize::Small).outline()).clicked() {
                    if let Some(path) = rfd::FileDialog::new().add_filter("Antimony", &["ant", "txt", "antimony"]).pick_file() {
                        match std::fs::read_to_string(&path) {
                            Ok(t) => { project.model = t; changed = true; self.sim = None; }
                            Err(e) => self.message = Some(format!("{}: {e}", path.display())),
                        }
                    }
                }
            });
            if let Some(m) = &self.message { ui.colored_label(ui.visuals().warn_fg_color, m); }
            ui.add_space(4.0);
            egui::ScrollArea::vertical().id_salt("calib_editor_scroll").show(ui, |ui| { changed |= editor(ui, &mut project.model); });
        });
        if changed { self.sim = None; }
        changed
    }

    fn model_side(&mut self, ui: &mut egui::Ui, info: &Result<ModelInfo, String>) {
        let info = match info {
            Ok(i) => i,
            Err(_) if self.sim_end > 0.0 && info.as_ref().err().is_some_and(|e| e == "The model is empty.") => {
                ui.label("Write the model in Antimony on the left, or open an Antimony file.");
                ui.weak("Or use File > Open example to see a complete project.");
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
        ui.add_space(8.0);
        ui.strong("Quick simulation");
        ui.horizontal(|ui| {
            ui.label("End time");
            ui.add(egui::DragValue::new(&mut self.sim_end).speed(0.5).range(1e-6..=1e9));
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

    fn data(&mut self, ui: &mut egui::Ui, project: &mut Project, info: &Result<ModelInfo, String>) -> bool {
        let mut changed = false;
        let species = info.as_ref().map(|i| i.species_ids()).unwrap_or_default();
        ui.horizontal(|ui| {
            ui.heading("Data");
            ui.add_space(12.0);
            if ui.add(Button::new("Import file...").size(ButtonSize::Small)).clicked() {
                if let Some(path) = rfd::FileDialog::new().add_filter("Data table", &["csv", "tsv", "txt", "dat"]).pick_file() {
                    let name = path.file_stem().map_or("Data".into(), |s| s.to_string_lossy().to_string());
                    let src = path.file_name().map_or(String::new(), |s| s.to_string_lossy().to_string());
                    match std::fs::read_to_string(&path).map_err(|e| e.to_string()).and_then(|t| Dataset::parse(&t, &name, &src)) {
                        Ok(mut d) => { d.guess_roles(&species); project.datasets.push(d); self.sel = project.datasets.len() - 1; changed = true; self.message = None; }
                        Err(e) => self.message = Some(format!("{src}: {e}")),
                    }
                }
            }
            if ui.add(Button::new("Paste...").size(ButtonSize::Small).outline()).clicked() { self.paste_open = true; }
        });
        if let Some(m) = &self.message { ui.colored_label(ui.visuals().warn_fg_color, m); }
        changed |= self.paste_window(ui, project, &species);
        if project.datasets.is_empty() {
            ui.add_space(24.0);
            ui.label("Import a CSV or TSV file, or paste a table. The first row names the columns.");
            ui.weak("Columns named like model species are connected automatically; a column named time (or t) is the time.");
            return changed;
        }
        self.sel = self.sel.min(project.datasets.len() - 1);
        if project.datasets.len() >= 2 { changed |= self.dataset_list(ui, project, "calib_data_list"); }
        let d = &mut project.datasets[self.sel];
        let mut remove = false;
        egui::Panel::bottom("calib_data_preview").resizable(true).default_size(260.0).show(ui, |ui| {
            let pts = calib_core::compile::preview_points(d);
            let series: Vec<PlotSeries> = pts.into_iter().map(|(n, p)| PlotSeries { sd: vec![None; p.len()], name: n, data: p, curve: vec![] }).collect();
            plots::fit_plot(ui, "calib_data_plot", ui.available_height(), &series, "value");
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
            changed |= role_grid(ui, d, &species);
        });
        if remove {
            project.datasets.remove(self.sel);
            self.sel = self.sel.saturating_sub(1);
            changed = true;
        }
        changed
    }

    fn paste_window(&mut self, ui: &mut egui::Ui, project: &mut Project, species: &[String]) -> bool {
        let mut changed = false;
        let mut open = self.paste_open;
        egui::Window::new("Paste data").open(&mut open).default_size([520.0, 360.0]).show(ui.ctx(), |ui| {
            ui.label("Paste a table with a header row (comma, tab or semicolon separated).");
            ui.horizontal(|ui| { ui.label("Name"); ui.text_edit_singleline(&mut self.paste_name); });
            egui::ScrollArea::vertical().max_height(240.0).show(ui, |ui| {
                ui.add(egui::TextEdit::multiline(&mut self.paste_text).code_editor().desired_rows(12).desired_width(f32::INFINITY));
            });
            if ui.add(Button::new("Add data set")).clicked() {
                match Dataset::parse(&self.paste_text, &self.paste_name, "pasted") {
                    Ok(mut d) => {
                        d.guess_roles(species);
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

    /// The data set list (shown from two data sets on): tick to include, click to select.
    fn dataset_list(&mut self, ui: &mut egui::Ui, project: &mut Project, id: &str) -> bool {
        let mut changed = false;
        egui::Panel::left(id).resizable(true).default_size(200.0).show(ui, |ui| {
            ui.strong("Data sets");
            ui.add_space(4.0);
            for (i, d) in project.datasets.iter_mut().enumerate() {
                ui.horizontal(|ui| {
                    changed |= ui.add(Checkbox::new(&mut d.enabled, "").hide_label()).on_hover_text("Include in the fit").changed();
                    if ui.selectable_label(self.sel == i, &d.name).clicked() { self.sel = i; }
                    ui.weak(format!("{}", d.n_values()));
                });
                ui.weak("  same conditions as the model");
            }
        });
        changed
    }

    // -------------------------------------------------------------- Connect

    fn connect(&mut self, ui: &mut egui::Ui, project: &mut Project, info: &Result<ModelInfo, String>, compiled: Option<Result<Arc<Compiled>, String>>) -> bool {
        let mut changed = false;
        let species = info.as_ref().map(|i| i.species_ids()).unwrap_or_default();
        ui.heading("Connect data to model");
        if project.datasets.is_empty() { ui.label("Import data first (step 2)."); return false; }
        self.sel = self.sel.min(project.datasets.len() - 1);
        if project.datasets.len() >= 2 { changed |= self.dataset_list(ui, project, "calib_connect_list"); }
        let names: Vec<String> = project.datasets.iter().map(|d| d.name.clone()).collect();
        let sel = self.sel;
        egui::Panel::right("calib_connect_preview").resizable(true).default_size(ui.available_width() * 0.5).show(ui, |ui| {
            ui.strong("The model at the start values, over the data");
            match compiled {
                None => { ui.weak("Fix the red items in Setup to see the model over the data."); }
                Some(Err(e)) => { ui.colored_label(ui.visuals().error_fg_color, e); }
                Some(Ok(c)) => {
                    let theta = c.start_theta();
                    for w in c.scale_warnings(&theta, &names) { ui.colored_label(ui.visuals().warn_fg_color, w); }
                    match plots::dataset_plots(&c, sel, &theta) {
                        Ok((ps, _)) => plots::fit_plot(ui, "calib_connect_plot", ui.available_height(), &ps, "concentration"),
                        Err(e) => { ui.colored_label(ui.visuals().error_fg_color, format!("Simulation failed: {e}")); }
                    }
                }
            }
        });
        egui::CentralPanel::default().show(ui, |ui| {
            let d = &mut project.datasets[sel];
            ui.add_space(4.0);
            ui.strong(&d.name);
            if names.len() >= 2 { ui.weak("Conditions: same as the model."); }
            ui.add_space(6.0);
            let errs: Vec<(String, String)> = d.columns.iter().filter_map(|c| match &c.role { Role::Error { of } => Some((of.clone(), c.name.clone())), _ => None }).collect();
            let mut any = false;
            for (m, (k, c)) in d.columns.iter_mut().enumerate().filter(|(_, c)| c.role == Role::Measured).enumerate() {
                any = true;
                egui::Frame::group(ui.style()).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        ui.label("Column");
                        ui.colored_label(series_color(m, ui.visuals().dark_mode), egui::RichText::new(&c.name).strong());
                        ui.label("is");
                        let shown = if c.target.is_empty() { "(not connected)".to_string() } else { c.target.clone() };
                        let missing = !c.target.is_empty() && !species.contains(&c.target);
                        let text = if c.target.is_empty() || missing { egui::RichText::new(shown).color(ui.visuals().error_fg_color) } else { egui::RichText::new(shown) };
                        egui::ComboBox::from_id_salt(("calib_target", sel, k)).selected_text(text).show_ui(ui, |ui| {
                            let mut order = species.clone();
                            // the closest names first
                            order.sort_by_key(|s| (match_species(&c.name, std::slice::from_ref(s)).is_none(), s.to_ascii_lowercase()));
                            for s in order { changed |= ui.selectable_value(&mut c.target, s.clone(), s).changed(); }
                            changed |= ui.selectable_value(&mut c.target, String::new(), "(not connected)").changed();
                        });
                    });
                    ui.horizontal(|ui| {
                        ui.label("Errors:");
                        let col = errs.iter().find(|(of, _)| *of == c.name).map(|(_, n)| n.clone());
                        let label = match (&col, c.use_error_column) { (Some(n), true) => format!("from column {n}"), _ => "estimated by the program".into() };
                        egui::ComboBox::from_id_salt(("calib_noise", sel, k)).selected_text(label).show_ui(ui, |ui| {
                            if let Some(n) = &col {
                                if ui.selectable_label(c.use_error_column, format!("from column {n}")).clicked() { c.use_error_column = true; changed = true; }
                                if ui.selectable_label(!c.use_error_column, "estimated by the program").clicked() { c.use_error_column = false; changed = true; }
                            } else {
                                let _ = ui.selectable_label(true, "estimated by the program");
                            }
                        });
                    });
                });
                ui.add_space(4.0);
            }
            if !any { ui.label("This data set has no Measured column. Set the roles in step 2."); }
        });
        changed
    }
}

/// The data grid with a role chooser above every column. Returns true if a role changed.
fn role_grid(ui: &mut egui::Ui, d: &mut Dataset, species: &[String]) -> bool {
    let mut changed = false;
    let names: Vec<String> = d.columns.iter().map(|c| c.name.clone()).collect();
    let numeric: Vec<bool> = d.columns.iter().map(|c| c.numeric).collect();
    let mut new_time = None;
    egui::ScrollArea::both().id_salt("calib_data_grid").auto_shrink([false, false]).show(ui, |ui| {
        egui::Grid::new("calib_role_grid").striped(true).spacing([16.0, 4.0]).show(ui, |ui| {
            for n in &names { ui.strong(n); }
            ui.end_row();
            for (k, c) in d.columns.iter_mut().enumerate() {
                if !c.numeric { ui.weak("text (ignored)"); continue; }
                let before = c.role.clone();
                let r = egui::ComboBox::from_id_salt(("calib_role", k)).selected_text(c.role.label()).width(120.0).show_ui(ui, |ui| {
                    ui.selectable_value(&mut c.role, Role::Time, "Time");
                    ui.selectable_value(&mut c.role, Role::Measured, "Measured");
                    for (j, o) in names.iter().enumerate() {
                        if j != k && numeric[j] { ui.selectable_value(&mut c.role, Role::Error { of: o.clone() }, format!("Error of {o}")); }
                    }
                    ui.selectable_value(&mut c.role, Role::Ignore, "Ignore");
                });
                if c.guessed { r.response.on_hover_text("Guessed from the column name"); }
                if c.role != before {
                    (c.guessed, changed) = (false, true);
                    if c.role == Role::Measured && c.target.is_empty() { c.target = match_species(&c.name, species).unwrap_or_default(); }
                    if c.role == Role::Time { new_time = Some(k); }
                }
            }
            ui.end_row();
            let n = d.n_rows();
            for r in 0..n.min(500) {
                for c in &d.columns {
                    match c.values.get(r).copied().flatten() { Some(v) => ui.label(num(v)), None => ui.weak("") };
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
    changed
}
