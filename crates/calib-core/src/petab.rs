//! PEtab: export the problem as built to PEtab version 1 tables, and import a PEtab problem (v1 or v2, through
//! the engine's reader) as a project of data sets, connections and conditions.
//!
//! Import maps what has a home on the screens: species observables, scale factors and backgrounds, expressions,
//! errors given per point or estimated, conditions (known or unknown), steady-state read-outs and start times.
//! What has none is reported in `notes` rather than dropped silently.

use crate::compile::Compiled;
use crate::data::{Column, CondSetting, Dataset, Measure, NoiseChoice, ReadOut, Role, StartChoice};
use crate::model::ModelInfo;
use crate::project::{ParamSetting, PriorSetting, Project, cond_unknown_id, scale_group_ids, scale_ids};
use roadrunner_nitro::fit::petab2::EXPERIMENT_PAR;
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
pub fn tables(def: &ProblemDef) -> Vec<(String, String)> { tables_named(def, &Names::default()) }

/// PEtab's optional names: an observable's name (the column it comes from) and each measurement's data set.
#[derive(Clone, Debug, Default)]
pub struct Names {
    /// observableId -> observableName.
    pub observables: HashMap<String, String>,
    /// The datasetId of each measurement, in the order of the measurements (empty: none written).
    pub datasets: Vec<String>,
}

/// A data set's name as a PEtab datasetId (letters, digits and _): "Time course, L = 10" -> "Time_course_L_10".
pub fn dataset_id(name: &str) -> String {
    let s: String = name.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '_' }).collect();
    let mut out = String::new();
    for c in s.chars() { if !(c == '_' && out.ends_with('_')) { out.push(c); } }
    let out = out.trim_matches('_').to_string();
    if out.is_empty() || out.chars().next().is_some_and(|c| c.is_ascii_digit()) { format!("d_{out}") } else { out }
}

/// A datasetId read back as a name: "Time_course_L_10" -> "Time course L 10".
fn dataset_name(id: &str) -> String { id.replace('_', " ").trim().to_string() }

