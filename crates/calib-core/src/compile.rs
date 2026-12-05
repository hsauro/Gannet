//! From the project (model, data sets, connections, parameter settings) to the engine's fitting problem, and the
//! checks the Setup steps show. Level 0 and 1: every data set is one run under the model's own conditions.

use crate::data::{Dataset, Role};
use crate::model::ModelInfo;
use crate::project::Project;
use roadrunner_nitro::fit::predict::{PredPoint, Prediction};
use roadrunner_nitro::fit::{Measurement, Noise, ObservableDef, ParamDef, Problem, ProblemDef, Scale, Value, fisher};
use std::sync::Arc;

// ------------------------------------------------------------------ checks

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step { Model, Data, Connect, Fit }

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Level { Note, Warning, Error }

#[derive(Clone, Debug)]
pub struct Issue { pub step: Step, pub level: Level, pub text: String }

fn issue(step: Step, level: Level, text: impl Into<String>) -> Issue { Issue { step, level, text: text.into() } }

/// Everything wrong or guessed, per step. An Error blocks the fit.
pub fn check(project: &Project, info: &Result<ModelInfo, String>) -> Vec<Issue> {
    let mut out = vec![];
    match info {
        Err(_) if project.model.trim().is_empty() => out.push(issue(Step::Model, Level::Error, "Write a model, or open an Antimony file.")),
        Err(e) => out.push(issue(Step::Model, Level::Error, format!("The model has errors: {}", e.lines().next().unwrap_or(e)))),
        Ok(_) => {}
    }
    if project.datasets.is_empty() { out.push(issue(Step::Data, Level::Error, "Import a data set.")); }
    else if project.enabled().next().is_none() { out.push(issue(Step::Data, Level::Error, "Every data set is unticked.")); }
    // without a model, the connections cannot be checked against it
    let species = match info { Ok(i) => i.species_ids(), Err(_) => vec![] };
    let have_model = info.is_ok();
    for (_, d) in project.enabled() {
        if d.time_column().is_none() { out.push(issue(Step::Data, Level::Error, format!("{}: no column has the role Time.", d.name))); }
        if d.measured().next().is_none() { out.push(issue(Step::Data, Level::Error, format!("{}: no column has the role Measured.", d.name))); }
        for c in d.measured() {
            if c.target.is_empty() {
                out.push(issue(Step::Connect, Level::Error, format!("{}: column {} is not connected to the model.", d.name, c.name)));
            } else if have_model && !species.contains(&c.target) {
                out.push(issue(Step::Connect, Level::Error, format!("{}: column {} is connected to {}, which is not in the model.", d.name, c.name, c.target)));
            }
            match (d.error_column(&c.name), c.use_error_column) {
                (Some(e), true) => {
                    let missing = c.values.iter().zip(&e.values).filter(|(v, s)| v.is_some() && !s.is_some_and(|s| s > 0.0)).count();
                    if missing > 0 {
                        out.push(issue(Step::Connect, Level::Warning, format!("{}: {missing} values of {} have no usable error and are left out.", d.name, c.name)));
                    }
                }
                _ => out.push(issue(Step::Connect, Level::Note, format!("{}: errors of {} will be estimated by the program.", d.name, c.name))),
            }
        }
    }
    for p in &project.params {
        if p.estimate && !p.range_ok() {
            out.push(issue(Step::Fit, Level::Error, format!("{} needs a range (lower below upper{}).", p.id, if p.log { ", above 0 on a log scale" } else { "" })));
        }
    }
    out
}

// ------------------------------------------------------------------ compiled problem

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ParamKind { Model, Noise }

/// An estimated parameter, in the problem's order.
#[derive(Clone, Debug)]
pub struct FreeParam {
    pub id: String,
    /// What the grid shows: the model id, or a description for a generated parameter.
    pub label: String,
    pub kind: ParamKind,
    pub lower: f64,
    pub upper: f64,
    pub log: bool,
}

impl FreeParam {
    pub fn unscale(&self, x: f64) -> f64 { if self.log { 10f64.powf(x) } else { x } }
}

/// One Measured column of one data set: its points, in the order of the problem's measurements.
#[derive(Clone, Debug)]
pub struct Series {
    pub dataset: usize,
    pub column: String,
    pub target: String,
    pub points: Vec<[f64; 2]>,
    /// Error bars (sd) where the data give them.
    pub sd: Vec<Option<f64>>,
}

struct Curves { dataset: usize, targets: Vec<String>, times: Vec<f64>, pred: Prediction }

