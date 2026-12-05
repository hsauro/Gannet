//! A one-page HTML report of a fit: what was fitted, how, the parameters with their intervals and verdicts, the
//! statistics, and a plot of each data set (inline SVG, so the file stands alone).

use crate::compile::{Compiled, Quick};
use crate::job::FitSummary;
use crate::project::Project;
use crate::uncertainty::ProfileResult;
use crate::num;
use crate::tables::{self, Row};

fn esc(s: &str) -> String { s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('\'', "&#39;") }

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
        for p in data { let x = tx(p[0]); if x.is_finite() { o += &format!("<circle cx='{:.1}' cy='{:.1}' r='3.5' fill='{c}'/>", px(x), py(p[1])); } }
        let ly = t + 14.0 + 16.0 * i as f64;
        o += &format!("<line x1='{}' y1='{ly}' x2='{}' y2='{ly}' stroke='{c}' stroke-width='2'/><text x='{}' y='{}'>{}</text>", w - r + 10.0, w - r + 28.0, w - r + 32.0, ly + 4.0, esc(name));
    }
    o + "</svg>"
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

/// The report of the fit `s` of compiled problem `c` (with the quick and, if run, the profile uncertainty).
/// `threads` is the number of worker threads the fit used, if known.
pub fn html(project: &Project, c: &Compiled, s: &FitSummary, quick: Option<&Quick>, profiles: Option<&ProfileResult>, effort: &str, seed: u64,
            threads: Option<usize>) -> String {
    let mut o = String::from("<!DOCTYPE html><html><head><meta charset='utf-8'><title>Calibration report</title><style>        body{font-family:sans-serif;max-width:960px;margin:24px auto;color:#222}td,th{padding:3px 10px;text-align:left;border-bottom:1px solid #ddd}        td.n{text-align:right;font-variant-numeric:tabular-nums}th[title],td[title]{cursor:help;text-decoration:underline dotted #999}        table{border-collapse:collapse;margin-bottom:8px}pre{background:#f6f6f6;padding:8px;overflow:auto}.w{color:#2e7d32}.a{color:#b26a00}.r{color:#c62828}        .note{color:#666;font-size:90%}dt{font-weight:bold;margin-top:6px}dd{margin-left:16px;color:#444}</style></head><body>");
    o += &format!("<h1>Calibration report</h1><p>{}</p>", crate::project::now_utc());
    let n = c.def.measurements.len();
    o += &format!("<h2>Fit</h2><p>{} data set(s), {n} measurements, {} estimated parameters. Fit: {effort} ({} run), seed {}.                    The best fit was found by {} of {} starts{}.</p>",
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
    o += "<p class='note'>Standard errors come from the curvature of the fit at the best values and assume the model is close to linear there;           for log-scale parameters they are approximate. The 95% interval is from the profile where one was run.</p>";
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
            let fit = tables::fit_rows(s.nllh, &st);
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
