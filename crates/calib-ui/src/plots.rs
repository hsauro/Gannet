//! Plots: data with model curves, residuals as stems to zero, the multistart waterfall, and simple line plots.
//! The x axis is time, or the dose for read-outs at a fixed time or at steady state (log10 when the doses span
//! 20x or more).

use crate::series_color;
use egui_plot::{FilledArea, HLine, Legend, Line, Plot, Points};

/// One measured quantity in one run: its data (with optional error bars) and its model curve.
pub struct PlotSeries {
    pub name: String,
    pub data: Vec<[f64; 2]>,
    pub sd: Vec<Option<f64>>,
    pub curve: Vec<[f64; 2]>,
    /// The 95% confidence band around the curve: [x, lower, upper] (empty: none drawn).
    pub band: Vec<[f64; 3]>,
}

/// Model curves with their bands, as `Compiled::curve_bands` gives them: (model quantity, run label, [x, y, lo, hi]).
pub type Bands = [(String, String, Vec<[f64; 4]>)];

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
/// `bands`: confidence bands to draw around the curves (from `Compiled::curve_bands` for the same data set and
/// theta), or None.
pub fn dataset_plots(c: &calib_core::Compiled, dataset: usize, theta: &[f64], bands: Option<&Bands>) -> Result<(Vec<PlotSeries>, Vec<(String, Vec<[f64; 2]>)>, XAxis), String> {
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
        let curve = curves.iter().find(|(t, r, _)| *t == s.output && r == key).map(|x| x.2.clone()).unwrap_or_default();
        let band = bands.and_then(|b| b.iter().find(|(t, r, _)| *t == s.output && r == key))
            .map(|x| x.2.iter().map(|p| [p[0], p[2], p[3]]).collect()).unwrap_or_default();
        match ps.iter().position(|p| p.name == name) {
            Some(k) => { ps[k].data.extend(s.points.iter().copied()); ps[k].sd.extend(s.sd.iter().copied()); rs[k].1.extend(res[si].iter().copied()); }
            None => { ps.push(PlotSeries { name: name.clone(), data: s.points.clone(), sd: s.sd.clone(), curve, band }); rs.push((name, res[si].clone())); }
        }
    }
    Ok((ps, rs, XAxis { label: a.label, log: a.log }))
}

/// The widest point of the bands drawn: (full width in screen pixels at the plot's current zoom, in data units).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BandWidth { pub pixels: f32, pub value: f64 }

/// Measured points as markers (with error bars) and model curves as lines, one colour per series. Returns the
/// widest band drawn (None without bands), so the caller can say when a band is too thin to see.
pub fn fit_plot(ui: &mut egui::Ui, id: &str, height: f32, series: &[PlotSeries], x: &XAxis, y_label: &str) -> Option<BandWidth> {
    let dark = ui.visuals().dark_mode;
    let widest = series.iter().flat_map(|s| s.band.iter()).map(|q| q[2] - q[1]).filter(|w| w.is_finite()).fold(f64::NAN, f64::max);
    let shown = Plot::new(id).height(height).legend(Legend::default()).x_axis_label(x.shown()).y_axis_label(y_label).show(ui, |p| {
        // the bands first, so the curves and data are drawn over them
        for (i, s) in series.iter().enumerate().filter(|(_, s)| !s.band.is_empty()) {
            let b: Vec<[f64; 3]> = s.band.iter().map(|q| [x.x(q[0]), q[1], q[2]]).filter(|q| q.iter().all(|v| v.is_finite())).collect();
            if b.len() < 2 { continue; }
            let (xs, lo, hi): (Vec<f64>, Vec<f64>, Vec<f64>) = (b.iter().map(|q| q[0]).collect(), b.iter().map(|q| q[1]).collect(), b.iter().map(|q| q[2]).collect());
            p.add(FilledArea::new(format!("{} 95% band", s.name), &xs, &lo, &hi).fill_color(series_color(i, dark).gamma_multiply(0.35)).allow_hover(false));
        }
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
            if !s.data.is_empty() { p.points(Points::new(name, x.map(&s.data)).color(c).radius(4.0).filled(true)); }
        }
    });
    crate::export::menu(&shown.response, "fit", &|ui| { let h = ui.available_height(); let _ = fit_plot(ui, id, h, series, x, y_label); });
    widest.is_finite().then(|| BandWidth { pixels: (widest * shown.transform.dpos_dvalue_y().abs()) as f32, value: widest })
}

/// Several models over the same data: the data as markers, one colour per measured series, and each model's
/// curves as lines in that model's colour (the legend names the models).
pub fn compare_plot(ui: &mut egui::Ui, id: &str, height: f32, data: &[PlotSeries], models: &[(String, Vec<PlotSeries>)], x: &XAxis, y_label: &str) {
    let dark = ui.visuals().dark_mode;
    let grey = if dark { egui::Color32::from_gray(200) } else { egui::Color32::from_gray(60) };
    let shown_plot = Plot::new(id).height(height).legend(Legend::default()).x_axis_label(x.shown()).y_axis_label(y_label).show(ui, |p| {
        for (m, (name, series)) in models.iter().enumerate() {
            let c = series_color(m, dark);
            for s in series.iter().filter(|s| !s.curve.is_empty()) { p.line(Line::new(name.clone(), x.map(&s.curve)).color(c).width(2.0)); }
        }
        for s in data.iter().filter(|s| !s.data.is_empty()) {
            p.points(Points::new(format!("{} data", s.name), x.map(&s.data)).color(grey).radius(4.0).filled(true));
        }
    });
    crate::export::menu(&shown_plot.response, "model-comparison", &|ui| { let h = ui.available_height(); compare_plot(ui, id, h, data, models, x, y_label); });
}

