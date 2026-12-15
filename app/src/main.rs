//! Gannet, the standalone app for the calibration screens: a window, the File menu, the theme, and the model
//! editor. When the screens move into Hwacha, Hwacha plays this part (and supplies its own model editor).
#![cfg_attr(windows, windows_subsystem = "windows")]

use calib_core::Project;
use elegance::Theme;
use std::path::PathBuf;

/// The app's name: the window's title, and the folder its settings live in.
const APP: &str = "Gannet";
/// Its name before 2026-12-14: settings saved under it are carried over on the first start.
const OLD_APP: &str = "Model Calibration";

fn main() -> eframe::Result<()> {
    carry_over_settings();
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title(APP)
            .with_inner_size([1400.0, 880.0])
            .with_min_inner_size([1000.0, 620.0]),
        // the window's position and size are remembered between sessions (eframe's persistence, which also moves a
        // window saved on a monitor no longer connected back onto one); the size above is for the first start
        persist_window: true,
        ..Default::default()
    };
    eframe::run_native(APP, options, Box::new(|_cc| Ok(Box::new(App::default()))))
}

/// The first start as Gannet: copy the window state (eframe's app.ron) and the settings file saved under the old
/// name, so the window opens where it was and the theme is kept. Nothing is copied over files already there.
fn carry_over_settings() {
    let copy = |from: Option<PathBuf>, to: Option<PathBuf>| {
        let (Some(from), Some(to)) = (from, to) else { return };
        if from.is_file() && !to.exists() {
            if let Some(dir) = to.parent() { let _ = std::fs::create_dir_all(dir); }
            let _ = std::fs::copy(&from, &to);
        }
    };
    copy(eframe::storage_dir(OLD_APP).map(|d| d.join("app.ron")), eframe::storage_dir(APP).map(|d| d.join("app.ron")));
    copy(settings_dir().map(|d| d.join("ModelCalibration").join("settings.txt")), settings_file());
}

struct App {
    calib: calib_ui::Calibration,
    path: Option<PathBuf>,
    /// Index into THEMES.
    theme: usize,
    message: Option<String>,
    title: String,
    /// An action that would lose unsaved changes, waiting for the user's answer to "Save changes?".
    confirm: Option<Pending>,
    /// The user agreed to close without saving (or saved): let the window close.
    closing: bool,
    /// The About box is open.
    about: bool,
}

/// What waits behind the "Save changes?" question.
#[derive(Clone, PartialEq)]
enum Pending { Close, Command(String) }

impl Default for App {
    fn default() -> Self {
        let theme = load_theme().unwrap_or(0);
        let mut calib = calib_ui::Calibration::default();
        calib.set_guides(load_guides());
        App { calib, path: None, theme, message: None, title: String::new(), confirm: None, closing: false, about: false }
    }
}

/// The user's settings folder. None where none is known.
fn settings_dir() -> Option<PathBuf> {
    std::env::var_os("APPDATA").map(PathBuf::from)
        .or_else(|| std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from))
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(if cfg!(target_os = "macos") { "Library/Application Support" } else { ".config" })))
}

/// The app's own settings file (the theme and the guides switch): in the user's settings folder, so it outlives
/// the project and the session. None where no such folder is known.
fn settings_file() -> Option<PathBuf> { Some(settings_dir()?.join(APP).join("settings.txt")) }

/// The theme chosen last time, by name.
fn load_theme() -> Option<usize> {
    let name = setting("theme")?;
    THEMES.iter().position(|(n, _)| *n == name)
}

/// One remembered setting (a "key=value" line of the settings file).
fn setting(key: &str) -> Option<String> {
    let text = std::fs::read_to_string(settings_file()?).ok()?;
    text.lines().find_map(|l| l.strip_prefix(key)?.strip_prefix('=').map(|v| v.trim().to_string()))
}

/// The guides are on unless turned off.
fn load_guides() -> bool { setting("guides").is_none_or(|v| v != "off") }

/// Remember the settings for next time (quietly: a failure only means the defaults next time).
fn save_settings(theme: usize, guides: bool) {
    let Some(path) = settings_file() else { return };
    if let Some(dir) = path.parent() { let _ = std::fs::create_dir_all(dir); }
    let _ = std::fs::write(path, format!("theme={}\nguides={}\n", THEMES[theme.min(THEMES.len() - 1)].0, if guides { "on" } else { "off" }));
}

