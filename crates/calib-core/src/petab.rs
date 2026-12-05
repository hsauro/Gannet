//! PEtab: export the problem as built to PEtab version 1 tables, and import a PEtab problem (v1 or v2, through
//! the engine's reader) as a project of data sets, connections and conditions.
//!
//! Import maps what has a home on the screens: species observables, scale factors and backgrounds, expressions,
//! errors given per point or estimated, conditions (known or unknown), steady-state read-outs and start times.
//! What has none is reported in `notes` rather than dropped silently.

use crate::compile::Compiled;
use crate::data::{Column, CondSetting, Dataset, Measure, NoiseChoice, ReadOut, Role, StartChoice};
use crate::model::ModelInfo;
use crate::project::{ParamSetting, PriorSetting, Project, cond_unknown_id, scale_ids};
use roadrunner_nitro::fit::{Measurement, ParamDef, ProblemDef, Scale, Value};
use std::collections::HashMap;
use std::path::Path;

// ------------------------------------------------------------------ export

fn cell(v: &Value) -> String {
    match v { Value::Num(x) if x.is_nan() => String::new(), Value::Num(x) => fmt(*x), Value::Par(p) => p.clone(), Value::Expr(e) => e.clone() }
}

fn fmt(x: f64) -> String { if x.is_infinite() { if x > 0.0 { "inf".into() } else { "-inf".into() } } else { format!("{x}") } }

fn scale_name(s: Scale) -> &'static str { match s { Scale::Lin => "lin", Scale::Log => "log", Scale::Log10 => "log10" } }

/// The tables of a problem: (file name, contents). `problem.yaml` names the others.
pub fn tables(def: &ProblemDef) -> Vec<(String, String)> {
    let mut out = vec![("model.xml".to_string(), def.sbml.clone())];

    // priors: PEtab v1's objectivePriorType and objectivePriorParameters, only when some parameter has one
    let priors = def.params.iter().any(|p| p.prior.is_some());
    let mut t = String::from("parameterId\tparameterScale\tlowerBound\tupperBound\tnominalValue\testimate");
    t += if priors { "\tobjectivePriorType\tobjectivePriorParameters\n" } else { "\n" };
    for p in &def.params {
        t += &format!("{}\t{}\t{}\t{}\t{}\t{}", p.id, scale_name(p.scale), fmt(p.lb), fmt(p.ub), fmt(p.nominal), p.estimate as u8);
        if priors {
            match p.prior.as_ref().and_then(PriorSetting::from_engine) {
                Some(s) => t += &format!("\t{}\t{};{}", s.kind.petab(), s.a, s.b),
                None => t += "\t\t",
            }
        }
        t += "\n";
    }
    out.push(("parameters.tsv".into(), t));

    let mut targets: Vec<&String> = vec![];
    for (_, ov) in &def.conditions { for (k, _) in ov { if !targets.contains(&k) { targets.push(k); } } }
    let mut t = format!("conditionId{}\n", targets.iter().map(|k| format!("\t{k}")).collect::<String>());
    for (id, ov) in &def.conditions {
        t += id;
        for k in &targets { t += &format!("\t{}", ov.iter().find(|x| &x.0 == *k).map_or(String::new(), |x| cell(&x.1))); }
        t += "\n";
    }
    out.push(("conditions.tsv".into(), t));

    let mut t = String::from("observableId\tobservableFormula\tobservableTransformation\tnoiseFormula\tnoiseDistribution\n");
    for o in &def.observables {
        let dist = match o.noise { roadrunner_nitro::fit::Noise::Normal => "normal", roadrunner_nitro::fit::Noise::Laplace => "laplace" };
        t += &format!("{}\t{}\t{}\t{}\t{dist}\n", o.id, o.formula, scale_name(o.transform), o.noise_formula);
    }
    out.push(("observables.tsv".into(), t));

    let mut t = String::from("observableId\tpreequilibrationConditionId\tsimulationConditionId\tmeasurement\ttime\tobservableParameters\tnoiseParameters\n");
    let join = |v: &[Value]| v.iter().map(cell).collect::<Vec<_>>().join(";");
    for m in &def.measurements {
        t += &format!("{}\t{}\t{}\t{}\t{}\t{}\t{}\n", m.observable, m.preeq_condition, m.condition, fmt(m.value), fmt(m.time),
                      join(&m.observable_parameters), join(&m.noise_parameters));
    }
    out.push(("measurements.tsv".into(), t));

    out.push(("problem.yaml".into(), "format_version: 1\nparameter_file: parameters.tsv\nproblems:\n  - condition_files: [conditions.tsv]\n    \
        measurement_files: [measurements.tsv]\n    observable_files: [observables.tsv]\n    sbml_files: [model.xml]\n".into()));
    out
}

