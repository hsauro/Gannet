//! From the project (model, data sets, connections, conditions, parameter settings) to the engine's fitting
//! problem, and the checks the Setup steps show.
//!
//! Each data set becomes one or more runs: one per distinct combination of its Input values and Group label (or a
//! single run). A run's conditions are what was different in the data set, then in its group, then its inputs
//! (later ones win). Identical conditions are merged, also across data sets, so they share one simulation and the
//! user never names a condition.

use crate::data::{CondSetting, Dataset, Measure, NoiseChoice, ReadOut, Role, StartChoice};
use crate::model::ModelInfo;
use crate::project::{Project, cond_unknown_id, scale_group_ids, scale_ids};
use roadrunner_nitro::fit::predict::{PredPoint, Prediction};
use roadrunner_nitro::fit::petab2::{EXPERIMENT_PAR, add_period_events};
use roadrunner_nitro::fit::{Measurement, Noise, ObservableDef, ParamDef, Problem, ProblemDef, Scale, Value, fisher};
use std::collections::HashMap;
use std::sync::Arc;

// ------------------------------------------------------------------ checks

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step { Model, Data, Connect, Fit }

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Level { Note, Warning, Error }

#[derive(Clone, Debug)]
pub struct Issue { pub step: Step, pub level: Level, pub text: String }

fn issue(step: Step, level: Level, text: impl Into<String>) -> Issue { Issue { step, level, text: text.into() } }

/// Whether every run of a data set sets `x`: an input column, a condition, or a condition in every group.
fn sets_everywhere(d: &Dataset, x: &str) -> bool {
    let has = |cs: &[CondSetting]| cs.iter().any(|c| c.target == x);
    if d.inputs().any(|c| c.sets == x) || has(&d.conditions) { return true; }
    let groups = d.group_values();
    !groups.is_empty() && groups.iter().all(|g| has(d.group_conditions(g)))
}

/// A value for `x` written in a data set's name: "time_course_L10", "L = 10", "L-0.5" give 10, 10 and 0.5.
pub fn value_in_name(name: &str, x: &str) -> Option<String> {
    let b = name.as_bytes();
    let word = |i: usize| i < b.len() && (b[i].is_ascii_alphanumeric());
    let mut from = 0;
    while let Some(k) = name[from..].find(x) {
        let (s, mut e) = (from + k, from + k + x.len());
        from = s + 1;
        if (s > 0 && word(s - 1) && b[s - 1].is_ascii_alphabetic()) || (e < b.len() && b[e].is_ascii_alphabetic()) { continue; }
        while e < b.len() && matches!(b[e], b' ' | b'_' | b'=' | b'-' | b':') { e += 1; }
        let v: String = name[e..].chars().take_while(|ch| ch.is_ascii_digit() || *ch == '.').collect();
        let v = v.trim_end_matches('.');
        if !v.is_empty() && v.parse::<f64>().is_ok() { return Some(v.to_string()); }
    }
    None
}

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
    let (species, settable) = match info {
        Ok(i) => (i.species_ids(), i.settable().into_iter().map(|s| s.0).collect::<Vec<_>>()),
        Err(_) => (vec![], vec![]),
    };
    let have_model = info.is_ok();
    let estimated = |id: &str| project.param(id).is_some_and(|p| p.estimate && !p.generated());
    // a quantity one data set varies as an input is an experimental setting: a data set that does not set it runs
    // with the model's value, which is rarely what was done (a time course "at L = 10" left at the model's L = 0)
    for (_, d) in project.enabled() {
        let mut warned: Vec<&str> = vec![];
        for (_, e) in project.enabled() {
            for c in e.inputs().filter(|c| !c.sets.is_empty()) {
                let x = c.sets.as_str();
                if std::ptr::eq(d, e) || warned.contains(&x) || sets_everywhere(d, x) { continue; }
                warned.push(x);
                let model = info.as_ref().ok().and_then(|i| i.value_of(x)).map_or(String::new(), |v| format!(" = {}", crate::num(v)));
                let hint = value_in_name(&d.name, x).map_or(String::new(), |v| format!(" Its name suggests {x} = {v}."));
                out.push(issue(Step::Connect, Level::Warning, format!(
                    "{}: {x} is not set here, though {} varies it, so these runs use the model's {x}{model}. If {x} was different in this experiment, set it under Conditions.{hint}",
                    d.name, e.name)));
            }
        }
    }
    for (_, d) in project.enabled() {
        let n = &d.name;
        match (d.readout, d.time_column().is_some()) {
            (ReadOut::EachTime, false) => out.push(issue(Step::Data, Level::Error,
                format!("{n}: no column has the role Time. Give one, or in step 3 choose to read values at a fixed time or at steady state."))),
            (ReadOut::FixedTime(_) | ReadOut::SteadyState, true) => out.push(issue(Step::Connect, Level::Note,
                format!("{n}: values are read {}, so the Time column is not used.", d.readout.label()))),
            _ => {}
        }
        if d.measured().next().is_none() { out.push(issue(Step::Data, Level::Error, format!("{n}: no column has the role Measured."))); }
        for c in d.inputs() {
            if c.sets.is_empty() {
                out.push(issue(Step::Connect, Level::Error, format!("{n}: input column {} does not say which model quantity it sets.", c.name)));
            } else if have_model && !settable.contains(&c.sets) {
                out.push(issue(Step::Connect, Level::Error, format!("{n}: input column {} sets {}, which is not in the model.", c.name, c.sets)));
            } else if estimated(&c.sets) {
                out.push(issue(Step::Connect, Level::Warning, format!("{n}: input column {} sets {}, which is also being estimated; the input wins in this data set.", c.name, c.sets)));
            }
        }
        if d.inputs().count() > 1 && d.readout != ReadOut::EachTime {
            out.push(issue(Step::Connect, Level::Note, format!("{n}: with two inputs no model curve is drawn against the dose; the fit is not affected.")));
        }
        let groups = d.group_values();
        let mut conds: Vec<&CondSetting> = d.conditions.iter().chain(d.preeq_in_effect()).chain(d.changes.iter().map(|c| &c.set)).collect();
        // changes during a run: after its start, and meaningful only along a time course
        let start = match d.start { StartChoice::StartAt(t) => t, _ => 0.0 };
        for c in d.changes.iter().filter(|c| !c.set.target.is_empty()) {
            if !(c.time > start) { out.push(issue(Step::Connect, Level::Error, format!("{n}: a change at time {} is not after the start of the run ({start}).", c.time))); }
        }
        if !d.changes.is_empty() && d.readout == ReadOut::SteadyState {
            out.push(issue(Step::Connect, Level::Warning, format!("{n}: values are read at steady state, where a change during the run makes no difference that can be timed.")));
        }
        for g in &d.group_settings { if groups.contains(&g.value) { conds.extend(&g.conditions); } }
        for c in conds {
            if c.target.is_empty() { out.push(issue(Step::Connect, Level::Warning, format!("{n}: a condition row has no quantity chosen yet; it is left out until one is."))); }
            else if have_model && !settable.contains(&c.target) { out.push(issue(Step::Connect, Level::Error, format!("{n}: condition on {}, which is not in the model.", c.target))); }
            else if !c.unknown && estimated(&c.target) {
                out.push(issue(Step::Connect, Level::Warning, format!("{n}: the conditions set {}, which is also being estimated; the condition wins in this data set.", c.target)));
            }
        }
        for c in d.measured() {
            if c.measure == Measure::Expression {
                if c.expr.trim().is_empty() { out.push(issue(Step::Connect, Level::Error, format!("{n}: column {} has an empty expression.", c.name))); }
            } else if c.target.is_empty() {
                out.push(issue(Step::Connect, Level::Error, format!("{n}: column {} is not connected to the model.", c.name)));
            } else if have_model && !species.contains(&c.target) {
                out.push(issue(Step::Connect, Level::Error, format!("{n}: column {} is connected to {}, which is not in the model.", c.name, c.target)));
            }
            if c.log_data {
                let bad = c.values.iter().flatten().filter(|v| !(**v > 0.0)).count();
                if bad > 0 { out.push(issue(Step::Connect, Level::Warning, format!("{n}: {bad} {} of {} {} 0 or below and cannot be compared on a log scale; {} left out.",
                    if bad == 1 { "value" } else { "values" }, c.name, if bad == 1 { "is" } else { "are" }, if bad == 1 { "it is" } else { "they are" }))); }
                if !matches!(c.noise, NoiseChoice::Auto | NoiseChoice::Constant | NoiseChoice::Robust | NoiseChoice::FromColumn | NoiseChoice::Formula) {
                    out.push(issue(Step::Connect, Level::Note, format!("{n}: on a log scale the errors of {} are estimated by the program.", c.name)));
                }
                continue;
            }
            let errc = d.error_column(&c.name);
            if c.noise == NoiseChoice::Formula && c.noise_expr.trim().is_empty() {
                out.push(issue(Step::Connect, Level::Error, format!("{n}: the error formula of {} is empty.", c.name)));
            }
            match c.noise_in_effect(errc.is_some()) {
                NoiseChoice::FromColumn => {
                    let e = errc.unwrap();
                    let missing = c.values.iter().zip(&e.values).filter(|(v, s)| v.is_some() && !s.is_some_and(|s| s > 0.0)).count();
                    if missing > 0 {
                        out.push(issue(Step::Connect, Level::Warning, format!("{n}: {missing} values of {} have no usable error and are left out.", c.name)));
                    }
                }
                NoiseChoice::Constant if c.noise == NoiseChoice::Auto => {
                    out.push(issue(Step::Connect, Level::Note, format!("{n}: errors of {} will be estimated by the program.", c.name)));
                }
                _ => {}
            }
        }
    }
    for p in &project.params {
        if p.estimate && !p.range_ok() {
            out.push(issue(Step::Fit, Level::Error, format!("{} needs a range (lower below upper{}).", p.shown(), if p.log { ", above 0 on a log scale" } else { "" })));
        }
        if let (true, Some(pr)) = (p.estimate, &p.prior) {
            if let Err(e) = pr.to_engine() { out.push(issue(Step::Fit, Level::Error, format!("The prior on {} is not valid: {e}.", p.shown()))); }
        }
    }
    out
}

