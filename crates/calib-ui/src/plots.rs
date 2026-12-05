//! The Fit workspace's plots: data with model curves, residuals as stems to zero, and the multistart waterfall.

use crate::series_color;
use egui_plot::{HLine, Legend, Line, Plot, Points};

/// Measured points as markers and model curves as lines, one colour per measured quantity.
pub fn fit_plot(ui: &mut egui::Ui, height: f32, names: &[String], observed: &[Vec<[f64; 2]>], curves: &[Vec<[f64; 2]>]) {
    let dark = ui.visuals().dark_mode;
    Plot::new("calib_fit_plot")
        .height(height)
        .legend(Legend::default())
        .x_axis_label("time")
        .y_axis_label("concentration")
        .show(ui, |p| {
            for (i, name) in names.iter().enumerate() {
                let c = series_color(i, dark);
                if let Some(pts) = curves.get(i) {
                    p.line(Line::new(format!("{name} model"), pts.clone()).color(c).width(2.0));
                }
                if let Some(pts) = observed.get(i) {
                    p.points(Points::new(format!("{name} data"), pts.clone()).color(c).radius(3.5).filled(false));
                }
            }
        });
}

/// Residuals (data minus model) as stems from zero, one colour per measured quantity.
pub fn residual_plot(ui: &mut egui::Ui, height: f32, names: &[String], residuals: &[Vec<[f64; 2]>]) {
    let dark = ui.visuals().dark_mode;
    Plot::new("calib_residual_plot")
        .height(height)
        .legend(Legend::default())
        .x_axis_label("time")
        .y_axis_label("data - model")
        .show(ui, |p| {
            p.hline(HLine::new("zero", 0.0).color(ui_text(dark)).width(1.0));
            for (i, name) in names.iter().enumerate() {
                let c = series_color(i, dark);
                let Some(pts) = residuals.get(i) else { continue };
                for q in pts {
                    p.line(Line::new(name.clone(), vec![[q[0], 0.0], *q]).color(c).width(1.5));
                }
                p.points(Points::new(name.clone(), pts.clone()).color(c).radius(2.5));
            }
        });
}

/// Final objective of each start, best first, relative to the best: a flat run at 0 means the optimum was found
/// repeatedly.
pub fn waterfall(ui: &mut egui::Ui, height: f32, objectives: &[f64]) {
    let Some(&best) = objectives.first() else { return };
    let pts: Vec<[f64; 2]> = objectives.iter().enumerate().map(|(i, v)| [i as f64 + 1.0, v - best]).collect();
    let dark = ui.visuals().dark_mode;
    Plot::new("calib_waterfall")
        .height(height)
        .x_axis_label("start, best first")
        .y_axis_label("objective - best")
        .allow_drag(false)
        .allow_zoom(false)
        .allow_scroll(false)
        .show(ui, |p| {
            p.points(Points::new("starts", pts).color(series_color(0, dark)).radius(3.0));
        });
}

fn ui_text(dark: bool) -> egui::Color32 { if dark { egui::Color32::from_gray(160) } else { egui::Color32::from_gray(90) } }
