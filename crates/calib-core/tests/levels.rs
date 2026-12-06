//! M2, levels 1 to 3 without a UI, on the receptor example: a dose response read at steady state (Input column,
//! errors from a column, runs start at rest) and a time course with the condition L = 10.

use calib_core::{CondSetting, Effort, FitEvent, FitJob, Level, ModelInfo, NoiseChoice, Project, ReadOut, StartChoice, check, compile, condition_summaries, demo, suggest, suggest_pick, value_in_name};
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
fn a_data_set_that_leaves_an_input_at_the_model_value_is_flagged() {
    let mut p = demo::example_dose_response().unwrap();
    let info = ModelInfo::from_antimony(&p.model);
    let flagged = |p: &Project| check(p, &info).into_iter().filter(|i| i.level == Level::Warning && i.text.contains("L is not set here")).map(|i| i.text).collect::<Vec<_>>();
    assert!(flagged(&p).is_empty(), "the time course sets L = 10: {:?}", flagged(&p));
    p.datasets[1].conditions.clear();
    let w = flagged(&p);
    assert_eq!(w.len(), 1, "{w:?}");
    assert!(w[0].contains("the model's L = 0") && w[0].contains("Its name suggests L = 10"), "{}", w[0]);
    for (name, v) in [("time_course_L10", Some("10")), ("L = 0.5", Some("0.5")), ("L-2 run", Some("2")), ("Lig10", None), ("EL10", None), ("no value L", None)] {
        assert_eq!(value_in_name(name, "L").as_deref(), v, "{name}");
    }
}

#[test]
fn a_model_stuck_at_zero_under_the_data_is_flagged_and_groups_preview_apart() {
    let mut p = demo::example_dose_response().unwrap();
    let info = ModelInfo::from_antimony(&p.model).unwrap();
    let names: Vec<String> = p.datasets.iter().map(|d| d.name.clone()).collect();
    let c = compile(&p, &info).unwrap();
    assert!(c.scale_warnings(&c.start_theta(), &names).is_empty());
    p.datasets[1].conditions.clear();
    let c = compile(&p, &info).unwrap();
    let w = c.scale_warnings(&c.start_theta(), &names);
    assert!(w.iter().any(|w| w.contains("stays at 0")), "{w:?}");
    let csv = "L,line,Rp
1,wt,0.4
10,wt,0.75
1,ko,0.15
10,ko,0.45
";
    let mut d = calib_core::Dataset::parse(csv, "Lines", "t").unwrap();
    d.guess_roles(&info.species_ids(), &info.param_ids());
    let (x, series) = calib_core::compile::preview_points(&d);
    assert_eq!(x, "L");
    assert_eq!(series.iter().map(|s| (s.0.as_str(), s.1.len())).collect::<Vec<_>>(), vec![("Rp (wt)", 2), ("Rp (ko)", 2)]);
}

