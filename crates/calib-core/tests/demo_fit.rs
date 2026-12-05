//! M0 check: the demo builds, and a Quick fit on the job runner recovers the true k1 = 0.4, k2 = 0.25 (data have
//! noise, so within 10%). Also checks that Stop ends a run.

use calib_core::{Demo, Effort, FitEvent, FitJob};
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

#[test]
fn quick_fit_recovers_true_values() {
    let d = Demo::new().expect("demo");
    assert_eq!(d.n_measurements(), 26);
    let x0 = vec![0.0, 0.0]; // k1 = k2 = 1 on log10
    let mut job = FitJob::spawn(d.problem.clone(), x0, Effort::Quick, 1, || {});
    let ev = wait(&mut job, Duration::from_secs(120));
    assert!(ev.iter().any(|e| matches!(e, FitEvent::Improved { .. })), "no live improvement was sent");
    let s = ev.iter().find_map(|e| if let FitEvent::Finished(s) = e { Some(s.clone()) } else { None }).expect("finished");
    let k: Vec<f64> = s.theta.iter().map(|x| 10f64.powf(*x)).collect();
    assert!((k[0] / 0.4 - 1.0).abs() < 0.1, "k1 = {}", k[0]);
    assert!((k[1] / 0.25 - 1.0).abs() < 0.1, "k2 = {}", k[1]);
    assert!(s.n_at_best >= 1 && s.objectives.len() == 10);
    // the curves and residuals the UI draws
    assert_eq!(d.curves(&s.theta).unwrap().len(), 2);
    assert_eq!(d.residuals(&s.theta).unwrap().iter().map(Vec::len).sum::<usize>(), 26);
}

#[test]
fn stop_ends_a_run() {
    let d = Demo::new().expect("demo");
    let mut job = FitJob::spawn(d.problem.clone(), vec![0.0, 0.0], Effort::VeryThorough, 2, || {});
    job.cancel();
    let ev = wait(&mut job, Duration::from_secs(60));
    assert!(ev.iter().any(|e| matches!(e, FitEvent::Finished(_) | FitEvent::Failed(_))));
}