// ------------------------------------------------------------------ runs and conditions

/// One run of a data set: its rows and conditions.
struct Run {
    label: String,
    rows: Vec<usize>,
    pub(crate) overrides: Vec<(String, Value)>,
    /// The conditions with every input at 0 (the "at rest" start).
    baseline: Vec<(String, Value)>,
    /// The first input's value as written (the dose axis).
    dose: Option<f64>,
    group: Option<String>,
}

fn put(v: &mut Vec<(String, Value)>, target: &str, value: Value) {
    match v.iter_mut().find(|x| x.0 == target) { Some(x) => x.1 = value, None => v.push((target.to_string(), value)) }
}

/// The group name that gives the run-up's own unknowns their own parameters (not the run's).
pub const PREEQ_GROUP: &str = "before the run";

/// The group name of the unknowns of changes at time `t` during a run.
pub fn change_group(t: f64) -> String { format!("at time {t}") }

/// The experiment number of each data set with changes during its runs (data set index -> 1, 2, ...): its runs
/// set the engine's experiment parameter to it, so only their period events fire.
fn experiments(project: &Project) -> HashMap<usize, usize> {
    let mut out = HashMap::new();
    for (i, d) in project.enabled() {
        if d.changes.iter().any(|c| !c.set.target.is_empty()) { let j = out.len() + 1; out.insert(i, j); }
    }
    out
}

/// Changes of data set `d` grouped by time, in time order: (time, [(target, value)]).
fn timed_changes(d: &Dataset) -> Vec<(f64, Vec<(String, Value)>)> {
    let mut times: Vec<f64> = vec![];
    for c in d.changes.iter().filter(|c| !c.set.target.is_empty()) { if !times.iter().any(|t| t.to_bits() == c.time.to_bits()) { times.push(c.time); } }
    times.sort_by(f64::total_cmp);
    times.iter().map(|&t| {
        let set = d.changes.iter().filter(|c| !c.set.target.is_empty() && c.time.to_bits() == t.to_bits())
            .map(|c| (c.set.target.clone(), cond_value(&c.set, &d.name, Some(&change_group(t))))).collect();
        (t, set)
    }).collect()
}

fn cond_value(c: &CondSetting, dataset: &str, group: Option<&str>) -> Value {
    if c.unknown { Value::Par(cond_unknown_id(c, dataset, group)) } else { Value::Num(c.value) }
}

/// The fixed and group conditions of a run (before its inputs).
fn base_conditions(d: &Dataset, group: Option<&str>) -> Vec<(String, Value)> {
    let mut v = vec![];
    // a row still being filled in (no quantity chosen yet) is left out, so the preview keeps drawing meanwhile
    for c in d.conditions.iter().filter(|c| !c.target.is_empty()) { put(&mut v, &c.target, cond_value(c, &d.name, None)); }
    if let Some(g) = group { for c in d.group_conditions(g).iter().filter(|c| !c.target.is_empty()) { put(&mut v, &c.target, cond_value(c, &d.name, Some(g))); } }
    v
}

fn runs_of(d: &Dataset) -> Vec<Run> {
    let inputs: Vec<_> = d.inputs().collect();
    let gcol = d.group_column();
    let mut runs: Vec<Run> = vec![];
    let mut keys: Vec<(Vec<u64>, Option<String>)> = vec![];
    for r in 0..d.n_rows() {
        let vals: Option<Vec<f64>> = inputs.iter().map(|c| c.values.get(r).copied().flatten()).collect();
        let Some(vals) = vals else { continue }; // an input left blank: the row cannot be placed
        let group = gcol.map(|g| g.cell(r)).filter(|s| !s.trim().is_empty());
        if gcol.is_some() && group.is_none() { continue; }
        let key = (vals.iter().map(|v| v.to_bits()).collect::<Vec<_>>(), group.clone());
        if let Some(k) = keys.iter().position(|x| *x == key) { runs[k].rows.push(r); continue; }
        let base = base_conditions(d, group.as_deref());
        let (mut overrides, mut baseline) = (base.clone(), base);
        for (c, v) in inputs.iter().zip(&vals) {
            put(&mut overrides, &c.sets, Value::Num(v * c.factor));
            put(&mut baseline, &c.sets, Value::Num(0.0));
        }
        let mut parts: Vec<String> = inputs.iter().zip(&vals).map(|(c, v)| format!("{} {v}", c.name)).collect();
        if let Some(g) = &group { parts.push(g.clone()); }
        keys.push(key);
        runs.push(Run { label: parts.join(", "), rows: vec![r], overrides, baseline, dose: vals.first().copied(), group });
    }
    runs
}

/// The problem's conditions, merged by content.
#[derive(Default)]
struct Conditions { list: Vec<(String, Vec<(String, Value)>)>, starts: Vec<(String, f64)>, keys: HashMap<String, String> }

impl Conditions {
    fn id(&mut self, overrides: &[(String, Value)], t0: Option<f64>) -> String {
        let mut parts: Vec<String> = overrides.iter().map(|(t, v)| format!("{t}={v:?}")).collect();
        parts.sort();
        if let Some(t) = t0 { parts.push(format!("@{t}")); }
        let key = parts.join(";");
        if let Some(id) = self.keys.get(&key) { return id.clone(); }
        let id = format!("c{}", self.list.len());
        self.list.push((id.clone(), overrides.to_vec()));
        if let Some(t) = t0 { self.starts.push((id.clone(), t)); }
        self.keys.insert(key, id.clone());
        id
    }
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

/// One Measured column in one run of one data set: its points (x = time, or the dose), in the order of the
/// problem's measurements.
#[derive(Clone, Debug)]
pub struct Series {
    pub dataset: usize,
    pub column: String,
    /// The model side, as shown ("S1", "scale x pERK", an expression).
    pub target: String,
    /// The observable the model curve draws.
    pub output: String,
    /// The column has a scale factor or an expression (no unit check).
    pub free_scale: bool,
    /// The run, as the plots name it ("EGF_ngml 10, wt"; empty for a single run).
    pub run: String,
    /// The run's Group label ("" if none).
    pub group: String,
    pub points: Vec<[f64; 2]>,
    /// Error bars (sd) where the data give them.
    pub sd: Vec<Option<f64>>,
}

impl Series {
    pub fn name(&self) -> String { if self.run.is_empty() { self.column.clone() } else { format!("{} ({})", self.column, self.run) } }
}

/// The x axis of a data set's plots: its label, and whether it is drawn on a log scale.
#[derive(Clone, Debug)]
pub struct Axis { pub label: String, pub log: bool }

struct CurveItem { target: String, run: String, xs: Vec<f64> }
struct Curves { dataset: usize, items: Vec<CurveItem>, pred: Prediction }

/// A run of a data set, kept for predictions.
#[derive(Clone, Debug)]
pub struct RunInfo {
    pub dataset: usize,
    /// As the plots name it ("" for a data set's single run).
    pub label: String,
    pub(crate) overrides: Vec<(String, Value)>,
    pub(crate) preeq: String,
    pub(crate) start_own: bool,
    /// The first Input column: its name, the quantity it sets, its unit factor, and this run's value.
    pub input: Option<(String, String, f64, f64)>,
    /// The observables (curves) of the data set's measured columns: (column name, observable id).
    pub outputs: Vec<(String, String)>,
}

pub struct Compiled {
    pub def: ProblemDef,
    /// Every run of every data set in the fit.
    pub runs: Vec<RunInfo>,
    pub problem: Arc<Problem>,
    pub free: Vec<FreeParam>,
    pub series: Vec<Series>,
    /// The x axis per data set index.
    pub axes: HashMap<usize, Axis>,
    /// Series index of every measurement of the problem.
    meas_series: Vec<usize>,
    curves: Vec<Curves>,
}

#[derive(Clone, Copy, PartialEq)]
enum Purpose { Fit, Suggest }

/// The largest |value| of the Measured columns connected to `target` (1 if none).
fn data_scale(project: &Project, target: &str) -> f64 {
    let m = project.enabled().flat_map(|(_, d)| d.measured().filter(|c| c.target == target).flat_map(|c| c.values.iter().flatten().map(|v| v.abs())))
        .fold(0.0, f64::max);
    if m > 0.0 { m } else { 1.0 }
}

pub fn compile(project: &Project, info: &ModelInfo) -> Result<Compiled, String> { compile_for(project, info, Purpose::Fit) }

/// The noise parameters a compile creates, with their labels.
struct NoiseParams<'a> { def: &'a mut ProblemDef, labels: HashMap<String, String>, purpose: Purpose }

