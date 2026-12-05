//! Plots: data with model curves, residuals as stems to zero, the multistart waterfall, and simple line plots.

use crate::series_color;
use egui_plot::{HLine, Legend, Line, Plot, Points};

/// One measured quantity on a plot: its data (with optional error bars) and its model curve.
pub struct PlotSeries {
    pub name: String,
    pub data: Vec<[f64; 2]>,
    pub sd: Vec<Option<f64>>,
    pub curve: Vec<[f64; 2]>,
}

/// The plot series of one data set at theta: data with model curves, and residuals.
pub fn dataset_plots(c: &calib_core::Compiled, dataset: usize, theta: &[f64]) -> Result<(Vec<PlotSeries>, Vec<(String, Vec<[f64; 2]>)>), String> {
    let curves = c.curves(dataset, theta)?;
    let res = c.residuals(theta)?;
    let (mut ps, mut rs) = (vec![], vec![]);
    for (si, s) in c.series.iter().enumerate().filter(|(_, s)| s.dataset == dataset) {
        let curve = curves.iter().find(|(t, _)| *t == s.target).map(|x| x.1.clone()).unwrap_or_default();
        ps.push(PlotSeries { name: s.column.clone(), data: s.points.clone(), sd: s.sd.clone(), curve });
        rs.push((s.column.clone(), res[si].clone()));
    }
    Ok((ps, rs))
}

/// Measured points as markers (with error bars) and model curves as lines, one colour per quantity.
pub fn fit_plot(ui: &mut egui::Ui, id: &str, height: f32, series: &[PlotSeries], y_label: &str) {
    let dark = ui.visuals().dark_mode;
    Plot::new(id).height(height).legend(Legend::default()).x_axis_label("time").y_axis_label(y_label).show(ui, |p| {
        for (i, s) in series.iter().enumerate() {
            let c = series_color(i, dark);
            if !s.curve.is_empty() { p.line(Line::new(format!("{} model", s.name), s.curve.clone()).color(c).width(2.0)); }
            let name = format!("{} data", s.name);
            for (q, sd) in s.data.iter().zip(&s.sd) {
                if let Some(sd) = sd { p.line(Line::new(name.clone(), vec![[q[0], q[1] - sd], [q[0], q[1] + sd]]).color(c).width(1.0)); }
            }
            if !s.data.is_empty() { p.points(Points::new(name, s.data.clone()).color(c).radius(3.5).filled(false)); }
        }
    });
}

/// Residuals (data minus model) as stems from zero, one colour per quantity.
pub fn residual_plot(ui: &mut egui::Ui, id: &str, height: f32, series: &[(String, Vec<[f64; 2]>)]) {
    let dark = ui.visuals().dark_mode;
    let axis = if dark { egui::Color32::from_gray(150) } else { egui::Color32::from_gray(100) };
    Plot::new(id).height(height).legend(Legend::default()).x_axis_label("time").y_axis_label("data - model").show(ui, |p| {
        p.hline(HLine::new("", 0.0).color(axis).width(1.0));
        for (i, (name, pts)) in series.iter().enumerate() {
            let c = series_color(i, dark);
            for q in pts { p.line(Line::new(name.clone(), vec![[q[0], 0.0], *q]).color(c).width(1.5)); }
            p.points(Points::new(name.clone(), pts.clone()).color(c).radius(2.5));
        }
    });
}

/// Lines only (the Model step's quick simulation).
pub fn line_plot(ui: &mut egui::Ui, id: &str, height: f32, series: &[(String, Vec<[f64; 2]>)]) {
    let dark = ui.visuals().dark_mode;
    Plot::new(id).height(height).legend(Legend::default()).x_axis_label("time").y_axis_label("concentration").show(ui, |p| {
        for (i, (name, pts)) in series.iter().enumerate() {
            p.line(Line::new(name.clone(), pts.clone()).color(series_color(i, dark)).width(2.0));
        }
    });
}

/// Final objective of each start, best first, as how far above the best it ended (log10 of 1 + the difference,
/// so the starts that found the best sit on 0 and wildly worse ones do not squash the rest).
pub fn waterfall(ui: &mut egui::Ui, height: f32, objectives: &[f64]) {
    let Some(&best) = objectives.first() else { return };
    let pts: Vec<[f64; 2]> = objectives.iter().enumerate().map(|(i, v)| [i as f64 + 1.0, (1.0 + (v - best).max(0.0)).log10()]).collect();
    let n = objectives.len() as f64;
    let dark = ui.visuals().dark_mode;
    Plot::new("calib_waterfall").height(height).x_axis_label("start, best first").y_axis_label("above best")
        .allow_drag(false).allow_zoom(false).allow_scroll(false).include_y(0.0).include_y(1.0).include_x(0.0).include_x(n + 1.0)
        .show(ui, |p| { p.points(Points::new("starts", pts).color(series_color(0, dark)).radius(3.0)); });
}
