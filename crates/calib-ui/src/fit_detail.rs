//! The Statistics and Estimates tabs: the numbers an expert wants after a fit, grouped so that Results can stay
//! short. Statistics: how the optimizer ran and how well the model fits, overall, per data set and per measured
//! quantity. Estimates: each parameter's initial guess, fitted value, standard error and interval, and the
//! correlation and covariance matrices. Each tab can be copied as plain text.

use crate::fit::{FitResult, FitWorkspace, verdict_label};
use crate::num;
use calib_core::{FitStats, ParamKind, Project, SeriesStats};
use elegance::{Button, ButtonSize};

/// AIC, AICc (NaN when n <= k + 1) and BIC from -log L, n measurements and k estimated parameters.
pub(crate) fn criteria(nllh: f64, n: usize, k: usize) -> (f64, f64, f64) {
    let (n, k) = (n as f64, k as f64);
    let aic = 2.0 * k + 2.0 * nllh;
    let aicc = if n - k - 1.0 > 0.0 { aic + 2.0 * k * (k + 1.0) / (n - k - 1.0) } else { f64::NAN };
    (aic, aicc, k * n.ln() + 2.0 * nllh)
}

/// A line of a label/value section: label, value, hover explanation.
type Row = (String, String, &'static str);

fn row(label: &str, value: impl Into<String>, tip: &'static str) -> Row { (label.to_string(), value.into(), tip) }

fn run_rows(r: &FitResult) -> Vec<Row> {
    let s = &r.summary;
    let n = s.objectives.len();
    let mut v = vec![
        row("Optimizer", s.method.clone(), "The method that searched for the best fit. Change it in Fit settings."),
        row("Status", s.status.clone(), "Why the best start stopped. Converged means the optimizer could not improve the fit any further."),
        row("Starts", if n == 1 { "1 (from the initial guesses)".to_string() } else { format!("{} of {n} reached the best fit", s.n_at_best) },
            "Each start is one fit from a different initial guess. When many starts reach the same best fit, it is unlikely a better one exists."),
        row("Iterations", format!("{} (best start)", s.iterations), "Steps the optimizer took in the start that found the best fit."),
        row("Evaluations", if n == 1 { s.evaluations.to_string() } else { format!("{} (best start), {} in all", s.evaluations, s.total_evaluations) },
            "Model simulations of all the data, each at one set of parameter values."),
        row("Elapsed", format!("{:.2} s", s.elapsed.as_secs_f64()), "Wall-clock time of the whole fit."),
        row("Worker threads", r.threads.to_string(), "Starts run in parallel on this many threads. Change it in Fit settings."),
    ];
    if s.stopped { v.push(row("Stopped", format!("after {} of {} starts", n, s.n_starts), "The fit was stopped before every start had finished.")); }
    v
}

fn fit_rows(r: &FitResult, st: &FitStats) -> Vec<Row> {
    let t = st.total(None);
    let (aic, aicc, bic) = criteria(r.summary.nllh, st.n, st.k);
    let k = if st.n_noise > 0 { format!("{} ({} of them noise levels)", st.k, st.n_noise) } else { st.k.to_string() };
    vec![
        row("Observations", st.n.to_string(), "Measured values used by the fit."),
        row("Estimated parameters", k, "Ticked parameters, including the noise levels the fit estimates."),
        row("Degrees of freedom", st.dof().to_string(), "Observations minus estimated parameters."),
        row("Sum of squares", num(t.ssr), "Sum of (data - model)^2 over all observations, in the units of the data (not weighted)."),
        row("Weighted sum of squares", num(t.wssr), "Sum of ((data - model) / noise level)^2: what the optimizer minimises when the noise is normal."),
        row("Reduced chi-square", num(st.chi2()),
            "Weighted sum of squares per degree of freedom. Near 1: the misfit is about the size of the noise. Well above 1: the model misses the data or the noise is larger than stated. When the fit estimates the noise levels it is near 1 by design."),
        row("RMSE", num(t.rmse()), "Root mean square of the residuals, in the units of the data."),
        row("R-squared", num(t.r2()), "Share of the spread of the data (about each measured quantity's mean) that the model explains. 1 is a perfect fit."),
        row("-log L", num(r.summary.nllh), "Negative log-likelihood at the best fit: how unlikely the data are under the fitted model. Lower is better."),
        row("AIC", num(aic), "Akaike information criterion: -2 log L plus 2 per estimated parameter. For comparing models fitted to the same data; lower is better."),
        row("AICc", num(aicc), "AIC corrected for small data sets. Prefer it to AIC when there are fewer than about 40 measurements per parameter."),
        row("BIC", num(bic), "Bayesian information criterion: penalises parameters more than AIC as the data grow. Lower is better."),
    ]
}

/// (name, points, sum of squares, RMSE, R-squared, share %) per data set, then the same per measured quantity.
fn breakdown(project: &Project, st: &FitStats) -> (Vec<Vec<String>>, Vec<Vec<String>>) {
    let total = st.total(None).wssr;
    let share = |s: &SeriesStats| if total > 0.0 { format!("{:.1}%", 100.0 * s.wssr / total) } else { "-".into() };
    let name = |d: usize| project.datasets.get(d).map_or("?".to_string(), |d| d.name.clone());
    let mut sets: Vec<usize> = vec![];
    for s in &st.series { if !sets.contains(&s.dataset) { sets.push(s.dataset); } }
    let per_set = sets.iter().map(|&d| {
        let t = st.total(Some(d));
        vec![name(d), t.n.to_string(), num(t.ssr), num(t.rmse()), num(t.r2()), share(&t)]
    }).collect();
    let per_q = st.series.iter().map(|s| {
        let q = if s.target == s.column { s.column.clone() } else { format!("{} = {}", s.column, s.target) };
        vec![name(s.dataset), q, s.n.to_string(), num(s.ssr), num(s.rmse()), num(s.r2()), share(s)]
    }).collect();
    (per_set, per_q)
}

const SET_HEAD: [&str; 6] = ["Data set", "Points", "Sum of squares", "RMSE", "R-squared", "Share"];
const Q_HEAD: [&str; 7] = ["Data set", "Measured", "Points", "Sum of squares", "RMSE", "R-squared", "Share"];
const SHARE_TIP: &str = "Share of the weighted sum of squares: which data drive the fit.";

/// One row per parameter: label, initial guess, fitted, std error, relative error, 95% interval, verdict.
fn estimate_rows(r: &FitResult) -> (Vec<Vec<String>>, Vec<Option<calib_core::VerdictKind>>) {
    let c = &r.compiled;
    let start = c.start_theta();
    let (se, _) = r.quick.as_ref().map_or((vec![None; c.free.len()], vec![]), |q| c.std_errors(&r.summary.theta, q));
    let mut rows = vec![];
    let mut kinds = vec![];
    for (k, f) in c.free.iter().enumerate() {
        let v = f.unscale(r.summary.theta[k]);
        let init = start.get(k).map_or("-".to_string(), |&x| num(f.unscale(x)));
        let (se_s, rel) = match se[k] { Some(e) => (num(e), if v != 0.0 { format!("{:.1}%", 100.0 * e / v.abs()) } else { "-".into() }), None => ("-".into(), "-".into()) };
        let vd = r.verdict_from(&f.id);
        let iv = vd.map_or("-".to_string(), |(vd, _)| format!("{} to {}", num(vd.lower), num(vd.upper)));
        let verdict = match vd { Some((vd, _)) => vd.kind.label().to_string(), None => if f.kind == ParamKind::Noise { "noise level".into() } else { "-".into() } };
        kinds.push(vd.map(|(vd, _)| vd.kind));
        rows.push(vec![f.label.clone(), init, num(v), se_s, rel, iv, verdict]);
    }
    (rows, kinds)
}

const EST_HEAD: [&str; 7] = ["Parameter", "Initial guess", "Fitted", "Std error", "Rel. error", "95% interval", "Verdict"];

/// Plain-text table: first column left-aligned, the rest right-aligned.
fn text_table(head: &[&str], rows: &[Vec<String>]) -> String {
    let n = head.len();
    let w: Vec<usize> = (0..n).map(|j| rows.iter().map(|r| r[j].len()).chain([head[j].len()]).max().unwrap_or(0)).collect();
    let line = |cells: Vec<&str>| -> String {
        cells.iter().enumerate().map(|(j, c)| if j == 0 { format!("{c:<w$}", w = w[0]) } else { format!("{c:>w$}", w = w[j]) }).collect::<Vec<_>>().join("  ")
    };
    let mut s = line(head.to_vec()) + "\n";
    s += &"-".repeat(w.iter().sum::<usize>() + 2 * (n - 1));
    s += "\n";
    for r in rows { s += &line(r.iter().map(|c| c.as_str()).collect()); s += "\n"; }
    s
}

fn text_rows(rows: &[Row]) -> String {
    let w = rows.iter().map(|r| r.0.len()).max().unwrap_or(0);
    rows.iter().map(|r| format!("{:<w$} : {}\n", r.0, r.1)).collect()
}

/// A label/value section with explanations on hover.
fn rows_ui(ui: &mut egui::Ui, id: &str, rows: &[Row], warn_status: bool) {
    egui::Grid::new(id).num_columns(2).spacing([24.0, 6.0]).show(ui, |ui| {
        for (label, value, tip) in rows {
            ui.label(label.as_str()).on_hover_text(*tip);
            if warn_status && label == "Status" { ui.colored_label(ui.visuals().warn_fg_color, value.as_str()); } else { ui.strong(value.as_str()); }
            ui.end_row();
        }
    });
}

/// A table with a header.
fn table_ui(ui: &mut egui::Ui, id: &str, head: &[&str], rows: &[Vec<String>], tips: &[(&str, &str)]) {
    egui::Grid::new(id).striped(true).num_columns(head.len()).spacing([24.0, 6.0]).show(ui, |ui| {
        for h in head {
            let r = ui.strong(*h);
            if let Some((_, t)) = tips.iter().find(|t| t.0 == *h) { r.on_hover_text(*t); }
        }
        ui.end_row();
        for r in rows {
            // left-aligned: a right-to-left cell in the last column would stretch to the panel edge
            for c in r { ui.label(c.as_str()); }
            ui.end_row();
        }
    });
}

fn heading(ui: &mut egui::Ui, text: &str) {
    ui.add_space(10.0);
    ui.label(egui::RichText::new(text).strong().size(16.0));
    ui.add_space(4.0);
}

/// "Copy as text" at the right of a tab's first line, with "Copied" beside it for two seconds; returns true when
/// pressed.
fn copy_button(ui: &mut egui::Ui, what: &str) -> bool {
    let id = ui.scope_id().with(("calib_copied", what));
    let now = ui.input(|i| i.time);
    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
        let pressed = ui.add(Button::new("Copy as text").size(ButtonSize::Small).outline()).on_hover_text(format!("Copy {what} to the clipboard as plain text")).clicked();
        if pressed { ui.ctx().data_mut(|d| d.insert_temp(id, now)); }
        if let Some(t) = ui.ctx().data(|d| d.get_temp::<f64>(id)) {
            if now - t < 2.0 { ui.weak("Copied to the clipboard"); ui.ctx().request_repaint_after(std::time::Duration::from_millis(250)); }
        }
        pressed
    }).inner
}