impl NoiseParams<'_> {
    /// Add an estimated noise parameter once (held fixed when suggesting, which needs least squares).
    fn add(&mut self, id: &str, label: String, lb: f64, ub: f64, nominal: f64) {
        if self.labels.contains_key(id) { return; }
        self.def.params.push(ParamDef { id: id.into(), scale: Scale::Log10, lb, ub, nominal, estimate: self.purpose == Purpose::Fit, prior: None });
        self.labels.insert(id.into(), label);
    }
}

fn compile_for(project: &Project, info: &ModelInfo, purpose: Purpose) -> Result<Compiled, String> {
    let mut def = ProblemDef { sbml: info.sbml.clone(), ..Default::default() };

    // model parameters
    for (id, value) in &info.params {
        let s = project.param(id).cloned().unwrap_or_else(|| crate::project::ParamSetting::default_for(id, *value));
        let estimate = match purpose { Purpose::Fit => s.estimate && s.range_ok(), Purpose::Suggest => s.range_ok() || *value > 0.0 };
        def.params.push(param_def(id, &s, estimate, *value));
    }

    let mut conds = Conditions::default();
    let mut series: Vec<Series> = vec![];
    let mut meas_series = vec![];
    let mut obs_ids: Vec<String> = vec![];
    let mut axes = HashMap::new();
    let mut used_unknowns: Vec<String> = vec![];
    let mut noise = NoiseParams { def: &mut def, labels: HashMap::new(), purpose };
    let mut observables: Vec<ObservableDef> = vec![];
    let mut measurements: Vec<Measurement> = vec![];
    let mut dataset_runs: Vec<(usize, Vec<(Run, String, String)>)> = vec![];
    let mut exprs: Vec<String> = vec![];
    let mut noise_exprs: Vec<String> = vec![];

    // changes during runs: an experiment number per data set, and its period events (added to the model below)
    let exps = experiments(project);
    let mut later: Vec<(usize, f64, Vec<(String, Value)>)> = vec![];
    for (i, d) in project.enabled() {
        let tcol = d.time_column();
        if d.readout == ReadOut::EachTime && tcol.is_none() { return Err(format!("{}: no Time column", d.name)); }
        let exp = exps.get(&i).copied();
        if let Some(j) = exp {
            for (t, set) in timed_changes(d) {
                for (_, v) in &set { if let Value::Par(p) = v { if !used_unknowns.contains(p) { used_unknowns.push(p.clone()); } } }
                later.push((j, t, set));
            }
        }
        let t0 = match d.start { StartChoice::StartAt(t) => Some(t), _ => None };
        let mut runs = vec![];
        // the run-up's own conditions (start "at rest under other conditions")
        let other: Vec<(String, Value)> = d.preeq_in_effect().iter().filter(|c| !c.target.is_empty()).map(|c| (c.target.clone(), cond_value(c, &d.name, Some(PREEQ_GROUP)))).collect();
        for (_, v) in &other { if let Value::Par(p) = v { if !used_unknowns.contains(p) { used_unknowns.push(p.clone()); } } }
        for mut run in runs_of(d) {
            for (_, v) in run.overrides.iter().chain(&run.baseline) { if let Value::Par(p) = v { if !used_unknowns.contains(p) { used_unknowns.push(p.clone()); } } }
            // a run with changes carries its experiment number; coming to rest never does (no change fires then)
            let at_rest_own = conds.id(&run.overrides, None);
            if let Some(j) = exp { put(&mut run.overrides, EXPERIMENT_PAR, Value::Num(j as f64)); }
            let cond = conds.id(&run.overrides, t0);
            let preeq = match d.start {
                StartChoice::ModelInitial | StartChoice::StartAt(_) => String::new(),
                StartChoice::AtRestBaseline => conds.id(&run.baseline, None),
                StartChoice::AtRestOwn => if exp.is_some() { at_rest_own } else { cond.clone() },
                StartChoice::AtRestOther => conds.id(&other, None),
            };
            runs.push((run, cond, preeq));
        }
        let first_input = d.inputs().next().map(|c| c.name.clone());
        let x_dose = d.readout != ReadOut::EachTime;
        let doses: Vec<f64> = runs.iter().filter_map(|r| r.0.dose).collect();
        let (lo, hi) = (doses.iter().copied().fold(f64::INFINITY, f64::min), doses.iter().copied().fold(f64::NEG_INFINITY, f64::max));
        let log = x_dose && lo > 0.0 && hi / lo >= 20.0;
        axes.insert(i, Axis { label: if x_dose { first_input.clone().unwrap_or_else(|| "run".into()) } else { "time".into() }, log });

        for c in d.measured() {
            if !c.connected() { return Err(format!("{}: column {} is not connected", d.name, c.name)); }
            let errc = d.error_column(&c.name);
            // on a log scale the error is estimated in log units (an error column or relative errors do not apply)
            // on a log scale: estimated, robust, or (when chosen) the error column read as an SD in the log's units
            let choice = match (c.log_data, c.noise_in_effect(errc.is_some())) {
                (true, NoiseChoice::Robust) => NoiseChoice::Robust,
                (true, NoiseChoice::Formula) => NoiseChoice::Formula,
                (true, NoiseChoice::FromColumn) if c.noise == NoiseChoice::FromColumn => NoiseChoice::FromColumn,
                (true, _) => NoiseChoice::Constant,
                (false, n) => n,
            };
            // the quantity the error parameters are named after: the connected species, or the column
            let t = if c.measure == Measure::Expression { slug(&c.name) } else { c.target.clone() };
            let m = if c.log_data { 1.0 } else { data_scale(project, &c.target).max(c.values.iter().flatten().fold(0.0, |a: f64, v| a.max(v.abs()))) };
            let code = match choice {
                NoiseChoice::FromColumn => "sd", NoiseChoice::Proportional => "prop", NoiseChoice::Combined => "comb",
                NoiseChoice::RelMean | NoiseChoice::RelMeanSquare | NoiseChoice::RelSd => "rel", NoiseChoice::Robust => "robust", _ => "est",
            };
            // an error formula: its own observable per formula, and its names that are not in the model estimated
            let code = if choice != NoiseChoice::Formula { code.to_string() } else {
                if !noise_exprs.contains(&c.noise_expr) { noise_exprs.push(c.noise_expr.clone()); }
                for p in crate::data::formula_params(&c.noise_expr, &info.symbols()) { if !used_unknowns.contains(&p) { used_unknowns.push(p); } }
                format!("frm{}", noise_exprs.iter().position(|e| *e == c.noise_expr).unwrap())
            };
            // the observable for this (model side, error choice, scale): a scaled one per data set, so its scale
            // factor and background are found in its own data set's measurements
            let side = match c.measure {
                Measure::Is => slug(&c.target),
                Measure::Scaled => format!("{}_sf_d{i}", slug(&c.target)),
                Measure::ScaledWithBackground => format!("{}_sfb_d{i}", slug(&c.target)),
                Measure::Expression => { if !exprs.contains(&c.expr) { exprs.push(c.expr.clone()); } format!("x{}", exprs.iter().position(|e| *e == c.expr).unwrap()) }
            };
            // an error of its own: its own observable and error parameters, named after the data set
            let own = if c.own_error { format!("__{}", slug(&d.name)) } else { String::new() };
            let lg = if !c.log_data { "" } else if c.log_natural { "_ln" } else { "_log" };
            let base_obs = format!("obs_{side}__{code}{}{own}", if c.log_data { format!("_{lg}") } else { String::new() });
            // the scale factor and background as observable parameters; with one per group, each group's own
            // observable (so a drawn curve takes its own group's scale)
            let per_group = d.scales_per_group(c);
            let params_of = |ids: (String, String)| match c.measure {
                Measure::Scaled => vec![Value::Par(ids.0)],
                Measure::ScaledWithBackground => vec![Value::Par(ids.0), Value::Par(ids.1)],
                _ => vec![],
            };
            let obs_of = |g: Option<&str>| -> (String, Vec<Value>) {
                match g.filter(|_| per_group) {
                    Some(g) => (format!("{base_obs}__g_{}", slug(g)), params_of(scale_group_ids(&c.name, &d.name, g))),
                    None => (base_obs.clone(), params_of(scale_ids(&c.name, &d.name, c.share_scale))),
                }
            };
            let mut obs_list: Vec<String> = vec![];
            for (run, _, _) in &runs {
                let (o, ps) = obs_of(run.group.as_deref());
                for v in &ps { if let Value::Par(p) = v { if !used_unknowns.contains(p) { used_unknowns.push(p.clone()); } } }
                if !obs_list.contains(&o) { obs_list.push(o); }
            }
            // in Suggest, a robust (Laplace) error is taken as normal so the problem stays least squares
            let robust = choice == NoiseChoice::Robust && purpose == Purpose::Fit;
            for obs in &obs_list {
            let obs = obs.clone();
            if !obs_ids.contains(&obs) {
                let (sig, rel, lap) = (format!("sigma_{t}{lg}{own}"), format!("sigmarel_{t}{own}"), format!("laplace_{t}{lg}{own}"));
                // a scaled column or an expression is in the column's own units: its error is named after the column
                let what = if c.log_data { format!("{} ({})", c.name, c.log_unit()) } else if c.measure != Measure::Is { c.name.clone() } else { t.clone() };
                let what = if c.own_error { format!("{what} in {}", d.name) } else { what };
                let (lo, hi, nom) = if c.log_data { (1e-4, 10.0, 0.1) } else { (m * 1e-4, m * 10.0, m * 0.05) };
                let noise_formula = match choice {
                    NoiseChoice::FromColumn | NoiseChoice::RelMean | NoiseChoice::RelMeanSquare | NoiseChoice::RelSd => format!("noiseParameter1_{obs}"),
                    NoiseChoice::Proportional => {
                        noise.add(&rel, format!("relative error of {what}"), 1e-4, 10.0, 0.1);
                        format!("noiseParameter1_{obs} * {rel}")
                    }
                    NoiseChoice::Combined => {
                        noise.add(&sig, format!("error of {what}"), lo, hi, nom);
                        noise.add(&rel, format!("relative error of {what}"), 1e-4, 10.0, 0.1);
                        format!("sqrt({sig}^2 + ({rel} * noiseParameter1_{obs})^2)")
                    }
                    NoiseChoice::Robust if robust => { noise.add(&lap, format!("error scale of {what} (robust)"), lo, hi, nom); lap }
                    NoiseChoice::Formula => c.noise_expr.clone(),
                    _ => { noise.add(&sig, format!("error of {what}"), lo, hi, nom); sig }
                };
                let formula = match c.measure {
                    Measure::Is => c.target.clone(),
                    Measure::Scaled => format!("observableParameter1_{obs} * {}", c.target),
                    Measure::ScaledWithBackground => format!("observableParameter1_{obs} * {} + observableParameter2_{obs}", c.target),
                    Measure::Expression => c.expr.clone(),
                };
                observables.push(ObservableDef { id: obs.clone(), formula, noise_formula, noise: if robust { Noise::Laplace } else { Noise::Normal },
                                                 transform: if !c.log_data { Scale::Lin } else if c.log_natural { Scale::Log } else { Scale::Log10 } });
                obs_ids.push(obs.clone());
            }
            }
            // relative errors: one value per column, from its own data
            let vals: Vec<f64> = c.values.iter().flatten().copied().collect();
            let rel_sigma = {
                let n = vals.len().max(1) as f64;
                let mean = vals.iter().map(|v| v.abs()).sum::<f64>() / n;
                let ms = (vals.iter().map(|v| v * v).sum::<f64>() / n).sqrt();
                let avg = vals.iter().sum::<f64>() / n;
                let sd = (vals.iter().map(|v| (v - avg).powi(2)).sum::<f64>() / (n - 1.0).max(1.0)).sqrt();
                let s = match choice { NoiseChoice::RelMean => mean, NoiseChoice::RelMeanSquare => ms, _ => sd };
                (if s > 0.0 { s } else { 1.0 }) / d.weight.max(1e-12).sqrt()
            };
            for (run, cond, preeq) in &runs {
                let (obs, obs_params) = obs_of(run.group.as_deref());
                let si = series.len();
                let mut s = Series { dataset: i, column: c.name.clone(), target: c.model_side(), output: obs.clone(), run: run.label.clone(),
                                     group: run.group.clone().unwrap_or_default(), free_scale: c.measure != Measure::Is, points: vec![], sd: vec![] };
                for &r in &run.rows {
                    let Some(v) = c.values.get(r).copied().flatten() else { continue };
                    if c.log_data && !(v > 0.0) { continue; } // on a log scale only values above 0 (check() says so)
                    let time = match d.readout {
                        ReadOut::EachTime => match tcol.and_then(|tc| tc.values.get(r).copied().flatten()) { Some(t) => t, None => continue },
                        ReadOut::FixedTime(t) => t,
                        ReadOut::SteadyState => f64::INFINITY,
                    };
                    let sd = errc.and_then(|e| e.values.get(r).copied().flatten());
                    let np = match choice {
                        NoiseChoice::FromColumn => match sd { Some(sd) if sd > 0.0 => vec![Value::Num(sd)], _ => continue },
                        NoiseChoice::Proportional | NoiseChoice::Combined => vec![Value::Num(v.abs().max(1e-3 * m))],
                        NoiseChoice::RelMean | NoiseChoice::RelMeanSquare | NoiseChoice::RelSd => vec![Value::Num(rel_sigma)],
                        _ => vec![],
                    };
                    measurements.push(Measurement { condition: cond.clone(), preeq_condition: preeq.clone(), observable: obs.clone(), time, value: v,
                                                    noise_parameters: np, observable_parameters: obs_params.clone(), ..Default::default() });
                    meas_series.push(si);
                    let x = if x_dose { run.dose.unwrap_or(0.0) } else { time };
                    s.points.push([x, v]);
                    s.sd.push(if choice == NoiseChoice::FromColumn { sd } else { None });
                }
                series.push(s);
            }
        }
        dataset_runs.push((i, runs));
    }
    let noise_labels = noise.labels;
    // generated parameters (unknown condition values, scale factors, backgrounds) that the problem uses
    for id in &used_unknowns {
        let s = project.param(id).cloned().ok_or(format!("internal: no setting for the generated parameter {id}"))?;
        let estimate = s.range_ok() && (s.estimate || purpose == Purpose::Suggest);
        def.params.push(param_def(id, &s, estimate, s.start));
    }
    // the changes during runs as model events, gated by experiment number (as PEtab v2 periods are)
    if !later.is_empty() { def.sbml = add_period_events(&def.sbml, &later, &def.params)?; }
    def.conditions = conds.list.clone();
    def.start_times = conds.starts.clone();
    def.observables = observables;
    def.measurements = measurements;
    if def.measurements.is_empty() { return Err("No measurement to fit.".into()); }

    let mut problem = Problem::new(def.clone())?;
    let (rtol, atol) = (project.fit.rtol, project.fit.atol);
    if rtol > 0.0 && atol > 0.0 { (problem.rtol, problem.atol) = (rtol, atol); }
    let free = problem.free_ids().into_iter().map(|id| {
        let p = def.params.iter().find(|p| p.id == id).unwrap();
        let (kind, label) = match noise_labels.get(&id) {
            Some(l) => (ParamKind::Noise, l.clone()),
            None => (ParamKind::Model, project.param(&id).map_or(id.clone(), |s| s.shown().to_string())),
        };
        FreeParam { id: id.clone(), label, kind, lower: p.lb, upper: p.ub, log: p.scale == Scale::Log10 }
    }).collect();

    let curves = if purpose == Purpose::Fit { curves_for(project, &def, &dataset_runs, &series, &mut conds)? } else { vec![] };
    let mut runs = vec![];
    for (i, rs) in &dataset_runs {
        let d = &project.datasets[*i];
        let mut outputs: Vec<(String, String)> = vec![];
        for s in series.iter().filter(|s| s.dataset == *i) { if !outputs.iter().any(|o| o.1 == s.output) { outputs.push((s.column.clone(), s.output.clone())); } }
        let first = d.inputs().next();
        for (run, _, preeq) in rs {
            runs.push(RunInfo { dataset: *i, label: run.label.clone(), overrides: run.overrides.clone(), preeq: preeq.clone(),
                                start_own: d.start == StartChoice::AtRestOwn && !exps.contains_key(i),
                                input: first.map(|c| (c.name.clone(), c.sets.clone(), c.factor, run.dose.unwrap_or(0.0))), outputs: outputs.clone() });
        }
    }
    // the prediction conditions (dose curves) may have added baselines: keep the list complete
    let mut def = def;
    def.conditions = conds.list.clone();
    Ok(Compiled { def, runs, problem: Arc::new(problem), free, series, axes, meas_series, curves })
}

