//! A one-page HTML report of a fit: what was fitted, how, the parameters with their intervals and verdicts, the
//! statistics, and a plot of each data set (inline SVG, so the file stands alone).

use crate::compile::{Compiled, Quick};
use crate::job::FitSummary;
use crate::project::Project;
use crate::uncertainty::{BootResult, ProfileResult};
use crate::num;
use crate::tables::{self, Row};

fn esc(s: &str) -> String { s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('\'', "&#39;") }

/// Round tick values (1, 2 or 5 times a power of ten apart) inside lo..hi, about `n` of them.
fn nice_ticks(lo: f64, hi: f64, n: usize) -> Vec<f64> {
    if !(hi > lo) { return vec![lo]; }
    let raw = (hi - lo) / n.max(1) as f64;
    let p = 10f64.powf(raw.log10().floor());
    let step = [1.0, 2.0, 5.0, 10.0].iter().map(|m| m * p).find(|s| *s >= raw).unwrap_or(10.0 * p);
    let first = (lo / step).ceil() as i64;
    let last = (hi / step).floor() as i64;
    (first..=last).map(|k| { let v = k as f64 * step; if v.abs() < step * 1e-9 { 0.0 } else { v } }).collect()
}

const COLORS: [&str; 8] = ["#0072B2", "#D55E00", "#009E73", "#B8860B", "#CC79A7", "#8B4513", "#4B5FC8", "#555555"];

/// A simple SVG plot: points (data) and lines (model) per series, linear axes (x optionally log10).
/// One series of a fit chart: its name, data points, model curve and (possibly empty) band [x, lower, upper].
type FitSeries = (String, Vec<[f64; 2]>, Vec<[f64; 2]>, Vec<[f64; 3]>);

fn svg_plot(x_label: &str, log_x: bool, series: &[FitSeries]) -> String {
    let (w, h, l, r, t, b) = (640.0, 300.0, 60.0, 150.0, 15.0, 40.0);
    let tx = |x: f64| if log_x { if x > 0.0 { x.log10() } else { f64::NAN } } else { x };
    let band_pts = series.iter().flat_map(|s| s.3.iter().flat_map(|q| [[q[0], q[1]], [q[0], q[2]]]));
    let all: Vec<[f64; 2]> = series.iter().flat_map(|s| s.1.iter().chain(&s.2).copied()).chain(band_pts).map(|p| [tx(p[0]), p[1]]).filter(|p| p[0].is_finite() && p[1].is_finite()).collect();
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
    for xv in nice_ticks(x0, x1, 5) { o += &format!("<text x='{:.1}' y='{}' text-anchor='middle'>{}</text>", px(xv), h - b + 14.0, num(xv)); }
    for yv in nice_ticks(y0, y1, 5) { o += &format!("<text x='{}' y='{:.1}' text-anchor='end'>{}</text>", l - 4.0, py(yv) + 4.0, num(yv)); }
    o += &format!("<text x='{}' y='{}' text-anchor='middle'>{}</text>", l + (w - l - r) / 2.0, h - 6.0, esc(&if log_x { format!("{x_label} (log10)") } else { x_label.to_string() }));
    // the bands first, under the curves and points
    for (i, (_, _, _, band)) in series.iter().enumerate() {
        let b: Vec<[f64; 3]> = band.iter().map(|q| [tx(q[0]), q[1], q[2]]).filter(|q| q.iter().all(|v| v.is_finite())).collect();
        if b.len() < 2 { continue; }
        let pts: Vec<String> = b.iter().map(|q| (q[0], q[1])).chain(b.iter().rev().map(|q| (q[0], q[2])))
            .map(|(x, y)| format!("{:.1},{:.1}", px(x), py(y))).collect();
        o += &format!("<polygon fill='{}' fill-opacity='0.22' stroke='none' points='{}'/>", COLORS[i % COLORS.len()], pts.join(" "));
    }
    for (i, (name, data, curve, _)) in series.iter().enumerate() {
        let c = COLORS[i % COLORS.len()];
        let pts: Vec<String> = curve.iter().map(|p| [tx(p[0]), p[1]]).filter(|p| p[0].is_finite() && p[1].is_finite()).map(|p| format!("{:.1},{:.1}", px(p[0]), py(p[1]))).collect();
        if !pts.is_empty() { o += &format!("<polyline fill='none' stroke='{c}' stroke-width='2' points='{}'/>", pts.join(" ")); }
        for p in data { let x = tx(p[0]); if x.is_finite() { o += &format!("<circle cx='{:.1}' cy='{:.1}' r='3.5' fill='{c}'/>", px(x), py(p[1])); } }
        let ly = t + 14.0 + 16.0 * i as f64;
        o += &format!("<line x1='{}' y1='{ly}' x2='{}' y2='{ly}' stroke='{c}' stroke-width='2'/><text x='{}' y='{}'>{}</text>", w - r + 10.0, w - r + 28.0, w - r + 32.0, ly + 4.0, esc(name));
    }
    o + "</svg>"
}