/// Write the problem as built into `dir` as PEtab v1. Returns notes on what PEtab v1 cannot hold.
pub fn export(c: &Compiled, dir: &Path) -> Result<Vec<String>, String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    for (name, text) in tables(&c.def) {
        std::fs::write(dir.join(&name), text).map_err(|e| format!("{name}: {e}"))?;
    }
    let mut notes = vec![];
    if !c.def.start_times.is_empty() { notes.push("Runs that start later than time 0 cannot be written in PEtab version 1; they start at 0 there.".into()); }
    Ok(notes)
}

// ------------------------------------------------------------------ import

pub struct Imported {
    pub project: Project,
    /// What did not map cleanly, in plain words.
    pub notes: Vec<String>,
}

/// Import the PEtab problem whose YAML file is `yaml`.
pub fn import(yaml: &Path) -> Result<Imported, String> {
    let def = roadrunner_nitro::fit::petab::load(yaml)?;
    let name: String = yaml.file_stem().map_or("PEtab".into(), |s| s.to_string_lossy().to_string());
    import_def(&def, &name)
}

/// What one observable becomes in a Measured column.
struct ObsMap { measure: Measure, target: String, expr: String, scale_par: Option<String>, bg_par: Option<String> }

fn compact(s: &str) -> String { s.chars().filter(|c| !c.is_whitespace()).collect() }

/// Map an observable formula: a species, scale x species (+ background), or an expression with its numeric
/// placeholders filled in from `op` (the values of its first measurement).
fn map_observable(id: &str, formula: &str, op: &[Value], species: &[String], notes: &mut Vec<String>) -> ObsMap {
    let f = compact(formula);
    let (p1, p2) = (format!("observableParameter1_{id}"), format!("observableParameter2_{id}"));
    let par = |k: usize| match op.get(k) { Some(Value::Par(p)) => Some(p.clone()), _ => None };
    let plain = ObsMap { measure: Measure::Is, target: String::new(), expr: String::new(), scale_par: None, bg_par: None };
    if species.contains(&f) { return ObsMap { target: f, ..plain }; }
    for s in species {
        if f == format!("{p1}*{s}") || f == format!("{s}*{p1}") {
            if let Some(p) = par(0) { return ObsMap { measure: Measure::Scaled, target: s.clone(), scale_par: Some(p), ..plain }; }
        }
        for g in [format!("{p1}*{s}+{p2}"), format!("{s}*{p1}+{p2}"), format!("{p2}+{p1}*{s}")] {
            if f == g {
                if let (Some(a), Some(b)) = (par(0), par(1)) {
                    return ObsMap { measure: Measure::ScaledWithBackground, target: s.clone(), scale_par: Some(a), bg_par: Some(b), ..plain };
                }
            }
        }
    }
    // an expression: numeric placeholders filled in
    let mut e = formula.to_string();
    for (k, v) in op.iter().enumerate() {
        let ph = format!("observableParameter{}_{id}", k + 1);
        match v {
            Value::Num(x) => e = e.replace(&ph, &format!("({x})")),
            _ => notes.push(format!("Observable {id}: its placeholder {ph} is a parameter in a formula the screens cannot show; connect the column in step 3.")),
        }
    }
    ObsMap { measure: Measure::Expression, expr: e, ..plain }
}