fn param_def(id: &str, s: &crate::project::ParamSetting, estimate: bool, value: f64) -> ParamDef {
    if estimate {
        let (lb, ub, log) = if s.range_ok() { (s.lower, s.upper, s.log) } else { (value / 100.0, value * 100.0, true) };
        // an invalid prior is reported by check() and left out here
        let prior = s.prior.and_then(|p| p.to_engine().ok());
        ParamDef { id: id.into(), scale: if log { Scale::Log10 } else { Scale::Lin }, lb, ub, nominal: s.start.clamp(lb, ub), estimate: true, prior }
    } else {
        // held at its start value: the user's range when it is valid and holds it (so PEtab shows it), else a box
        // around it that is always valid
        let v = s.start;
        if s.range_ok() && v >= s.lower && v <= s.upper {
            return ParamDef { id: id.into(), scale: if s.log { Scale::Log10 } else { Scale::Lin }, lb: s.lower, ub: s.upper, nominal: v, estimate: false, prior: None };
        }
        ParamDef { id: id.into(), scale: Scale::Lin, lb: v - v.abs() - 1.0, ub: v + v.abs() + 1.0, nominal: v, estimate: false, prior: None }
    }
}

/// Dense model curves per data set: along time for each run, or along the dose for read-outs at a fixed time or
/// at steady state (one input only).
fn curves_for(project: &Project, def: &ProblemDef, dataset_runs: &[(usize, Vec<(Run, String, String)>)], series: &[Series],
              conds: &mut Conditions) -> Result<Vec<Curves>, String> {
    let mut out = vec![];
    let exps = experiments(project);
    for (i, runs) in dataset_runs {
        let d = &project.datasets[*i];
        let exp = exps.get(i).copied();
        let mut targets: Vec<String> = vec![];
        for s in series.iter().filter(|s| s.dataset == *i) { if !targets.contains(&s.output) { targets.push(s.output.clone()); } }
        if targets.is_empty() || runs.is_empty() { continue; }
        let mut items = vec![];
        let mut points = vec![];
        let mut extra: Vec<(String, Vec<(String, Value)>)> = vec![];
        match d.readout {
            ReadOut::EachTime => {
                let ts: Vec<f64> = series.iter().filter(|s| s.dataset == *i).flat_map(|s| s.points.iter().map(|p| p[0])).collect();
                if ts.is_empty() { continue; }
                let t0 = match d.start { StartChoice::StartAt(t) => t, _ => 0.0 };
                let (lo, hi) = (ts.iter().copied().fold(t0, f64::min), ts.iter().copied().fold(f64::MIN, f64::max));
                let hi = if hi > lo { hi } else { lo + 1.0 };
                let xs: Vec<f64> = (0..200).map(|k| lo + (hi - lo) * k as f64 / 199.0).collect();
                for (run, cond, preeq) in runs {
                    for t in &targets {
                        for &time in &xs { points.push(PredPoint { condition: cond.clone(), preeq: preeq.clone(), output: t.clone(), time }); }
                        items.push(CurveItem { target: t.clone(), run: run.label.clone(), xs: xs.clone() });
                    }
                }
            }
            ReadOut::FixedTime(_) | ReadOut::SteadyState => {
                let inputs: Vec<_> = d.inputs().collect();
                if inputs.len() != 1 { continue; }
                let input = inputs[0];
                let time = if let ReadOut::FixedTime(t) = d.readout { t } else { f64::INFINITY };
                let doses: Vec<f64> = runs.iter().filter_map(|r| r.0.dose).collect();
                let (lo, hi) = (doses.iter().copied().fold(f64::INFINITY, f64::min), doses.iter().copied().fold(f64::NEG_INFINITY, f64::max));
                if !(hi > lo) { continue; }
                let log = lo > 0.0 && hi / lo >= 20.0;
                let xs: Vec<f64> = (0..80).map(|k| { let u = k as f64 / 79.0; if log { lo * (hi / lo).powf(u) } else { lo + (hi - lo) * u } }).collect();
                // one curve per group (or one)
                let mut groups: Vec<Option<String>> = vec![];
                for r in runs { if !groups.contains(&r.0.group) { groups.push(r.0.group.clone()); } }
                for (gk, g) in groups.iter().enumerate() {
                    let base = base_conditions(d, g.as_deref());
                    let mut baseline = base.clone();
                    put(&mut baseline, &input.sets, Value::Num(0.0));
                    let pre_base = conds.id(&baseline, None);
                    let other: Vec<(String, Value)> = d.preeq_in_effect().iter().filter(|c| !c.target.is_empty()).map(|c| (c.target.clone(), cond_value(c, &d.name, Some(PREEQ_GROUP)))).collect();
                    let pre_other = if d.start == StartChoice::AtRestOther { conds.id(&other, None) } else { String::new() };
                    for t in &targets {
                        for (k, &x) in xs.iter().enumerate() {
                            let id = format!("__dose{i}_{gk}_{k}");
                            if t == &targets[0] {
                                let mut ov = base.clone();
                                put(&mut ov, &input.sets, Value::Num(x * input.factor));
                                // with changes during the run: at rest without the experiment number, then the run with it
                                if exp.is_some() && d.start == StartChoice::AtRestOwn { extra.push((format!("{id}_rest"), ov.clone())); }
                                if let Some(j) = exp { put(&mut ov, EXPERIMENT_PAR, Value::Num(j as f64)); }
                                extra.push((id.clone(), ov));
                            }
                            let preeq = match d.start {
                                StartChoice::AtRestBaseline => pre_base.clone(),
                                StartChoice::AtRestOwn => if exp.is_some() { format!("{id}_rest") } else { id.clone() },
                                StartChoice::AtRestOther => pre_other.clone(),
                                _ => String::new(),
                            };
                            points.push(PredPoint { condition: id, preeq, output: t.clone(), time });
                        }
                        items.push(CurveItem { target: t.clone(), run: g.clone().unwrap_or_default(), xs: xs.clone() });
                    }
                }
            }
        }
        if points.is_empty() { continue; }
        // the baseline conditions above may be new: give the prediction the full list
        let mut d2 = def.clone();
        d2.conditions = conds.list.clone();
        let pred = Prediction::new(&d2, &extra, &points, 1e-8, 1e-12)?;
        out.push(Curves { dataset: *i, items, pred });
    }
    Ok(out)
}