/// A small SVG chart: lines, dots, bars and reference lines on linear axes, with an optional title and legend.
#[derive(Default)]
struct Chart {
    w: f64,
    h: f64,
    title: String,
    x_label: String,
    y_label: String,
    /// (points, colour, dashed, name for the legend)
    lines: Vec<(Vec<[f64; 2]>, String, bool, String)>,
    /// (points, colour, radius, name)
    dots: Vec<(Vec<[f64; 2]>, String, f64, String)>,
    /// (centre, height, width), one colour
    bars: Vec<(f64, f64, f64)>,
    bar_color: String,
    /// horizontal and vertical reference lines: (position, colour, dashed)
    hlines: Vec<(f64, String, bool)>,
    vlines: Vec<(f64, String, bool)>,
    zero_y: bool,
}

impl Chart {
    fn new(w: f64, h: f64, x_label: &str, y_label: &str) -> Chart {
        Chart { w, h, x_label: x_label.into(), y_label: y_label.into(), ..Default::default() }
    }

    fn svg(&self) -> String {
        let legend: Vec<(&str, &str)> = self.lines.iter().map(|l| (l.3.as_str(), l.1.as_str())).chain(self.dots.iter().map(|d| (d.3.as_str(), d.1.as_str())))
            .filter(|l| !l.0.is_empty()).collect();
        let (l, r, t, b) = (58.0, if legend.is_empty() { 12.0 } else { (36.0 + 6.5 * legend.iter().map(|x| x.0.chars().count()).max().unwrap_or(0) as f64).max(110.0) }, if self.title.is_empty() { 10.0 } else { 26.0 }, 40.0);
        let mut xs: Vec<f64> = vec![];
        let mut ys: Vec<f64> = vec![];
        for (pts, ..) in &self.lines { for p in pts { xs.push(p[0]); ys.push(p[1]); } }
        for (pts, ..) in &self.dots { for p in pts { xs.push(p[0]); ys.push(p[1]); } }
        for &(x, hgt, wd) in &self.bars { xs.push(x - wd / 2.0); xs.push(x + wd / 2.0); ys.push(hgt); ys.push(0.0); }
        for (y, ..) in &self.hlines { ys.push(*y); }
        for (x, ..) in &self.vlines { xs.push(*x); }
        if self.zero_y { ys.push(0.0); }
        xs.retain(|v| v.is_finite());
        ys.retain(|v| v.is_finite());
        if xs.is_empty() || ys.is_empty() { return String::new(); }
        let (mut x0, mut x1) = (xs.iter().copied().fold(f64::INFINITY, f64::min), xs.iter().copied().fold(f64::NEG_INFINITY, f64::max));
        let (mut y0, mut y1) = (ys.iter().copied().fold(f64::INFINITY, f64::min), ys.iter().copied().fold(f64::NEG_INFINITY, f64::max));
        if x1 <= x0 { x0 -= 0.5; x1 += 0.5; }
        if y1 <= y0 { y0 -= 0.5; y1 += 0.5; }
        let (px_, py_) = (0.03 * (x1 - x0), 0.05 * (y1 - y0));
        (x0, x1) = (x0 - px_, x1 + px_);
        y1 += py_;
        if self.zero_y && y0 >= -1e-6 * (y1 - y0).abs().max(1e-12) { y0 = 0.0; } else { y0 -= py_; }
        let (w, h) = (self.w, self.h);
        let px = |x: f64| l + (x - x0) / (x1 - x0) * (w - l - r);
        let py = |y: f64| t + (y1 - y) / (y1 - y0) * (h - t - b);
        let mut o = format!("<svg xmlns='http://www.w3.org/2000/svg' width='{w}' height='{h}' font-family='sans-serif' font-size='11'>");
        if !self.title.is_empty() { o += &format!("<text x='{l}' y='15' font-weight='bold'>{}</text>", esc(&self.title)); }
        o += &format!("<rect x='{l}' y='{t}' width='{}' height='{}' fill='none' stroke='#999'/>", w - l - r, h - t - b);
        for xv in nice_ticks(x0, x1, 5) {
            o += &format!("<line x1='{:.1}' x2='{:.1}' y1='{}' y2='{}' stroke='#999'/>", px(xv), px(xv), h - b, h - b + 3.0);
            o += &format!("<text x='{:.1}' y='{}' text-anchor='middle'>{}</text>", px(xv), h - b + 14.0, num(xv));
        }
        for yv in nice_ticks(y0, y1, 5) {
            o += &format!("<line x1='{}' x2='{}' y1='{:.1}' y2='{:.1}' stroke='#999'/>", l - 3.0, l, py(yv), py(yv));
            o += &format!("<text x='{}' y='{:.1}' text-anchor='end'>{}</text>", l - 5.0, py(yv) + 4.0, num(yv));
        }
        o += &format!("<text x='{}' y='{}' text-anchor='middle'>{}</text>", l + (w - l - r) / 2.0, h - 6.0, esc(&self.x_label));
        o += &format!("<text transform='translate(12,{:.1}) rotate(-90)' text-anchor='middle'>{}</text>", t + (h - t - b) / 2.0, esc(&self.y_label));
        let dash = |d: bool| if d { " stroke-dasharray='5,3'" } else { "" };
        for &(x, hgt, wd) in &self.bars {
            let (a, z) = (px(x - wd * 0.45), px(x + wd * 0.45));
            o += &format!("<rect x='{a:.1}' y='{:.1}' width='{:.1}' height='{:.1}' fill='{}' opacity='0.8'/>", py(hgt), (z - a).max(0.5), (py(0.0) - py(hgt)).max(0.0), self.bar_color);
        }
        for (y, c, d) in &self.hlines { o += &format!("<line x1='{l}' x2='{}' y1='{:.1}' y2='{:.1}' stroke='{c}'{}/>", w - r, py(*y), py(*y), dash(*d)); }
        for (x, c, d) in &self.vlines { o += &format!("<line y1='{t}' y2='{}' x1='{:.1}' x2='{:.1}' stroke='{c}'{}/>", h - b, px(*x), px(*x), dash(*d)); }
        for (pts, c, d, _) in &self.lines {
            let p: Vec<String> = pts.iter().filter(|p| p[0].is_finite() && p[1].is_finite()).map(|p| format!("{:.1},{:.1}", px(p[0]), py(p[1]))).collect();
            if !p.is_empty() { o += &format!("<polyline fill='none' stroke='{c}' stroke-width='2'{} points='{}'/>", dash(*d), p.join(" ")); }
        }
        for (pts, c, rad, _) in &self.dots {
            for p in pts.iter().filter(|p| p[0].is_finite() && p[1].is_finite()) { o += &format!("<circle cx='{:.1}' cy='{:.1}' r='{rad}' fill='{c}' fill-opacity='0.75'/>", px(p[0]), py(p[1])); }
        }
        for (i, (name, c)) in legend.iter().enumerate() {
            let ly = t + 12.0 + 16.0 * i as f64;
            o += &format!("<line x1='{}' y1='{ly}' x2='{}' y2='{ly}' stroke='{c}' stroke-width='3'/><text x='{}' y='{}'>{}</text>", w - r + 8.0, w - r + 24.0, w - r + 28.0, ly + 4.0, esc(name));
        }
        o + "</svg>"
    }
}