/// Commands that replace the project, and so would lose unsaved changes.
const REPLACES: [&str; 5] = ["new", "open", "ex0", "ex1", "import"];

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

    fn import_petab(&mut self) {
        let Some(path) = rfd::FileDialog::new().add_filter("PEtab problem", &["yaml", "yml"]).pick_file() else { return };
        match calib_core::petab::import(&path) {
            Ok(imp) => { self.calib.set_imported(imp); self.path = None; self.message = None; }
            Err(e) => self.message = Some(format!("PEtab import: {e}")),
        }
    }

    fn export_petab(&mut self) {
        let Some(dir) = rfd::FileDialog::new().set_title("Folder for the PEtab files").pick_folder() else { return };
        self.message = match self.calib.export_petab(&dir) {
            Ok(notes) if notes.is_empty() => Some(format!("PEtab problem written to {} (problem.yaml)", dir.display())),
            Ok(notes) => Some(format!("PEtab problem written to {}. {}", dir.display(), notes.join(" "))),
            Err(e) => Some(format!("PEtab export: {e}")),
        };
    }

    fn example(&mut self, k: usize) {
        let make = [calib_core::demo::example_project, calib_core::demo::example_dose_response][k.min(1)];
        match make() {
            Ok(p) => { self.calib.set_project(p); self.path = None; }
            Err(e) => self.message = Some(e),
        }
    }

    /// The host's commands for the palette: (id, label).
    fn commands() -> Vec<(String, String)> {
        let mut v: Vec<(String, String)> = [
            ("new", "File: New project"), ("open", "File: Open project..."), ("save", "File: Save"), ("saveas", "File: Save as..."),
            ("ex0", "File: Open example: time course"), ("ex1", "File: Open example: dose response"),
            ("import", "File: Import PEtab..."), ("export", "File: Export PEtab..."), ("about", "Help: About Gannet"),
        ].iter().map(|(a, b)| (a.to_string(), b.to_string())).collect();
        v.extend(THEMES.iter().enumerate().map(|(k, (n, _))| (format!("theme{k}"), format!("Theme: {n}"))));
        v.push(("guides-toggle".into(), "View: Show or hide the guides (the I want to... button and its offers)".into()));
        v
    }

    /// Turn the guides on or off, and remember it.
    fn set_guides(&mut self, on: bool) {
        self.calib.set_guides(on);
        save_settings(self.theme, on);
    }

    /// A command from the menu or the palette: asks first when it would lose unsaved changes.
    fn request(&mut self, id: &str) {
        if REPLACES.contains(&id) && self.calib.is_dirty() { self.confirm = Some(Pending::Command(id.to_string())); }
        else { self.command(id); }
    }

    fn command(&mut self, id: &str) {
        match id {
            "new" => { self.calib.set_project(Project::new()); self.path = None; }
            "open" => self.open(),
            "save" => self.save(false),
            "saveas" => self.save(true),
            "ex0" => self.example(0),
            "ex1" => self.example(1),
            "import" => self.import_petab(),
            "export" => self.export_petab(),
            "guides-on" => self.set_guides(true),
            "guides-off" => self.set_guides(false),
            "guides-toggle" => self.set_guides(!self.calib.guides_on()),
            "about" => self.about = true,
            t if t.starts_with("theme") => { self.theme = t[5..].parse().unwrap_or(0); save_settings(self.theme, self.calib.guides_on()); }
            _ => {}
        }
    }

    fn menu(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.menu_button("File", |ui| {
                if ui.button("New").clicked() { ui.close(); self.request("new"); }
                if ui.button("Open...").clicked() { ui.close(); self.request("open"); }
                if ui.button("Open example: time course").clicked() { ui.close(); self.request("ex0"); }
                if ui.button("Open example: dose response").clicked() { ui.close(); self.request("ex1"); }
                ui.separator();
                if ui.button("Save").clicked() { ui.close(); self.request("save"); }
                if ui.button("Save as...").clicked() { ui.close(); self.request("saveas"); }
                ui.separator();
                if ui.button("Import PEtab...").clicked() { ui.close(); self.request("import"); }
                if ui.button("Export PEtab...").clicked() { ui.close(); self.request("export"); }
            });
            ui.menu_button("View", |ui| {
                let mut on = self.calib.guides_on();
                if ui.checkbox(&mut on, "Show guides").on_hover_text("The I want to... button, and the offers of a guide on the screens").clicked() {
                    self.set_guides(on);
                    ui.close();
                }
            });
            ui.menu_button("Help", |ui| {
                if ui.button("About Gannet...").clicked() { ui.close(); self.about = true; }
            });
            if let Some(m) = &self.message { ui.colored_label(ui.visuals().warn_fg_color, m); }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.menu_button(format!("Theme: {}", THEMES[self.theme].0), |ui| {
                    for (k, (name, _)) in THEMES.iter().enumerate() {
                        if ui.radio(self.theme == k, *name).clicked() { self.theme = k; save_settings(k, self.calib.guides_on()); ui.close(); }
                    }
                });
            });
        });
    }

    /// The About box: name, version, what Gannet is, the engine it was built with, where it lives, and the funding.
    fn about_dialog(&mut self, ctx: &egui::Context) {
        if !self.about { return; }
        // the version as major.minor (1.0); the full one from the build (1.0.0) on hover
        let full = env!("CARGO_PKG_VERSION");
        let short: String = full.split('.').take(2).collect::<Vec<_>>().join(".");
        let mut close = false;
        egui::Modal::new(egui::Id::unique("app_about")).show(ctx, |ui| {
            ui.set_width(460.0);
            ui.heading(APP);
            ui.label(format!("Version {short}")).on_hover_text(format!("Version {full}"));
            ui.add_space(6.0);
            ui.label("Fitting models of biochemical networks to experimental data, and finding out how far the answer can be trusted.");
            ui.add_space(6.0);
            ui.label(format!("Simulation and fitting engine: libroadrunner_nitro {}", calib_core::engine_version()));
            ui.hyperlink_to("github.com/hsauro/Gannet", "https://github.com/hsauro/Gannet");
            ui.add_space(8.0);
            ui.separator();
            ui.add_space(4.0);
            ui.label("This work was supported by NIH Biomedical Imaging and Bioengineering award P41 EB023912 through HMS at \
                      the Center for Reproducible Biomedical Modeling");
            ui.hyperlink_to("reproduciblebiomodels.org", "https://reproduciblebiomodels.org");
            ui.add_space(10.0);
            if ui.add(elegance::Button::new("Close").outline()).clicked() { close = true; }
            if ui.input(|i| i.key_pressed(egui::Key::Escape)) { close = true; }
        });
        if close { self.about = false; }
    }

    /// The "Save changes?" dialog, while an action waits on it.
    fn confirm_dialog(&mut self, ctx: &egui::Context) {
        let Some(what) = self.confirm.clone() else { return };
        let name = self.path.as_ref().and_then(|p| p.file_name()).map_or("This project".to_string(), |n| n.to_string_lossy().to_string());
        let mut answer = None;
        egui::Modal::new(egui::Id::unique("app_save_changes")).show(ctx, |ui| {
            ui.set_width(420.0);
            ui.heading("Save changes?");
            ui.add_space(6.0);
            let doing = match &what { Pending::Close => "closing", Pending::Command(id) if id == "new" => "starting a new project", _ => "opening another project" };
            ui.label(format!("{name} has changes that are not saved. Save them before {doing}?"));
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                if ui.add(elegance::Button::new("Save").accent(elegance::Accent::Blue)).clicked() { answer = Some(1); }
                if ui.add(elegance::Button::new("Don't save").outline()).clicked() { answer = Some(2); }
                if ui.add(elegance::Button::new("Cancel").outline()).clicked() { answer = Some(0); }
            });
            if ui.input(|i| i.key_pressed(egui::Key::Escape)) { answer = Some(0); }
        });
        let go = match answer {
            None => return,
            Some(0) => false,
            // saving can be cancelled in the file dialog: then nothing else happens
            Some(1) => { self.save(false); !self.calib.is_dirty() }
            _ => true,
        };
        self.confirm = None;
        if go {
            match what {
                Pending::Close => { self.closing = true; ctx.send_viewport_cmd(egui::ViewportCommand::Close); }
                Pending::Command(id) => self.command(&id),
            }
        }
    }

    fn update_title(&mut self, ctx: &egui::Context) {
        let name = self.path.as_ref().and_then(|p| p.file_name()).map_or("untitled".to_string(), |n| n.to_string_lossy().to_string());
        let title = format!("{}{name} - {APP}", if self.calib.is_dirty() { "*" } else { "" });
        if title != self.title {
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(title.clone()));
            self.title = title;
        }
    }
}

