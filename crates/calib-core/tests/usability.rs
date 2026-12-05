//! The M5 usability tasks (docs/usability), set up as a participant should set them up, fitted without a UI.
//! Each test checks that the task can be done and recovers the values the data were simulated from.
//! Run with --nocapture to see the values the facilitator notes quote. Skipped when the task files are absent.

use calib_core::{CondSetting, Dataset, Effort, FitEvent, FitJob, GroupSetting, Level, Measure, ModelInfo, Project, ReadOut, Role, StartChoice, TimedChange, check, compile};
use std::path::PathBuf;
use std::time::{Duration, Instant};

fn dir() -> Option<PathBuf> {
    let d = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../docs/usability");
    d.join("data").is_dir().then_some(d)
}

fn project(model: &str, files: &[&str]) -> Option<(Project, ModelInfo)> {
    let d = dir()?;
    let mut p = Project::new();
    p.model = std::fs::read_to_string(d.join("models").join(model)).unwrap();
    let info = ModelInfo::from_antimony(&p.model).unwrap();
    for f in files {
        let text = std::fs::read_to_string(d.join("data").join(f)).unwrap();
        let mut ds = Dataset::parse(&text, f.trim_end_matches(".csv"), f).unwrap();
        ds.guess_roles(&info.species_ids(), &info.param_ids());
        p.datasets.push(ds);
    }
    p.sync_params(&info);
    Some((p, info))
}

fn tick(p: &mut Project, ids: &[&str]) { for q in &mut p.params { if ids.contains(&q.id.as_str()) { q.estimate = true; } } }

/// Fits (5 starts) and returns each free parameter's label, value and verdict.
fn fit(task: &str, p: &mut Project, info: &ModelInfo) -> Vec<(String, f64, String)> {
    p.sync_params(info);
    let issues = check(p, &Ok(info.clone()));
    assert!(issues.iter().all(|i| i.level < Level::Error), "{task}: {issues:?}");
    let c = compile(p, info).unwrap_or_else(|e| panic!("{task}: {e}"));
    let mut job = FitJob::spawn(c.problem.clone(), c.start_theta(), Effort::Thorough.config(5), || {});
    let t0 = Instant::now();
    let s = 'outer: loop {
        for e in job.poll() {
            match e { FitEvent::Finished(s) => break 'outer s, FitEvent::Failed(m) => panic!("{task}: fit failed: {m}"), _ => {} }
        }
        assert!(t0.elapsed() < Duration::from_secs(300), "{task}: fit did not finish");
        std::thread::sleep(Duration::from_millis(20));
    };
    let verdicts = c.verdicts(&s.theta).unwrap_or_default();
    let out: Vec<_> = c.free.iter().enumerate().map(|(k, f)| {
        let v = verdicts.get(k).cloned().flatten().map_or("-".to_string(), |v| v.kind.label().to_string());
        (f.label.clone(), f.unscale(s.theta[k]), v)
    }).collect();
    println!("\n{task}: -log L {:.3}", s.neg_log_lik());
    for (l, v, w) in &out { println!("  {l:50} {v:12.5}  {w}"); }
    for i in &issues { println!("  note: {}", i.text); }
    out
}

fn val(out: &[(String, f64, String)], label: &str) -> f64 { out.iter().find(|x| x.0 == label).unwrap_or_else(|| panic!("no {label} in {out:?}")).1 }
fn near(out: &[(String, f64, String)], label: &str, truth: f64, tol: f64) {
    let v = val(out, label);
    assert!((v / truth - 1.0).abs() < tol, "{label} = {v}, simulated with {truth}");
}

#[test]
fn task1_time_course() {
    let Some((mut p, info)) = project("two_step.ant", &["task1_decay.csv"]) else { return };
    tick(&mut p, &["k1", "k2"]);
    let out = fit("task 1", &mut p, &info);
    near(&out, "k1", 0.4, 0.1);
    near(&out, "k2", 0.25, 0.1);
}

#[test]
fn task2_dose_response_and_time_course() {
    let Some((mut p, info)) = project("receptor.ant", &["task2_dose_response.csv", "task2_time_course_L10.csv"]) else { return };
    assert_eq!(p.datasets[0].inputs().next().map(|c| c.sets.as_str()), Some("L"), "L is guessed as an Input");
    assert_eq!(p.datasets[0].readout, ReadOut::SteadyState);
    p.datasets[1].conditions.push(CondSetting::known("L", 10.0));
    tick(&mut p, &["kon", "Km", "koff"]);
    let out = fit("task 2", &mut p, &info);
    near(&out, "kon", 2.0, 0.25);
    near(&out, "Km", 5.0, 0.4);
    near(&out, "koff", 0.5, 0.25);
}