pub struct Compiled {
    pub def: ProblemDef,
    pub problem: Arc<Problem>,
    pub free: Vec<FreeParam>,
    pub series: Vec<Series>,
    /// Series index of every measurement of the problem.
    meas_series: Vec<usize>,
    curves: Vec<Curves>,
}

#[derive(Clone, Copy, PartialEq)]
enum Purpose { Fit, Suggest }

fn cond_id(i: usize) -> String { format!("d{i}") }
fn sigma_id(target: &str) -> String { format!("sigma_{target}") }

/// The largest |value| of the Measured columns connected to `target` with estimated errors (1 if none).
fn data_scale(project: &Project, target: &str) -> f64 {
    let m = project.enabled().flat_map(|(_, d)| d.measured().filter(|c| c.target == target).flat_map(|c| c.values.iter().flatten().map(|v| v.abs())))
        .fold(0.0, f64::max);
    if m > 0.0 { m } else { 1.0 }
}

pub fn compile(project: &Project, info: &ModelInfo) -> Result<Compiled, String> { compile_for(project, info, Purpose::Fit) }

fn compile_for(project: &Project, info: &ModelInfo, purpose: Purpose) -> Result<Compiled, String> {
    let mut def = ProblemDef { sbml: info.sbml.clone(), ..Default::default() };

    // model parameters
    for (id, value) in &info.params {
        let s = project.param(id).cloned().unwrap_or_else(|| crate::project::ParamSetting::default_for(id, *value));
        let estimate = match purpose { Purpose::Fit => s.estimate && s.range_ok(), Purpose::Suggest => s.range_ok() || *value > 0.0 };
        let p = if estimate {
            let (lb, ub) = if s.range_ok() { (s.lower, s.upper) } else { (value / 100.0, value * 100.0) };
            let log = if s.range_ok() { s.log } else { true };
            ParamDef { id: id.clone(), scale: if log { Scale::Log10 } else { Scale::Lin }, lb, ub, nominal: s.start.clamp(lb, ub), estimate: true, prior: None }
        } else {
            // held at its start value; a box around it that is always valid
            let v = s.start;
            ParamDef { id: id.clone(), scale: Scale::Lin, lb: v - v.abs() - 1.0, ub: v + v.abs() + 1.0, nominal: v, estimate: false, prior: None }
        };
        def.params.push(p);
    }

    // observables, noise parameters, conditions, measurements
    let mut series = vec![];
    let mut meas_series = vec![];
    let mut obs_ids: Vec<String> = vec![];
    for (i, d) in project.enabled() {
        def.conditions.push((cond_id(i), vec![]));
        let Some(tcol) = d.time_column() else { return Err(format!("{}: no Time column", d.name)) };
        for c in d.measured() {
            if c.target.is_empty() { return Err(format!("{}: column {} is not connected", d.name, c.name)); }
            let err = d.error_column(&c.name).filter(|_| c.use_error_column);
            let obs = if err.is_some() { format!("obs_{}__sd", c.target) } else { format!("obs_{}", c.target) };
            if !obs_ids.contains(&obs) {
                let noise_formula = if err.is_some() {
                    format!("noiseParameter1_{obs}")
                } else {
                    let sid = sigma_id(&c.target);
                    if !def.params.iter().any(|p| p.id == sid) {
                        let m = data_scale(project, &c.target);
                        // Suggest needs a least-squares problem: the noise is fixed there.
                        def.params.push(ParamDef { id: sid.clone(), scale: Scale::Log10, lb: m * 1e-4, ub: m * 10.0, nominal: m * 0.05,
                                                   estimate: purpose == Purpose::Fit, prior: None });
                    }
                    sid
                };
                def.observables.push(ObservableDef { id: obs.clone(), formula: c.target.clone(), noise_formula, noise: Noise::Normal, transform: Scale::Lin });
                obs_ids.push(obs.clone());
            }
            let si = series.len();
            let mut s = Series { dataset: i, column: c.name.clone(), target: c.target.clone(), points: vec![], sd: vec![] };
            for (r, v) in c.values.iter().enumerate() {
                let (Some(v), Some(t)) = (*v, tcol.values.get(r).copied().flatten()) else { continue };
                let sd = err.and_then(|e| e.values.get(r).copied().flatten());
                let noise_parameters = match (err.is_some(), sd) {
                    (true, Some(sd)) if sd > 0.0 => vec![Value::Num(sd)],
                    (true, _) => continue, // no usable error: left out (check() says so)
                    (false, _) => vec![],
                };
                def.measurements.push(Measurement { condition: cond_id(i), observable: obs.clone(), time: t, value: v, noise_parameters, ..Default::default() });
                meas_series.push(si);
                s.points.push([t, v]);
                s.sd.push(sd);
            }
            series.push(s);
        }
    }
    if def.measurements.is_empty() { return Err("No measurement to fit.".into()); }

    let problem = Problem::new(def.clone())?;
    let free = problem.free_ids().into_iter().map(|id| {
        let p = def.params.iter().find(|p| p.id == id).unwrap();
        let (kind, label) = match id.strip_prefix("sigma_") {
            Some(t) if !info.params.iter().any(|q| q.0 == id) => (ParamKind::Noise, format!("error of {t}")),
            _ => (ParamKind::Model, id.clone()),
        };
        FreeParam { id: id.clone(), label, kind, lower: p.lb, upper: p.ub, log: p.scale == Scale::Log10 }
    }).collect();

    // dense curves per data set, for the plots
    let mut curves = vec![];
    if purpose == Purpose::Fit {
        for (i, _) in project.enabled() {
            let targets: Vec<String> = series.iter().filter(|s| s.dataset == i).map(|s| s.target.clone())
                .fold(vec![], |mut v, t| { if !v.contains(&t) { v.push(t) } v });
            let ts: Vec<f64> = series.iter().filter(|s| s.dataset == i).flat_map(|s| s.points.iter().map(|p| p[0])).collect();
            if targets.is_empty() || ts.is_empty() { continue; }
            let (lo, hi) = (ts.iter().copied().fold(0.0, f64::min), ts.iter().copied().fold(f64::MIN, f64::max));
            let hi = if hi > lo { hi } else { lo + 1.0 };
            let times: Vec<f64> = (0..200).map(|k| lo + (hi - lo) * k as f64 / 199.0).collect();
            let points: Vec<PredPoint> = targets.iter().flat_map(|t| times.iter().map(move |&time| PredPoint { condition: cond_id(i), preeq: String::new(), output: t.clone(), time })).collect();
            let pred = Prediction::new(&def, &[], &points, 1e-8, 1e-12)?;
            curves.push(Curves { dataset: i, targets, times, pred });
        }
    }
    Ok(Compiled { def, problem: Arc::new(problem), free, series, meas_series, curves })
}