/// An ensemble prediction: per measured column, the weighted mean (thick) with its 95% band (dashed) in the
/// column's colour, each model's own prediction (thin, faint), and the run's data as markers.
pub fn ensemble_plot(ui: &mut egui::Ui, id: &str, height: f32, curves: &[calib_core::EnsembleCurve], data: &[(String, Vec<[f64; 2]>)]) {
    let dark = ui.visuals().dark_mode;
    let shown_plot = Plot::new(id).height(height).legend(Legend::default()).x_axis_label("time").y_axis_label("concentration").show(ui, |p| {
        for (i, c) in curves.iter().enumerate() {
            let col = series_color(i, dark);
            let line = |v: &[f64]| c.times.iter().zip(v).map(|(t, y)| [*t, *y]).collect::<Vec<[f64; 2]>>();
            for (name, w, v) in &c.models {
                // one legend entry per model (egui_plot merges lines of the same name)
                p.line(Line::new(format!("{name} ({:.0}%)", 100.0 * w), line(v)).color(col.gamma_multiply(0.45)).width(1.0));
            }
            p.line(Line::new(format!("{} ensemble", c.column), line(&c.value)).color(col).width(2.5));
            for b in [&c.lower, &c.upper] {
                p.line(Line::new("95% band", line(b)).color(col).width(1.0).style(egui_plot::LineStyle::dashed_loose()));
            }
            if let Some((_, pts)) = data.iter().find(|d| d.0 == c.column) {
                p.points(Points::new(format!("{} data", c.column), pts.clone()).color(col).radius(4.0).filled(true));
            }
        }
    });
    crate::export::menu(&shown_plot.response, "ensemble", &|ui| { let h = ui.available_height(); ensemble_plot(ui, id, h, curves, data); });
}

/// Residuals (data minus model) as stems from zero, one colour per series.
pub fn residual_plot(ui: &mut egui::Ui, id: &str, height: f32, series: &[(String, Vec<[f64; 2]>)], x: &XAxis) {
    let dark = ui.visuals().dark_mode;
    let axis = if dark { egui::Color32::from_gray(150) } else { egui::Color32::from_gray(100) };
    let shown_plot = Plot::new(id).height(height).legend(Legend::default()).x_axis_label(x.shown()).y_axis_label("data - model").show(ui, |p| {
        p.hline(HLine::new("", 0.0).color(axis).width(1.0));
        for (i, (name, pts)) in series.iter().enumerate() {
            let c = series_color(i, dark);
            let pts = x.map(pts);
            for q in &pts { p.line(Line::new(name.clone(), vec![[q[0], 0.0], *q]).color(c).width(1.5)); }
            p.points(Points::new(name.clone(), pts).color(c).radius(2.5));
        }
    });
    crate::export::menu(&shown_plot.response, "residuals", &|ui| { let h = ui.available_height(); residual_plot(ui, id, h, series, x); });
}

/// Lines only (the Model step's quick simulation).
pub fn line_plot(ui: &mut egui::Ui, id: &str, height: f32, series: &[(String, Vec<[f64; 2]>)]) {
    let dark = ui.visuals().dark_mode;
    let shown_plot = Plot::new(id).height(height).legend(Legend::default()).x_axis_label("time").y_axis_label("concentration").show(ui, |p| {
        for (i, (name, pts)) in series.iter().enumerate() {
            p.line(Line::new(name.clone(), pts.clone()).color(series_color(i, dark)).width(2.0));
        }
    });
    crate::export::menu(&shown_plot.response, "simulation", &|ui| { let h = ui.available_height(); line_plot(ui, id, h, series); });
}

/// Final objective of each start, best first, as how far above the best it ended (log10 of 1 + the difference,
/// so the starts that found the best sit on 0 and wildly worse ones do not squash the rest).
pub fn waterfall(ui: &mut egui::Ui, height: f32, objectives: &[f64]) {
    let Some(&best) = objectives.first() else { return };
    let pts: Vec<[f64; 2]> = objectives.iter().enumerate().map(|(i, v)| [i as f64 + 1.0, (1.0 + (v - best).max(0.0)).log10()]).collect();
    let n = objectives.len() as f64;
    let dark = ui.visuals().dark_mode;
    let shown_plot = Plot::new("calib_waterfall").height(height).x_axis_label("start, best first").y_axis_label("above best")
        .allow_drag(false).allow_zoom(false).allow_scroll(false).include_y(0.0).include_y(1.0).include_x(0.0).include_x(n + 1.0)
        .show(ui, |p| { p.points(Points::new("starts", pts).color(series_color(0, dark)).radius(3.0)); });
    crate::export::menu(&shown_plot.response, "starts", &|ui| { let h = ui.available_height(); waterfall(ui, h, objectives); });
}
