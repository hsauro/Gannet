//! M3: level 4 (scale factors, backgrounds, expressions, log data) and uncertainty (profiles, bootstrap,
//! prediction bands, report), on the two-step decay example (true k1 = 0.4, k2 = 0.25).

use calib_core::uncertainty::{profiles, run_bootstrap};
use calib_core::{Band, Effort, FitEvent, FitJob, Measure, ModelInfo, Project, VerdictKind, compile, demo};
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

fn fitted(p: &Project) -> (calib_core::Compiled, calib_core::FitSummary) {
    let info = ModelInfo::from_antimony(&p.model).unwrap();
    let c = compile(p, &info).unwrap();
    let mut job = FitJob::spawn(c.problem.clone(), c.start_theta(), Effort::Thorough.config(11), || {});
    let s = finish(&mut job);
    (c, s)
}

fn value(c: &calib_core::Compiled, s: &calib_core::FitSummary, id: &str) -> f64 {
    let k = c.free.iter().position(|f| f.id == id).unwrap_or_else(|| panic!("{id} is not estimated: {:?}", c.free.iter().map(|f| &f.id).collect::<Vec<_>>()));
    c.free[k].unscale(s.theta[k])
}

fn example() -> Project {
    let mut p = demo::example_project().unwrap();
    for q in &mut p.params { q.estimate = true; }
    p
}

fn no_progress(_: usize, _: usize, _: f64) -> bool { false }

#[test]
fn scale_factor_and_background_are_recovered() {
    let mut p = example();
    let d = &mut p.datasets[0];
    for v in d.columns[1].values.iter_mut().flatten() { *v *= 50.0; } // S1 in arbitrary units
    for v in d.columns[2].values.iter_mut().flatten() { *v += 3.0; } // S2 on a baseline
    d.columns[1].measure = Measure::Scaled;
    d.columns[2].measure = Measure::ScaledWithBackground;
    let info = ModelInfo::from_antimony(&p.model).unwrap();
    p.sync_params(&info);
    let labels: Vec<&str> = p.params.iter().filter(|q| q.generated()).map(|q| q.shown()).collect();
    assert_eq!(labels, vec!["S1 scale factor, Time course", "S2 scale factor, Time course", "S2 background, Time course"]);
    let (c, s) = fitted(&p);
    assert!((value(&c, &s, "k1") / 0.4 - 1.0).abs() < 0.15, "k1 = {}", value(&c, &s, "k1"));
    assert!((value(&c, &s, "scale__S1__Time_course") / 50.0 - 1.0).abs() < 0.15);
    assert!((value(&c, &s, "background__S2__Time_course") - 3.0).abs() < 0.4);
    assert!(c.scale_warnings(&s.theta, &["Time course".into()]).is_empty());
    // the model curve includes the scale factor: it is near the data, not near the unscaled S1
    let curve = &c.curves(0, &s.theta).unwrap()[0].2;
    assert!(curve[0][1] > 300.0, "scaled curve starts at {}", curve[0][1]);
}

#[test]
fn expression_and_log_data() {
    let mut p = example();
    let d = &mut p.datasets[0];
    // a column of S1 + S2 measured together
    let total: Vec<Option<f64>> = d.columns[1].values.iter().zip(&d.columns[2].values).map(|(a, b)| Some((*a)? + (*b)?)).collect();
    let mut col = d.columns[1].clone();
    (col.name, col.values, col.measure, col.expr) = ("total".into(), total, Measure::Expression, "S1 + S2".into());
    d.columns.push(col);
    let (c, s) = fitted(&p);
    assert!((value(&c, &s, "k1") / 0.4 - 1.0).abs() < 0.15);
    // log data: compiles and evaluates (values at or below 0 are left out)
    let mut p = example();
    p.datasets[0].columns[1].log_data = true;
    let info = ModelInfo::from_antimony(&p.model).unwrap();
    let c = compile(&p, &info).unwrap();
    assert!(c.problem.evaluate(&c.start_theta(), false, false).is_ok());
}

#[test]
fn profiles_bootstrap_bands_and_report() {
    let p = example();
    let (c, s) = fitted(&p);
    let q = c.quick(&s.theta).unwrap();
    assert_eq!(q.keep.len(), 2);
    let _ = c.correlation_notes(&q);

    let pr = profiles(&c, &s.theta, &[], 2, &no_progress).unwrap();
    assert_eq!(pr.params.len(), 2);
    for v in &pr.params {
        assert_eq!(v.verdict.kind, VerdictKind::Well, "{}: {:?} {:?}", v.label, v.verdict, v.note);
        assert!(v.points.len() > 5);
    }
    let k1 = pr.params.iter().find(|v| v.label == "k1").unwrap();
    assert!(k1.verdict.lower < 0.42 && k1.verdict.upper > 0.4);

    let b = run_bootstrap(&c, &s.theta, 40, true, 1, 2, &no_progress).unwrap();
    assert!(b.n_used >= 30, "{} of 40 replicates used", b.n_used);
    assert!(b.params.iter().all(|x| x.lower < x.median && x.median < x.upper));

    for band in [Band::Linear(&q.cov), Band::Ensemble(&b.thetas)] {
        let pc = c.predict(0, 30.0, None, &s.theta, band).unwrap();
        assert_eq!(pc.len(), 2);
        for curve in &pc {
            assert!(curve.times.last().copied() == Some(30.0));
            assert!(curve.lower.iter().zip(&curve.upper).all(|(a, b)| a <= b));
        }
    }
    let html = calib_core::report::html(&p, &c, &s, Some(&q), Some(&pr), "Thorough", 11);
    assert!(html.contains("<svg") && html.contains("k1") && html.contains("profile"));
}
