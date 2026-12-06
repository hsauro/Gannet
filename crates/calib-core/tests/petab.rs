//! M4: PEtab export and import. A project exported and imported again gives the same problem size and the same
//! fit; the tables are readable by the engine's own PEtab reader.

use calib_core::petab::{export, import};
use calib_core::{Effort, FitEvent, FitJob, Measure, ModelInfo, NoiseChoice, Project, ReadOut, compile, demo};
use std::time::{Duration, Instant};

fn fit(p: &Project) -> (calib_core::Compiled, calib_core::FitSummary) {
    let info = ModelInfo::from_antimony(&p.model).unwrap();
    let c = compile(p, &info).unwrap();
    let mut job = FitJob::spawn(c.problem.clone(), c.start_theta(), Effort::Thorough.config(4), || {});
    let t0 = Instant::now();
    loop {
        for e in job.poll() {
            match e { FitEvent::Finished(s) => return (c, s), FitEvent::Failed(m) => panic!("fit failed: {m}"), _ => {} }
        }
        assert!(t0.elapsed() < Duration::from_secs(300));
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn value(c: &calib_core::Compiled, s: &calib_core::FitSummary, id: &str) -> f64 {
    let k = c.free.iter().position(|f| f.id == id).unwrap_or_else(|| panic!("{id} not estimated"));
    c.free[k].unscale(s.theta[k])
}

fn round_trip(p: &Project, tag: &str) -> (Project, Vec<String>) {
    let info = ModelInfo::from_antimony(&p.model).unwrap();
    let c = compile(p, &info).unwrap();
    let dir = std::env::temp_dir().join(format!("calib_petab_{tag}_{}", std::process::id()));
    let names: Vec<String> = p.datasets.iter().map(|d| d.name.clone()).collect();
    export(&c, &names, &dir).unwrap();
    let back = import(&dir.join("problem.yaml")).unwrap_or_else(|e| panic!("import: {e}"));
    let _ = std::fs::remove_dir_all(&dir);
    (back.project, back.notes)
}

#[test]
fn time_course_round_trip() {
    let mut p = demo::example_project().unwrap();
    for q in &mut p.params { q.estimate = true; }
    let (q, notes) = round_trip(&p, "tc");
    assert!(notes.is_empty(), "{notes:?}");
    assert!(calib_core::model::is_sbml(&q.model));
    assert_eq!(q.datasets.len(), 1);
    let d = &q.datasets[0];
    assert_eq!(d.measured().map(|c| c.target.as_str()).collect::<Vec<_>>(), vec!["S1", "S2"]);
    assert!(d.measured().all(|c| c.noise == NoiseChoice::Constant));
    assert!(q.params.iter().filter(|x| x.id.starts_with('k')).all(|x| x.estimate));
    let (c1, s1) = fit(&p);
    let (c2, s2) = fit(&q);
    assert_eq!(c1.def.measurements.len(), c2.def.measurements.len());
    assert!((s1.nllh - s2.nllh).abs() < 1e-3, "{} vs {}", s1.nllh, s2.nllh);
    assert!((value(&c1, &s1, "k1") / value(&c2, &s2, "k1") - 1.0).abs() < 1e-3);
}

#[test]
fn dose_response_round_trip() {
    let mut p = demo::example_dose_response().unwrap();
    for q in &mut p.params { if ["kon", "Km", "koff"].contains(&q.id.as_str()) { q.estimate = true; } }
    let (q, notes) = round_trip(&p, "dr");
    // the doses (one PEtab condition each) come back as one data set with L as an Input column, read at steady
    // state after a baseline at L = 0, as they were made; errors from a column
    assert!(notes.is_empty(), "{notes:?}");
    assert_eq!(q.datasets.len(), 2);
    let dr = q.datasets.iter().find(|d| d.readout == ReadOut::SteadyState).expect("a steady-state data set");
    let l = dr.columns.iter().find(|c| c.role == calib_core::Role::Input).expect("an Input column");
    assert_eq!((l.sets.as_str(), l.values.iter().flatten().count()), ("L", 7));
    assert_eq!(dr.start, calib_core::StartChoice::AtRestBaseline);
    assert!(q.datasets.iter().flat_map(|d| d.measured()).any(|c| c.noise == NoiseChoice::FromColumn));
    // the names come back (datasetId, observableName): the data sets' (in identifier form) and the column's
    let mut names: Vec<&str> = q.datasets.iter().map(|d| d.name.as_str()).collect();
    names.sort();
    assert_eq!(names, vec!["Dose response", "Time course L 10"]);
    let mut cols: Vec<&str> = q.datasets.iter().flat_map(|d| d.measured().map(|c| c.name.as_str())).collect();
    cols.dedup();
    assert_eq!(cols, vec!["Rp"], "one measured quantity, named as before");
    assert_eq!(dr.columns.iter().find(|c| c.role == calib_core::Role::Error { of: "Rp".into() }).map(|c| c.name.as_str()), Some("Rp_sd"));
    let (c1, s1) = fit(&p);
    let (c2, s2) = fit(&q);
    assert_eq!(c1.def.measurements.len(), c2.def.measurements.len(), "notes: {notes:?}");
    assert!((s1.nllh - s2.nllh).abs() < 1e-2, "{} vs {} (notes: {notes:?})", s1.nllh, s2.nllh);
    for id in ["kon", "Km", "koff"] { assert!((value(&c1, &s1, id) / value(&c2, &s2, id) - 1.0).abs() < 0.02, "{id}"); }
}

#[test]
fn scale_factor_round_trip() {
    let mut p = demo::example_project().unwrap();
    for q in &mut p.params { q.estimate = true; }
    let d = &mut p.datasets[0];
    for v in d.columns[1].values.iter_mut().flatten() { *v *= 50.0; }
    d.columns[1].measure = Measure::Scaled;
    for v in d.columns[2].values.iter_mut().flatten() { *v += 3.0; }
    d.columns[2].measure = Measure::ScaledWithBackground;
    let info = ModelInfo::from_antimony(&p.model).unwrap();
    p.sync_params(&info);
    let (q, notes) = round_trip(&p, "sf");
    assert!(notes.is_empty(), "{notes:?}");
    let ms: Vec<Measure> = q.datasets[0].measured().map(|c| c.measure).collect();
    assert_eq!(ms, vec![Measure::Scaled, Measure::ScaledWithBackground]);
    let (c1, s1) = fit(&p);
    let (c2, s2) = fit(&q);
    assert!((s1.nllh - s2.nllh).abs() < 1e-2, "{} vs {}", s1.nllh, s2.nllh);
    let g2 = c2.free.iter().find(|f| f.label.contains("scale factor")).unwrap().id.clone();
    assert!((value(&c1, &s1, "scale__S1__Time_course") / value(&c2, &s2, &g2) - 1.0).abs() < 0.01);
}

#[test]
fn priors_pull_the_fit_and_survive_petab() {
    use calib_core::{PriorKind, PriorSetting};
    // the example's true k1 is 0.4: a tight prior at 0.3 pulls it down; the likelihood leaves the prior out
    let mut p = demo::example_project().unwrap();
    for q in &mut p.params { q.estimate = true; }
    let (c0, s0) = fit(&p);
    assert_eq!(s0.prior, 0.0);
    let k = p.params.iter().position(|q| q.id == "k1").unwrap();
    p.params[k].prior = Some(PriorSetting::new(PriorKind::Normal, 0.3, 0.005));
    let (c1, s1) = fit(&p);
    let (free, pulled) = (value(&c0, &s0, "k1"), value(&c1, &s1, "k1"));
    assert!(pulled < free - 0.03 && pulled > 0.29, "k1 {free} -> {pulled}");
    assert!(s1.prior != 0.0 && (s1.neg_log_lik() - (s1.nllh - s1.prior)).abs() < 1e-12);
    assert!(s1.neg_log_lik() > s0.neg_log_lik(), "the pulled fit matches the data less well");
    // a normal prior keeps the problem least squares: the quick (Fisher) verdicts still work
    assert!(c1.quick(&s1.theta).is_ok());
    // log-normal in plain words, and back
    let mut ln = PriorSetting::around(PriorKind::LogNormal, 0.4);
    let (m, f) = ln.median_factor();
    assert!((m - 0.4).abs() < 1e-12 && (f - 3.0).abs() < 1e-9);
    ln.set_median_factor(2.0, 10.0);
    assert!(ln.describe().contains("about 2, within a factor of 10"));
    // PEtab round trip keeps the prior
    let (q, notes) = round_trip(&p, "prior");
    assert!(notes.is_empty(), "{notes:?}");
    let back = q.params.iter().find(|x| x.id == "k1").unwrap().prior.expect("prior kept");
    assert_eq!(back.kind, PriorKind::Normal);
    assert!((back.a - 0.3).abs() < 1e-12 && (back.b - 0.005).abs() < 1e-12);
}

/// Free parameters of a compiled project whose id contains `part`.
fn free_with(p: &Project, part: &str) -> Vec<String> {
    let info = ModelInfo::from_antimony(&p.model).unwrap();
    let c = compile(p, &info).unwrap();
    c.free.iter().filter(|f| f.id.contains(part)).map(|f| f.id.clone()).collect()
}

#[test]
fn shared_unknowns_and_own_errors_survive_petab() {
    use calib_core::CondSetting;
    // two data sets of the time course; the starting amount of S1 unknown in both, and S2 set differently so
    // the two stay separate runs
    let mut p = demo::example_project().unwrap();
    let mut d2 = p.datasets[0].clone();
    d2.name = "Repeat".into();
    p.datasets.push(d2);
    for (k, d) in p.datasets.iter_mut().enumerate() {
        d.conditions.push(CondSetting::unknown("S1"));
        d.conditions.push(CondSetting::known("S2", 0.1 * k as f64));
    }
    let info = ModelInfo::from_antimony(&p.model).unwrap();
    p.sync_params(&info);
    for q in &mut p.params { q.estimate = true; }
    // own unknowns: one per data set
    assert_eq!(free_with(&p, "S1__").len(), 2);
    // shared: one, described as such
    for d in &mut p.datasets { d.conditions[0].shared = "A".into(); }
    p.sync_params(&info);
    for q in &mut p.params { q.estimate = true; }
    assert_eq!(free_with(&p, "S1__").len(), 1);
    assert!(p.params.iter().any(|q| q.shown() == "S1 unknown, shared (A)"));
    let (q, notes) = round_trip(&p, "shared");
    assert!(notes.is_empty(), "{notes:?}");
    // the two runs differ only in S2: they come back as one data set with S2 as an Input column
    assert_eq!(q.datasets.len(), 1);
    assert!(q.datasets[0].columns.iter().any(|c| c.role == calib_core::Role::Input && c.sets == "S2"));
    assert!(q.datasets[0].conditions.iter().any(|c| c.target == "S1" && c.unknown));
    assert_eq!(free_with(&q, "S1__").len(), 1, "the shared unknown stays one parameter");
    // errors: shared by default (one per quantity); one data set with its own adds one
    let sigmas = |p: &Project| free_with(p, "sigma_").len();
    assert_eq!(sigmas(&p), 2);
    let k = p.datasets[1].columns.iter().position(|c| c.name == "S1").unwrap();
    p.datasets[1].columns[k].own_error = true;
    assert_eq!(sigmas(&p), 3);
    let (q, notes) = round_trip(&p, "ownerr");
    assert!(notes.is_empty(), "{notes:?}");
    assert_eq!(q.datasets.iter().flat_map(|d| d.columns.iter()).filter(|c| c.own_error).count(), 1);
    assert_eq!(sigmas(&q), 3, "the separate error stays separate");
}

#[test]
fn dose_response_at_a_fixed_time_round_trip() {
    // read at t = 5 after the dose instead of at steady state: back as one data set, read at that time
    let mut p = demo::example_dose_response().unwrap();
    p.datasets[0].readout = ReadOut::FixedTime(5.0);
    for q in &mut p.params { if ["kon", "Km", "koff"].contains(&q.id.as_str()) { q.estimate = true; } }
    let (q, notes) = round_trip(&p, "drt");
    assert!(notes.is_empty(), "{notes:?}");
    let dr = q.datasets.iter().find(|d| d.columns.iter().any(|c| c.role == calib_core::Role::Input)).expect("a dose response");
    assert_eq!(dr.readout, ReadOut::FixedTime(5.0));
    assert!(dr.time_column().is_none());
    let (_, s1) = fit(&p);
    let (_, s2) = fit(&q);
    assert!((s1.nllh - s2.nllh).abs() < 1e-2, "{} vs {}", s1.nllh, s2.nllh);
}

#[test]
fn at_rest_under_other_conditions_round_trip() {
    use calib_core::{CondSetting, StartChoice};
    // the time course at L = 10, after coming to rest at L = 1 (pre-stimulated), instead of from the model's values
    let mut p = demo::example_dose_response().unwrap();
    for q in &mut p.params { if ["kon", "Km", "koff"].contains(&q.id.as_str()) { q.estimate = true; } }
    let k = p.datasets.iter().position(|d| d.name.starts_with("Time course")).unwrap();
    p.datasets[k].start = StartChoice::AtRestOther;
    p.datasets[k].preeq_conditions = vec![CondSetting::known("L", 1.0)];
    let info = ModelInfo::from_antimony(&p.model).unwrap();
    let c = compile(&p, &info).unwrap();
    let tc: Vec<_> = c.def.measurements.iter().filter(|m| m.time.is_finite()).collect();
    assert!(tc.iter().all(|m| !m.preeq_condition.is_empty() && m.preeq_condition != m.condition));
    // the run-up starts higher than from the model's initial values: the first point is above the model start
    let (q, notes) = round_trip(&p, "preeq");
    assert!(notes.is_empty(), "{notes:?}");
    let d = q.datasets.iter().find(|d| d.start == StartChoice::AtRestOther).expect("the run-up comes back");
    assert_eq!(d.preeq_conditions.iter().map(|c| (c.target.as_str(), c.value)).collect::<Vec<_>>(), vec![("L", 1.0)]);
    let (_, s1) = fit(&p);
    let (_, s2) = fit(&q);
    assert!((s1.nllh - s2.nllh).abs() < 1e-2, "{} vs {}", s1.nllh, s2.nllh);
    // an unknown in the run-up is a parameter of its own, not the run's
    p.datasets[k].preeq_conditions = vec![CondSetting::unknown("L")];
    p.datasets[k].conditions = vec![CondSetting::unknown("L")];
    p.sync_params(&info);
    let labels: Vec<&str> = p.params.iter().filter(|q| q.generated()).map(|q| q.shown()).collect();
    assert_eq!(labels.len(), 2, "{labels:?}");
    assert!(labels.iter().any(|l| l.contains("before the run")), "{labels:?}");
}

/// The time course example measured on two blots in one file: S1 at scale 2 on blot A, at scale 5 on blot B.
fn two_blots() -> Project {
    use calib_core::{Dataset, Role};
    let p0 = demo::example_project().unwrap();
    let d0 = &p0.datasets[0];
    let (t, s1) = (&d0.columns[0].values, &d0.columns[1].values);
    let mut csv = String::from("time,blot,S1\n");
    for (blot, f) in [("A", 2.0), ("B", 5.0)] {
        for r in 0..t.len() { if let (Some(x), Some(y)) = (t[r], s1[r]) { csv += &format!("{x},{blot},{}\n", y * f); } }
    }
    let mut d = Dataset::parse(&csv, "Blots", "test").unwrap();
    for c in &mut d.columns {
        match c.name.as_str() {
            "time" => c.role = Role::Time,
            "blot" => c.role = Role::Group,
            _ => { c.role = Role::Measured; c.target = "S1".into(); c.measure = Measure::Scaled; c.scale_per_group = true; }
        }
    }
    let mut p = p0.clone();
    p.datasets = vec![d];
    let info = ModelInfo::from_antimony(&p.model).unwrap();
    p.sync_params(&info);
    for q in &mut p.params { q.estimate = true; }
    p
}

#[test]
fn one_scale_factor_per_group() {
    let p = two_blots();
    let scales: Vec<&str> = p.params.iter().filter(|q| q.id.starts_with("scale__")).map(|q| q.shown()).collect();
    assert_eq!(scales, vec!["S1 scale factor, Blots (A)", "S1 scale factor, Blots (B)"]);
    let (c, s) = fit(&p);
    let sc = |g: &str| value(&c, &s, &format!("scale__S1__Blots__{g}"));
    assert!((sc("A") - 2.0).abs() < 0.2 && (sc("B") - 5.0).abs() < 0.5, "A {} B {}", sc("A"), sc("B"));
    // a PEtab round trip fits the same
    let (q, notes) = round_trip(&p, "blots");
    assert!(notes.is_empty(), "{notes:?}");
    let (_, s2) = fit(&q);
    assert!((s.nllh - s2.nllh).abs() < 1e-2, "{} vs {}", s.nllh, s2.nllh);
    // a PEtab problem with ONE observable whose scale differs per measurement: a Group column, one scale per group
    let info = ModelInfo::from_antimony(&p.model).unwrap();
    let mut def = compile(&p, &info).unwrap().def.clone();
    let ids: Vec<String> = def.observables.iter().map(|o| o.id.clone()).collect();
    assert_eq!(ids.len(), 2, "{ids:?}");
    for m in &mut def.measurements { if m.observable == ids[1] { m.observable = ids[0].clone(); } }
    def.observables.retain(|o| o.id == ids[0]);
    let back = calib_core::petab::import_def(&def, "blots").unwrap();
    assert!(back.notes.is_empty(), "{:?}", back.notes);
    let d = &back.project.datasets[0];
    assert!(d.group_column().is_some_and(|g| g.name == "scale"));
    assert!(d.measured().all(|c| c.scale_per_group));
    let mut q = back.project;
    for x in &mut q.params { if x.id == "k1" || x.id == "k2" { x.estimate = true; } }
    let (c3, s3) = fit(&q);
    assert_eq!(c3.free.iter().filter(|f| f.id.starts_with("scale__")).count(), 2);
    assert!((s.nllh - s3.nllh).abs() < 1e-2, "{} vs {}", s.nllh, s3.nllh);
}

#[test]
fn changes_during_a_run() {
    use calib_core::{CondSetting, TimedChange};
    let mut p = demo::example_dose_response().unwrap();
    for q in &mut p.params { if ["kon", "Km", "koff"].contains(&q.id.as_str()) { q.estimate = true; } }
    let k = p.datasets.iter().position(|d| d.name.starts_with("Time course")).unwrap();
    let info = ModelInfo::from_antimony(&p.model).unwrap();
    let last = |p: &Project| {
        let c = compile(p, &info).unwrap();
        let curves = c.curves(k, &c.start_theta()).unwrap();
        curves[0].2.last().unwrap()[1]
    };
    let before = last(&p);
    // a washout: L becomes 0 at t = 4
    p.datasets[k].changes = vec![TimedChange { time: 4.0, set: CondSetting::known("L", 0.0) }];
    assert!(calib_core::check(&p, &Ok(info.clone())).iter().all(|i| i.level != calib_core::Level::Error));
    let after = last(&p);
    assert!(after < 0.5 * before, "the response falls after the washout: {before} -> {after}");
    // the other data set (no changes) is unaffected
    let c = compile(&p, &info).unwrap();
    assert!(c.def.sbml.contains("__petab_experiment"));
    // PEtab round trip: the change comes back as a change (not as model events), and the same fit
    let (q, notes) = round_trip(&p, "changes");
    assert!(notes.is_empty(), "{notes:?}");
    assert!(!q.model.contains("__petab_period_"), "the period events leave the model");
    let back: Vec<_> = q.datasets.iter().flat_map(|d| d.changes.iter()).collect();
    assert_eq!(back.len(), 1);
    assert_eq!((back[0].time, back[0].set.target.as_str(), back[0].set.value, back[0].set.unknown), (4.0, "L", 0.0, false));
    assert!(q.datasets.iter().all(|d| d.conditions.iter().all(|c| c.target != "__petab_experiment")));
    let (_, s1) = fit(&p);
    let (_, s2) = fit(&q);
    assert!((s1.nllh - s2.nllh).abs() < 1e-2, "{} vs {} ({notes:?})", s1.nllh, s2.nllh);
    // an unknown value of a change is a parameter of its own
    p.datasets[k].changes[0].set = CondSetting::unknown("L");
    p.sync_params(&info);
    assert!(p.params.iter().any(|q| q.shown().contains("at time 4")), "{:?}", p.params.iter().map(|q| q.shown()).collect::<Vec<_>>());
    // ... and it comes back from PEtab as an unknown change
    for x in &mut p.params { if x.shown().contains("at time 4") { x.estimate = true; } }
    let (q, notes) = round_trip(&p, "changes_u");
    assert!(notes.is_empty(), "{notes:?}");
    let back: Vec<_> = q.datasets.iter().flat_map(|d| d.changes.iter()).collect();
    assert!(back.len() == 1 && back[0].set.unknown, "{back:?}");
    assert!(q.params.iter().any(|x| x.shown().contains("at time 4") && x.estimate));
}

#[test]
fn petab_v2_periods_import_as_changes() {
    // a genuine PEtab v2 problem: a decay whose k1 is raised to 2 at t = 5 (a second period of experiment e1)
    let dir = std::env::temp_dir().join(format!("calib_petab_v2_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let ant = "model decay\n compartment C = 1\n species S1 in C, S2 in C\n J1: S1 -> S2; k1*S1\n J2: S2 -> ; k2*S2\n S1 = 10; S2 = 0\n k1 = 0.5; k2 = 0.2\nend";
    std::fs::write(dir.join("model.xml"), calib_core::antimony_to_sbml(ant).unwrap()).unwrap();
    let mut meas = String::from("observableId\texperimentId\ttime\tmeasurement\tobservableParameters\tnoiseParameters\n");
    for (t, v) in [(0.0, 10.0), (1.0, 6.1), (2.0, 3.7), (4.0, 1.4), (6.0, 0.2), (8.0, 0.01)] { meas += &format!("obsA\te1\t{t}\t{v}\t\t\n"); }
    let files = [
        ("problem.yaml", "format_version: 2.0.0\nparameter_files: [parameters.tsv]\nmodel_files:\n  m:\n    location: model.xml\n    language: sbml\n\
            condition_files: [conditions.tsv]\nexperiment_files: [experiments.tsv]\nobservable_files: [observables.tsv]\nmeasurement_files: [measurements.tsv]\n".to_string()),
        ("parameters.tsv", "parameterId\tlowerBound\tupperBound\tnominalValue\testimate\nk1\t0.01\t10\t0.5\ttrue\nk2\t0.01\t10\t0.2\ttrue\n".to_string()),
        ("conditions.tsv", "conditionId\ttargetId\ttargetValue\nchg\tk1\t2\n".to_string()),
        ("experiments.tsv", "experimentId\ttime\tconditionId\ne1\t0\t\ne1\t5\tchg\n".to_string()),
        ("observables.tsv", "observableId\tobservableFormula\tnoiseFormula\tnoiseDistribution\nobsA\tS1\t0.2\tnormal\n".to_string()),
        ("measurements.tsv", meas),
    ];
    for (f, s) in &files { std::fs::write(dir.join(f), s).unwrap(); }
    let engine_def = roadrunner_nitro::fit::petab::load(&dir.join("problem.yaml")).unwrap();
    let back = import(&dir.join("problem.yaml")).unwrap_or_else(|e| panic!("import: {e}"));
    let _ = std::fs::remove_dir_all(&dir);
    assert!(back.notes.is_empty(), "{:?}", back.notes);
    let q = back.project;
    assert!(!q.model.contains("__petab_period_"));
    let ch: Vec<_> = q.datasets.iter().flat_map(|d| d.changes.iter()).collect();
    assert_eq!(ch.len(), 1, "{ch:?}");
    assert_eq!((ch[0].time, ch[0].set.target.as_str(), ch[0].set.value), (5.0, "k1", 2.0));
    // the same objective as the engine's own reading of the problem, at the same values
    let info = ModelInfo::from_antimony(&q.model).unwrap();
    let c = compile(&q, &info).unwrap();
    let p0 = roadrunner_nitro::fit::Problem::new(engine_def).unwrap();
    let (e0, e1) = (p0.evaluate(&p0.nominal(), false, false).unwrap(), c.problem.evaluate(&c.start_theta(), false, false).unwrap());
    assert!((e0.nllh - e1.nllh).abs() < 1e-6 * (1.0 + e0.nllh.abs()), "{} vs {}", e0.nllh, e1.nllh);
}

#[test]
fn natural_log_data_with_errors_in_log_units() {
    use calib_core::{Dataset, Role};
    // the time course's S1 compared on the natural log, with an error column of SDs in ln units
    let p0 = demo::example_project().unwrap();
    let d0 = &p0.datasets[0];
    let mut csv = String::from("time,S1,S1_sd\n");
    for r in 0..d0.n_rows() {
        if let (Some(t), Some(y)) = (d0.columns[0].values[r], d0.columns[1].values[r]) { if y > 0.0 { csv += &format!("{t},{y},0.1\n"); } }
    }
    let mut d = Dataset::parse(&csv, "Log data", "test").unwrap();
    for c in &mut d.columns {
        match c.name.as_str() {
            "time" => c.role = Role::Time,
            "S1" => { c.role = Role::Measured; c.target = "S1".into(); c.log_data = true; c.log_natural = true; c.noise = NoiseChoice::FromColumn; }
            _ => c.role = Role::Error { of: "S1".into() },
        }
    }
    let mut p = p0.clone();
    p.datasets = vec![d];
    let info = ModelInfo::from_antimony(&p.model).unwrap();
    p.sync_params(&info);
    for q in &mut p.params { q.estimate = true; }
    let c = compile(&p, &info).unwrap();
    assert!(c.def.observables.iter().all(|o| o.transform == roadrunner_nitro::fit::Scale::Log));
    assert!(c.def.measurements.iter().all(|m| matches!(m.noise_parameters.first(), Some(roadrunner_nitro::fit::Value::Num(x)) if *x == 0.1)));
    let (q, notes) = round_trip(&p, "ln");
    assert!(notes.is_empty(), "{notes:?}");
    let col = q.datasets[0].measured().next().unwrap();
    assert!(col.log_data && col.log_natural && col.noise == NoiseChoice::FromColumn);
    let (_, s1) = fit(&p);
    let (_, s2) = fit(&q);
    assert!((s1.nllh - s2.nllh).abs() < 1e-2, "{} vs {}", s1.nllh, s2.nllh);
}

#[test]
fn error_formulas() {
    let mut p = demo::example_project().unwrap();
    let k = p.datasets[0].columns.iter().position(|c| c.name == "S1").unwrap();
    (p.datasets[0].columns[k].noise, p.datasets[0].columns[k].noise_expr) = (NoiseChoice::Formula, "sa + sb * S1".into());
    let info = ModelInfo::from_antimony(&p.model).unwrap();
    p.sync_params(&info);
    for q in &mut p.params { q.estimate = true; }
    let names: Vec<&str> = p.params.iter().filter(|q| q.generated()).map(|q| q.shown()).collect();
    assert_eq!(names, vec!["error parameter sa", "error parameter sb"]);
    let (c, s) = fit(&p);
    assert!(c.free.iter().any(|f| f.id == "sa") && s.nllh.is_finite());
    // PEtab round trip: still a formula, the same fit
    let (q, notes) = round_trip(&p, "nf");
    assert!(notes.is_empty(), "{notes:?} {:?}", q.datasets[0].measured().map(|c| (c.name.clone(), c.noise, c.noise_expr.clone())).collect::<Vec<_>>());
    let col = q.datasets[0].measured().find(|c| c.target == "S1").unwrap();
    assert_eq!((col.noise, col.noise_expr.as_str()), (NoiseChoice::Formula, "sa + sb * S1"));
    let (_, s2) = fit(&q);
    assert!((s.nllh - s2.nllh).abs() < 1e-2, "{} vs {}", s.nllh, s2.nllh);
    // a PEtab formula with a placeholder that every measurement fills alike: the value goes into the formula
    let mut def = c.def.clone();
    let o = def.observables.iter().find(|x| x.formula == "S2").map(|x| x.id.clone()).unwrap();
    for ob in def.observables.iter_mut().filter(|x| x.id == o) { ob.noise_formula = format!("noiseParameter1_{o} + 0.1 * S1"); }
    for m in def.measurements.iter_mut().filter(|m| m.observable == o) { m.noise_parameters = vec![roadrunner_nitro::fit::Value::Num(0.25)]; }
    let back = calib_core::petab::import_def(&def, "nf2").unwrap();
    // (the error parameter S2 had before is now unused, which import notes; no formula is replaced)
    assert!(!back.notes.iter().any(|n| n.contains("noise formula")), "{:?}", back.notes);
    let col = back.project.datasets[0].measured().find(|c| c.name == o).unwrap();
    assert_eq!((col.noise, col.noise_expr.as_str()), (NoiseChoice::Formula, "(0.25) + 0.1 * S1"));
}

#[test]
fn petab_v2_prior_kinds_are_kept() {
    // a genuine PEtab v2 problem with a Cauchy prior on k1 (truncated to its bounds, as v2 does)
    let dir = std::env::temp_dir().join(format!("calib_petab_v2p_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let ant = "model decay\n compartment C = 1\n species S1 in C\n J1: S1 -> ; k1*S1\n S1 = 10\n k1 = 0.5\nend";
    std::fs::write(dir.join("model.xml"), calib_core::antimony_to_sbml(ant).unwrap()).unwrap();
    let mut meas = String::from("observableId\texperimentId\ttime\tmeasurement\n");
    for (t, v) in [(0.0, 10.0), (1.0, 6.1), (2.0, 3.6), (4.0, 1.4)] { meas += &format!("obsA\te1\t{t}\t{v}\n"); }
    let files = [
        ("problem.yaml", "format_version: 2.0.0\nparameter_files: [parameters.tsv]\nmodel_files:\n  m:\n    location: model.xml\n    language: sbml\n\
            condition_files: [conditions.tsv]\nexperiment_files: [experiments.tsv]\nobservable_files: [observables.tsv]\nmeasurement_files: [measurements.tsv]\n".to_string()),
        ("parameters.tsv", "parameterId\tlowerBound\tupperBound\tnominalValue\testimate\tpriorDistribution\tpriorParameters\nk1\t0.01\t10\t0.5\ttrue\tcauchy\t0.5;0.2\n".to_string()),
        ("conditions.tsv", "conditionId\ttargetId\ttargetValue\n".to_string()),
        ("experiments.tsv", "experimentId\ttime\tconditionId\ne1\t0\t\n".to_string()),
        ("observables.tsv", "observableId\tobservableFormula\tnoiseFormula\tnoiseDistribution\nobsA\tS1\t0.2\tnormal\n".to_string()),
        ("measurements.tsv", meas),
    ];
    for (f, s) in &files { std::fs::write(dir.join(f), s).unwrap(); }
    let engine_def = roadrunner_nitro::fit::petab::load(&dir.join("problem.yaml")).unwrap();
    let back = import(&dir.join("problem.yaml")).unwrap_or_else(|e| panic!("import: {e}"));
    let _ = std::fs::remove_dir_all(&dir);
    assert!(back.notes.is_empty(), "{:?}", back.notes);
    let q = back.project;
    let pr = q.params.iter().find(|x| x.id == "k1").unwrap().prior.expect("the prior is kept");
    assert_eq!(pr.kind, calib_core::PriorKind::Cauchy);
    assert!(pr.ln_z < 0.0, "truncated to the bounds: {}", pr.ln_z);
    let info = ModelInfo::from_antimony(&q.model).unwrap();
    let c = compile(&q, &info).unwrap();
    let p0 = roadrunner_nitro::fit::Problem::new(engine_def).unwrap();
    let (e0, e1) = (p0.evaluate(&p0.nominal(), false, false).unwrap(), c.problem.evaluate(&c.start_theta(), false, false).unwrap());
    assert!((e0.nllh - e1.nllh).abs() < 1e-9 * (1.0 + e0.nllh.abs()), "{} vs {}", e0.nllh, e1.nllh);
    // PEtab v1 has no name for it: the export leaves it out and says so
    let dir2 = std::env::temp_dir().join(format!("calib_petab_v2p_out_{}", std::process::id()));
    let notes = calib_core::petab::export(&c, &[], &dir2).unwrap();
    let _ = std::fs::remove_dir_all(&dir2);
    assert!(notes.iter().any(|n| n.contains("cauchy")), "{notes:?}");
}