pub fn import_def(def: &ProblemDef, name: &str) -> Result<Imported, String> {
    let mut notes: Vec<String> = vec![];
    let info = ModelInfo::from_antimony(&def.sbml).map_err(|e| format!("The PEtab model could not be read: {e}"))?;
    let species = info.species_ids();
    let pdef: HashMap<&str, &ParamDef> = def.params.iter().map(|p| (p.id.as_str(), p)).collect();
    let cond: HashMap<&str, &Vec<(String, Value)>> = def.conditions.iter().map(|(id, ov)| (id.as_str(), ov)).collect();
    let mut project = Project::new();
    project.model = def.sbml.clone();
    // settings to copy onto generated parameters once they exist: (our id, PEtab parameter)
    let mut carry: Vec<(String, String)> = vec![];
    // estimated error parameters: (data set index, column, measured quantity, PEtab parameter)
    let mut err_ids: Vec<(usize, String, String, String)> = vec![];

    // one data set per (simulation condition, pre-equilibration, read along time or at steady state)
    let mut groups: Vec<((String, String, bool), Vec<&Measurement>)> = vec![];
    for m in &def.measurements {
        let key = (m.condition.clone(), m.preeq_condition.clone(), m.time.is_infinite());
        match groups.iter_mut().find(|g| g.0 == key) { Some(g) => g.1.push(m), None => groups.push((key, vec![m])) }
    }
    let several_kinds = |c: &str, p: &str| groups.iter().filter(|g| g.0 .0 == c && g.0 .1 == p).count() > 1;
    // an estimated parameter that is the value of a condition in more than one data set: one shared unknown, named
    // after the PEtab parameter (one unknown per data set would change the problem)
    let mut cond_uses: HashMap<&str, usize> = HashMap::new();
    for ((c, _, _), _) in &groups {
        let Some(ov) = cond.get(c.as_str()) else { continue };
        for (_, v) in ov.iter() {
            if let Value::Par(p) = v { *cond_uses.entry(p.as_str()).or_default() += 1; }
        }
    }
    for ((c, pre, ss), ms) in &groups {
        let mut dname = if pre.is_empty() { c.clone() } else { format!("{c} after {pre}") };
        if *ss && several_kinds(c, pre) { dname += ", steady state"; }
        // observables in order of appearance; one row per (time, replicate)
        let mut obs: Vec<&str> = vec![];
        for m in ms { if !obs.contains(&m.observable.as_str()) { obs.push(&m.observable); } }
        let mut rows: Vec<(f64, HashMap<&str, (f64, Option<f64>)>)> = vec![];
        for m in ms {
            let sd = match m.noise_parameters.first() { Some(Value::Num(x)) => Some(*x), _ => None };
            let slot = rows.iter_mut().find(|r| r.0.to_bits() == m.time.to_bits() && !r.1.contains_key(m.observable.as_str()));
            match slot { Some(r) => { r.1.insert(&m.observable, (m.value, sd)); }, None => rows.push((m.time, HashMap::from([(m.observable.as_str(), (m.value, sd))]))) }
        }
        rows.sort_by(|a, b| a.0.total_cmp(&b.0));
        let n = rows.len();
        let mk = |name: String, role: Role, values: Vec<Option<f64>>| Column {
            name, role, text: vec![], numeric: true, target: String::new(), use_error_column: true, noise: NoiseChoice::Auto, own_error: false, measure: Measure::Is,
            expr: String::new(), share_scale: false, log_data: false, sets: String::new(), factor: 1.0, guessed: false, values,
        };
        let mut cols = vec![];
        if !*ss { cols.push(mk("time".into(), Role::Time, rows.iter().map(|r| Some(r.0)).collect())); }
        for o in &obs {
            let od = def.observables.iter().find(|x| x.id == *o).ok_or(format!("observable {o} is not in the observable table"))?;
            let first = ms.iter().find(|m| m.observable == *o).unwrap();
            let map = map_observable(o, &od.formula, &first.observable_parameters, &species, &mut notes);
            let mut col = mk(o.to_string(), Role::Measured, rows.iter().map(|r| r.1.get(o).map(|v| v.0)).collect());
            (col.measure, col.target, col.expr) = (map.measure, map.target.clone(), map.expr.clone());
            col.log_data = od.transform != Scale::Lin;
            if od.transform == Scale::Log { notes.push(format!("Observable {o} uses a natural-log transform; it is compared on a log10 scale here.")); }
            // the error: per point (a number), estimated (a parameter), or another formula
            let nf = compact(&od.noise_formula);
            let per_point = nf == format!("noiseParameter1_{o}") && ms.iter().filter(|m| m.observable == *o).all(|m| matches!(m.noise_parameters.first(), Some(Value::Num(_))));
            let constant = nf.parse::<f64>().ok();
            // the estimated error parameter behind this column, to tell shared errors from separate ones
            let first_np = ms.iter().find(|m| m.observable == *o).and_then(|m| m.noise_parameters.first());
            let err: Option<String> = if pdef.get(nf.as_str()).is_some_and(|p| p.estimate) { Some(nf.clone()) }
                else if let (true, Some(Value::Par(p))) = (nf.starts_with("noiseParameter1_"), first_np) { Some(p.clone()) } else { None };
            if od.noise == roadrunner_nitro::fit::Noise::Laplace { col.noise = NoiseChoice::Robust; }
            else if per_point || constant.is_some() {
                col.noise = NoiseChoice::FromColumn;
                let sd: Vec<Option<f64>> = rows.iter().map(|r| r.1.get(o).map(|v| v.1.or(constant).unwrap_or(f64::NAN)).filter(|x| x.is_finite())).collect();
                cols.push(col);
                cols.push(mk(format!("{o}_sd"), Role::Error { of: o.to_string() }, sd));
                if let Some(p) = &map.scale_par { carry.push((scale_ids(o, &dname, false).0, p.clone())); }
                if let Some(p) = &map.bg_par { carry.push((scale_ids(o, &dname, false).1, p.clone())); }
                continue;
            } else {
                col.noise = NoiseChoice::Constant;
                if !pdef.get(nf.as_str()).is_some_and(|p| p.estimate) && !nf.starts_with("noiseParameter1_") {
                    notes.push(format!("Observable {o}: its noise formula '{}' is replaced by an error estimated by the program.", od.noise_formula));
                }
            }
            if let Some(p) = &map.scale_par { carry.push((scale_ids(o, &dname, false).0, p.clone())); }
            if let Some(p) = &map.bg_par { carry.push((scale_ids(o, &dname, false).1, p.clone())); }
            if let Some(e) = err {
                let key = if col.measure == Measure::Expression { col.expr.clone() } else { col.target.clone() };
                err_ids.push((project.datasets.len(), col.name.clone(), key, e));
            }
            cols.push(col);
        }
        let _ = n;
        let mut d = Dataset { name: dname.clone(), source: format!("PEtab {name}"), columns: cols, enabled: true, conditions: vec![], group_settings: vec![],
                              start: StartChoice::ModelInitial, readout: if *ss { ReadOut::SteadyState } else { ReadOut::EachTime }, weight: 1.0 };
        for (target, v) in cond.get(c.as_str()).map_or(&vec![], |v| *v) {
            match v {
                Value::Num(x) if x.is_nan() => {}
                Value::Num(x) => d.conditions.push(CondSetting::known(target, *x)),
                Value::Par(p) if pdef.get(p.as_str()).is_some_and(|q| q.estimate) => {
                    let mut u = CondSetting::unknown(target);
                    if cond_uses.get(p.as_str()).copied().unwrap_or(0) > 1 { u.shared = p.clone(); }
                    carry.push((cond_unknown_id(&u, &dname, None), p.clone()));
                    d.conditions.push(u);
                }
                Value::Par(p) => match pdef.get(p.as_str()) {
                    Some(q) => d.conditions.push(CondSetting::known(target, q.nominal)),
                    None => notes.push(format!("Condition {c}: {target} = {p} is not a known parameter; left out.")),
                },
                Value::Expr(e) => notes.push(format!("Condition {c}: {target} = {e} is a formula, which the screens cannot hold; left out.")),
            }
        }
        if !pre.is_empty() {
            if pre == c { d.start = StartChoice::AtRestOwn; }
            else {
                d.start = StartChoice::AtRestOwn;
                notes.push(format!("{dname}: it starts at rest under condition {pre}, which the screens cannot express; it starts at rest under its own conditions instead."));
            }
        }
        if let Some((_, t0)) = def.start_times.iter().find(|s| &s.0 == c) { if d.start == StartChoice::ModelInitial { d.start = StartChoice::StartAt(*t0); } }
        project.datasets.push(d);
    }

    // parameters: model parameters take their PEtab settings; generated ones those carried over
    // a measured quantity whose data sets use different error parameters: the most used one stays the shared
    // error; the data sets with another get an error of their own (one per data set)
    let mut keys: Vec<&str> = vec![];
    for e in &err_ids { if !keys.contains(&e.2.as_str()) { keys.push(&e.2); } }
    for k in keys {
        let of: Vec<&(usize, String, String, String)> = err_ids.iter().filter(|e| e.2 == k).collect();
        let mut ids: Vec<(&str, usize)> = vec![];
        for e in &of { match ids.iter_mut().find(|x| x.0 == e.3) { Some(x) => x.1 += 1, None => ids.push((&e.3, 1)) } }
        if ids.len() < 2 { continue; }
        let main = ids.iter().max_by_key(|x| x.1).unwrap().0;
        for e in of.iter().filter(|e| e.3 != main) {
            if let Some(c) = project.datasets[e.0].columns.iter_mut().find(|c| c.name == e.1) { c.own_error = true; }
        }
        // two or more data sets sharing an error other than the main one: each gets its own here
        if ids.iter().any(|x| x.0 != main && x.1 > 1) {
            notes.push(format!("The errors of {k} come in more than two shared groups; data sets outside the largest group each get an error of their own."));
        }
    }
    project.sync_params(&info);
    let setting = |p: &ParamDef| (p.estimate, p.nominal, p.lb, p.ub, p.scale != Scale::Lin);
    for s in &mut project.params {
        let src = if s.generated() { carry.iter().find(|c| c.0 == s.id).and_then(|c| pdef.get(c.1.as_str())).copied() } else { pdef.get(s.id.as_str()).copied() };
        if let Some(p) = src {
            let (est, nom, lb, ub, log) = setting(p);
            *s = ParamSetting { estimate: est, start: if nom.is_finite() { nom } else { s.start }, lower: if lb.is_finite() { lb } else { s.lower },
                                upper: if ub.is_finite() { ub } else { s.upper }, log: log && lb > 0.0,
                                prior: p.prior.as_ref().and_then(PriorSetting::from_engine), ..s.clone() };
            if let (Some(_), None) = (&p.prior, &s.prior) { notes.push(format!("The prior on {} is of a kind the screens do not offer; it was left out.", s.shown())); }
        }
    }
    let used: Vec<&String> = carry.iter().map(|c| &c.1).collect();
    for p in &def.params {
        let in_model = info.params.iter().any(|q| q.0 == p.id);
        let noise_like = def.observables.iter().any(|o| compact(&o.noise_formula) == p.id);
        if !in_model && !used.contains(&&p.id) && !noise_like && p.estimate {
            notes.push(format!("Parameter {} is estimated in PEtab but is not used by anything the screens can show.", p.id));
        }
    }
    if !notes.is_empty() { notes.sort(); notes.dedup(); }
    Ok(Imported { project, notes })
}