#[test]
fn task3_cell_lines() {
    let Some((mut p, info)) = project("receptor_measured.ant", &["task3_cell_lines.csv"]) else { return };
    assert_eq!(p.datasets[0].group_values(), vec!["wt".to_string(), "ko".to_string()]);
    p.datasets[0].group_settings.push(GroupSetting { value: "ko".into(), conditions: vec![CondSetting::unknown("kon")] });
    p.sync_params(&info);
    let s = calib_core::suggest_pick(&p, &info).unwrap();
    println!("task 3 suggest: {s:?}");
    tick(&mut p, &["kon"]);
    let out = fit("task 3", &mut p, &info);
    near(&out, "kon", 2.0, 0.2);
    let ko = out.iter().find(|x| x.0.contains("(ko)")).expect("the knockout's kon").1;
    assert!((ko / 0.8 - 1.0).abs() < 0.3, "ko kon = {ko}, simulated with 0.8");
}

#[test]
fn task4_two_labs() {
    let Some((mut p, info)) = project("receptor_measured.ant", &["task4_lab_A.csv", "task4_lab_B.csv"]) else { return };
    for d in &mut p.datasets { d.conditions.push(CondSetting::known("L", 10.0)); }
    for c in p.datasets[1].columns.iter_mut().filter(|c| c.role == Role::Measured) { c.own_error = true; }
    tick(&mut p, &["kon", "koff"]);
    let out = fit("task 4", &mut p, &info);
    near(&out, "kon", 2.0, 0.2);
    let errs: Vec<f64> = out.iter().filter(|x| x.0.to_lowercase().contains("error")).map(|x| x.1).collect();
    assert_eq!(errs.len(), 2, "one error per lab: {out:?}");
    assert!(errs.iter().any(|&e| e > 0.05) && errs.iter().any(|&e| e < 0.04), "lab B is noisier: {errs:?}");
}

#[test]
fn task5_blots() {
    let Some((mut p, info)) = project("receptor_measured.ant", &["task5_blots.csv"]) else { return };
    let d = &mut p.datasets[0];
    assert!(d.group_column().is_some(), "blot is guessed as a Group");
    d.conditions.push(CondSetting::known("L", 10.0));
    for c in d.columns.iter_mut().filter(|c| c.name == "band") { (c.role, c.target, c.measure, c.scale_per_group) = (Role::Measured, "Rp".into(), Measure::Scaled, true); }
    p.sync_params(&info);
    let s = calib_core::suggest_pick(&p, &info).unwrap();
    println!("task 5 suggest: {s:?}");
    assert!(s.picked.iter().any(|x| x.0 == "kon"), "Suggest ticks kon beside the scale factors: {s:?}");
    tick(&mut p, &["kon"]);
    let out = fit("task 5", &mut p, &info);
    near(&out, "kon", 2.0, 0.3);
    let scales: Vec<f64> = out.iter().filter(|x| x.0.contains("scale")).map(|x| x.1).collect();
    assert_eq!(scales.len(), 2, "{out:?}");
    assert!((scales[1] / scales[0] / (1400.0 / 850.0) - 1.0).abs() < 0.2, "{scales:?}");
}

#[test]
fn task6_washout() {
    let Some((mut p, info)) = project("receptor_measured.ant", &["task6_washout.csv"]) else { return };
    let d = &mut p.datasets[0];
    d.conditions.push(CondSetting::known("L", 10.0));
    d.changes.push(TimedChange { time: 6.0, set: CondSetting::known("L", 0.0) });
    tick(&mut p, &["kon", "koff"]);
    let out = fit("task 6", &mut p, &info);
    near(&out, "kon", 2.0, 0.2);
    near(&out, "koff", 0.5, 0.15);
}

#[test]
fn task7_preincubated() {
    let Some((mut p, info)) = project("receptor_measured.ant", &["task7_preincubated.csv"]) else { return };
    let d = &mut p.datasets[0];
    d.conditions.push(CondSetting::known("L", 20.0));
    d.start = StartChoice::AtRestOther;
    d.preeq_conditions.push(CondSetting::known("L", 0.5));
    tick(&mut p, &["kon", "koff"]);
    let out = fit("task 7", &mut p, &info);
    near(&out, "kon", 2.0, 0.2);
    near(&out, "koff", 0.5, 0.25);
}

#[test]
fn task8_high_doses() {
    let Some((mut p, info)) = project("receptor_measured.ant", &["task8_high_doses.csv"]) else { return };
    tick(&mut p, &["kon", "Km"]);
    let out = fit("task 8", &mut p, &info);
    near(&out, "kon", 2.0, 0.2);
    let km = out.iter().find(|x| x.0 == "Km").unwrap();
    assert_ne!(km.2, "well determined", "Km cannot be told from high doses alone: {out:?}");
}