/// x as drawn for free parameter `log`: log10 on a log scale.
fn on_scale(log: bool, x: f64) -> f64 { if log { if x > 0.0 { x.log10() } else { f64::NAN } } else { x } }
fn axis_name(label: &str, log: bool) -> String { if log { format!("{label} (log10)") } else { label.to_string() } }

/// Profile plots: all together (against log10 of value / best value), then one per parameter.
fn profile_section(c: &Compiled, s: &FitSummary, p: &ProfileResult) -> String {
    let mut o = String::from("<h2>Profile likelihoods</h2><p class='note'>Each parameter is moved step by step while the others are re-fitted. \
        Where the curve crosses the dashed line, the fit is clearly worse: that is where the 95% interval ends. A steep, narrow valley means \
        a well-determined parameter; a wide or open one, a poorly determined one.</p>");
    if let Some(d) = p.better { o += &format!("<p class='a'>A profile found a fit {} better than this one: the fit was not at the best values.</p>", num(d)); }
    let mut all = Chart::new(760.0, 320.0, "log10(value / best value)", "worse by (-log L)");
    all.zero_y = true;
    all.hlines.push((p.threshold, "#b26a00".into(), true));
    for (i, v) in p.params.iter().enumerate() {
        let best = c.free[v.free_index].unscale(s.theta[v.free_index]);
        if !(best > 0.0) { continue; }
        let pts = v.points.iter().filter(|q| q[0] > 0.0).map(|q| [(q[0] / best).log10(), q[1]]).collect();
        all.lines.push((pts, COLORS[i % COLORS.len()].into(), false, v.label.clone()));
    }
    if p.params.len() > 1 { all.title = "All parameters together".into(); o += &all.svg(); }
    o += "<div>";
    for (i, v) in p.params.iter().enumerate() {
        let f = c.free_param(v.free_index);
        let mut ch = Chart::new(370.0, 230.0, &axis_name(&v.label, f.log), "worse by");
        ch.zero_y = true;
        ch.title = format!("{}: {} ({} to {})", v.label, v.verdict.kind.label(), num(v.verdict.lower), num(v.verdict.upper));
        ch.hlines.push((p.threshold, "#b26a00".into(), true));
        ch.vlines.push((on_scale(f.log, f.unscale(s.theta[v.free_index])), "#888".into(), true));
        ch.lines.push((v.points.iter().map(|q| [on_scale(f.log, q[0]), q[1]]).collect(), COLORS[i % COLORS.len()].into(), false, String::new()));
        o += &format!("<span style='display:inline-block'>{}</span>", ch.svg());
        if let Some(n) = &v.note { o += &format!("<p class='note'>{}: {}</p>", esc(&v.label), esc(n)); }
    }
    o + "</div>"
}