/// The correlation matrix over the parameters that are not noise levels, coloured by strength.
fn corr_ui(ui: &mut egui::Ui, labels: &[String], corr: &[f64]) {
    let m = labels.len();
    egui::Grid::new("calib_corr").spacing([6.0, 2.0]).show(ui, |ui| {
        ui.label("");
        for l in labels { ui.weak(short(l)); }
        ui.end_row();
        for a in 0..m {
            ui.weak(short(&labels[a]));
            for b in 0..m {
                let v = corr[a * m + b];
                let strength = if v.is_finite() { v.abs() as f32 } else { 0.0 };
                let base = if v >= 0.0 { egui::Color32::from_rgb(0x2e, 0x7d, 0xd2) } else { egui::Color32::from_rgb(0xd5, 0x5e, 0x00) };
                let fill = base.gamma_multiply(0.15 + 0.75 * strength);
                egui::Frame::NONE.fill(fill).inner_margin(egui::Margin::symmetric(6, 2)).show(ui, |ui| {
                    ui.label(if v.is_finite() { format!("{v:.2}") } else { "-".into() });
                });
            }
            ui.end_row();
        }
    });
}

fn matrix_rows(labels: &[String], m: &[f64], cell: impl Fn(f64) -> String) -> Vec<Vec<String>> {
    let n = labels.len();
    (0..n).map(|a| std::iter::once(labels[a].clone()).chain((0..n).map(|b| cell(m[a * n + b]))).collect()).collect()
}

