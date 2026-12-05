//! Standalone shell for the calibration screens: a window, the File menu, the theme, and the model editor. When
//! the screens move into Hwacha, Hwacha plays this part (and supplies its own model editor).
#![cfg_attr(windows, windows_subsystem = "windows")]

use calib_core::Project;
use elegance::Theme;
use std::path::PathBuf;

fn main() -> eframe::Result<()> {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Model Calibration")
            .with_inner_size([1400.0, 880.0])
            .with_min_inner_size([1000.0, 620.0]),
        ..Default::default()
    };
    eframe::run_native("Model Calibration", options, Box::new(|_cc| Ok(Box::new(App::default()))))
}

struct App {
    calib: calib_ui::Calibration,
    path: Option<PathBuf>,
    /// Index into THEMES.
    theme: usize,
    message: Option<String>,
    title: String,
}

impl Default for App {
    fn default() -> Self {
        App { calib: calib_ui::Calibration::default(), path: None, theme: 0, message: None, title: String::new() }
    }
}

/// The built-in elegance styles: two dark, two light.
const THEMES: [(&str, fn() -> Theme); 4] = [("Slate", Theme::slate), ("Charcoal", Theme::charcoal), ("Frost", Theme::frost), ("Paper", Theme::paper)];

const FILTER: (&str, &[&str]) = ("Calibration project", &["calib"]);

impl App {
    fn open(&mut self) {
        let Some(path) = rfd::FileDialog::new().add_filter(FILTER.0, FILTER.1).pick_file() else { return };
        match std::fs::read_to_string(&path).map_err(|e| e.to_string()).and_then(|t| Project::from_json(&t)) {
            Ok(p) => { self.calib.set_project(p); self.path = Some(path); self.message = None; }
            Err(e) => self.message = Some(format!("{}: {e}", path.display())),
        }
    }

    fn save(&mut self, ask: bool) {
        let path = match (&self.path, ask) {
            (Some(p), false) => p.clone(),
            _ => match rfd::FileDialog::new().add_filter(FILTER.0, FILTER.1).set_file_name("project.calib").save_file() { Some(p) => p, None => return },
        };
        match self.calib.project().to_json().and_then(|t| std::fs::write(&path, t).map_err(|e| e.to_string())) {
            Ok(()) => { self.calib.mark_saved(); self.path = Some(path); self.message = None; }
            Err(e) => self.message = Some(format!("Could not save {}: {e}", path.display())),
        }
    }

    fn menu(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.menu_button("File", |ui| {
                if ui.button("New").clicked() { self.calib.set_project(Project::new()); self.path = None; ui.close(); }
                if ui.button("Open...").clicked() { ui.close(); self.open(); }
                let examples: [(&str, fn() -> Result<Project, String>); 2] = [
                    ("Open example: time course", calib_core::demo::example_project),
                    ("Open example: dose response", calib_core::demo::example_dose_response),
                ];
                for (label, make) in examples {
                    if ui.button(label).clicked() {
                        ui.close();
                        match make() {
                            Ok(p) => { self.calib.set_project(p); self.path = None; }
                            Err(e) => self.message = Some(e),
                        }
                    }
                }
                ui.separator();
                if ui.button("Save").clicked() { ui.close(); self.save(false); }
                if ui.button("Save as...").clicked() { ui.close(); self.save(true); }
            });
            if let Some(m) = &self.message { ui.colored_label(ui.visuals().warn_fg_color, m); }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.menu_button(format!("Theme: {}", THEMES[self.theme].0), |ui| {
                    for (k, (name, _)) in THEMES.iter().enumerate() {
                        if ui.radio(self.theme == k, *name).clicked() { self.theme = k; ui.close(); }
                    }
                });
            });
        });
    }

    fn update_title(&mut self, ctx: &egui::Context) {
        let name = self.path.as_ref().and_then(|p| p.file_name()).map_or("untitled".to_string(), |n| n.to_string_lossy().to_string());
        let title = format!("{}{name} - Model Calibration", if self.calib.is_dirty() { "*" } else { "" });
        if title != self.title {
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(title.clone()));
            self.title = title;
        }
    }
}

/// The standalone model editor: a plain monospace text editor (syntax highlighting comes later).
fn editor(ui: &mut egui::Ui, text: &mut String) -> bool {
    ui.add(egui::TextEdit::multiline(text).code_editor().desired_width(f32::INFINITY).desired_rows(30).lock_focus(true)).changed()
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let theme = (THEMES[self.theme.min(THEMES.len() - 1)].1)();
        let pal = theme.palette.clone();
        theme.install(ui.ctx());
        ui.reset_style();
        egui::Panel::top("app_menu").frame(egui::Frame::NONE.fill(pal.card).inner_margin(egui::Margin::symmetric(10, 6))).show(ui, |ui| self.menu(ui));
        egui::CentralPanel::default().frame(egui::Frame::NONE.fill(pal.bg).inner_margin(egui::Margin::same(8))).show(ui, |ui| {
            self.calib.show(ui, &mut editor);
        });
        self.update_title(ui.ctx());
    }
}
