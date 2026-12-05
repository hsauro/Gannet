//! Plots: data with model curves, residuals as stems to zero, the multistart waterfall, and simple line plots.
//! The x axis is time, or the dose for read-outs at a fixed time or at steady state (log10 when the doses span
//! 20x or more).

use crate::series_color;
use egui_plot::{HLine, Legend, Line, Plot, Points};

/// One measured quantity in one run: its data (with optional error bars) and its model curve.
pub struct PlotSeries {
    pub name: String,
    pub data: Vec<[f64; 2]>,
    pub sd: Vec<Option<f64>>,
    pub curve: Vec<[f64; 2]>,
}

/// The x axis: label and log scale.
#[derive(Clone)]
pub struct XAxis { pub label: String, pub log: bool }

impl XAxis {
    fn x(&self, v: f64) -> f64 { if self.log { if v > 0.0 { v.log10() } else { f64::NAN } } else { v } }
    fn shown(&self) -> String { if self.log { format!("{} (log10)", self.label) } else { self.label.clone() } }
    fn map(&self, pts: &[[f64; 2]]) -> Vec<[f64; 2]> { pts.iter().map(|p| [self.x(p[0]), p[1]]).filter(|p| p[0].is_finite()).collect() }
}

/// The plot series of one data set at theta: data with model curves, residuals, and the x axis. Along time,
/// one series per column and run; along the dose, one per column and group (the doses are the x axis).
pub fn dataset_plots(c: &calib_core::Compiled, dataset: usize, theta: &[f64]) -> Result<(Vec<PlotSeries>, Vec<(String, Vec<[f64; 2]>)>, XAxis), String> {
    let curves = c.curves(dataset, theta)?;
    let res = c.residuals(theta)?;
    let a = c.axis(dataset);
    let dose = a.label != "time";
    let (mut ps, mut rs): (Vec<PlotSeries>, Vec<(String, Vec<[f64; 2]>)>) = (vec![], vec![]);
    for (si, s) in c.series.iter().enumerate().filter(|(_, s)| s.dataset == dataset) {
        let (name, key) = if dose {
            (if s.group.is_empty() { s.column.clone() } else { format!("{} ({})", s.column, s.group) }, s.group.as_str())
        } else {
            (s.name(), s.run.as_str())
        };
        let curve = curves.iter().find(|(t, r, _)| *t == s.target && r == key).map(|x| x.2.clone()).unwrap_or_default();
        match ps.iter().position(|p| p.name == name) {
            Some(k) => { ps[k].data.extend(s.points.iter().copied()); ps[k].sd.extend(s.sd.iter().copied()); rs[k].1.extend(res[si].iter().copied()); }
            None => { ps.push(PlotSeries { name: name.clone(), data: s.points.clone(), sd: s.sd.clone(), curve }); rs.push((name, res[si].clone())); }
        }
    }
    Ok((ps, rs, XAxis { label: a.label, log: a.log }))
}

/// Measured points as markers (with error bars) and model curves as lines, one colour per series.
pub fn fit_plot(ui: &mut egui::Ui, id: &str, height: f32, series: &[PlotSeries], x: &XAxis, y_label: &str) {
    let dark = ui.visuals().dark_mode;
    Plot::new(id).height(height).legend(Legend::default()).x_axis_label(x.shown()).y_axis_label(y_label).show(ui, |p| {
        for (i, s) in series.iter().enumerate() {
            let c = series_color(i, dark);
            if !s.curve.is_empty() { p.line(Line::new(format!("{} model", s.name), x.map(&s.curve)).color(c).width(2.0)); }
            let name = format!("{} data", s.name);
            for (q, sd) in s.data.iter().zip(&s.sd) {
                if let Some(sd) = sd {
                    let xv = x.x(q[0]);
                    if xv.is_finite() { p.line(Line::new(name.clone(), vec![[xv, q[1] - sd], [xv, q[1] + sd]]).color(c).width(1.0)); }
                }
            }
            if !s.data.is_empty() { p.points(Points::new(name, x.map(&s.data)).color(c).radius(3.5).filled(false)); }
        }
    });
}

/// Residuals (data minus model) as stems from zero, one colour per series.
pub fn residual_plot(ui: &mut egui::Ui, id: &str, height: f32, series: &[(String, Vec<[f64; 2]>)], x: &XAxis) {
    let dark = ui.visuals().dark_mode;
    let axis = if dark { egui::Color32::from_gray(150) } else { egui::Color32::from_gray(100) };
    Plot::new(id).height(height).legend(Legend::default()).x_axis_label(x.shown()).y_axis_label("data - model").show(ui, |p| {
        p.hline(HLine::new("", 0.0).color(axis).width(1.0));
        for (i, (name, pts)) in series.iter().enumerate() {
            let c = series_color(i, dark);
            let pts = x.map(pts);
            for q in &pts { p.line(Line::new(name.clone(), vec![[q[0], 0.0], *q]).color(c).width(1.5)); }
            p.points(Points::new(name.clone(), pts).color(c).radius(2.5));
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
