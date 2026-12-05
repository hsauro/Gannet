//! A one-page HTML report of a fit: what was fitted, how, the parameters with their intervals and verdicts, the
//! statistics, and a plot of each data set (inline SVG, so the file stands alone).

use crate::compile::{Compiled, ParamKind, Quick};
use crate::job::FitSummary;
use crate::project::Project;
use crate::uncertainty::ProfileResult;

fn esc(s: &str) -> String { s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;") }

fn num(v: f64) -> String {
    if !v.is_finite() { return "-".into(); }
    let a = v.abs();
    if a != 0.0 && !(1e-3..1e5).contains(&a) { format!("{v:.3e}") } else { format!("{}", (v * 1e4).round() / 1e4) }
}

const COLORS: [&str; 8] = ["#0072B2", "#D55E00", "#009E73", "#B8860B", "#CC79A7", "#8B4513", "#4B5FC8", "#555555"];

/// A simple SVG plot: points (data) and lines (model) per series, linear axes (x optionally log10).
fn svg_plot(x_label: &str, log_x: bool, series: &[(String, Vec<[f64; 2]>, Vec<[f64; 2]>)]) -> String {
    let (w, h, l, r, t, b) = (640.0, 300.0, 60.0, 150.0, 15.0, 40.0);
    let tx = |x: f64| if log_x { if x > 0.0 { x.log10() } else { f64::NAN } } else { x };
    let all: Vec<[f64; 2]> = series.iter().flat_map(|s| s.1.iter().chain(&s.2)).map(|p| [tx(p[0]), p[1]]).filter(|p| p[0].is_finite() && p[1].is_finite()).collect();
    if all.is_empty() { return String::new(); }
    let (mut x0, mut x1) = (all.iter().map(|p| p[0]).fold(f64::INFINITY, f64::min), all.iter().map(|p| p[0]).fold(f64::NEG_INFINITY, f64::max));
    let (mut y0, mut y1) = (all.iter().map(|p| p[1]).fold(f64::INFINITY, f64::min).min(0.0), all.iter().map(|p| p[1]).fold(f64::NEG_INFINITY, f64::max));
    if x1 <= x0 { x1 = x0 + 1.0; }
    if y1 <= y0 { y1 = y0 + 1.0; }
    let pad = 0.05 * (y1 - y0);
    (y0, y1) = (y0 - pad, y1 + pad);
    x0 -= 0.02 * (x1 - x0);
    let px = |x: f64| l + (x - x0) / (x1 - x0) * (w - l - r);
    let py = |y: f64| t + (y1 - y) / (y1 - y0) * (h - t - b);
    let mut o = format!("<svg xmlns='http://www.w3.org/2000/svg' width='{w}' height='{h}' font-family='sans-serif' font-size='11'>");
    o += &format!("<rect x='{l}' y='{t}' width='{}' height='{}' fill='none' stroke='#999'/>", w - l - r, h - t - b);
    for k in 0..=4 {
        let (xv, yv) = (x0 + (x1 - x0) * k as f64 / 4.0, y0 + (y1 - y0) * k as f64 / 4.0);
        o += &format!("<text x='{:.1}' y='{}' text-anchor='middle'>{}</text>", px(xv), h - b + 14.0, num(xv));
        o += &format!("<text x='{}' y='{:.1}' text-anchor='end'>{}</text>", l - 4.0, py(yv) + 4.0, num(yv));
    }
    o += &format!("<text x='{}' y='{}' text-anchor='middle'>{}</text>", l + (w - l - r) / 2.0, h - 6.0, esc(&if log_x { format!("{x_label} (log10)") } else { x_label.to_string() }));
    for (i, (name, data, curve)) in series.iter().enumerate() {
        let c = COLORS[i % COLORS.len()];
        let pts: Vec<String> = curve.iter().map(|p| [tx(p[0]), p[1]]).filter(|p| p[0].is_finite() && p[1].is_finite()).map(|p| format!("{:.1},{:.1}", px(p[0]), py(p[1]))).collect();
        if !pts.is_empty() { o += &format!("<polyline fill='none' stroke='{c}' stroke-width='2' points='{}'/>", pts.join(" ")); }
        for p in data { let x = tx(p[0]); if x.is_finite() { o += &format!("<circle cx='{:.1}' cy='{:.1}' r='3' fill='none' stroke='{c}'/>", px(x), py(p[1])); } }
        let ly = t + 14.0 + 16.0 * i as f64;
        o += &format!("<line x1='{}' y1='{ly}' x2='{}' y2='{ly}' stroke='{c}' stroke-width='2'/><text x='{}' y='{}'>{}</text>", w - r + 10.0, w - r + 28.0, w - r + 32.0, ly + 4.0, esc(name));
    }
    o + "</svg>"
}

/// The report of the fit `s` of compiled problem `c` (with the quick and, if run, the profile uncertainty).
pub fn html(project: &Project, c: &Compiled, s: &FitSummary, quick: Option<&Quick>, profiles: Option<&ProfileResult>, effort: &str, seed: u64) -> String {
    let mut o = String::from("<!DOCTYPE html><html><head><meta charset='utf-8'><title>Calibration report</title><style>\
        body{font-family:sans-serif;max-width:900px;margin:24px auto;color:#222}td,th{padding:3px 10px;text-align:left;border-bottom:1px solid #ddd}\
        table{border-collapse:collapse}pre{background:#f6f6f6;padding:8px;overflow:auto}.w{color:#2e7d32}.a{color:#b26a00}.r{color:#c62828}</style></head><body>");
    o += &format!("<h1>Calibration report</h1><p>{}</p>", crate::project::now_utc());
    let n = c.def.measurements.len();
    o += &format!("<h2>Fit</h2><p>{} data set(s), {n} measurements, {} estimated parameters. Effort: {effort}, {} starts, seed {}. \
                   The best fit was found by {} of {} starts{}.</p>",
                  project.enabled().count(), c.free.len(), s.n_starts, seed, s.n_at_best, s.objectives.len(), if s.stopped { " (stopped early)" } else { "" });
    let k = c.free.len() as f64;
    o += &format!("<p>-log L = {}, AIC = {}, BIC = {}</p>", num(s.nllh), num(2.0 * k + 2.0 * s.nllh), num(k * (n as f64).ln() + 2.0 * s.nllh));
    o += "<h2>Parameters</h2><table><tr><th>Parameter</th><th>Estimate</th><th>95% interval</th><th>Verdict</th><th>From</th></tr>";
    for (i, f) in c.free.iter().enumerate() {
        let v = f.unscale(s.theta[i]);
        let prof = profiles.and_then(|p| p.params.iter().find(|q| q.free_index == i));
        let (vd, from) = match (prof, quick.and_then(|q| q.verdicts.get(i).copied().flatten())) {
            (Some(p), _) => (Some(p.verdict), "profile"),
            (None, Some(q)) => (Some(q), "Fisher"),
            _ => (None, ""),
        };
        let (iv, verdict) = match vd {
            Some(x) => {
                let cls = match x.kind { crate::VerdictKind::Well => "w", crate::VerdictKind::NotDetermined => "r", _ => "a" };
                (format!("{} to {}", num(x.lower), num(x.upper)), format!("<span class='{cls}'>{}</span>", x.kind.label()))
            }
            None => (String::new(), if f.kind == ParamKind::Noise { "noise level".into() } else { String::new() }),
        };
        o += &format!("<tr><td>{}</td><td>{}</td><td>{iv}</td><td>{verdict}</td><td>{from}</td></tr>", esc(&f.label), num(v));
    }
    o += "</table>";
    if let Some(q) = quick {
        let notes = c.correlation_notes(q);
        if !notes.is_empty() { o += "<ul>"; for n in notes { o += &format!("<li>{}</li>", esc(&n)); } o += "</ul>"; }
    }
    if let Ok(sh) = c.error_share(&s.theta) {
        if sh.len() > 1 {
            o += "<h2>Share of the total error</h2><ul>";
            for (i, p) in sh { o += &format!("<li>{}: {p:.0}%</li>", esc(&project.datasets[i].name)); }
            o += "</ul>";
        }
    }
    o += "<h2>Data and model</h2>";
    for (i, d) in project.enabled() {
        let curves = c.curves(i, &s.theta).unwrap_or_default();
        let a = c.axis(i);
        let series: Vec<(String, Vec<[f64; 2]>, Vec<[f64; 2]>)> = c.series.iter().filter(|x| x.dataset == i).map(|x| {
            let key = if a.label != "time" { x.group.as_str() } else { x.run.as_str() };
            let curve = curves.iter().find(|(o, r, _)| *o == x.output && r == key).map(|y| y.2.clone()).unwrap_or_default();
            (x.name(), x.points.clone(), curve)
        }).collect();
        o += &format!("<h3>{}</h3>{}", esc(&d.name), svg_plot(&a.label, a.log, &series));
    }
    o += &format!("<h2>Model</h2><pre>{}</pre></body></html>", esc(&project.model));
    o
}