fn short(s: &str) -> String { if s.chars().count() > 14 { format!("{}...", s.chars().take(12).collect::<String>()) } else { s.to_string() } }

impl FitWorkspace {
    pub(crate) fn statistics_tab(&mut self, ui: &mut egui::Ui, project: &Project) {
        let Some(r) = &self.result else { ui.label("Run a fit to see how the optimizer ran and how well the model fits."); return; };
        let st = match &r.stats { Ok(s) => s, Err(e) => { ui.colored_label(ui.visuals().warn_fg_color, format!("No statistics: {e}")); return; } };
        let (run, fit) = (run_rows(r), fit_rows(r, st));
        let (per_set, per_q) = breakdown(project, st);
        let show_q = per_q.len() > per_set.len();
        let mut copy = false;
        ui.horizontal(|ui| {
            ui.label(egui::RichText::new("How the fit ran").strong().size(16.0));
            copy = copy_button(ui, "these statistics");
        });
        ui.add_space(4.0);
        rows_ui(ui, "calib_stat_run", &run, !r.summary.converged);
        heading(ui, "How well the model fits");
        rows_ui(ui, "calib_stat_fit", &fit, false);
        ui.weak("Hover a name for what it means.");
        heading(ui, "Per data set");
        table_ui(ui, "calib_stat_sets", &SET_HEAD, &per_set, &[("Share", SHARE_TIP)]);
        if show_q {
            heading(ui, "Per measured quantity");
            table_ui(ui, "calib_stat_q", &Q_HEAD, &per_q, &[("Share", SHARE_TIP)]);
        }
        if copy {
            let mut t = String::from("How the fit ran\n") + &text_rows(&run) + "\nHow well the model fits\n" + &text_rows(&fit)
                + "\n" + &text_table(&SET_HEAD, &per_set);
            if show_q { t += "\n"; t += &text_table(&Q_HEAD, &per_q); }
            ui.ctx().copy_text(t);
        }
    }