impl Compiled {
    /// The start values on the parameter scales (the first start of a fit).
    pub fn start_theta(&self) -> Vec<f64> { self.problem.nominal() }

    /// Model curves of data set `dataset` at theta: (model quantity, points).
    pub fn curves(&self, dataset: usize, theta: &[f64]) -> Result<Vec<(String, Vec<[f64; 2]>)>, String> {
        let Some(c) = self.curves.iter().find(|c| c.dataset == dataset) else { return Ok(vec![]) };
        let v = c.pred.values(theta)?;
        let n = c.times.len();
        Ok(c.targets.iter().enumerate().map(|(k, t)| (t.clone(), c.times.iter().zip(&v[k * n..(k + 1) * n]).map(|(&x, &y)| [x, y]).collect())).collect())
    }

    /// Residuals (data minus model) at theta, one list of (time, residual) per series.
    pub fn residuals(&self, theta: &[f64]) -> Result<Vec<Vec<[f64; 2]>>, String> {
        let (y, _) = self.problem.predict(theta)?;
        let mut out = vec![vec![]; self.series.len()];
        for ((m, yi), &si) in self.def.measurements.iter().zip(y).zip(&self.meas_series) { out[si].push([m.time, m.value - yi]); }
        Ok(out)
    }

    /// Series whose data and model differ by more than 100x at theta: a missing unit conversion or scale factor.
    pub fn scale_warnings(&self, theta: &[f64], names: &[String]) -> Vec<String> {
        let Ok((y, _)) = self.problem.predict(theta) else { return vec![] };
        let mut out = vec![];
        for (si, s) in self.series.iter().enumerate() {
            let med = |v: Vec<f64>| { let mut v: Vec<f64> = v.into_iter().filter(|x| x.is_finite()).collect(); v.sort_by(f64::total_cmp); v.get(v.len() / 2).copied().unwrap_or(0.0) };
            let data = med(s.points.iter().map(|p| p[1].abs()).collect());
            let model = med(self.meas_series.iter().zip(&y).filter(|(i, _)| **i == si).map(|(_, v)| v.abs()).collect());
            if data > 0.0 && model > 0.0 && (data / model > 100.0 || model / data > 100.0) {
                let name = names.get(s.dataset).map_or("", String::as_str);
                out.push(format!("{name}: {} is about {:.0}x the model's {}. Is a unit conversion or a scale factor missing?",
                                 s.column, data / model, s.target));
            }
        }
        out
    }

