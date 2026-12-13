//! Beyond the quick (Fisher) verdicts: profile likelihoods, the bootstrap, and prediction bands for a run.

use crate::compile::{Compiled, FreeParam, ParamKind, Verdict, VerdictKind};
use roadrunner_nitro::fit::predict::{PredPoint, Prediction};
use roadrunner_nitro::fit::trf::Status;
use roadrunner_nitro::fit::{BootstrapOptions, End, Kind, ProfileOptions, Value, bootstrap, profile};

/// The engine's progress callback: (done, total, best) -> cancel.
pub type Progress<'a> = &'a (dyn Fn(usize, usize, f64) -> bool + Sync);

/// One parameter's profile: (value in model units, objective above the optimum) and its verdict.
#[derive(Clone, Debug)]
pub struct ProfileView {
    pub free_index: usize,
    pub label: String,
    pub points: Vec<[f64; 2]>,
    pub verdict: Verdict,
    /// Why each side ended, in words (when not by crossing the threshold).
    pub note: Option<String>,
}

#[derive(Clone, Debug)]
pub struct ProfileResult {
    /// The rise of the objective that ends a 95% interval.
    pub threshold: f64,
    pub params: Vec<ProfileView>,
    /// A profile met a point better than the fit: (how much lower), so the fit was not at the optimum.
    pub better: Option<f64>,
}

/// Profile likelihoods of the free parameters `which` (indices into `c.free`; empty: every non-noise one) from
/// theta, a fit.
pub fn profiles(c: &Compiled, theta: &[f64], which: &[usize], threads: usize, progress: Progress) -> Result<ProfileResult, String> {
    let ks: Vec<usize> = if which.is_empty() { (0..c.free.len()).filter(|&k| c.free[k].kind == ParamKind::Model).collect() } else { which.to_vec() };
    let o = ProfileOptions { params: ks, threads, ..Default::default() };
    let pr = profile(&c.problem, theta, &o, Some(progress))?;
    let params = pr.params.iter().map(|pp| {
        let f = &c.free[pp.index];
        let points = pp.points.iter().map(|q| [f.unscale(q.value), q.nllh - pr.f_opt]).collect();
        let (lb, ub) = (f.lower, f.upper);
        let lo = pp.lower.map(|x| f.unscale(x));
        let hi = pp.upper.map(|x| f.unscale(x));
        let closed = |e: End| e == End::Threshold;
        let kind = match (closed(pp.end_lower), closed(pp.end_upper)) {
            (true, true) => match (lo, hi) { (Some(a), Some(b)) if f.log && b / a > 100.0 => VerdictKind::Poor, _ => VerdictKind::Well },
            (true, false) => VerdictKind::LowerOnly,
            (false, true) => VerdictKind::UpperOnly,
            (false, false) => VerdictKind::NotDetermined,
        };
        let side = |e: End, which: &str| (!closed(e)).then(|| format!("{which}: {}", e.message()));
        let notes: Vec<String> = [side(pp.end_lower, "lower side"), side(pp.end_upper, "upper side")].into_iter().flatten().collect();
        ProfileView { free_index: pp.index, label: f.label.clone(), points, verdict: Verdict { kind, lower: lo.unwrap_or(lb), upper: hi.unwrap_or(ub) },
                      note: (!notes.is_empty()).then(|| notes.join("; ")) }
    }).collect();
    Ok(ProfileResult { threshold: pr.threshold, params, better: pr.better.map(|b| pr.f_opt - b.0) })
}

/// One parameter's bootstrap: its replicate values (model units), 95% interval and median.
#[derive(Clone, Debug)]
pub struct BootView {
    pub free_index: usize,
    pub label: String,
    pub values: Vec<f64>,
    pub lower: f64,
    pub upper: f64,
    pub median: f64,
    /// The fit is at a bound: the interval can look narrow although the data do not determine the parameter.
    pub at_bound: bool,
}

/// How the bootstrap's replicate data sets are made.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum BootKind {
    /// Simulated from the fit, with noise drawn from the noise model (normal, of the fitted size).
    #[default]
    Parametric,
    /// The fit plus the fit's own residuals, drawn with replacement (standardized by each measurement's error).
    Residuals,
    /// The measurements themselves, drawn with replacement.
    Resampled,
}