    pub(crate) fn estimates_tab(&mut self, ui: &mut egui::Ui) {
        let Some(r) = &self.result else { ui.label("Run a fit to see the estimates, their standard errors and correlations."); return; };
        let (rows, kinds) = estimate_rows(r);
        let mut copy = false;
        ui.horizontal(|ui| {
            ui.label(egui::RichText::new("Parameter estimates").strong().size(16.0));
            copy = copy_button(ui, "the estimates and matrices");
        });
        ui.add_space(4.0);
        egui::Grid::new("calib_est").striped(true).num_columns(EST_HEAD.len()).spacing([24.0, 6.0]).show(ui, |ui| {
            let tips = [("Std error", "One standard deviation of the estimate, from the curvature of the fit at the best values (Fisher information)."),
                        ("Rel. error", "Standard error as a percentage of the fitted value."),
                        ("95% interval", "From the profile if one was run (Uncertainty tab), else from the curvature.")];
            for h in EST_HEAD { let l = ui.strong(h); if let Some((_, t)) = tips.iter().find(|t| t.0 == h) { l.on_hover_text(*t); } }
            ui.end_row();
            for (row, kind) in rows.iter().zip(&kinds) {
                for (j, c) in row.iter().enumerate() {
                    match j {
                        0 => { ui.label(c.as_str()); }
                        6 => match kind { Some(k) => { verdict_label(ui, *k); } None => { ui.weak(c.as_str()); } },
                        _ => { ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| ui.label(c.as_str())); }
                    }
                }
                ui.end_row();
            }
        });
        ui.add_space(4.0);
        ui.weak("Standard errors assume the model is close to linear near the best fit. For log-scale parameters they are approximate; profiles (Uncertainty tab) are more reliable.");
        let mut text = text_table(&EST_HEAD, &rows);
        if let Ok(q) = &r.quick {
            let labels: Vec<String> = q.keep.iter().map(|&k| r.compiled.free[k].label.clone()).collect();
            if labels.len() >= 2 {
                heading(ui, "Correlation matrix");
                corr_ui(ui, &labels, &q.corr);
                for n in r.compiled.correlation_notes(q) { ui.colored_label(ui.visuals().warn_fg_color, n); }
                let (_, cov) = r.compiled.std_errors(&r.summary.theta, q);
                heading(ui, "Covariance matrix");
                let head: Vec<&str> = std::iter::once("").chain(labels.iter().map(|l| l.as_str())).collect();
                let cov_rows = matrix_rows(&labels, &cov, |v| format!("{v:.4e}"));
                table_ui(ui, "calib_cov", &head, &cov_rows, &[]);
                ui.weak("In the parameters' own units. Noise levels are left out of both matrices.");
                text += "\nCorrelation matrix\n";
                text += &text_table(&head, &matrix_rows(&labels, &q.corr, |v| if v.is_finite() { format!("{v:.4}") } else { "-".into() }));
                text += "\nCovariance matrix\n";
                text += &text_table(&head, &cov_rows);
            }
        } else if let Err(e) = &r.quick {
            ui.colored_label(ui.visuals().warn_fg_color, format!("No standard errors: {e}"));
        }
        if copy {
            ui.ctx().copy_text(text);
        }
    }
}
