//! Standalone shell for the calibration screens: a window, the Setup / Fit switch and the theme. When the screens
//! move into Hwacha, Hwacha plays this part (and supplies its own model editor).
#![cfg_attr(windows, windows_subsystem = "windows")]

use elegance::{SegmentedControl, Theme};

fn main() -> eframe::Result<()> {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Model Calibration")
            .with_inner_size([1360.0, 860.0])
            .with_min_inner_size([960.0, 600.0]),
        ..Default::default()
    };
    eframe::run_native("Model Calibration", options, Box::new(|_cc| Ok(Box::new(App::default()))))
}

struct App {
    /// 0 Setup, 1 Fit
    mode: usize,
    dark: bool,
    fit: calib_ui::FitWorkspace,
}

impl Default for App {
    fn default() -> Self { App { mode: 1, dark: true, fit: calib_ui::FitWorkspace::new() } }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let theme = if self.dark { Theme::slate() } else { Theme::frost() };
        let pal = theme.palette.clone();
        theme.install(ui.ctx());
        ui.reset_style();

        egui::Panel::top("app_bar").frame(egui::Frame::NONE.fill(pal.card).inner_margin(egui::Margin::symmetric(12, 8))).show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.add(SegmentedControl::new(&mut self.mode, ["Setup", "Fit"]));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let label = if self.dark { "Light theme" } else { "Dark theme" };
                    if ui.button(label).clicked() { self.dark = !self.dark; }
                });
            });
        });
        egui::CentralPanel::default().frame(egui::Frame::NONE.fill(pal.bg).inner_margin(egui::Margin::same(8))).show(ui, |ui| {
            if self.mode == 1 {
                self.fit.show(ui);
            } else {
                ui.add_space(24.0);
                ui.heading("Setup");
                ui.label("Model, Data and Connect data to model come in M1.");
                ui.weak("M0 uses a built-in demo: a two-step decay model with simulated time courses of S1 and S2.");
            }
        });
    }
}