/// Bootstrap: the table, a histogram per parameter, and the scatter of each pair (up to four parameters).
fn bootstrap_section(c: &Compiled, s: &FitSummary, b: &BootResult) -> String {
    let mut o = format!("<h2>Bootstrap</h2><p class='note'>The fit was repeated on {} new data sets, {}; {} replicates were used{}. \
        The spread of the estimates gives the intervals.</p>",
        b.n_used + b.n_failed, if b.parametric { "simulated from the fit with its noise (parametric)" } else { "drawn from the measurements (resampled)" },
        b.n_used, if b.n_failed > 0 { format!(", {} failed", b.n_failed) } else { String::new() });
    o += "<table><tr><th>Parameter</th><th>Median</th><th>95% interval</th><th></th></tr>";
    for v in &b.params {
        o += &format!("<tr><td>{}</td><td class='n'>{}</td><td>{} to {}</td><td class='a'>{}</td></tr>", esc(&v.label), num(v.median), num(v.lower), num(v.upper),
                      if v.at_bound { "at a bound: the interval can look narrower than it is" } else { "" });
    }
    o += "</table><div>";
    for (i, v) in b.params.iter().enumerate() {
        let f = c.free_param(v.free_index);
        let xs: Vec<f64> = v.values.iter().map(|&x| on_scale(f.log, x)).filter(|x| x.is_finite()).collect();
        if xs.len() < 2 { continue; }
        let (lo, hi) = (xs.iter().copied().fold(f64::INFINITY, f64::min), xs.iter().copied().fold(f64::NEG_INFINITY, f64::max));
        let nb = 24usize;
        let bw = ((hi - lo) / nb as f64).max(1e-12);
        let mut counts = vec![0usize; nb];
        for x in &xs { counts[(((x - lo) / bw) as usize).min(nb - 1)] += 1; }
        let mut ch = Chart::new(370.0, 230.0, &axis_name(&v.label, f.log), "replicates");
        ch.title = format!("{}: median {}", v.label, num(v.median));
        ch.zero_y = true;
        ch.bar_color = COLORS[i % COLORS.len()].into();
        ch.bars = counts.iter().enumerate().map(|(k, &n)| (lo + (k as f64 + 0.5) * bw, n as f64, bw)).collect();
        ch.vlines.push((on_scale(f.log, f.unscale(s.theta[v.free_index])), "#D55E00".into(), false));
        for x in [v.lower, v.upper] { ch.vlines.push((on_scale(f.log, x), "#666".into(), true)); }
        o += &format!("<span style='display:inline-block'>{}</span>", ch.svg());
    }
    o += "</div><p class='note'>Solid line: the best fit. Dashed lines: the 95% interval.</p>";
    let m = b.params.len();
    if (2..=4).contains(&m) {
        o += "<h3>Pairs</h3><div>";
        for a in 0..m {
            for bb in a + 1..m {
                let (va, vb) = (&b.params[a], &b.params[bb]);
                let (fa, fb) = (c.free_param(va.free_index), c.free_param(vb.free_index));
                let mut ch = Chart::new(370.0, 260.0, &axis_name(&va.label, fa.log), &axis_name(&vb.label, fb.log));
                ch.title = format!("{} against {}", vb.label, va.label);
                ch.dots.push((va.values.iter().zip(&vb.values).map(|(&x, &y)| [on_scale(fa.log, x), on_scale(fb.log, y)]).collect(), "#0072B2".into(), 2.0, String::new()));
                ch.dots.push((vec![[on_scale(fa.log, fa.unscale(s.theta[va.free_index])), on_scale(fb.log, fb.unscale(s.theta[vb.free_index]))]], "#D55E00".into(), 5.0, String::new()));
                o += &format!("<span style='display:inline-block'>{}</span>", ch.svg());
            }
        }
        o += "</div><p class='note'>Each blue dot is one replicate fit; orange is the best fit. A tilted or curved cloud means the two parameters trade off against each other.</p>";
    } else if m > 4 {
        o += "<p class='note'>Pair plots are left out with more than four parameters; the app shows any pair.</p>";
    }
    o
}