    /// Fisher-information verdicts at theta, one per free parameter (None for noise parameters). Estimated
    /// noise levels are held at their values at theta, which the Fisher calculation needs (least squares).
    pub fn verdicts(&self, theta: &[f64]) -> Result<Vec<Option<Verdict>>, String> {
        let mut def = self.def.clone();
        let mut keep = vec![];
        for (k, f) in self.free.iter().enumerate() {
            if f.kind == ParamKind::Noise {
                let p = def.params.iter_mut().find(|p| p.id == f.id).unwrap();
                (p.estimate, p.nominal) = (false, f.unscale(theta[k]));
            } else {
                keep.push(k);
            }
        }
        if keep.is_empty() { return Ok(vec![None; self.free.len()]); }
        let p2 = if keep.len() == self.free.len() { None } else { Some(Problem::new(def)?) };
        let p = p2.as_ref().unwrap_or(&self.problem);
        let th: Vec<f64> = keep.iter().map(|&k| theta[k]).collect();
        let fi = fisher(p, &th, 0.95)?;
        let mut out = vec![None; self.free.len()];
        for (j, &k) in keep.iter().enumerate() {
            let f = &self.free[k];
            let (lb, ub) = (to_scale(f, f.lower), to_scale(f, f.upper));
            let (lo, hi) = (fi.lower[j], fi.upper[j]);
            let kind = if !fi.identifiable[j] || !fi.sd[j].is_finite() || (lo <= lb && hi >= ub) { VerdictKind::NotDetermined }
                else if hi >= ub { VerdictKind::LowerOnly }
                else if lo <= lb { VerdictKind::UpperOnly }
                else if f.log && hi - lo > 2.0 { VerdictKind::Poor }
                else { VerdictKind::Well };
            let clip = |x: f64| f.unscale(x.clamp(lb, ub));
            out[k] = Some(Verdict { kind, lower: clip(lo), upper: clip(hi) });
        }
        Ok(out)
    }
}

fn to_scale(f: &FreeParam, v: f64) -> f64 { if f.log { v.log10() } else { v } }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VerdictKind { Well, Poor, LowerOnly, UpperOnly, NotDetermined }

impl VerdictKind {
    pub fn label(self) -> &'static str {
        match self {
            VerdictKind::Well => "well determined",
            VerdictKind::Poor => "poorly determined",
            VerdictKind::LowerOnly => "lower limit only",
            VerdictKind::UpperOnly => "upper limit only",
            VerdictKind::NotDetermined => "not determined",
        }
    }
}

/// A parameter's quick verdict and its 95% interval in model units (clipped to its range).
#[derive(Clone, Copy, Debug)]
pub struct Verdict { pub kind: VerdictKind, pub lower: f64, pub upper: f64 }

// ------------------------------------------------------------------ suggest

/// How much each model parameter can inform the data, at the start values: the change in the weighted sum of
/// squares (in units of the noise) for a tenfold change of the parameter. Sorted, largest first. Noise levels are
/// held at a rough guess (5% of each quantity's largest value) or at the data's errors.
pub fn suggest(project: &Project, info: &ModelInfo) -> Result<Vec<(String, f64)>, String> {
    let c = compile_for(project, info, Purpose::Suggest)?;
    let theta = c.start_theta();
    let (_, sigma) = c.problem.predict(&theta)?;
    let (_, jac) = c.problem.predict_sens(&theta)?;
    let n = c.free.len();
    let mut out: Vec<(String, f64)> = c.free.iter().enumerate().filter(|(_, f)| f.kind == ParamKind::Model).map(|(j, f)| {
        let ss: f64 = sigma.iter().enumerate().map(|(i, s)| { let d = jac[i * n + j] / s; if d.is_finite() { d * d } else { 0.0 } }).sum();
        (f.id.clone(), ss.sqrt())
    }).collect();
    out.sort_by(|a, b| b.1.total_cmp(&a.1));
    Ok(out)
}

/// Rows read from a data set for the preview plot: (column name, points) for every Measured column.
pub fn preview_points(d: &Dataset) -> Vec<(String, Vec<[f64; 2]>)> {
    let Some(t) = d.time_column() else { return vec![] };
    d.columns.iter().filter(|c| c.role == Role::Measured).map(|c| {
        (c.name.clone(), c.values.iter().zip(&t.values).filter_map(|(v, t)| Some([(*t)?, (*v)?])).collect())
    }).collect()
}
