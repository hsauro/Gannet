//! M6: alternative models fitted to the same data and compared.

use calib_core::{Alternative, Edit, Effort, FitEvent, FitJob, ModelFit, ModelInfo, Project, alt_project, compare, compile, demo};
use std::time::{Duration, Instant};

fn fit(name: &str, p: &Project, info: &ModelInfo) -> ModelFit {
    let c = compile(p, info).unwrap_or_else(|e| panic!("{name}: {e}"));
    let mut job = FitJob::spawn(c.problem.clone(), c.start_theta(), Effort::Thorough.config(5), || {});
    let t0 = Instant::now();
    loop {
        for e in job.poll() {
            match e { FitEvent::Finished(s) => return ModelFit::of(name, &c, &s), FitEvent::Failed(m) => panic!("{name}: {m}"), _ => {} }
        }
        assert!(t0.elapsed() < Duration::from_secs(300), "{name}: fit did not finish");
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn main_project() -> (Project, ModelInfo) {
    let mut p = demo::example_project().unwrap();
    for q in &mut p.params { if ["k1", "k2"].contains(&q.id.as_str()) { q.estimate = true; } }
    let info = ModelInfo::from_antimony(&p.model).unwrap();
    (p, info)
}

#[test]
fn variants_are_ranked_and_explained() {
    let (mut p, info) = main_project();
    let mut fixed = Alternative::variant("k2 known");
    fixed.edits.push(Edit::Fix { id: "k2".into(), value: 0.25 });
    let mut no_loss = Alternative::variant("no degradation");
    no_loss.edits.push(Edit::Remove { reaction: "J2".into() });
    p.alternatives = vec![fixed, no_loss];

    let mut fits = vec![fit("main", &p, &info)];
    for a in &p.alternatives {
        let ap = alt_project(&p, &info, a).unwrap();
        if a.name == "no degradation" {
            assert!(!ap.project.params.iter().any(|q| q.id == "k2" && q.estimate), "k2 is unused once J2 is gone");
            assert!(ap.notes.iter().any(|n| n.contains("k2 is no longer used")), "{:?}", ap.notes);
        } else {
            assert!(!ap.project.params.iter().find(|q| q.id == "k2").unwrap().estimate, "a fixed parameter is not estimated");
        }
        fits.push(fit(&a.name, &ap.project, &ap.info));
    }
    let cmp = compare(&fits).unwrap();
    let names: Vec<&str> = cmp.rows.iter().map(|r| r.name.as_str()).collect();
    println!("{names:?}\n{}", cmp.verdict);
    for r in &cmp.rows { println!("  {:16} k={} AICc={:.2} delta={:.2} w={:.3}", r.name, r.k, r.aicc, r.delta, r.weight); }
    assert_eq!(names.last(), Some(&"no degradation"), "a model without the loss of S2 fits worst");
    assert!(cmp.rows.last().unwrap().delta > 10.0);
    assert!((cmp.rows.iter().map(|r| r.weight).sum::<f64>() - 1.0).abs() < 1e-9);
    assert!(!cmp.verdict.is_empty());

    // alternatives are saved with the project
    let back = Project::from_json(&p.to_json().unwrap()).unwrap();
    assert_eq!(back.alternatives, p.alternatives);
}

#[test]
fn a_model_of_its_own_is_matched_by_name_and_different_data_are_refused() {
    let (mut p, info) = main_project();
    // a rival mechanism with the same species: second-order loss of S2
    let rival = demo::MODEL.replace("J2: S2 -> ; k2*S2", "J2: S2 -> ; k2*S2^2");
    p.alternatives.push(Alternative::own_model("second order", &rival));
    // a model that has no S2: its column is left out, so the data differ
    let other = demo::MODEL.replace("S2", "P");
    p.alternatives.push(Alternative::own_model("renamed", &other));

    let main = fit("main", &p, &info);
    let ap = alt_project(&p, &info, &p.alternatives[0]).unwrap();
    assert!(ap.notes.is_empty(), "same names, nothing to say: {:?}", ap.notes);
    let rival_fit = fit("second order", &ap.project, &ap.info);
    let cmp = compare(&[main.clone(), rival_fit]).unwrap();
    assert_eq!(cmp.rows[0].name, "main", "{}", cmp.verdict);

    let ap = alt_project(&p, &info, &p.alternatives[1]).unwrap();
    assert!(ap.notes.iter().any(|n| n.contains("column S2 is left out")), "{:?}", ap.notes);
    let renamed = fit("renamed", &ap.project, &ap.info);
    let err = compare(&[main, renamed]).err().expect("different data cannot be compared");
    assert!(err.contains("different data"), "{err}");
}

#[test]
fn ensemble_prediction_widens_where_models_disagree() {
    use calib_core::{Member, ensemble_predict, ensemble_summary};
    let (mut p, info) = main_project();
    let mut fixed = Alternative::variant("k2 known");
    fixed.edits.push(Edit::Fix { id: "k2".into(), value: 0.25 });
    let mut no_loss = Alternative::variant("no degradation");
    no_loss.edits.push(Edit::Remove { reaction: "J2".into() });
    p.alternatives = vec![fixed, no_loss];
    // compiled problems and fitted values for each model
    let mut models = vec![];
    let projects: Vec<(String, Project, ModelInfo)> = std::iter::once(("main".to_string(), p.clone(), info.clone()))
        .chain(p.alternatives.iter().map(|a| { let ap = alt_project(&p, &info, a).unwrap(); (a.name.clone(), ap.project, ap.info) })).collect();
    for (name, pp, ii) in &projects {
        let c = compile(pp, ii).unwrap();
        let mut job = FitJob::spawn(c.problem.clone(), c.start_theta(), Effort::Thorough.config(3), || {});
        let s = loop {
            if let Some(s) = job.poll().into_iter().find_map(|e| if let FitEvent::Finished(s) = e { Some(s) } else { None }) { break s; }
            std::thread::sleep(Duration::from_millis(20));
        };
        let q = c.quick(&s.theta).unwrap();
        models.push((name.clone(), std::sync::Arc::new(c), s.theta.clone(), q.cov.clone(), ModelFit::of(name, &compile(pp, ii).unwrap(), &s)));
    }
    let cmp = compare(&models.iter().map(|m| m.4.clone()).collect::<Vec<_>>()).unwrap();
    let weight = |n: &str| cmp.rows.iter().find(|r| r.name == n).unwrap().weight;
    let members: Vec<Member> = models.iter().map(|m| Member { name: &m.0, weight: weight(&m.0), compiled: &m.1, theta: &m.2, cov: Some(&m.3), boot: None }).collect();
    let curves = ensemble_predict(&members, 0, 30.0, None).unwrap();
    assert_eq!(curves.len(), 2, "S1 and S2");
    assert_eq!(curves[0].models.len(), 2, "the model with no weight is left out");
    println!("{}", ensemble_summary(&curves));
    assert!(ensemble_summary(&curves).starts_with("The models agree"), "{}", ensemble_summary(&curves));

    // the same ensemble with each model's band from its bootstrap: a band of similar width around the same mean
    let boot_models: Vec<(std::sync::Arc<calib_core::Compiled>, Vec<f64>)> = models[..2].iter().map(|m| (m.1.clone(), m.2.clone())).collect();
    let boots = calib_core::bootstrap_models(&boot_models, 30, true, 7, 0, &|_, _, _| false).unwrap();
    assert_eq!(boots.len(), 2);
    let booted: Vec<Member> = models[..2].iter().zip(&boots).map(|(m, b)| Member { name: &m.0, weight: weight(&m.0), compiled: &m.1, theta: &m.2, cov: None, boot: Some(b) }).collect();
    let bc = ensemble_predict(&booted, 0, 30.0, None).unwrap();
    let (f, b) = (&curves[1], &bc[1]);
    let mid = f.times.len() / 4;
    let (wf, wb) = (f.upper[mid] - f.lower[mid], b.upper[mid] - b.lower[mid]);
    println!("S2 band width at t = {:.1}: Fisher {wf:.3}, bootstrap {wb:.3}", f.times[mid]);
    assert!((b.value[mid] - f.value[mid]).abs() < 1e-6, "the same mean");
    assert!(b.lower[mid] < b.value[mid] && b.value[mid] < b.upper[mid]);
    assert!(wb > 0.3 * wf && wb < 3.0 * wf, "bootstrap and Fisher bands of the same order");

    // the main model and the one without degradation, weighted alike: S2 far apart, and the band holds both
    let even: Vec<Member> = [0, 2].iter().map(|&i| Member { name: &models[i].0, weight: 0.5, compiled: &models[i].1, theta: &models[i].2, cov: Some(&models[i].3), boot: None }).collect();
    let curves = ensemble_predict(&even, 0, 30.0, None).unwrap();
    let s2 = curves.iter().find(|c| c.column == "S2").unwrap();
    for t in 0..s2.times.len() {
        for (_, _, v) in &s2.models { assert!(s2.lower[t] <= v[t] + 1e-9 && v[t] <= s2.upper[t] + 1e-9, "the band holds every model at t = {}", s2.times[t]); }
    }
    let summary = ensemble_summary(&curves);
    println!("{summary}");
    assert!(summary.contains("disagree") && summary.contains("S2"), "{summary}");
}

#[test]
fn search_over_switches_finds_the_supported_model() {
    use calib_core::{Search, SearchMethod, SearchSetup, Tried, candidate_alternative};
    let (p, info) = main_project();
    let switches = vec![
        Edit::Fix { id: "k1".into(), value: 0.4 },
        Edit::Fix { id: "k2".into(), value: 0.25 },
        Edit::Remove { reaction: "J2".into() },
    ];
    let mut bests = vec![];
    for method in [SearchMethod::All, SearchMethod::Backward, SearchMethod::Forward] {
        let mut s = Search::new(SearchSetup { switches: switches.clone(), method }).unwrap();
        while !s.done {
            let round: Vec<Tried> = s.candidates().into_iter().map(|on| {
                let a = candidate_alternative(&s, &on);
                let ap = alt_project(&p, &info, &a).unwrap();
                let f = fit(&a.name, &ap.project, &ap.info);
                let (_, aicc, _) = calib_core::tables::criteria(f.nllh, f.n, f.k);
                Tried { on, aicc, k: f.k, note: String::new() }
            }).collect();
            assert!(!round.is_empty());
            s.record(round);
        }
        let best = &s.tried[s.best.unwrap()];
        println!("{method:?}: {} after {} fits. {}", s.name(&best.on), s.tried.len(), s.summary());
        assert!(!best.on[2], "{method:?}: a model without J2 cannot fit S2");
        bests.push(best.on.clone());
        if method == SearchMethod::All { assert_eq!(s.tried.len(), 8); } else { assert!(s.tried.len() < 8, "a stepwise search fits fewer models"); }
    }
    assert!(bests.iter().all(|b| b == &bests[0]), "the stepwise searches find what trying every combination finds: {bests:?}");
    let too_many = SearchSetup { switches: vec![Edit::Fix { id: "k1".into(), value: 1.0 }; 9], method: SearchMethod::All };
    assert!(Search::new(too_many).is_err());
}

#[test]
fn bootstrap_of_the_model_choice() {
    let (mut p, info) = main_project();
    let mut fixed = Alternative::variant("k2 known");
    fixed.edits.push(Edit::Fix { id: "k2".into(), value: 0.25 });
    let mut no_loss = Alternative::variant("no degradation");
    no_loss.edits.push(Edit::Remove { reaction: "J2".into() });
    p.alternatives = vec![fixed, no_loss];
    let projects: Vec<(String, Project, ModelInfo)> = std::iter::once(("main".to_string(), p.clone(), info.clone()))
        .chain(p.alternatives.iter().map(|a| { let ap = alt_project(&p, &info, a).unwrap(); (a.name.clone(), ap.project, ap.info) })).collect();
    let mut models = vec![];
    for (name, pp, ii) in &projects {
        let c = compile(pp, ii).unwrap();
        let mut job = FitJob::spawn(c.problem.clone(), c.start_theta(), Effort::Thorough.config(3), || {});
        let s = loop {
            if let Some(s) = job.poll().into_iter().find_map(|e| if let FitEvent::Finished(s) = e { Some(s) } else { None }) { break s; }
            std::thread::sleep(Duration::from_millis(20));
        };
        models.push((name.clone(), std::sync::Arc::new(c), s.theta));
    }
    let b = calib_core::bootstrap_choice(&models, 60, 11, 0, &|_, _, _| false).unwrap();
    println!("{:?} of {}: {}", b.wins, b.used, b.summary());
    assert_eq!(b.used + b.failed, 60);
    assert!(b.used >= 55, "nearly every replicate refits: {b:?}");
    assert_eq!(b.wins[2], 0, "the model without degradation never wins");
    assert!(b.share(1) > 0.5, "k2 known wins most resamples: {b:?}");
    // models fitted to different data are refused
    let mut odd = models.clone();
    let renamed = alt_project(&p, &info, &Alternative::own_model("renamed", &demo::MODEL.replace("S2", "P"))).unwrap();
    let c = compile(&renamed.project, &renamed.info).unwrap();
    let t = c.start_theta();
    odd.push(("renamed".into(), std::sync::Arc::new(c), t));
    assert!(calib_core::bootstrap_choice(&odd, 5, 1, 0, &|_, _, _| false).is_err());
}

#[test]
fn likelihood_ratio_tests_for_nested_variants() {
    use calib_core::alternatives::chi2_sf;
    use calib_core::{NestedFit, nested_tests};
    for (x, k, p) in [(3.841459, 1.0, 0.05), (5.991465, 2.0, 0.05), (0.454936, 1.0, 0.5), (10.0, 5.0, 0.0752352), (1.0, 10.0, 0.9998279), (30.0, 3.0, 1.3800e-6)] {
        let got = chi2_sf(x, k);
        assert!((got - p).abs() < 1e-5 * p.max(1e-3), "chi2_sf({x}, {k}) = {got}, expected {p}");
    }
    let (mut p, info) = main_project();
    let fixed = vec![Edit::Fix { id: "k2".into(), value: 0.25 }];
    let both = vec![Edit::Fix { id: "k2".into(), value: 0.25 }, Edit::Remove { reaction: "J2".into() }];
    let mut a = Alternative::variant("k2 known"); a.edits = fixed.clone();
    let mut b = Alternative::variant("k2 known, no J2"); b.edits = both.clone();
    p.alternatives = vec![a, b];
    let mut fits = vec![("main".to_string(), Some(vec![]), fit("main", &p, &info))];
    for alt in &p.alternatives {
        let ap = alt_project(&p, &info, alt).unwrap();
        fits.push((alt.name.clone(), Some(alt.edits.clone()), fit(&alt.name, &ap.project, &ap.info)));
    }
    fits.push(("rival".into(), None, fits[0].2.clone()));
    let nf: Vec<NestedFit> = fits.iter().map(|(n, e, f)| NestedFit { name: n, edits: e.as_deref(), nllh: f.nllh, k: f.k }).collect();
    let tests = nested_tests(&nf);
    for t in &tests { println!("{}", t.sentence()); }
    let find = |r: &str, f: &str| tests.iter().find(|t| t.restricted == r && t.full == f);
    let t = find("k2 known", "main").expect("k2 known is nested in main");
    assert!(t.p > 0.05 && t.df == 1 && !t.at_edge, "{t:?}");
    let t = find("k2 known, no J2", "main").expect("nested in main");
    assert!(t.p < 0.001 && t.at_edge, "{t:?}");
    // nested in "k2 known" too, but with the same estimated values (k2 is fixed already): no test has 0 degrees of freedom
    assert!(find("k2 known, no J2", "k2 known").is_none());
    assert!(tests.iter().all(|t| t.restricted != "rival" && t.full != "rival"), "a model of its own is never taken as nested");
    assert!(find("main", "k2 known").is_none(), "the larger model is never the restricted one");
}

#[test]
fn comparison_report_has_every_part() {
    use calib_core::report::{ReportEnsemble, ReportModel, comparison_html};
    use calib_core::{Member, NestedFit, ensemble_predict, ensemble_summary, nested_tests};
    let (mut p, info) = main_project();
    let mut a = Alternative::variant("k2 known"); a.edits = vec![Edit::Fix { id: "k2".into(), value: 0.25 }];
    let rival = Alternative::own_model("second order", &demo::MODEL.replace("J2: S2 -> ; k2*S2", "J2: S2 -> ; k2*S2^2"));
    p.alternatives = vec![a, rival];
    let mut built: Vec<(String, String, Option<String>, Option<Vec<Edit>>, std::sync::Arc<calib_core::Compiled>, Vec<f64>, ModelFit)> = vec![];
    let projects: Vec<(String, String, Option<String>, Option<Vec<Edit>>, Project, ModelInfo)> = std::iter::once(("Main model".to_string(), "the model in Setup".to_string(), None, Some(vec![]), p.clone(), info.clone()))
        .chain(p.alternatives.iter().map(|a| { let ap = alt_project(&p, &info, a).unwrap();
            (a.name.clone(), a.summary(), (!a.is_variant()).then(|| a.model.clone()), a.is_variant().then(|| a.edits.clone()), ap.project, ap.info) })).collect();
    for (name, what, text, edits, pp, ii) in projects {
        let c = compile(&pp, &ii).unwrap();
        let mut job = FitJob::spawn(c.problem.clone(), c.start_theta(), Effort::Thorough.config(3), || {});
        let s = loop {
            if let Some(s) = job.poll().into_iter().find_map(|e| if let FitEvent::Finished(s) = e { Some(s) } else { None }) { break s; }
            std::thread::sleep(Duration::from_millis(20));
        };
        let mf = ModelFit::of(&name, &c, &s);
        built.push((name, what, text, edits, std::sync::Arc::new(c), s.theta, mf));
    }
    let cmp = compare(&built.iter().map(|b| b.6.clone()).collect::<Vec<_>>()).unwrap();
    let nf: Vec<NestedFit> = built.iter().map(|b| NestedFit { name: &b.0, edits: b.3.as_deref(), nllh: b.6.nllh, k: b.6.k }).collect();
    let nested = nested_tests(&nf);
    let boot_in: Vec<(String, std::sync::Arc<calib_core::Compiled>, Vec<f64>)> = built.iter().map(|b| (b.0.clone(), b.4.clone(), b.5.clone())).collect();
    let choice = calib_core::bootstrap_choice(&boot_in, 20, 3, 0, &|_, _, _| false).unwrap();
    let w = |n: &str| cmp.rows.iter().find(|r| r.name == n).unwrap().weight;
    let covs: Vec<Vec<f64>> = built.iter().map(|b| b.4.quick(&b.5).unwrap().cov).collect();
    let members: Vec<Member> = built.iter().zip(&covs).map(|(b, cv)| Member { name: &b.0, weight: w(&b.0), compiled: &b.4, theta: &b.5, cov: Some(cv), boot: None }).collect();
    let curves = ensemble_predict(&members, 0, 30.0, None).unwrap();
    let summary = ensemble_summary(&curves);
    let ens = ReportEnsemble { run: "Time course", curves: &curves, summary: &summary, weights_from: "their Akaike weights" };
    let models: Vec<ReportModel> = built.iter().map(|b| ReportModel { name: &b.0, what: b.1.clone(), model_text: b.2.as_deref(), compiled: &b.4, theta: &b.5 }).collect();
    let html = comparison_html(&p, &models, &cmp, &nested, Some(&choice), Some(&ens));
    for part in ["<h1>Model comparison</h1>", &cmp.verdict.replace('\'', "&#39;"), "Bootstrap wins", "Nested models", "<h2>Parameters</h2>",
                 "<h2>Data and models</h2>", "<h2>Ensemble prediction</h2>", "variant: k2 fixed at 0.25", "second order", "k2*S2^2", "<svg"] {
        assert!(html.contains(part), "the report lacks {part}");
    }
    assert_eq!(html.matches("<svg").count(), 1 + 2, "one fit plot (one data set) and one ensemble plot per measured quantity");
    assert!(html.ends_with("</body></html>"));
}