/// Label/value rows as a two-column table; the explanation shows on hover.
fn html_rows(rows: &[Row]) -> String {
    let mut o = String::from("<table>");
    for (l, v, tip) in rows { o += &format!("<tr><td title='{}'>{}</td><td><b>{}</b></td></tr>", esc(tip), esc(l), esc(v)); }
    o + "</table>"
}

/// A table with a header; number columns right-aligned. Every cell is escaped except column `raw` (already HTML).
fn html_table(head: &[&str], rows: &[Vec<String>], tips: &[(&str, &str)], raw: Option<usize>) -> String {
    let left = |j: usize| j == 0 || matches!(head[j], "Verdict" | "Measured" | "Data set" | "95% interval");
    let mut o = String::from("<table><tr>");
    for h in head {
        match tips.iter().find(|t| t.0 == *h) {
            Some((_, t)) => o += &format!("<th title='{}'>{}</th>", esc(t), esc(h)),
            None => o += &format!("<th>{}</th>", esc(h)),
        }
    }
    o += "</tr>";
    for r in rows {
        o += "<tr>";
        for (j, c) in r.iter().enumerate() { o += &format!("<td{}>{}</td>", if left(j) { "" } else { " class='n'" }, if raw == Some(j) { c.clone() } else { esc(c) }); }
        o += "</tr>";
    }
    o + "</table>"
}

/// The page style shared by the reports.
const STYLE: &str = "<style>body{font-family:sans-serif;max-width:960px;margin:24px auto;color:#222}td,th{padding:3px 10px;text-align:left;border-bottom:1px solid #ddd}    td.n{text-align:right;font-variant-numeric:tabular-nums}th[title],td[title]{cursor:help;text-decoration:underline dotted #999}    table{border-collapse:collapse;margin-bottom:8px}pre{background:#f6f6f6;padding:8px;overflow:auto}.w{color:#2e7d32}.a{color:#b26a00}.r{color:#c62828}    .note{color:#666;font-size:90%}dt{font-weight:bold;margin-top:6px}dd{margin-left:16px;color:#444}.verdict{font-size:110%;font-weight:bold}</style>";

/// The report of the fit `s` of compiled problem `c` (with the quick and, if run, the profile uncertainty).
/// `threads` is the number of worker threads the fit used, if known.
/// A band to draw around the fitted curves in a report: from the bootstrap or the Fisher information, and with the
/// measurement noise (a prediction interval) or without (a confidence band).
#[derive(Clone, Copy, Debug)]
pub struct ReportBand { pub from_boot: bool, pub noise: bool }

