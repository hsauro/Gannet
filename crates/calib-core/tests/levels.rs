//! M2, levels 1 to 3 without a UI, on the receptor example: a dose response read at steady state (Input column,
//! errors from a column, runs start at rest) and a time course with the condition L = 10.

use calib_core::{CondSetting, Effort, FitEvent, FitJob, Level, ModelInfo, NoiseChoice, Project, ReadOut, StartChoice, check, compile, condition_summaries, demo, suggest};
use std::time::{Duration, Instant};

fn finish(job: &mut FitJob) -> calib_core::FitSummary {
    let t0 = Instant::now();
    loop {
        for e in job.poll() {
            match e { FitEvent::Finished(s) => return s, FitEvent::Failed(m) => panic!("fit failed: {m}"), _ => {} }
        }
        assert!(t0.elapsed() < Duration::from_secs(300), "fit did not finish");
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn tick_suggested(p: &mut Project, info: &ModelInfo) -> Vec<String> {
    let s = suggest(p, info).expect("suggest");
    let max = s[0].1;
    let picked: Vec<String> = s.iter().filter(|x| x.1 >= 1.0 && x.1 >= 0.01 * max).map(|x| x.0.clone()).collect();
    for q in &mut p.params { if picked.contains(&q.id) { q.estimate = true; } }
    picked
}

#[test]
fn dose_response_and_time_course_fit_together() {
    let mut p = demo::example_dose_response().unwrap();
    let d = &p.datasets[0];
    assert_eq!((d.start, d.readout), (StartChoice::AtRestBaseline, ReadOut::SteadyState));
    assert_eq!(d.inputs().next().unwrap().sets, "L");
    assert_eq!(condition_summaries(&p), vec!["varies L".to_string(), "L 10".to_string()]);
    let info = ModelInfo::from_antimony(&p.model);
    let issues = check(&p, &info);
    assert!(issues.iter().all(|i| i.level < Level::Error), "{issues:?}");
    let info = info.unwrap();
    let mut picked = tick_suggested(&mut p, &info);
    picked.sort();
    assert_eq!(picked, vec!["Km", "koff", "kon"], "L is an input, never suggested");

    let c = compile(&p, &info).expect("compile");
    // 7 doses + the baseline (L = 0) + the time course (L = 10, shared with the dose 10 run)
    assert_eq!(c.def.conditions.len(), 8, "{:?}", c.def.conditions);
    assert_eq!(c.def.measurements.iter().filter(|m| m.time.is_infinite()).count(), 7);
    assert!(c.def.measurements.iter().filter(|m| m.time.is_infinite()).all(|m| !m.preeq_condition.is_empty()));
    assert_eq!(c.axis(0).label, "L");
    assert!(c.axis(0).log);

    let mut job = FitJob::spawn(c.problem.clone(), c.start_theta(), Effort::Quick.config(3), || {});
    let s = finish(&mut job);
    let val = |id: &str| { let k = c.free.iter().position(|f| f.id == id).unwrap(); c.free[k].unscale(s.theta[k]) };
    for (id, truth, tol) in [("kon", 2.0, 0.25), ("Km", 5.0, 0.4), ("koff", 0.5, 0.25)] {
        assert!((val(id) / truth - 1.0).abs() < tol, "{id} = {} (true {truth})", val(id));
    }
    let share = c.error_share(&s.theta).unwrap();
    assert_eq!(share.len(), 2);
    assert!((share.iter().map(|x| x.1).sum::<f64>() - 100.0).abs() < 1e-6);
    let curves = c.curves(0, &s.theta).unwrap();
    assert_eq!(curves.len(), 1);
    assert_eq!(curves[0].2.len(), 80);
    // the dose curve rises with L
    assert!(curves[0].2.last().unwrap()[1] > curves[0].2[0][1] + 0.3);
}

#[test]
fn unknown_condition_is_estimated() {
    // the time course's ligand level treated as unknown: a parameter appears and is fitted back near 10
    let mut p = demo::example_dose_response().unwrap();
    p.datasets[1].conditions[0] = CondSetting::unknown("L");
    let info = ModelInfo::from_antimony(&p.model).unwrap();
    p.sync_params(&info);
    let u = p.params.iter().find(|q| q.generated()).expect("a generated parameter");
    assert_eq!(u.shown(), "L in Time course, L = 10, unknown");
    assert!(u.estimate);
    let uid = u.id.clone();
    for q in &mut p.params { if ["kon", "Km", "koff"].contains(&q.id.as_str()) { q.estimate = true; } }
    let c = compile(&p, &info).unwrap();
    assert!(c.free.iter().any(|f| f.id == uid));
    let mut job = FitJob::spawn(c.problem.clone(), c.start_theta(), Effort::Thorough.config(5), || {});
    let s = finish(&mut job);
    let k = c.free.iter().position(|f| f.id == uid).unwrap();
    let l = c.free[k].unscale(s.theta[k]);
    assert!(l > 4.0 && l < 25.0, "L estimated as {l}");
    // the unknown disappears with the condition
    p.datasets[1].conditions.clear();
    p.sync_params(&info);
    assert!(!p.params.iter().any(|q| q.generated()));
}

#[test]
fn error_choices_compile() {
    let mut p = demo::example_project().unwrap();
    for q in &mut p.params { q.estimate = true; }
    let info = ModelInfo::from_antimony(&p.model).unwrap();
    for n in NoiseChoice::ALL {
        for c in &mut p.datasets[0].columns { (c.noise, c.noise_expr) = (n, "0.1 + 0.05 * S1".into()); }
        p.sync_params(&info);
        let c = compile(&p, &info).unwrap_or_else(|e| panic!("{n:?}: {e}"));
        assert!(c.problem.evaluate(&c.start_theta(), false, false).is_ok(), "{n:?} does not evaluate");
    }
}

#[test]
fn identical_conditions_are_shared_across_data_sets() {
    let mut p = demo::example_project().unwrap();
    let mut second = p.datasets[0].clone();
    second.name = "Repeat".into();
    p.datasets.push(second);
    let info = ModelInfo::from_antimony(&p.model).unwrap();
    for q in &mut p.params { q.estimate = true; }
    let c = compile(&p, &info).unwrap();
    assert_eq!(c.def.conditions.len(), 1, "two runs under the same conditions share one simulation");
    assert_eq!(condition_summaries(&p), vec!["same as the model".to_string(), "same as the model".to_string()]);
}

#[test]
fn time_course_at_several_doses_starts_at_rest() {
    let mut p = demo::example_dose_response().unwrap();
    let csv = "time,L,Rp\n0,1,0\n2,1,0.2\n4,1,0.3\n0,10,0\n2,10,0.5\n4,10,0.6\n";
    let info = ModelInfo::from_antimony(&p.model).unwrap();
    let mut d = calib_core::Dataset::parse(csv, "Doses", "t").unwrap();
    d.guess_roles(&info.species_ids(), &info.param_ids());
    assert_eq!((d.start, d.readout), (StartChoice::AtRestBaseline, ReadOut::EachTime));
    p.datasets = vec![d];
    for q in &mut p.params { if ["kon", "koff"].contains(&q.id.as_str()) { q.estimate = true; } }
    let c = compile(&p, &info).unwrap();
    assert_eq!(c.series.len(), 2, "one series per dose");
    assert!(c.def.measurements.iter().all(|m| !m.preeq_condition.is_empty()));
    assert_eq!(c.curves(0, &c.start_theta()).unwrap().len(), 2);
}

#[test]
fn groups_split_runs_and_curves() {
    // a dose response measured in two cell lines; the knockout has a lower kon
    let mut p = demo::example_dose_response().unwrap();
    let csv = "L,line,Rp\n0.1,wt,0.08\n1,wt,0.4\n10,wt,0.75\n100,wt,0.8\n0.1,ko,0.02\n1,ko,0.15\n10,ko,0.45\n100,ko,0.5\n";
    let info = ModelInfo::from_antimony(&p.model).unwrap();
    let mut d = calib_core::Dataset::parse(csv, "Lines", "t").unwrap();
    d.guess_roles(&info.species_ids(), &info.param_ids());
    assert_eq!(d.group_values(), vec!["wt".to_string(), "ko".to_string()]);
    d.group_settings.push(calib_core::GroupSetting { value: "ko".into(), conditions: vec![CondSetting::unknown("kon")] });
    p.datasets = vec![d];
    p.sync_params(&info);
    assert!(p.params.iter().any(|q| q.shown() == "kon in Lines (ko), unknown"));
    for q in &mut p.params { if ["kon", "Km", "koff"].contains(&q.id.as_str()) { q.estimate = true; } }
    let issues = check(&p, &Ok(info.clone()));
    assert!(issues.iter().all(|i| i.level < Level::Error), "{issues:?}");
    let c = compile(&p, &info).unwrap();
    assert_eq!(c.series.len(), 8, "4 doses x 2 lines");
    assert_eq!(c.series.iter().filter(|s| s.group == "ko").count(), 4);
    let curves = c.curves(0, &c.start_theta()).unwrap();
    assert_eq!(curves.iter().map(|x| x.1.as_str()).collect::<Vec<_>>(), vec!["wt", "ko"]);
    // the knockout runs use the estimated kon, the wild type the model's
    let ko_conds: Vec<_> = c.def.conditions.iter().filter(|(_, ov)| ov.iter().any(|(t, _)| t == "kon")).collect();
    assert!(!ko_conds.is_empty());
}