impl BootKind {
    pub const ALL: [BootKind; 3] = [BootKind::Parametric, BootKind::Residuals, BootKind::Resampled];
    /// The name on screen.
    pub fn label(self) -> &'static str {
        match self { BootKind::Parametric => "parametric", BootKind::Residuals => "residuals", BootKind::Resampled => "resampled" }
    }
    /// What a replicate data set is, in a few words (the report, tooltips).
    pub fn describe(self) -> &'static str {
        match self {
            BootKind::Parametric => "simulated from the fit with new noise of the fitted size (parametric)",
            BootKind::Residuals => "the fit plus its own residuals, drawn at random (residuals)",
            BootKind::Resampled => "drawn from the measurements themselves (resampled)",
        }
    }
    fn engine(self) -> Kind {
        match self { BootKind::Parametric => Kind::Parametric, BootKind::Residuals => Kind::Residual, BootKind::Resampled => Kind::Nonparametric }
    }
}

#[derive(Clone, Debug)]
pub struct BootResult {
    pub params: Vec<BootView>,
    pub n_used: usize,
    pub n_failed: usize,
    pub kind: BootKind,
    /// local fits per replicate (1: one from the fit; more: also from points spread over the bounds)
    pub starts: usize,
    /// why the replicates left out stopped, with how many: (reason, count), most common first
    pub left_out: Vec<(String, usize)>,
    /// Every used replicate's free parameters (on their scales), members x free, for prediction bands.
    pub thetas: Vec<f64>,
}

/// Bootstrap from theta: `n` replicates of the given kind, each fitted from theta (starts 1) or also from starts - 1
/// points spread over the bounds, the best fit kept. One start from theta can miss a replicate's best point and
/// lose fits that stall in flat valleys; the ones lost are those the data constrain least, so the intervals come out
/// too narrow.
#[allow(clippy::too_many_arguments)]
pub fn run_bootstrap(c: &Compiled, theta: &[f64], n: usize, kind: BootKind, starts: usize, seed: u64, threads: usize, progress: Progress) -> Result<BootResult, String> {
    let o = BootstrapOptions { kind: kind.engine(), n, seed, threads, starts: starts.max(1), ..Default::default() };
    let b = bootstrap(&c.problem, theta, &o, Some(progress))?;
    let ok = |r: &roadrunner_nitro::fit::Replicate| !matches!(r.status, Status::Failed | Status::MaxEval | Status::Cancelled) && r.nllh.is_finite();
    let used: Vec<&Vec<f64>> = b.replicates.iter().filter(|r| ok(r)).map(|r| &r.x).collect();
    let mut left_out: Vec<(String, usize)> = vec![];
    for r in b.replicates.iter().filter(|r| !ok(r)) {
        let m = if r.status == Status::MaxEval { "ran out of evaluations".to_string() } else { r.status.message().to_string() };
        match left_out.iter_mut().find(|(k, _)| *k == m) { Some(e) => e.1 += 1, None => left_out.push((m, 1)) }
    }
    left_out.sort_by(|a, b| b.1.cmp(&a.1));
    let params = c.free.iter().enumerate().filter(|(_, f)| f.kind == ParamKind::Model).map(|(k, f)| BootView {
        free_index: k, label: f.label.clone(), values: used.iter().map(|x| f.unscale(x[k])).collect(),
        lower: f.unscale(b.lower[k]), upper: f.unscale(b.upper[k]), median: f.unscale(b.median[k]), at_bound: b.at_bound[k],
    }).collect();
    Ok(BootResult { params, n_used: used.len(), n_failed: b.n_failed, kind, starts: starts.max(1), left_out,
                    thetas: used.iter().flat_map(|x| x.iter().copied()).collect() })
}

/// The two-sided 95% multiplier of a standard error estimated with `df` degrees of freedom: Student's t quantile,
/// from the engine (exact), tending to 1.96 for many.
pub fn t95(df: usize) -> f64 { roadrunner_nitro::fit::t_quantile(0.975, df as f64) }

