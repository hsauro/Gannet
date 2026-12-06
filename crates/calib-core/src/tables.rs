//! The tables of a fit, as text cells: how the optimizer ran, how well the model fits (overall, per data set, per
//! measured quantity), and the parameter estimates with their correlation and covariance. The app's Statistics and
//! Estimates tabs and the HTML report draw the same tables from here, and both can write them as plain text.

use crate::compile::{Compiled, FitStats, ParamKind, Quick, SeriesStats, Verdict, VerdictKind};
use crate::job::FitSummary;
use crate::num;
use crate::project::Project;
use crate::uncertainty::ProfileResult;

/// AIC, AICc (NaN when n <= k + 1) and BIC from -log L, n measurements and k estimated parameters.
pub fn criteria(nllh: f64, n: usize, k: usize) -> (f64, f64, f64) {
    let (n, k) = (n as f64, k as f64);
    let aic = 2.0 * k + 2.0 * nllh;
    let aicc = if n - k - 1.0 > 0.0 { aic + 2.0 * k * (k + 1.0) / (n - k - 1.0) } else { f64::NAN };
    (aic, aicc, k * n.ln() + 2.0 * nllh)
}

/// A line of a label/value section: label, value, plain-language explanation.
pub type Row = (String, String, &'static str);

fn row(label: &str, value: impl Into<String>, tip: &'static str) -> Row { (label.to_string(), value.into(), tip) }

/// How the fit ran. `threads` is left out when unknown.
pub fn run_rows(s: &FitSummary, threads: Option<usize>) -> Vec<Row> {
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
    ];
    if let Some(t) = threads { v.push(row("Worker threads", t.to_string(), "Starts run in parallel on this many threads. Change it in Fit settings.")); }
    if s.stopped { v.push(row("Stopped", format!("after {} of {} starts", n, s.n_starts), "The fit was stopped before every start had finished.")); }
    v
}

/// How well the model fits, overall. With priors, -log L and the criteria leave the priors out, and the objective
/// the optimizer minimised (-log posterior) is shown beside them.
pub fn fit_rows(s: &FitSummary, st: &FitStats) -> Vec<Row> {
    let t = st.total(None);
    let nllh = s.neg_log_lik();
    let (aic, aicc, bic) = criteria(nllh, st.n, st.k);
    let k = if st.n_noise > 0 { format!("{} ({} of them noise levels)", st.k, st.n_noise) } else { st.k.to_string() };
    let mut v = vec![
        row("Observations", st.n.to_string(), "Measured values used by the fit."),
        row("Estimated parameters", k, "Ticked parameters, including the noise levels the fit estimates."),
        row("Degrees of freedom", st.dof().to_string(), "Observations minus estimated parameters."),
        row("Sum of squares", num(t.ssr), "Sum of (data - model)^2 over all observations, in the units of the data (not weighted)."),
        row("Weighted sum of squares", num(t.wssr), "Sum of ((data - model) / noise level)^2: what the optimizer minimises when the noise is normal."),
        row("Reduced chi-square", num(st.chi2()),
            "Weighted sum of squares per degree of freedom. Near 1: the misfit is about the size of the noise. Well above 1: the model misses the data or the noise is larger than stated. When the fit estimates the noise levels it is near 1 by design."),
        row("RMSE", num(t.rmse()), "Root mean square of the residuals, in the units of the data."),
        row("R-squared", num(t.r2()), "Share of the spread of the data (about each measured quantity's mean) that the model explains. 1 is a perfect fit."),
        row("-log L", num(nllh), "Negative log-likelihood at the best fit: how unlikely the data are under the fitted model. Lower is better."),
        row("AIC", num(aic), "Akaike information criterion: -2 log L plus 2 per estimated parameter. For comparing models fitted to the same data; lower is better."),
        row("AICc", num(aicc), "AIC corrected for small data sets. Prefer it to AIC when there are fewer than about 40 measurements per parameter."),
        row("BIC", num(bic), "Bayesian information criterion: penalises parameters more than AIC as the data grow. Lower is better."),
    ];
    if s.prior != 0.0 {
        v.push(row("Priors' part", num(s.prior), "The priors' negative log density at the best fit. -log L, AIC and BIC above leave it out."));
        v.push(row("-log posterior", num(s.nllh), "What the optimizer minimised: -log L plus the priors' part."));
    }
    v
}

pub const SET_HEAD: [&str; 6] = ["Data set", "Points", "Sum of squares", "RMSE", "R-squared", "Share"];
pub const Q_HEAD: [&str; 7] = ["Data set", "Measured", "Points", "Sum of squares", "RMSE", "R-squared", "Share"];
pub const SHARE_TIP: &str = "Share of the weighted sum of squares: which data drive the fit.";

/// Rows per data set (SET_HEAD) and per measured quantity (Q_HEAD).
pub fn breakdown(project: &Project, st: &FitStats) -> (Vec<Vec<String>>, Vec<Vec<String>>) {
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

/// The best verdict of free parameter k, and where it is from: the profile if one was run, else the quick one.
pub fn best_verdict(quick: Option<&Quick>, profiles: Option<&ProfileResult>, k: usize) -> Option<(Verdict, &'static str)> {
    if let Some(p) = profiles.and_then(|p| p.params.iter().find(|q| q.free_index == k)) { return Some((p.verdict, "profile")); }
    quick?.verdicts.get(k).copied().flatten().map(|v| (v, "Fisher"))
}

pub const EST_HEAD: [&str; 8] = ["Parameter", "Initial guess", "Fitted", "Std error", "Rel. error", "+/-", "95% interval", "Verdict"];
pub const EST_TIPS: [(&str, &str); 4] = [
    ("Std error", "One standard deviation of the estimate, from the curvature of the fit at the best values (Fisher information)."),
    ("Rel. error", "Standard error as a percentage of the fitted value."),
    ("+/-", "Half-width of a symmetric 95% interval: about 2 x the standard error (1.96 when the data give the errors, a little more when the errors are estimated from the data)."),
    ("95% interval", "From the profile if one was run (Uncertainty tab), else from the curvature. It can be uneven: log-scale parameters, range limits."),
];

/// One parameter of the estimates table.
pub struct EstimateRow {
    /// Text cells in EST_HEAD order.
    pub cells: Vec<String>,
    pub verdict: Option<VerdictKind>,
    /// "profile", "Fisher" or "".
    pub from: &'static str,
}

/// Standard errors in model units (None where there is none) at the fit `s`.
pub fn std_errors(c: &Compiled, s: &FitSummary, quick: Option<&Quick>) -> Vec<Option<f64>> {
    quick.map_or(vec![None; c.free.len()], |q| c.std_errors(&s.theta, q).0)
}

pub fn estimate_rows(c: &Compiled, s: &FitSummary, quick: Option<&Quick>, profiles: Option<&ProfileResult>) -> Vec<EstimateRow> {
    let start = c.start_theta();
    let se = std_errors(c, s, quick);
    c.free.iter().enumerate().map(|(k, f)| {
        let v = f.unscale(s.theta[k]);
        let init = start.get(k).map_or("-".to_string(), |&x| num(f.unscale(x)));
        let (se_s, rel, pm) = match se[k] {
            Some(e) => (num(e), if v != 0.0 { format!("{:.1}%", 100.0 * e / v.abs()) } else { "-".into() }, num(quick.map_or(1.96, |q| q.mult) * e)),
            None => ("-".into(), "-".into(), "-".into()),
        };
        let vd = best_verdict(quick, profiles, k);
        let iv = vd.map_or("-".to_string(), |(vd, _)| format!("{} to {}", num(vd.lower), num(vd.upper)));
        let verdict = match vd { Some((vd, _)) => vd.kind.label().to_string(), None => if f.kind == ParamKind::Noise { "noise level".into() } else { "-".into() } };
        EstimateRow { cells: vec![f.label.clone(), init, num(v), se_s, rel, pm, iv, verdict], verdict: vd.map(|x| x.0.kind), from: vd.map_or("", |x| x.1) }
    }).collect()
}

/// The correlation and covariance (model units) matrices over the parameters that are not noise levels: labels,
/// correlations, covariances (row-major). None with fewer than two such parameters.
pub fn matrices(c: &Compiled, s: &FitSummary, q: &Quick) -> Option<(Vec<String>, Vec<f64>, Vec<f64>)> {
    let labels: Vec<String> = q.keep.iter().map(|&k| c.free[k].label.clone()).collect();
    if labels.len() < 2 { return None; }
    let (_, cov) = c.std_errors(&s.theta, q);
    Some((labels, q.corr.clone(), cov))
}

/// A matrix as table rows: the label, then one cell per column.
pub fn matrix_rows(labels: &[String], m: &[f64], cell: impl Fn(f64) -> String) -> Vec<Vec<String>> {
    let n = labels.len();
    (0..n).map(|a| std::iter::once(labels[a].clone()).chain((0..n).map(|b| cell(m[a * n + b]))).collect()).collect()
}

pub fn corr_cell(v: f64) -> String { if v.is_finite() { format!("{v:.4}") } else { "-".into() } }
pub fn cov_cell(v: f64) -> String { format!("{v:.4e}") }

/// Plain-text table: the first and last text columns left-aligned, numbers right-aligned.
pub fn text_table(head: &[&str], rows: &[Vec<String>]) -> String {
    let n = head.len();
    let w: Vec<usize> = (0..n).map(|j| rows.iter().map(|r| r[j].len()).chain([head[j].len()]).max().unwrap_or(0)).collect();
    let left = |j: usize| j == 0 || matches!(head[j], "Verdict" | "Measured" | "Data set");
    let line = |cells: Vec<&str>| -> String {
        cells.iter().enumerate().map(|(j, c)| if left(j) { format!("{c:<w$}", w = w[j]) } else { format!("{c:>w$}", w = w[j]) })
            .collect::<Vec<_>>().join("  ").trim_end().to_string()
    };
    let mut s = line(head.to_vec()) + "\n";
    s += &"-".repeat(w.iter().sum::<usize>() + 2 * (n - 1));
    s += "\n";
    for r in rows { s += &line(r.iter().map(|c| c.as_str()).collect()); s += "\n"; }
    s
}

/// Label/value rows as text.
pub fn text_rows(rows: &[Row]) -> String {
    let w = rows.iter().map(|r| r.0.len()).max().unwrap_or(0);
    rows.iter().map(|r| format!("{:<w$} : {}\n", r.0, r.1)).collect()
}

/// The priors of a compiled problem's estimated parameters: (label, plain description).
pub fn priors(c: &Compiled) -> Vec<(String, String)> {
    c.free.iter().filter_map(|f| {
        let p = c.def.params.iter().find(|p| p.id == f.id)?.prior.as_ref()?;
        let d = crate::project::PriorSetting::from_engine(p).map_or_else(|| "a prior".to_string(), |s| s.describe());
        Some((f.label.clone(), d))
    }).collect()
}