#[test]
fn suggest_leaves_out_settings_and_what_the_data_cannot_separate() {
    // a dose response read at steady state fixes kon / koff, not each one; L is the dose
    let mut p = demo::example_dose_response().unwrap();
    p.datasets.truncate(1);
    let info = ModelInfo::from_antimony(&p.model).unwrap();
    let s = suggest_pick(&p, &info).unwrap();
    let picked: Vec<&str> = s.picked.iter().map(|x| x.0.as_str()).collect();
    assert!(!picked.contains(&"L"), "{s:?}");
    assert!(picked.contains(&"Km"), "{s:?}");
    assert_eq!(picked.iter().filter(|x| ["kon", "koff"].contains(x)).count(), 1, "{s:?}");
    let (left, with) = &s.overlaps[0];
    assert!(["kon", "koff"].contains(&left.as_str()) && with.iter().any(|w| ["kon", "koff"].contains(&w.as_str())), "{s:?}");
    // with the time course as well, all three can be told apart
    let p = demo::example_dose_response().unwrap();
    let s = suggest_pick(&p, &info).unwrap();
    let mut picked: Vec<&str> = s.picked.iter().map(|x| x.0.as_str()).collect();
    picked.sort();
    assert_eq!(picked, vec!["Km", "koff", "kon"], "{s:?}");
    assert!(s.overlaps.is_empty(), "{s:?}");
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

#[test]
fn confidence_bands_around_the_fitted_curves() {
    // a dose response read at steady state and a time course, fitted together; bands around both kinds of curve
    let mut p = demo::example_dose_response().unwrap();
    let info = ModelInfo::from_antimony(&p.model).unwrap();
    tick_suggested(&mut p, &info);
    let c = compile(&p, &info).expect("compile");
    let mut job = FitJob::spawn(c.problem.clone(), c.start_theta(), Effort::Quick.config(3), || {});
    let s = finish(&mut job);
    let q = c.quick(&s.theta).expect("quick");
    let n = c.free.len();
    for ds in [0, 1] {
        let curves = c.curves(ds, &s.theta).unwrap();
        let t0 = Instant::now();
        let bands = c.curve_bands(ds, &s.theta, calib_core::Band::Linear(&q.cov), false).expect("linear band");
        println!("data set {ds}: linear band in {:?}", t0.elapsed());
        assert_eq!(bands.len(), curves.len());
        for ((_, _, pts), (_, _, cv)) in bands.iter().zip(&curves) {
            assert_eq!(pts.len(), cv.len());
            for (b, p) in pts.iter().zip(cv) {
                assert_eq!(b[0], p[0]);
                assert!((b[1] - p[1]).abs() < 1e-9, "the band's middle is the curve");
                assert!(b[2] <= b[1] + 1e-12 && b[1] <= b[3] + 1e-12, "lower <= curve <= upper: {b:?}");
            }
            // somewhere the band has width, and it is narrow next to the size of the curve
            let w = pts.iter().map(|b| b[3] - b[2]).fold(0.0, f64::max);
            let top = pts.iter().map(|b| b[1].abs()).fold(0.0, f64::max);
            assert!(w > 0.0 && w < 0.5 * top, "band width {w}, curve up to {top}");
        }
        // an ensemble of parameter vectors around the best fit gives a band too (as the bootstrap's would)
        let members: Vec<f64> = (0..40).flat_map(|m| {
            let f = 1.0 + 0.02 * ((m % 5) as f64 - 2.0);
            s.theta.iter().map(move |t| t * f)
        }).collect();
        assert_eq!(members.len(), 40 * n);
        let t0 = Instant::now();
        let eb = c.curve_bands(ds, &s.theta, calib_core::Band::Ensemble(&members), false).expect("ensemble band");
        println!("data set {ds}: ensemble band (40 members) in {:?}", t0.elapsed());
        assert_eq!(eb.len(), curves.len());
        assert!(eb.iter().all(|(_, _, pts)| pts.iter().all(|b| b[2] <= b[3])));

        // the band is the curve +/- t x its standard error: t above 1.96 for this small data set, near it for many
        let t = c.band_multiplier();
        assert!(t > 1.96 && t < 2.3, "t = {t}");
        assert!((calib_core::uncertainty::t95(10) - 2.228).abs() < 0.003 && (calib_core::uncertainty::t95(3) - 3.182).abs() < 0.03);
        assert!((calib_core::uncertainty::t95(1000) - 1.962).abs() < 0.001);
        // the prediction interval holds the confidence band, and is wider by about the measurement noise
        let pi = c.curve_bands(ds, &s.theta, calib_core::Band::Linear(&q.cov), true).expect("prediction interval");
        let mut sds: Vec<f64> = c.series.iter().filter(|x| x.dataset == ds).flat_map(|x| x.sd.iter().flatten().copied()).collect();
        sds.sort_by(|a, b| a.total_cmp(b));
        for ((_, _, p), (_, _, b)) in pi.iter().zip(&bands) {
            for (p, b) in p.iter().zip(b) {
                assert!(p[2] <= b[2] + 1e-12 && p[3] >= b[3] - 1e-12, "the interval holds the band: {p:?} {b:?}");
                assert!((p[1] - b[1]).abs() < 1e-12);
            }
            let half = p.iter().map(|x| 0.5 * (x[3] - x[2])).fold(f64::INFINITY, f64::min);
            println!("data set {ds}: narrowest prediction half-width {half:.4}, data SDs {:?}", sds.first().zip(sds.last()));
            // at least the noise: 1.96 x the data's SD (dose response, SDs in the file) or the estimated error level
            let floor = if let Some(m) = sds.get(sds.len() / 2) { 1.96 * m } else {
                let k = c.free.iter().position(|f| f.kind == calib_core::ParamKind::Noise).expect("an error level");
                1.96 * c.free[k].unscale(s.theta[k])
            };
            assert!(half >= floor * 0.999, "half-width {half} below the noise {floor}");
        }
    }
}

#[test]
fn the_multiplier_is_t_only_when_an_error_is_estimated() {
    // the dose response alone: its errors come from the file (an SD column), so nothing is estimated: 1.96
    let mut p = demo::example_dose_response().unwrap();
    let info = ModelInfo::from_antimony(&p.model).unwrap();
    p.datasets[1].enabled = false;
    tick_suggested(&mut p, &info);
    let c = compile(&p, &info).expect("compile");
    assert!(c.free.iter().all(|f| f.kind != calib_core::ParamKind::Noise), "no error level estimated");
    assert_eq!(c.error_dof(), None);
    assert!((c.band_multiplier() - 1.959963984540054).abs() < 1e-12 && c.error_correction() == 1.0);

    // the time course alone: its error is estimated, from n measurements with p model parameters
    let mut p = demo::example_project().unwrap();
    let info = ModelInfo::from_antimony(&p.model).unwrap();
    for q in &mut p.params { if q.id == "k1" || q.id == "k2" { q.estimate = true; } }
    let c = compile(&p, &info).expect("compile");
    let n = c.def.measurements.len() as f64;
    let pm = c.free.iter().filter(|f| f.kind != calib_core::ParamKind::Noise).count() as f64;
    assert_eq!(pm, 2.0);
    assert_eq!(c.error_dof(), Some(n - pm));
    assert!((c.band_multiplier() - calib_core::uncertainty::t95((n - pm) as usize)).abs() < 1e-12);
    assert!((c.error_correction() - (n / (n - pm)).sqrt()).abs() < 1e-12);
    // the quick intervals use it: half-width = t x the corrected standard error
    let mut job = FitJob::spawn(c.problem.clone(), c.start_theta(), Effort::Quick.config(3), || {});
    let s = finish(&mut job);
    let q = c.quick(&s.theta).expect("quick");
    assert!((q.mult - c.band_multiplier()).abs() < 1e-15);
    let k = c.free.iter().position(|f| f.id == "k1").unwrap();
    let sd = q.cov[k * c.free.len() + k].sqrt();
    let vd = q.verdicts[k].expect("a verdict");
    let f = &c.free[k];
    let (lo, hi) = (f.unscale(s.theta[k] - q.mult * sd), f.unscale(s.theta[k] + q.mult * sd));
    assert!((vd.lower / lo - 1.0).abs() < 1e-9 && (vd.upper / hi - 1.0).abs() < 1e-9, "{vd:?} vs {lo} {hi}");
}
