//! M1, level 0 end to end without a UI: the example project has no blocking issue; Suggest proposes k1 and k2;
//! a Quick fit recovers k1 = 0.4, k2 = 0.25 (noise estimated by the program); both are well determined; the
//! project survives a save and open. Also: Stop ends a run.

use calib_core::{Effort, FitEvent, FitJob, Level, ModelInfo, Project, VerdictKind, check, compile, demo, suggest};
use std::time::{Duration, Instant};

fn wait(job: &mut FitJob, limit: Duration) -> Vec<FitEvent> {
    let t0 = Instant::now();
    let mut all = vec![];
    while job.is_running() {
        all.extend(job.poll());
        assert!(t0.elapsed() < limit, "fit did not finish in {limit:?}");
        std::thread::sleep(Duration::from_millis(20));
    }
    all
}

fn tick(p: &mut Project, ids: &[&str]) {
    for s in &mut p.params { if ids.contains(&s.id.as_str()) { s.estimate = true; } }
}

#[test]
fn example_fits_end_to_end() {
    let mut p = demo::example_project().expect("example");
    let info = ModelInfo::from_antimony(&p.model);
    let issues = check(&p, &info);
    assert!(issues.iter().all(|i| i.level < Level::Error), "{issues:?}");
    let info = info.unwrap();

    let s = suggest(&p, &info).expect("suggest");
    assert_eq!(s.len(), 2);
    assert!(s.iter().all(|(_, score)| *score > 1.0), "{s:?}");
    tick(&mut p, &["k1", "k2"]);

    let c = compile(&p, &info).expect("compile");
    assert_eq!(c.def.measurements.len(), 26);
    assert_eq!(c.free.len(), 4, "k1, k2 and one noise level per measured quantity");
    assert!(c.scale_warnings(&c.start_theta(), &["Time course".into()]).is_empty());

    let mut job = FitJob::spawn(c.problem.clone(), c.start_theta(), Effort::Quick.config(1), || {});
    let ev = wait(&mut job, Duration::from_secs(120));
    let s = ev.iter().find_map(|e| if let FitEvent::Finished(s) = e { Some(s.clone()) } else { None }).expect("finished");
    let val = |id: &str| { let k = c.free.iter().position(|f| f.id == id).unwrap(); c.free[k].unscale(s.theta[k]) };
    assert!((val("k1") / 0.4 - 1.0).abs() < 0.1, "k1 = {}", val("k1"));
    assert!((val("k2") / 0.25 - 1.0).abs() < 0.1, "k2 = {}", val("k2"));
    assert!((val("sigma_S1") / 0.2 - 1.0).abs() < 0.6, "sigma_S1 = {}", val("sigma_S1"));

    let v = c.verdicts(&s.theta).expect("verdicts");
    for id in ["k1", "k2"] {
        let k = c.free.iter().position(|f| f.id == id).unwrap();
        let vk = v[k].expect("a verdict");
        assert_eq!(vk.kind, VerdictKind::Well, "{id}: {vk:?}");
        assert!(vk.lower < val(id) && val(id) < vk.upper);
    }
    assert_eq!(c.curves(0, &s.theta).unwrap().len(), 2);
    assert_eq!(c.residuals(&s.theta).unwrap().iter().map(Vec::len).sum::<usize>(), 26);

    let back = Project::from_json(&p.to_json().unwrap()).unwrap();
    assert_eq!(back.params, p.params);
    assert_eq!(back.datasets[0].columns.len(), 3);
    assert_eq!(back.model, p.model);
}

#[test]
fn unconnected_column_blocks_the_fit() {
    let mut p = demo::example_project().unwrap();
    p.datasets[0].columns[1].target.clear();
    let info = ModelInfo::from_antimony(&p.model);
    assert!(check(&p, &info).iter().any(|i| i.level == Level::Error && i.text.contains("not connected")));
}

#[test]
fn stop_ends_a_run() {
    let mut p = demo::example_project().unwrap();
    tick(&mut p, &["k1", "k2"]);
    let info = ModelInfo::from_antimony(&p.model).unwrap();
    let c = compile(&p, &info).unwrap();
    let mut job = FitJob::spawn(c.problem.clone(), c.start_theta(), Effort::VeryThorough.config(2), || {});
    job.cancel();
    let ev = wait(&mut job, Duration::from_secs(60));
    assert!(ev.iter().any(|e| matches!(e, FitEvent::Finished(_) | FitEvent::Failed(_))));
}

#[test]
fn fit_settings_global_search_seed_and_method() {
    use calib_core::{FitSettings, GlobalSearch, LocalMethod};
    let mut p = demo::example_project().unwrap();
    tick(&mut p, &["k1", "k2"]);
    let info = ModelInfo::from_antimony(&p.model).unwrap();
    let c = compile(&p, &info).unwrap();
    // a global search first, then 3 polished starts
    let set = FitSettings { starts: 3, global: GlobalSearch::DifferentialEvolution, seed: Some(7), ..Default::default() };
    assert_eq!(set.summary(), "3 starts, after differential evolution");
    let mut job = FitJob::spawn(c.problem.clone(), c.start_theta(), set.config(99), || {});
    let ev = wait(&mut job, Duration::from_secs(300));
    let s = ev.iter().find_map(|e| if let FitEvent::Finished(s) = e { Some(s.clone()) } else { None }).expect("finished");
    let k1 = 10f64.powf(s.theta[c.free.iter().position(|f| f.id == "k1").unwrap()]);
    assert!((k1 / 0.4 - 1.0).abs() < 0.1, "k1 = {k1}");
    // a fixed seed gives the same starting points every time
    assert_eq!(set.config(1).seed, 7);
    assert_eq!(FitSettings::default().config(5).seed, 5);
    // Levenberg-Marquardt cannot fit errors the program estimates: the engine's reason comes back
    let lm = FitSettings { method: LocalMethod::LevenbergMarquardt, ..Default::default() };
    let mut job = FitJob::spawn(c.problem.clone(), c.start_theta(), lm.config(1), || {});
    let ev = wait(&mut job, Duration::from_secs(60));
    let msg = ev.iter().find_map(|e| if let FitEvent::Failed(m) = e { Some(m.clone()) } else { None }).expect("a failure");
    assert!(msg.contains("least-squares"), "{msg}");
}