impl Compiled {
    /// The start values on the parameter scales (the first start of a fit).
    pub fn start_theta(&self) -> Vec<f64> { self.problem.nominal() }

    /// The series of each measurement, in the order of the measurements.
    pub fn measurement_series(&self) -> impl Iterator<Item = &Series> + '_ { self.meas_series.iter().map(|&s| &self.series[s]) }

    pub fn axis(&self, dataset: usize) -> Axis { self.axes.get(&dataset).cloned().unwrap_or(Axis { label: "time".into(), log: false }) }

    /// Model curves of data set `dataset` at theta: (model quantity, run label, points).
    pub fn curves(&self, dataset: usize, theta: &[f64]) -> Result<Vec<(String, String, Vec<[f64; 2]>)>, String> {
        let Some(c) = self.curves.iter().find(|c| c.dataset == dataset) else { return Ok(vec![]) };
        let v = c.pred.values(theta)?;
        let mut at = 0;
        Ok(c.items.iter().map(|it| {
            let pts = it.xs.iter().zip(&v[at..at + it.xs.len()]).map(|(&x, &y)| [x, y]).collect();
            at += it.xs.len();
            (it.target.clone(), it.run.clone(), pts)
        }).collect())
    }

    /// The model curves of data set `dataset` at theta with a 95% band: (model quantity, run label, points
    /// [x, y, lower, upper]).
    ///
    /// Without `noise`, a confidence band: where the curve could lie given the uncertainty of the estimates,
    /// linearised from a covariance of the free parameters, or the percentiles of the curves over an ensemble of fits
    /// (the bootstrap's). Parameters with zero rows in the covariance (those the data do not fix) add nothing to a
    /// linearised band.
    ///
    /// With `noise`, a prediction interval: where a new measurement would fall, the curve's uncertainty and the
    /// measurement noise together. The noise is the observable's own at each point (estimated error levels, errors
    /// that grow with the value, relative errors, scale factors); where the data give the errors, the typical (median)
    /// SD of that series. The two are added as variances on the observable's scale (log for log-scale data, so the
    /// interval is uneven there); a Laplace (robust) error counts with its SD.
    pub fn curve_bands(&self, dataset: usize, theta: &[f64], band: crate::Band, noise: bool) -> Result<Vec<(String, String, Vec<[f64; 4]>)>, String> {
        let Some(c) = self.curves.iter().find(|c| c.dataset == dataset) else { return Ok(vec![]) };
        // the multiplier: Student's t for a band from the covariance (the error levels are estimated too, so a
        // small data set gets a slightly wider band); the bootstrap's percentiles need none
        let (t, corr) = (self.band_multiplier(), self.error_correction());
        let linear = matches!(band, crate::Band::Linear(_));
        let b: Vec<[f64; 3]> = match band {
            crate::Band::Linear(cov) => c.pred.linear(theta, cov, 0.95)?.iter().map(|x| [x[0], x[0] - t * x[1], x[0] + t * x[1]]).collect(),
            crate::Band::Ensemble(thetas) => {
                let v = c.pred.values(theta)?;
                let (e, _) = c.pred.ensemble(thetas, 0.95)?;
                v.iter().zip(&e).map(|(v, e)| [*v, e[1], e[2]]).collect()
            }
        };
        let sigma = if noise { Some(c.pred.problem.predict(theta)?.1) } else { None };
        let dose = self.axis(dataset).label != "time";
        let z = 1.959963984540054;
        let mut at = 0;
        Ok(c.items.iter().map(|it| {
            let seg = &b[at..at + it.xs.len()];
            let pts = match &sigma {
                None => it.xs.iter().zip(seg).map(|(&x, y)| [x, y[0], y[1], y[2]]).collect(),
                Some(sig) => {
                    let obs = self.def.observables.iter().find(|o| o.id == it.target);
                    let scale = obs.map_or(Scale::Lin, |o| o.transform);
                    let laplace = obs.is_some_and(|o| matches!(o.noise, Noise::Laplace));
                    // the data's own SDs, where the file gives them: their median for the whole curve
                    let mut given: Vec<f64> = self.series.iter()
                        .filter(|s| s.dataset == dataset && s.output == it.target && (if dose { &s.group } else { &s.run }) == &it.run)
                        .flat_map(|s| s.sd.iter().copied()).collect::<Option<Vec<f64>>>().unwrap_or_default();
                    given.sort_by(|a, b| a.total_cmp(b));
                    let data_sd = (!given.is_empty()).then(|| given[given.len() / 2]);
                    let (f, finv): (fn(f64) -> f64, fn(f64) -> f64) = match scale {
                        Scale::Lin => (|v| v, |v| v),
                        Scale::Log => (f64::ln, f64::exp),
                        Scale::Log10 => (f64::log10, |v| 10f64.powf(v)),
                    };
                    it.xs.iter().zip(seg).zip(&sig[at..at + it.xs.len()]).map(|((&x, y), &s)| {
                        let (ty, conf) = (f(y[0]), (f(y[2]) - f(y[1])) / (2.0 * if linear { t } else { z }));
                        let conf = if conf.is_finite() { conf } else { 0.0 };
                        let s = data_sd.unwrap_or(s * corr) * if laplace { std::f64::consts::SQRT_2 } else { 1.0 };
                        let tot = (conf * conf + s * s).sqrt();
                        [x, y[0], finv(ty - t * tot), finv(ty + t * tot)]
                    }).collect()
                }
            };
            at += it.xs.len();
            (it.target.clone(), it.run.clone(), pts)
        }).collect())
    }