/// The standalone model editor: a plain monospace text editor (syntax highlighting comes later).
fn editor(ui: &mut egui::Ui, text: &mut String) -> bool {
    let r = ui.add(egui::TextEdit::multiline(text).code_editor().desired_width(f32::INFINITY).desired_rows(30).lock_focus(true));
    calib_ui::text_context_menu(&r, text, true);
    r.changed()
}

impl eframe::App for App {
    /// Only the window is remembered, not egui's own state (panel sizes and the like): the screens size their panels
    /// for what they show.
    fn persist_egui_memory(&self) -> bool { false }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let theme = (THEMES[self.theme.min(THEMES.len() - 1)].1)();
        let pal = theme.palette.clone();
        theme.install(ui.ctx());
        ui.reset_style();
        egui::Panel::top("app_menu").frame(egui::Frame::NONE.fill(pal.card).inner_margin(egui::Margin::symmetric(10, 6))).show(ui, |ui| self.menu(ui));
        egui::CentralPanel::default().frame(egui::Frame::NONE.fill(pal.bg).inner_margin(egui::Margin::same(8))).show(ui, |ui| {
            if let Some(id) = self.calib.show(ui, &mut editor, &Self::commands()) { self.request(&id); }
        });
        // closing the window with unsaved changes asks first
        if ui.ctx().input(|i| i.viewport().close_requested()) && !self.closing && self.calib.is_dirty() {
            ui.ctx().send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.confirm = Some(Pending::Close);
        }
        self.confirm_dialog(ui.ctx());
        self.about_dialog(ui.ctx());
        self.update_title(ui.ctx());
    }
}