/// `band`: a 95% band around the fitted curves (None: no band).
pub fn html(project: &Project, c: &Compiled, s: &FitSummary, quick: Option<&Quick>, profiles: Option<&ProfileResult>, boot: Option<&BootResult>,
            effort: &str, seed: u64, threads: Option<usize>, band: Option<ReportBand>) -> String {
    let mut o = format!("<!DOCTYPE html><html><head><meta charset='utf-8'><title>Calibration report</title>{STYLE}</head><body>");
    o += &format!("<h1>Calibration report</h1><p>{}</p>", crate::project::now_utc());
    let n = c.def.measurements.len();
    o += &format!("<h2>Fit</h2><p>{} data set(s), {n} measurements, {} estimated parameters. Fit: {effort} ({} run), seed {}. The best fit was found by {} of {} starts{}.</p>",
                  project.enabled().count(), c.free.len(), s.n_starts, seed, s.n_at_best, s.objectives.len(), if s.stopped { " (stopped early)" } else { "" });

    // parameters first: what most readers want
    o += "<h2>Parameters</h2>";
    let est = tables::estimate_rows(c, s, quick, profiles);
    let mut head: Vec<&str> = tables::EST_HEAD.to_vec();
    head.push("From");
    let rows: Vec<Vec<String>> = est.iter().map(|r| {
        let mut cells = r.cells.clone();
        if let Some(k) = r.verdict {
            let cls = match k { crate::VerdictKind::Well => "w", crate::VerdictKind::NotDetermined => "r", _ => "a" };
            cells[7] = format!("<span class='{cls}'>{}</span>", esc(&cells[7]));
        }
        cells.push(r.from.to_string());
        cells
    }).collect();
    o += &html_table(&head, &rows, &tables::EST_TIPS, Some(7));
    o += "<p class='note'>Standard errors come from the curvature of the fit at the best values and assume the model is close to linear there; for log-scale parameters they are approximate. The 95% interval is from the profile where one was run.</p>";
    let priors: Vec<Vec<String>> = tables::priors(c).into_iter().map(|(l, d)| vec![l, d]).collect();
    if !priors.is_empty() {
        o += "<h3>Priors</h3>";
        o += &html_table(&["Parameter", "Prior"], &priors, &[], None);
        o += "<p class='note'>The estimates combine the data with these priors. -log L, AIC and BIC leave the priors out.</p>";
    }
    if let Some(q) = quick {
        let notes = c.correlation_notes(q);
        if !notes.is_empty() { o += "<ul>"; for n in notes { o += &format!("<li>{}</li>", esc(&n)); } o += "</ul>"; }
        if let Some((labels, corr, cov)) = tables::matrices(c, s, q) {
            let mut mh: Vec<&str> = vec![""];
            mh.extend(labels.iter().map(|l| l.as_str()));
            o += "<h3>Correlation matrix</h3>";
            o += &html_table(&mh, &tables::matrix_rows(&labels, &corr, tables::corr_cell), &[], None);
            o += "<h3>Covariance matrix</h3>";
            o += &html_table(&mh, &tables::matrix_rows(&labels, &cov, tables::cov_cell), &[], None);
            o += "<p class='note'>In the parameters' own units. Noise levels are left out of both matrices.</p>";
        }
    }

    o += "<h2>How the fit ran</h2>";
    let run = tables::run_rows(s, threads);
    o += &html_rows(&run);
    let mut glossary: Vec<Row> = run.clone();
    match c.fit_stats(&s.theta) {
        Ok(st) => {
            o += "<h2>How well the model fits</h2>";
            let fit = tables::fit_rows(s, &st);
            o += &html_rows(&fit);
            let (per_set, per_q) = tables::breakdown(project, &st);
            o += "<h3>Per data set</h3>";
            o += &html_table(&tables::SET_HEAD, &per_set, &[("Share", tables::SHARE_TIP)], None);
            if per_q.len() > per_set.len() {
                o += "<h3>Per measured quantity</h3>";
                o += &html_table(&tables::Q_HEAD, &per_q, &[("Share", tables::SHARE_TIP)], None);
            }
            glossary.extend(fit);
        }
        Err(e) => o += &format!("<p class='r'>No fit statistics: {}</p>", esc(&e)),
    }
    // the explanations, for a printed copy (on screen they also show on hover)
    o += "<details open><summary>What the numbers mean</summary><dl>";
    for (l, _, tip) in &glossary { o += &format!("<dt>{}</dt><dd>{}</dd>", esc(l), esc(tip)); }
    for (h, tip) in tables::EST_TIPS { o += &format!("<dt>{}</dt><dd>{}</dd>", esc(h), esc(tip)); }
    o += &format!("<dt>Share</dt><dd>{}</dd></dl></details>", esc(tables::SHARE_TIP));
    if let Some(p) = profiles { o += &profile_section(c, s, p); }
    if let Some(b) = boot { o += &bootstrap_section(c, s, b); }
    o += "<h2>Data and model</h2>";
    // the band, if asked for and its source is there
    let noise = band.is_some_and(|b| b.noise);
    let band = match (band.map(|b| b.from_boot), boot, quick) {
        (Some(true), Some(b), _) => Some((crate::Band::Ensemble(&b.thetas), "the bootstrap")),
        (Some(_), _, Some(q)) => Some((crate::Band::Linear(&q.cov), "the Fisher information")),
        _ => None,
    };
    if let Some((_, from)) = &band {
        o += &if noise {
            format!("<p class='note'>Shaded: the 95% prediction interval around each model curve: where a new measurement would fall, \
                     the uncertainty of the curve (from {from}) and the measurement noise together.</p>")
        } else {
            format!("<p class='note'>Shaded: the 95% confidence band of each model curve, from {from}: where the curve could lie given \
                     the uncertainty of the estimates (not where new measurements would fall).</p>")
        };
    }
    for (i, d) in project.enabled() {
        let curves = c.curves(i, &s.theta).unwrap_or_default();
        let bands = band.as_ref().and_then(|(b, _)| c.curve_bands(i, &s.theta, match b {
            crate::Band::Linear(cov) => crate::Band::Linear(cov), crate::Band::Ensemble(t) => crate::Band::Ensemble(t) }, noise).ok()).unwrap_or_default();
        let a = c.axis(i);
        // along time, a series per column and run; along the dose, one per column and group, its doses merged
        // (as the Fit plot draws them), so one curve and band serve all the doses
        let dose = a.label != "time";
        let mut series: Vec<FitSeries> = vec![];
        for x in c.series.iter().filter(|x| x.dataset == i) {
            let (name, key) = if dose {
                (if x.group.is_empty() { x.column.clone() } else { format!("{} ({})", x.column, x.group) }, x.group.as_str())
            } else { (x.name(), x.run.as_str()) };
            if let Some(s) = series.iter_mut().find(|s| s.0 == name) { s.1.extend(x.points.iter().copied()); continue; }
            let curve = curves.iter().find(|(o, r, _)| *o == x.output && r == key).map(|y| y.2.clone()).unwrap_or_default();
            let band = bands.iter().find(|(o, r, _)| *o == x.output && r == key).map(|y| y.2.iter().map(|p| [p[0], p[2], p[3]]).collect()).unwrap_or_default();
            series.push((name, x.points.clone(), curve, band));
        }
        o += &format!("<h3>{}</h3>{}", esc(&d.name), svg_plot(&a.label, a.log, &series));
    }
    o += &format!("<h2>Model</h2><pre>{}</pre></body></html>", esc(&project.model));
    o
}