    /// Residuals (data minus model) at theta, one list of (x, residual) per series.
    pub fn residuals(&self, theta: &[f64]) -> Result<Vec<Vec<[f64; 2]>>, String> {
        let (y, _) = self.problem.predict(theta)?;
        let mut out = vec![vec![]; self.series.len()];
        let mut k = vec![0usize; self.series.len()];
        for ((m, yi), &si) in self.def.measurements.iter().zip(y).zip(&self.meas_series) {
            let x = self.series[si].points[k[si]][0];
            k[si] += 1;
            out[si].push([x, m.value - yi]);
        }
        Ok(out)
    }

    /// Each data set's share of the total misfit at theta, in percent: (data set index, share). Residuals are
    /// measured in units of their error, so data sets with different scales and point counts compare fairly.
    pub fn error_share(&self, theta: &[f64]) -> Result<Vec<(usize, f64)>, String> {
        let (y, sigma) = self.problem.predict(theta)?;
        let mut per: Vec<(usize, f64)> = vec![];
        for ((m, (yi, si)), &s) in self.def.measurements.iter().zip(y.iter().zip(&sigma)).zip(&self.meas_series) {
            let z = (m.value - yi) / si;
            let ds = self.series[s].dataset;
            let z2 = if z.is_finite() { z * z } else { 0.0 };
            match per.iter_mut().find(|p| p.0 == ds) { Some(p) => p.1 += z2, None => per.push((ds, z2)) }
        }
        let total: f64 = per.iter().map(|p| p.1).sum();
        if total > 0.0 { for p in &mut per { p.1 *= 100.0 / total; } }
        Ok(per)
    }

    /// Series whose data and model differ by more than 100x at theta: a missing unit conversion or scale factor.
    pub fn scale_warnings(&self, theta: &[f64], names: &[String]) -> Vec<String> {
        let Ok((y, _)) = self.problem.predict(theta) else { return vec![] };
        let mut out = vec![];
        let mut seen: Vec<(usize, String)> = vec![];
        for (si, s) in self.series.iter().enumerate() {
            if seen.contains(&(s.dataset, s.column.clone())) { continue; }
            let med = |v: Vec<f64>| { let mut v: Vec<f64> = v.into_iter().filter(|x| x.is_finite()).collect(); v.sort_by(f64::total_cmp); v.get(v.len() / 2).copied().unwrap_or(0.0) };
            let idx: Vec<usize> = self.series.iter().enumerate().filter(|(_, t)| t.dataset == s.dataset && t.column == s.column).map(|(k, _)| k).collect();
            let data = med(idx.iter().flat_map(|&k| self.series[k].points.iter().map(|p| p[1].abs())).collect());
            let model = med(self.meas_series.iter().zip(&y).filter(|(i, _)| idx.contains(i)).map(|(_, v)| v.abs()).collect());
            seen.push((s.dataset, s.column.clone()));
            let _ = si;
            let name = names.get(s.dataset).map_or("", String::as_str);
            // a model that stays at (about) 0 under clearly non-zero data is usually missing a condition (a dose)
            let flat = self.meas_series.iter().zip(&y).filter(|(i, _)| idx.contains(i)).all(|(_, v)| v.abs() <= 1e-6 * data);
            if data > 0.0 && flat {
                out.push(format!("{name}: the model's {} stays at 0 while the data do not. Was something different in this experiment (a dose, a stimulus)? Set it under Conditions.", s.target));
            } else if !s.free_scale && data > 0.0 && model > 0.0 && (data / model > 100.0 || model / data > 100.0) {
                out.push(format!("{name}: {} is about {}x the model's {}. Is a unit conversion or a scale factor missing?",
                                 s.column, fmt_ratio(data / model), s.target));
            }
        }
        out
    }

    /// Fisher-information verdicts at theta, one per free parameter (None for noise parameters).
    pub fn verdicts(&self, theta: &[f64]) -> Result<Vec<Option<Verdict>>, String> { Ok(self.quick(theta)?.verdicts) }