/// Where a prediction band comes from.
pub enum Band<'a> {
    /// Linearised, from a covariance of the free parameters (n x n, row-major, on their scales).
    Linear(&'a [f64]),
    /// Percentiles over an ensemble of parameter vectors (members x free, row-major).
    Ensemble(&'a [f64]),
}

/// A predicted curve: per time, the value at theta and a 95% band.
#[derive(Clone, Debug)]
pub struct PredCurve { pub column: String, pub times: Vec<f64>, pub value: Vec<f64>, pub lower: Vec<f64>, pub upper: Vec<f64> }

impl Compiled {
    /// Predict run `run` (an index into `runs`) from 0 to `t_end`, optionally with its input set to `dose`, for
    /// every measured column of its data set, with a 95% band.
    pub fn predict(&self, run: usize, t_end: f64, dose: Option<f64>, theta: &[f64], band: Band) -> Result<Vec<PredCurve>, String> {
        let r = self.runs.get(run).ok_or("no such run")?;
        if !(t_end > 0.0) { return Err("The end time must be above 0.".into()); }
        let mut ov = r.overrides.clone();
        if let (Some(x), Some((_, target, factor, _))) = (dose, &r.input) {
            match ov.iter_mut().find(|o| &o.0 == target) { Some(o) => o.1 = Value::Num(x * factor), None => ov.push((target.clone(), Value::Num(x * factor))) }
        }
        let id = "__predict".to_string();
        let preeq = if r.start_own { id.clone() } else { r.preeq.clone() };
        let times: Vec<f64> = (0..150).map(|k| t_end * k as f64 / 149.0).collect();
        let points: Vec<PredPoint> = r.outputs.iter().flat_map(|(_, o)| times.iter().map(|&t| PredPoint { condition: id.clone(), preeq: preeq.clone(), output: o.clone(), time: t })).collect();
        let pred = Prediction::new(&self.def, &[(id.clone(), ov)], &points, 1e-8, 1e-12)?;
        let n = times.len();
        let (mid, lo, hi): (Vec<f64>, Vec<f64>, Vec<f64>) = match band {
            Band::Linear(cov) => {
                let (b, t) = (pred.linear(theta, cov, 0.95)?, self.band_multiplier());
                (b.iter().map(|x| x[0]).collect(), b.iter().map(|x| x[0] - t * x[1]).collect(), b.iter().map(|x| x[0] + t * x[1]).collect())
            }
            Band::Ensemble(thetas) => {
                let v = pred.values(theta)?;
                let (b, _) = pred.ensemble(thetas, 0.95)?;
                (v, b.iter().map(|x| x[1]).collect(), b.iter().map(|x| x[2]).collect())
            }
        };
        Ok(r.outputs.iter().enumerate().map(|(k, (col, _))| PredCurve {
            column: col.clone(), times: times.clone(),
            value: mid[k * n..(k + 1) * n].to_vec(), lower: lo[k * n..(k + 1) * n].to_vec(), upper: hi[k * n..(k + 1) * n].to_vec(),
        }).collect())
    }

    /// A short name for a run, for the Predict tab: "<data set>" or "<data set>: <run>".
    pub fn run_name(&self, run: usize, dataset_names: &[String]) -> String {
        let r = &self.runs[run];
        let d = dataset_names.get(r.dataset).map_or("?", String::as_str);
        if r.label.is_empty() { d.to_string() } else { format!("{d}: {}", r.label) }
    }

    pub fn free_param(&self, k: usize) -> &FreeParam { &self.free[k] }

    /// The degrees of freedom of the error levels estimated from the data: measurements less the model's estimated
    /// parameters (the error levels not counted). None when no error is estimated: the data give them all.
    pub fn error_dof(&self) -> Option<f64> {
        if !self.free.iter().any(|f| f.kind == ParamKind::Noise) { return None; }
        let p = self.free.iter().filter(|f| f.kind != ParamKind::Noise).count();
        Some(self.def.measurements.len() as f64 - p as f64)
    }

    /// The multiplier of a 95% interval or band from the covariance: Student's t with `error_dof` degrees of freedom
    /// when an error level is estimated, 1.96 when the data give the errors.
    pub fn band_multiplier(&self) -> f64 {
        match self.error_dof() { Some(d) => roadrunner_nitro::fit::t_quantile(0.975, d), None => 1.959963984540054 }
    }

    /// The factor that turns an error level estimated by maximum likelihood (its square the residual sum of squares
    /// over n) into the usual estimate (over n - p): sqrt(n / (n - p)); 1 when no error is estimated.
    pub fn error_correction(&self) -> f64 {
        match self.error_dof() {
            Some(d) => (self.def.measurements.len() as f64 / d).sqrt(),
            None => 1.0,
        }
    }
}