/// One fitted model in a comparison report: its name, what it is ("the model in Setup", a variant's changes, "its
/// own model"), its own model text when it has one, and its fit.
pub struct ReportModel<'a> {
    pub name: &'a str,
    pub what: String,
    pub model_text: Option<&'a str>,
    pub compiled: &'a Compiled,
    pub theta: &'a [f64],
}

/// An ensemble prediction for the report: the run predicted, its curves and the sentence about them.
pub struct ReportEnsemble<'a> { pub run: &'a str, pub curves: &'a [crate::alternatives::EnsembleCurve], pub summary: &'a str, pub weights_from: &'a str }

/// A report of a comparison of models fitted to the same data: the verdict, the table, how stable the choice is,
/// the nested tests, each model's parameters and fits, the ensemble prediction if one was made, and the models.
pub fn comparison_html(project: &Project, models: &[ReportModel], cmp: &crate::alternatives::Comparison, nested: &[crate::alternatives::Lrt],
                       choice: Option<&crate::alternatives::ChoiceBoot>, ensemble: Option<&ReportEnsemble>) -> String {
    let mut o = format!("<!DOCTYPE html><html><head><meta charset='utf-8'><title>Model comparison</title>{STYLE}</head><body>");
    o += &format!("<h1>Model comparison</h1><p>{}</p>", crate::project::now_utc());
    let n = models.first().map_or(0, |m| m.compiled.def.measurements.len());
    o += &format!("<p>{} models fitted to the same {} data set(s), {n} measurements.</p>", models.len(), project.enabled().count());
    o += &format!("<p class='verdict'>{}</p>", esc(&cmp.verdict));
    if let Some(c) = choice { o += &format!("<p>{}</p>", esc(&c.summary())); }
    if !cmp.warnings.is_empty() { o += "<ul>"; for w in &cmp.warnings { o += &format!("<li class='a'>{}</li>", esc(w)); } o += "</ul>"; }

    o += "<h2>The models</h2><table>";
    for m in models { o += &format!("<tr><td><b>{}</b></td><td>{}</td></tr>", esc(m.name), esc(&m.what)); }
    o += "</table>";

    o += "<h2>Comparison</h2>";
    let mut head = vec!["Model", "Estimated", "-log L", "AIC", "AICc", "BIC", "Delta", "Weight", "Not determined"];
    if choice.is_some() { head.push("Bootstrap wins"); }
    let rows: Vec<Vec<String>> = cmp.rows.iter().map(|r| {
        let mut v = vec![r.name.clone(), r.k.to_string(), num(r.nllh), num(r.aic), num(r.aicc), num(r.bic), format!("{:.1}", r.delta),
                         format!("{:.0}%", 100.0 * r.weight), r.not_determined.to_string()];
        if let Some(c) = choice { v.push(c.names.iter().position(|x| x == &r.name).map_or("-".into(), |i| format!("{:.0}%", 100.0 * c.share(i)))); }
        v
    }).collect();
    let tips = [("Estimated", "Estimated values: parameters and error levels"),
                ("AICc", "Akaike information criterion for small samples: fit against the number of estimated values. Lower is better."),
                ("Delta", "AICc above the best model's: under 2 no real difference, over 10 decisive"),
                ("Weight", "Akaike weight: the support for each model among those compared"),
                ("Not determined", "Parameters the data do not determine"),
                ("Bootstrap wins", "How often the model had the lowest AICc when the data were resampled")];
    o += &html_table(&head, &rows, &tips, None);
    if !nested.is_empty() {
        o += "<h3>Nested models (likelihood-ratio test)</h3><ul>";
        for t in nested { o += &format!("<li>{}</li>", esc(&t.sentence())); }
        o += "</ul>";
    }

    // each model's estimates side by side, by parameter
    o += "<h2>Parameters</h2>";
    let mut labels: Vec<String> = vec![];
    for m in models { for f in &m.compiled.free { if !labels.contains(&f.label) { labels.push(f.label.clone()); } } }
    let mut phead: Vec<&str> = vec!["Parameter"];
    phead.extend(models.iter().map(|m| m.name));
    let prow: Vec<Vec<String>> = labels.iter().map(|l| {
        let mut r = vec![l.clone()];
        for m in models {
            r.push(m.compiled.free.iter().position(|f| &f.label == l).map_or("-".into(), |k| num(m.compiled.free[k].unscale(m.theta[k]))));
        }
        r
    }).collect();
    o += &html_table(&phead, &prow, &[], None);
    o += "<p class='note'>A dash: not estimated in that model (fixed, or not in it).</p>";

    // the fits over the data, a line colour per model
    o += "<h2>Data and models</h2>";
    let first = models.first();
    for (i, d) in project.enabled() {
        let Some(c0) = first.map(|m| m.compiled) else { break };
        let a = c0.axis(i);
        let mut ch = Chart::new(720.0, 320.0, &axis_name(&a.label, a.log), "concentration");
        let data: Vec<[f64; 2]> = c0.series.iter().filter(|s| s.dataset == i).flat_map(|s| s.points.iter().map(|p| [on_scale(a.log, p[0]), p[1]])).collect();
        for (k, m) in models.iter().enumerate() {
            let color = COLORS[k % COLORS.len()].to_string();
            for (j, (_, _, pts)) in m.compiled.curves(i, m.theta).unwrap_or_default().into_iter().enumerate() {
                let line: Vec<[f64; 2]> = pts.iter().map(|p| [on_scale(a.log, p[0]), p[1]]).collect();
                ch.lines.push((line, color.clone(), false, if j == 0 { m.name.to_string() } else { String::new() }));
            }
        }
        ch.dots.push((data, "#333333".into(), 3.0, "data".into()));
        o += &format!("<h3>{}</h3>{}", esc(&d.name), ch.svg());
    }

    if let Some(e) = ensemble {
        o += &format!("<h2>Ensemble prediction</h2><p>{}: the models' predictions averaged by {}; the dashed band adds each model's own \
                      uncertainty to how far the models disagree.</p><p><b>{}</b></p>", esc(e.run), esc(e.weights_from), esc(e.summary));
        for (i, c) in e.curves.iter().enumerate() {
            let line = |v: &[f64]| c.times.iter().zip(v).map(|(t, y)| [*t, *y]).collect::<Vec<[f64; 2]>>();
            let col = COLORS[i % COLORS.len()].to_string();
            let mut ch = Chart::new(720.0, 300.0, "time", &c.column);
            ch.title = c.column.clone();
            for (k, (name, w, v)) in c.models.iter().enumerate() {
                ch.lines.push((line(v), COLORS[(k + 3) % COLORS.len()].to_string(), false, format!("{name} ({:.0}%)", 100.0 * w)));
            }
            ch.lines.push((line(&c.value), col.clone(), false, "ensemble".into()));
            ch.lines.push((line(&c.lower), col.clone(), true, "95% band".into()));
            ch.lines.push((line(&c.upper), col, true, String::new()));
            o += &ch.svg();
        }
    }

    o += "<h2>How the comparison works</h2><dl>\
          <dt>AICc and Akaike weights</dt><dd>Each model's fit (-log L) is charged for its number of estimated values; the lowest AICc is \
          best supported. A difference under 2 is no real difference, over 10 is decisive. The weights turn the differences into shares of support.</dd>\
          <dt>Bootstrap of the choice</dt><dd>The data points are resampled with replacement and every model is refitted to the same resample; \
          the share of resamples each model wins says how stable the choice is.</dd>\
          <dt>Likelihood-ratio test</dt><dd>For a model that is another with some freedom taken away (parameters fixed, reactions removed): does \
          the extra freedom fit better than chance would? When a term is switched off at 0 or a reaction removed, the p-value is conservative.</dd></dl>";

    o += "<h2>Models</h2>";
    o += &format!("<h3>Main model</h3><pre>{}</pre>", esc(&project.model));
    for m in models.iter().filter(|m| m.model_text.is_some()) {
        o += &format!("<h3>{}</h3><pre>{}</pre>", esc(m.name), esc(m.model_text.unwrap_or("")));
    }
    o + "</body></html>"
}