    /// The quick uncertainty from the Fisher information at theta: verdicts, correlations and the covariance.
    /// Estimated noise levels are held at their values at theta, which the Fisher calculation needs (least
    /// squares); they get no verdict, and their rows of the covariance are 0.
    pub fn quick(&self, theta: &[f64]) -> Result<Quick, String> {
        let n = self.free.len();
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
        let mult = self.band_multiplier();
        if keep.is_empty() { return Ok(Quick { verdicts: vec![None; n], corr: vec![], keep, cov: vec![0.0; n * n], mult }); }
        // robust (Laplace) errors are not least squares: verdicts as if normal with the same scale
        for o in &mut def.observables { o.noise = Noise::Normal; }
        let p2 = if keep.len() == n && self.problem.least_squares { None } else { Some(Problem::new(def)?) };
        let p = p2.as_ref().unwrap_or(&self.problem);
        let th: Vec<f64> = keep.iter().map(|&k| theta[k]).collect();
        let fi = fisher(p, &th, 0.95)?;
        // an error level estimated here is the maximum-likelihood one (its square divides by n): the usual estimate
        // divides by n - p, so the covariance is scaled by n / (n - p); and its uncertainty widens the interval from
        // 1.96 to Student's t (both only when an error is estimated)
        let c = self.error_correction();
        let mut out = vec![None; n];
        for (j, &k) in keep.iter().enumerate() {
            let f = &self.free[k];
            let (lb, ub) = (to_scale(f, f.lower), to_scale(f, f.upper));
            let sd = fi.sd[j] * c;
            let (lo, hi) = if sd.is_finite() { (th[j] - mult * sd, th[j] + mult * sd) } else { (fi.lower[j], fi.upper[j]) };
            let kind = if !fi.identifiable[j] || !sd.is_finite() || (lo <= lb && hi >= ub) { VerdictKind::NotDetermined }
                else if hi >= ub { VerdictKind::LowerOnly }
                else if lo <= lb { VerdictKind::UpperOnly }
                else if f.log && hi - lo > 2.0 { VerdictKind::Poor }
                else { VerdictKind::Well };
            let clip = |x: f64| f.unscale(x.clamp(lb, ub));
            out[k] = Some(Verdict { kind, lower: clip(lo), upper: clip(hi) });
        }
        let m = keep.len();
        let mut cov = vec![0.0; n * n];
        for a in 0..m { for b in 0..m { cov[keep[a] * n + keep[b]] = fi.cov[a * m + b] * c * c; } }
        Ok(Quick { verdicts: out, corr: fi.corr, keep, cov, mult })
    }

    /// Goodness of fit at theta: sums of squares per measured quantity (one Measured column of one data set, over
    /// all its runs), in the order the quantities first appear.
    pub fn fit_stats(&self, theta: &[f64]) -> Result<FitStats, String> {
        let (y, sigma) = self.problem.predict(theta)?;
        let mut rows: Vec<SeriesStats> = vec![];
        let mut sums: Vec<(f64, f64)> = vec![]; // per row: sum and sum of squares of the data
        for ((m, (yi, si)), &s) in self.def.measurements.iter().zip(y.iter().zip(&sigma)).zip(&self.meas_series) {
            let r = m.value - yi;
            if !r.is_finite() { continue; }
            let z = r / si;
            let se = &self.series[s];
            let k = match rows.iter().position(|q| q.dataset == se.dataset && q.column == se.column) {
                Some(k) => k,
                None => {
                    rows.push(SeriesStats { dataset: se.dataset, column: se.column.clone(), target: se.target.clone(), n: 0, ssr: 0.0, wssr: 0.0, sstot: 0.0 });
                    sums.push((0.0, 0.0));
                    rows.len() - 1
                }
            };
            let q = &mut rows[k];
            q.n += 1; q.ssr += r * r; q.wssr += if z.is_finite() { z * z } else { 0.0 };
            sums[k].0 += m.value; sums[k].1 += m.value * m.value;
        }
        for (q, (sum, sq)) in rows.iter_mut().zip(sums) { let mean = sum / q.n as f64; q.sstot = (sq - q.n as f64 * mean * mean).max(0.0); }
        let n_noise = self.free.iter().filter(|f| f.kind == ParamKind::Noise).count();
        Ok(FitStats { n: rows.iter().map(|s| s.n).sum(), k: self.free.len(), n_noise, series: rows })
    }

    /// Standard errors in model units at theta from the quick covariance (None for noise levels and parameters the
    /// data do not fix), and the covariance over `q.keep` in model units (row-major).
    pub fn std_errors(&self, theta: &[f64], q: &Quick) -> (Vec<Option<f64>>, Vec<f64>) {
        let n = self.free.len();
        // d(model value)/d(scaled value): 1 on a linear scale, value * ln 10 on a log10 scale
        let d: Vec<f64> = self.free.iter().enumerate().map(|(k, f)| if f.log { f.unscale(theta[k]) * std::f64::consts::LN_10 } else { 1.0 }).collect();
        let mut se = vec![None; n];
        for &k in &q.keep {
            let v = q.cov[k * n + k];
            if v.is_finite() && v >= 0.0 && q.verdicts[k].is_some_and(|vd| vd.kind != VerdictKind::NotDetermined) { se[k] = Some(v.sqrt() * d[k].abs()); }
        }
        let m = q.keep.len();
        let mut cov = vec![0.0; m * m];
        for a in 0..m { for b in 0..m { let (i, j) = (q.keep[a], q.keep[b]); cov[a * m + b] = q.cov[i * n + j] * d[i] * d[j]; } }
        (se, cov)
    }

    /// Plain-language notes on strongly correlated pairs (|r| >= 0.95) among the parameters in `q`.
    pub fn correlation_notes(&self, q: &Quick) -> Vec<String> {
        let m = q.keep.len();
        let mut out = vec![];
        for a in 0..m {
            for b in a + 1..m {
                let r = q.corr[a * m + b];
                if r.is_finite() && r.abs() >= 0.95 {
                    let (x, y) = (&self.free[q.keep[a]].label, &self.free[q.keep[b]].label);
                    out.push(if r > 0.0 {
                        format!("{x} and {y} rise and fall together (r = {r:.2}): the data fix mainly their ratio, not each one.")
                    } else {
                        format!("{x} and {y} trade off against each other (r = {r:.2}): the data fix mainly their product or sum, not each one.")
                    });
                }
            }
        }
        out
    }
}

/// Letters, digits and _ only (ids made from names).
fn slug(s: &str) -> String {
    let t: String = s.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '_' }).collect();
    if t.is_empty() { "x".into() } else { t }
}

fn fmt_ratio(r: f64) -> String { if r >= 1.0 { format!("{:.0}", r) } else { format!("1/{:.0}", 1.0 / r) } }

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

/// The quick (Fisher) uncertainty: verdicts per free parameter, the correlation matrix over `keep` (the free
/// parameters that are not noise levels, row-major), and the covariance over all free parameters (row-major, on
/// their scales; 0 for noise levels).
#[derive(Clone, Debug)]
pub struct Quick { pub verdicts: Vec<Option<Verdict>>, pub corr: Vec<f64>, pub keep: Vec<usize>, pub cov: Vec<f64>,
                   /// The 95% multiplier of a standard error: 1.96 with the errors known, Student's t when estimated.
                   pub mult: f64 }

/// Goodness of fit: n measurements, k estimated parameters (n_noise of them noise levels), and per series sums.
#[derive(Clone, Debug)]
pub struct FitStats { pub n: usize, pub k: usize, pub n_noise: usize, pub series: Vec<SeriesStats> }

/// One measured quantity: points, the sum of squared residuals in data units (ssr), weighted by the noise (wssr,
/// what the fit minimises when the noise is normal), and the total sum of squares about its mean (sstot).
#[derive(Clone, Debug)]
pub struct SeriesStats { pub dataset: usize, pub column: String, pub target: String, pub n: usize, pub ssr: f64, pub wssr: f64, pub sstot: f64 }

impl SeriesStats {
    pub fn rmse(&self) -> f64 { (self.ssr / self.n as f64).sqrt() }
    pub fn r2(&self) -> f64 { if self.sstot > 0.0 { 1.0 - self.ssr / self.sstot } else { f64::NAN } }
}

impl FitStats {
    /// The series summed: over all, or over the series of one data set.
    pub fn total(&self, dataset: Option<usize>) -> SeriesStats {
        let mut t = SeriesStats { dataset: dataset.unwrap_or(0), column: String::new(), target: String::new(), n: 0, ssr: 0.0, wssr: 0.0, sstot: 0.0 };
        for s in self.series.iter().filter(|s| dataset.is_none_or(|d| d == s.dataset)) { t.n += s.n; t.ssr += s.ssr; t.wssr += s.wssr; t.sstot += s.sstot; }
        t
    }
    pub fn dof(&self) -> usize { self.n.saturating_sub(self.k) }
    /// Weighted sum of squares per degree of freedom: near 1 when the misfit matches the noise.
    pub fn chi2(&self) -> f64 { self.total(None).wssr / self.dof().max(1) as f64 }
}

/// A parameter's quick verdict and its 95% interval in model units (clipped to its range).
#[derive(Clone, Copy, Debug)]
pub struct Verdict { pub kind: VerdictKind, pub lower: f64, pub upper: f64 }

// ------------------------------------------------------------------ suggest

/// How much each parameter can inform the data, at the start values: the change in the weighted sum of squares
/// (in units of the noise) for a tenfold change of the parameter. Sorted, largest first. Noise levels are held at
/// a rough guess (5% of each quantity's largest value) or at the data's errors.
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