/// The PEtab tables of a problem, with the optional names where given.
pub fn tables_named(def: &ProblemDef, names: &Names) -> Vec<(String, String)> {
    let mut out = vec![("model.xml".to_string(), def.sbml.clone())];

    // priors: PEtab v1's objectivePriorType and objectivePriorParameters, only when some parameter has one
    // a v1 table names only the v1 kinds; the others (PEtab v2 only) are left out (export says so)
    let v1 = |p: &ParamDef| p.prior.as_ref().and_then(PriorSetting::from_engine).filter(|s| s.kind.in_v1());
    let priors = def.params.iter().any(|p| v1(p).is_some());
    let mut t = String::from("parameterId\tparameterScale\tlowerBound\tupperBound\tnominalValue\testimate");
    t += if priors { "\tobjectivePriorType\tobjectivePriorParameters\n" } else { "\n" };
    for p in &def.params {
        t += &format!("{}\t{}\t{}\t{}\t{}\t{}", p.id, scale_name(p.scale), fmt(p.lb), fmt(p.ub), fmt(p.nominal), p.estimate as u8);
        if priors {
            match v1(p) {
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

    let named = !names.observables.is_empty();
    let mut t = format!("observableId{}\tobservableFormula\tobservableTransformation\tnoiseFormula\tnoiseDistribution\n", if named { "\tobservableName" } else { "" });
    for o in &def.observables {
        let dist = match o.noise { roadrunner_nitro::fit::Noise::Normal => "normal", roadrunner_nitro::fit::Noise::Laplace => "laplace" };
        let name = if named { format!("\t{}", names.observables.get(&o.id).map_or("", String::as_str)) } else { String::new() };
        t += &format!("{}{name}\t{}\t{}\t{}\t{dist}\n", o.id, o.formula, scale_name(o.transform), o.noise_formula);
    }
    out.push(("observables.tsv".into(), t));

    let with_ds = !names.datasets.is_empty() && names.datasets.len() == def.measurements.len();
    let mut t = format!("observableId\tpreequilibrationConditionId\tsimulationConditionId\tmeasurement\ttime\tobservableParameters\tnoiseParameters{}\n",
                        if with_ds { "\tdatasetId" } else { "" });
    let join = |v: &[Value]| v.iter().map(cell).collect::<Vec<_>>().join(";");
    for (k, m) in def.measurements.iter().enumerate() {
        let ds = if with_ds { format!("\t{}", names.datasets[k]) } else { String::new() };
        t += &format!("{}\t{}\t{}\t{}\t{}\t{}\t{}{ds}\n", m.observable, m.preeq_condition, m.condition, fmt(m.value), fmt(m.time),
                      join(&m.observable_parameters), join(&m.noise_parameters));
    }
    out.push(("measurements.tsv".into(), t));

    out.push(("problem.yaml".into(), "format_version: 1\nparameter_file: parameters.tsv\nproblems:\n  - condition_files: [conditions.tsv]\n    \
        measurement_files: [measurements.tsv]\n    observable_files: [observables.tsv]\n    sbml_files: [model.xml]\n".into()));
    out
}

/// The names the screens give the problem's observables (their columns) and measurements (their data sets).
pub fn names_of(c: &Compiled, dataset_names: &[String]) -> Names {
    let mut n = Names::default();
    for (m, s) in c.def.measurements.iter().zip(c.measurement_series()) {
        n.observables.entry(m.observable.clone()).or_insert_with(|| s.column.clone());
        n.datasets.push(dataset_id(dataset_names.get(s.dataset).map_or("data", String::as_str)));
    }
    n
}

/// Write the problem as built into `dir` as PEtab v1, with the data sets' and columns' names (PEtab's datasetId
/// and observableName). Returns notes on what PEtab v1 cannot hold.
pub fn export(c: &Compiled, dataset_names: &[String], dir: &Path) -> Result<Vec<String>, String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    for (name, text) in tables_named(&c.def, &names_of(c, dataset_names)) {
        std::fs::write(dir.join(&name), text).map_err(|e| format!("{name}: {e}"))?;
    }
    let mut notes = vec![];
    if !c.def.start_times.is_empty() { notes.push("Runs that start later than time 0 cannot be written in PEtab version 1; they start at 0 there.".into()); }
    for p in &c.def.params {
        if let Some(s) = p.prior.as_ref().and_then(PriorSetting::from_engine).filter(|s| !s.kind.in_v1()) {
            notes.push(format!("The prior on {} ({}) has no name in PEtab version 1; it is left out of the export.", p.id, s.kind.petab()));
        }
    }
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
    let names = read_names(yaml, def.measurements.len());
    import_def_named(&def, &name, &names)
}

/// The files a PEtab YAML lists under `key` ("observable_files: [a.tsv]" or a list of "- a.tsv" lines).
fn yaml_files(text: &str, key: &str) -> Vec<String> {
    let mut out = vec![];
    let mut lines = text.lines().skip_while(|l| !l.trim_start().trim_start_matches("- ").starts_with(&format!("{key}:")));
    let Some(first) = lines.next() else { return out };
    let rest = first.split_once(':').map_or("", |x| x.1).trim();
    let clean = |s: &str| s.trim().trim_matches(|c| c == '"' || c == '\'').to_string();
    if let Some(inner) = rest.strip_prefix('[') {
        out.extend(inner.trim_end_matches(']').split(',').map(clean).filter(|s| !s.is_empty()));
    } else if !rest.is_empty() {
        out.push(clean(rest));
    } else {
        for l in lines { match l.trim().strip_prefix("- ") { Some(f) if !f.contains(':') => out.push(clean(f)), _ => break } }
    }
    out
}

/// PEtab's optional observableName and datasetId columns, which the engine's loader does not keep. The data set
/// ids are used only when there is one per measurement the engine read.
fn read_names(yaml: &Path, n_measurements: usize) -> Names {
    let mut n = Names::default();
    let Ok(text) = std::fs::read_to_string(yaml) else { return n };
    let dir = yaml.parent().unwrap_or(Path::new("."));
    let table = |f: &str| -> Option<(Vec<String>, Vec<Vec<String>>)> {
        let t = std::fs::read_to_string(dir.join(f)).ok()?;
        let mut rows = t.lines().filter(|l| !l.trim().is_empty());
        let head: Vec<String> = rows.next()?.split('\t').map(|s| s.trim().to_string()).collect();
        Some((head, rows.map(|l| l.split('\t').map(|s| s.trim().to_string()).collect()).collect()))
    };
    for f in yaml_files(&text, "observable_files") {
        let Some((head, rows)) = table(&f) else { continue };
        let (Some(i), Some(j)) = (head.iter().position(|h| h == "observableId"), head.iter().position(|h| h == "observableName")) else { continue };
        for r in rows {
            if let (Some(id), Some(name)) = (r.get(i), r.get(j)) { if !name.is_empty() { n.observables.insert(id.clone(), name.clone()); } }
        }
    }
    let mut ds = vec![];
    for f in yaml_files(&text, "measurement_files") {
        let Some((head, rows)) = table(&f) else { continue };
        let j = head.iter().position(|h| h == "datasetId");
        ds.extend(rows.iter().map(|r| j.and_then(|j| r.get(j)).cloned().unwrap_or_default()));
    }
    if ds.len() == n_measurements && ds.iter().all(|d| !d.is_empty()) { n.datasets = ds; }
    n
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

/// A data set to build from one or more PEtab groups: the groups (index, value of the varied quantity), the quantity
/// that varies between them (an Input column), a single read-out time shared by every measurement, and whether
/// they are pre-equilibrated in the baseline (the input at 0, all else the same).
struct Unit { members: Vec<(usize, Option<f64>)>, input: Option<String>, fixed_time: Option<f64>, baseline_preeq: bool }

type Group<'a> = ((String, String, bool), Vec<&'a Measurement>);

/// Groups that differ only in the number one quantity is set to become one data set with that quantity as an
/// Input column (a dose response, or time courses at several doses); every other group stays a data set of its
/// own. "Only" means the same pre-equilibration (none, its own condition, or a baseline at 0), the same read-out
/// kind, the same observables with the same parameters, and every other condition value equal (an absent value
/// is the model's own).
fn regroup(groups: &[Group], cond: &HashMap<&str, &Vec<(String, Value)>>, info: &ModelInfo) -> Vec<Unit> {
    let empty: Vec<(String, Value)> = vec![];
    let ov = |g: usize| -> &Vec<(String, Value)> { cond.get(groups[g].0 .0.as_str()).copied().unwrap_or(&empty) };
    // the value a group sets `t` to: a number, the model's value when it sets nothing, None when not a number
    let value = |g: usize, t: &str| -> Option<f64> {
        match ov(g).iter().find(|x| x.0 == t) {
            Some((_, Value::Num(x))) if x.is_finite() => Some(*x),
            Some(_) => None,
            None => info.value_of(t),
        }
    };
    let text = |v: &Value| match v { Value::Num(x) => format!("{x}"), Value::Par(p) => format!("@{p}"), Value::Expr(e) => format!("={e}") };
    // what must match within a series, apart from the value of `t`
    let sig = |g: usize, t: &str| -> String {
        let ((c, pre, ss), ms) = &groups[g];
        let mut others: Vec<String> = ov(g).iter().filter(|x| x.0 != t).map(|x| format!("{}={}", x.0, text(&x.1))).collect();
        others.sort();
        let pre_kind = if pre.is_empty() { "none".to_string() } else if pre == c { "own".to_string() } else {
            // a baseline: the pre-equilibration condition is this one with t at 0
            let p_ov = cond.get(pre.as_str()).copied().unwrap_or(&empty);
            let mut p_others: Vec<String> = p_ov.iter().filter(|x| x.0 != t).map(|x| format!("{}={}", x.0, text(&x.1))).collect();
            p_others.sort();
            let at0 = match p_ov.iter().find(|x| x.0 == t) { Some((_, Value::Num(x))) => *x == 0.0, Some(_) => false, None => info.value_of(t) == Some(0.0) };
            if at0 && p_others == others { "baseline".to_string() } else { format!("other:{pre}") }
        };
        let mut obs: Vec<String> = vec![];
        for m in ms {
            let np: Vec<String> = m.noise_parameters.iter().filter(|v| !matches!(v, Value::Num(_))).map(text).collect();
            let k = format!("{}[{}][{}]", m.observable, m.observable_parameters.iter().map(text).collect::<Vec<_>>().join(";"), np.join(";"));
            if !obs.contains(&k) { obs.push(k); }
        }
        obs.sort();
        format!("{pre_kind}|{ss}|{}|{}", obs.join(","), others.join(","))
    };
    // quantities set to a number somewhere: the candidates for an Input column
    let mut targets: Vec<String> = vec![];
    for g in 0..groups.len() { for (t, v) in ov(g) { if matches!(v, Value::Num(_)) && !targets.contains(t) { targets.push(t.clone()); } } }
    let mut done = vec![false; groups.len()];
    let mut out = vec![];
    for g in 0..groups.len() {
        if done[g] { continue; }
        let mut best: Option<(String, Vec<usize>)> = None;
        for t in &targets {
            let Some(_) = value(g, t) else { continue };
            let s = sig(g, t);
            let members: Vec<usize> = (g..groups.len()).filter(|&h| !done[h] && value(h, t).is_some() && sig(h, t) == s).collect();
            let mut vals: Vec<u64> = members.iter().map(|&h| value(h, t).unwrap().to_bits()).collect();
            vals.sort();
            vals.dedup();
            // a series needs two values at least, and one group per value
            if vals.len() >= 2 && vals.len() == members.len() && best.as_ref().is_none_or(|b| members.len() > b.1.len()) { best = Some((t.clone(), members)); }
        }
        match best {
            Some((t, members)) => {
                for &h in &members { done[h] = true; }
                let times: Vec<f64> = members.iter().flat_map(|&h| groups[h].1.iter().map(|m| m.time)).collect();
                let fixed_time = (!groups[g].0 .2 && times.iter().all(|x| x.to_bits() == times[0].to_bits()) && times[0] > 0.0).then(|| times[0]);
                let baseline_preeq = sig(g, &t).starts_with("baseline|");
                out.push(Unit { members: members.iter().map(|&h| (h, value(h, &t))).collect(), input: Some(t), fixed_time, baseline_preeq });
            }
            None => {
                done[g] = true;
                out.push(Unit { members: vec![(g, None)], input: None, fixed_time: None, baseline_preeq: false });
            }
        }
    }
    out
}

/// A PEtab condition's values as condition settings of data set `dname` (`group`: whose unknowns they are), less
/// `skip` (an input's quantity, held in its column). Estimated parameters become unknowns (shared when the same
/// parameter is used by more than one condition); their settings are carried over.
#[allow(clippy::too_many_arguments)]
fn map_conds(ov: &[(String, Value)], cname: &str, dname: &str, group: Option<&str>, skip: Option<&str>, pdef: &HashMap<&str, &ParamDef>,
             cond_uses: &HashMap<&str, usize>, carry: &mut Vec<(String, String)>, notes: &mut Vec<String>) -> Vec<CondSetting> {
    let mut out = vec![];
    for (target, v) in ov {
        // the experiment number of PEtab v2 periods: held as the data set's changes during runs
        if Some(target.as_str()) == skip || target == EXPERIMENT_PAR { continue; }
        match v {
            Value::Num(x) if x.is_nan() => {}
            Value::Num(x) => out.push(CondSetting::known(target, *x)),
            Value::Par(p) if pdef.get(p.as_str()).is_some_and(|q| q.estimate) => {
                let mut u = CondSetting::unknown(target);
                if cond_uses.get(p.as_str()).copied().unwrap_or(0) > 1 { u.shared = p.clone(); }
                carry.push((cond_unknown_id(&u, dname, group), p.clone()));
                out.push(u);
            }
            Value::Par(p) => match pdef.get(p.as_str()) {
                Some(q) => out.push(CondSetting::known(target, q.nominal)),
                None => notes.push(format!("Condition {cname}: {target} = {p} is not a known parameter; left out.")),
            },
            Value::Expr(e) => notes.push(format!("Condition {cname}: {target} = {e} is a formula, which the screens cannot hold; left out.")),
        }
    }
    out
}

/// One change of a PEtab v2 period: (time, target, value; None for a formula the screens cannot hold).
type PeriodChange = (f64, String, Option<Value>);

/// The PEtab v2 periods after the first, as the engine's import writes them: model events `__petab_period_k`,
/// triggered by `time >= t` and `__petab_experiment == j`. Returns (experiment j -> its changes) and the model
/// without those events (the screens hold them as changes during runs, and compiling adds them back). A model
/// without such events comes back unchanged; one whose period events do not read as expected is left whole.
fn take_periods(sbml: &str) -> (HashMap<usize, Vec<PeriodChange>>, String) {
    use sbml_io::{Math, Number, Op};
    let mut out: HashMap<usize, Vec<PeriodChange>> = HashMap::new();
    if !sbml.contains("__petab_period_") { return (out, sbml.to_string()); }
    let Ok(read) = sbml_io::read(sbml) else { return (out, sbml.to_string()) };
    let mut doc = read.document;
    let Some(m) = doc.model.as_mut() else { return (out, sbml.to_string()) };
    let num = |x: &Math| match x {
        Math::Number { value: Number::Real(v), .. } => Some(*v),
        Math::Number { value: Number::Integer(v), .. } => Some(*v as f64),
        Math::Number { value: Number::ENotation(a, e), .. } => Some(a * 10f64.powi(*e as i32)),
        Math::Number { value: Number::Rational(a, b), .. } => Some(*a as f64 / *b as f64),
        _ => None,
    };
    // the trigger: time >= t and experiment == j (in either order)
    let read_trigger = |t: &Math| -> Option<(f64, usize)> {
        let Math::Apply(Op::And, args) = t else { return None };
        let (mut time, mut exp) = (None, None);
        for a in args {
            match a {
                Math::Apply(Op::Geq, v) if v.len() == 2 && matches!(v[0], Math::Symbol(_)) => time = num(&v[1]),
                Math::Apply(Op::Eq, v) if v.len() == 2 && matches!(&v[0], Math::Ident(id) if id == EXPERIMENT_PAR) => exp = num(&v[1]).map(|x| x as usize),
                _ => {}
            }
        }
        Some((time?, exp?))
    };
    for ev in m.events.iter().filter(|e| e.id.as_deref().is_some_and(|i| i.starts_with("__petab_period_"))) {
        let Some((t, j)) = ev.trigger.as_ref().and_then(|tr| tr.math.as_ref()).and_then(read_trigger) else { return (HashMap::new(), sbml.to_string()) };
        for a in &ev.assignments {
            let v = match &a.math {
                Some(Math::Ident(id)) => Some(Value::Par(id.clone())),
                Some(x) => num(x).map(Value::Num),
                None => None,
            };
            out.entry(j).or_default().push((t, a.variable.clone(), v));
        }
    }
    // the targets the engine made non-constant for the events are constant again, unless a model event or rule
    // still changes them
    let targets: Vec<String> = out.values().flatten().map(|c| c.1.clone()).collect();
    m.events.retain(|e| !e.id.as_deref().is_some_and(|i| i.starts_with("__petab_period_")));
    m.parameters.retain(|p| p.id != EXPERIMENT_PAR);
    let still: Vec<String> = m.events.iter().flat_map(|e| e.assignments.iter().map(|a| a.variable.clone()))
        .chain(m.rules.iter().filter_map(|r| r.variable().map(str::to_string))).collect();
    for p in m.parameters.iter_mut().filter(|p| targets.contains(&p.id) && !still.contains(&p.id)) { p.constant = Some(true); }
    for c in m.compartments.iter_mut().filter(|c| targets.contains(&c.id) && !still.contains(&c.id)) { c.constant = Some(true); }
    (out, sbml_io::write(&doc))
}

pub fn import_def(def: &ProblemDef, name: &str) -> Result<Imported, String> { import_def_named(def, name, &Names::default()) }

/// Import a problem with PEtab's optional names: data sets named by their datasetId, columns by their
/// observableName (each where it is unambiguous).
pub fn import_def_named(def: &ProblemDef, name: &str, names: &Names) -> Result<Imported, String> {
    let mut notes: Vec<String> = vec![];
    // each measurement's datasetId, by its place in the problem
    let ds_of: HashMap<*const Measurement, &str> = if names.datasets.len() == def.measurements.len() {
        def.measurements.iter().zip(&names.datasets).map(|(m, d)| (m as *const Measurement, d.as_str())).collect()
    } else { HashMap::new() };
    // PEtab v2 periods after the first: changes during runs, out of the model
    let (periods, model) = take_periods(&def.sbml);
    let info = ModelInfo::from_antimony(&model).map_err(|e| format!("The PEtab model could not be read: {e}"))?;
    let species = info.species_ids();
    let pdef: HashMap<&str, &ParamDef> = def.params.iter().map(|p| (p.id.as_str(), p)).collect();
    let cond: HashMap<&str, &Vec<(String, Value)>> = def.conditions.iter().map(|(id, ov)| (id.as_str(), ov)).collect();
    let mut project = Project::new();
    project.model = model.clone();
    // settings to copy onto generated parameters once they exist: (our id, PEtab parameter)
    let mut carry: Vec<(String, String)> = vec![];
    // estimated error parameters: (data set index, column, measured quantity, PEtab parameter)
    let mut err_ids: Vec<(usize, String, String, String)> = vec![];

    // one group per (simulation condition, pre-equilibration, read along time or at steady state)
    let mut groups: Vec<((String, String, bool), Vec<&Measurement>)> = vec![];
    for m in &def.measurements {
        let key = (m.condition.clone(), m.preeq_condition.clone(), m.time.is_infinite());
        match groups.iter_mut().find(|g| g.0 == key) { Some(g) => g.1.push(m), None => groups.push((key, vec![m])) }
    }
    // an estimated parameter that is the value of a condition in more than one data set: one shared unknown, named
    // after the PEtab parameter (one unknown per data set would change the problem)
    let mut cond_uses: HashMap<&str, usize> = HashMap::new();
    for ((c, _, _), _) in &groups {
        let Some(ov) = cond.get(c.as_str()) else { continue };
        for (_, v) in ov.iter() {
            if let Value::Par(p) = v { *cond_uses.entry(p.as_str()).or_default() += 1; }
        }
    }
    for list in periods.values() {
        for (_, _, v) in list { if let Some(Value::Par(p)) = v { *cond_uses.entry(p.as_str()).or_default() += 1; } }
    }
    let units = regroup(&groups, &cond, &info);
    let empty: Vec<(String, Value)> = vec![];
    let several_kinds = |c: &str, p: &str| groups.iter().filter(|g| g.0 .0 == c && g.0 .1 == p).count() > 1;
    let mut dnames: Vec<String> = vec![];
    for u in &units {
        let ((c, pre, ss), _) = &groups[u.members[0].0];
        let input = u.input.as_deref();
        // the data set's name: the condition, or for a series the varied quantity
        let mut dname = match input {
            Some(t) if *ss => format!("{t} dose response, steady state"),
            Some(t) if u.fixed_time.is_some() => format!("{t} dose response"),
            Some(t) => format!("time courses by {t}"),
            None => { let mut n = if pre.is_empty() { c.clone() } else { format!("{c} after {pre}") }; if *ss && several_kinds(c, pre) { n += ", steady state"; } n }
        };
        // every member's measurements, with its input value
        let ms: Vec<(Option<f64>, &Measurement)> = u.members.iter().flat_map(|(g, dose)| groups[*g].1.iter().map(move |m| (*dose, *m))).collect();
        // the name the export gave it, when all its measurements carry the same one
        let ids: Vec<&str> = ms.iter().filter_map(|(_, m)| ds_of.get(&(*m as *const Measurement)).copied()).collect();
        if ids.len() == ms.len() && ids.windows(2).all(|w| w[0] == w[1]) && !ids.is_empty() { dname = dataset_name(ids[0]); }
        while dnames.contains(&dname) { dname += " (2)"; }
        dnames.push(dname.clone());
        // observables in order of appearance
        let mut obs: Vec<&str> = vec![];
        for (_, m) in &ms { if !obs.contains(&m.observable.as_str()) { obs.push(&m.observable); } }
        // each observable's column name: its observableName where no other observable here has the same one
        let reserved: Vec<&str> = u.input.iter().map(String::as_str).chain(["time", "scale"]).collect();
        let cname = |o: &str| -> String {
            match names.observables.get(o) {
                Some(n) if !reserved.contains(&n.as_str()) && obs.iter().filter(|p| names.observables.get(**p) == Some(n)).count() == 1 => n.clone(),
                _ => o.to_string(),
            }
        };
        // observables whose scale (its parameters) differs between measurements: a Group column names each
        // measurement's scale (the PEtab parameter), and the column gets one scale factor per group
        let par_key = |m: &Measurement| m.observable_parameters.iter().map(|v| match v { Value::Par(p) => p.clone(), Value::Num(x) => format!("{x}"), Value::Expr(e) => e.clone() }).collect::<Vec<_>>();
        let varying: Vec<&str> = obs.iter().copied().filter(|o| {
            let mut keys: Vec<Vec<String>> = ms.iter().filter(|(_, m)| m.observable == *o).map(|(_, m)| par_key(m)).collect();
            keys.sort();
            keys.dedup();
            keys.len() > 1 && ms.iter().filter(|(_, m)| m.observable == *o).all(|(_, m)| matches!(m.observable_parameters.first(), Some(Value::Par(_))))
        }).collect();
        let group_of = |m: &Measurement| -> String {
            if !varying.contains(&m.observable.as_str()) { return if varying.is_empty() { String::new() } else { "all".into() }; }
            match m.observable_parameters.first() { Some(Value::Par(p)) => p.clone(), _ => "all".into() }
        };
        // one row per (input value, group, time, replicate)
        type Row<'m> = (Option<f64>, f64, String, HashMap<&'m str, (f64, Option<f64>)>);
        let mut rows: Vec<Row> = vec![];
        for (dose, m) in &ms {
            let sd = match m.noise_parameters.first() { Some(Value::Num(x)) => Some(*x), _ => None };
            let g = group_of(m);
            let same = |r: &Row| r.0.map(f64::to_bits) == dose.map(f64::to_bits) && r.1.to_bits() == m.time.to_bits() && r.2 == g;
            match rows.iter_mut().find(|r| same(r) && !r.3.contains_key(m.observable.as_str())) {
                Some(r) => { r.3.insert(&m.observable, (m.value, sd)); }
                None => rows.push((*dose, m.time, g, HashMap::from([(m.observable.as_str(), (m.value, sd))]))),
            }
        }
        rows.sort_by(|a, b| a.0.unwrap_or(0.0).total_cmp(&b.0.unwrap_or(0.0)).then(a.2.cmp(&b.2)).then(a.1.total_cmp(&b.1)));
        let mk = |name: String, role: Role, values: Vec<Option<f64>>| Column {
            name, role, text: vec![], numeric: true, target: String::new(), use_error_column: true, noise: NoiseChoice::Auto, own_error: false, noise_expr: String::new(), scale_per_group: false, measure: Measure::Is,
            expr: String::new(), share_scale: false, log_data: false, log_natural: false, sets: String::new(), factor: 1.0, guessed: false, values,
        };
        let mut cols = vec![];
        if let Some(t) = input {
            let mut ic = mk(t.to_string(), Role::Input, rows.iter().map(|r| r.0).collect());
            ic.sets = t.to_string();
            cols.push(ic);
        }
        if !*ss && u.fixed_time.is_none() { cols.push(mk("time".into(), Role::Time, rows.iter().map(|r| Some(r.1)).collect())); }
        if !varying.is_empty() {
            let mut gc = mk("scale".into(), Role::Group, vec![None; rows.len()]);
            (gc.text, gc.numeric) = (rows.iter().map(|r| r.2.clone()).collect(), false);
            cols.push(gc);
        }
        let ms: Vec<&Measurement> = ms.iter().map(|x| x.1).collect();
        for o in &obs {
            let od = def.observables.iter().find(|x| x.id == *o).ok_or(format!("observable {o} is not in the observable table"))?;
            let first = ms.iter().find(|m| m.observable == *o).unwrap();
            let map = map_observable(o, &od.formula, &first.observable_parameters, &species, &mut notes);
            let cn = cname(o);
            let mut col = mk(cn.clone(), Role::Measured, rows.iter().map(|r| r.3.get(o).map(|v| v.0)).collect());
            // one scale factor per group: each group's PEtab parameters carried onto its own
            if varying.contains(o) && matches!(map.measure, Measure::Scaled | Measure::ScaledWithBackground) {
                col.scale_per_group = true;
                let mut seen: Vec<String> = vec![];
                for m in ms.iter().filter(|m| m.observable == *o) {
                    let g = group_of(m);
                    if seen.contains(&g) { continue; }
                    let (sid, bid) = scale_group_ids(&cn, &dname, &g);
                    if let Some(Value::Par(p)) = m.observable_parameters.first() { carry.push((sid, p.clone())); }
                    if let Some(Value::Par(p)) = m.observable_parameters.get(1) { carry.push((bid, p.clone())); }
                    seen.push(g);
                }
            }
            (col.measure, col.target, col.expr) = (map.measure, map.target.clone(), map.expr.clone());
            (col.log_data, col.log_natural) = (od.transform != Scale::Lin, od.transform == Scale::Log);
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
                let sd: Vec<Option<f64>> = rows.iter().map(|r| r.3.get(o).map(|v| v.1.or(constant).unwrap_or(f64::NAN)).filter(|x| x.is_finite())).collect();
                cols.push(col);
                cols.push(mk(format!("{cn}_sd"), Role::Error { of: cn.clone() }, sd));
                if let Some(p) = &map.scale_par { carry.push((scale_ids(&cn, &dname, false).0, p.clone())); }
                if let Some(p) = &map.bg_par { carry.push((scale_ids(&cn, &dname, false).1, p.clone())); }
                continue;
            } else if pdef.get(nf.as_str()).is_some_and(|p| p.estimate) || (nf == format!("noiseParameter1_{o}") && matches!(first_np, Some(Value::Par(_)))) {
                col.noise = NoiseChoice::Constant;
            } else {
                // any other formula: kept as an error formula, its placeholders filled in when every measurement of
                // the observable gives the same value
                let of_o: Vec<&&Measurement> = ms.iter().filter(|m| m.observable == *o).collect();
                let mut f = Some(od.noise_formula.clone());
                for k in (1..=of_o.first().map_or(0, |m| m.noise_parameters.len())).rev() {
                    let ph = format!("noiseParameter{k}_{o}");
                    let Some(text) = &f else { break };
                    if !text.contains(&ph) { continue; }
                    let vals: Vec<&Value> = of_o.iter().filter_map(|m| m.noise_parameters.get(k - 1)).collect();
                    let same = vals.len() == of_o.len() && vals.windows(2).all(|w| match (w[0], w[1]) {
                        (Value::Num(a), Value::Num(b)) => a.to_bits() == b.to_bits(), (Value::Par(a), Value::Par(b)) => a == b, _ => false });
                    f = match (same, vals.first()) {
                        (true, Some(Value::Num(x))) => Some(text.replace(&ph, &format!("({x})"))),
                        (true, Some(Value::Par(p))) => Some(text.replace(&ph, p)),
                        _ => None,
                    };
                }
                match f.filter(|f| !f.contains("noiseParameter")) {
                    Some(f) => {
                        for id in crate::data::formula_params(&f, &info.symbols()) { if pdef.contains_key(id.as_str()) { carry.push((id.clone(), id)); } }
                        (col.noise, col.noise_expr) = (NoiseChoice::Formula, f);
                    }
                    None => {
                        col.noise = NoiseChoice::Constant;
                        notes.push(format!("Observable {o}: its noise formula '{}' differs between measurements; it is replaced by an error estimated by the program.", od.noise_formula));
                    }
                }
            }
            if let Some(p) = &map.scale_par { carry.push((scale_ids(&cn, &dname, false).0, p.clone())); }
            if let Some(p) = &map.bg_par { carry.push((scale_ids(&cn, &dname, false).1, p.clone())); }
            if let Some(e) = err {
                let key = if col.measure == Measure::Expression { col.expr.clone() } else { col.target.clone() };
                err_ids.push((project.datasets.len(), col.name.clone(), key, e));
            }
            cols.push(col);
        }
        let readout = if *ss { ReadOut::SteadyState } else if let Some(t) = u.fixed_time { ReadOut::FixedTime(t) } else { ReadOut::EachTime };
        let mut d = Dataset { name: dname.clone(), source: format!("PEtab {name}"), columns: cols, enabled: true, conditions: vec![], group_settings: vec![], preeq_conditions: vec![], changes: vec![],
                              start: StartChoice::ModelInitial, readout, weight: 1.0 };
        // the conditions every member shares (an input's own value is in its column)
        let own = cond.get(c.as_str()).copied().unwrap_or(&empty);
        d.conditions = map_conds(own, c, &dname, None, input, &pdef, &cond_uses, &mut carry, &mut notes);
        // its experiment's periods: changes during each run
        if let Some(j) = own.iter().find(|x| x.0 == EXPERIMENT_PAR).and_then(|x| match x.1 { Value::Num(j) => Some(j as usize), _ => None }) {
            for (t, target, v) in periods.get(&j).map_or(&vec![], |v| v) {
                let set = match v {
                    Some(v) => {
                        let one = [(target.clone(), v.clone())];
                        let g = crate::compile::change_group(*t);
                        map_conds(&one, c, &dname, Some(&g), None, &pdef, &cond_uses, &mut carry, &mut notes).pop()
                    }
                    None => { notes.push(format!("{dname}: the change of {target} at time {t} is a formula, which the screens cannot hold; left out.")); None }
                };
                if let Some(set) = set { d.changes.push(crate::data::TimedChange { time: *t, set }); }
            }
        }
        if !pre.is_empty() {
            d.start = if u.baseline_preeq { StartChoice::AtRestBaseline } else if pre == c { StartChoice::AtRestOwn } else {
                // at rest under another condition: its values, as differences from the model
                let p_ov = cond.get(pre.as_str()).copied().unwrap_or(&empty);
                d.preeq_conditions = map_conds(p_ov, pre, &dname, Some(crate::compile::PREEQ_GROUP), None, &pdef, &cond_uses, &mut carry, &mut notes);
                StartChoice::AtRestOther
            };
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