/// Initial guesses for scale factors still at their default (1), or at a value this function gave them before
/// (`ours`): the ratio of the data to the model at the initial guesses, so a blot in arbitrary units starts on top
/// of its data. Returns the parameters it changed, with their new initial guesses.
pub fn guess_scales(project: &mut Project, info: &ModelInfo, ours: &[(String, f64)]) -> Vec<(String, f64)> {
    let Ok(c) = compile_for(project, info, Purpose::Suggest) else { return vec![] };
    let Ok((y, _)) = c.problem.predict(&c.start_theta()) else { return vec![] };
    let med = |mut v: Vec<f64>| { v.retain(|x| x.is_finite()); v.sort_by(f64::total_cmp); v.get(v.len() / 2).copied().unwrap_or(0.0) };
    let mut ratios: Vec<(String, f64)> = vec![];
    for (di, d) in project.datasets.iter().enumerate() {
        for col in d.measured().filter(|c| matches!(c.measure, Measure::Scaled | Measure::ScaledWithBackground)) {
            let per_group = d.scales_per_group(col);
            let groups: Vec<Option<String>> = if per_group { d.group_values().into_iter().map(Some).collect() } else { vec![None] };
            for g in groups {
                let id = match &g { Some(g) => scale_group_ids(&col.name, &d.name, g).0, None => scale_ids(&col.name, &d.name, col.share_scale).0 };
                let idx: Vec<usize> = c.series.iter().enumerate()
                    .filter(|(_, s)| s.dataset == di && s.column == col.name && g.as_ref().is_none_or(|g| &s.group == g)).map(|(k, _)| k).collect();
                let data = med(idx.iter().flat_map(|&k| c.series[k].points.iter().map(|p| p[1].abs())).collect());
                let model = med(c.meas_series.iter().zip(&y).filter(|(i, _)| idx.contains(i)).map(|(_, v)| v.abs()).collect());
                if data > 0.0 && model > 0.0 && !ratios.iter().any(|r| r.0 == id) { ratios.push((id, data / model)); }
            }
        }
    }
    let mut changed = vec![];
    for (id, r) in ratios {
        let Some(p) = project.params.iter_mut().find(|p| p.id == id) else { continue };
        let free = p.start == 1.0 || ours.iter().any(|o| o.0 == id && o.1 == p.start);
        // the model values already include the current scale, so the ratio corrects it
        if !free || !(r.is_finite() && r > 0.0) || (r - 1.0).abs() < 0.05 { continue; }
        let s = p.start * r;
        p.start = s;
        if p.upper < s * 10.0 { p.upper = s * 100.0; }
        if p.lower > s / 10.0 { p.lower = s / 100.0; }
        changed.push((id, s));
    }
    changed
}

/// What Suggest ticks, and why it leaves the others.
#[derive(Clone, Debug, Default)]
pub struct Suggestion {
    /// Ticked: (id, score), strongest effect first.
    pub picked: Vec<(String, f64)>,
    /// Little effect on the data at the initial guesses.
    pub weak: Vec<String>,
    /// A clear effect, but one the data cannot tell apart from the picked ones it names: only a combination is known.
    pub overlaps: Vec<(String, Vec<String>)>,
}

/// Picks the parameters to estimate: those with a clear effect on the data ([`suggest`]'s score), never an
/// experimental setting (a quantity an input column sets), and only as many as the data can tell apart: a parameter
/// whose effect is (almost) a combination of the effects of those already picked is left out. Unknowns the user
/// marked are considered first, then the strongest effects.
pub fn suggest_pick(project: &Project, info: &ModelInfo) -> Result<Suggestion, String> {
    // scale factors at their default would make every effect look tiny beside data in arbitrary units
    let mut guessed = project.clone();
    guess_scales(&mut guessed, info, &[]);
    let project = &guessed;
    let c = compile_for(project, info, Purpose::Suggest)?;
    let theta = c.start_theta();
    let (_, sigma) = c.problem.predict(&theta)?;
    let (_, jac) = c.problem.predict_sens(&theta)?;
    let n = c.free.len();
    // experimental settings are not estimated: what an input column sets, and what every data set sets
    let mut settings: Vec<&str> = project.enabled().flat_map(|(_, d)| d.inputs().map(|c| c.sets.as_str())).collect();
    for f in &c.free { if project.enabled().next().is_some() && project.enabled().all(|(_, d)| sets_everywhere(d, &f.id)) { settings.push(f.id.as_str()); } }
    let col = |j: usize| -> Vec<f64> { sigma.iter().enumerate().map(|(i, s)| { let d = jac[i * n + j] / s; if d.is_finite() { d } else { 0.0 } }).collect() };
    let norm = |v: &[f64]| v.iter().map(|x| x * x).sum::<f64>().sqrt();
    let mut cands: Vec<(usize, f64, bool)> = c.free.iter().enumerate()
        .filter(|(_, f)| f.kind == ParamKind::Model && !settings.contains(&f.id.as_str()))
        .map(|(j, f)| (j, norm(&col(j)), project.param(&f.id).is_some_and(|p| p.generated())))
        .collect();
    let max = cands.iter().map(|x| x.1).fold(0.0, f64::max);
    cands.sort_by(|a, b| b.2.cmp(&a.2).then(b.1.total_cmp(&a.1)));
    let mut out = Suggestion::default();
    let mut basis: Vec<Vec<f64>> = vec![];
    let mut chosen: Vec<(usize, Vec<f64>)> = vec![];
    for (j, score, _) in cands {
        let id = c.free[j].id.clone();
        if !(score >= 1.0 && score >= 0.01 * max) { out.weak.push(id); continue; }
        let w = col(j);
        let mut r = w.clone();
        for q in &basis { let d: f64 = q.iter().zip(&r).map(|(a, b)| a * b).sum(); for (x, y) in r.iter_mut().zip(q) { *x -= d * y; } }
        let left = norm(&r) / score;
        if left < 0.1 {
            // name the picked parameters this one moves with: those whose effect points (partly) the same way
            let cos = |v: &[f64]| (w.iter().zip(v).map(|(a, b)| a * b).sum::<f64>() / (score * norm(v))).abs();
            let mut with: Vec<(f64, String)> = chosen.iter().map(|(k, v)| (cos(v), c.free[*k].id.clone())).collect();
            with.sort_by(|a, b| b.0.total_cmp(&a.0));
            let named: Vec<String> = with.iter().filter(|x| x.0 > 0.2).map(|x| x.1.clone()).collect();
            out.overlaps.push((id, if named.is_empty() { with.into_iter().take(2).map(|x| x.1).collect() } else { named }));
            continue;
        }
        let rn = norm(&r);
        basis.push(r.iter().map(|x| x / rn).collect());
        chosen.push((j, w));
        out.picked.push((id, score));
    }
    out.picked.sort_by(|a, b| b.1.total_cmp(&a.1));
    Ok(out)
}

/// A data set's points for the preview plot, before any model: (series name, points), x = time or first input.
pub fn preview_points(d: &Dataset) -> (String, Vec<(String, Vec<[f64; 2]>)>) {
    let x = d.time_column().filter(|_| d.readout == ReadOut::EachTime).or_else(|| d.inputs().next()).or_else(|| d.time_column());
    let Some(x) = x else { return ("row".into(), vec![]) };
    let label = if x.role == Role::Time { "time".to_string() } else { x.name.clone() };
    // one series per group, as the fit plot draws them
    let group = d.group_column();
    let groups = d.group_values();
    let mut pts = vec![];
    for c in d.columns.iter().filter(|c| c.role == Role::Measured) {
        let row_pts = |g: Option<&str>| -> Vec<[f64; 2]> {
            (0..c.values.len()).filter(|&r| g.is_none_or(|g| group.is_some_and(|gc| gc.cell(r) == g)))
                .filter_map(|r| Some([x.values[r]?, c.values[r]?])).collect()
        };
        if group.is_some() && groups.len() > 1 { for g in &groups { pts.push((format!("{} ({g})", c.name), row_pts(Some(g)))); } }
        else { pts.push((c.name.clone(), row_pts(None))); }
    }
    (label, pts)
}

/// What each data set's conditions say, for the data set list: "same as the model", "EGF 10", or
/// "same as <earlier data set>".
pub fn condition_summaries(project: &Project) -> Vec<String> {
    let mut out: Vec<String> = vec![];
    for (k, d) in project.datasets.iter().enumerate() {
        let mut parts: Vec<String> = d.conditions.iter().filter(|c| !c.target.is_empty())
            .map(|c| if c.unknown { format!("{} unknown", c.target) } else { format!("{} {}", c.target, c.value) }).collect();
        if let Some(c) = d.inputs().next() { parts.push(format!("varies {}", c.name)); }
        if let Some(g) = d.group_column() { parts.push(format!("groups by {}", g.name)); }
        let same = project.datasets[..k].iter().position(|e| !e.conditions.is_empty() && e.conditions == d.conditions && e.inputs().next().is_none() && d.inputs().next().is_none());
        out.push(match (parts.is_empty(), same) {
            (_, Some(j)) => format!("same as {}", project.datasets[j].name),
            (true, None) => "same as the model".into(),
            (false, None) => parts.join(", "),
        });
    }
    out
}
