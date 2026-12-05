//! A multistart fit on background threads, with live progress and cancel.
//!
//! The engine's multistart (`fit::fit_observed`) reports progress as numbers only, without the parameter values,
//! so the live plot could not show the best fit so far. This runner therefore drives the starts itself: one
//! engine call per start (`n_starts: 1`, the start as `x0`), the starts in parallel on rayon. Each finished start
//! that improves on the best sends its parameters, so the UI can redraw the model curve. Per-evaluation progress
//! (evaluation count, best objective) is kept in atomics that the UI reads each frame.

use rayon::prelude::*;
use roadrunner_nitro::fit::optimize::latin_hypercube;
use crate::project::{FitSettings, GlobalSearch, LocalMethod};
use roadrunner_nitro::fit::{FitOptions, Global, Method, Problem, StartResult, fit_observed};
use roadrunner_nitro::fit::trf::Status;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// How hard to search: the one choice beside Run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Effort { Quick, Thorough, VeryThorough }

impl Effort {
    pub const ALL: [Effort; 3] = [Effort::Quick, Effort::Thorough, Effort::VeryThorough];
    pub fn label(self) -> &'static str {
        match self { Effort::Quick => "Quick", Effort::Thorough => "Thorough", Effort::VeryThorough => "Very thorough" }
    }
    /// Number of local starts. (Very thorough will also seed them from a global search; not yet in M0.)
    pub fn starts(self) -> usize { match self { Effort::Quick => 10, Effort::Thorough => 50, Effort::VeryThorough => 100 } }
}

/// How one fit runs: what the engine needs from [`FitSettings`], with the seed of this run.
#[derive(Clone, Copy, Debug)]
pub struct FitConfig { pub starts: usize, pub method: Method, pub global: Option<Global>, pub seed: u64, pub threads: usize }

impl Effort {
    pub fn config(self, seed: u64) -> FitConfig { FitConfig { starts: self.starts(), method: Method::Auto, global: None, seed, threads: 0 } }
}

/// The cores of this computer.
pub fn cores() -> usize { std::thread::available_parallelism().map_or(1, |n| n.get()) }

/// The worker threads used when the settings leave it to the program: 75% of the cores (at least 1), so the
/// computer stays usable while a fit runs.
pub fn default_threads() -> usize { (cores() * 3 / 4).max(1) }

impl FitSettings {
    /// The worker threads a run uses: the setting, or 75% of the cores when it is 0 (automatic).
    pub fn threads_used(&self) -> usize { if self.threads == 0 { default_threads() } else { self.threads } }

    /// The run's configuration; `seed` is used unless the settings fix one.
    pub fn config(&self, seed: u64) -> FitConfig {
        FitConfig {
            starts: self.starts.max(1),
            method: match self.method {
                LocalMethod::Auto => Method::Auto, LocalMethod::LeastSquares => Method::LeastSquares, LocalMethod::LevenbergMarquardt => Method::Lm,
                LocalMethod::Lbfgsb => Method::Lbfgsb, LocalMethod::NelderMead => Method::NelderMead,
            },
            global: match self.global {
                GlobalSearch::None => None, GlobalSearch::ParticleSwarm => Some(Global::Pso),
                GlobalSearch::DifferentialEvolution => Some(Global::De), GlobalSearch::Shade => Some(Global::Shade),
            },
            seed: self.seed.unwrap_or(seed),
            threads: self.threads_used(),
        }
    }
}

/// What the UI hears from a running fit, besides the counters in [`Progress`].
#[derive(Clone, Debug)]
pub enum FitEvent {
    /// A finished start improved on the best so far: its parameters (on their scales) and objective.
    Improved { start: usize, theta: Vec<f64>, nllh: f64 },
    /// The run is over (finished or stopped).
    Finished(FitSummary),
    /// The run could not start, or every start failed.
    Failed(String),
}

#[derive(Clone, Debug)]
pub struct FitSummary {
    /// Objective (negative log-likelihood) of every start that ran, best first.
    pub objectives: Vec<f64>,
    /// Best parameters on their scales.
    pub theta: Vec<f64>,
    pub nllh: f64,
    /// Starts within 0.1 of the best objective: "the best fit was found by n of N starts".
    pub n_at_best: usize,
    pub n_starts: usize,
    pub stopped: bool,
    pub elapsed: Duration,
    /// The optimizer as it ran ("Trust-region least squares", "Differential evolution, then L-BFGS-B").
    pub method: String,
    /// How the best start ended, in plain words, and whether that counts as converged.
    pub status: String,
    pub converged: bool,
    /// Iterations and objective evaluations of the best start; evaluations of all starts together.
    pub iterations: usize,
    pub evaluations: usize,
    pub total_evaluations: usize,
    /// The priors' part of `nllh` at the best fit (their negative log densities; 0 without priors).
    pub prior: f64,
}

impl FitSummary {
    /// Negative log-likelihood of the data at the best fit: the objective without the priors. AIC and BIC use it.
    pub fn neg_log_lik(&self) -> f64 { self.nllh - self.prior }
}

/// The local method a fit of `p` uses (Auto resolved).
pub fn method_label(p: &Problem, m: Method) -> &'static str {
    match m {
        Method::Auto => if p.least_squares { "Trust-region least squares" } else { "L-BFGS-B" },
        Method::LeastSquares => "Trust-region least squares",
        Method::Lm => "Levenberg-Marquardt",
        Method::Lbfgsb => "L-BFGS-B",
        Method::NelderMead => "Nelder-Mead simplex",
    }
}

/// A start's ending, in plain words, and whether it counts as converged.
pub fn status_text(s: Status) -> (&'static str, bool) {
    match s {
        Status::Gtol => ("Converged: the slope of the objective reached zero", true),
        Status::Ftol => ("Converged: the objective stopped improving", true),
        Status::Xtol => ("Converged: the parameters stopped changing", true),
        Status::FtolXtol => ("Converged: the objective and the parameters stopped changing", true),
        Status::LineSearch => ("Stopped: no step improves the objective any more (usually at the best fit)", true),
        Status::MaxEval => ("Not converged: the evaluation limit was reached", false),
        Status::Cancelled => ("Stopped by the user", false),
        Status::Failed => ("Failed: the starting point could not be evaluated", false),
    }
}

/// What a finished start reports beside its result.
#[derive(Clone, Copy, Debug)]
struct StartInfo { nit: usize, nfev: usize, status: Status }

impl StartInfo { fn of(s: &StartResult) -> StartInfo { StartInfo { nit: s.nit, nfev: s.nfev, status: s.status } } }

/// Counters shared with the worker threads, read by the UI each frame.
#[derive(Debug, Default)]
pub struct Progress {
    pub starts_done: AtomicUsize,
    pub starts_total: AtomicUsize,
    pub evaluations: AtomicUsize,
    best_bits: AtomicU64,
    cancel: AtomicBool,
}

impl Progress {
    /// Best objective of any evaluation so far (infinity before the first).
    pub fn best(&self) -> f64 { f64::from_bits(self.best_bits.load(Ordering::Relaxed)) }
    fn offer(&self, v: f64) {
        if !v.is_finite() { return; }
        let _ = self.best_bits.try_update(Ordering::Relaxed, Ordering::Relaxed, |b| (v < f64::from_bits(b)).then_some(v.to_bits()));
    }
}

pub struct FitJob {
    pub progress: Arc<Progress>,
    events: Receiver<FitEvent>,
    started: Instant,
    finished: Option<Duration>,
}

impl FitJob {
    /// Start a fit of `problem` from `x0` (the first start, on the parameter scales; the others are a Latin
    /// hypercube over the bounds). `wake` is called when an event is sent, so the UI can repaint.
    pub fn spawn(problem: Arc<Problem>, x0: Vec<f64>, cfg: FitConfig, wake: impl Fn() + Send + Sync + 'static) -> FitJob {
        let progress = Arc::new(Progress { best_bits: AtomicU64::new(f64::INFINITY.to_bits()), ..Default::default() });
        let (tx, events) = channel();
        let p2 = progress.clone();
        std::thread::spawn(move || {
            let msg = run(&problem, x0, cfg, &p2, &tx, &wake);
            let _ = tx.send(msg);
            wake();
        });
        FitJob { progress, events, started: Instant::now(), finished: None }
    }

    /// Ask the run to stop: running starts end after their current evaluation and keep their best point.
    pub fn cancel(&self) { self.progress.cancel.store(true, Ordering::Relaxed) }
    pub fn is_cancelled(&self) -> bool { self.progress.cancel.load(Ordering::Relaxed) }

    /// Events since the last call.
    pub fn poll(&mut self) -> Vec<FitEvent> {
        let ev: Vec<FitEvent> = self.events.try_iter().collect();
        if self.finished.is_none() && ev.iter().any(|e| matches!(e, FitEvent::Finished(_) | FitEvent::Failed(_))) {
            self.finished = Some(self.started.elapsed());
        }
        ev
    }

    pub fn is_running(&self) -> bool { self.finished.is_none() }
    pub fn elapsed(&self) -> Duration { self.finished.unwrap_or_else(|| self.started.elapsed()) }
}

fn run(p: &Problem, x0: Vec<f64>, cfg: FitConfig, progress: &Progress, tx: &Sender<FitEvent>, wake: &(dyn Fn() + Sync)) -> FitEvent {
    let t0 = Instant::now();
    let n = p.n_free();
    if n == 0 { return FitEvent::Failed("No parameter is ticked for estimation.".into()); }
    if x0.len() != n { return FitEvent::Failed(format!("{} start values for {n} parameters", x0.len())); }
    let (lb, ub) = p.bounds();
    if lb.iter().chain(&ub).any(|v| !v.is_finite()) { return FitEvent::Failed("Every estimated parameter needs a finite range.".into()); }
    let x0: Vec<f64> = x0.iter().zip(lb.iter().zip(&ub)).map(|(&x, (&l, &u))| x.clamp(l, u)).collect();
    let n_starts = cfg.starts.max(1);
    progress.starts_total.store(n_starts, Ordering::Relaxed);
    let on_eval = |_start: usize, _nfev: usize, v: f64| {
        progress.evaluations.fetch_add(1, Ordering::Relaxed);
        progress.offer(v);
        progress.cancel.load(Ordering::Relaxed)
    };

    let local = method_label(p, cfg.method);
    let method = match cfg.global {
        Some(Global::Pso) => format!("Particle swarm, then {local}"),
        Some(Global::De) => format!("Differential evolution, then {local}"),
        Some(Global::Shade) => format!("SHADE, then {local}"),
        None => local.to_string(),
    };
    let ok: Vec<(f64, Vec<f64>, StartInfo)> = if let Some(g) = cfg.global {
        // a global search first; its best distinct members are polished by the local method (the engine does both)
        let o = FitOptions { n_starts, x0: Some(x0), seed: cfg.seed, method: cfg.method, threads: cfg.threads, global: Some(g), polish: true, ..Default::default() };
        let cb = |done: usize, total: usize, best: f64| {
            progress.starts_done.store(done, Ordering::Relaxed);
            progress.starts_total.store(total, Ordering::Relaxed);
            progress.offer(best);
            progress.cancel.load(Ordering::Relaxed)
        };
        match fit_observed(p, &o, Some(&cb), Some(&on_eval)) {
            Ok(r) => {
                let ok: Vec<(f64, Vec<f64>, StartInfo)> = r.starts.into_iter().filter(|s| s.nllh.is_finite()).map(|s| (s.nllh, StartInfo::of(&s), s.x)).map(|(v, i, x)| (v, x, i)).collect();
                if let Some(b) = ok.iter().min_by(|a, b| a.0.total_cmp(&b.0)) {
                    let _ = tx.send(FitEvent::Improved { start: 0, theta: b.1.clone(), nllh: b.0 });
                    wake();
                }
                ok
            }
            Err(e) => return FitEvent::Failed(e),
        }
    } else {
        // the starts one by one (in parallel), so each improvement can be drawn as soon as it is found
        let mut starts = latin_hypercube(n_starts, &lb, &ub, cfg.seed);
        starts[0] = x0;
        let best_start = Mutex::new(f64::INFINITY);
        let first_error: Mutex<Option<String>> = Mutex::new(None);
        let work = || -> Vec<Option<(f64, Vec<f64>, StartInfo)>> {
            starts.par_iter().enumerate().map(|(i, s)| {
                if progress.cancel.load(Ordering::Relaxed) { return None; }
                let o = FitOptions { n_starts: 1, x0: Some(s.clone()), seed: cfg.seed, method: cfg.method, threads: 0, ..Default::default() };
                let r = fit_observed(p, &o, None, Some(&on_eval));
                progress.starts_done.fetch_add(1, Ordering::Relaxed);
                let best = match r {
                    Ok(f) => f.best().clone(),
                    Err(e) => { first_error.lock().unwrap().get_or_insert(e); return None; }
                };
                if !best.nllh.is_finite() { return None; }
                let mut b = best_start.lock().unwrap();
                if best.nllh < *b {
                    *b = best.nllh;
                    let _ = tx.send(FitEvent::Improved { start: i, theta: best.x.clone(), nllh: best.nllh });
                    wake();
                }
                let info = StartInfo::of(&best);
                Some((best.nllh, best.x, info))
            }).collect()
        };
        let results = match cfg.threads {
            0 => work(),
            t => match rayon::ThreadPoolBuilder::new().num_threads(t).build() { Ok(pool) => pool.install(work), Err(_) => work() },
        };
        let ok: Vec<(f64, Vec<f64>, StartInfo)> = results.into_iter().flatten().collect();
        if ok.is_empty() && !progress.cancel.load(Ordering::Relaxed) {
            if let Some(e) = first_error.into_inner().unwrap() { return FitEvent::Failed(e); }
        }
        ok
    };

    let mut ok = ok;
    if ok.is_empty() {
        return FitEvent::Failed(if progress.cancel.load(Ordering::Relaxed) { "Stopped before any start finished.".into() } else { "Every start failed.".into() });
    }
    ok.sort_by(|a, b| a.0.total_cmp(&b.0));
    let nllh = ok[0].0;
    let info = ok[0].2;
    // the priors' share of the objective, so the likelihood (and AIC, BIC) can be reported without it
    let prior = if p.has_priors() { p.evaluate(&ok[0].1, false, false).map_or(0.0, |e| e.prior) } else { 0.0 };
    let (status, converged) = status_text(info.status);
    FitEvent::Finished(FitSummary {
        method,
        status: status.to_string(),
        converged,
        iterations: info.nit,
        evaluations: info.nfev,
        total_evaluations: progress.evaluations.load(Ordering::Relaxed),
        prior,
        n_at_best: ok.iter().filter(|s| s.0 - nllh < 0.1).count(),
        objectives: ok.iter().map(|s| s.0).collect(),
        theta: ok[0].1.clone(),
        nllh,
        n_starts,
        stopped: progress.cancel.load(Ordering::Relaxed),
        elapsed: t0.elapsed(),
    })
}

/// Any long engine call (profiles, bootstrap) on a background thread, with the same progress counters as a fit:
/// `starts_done` / `starts_total` count the steps (walks, replicates), `best` the lowest objective seen.
pub struct Task<T> {
    pub progress: Arc<Progress>,
    result: Receiver<Result<T, String>>,
    started: Instant,
    finished: Option<Duration>,
}

impl<T: Send + 'static> Task<T> {
    /// Run `f` on a thread. `f` gets the counters and an engine progress callback that fills them, wakes the UI
    /// and returns the cancel flag.
    pub fn spawn(f: impl FnOnce(&(dyn Fn(usize, usize, f64) -> bool + Sync)) -> Result<T, String> + Send + 'static,
                 wake: impl Fn() + Send + Sync + 'static) -> Task<T> {
        let progress = Arc::new(Progress { best_bits: AtomicU64::new(f64::INFINITY.to_bits()), ..Default::default() });
        let (tx, result) = channel();
        let p = progress.clone();
        std::thread::spawn(move || {
            let cb = |done: usize, total: usize, best: f64| {
                p.starts_done.store(done, Ordering::Relaxed);
                p.starts_total.store(total, Ordering::Relaxed);
                p.offer(best);
                wake();
                p.cancel.load(Ordering::Relaxed)
            };
            let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| f(&cb))).unwrap_or_else(|_| Err("The engine stopped unexpectedly.".into()));
            let _ = tx.send(r);
            wake();
        });
        Task { progress, result, started: Instant::now(), finished: None }
    }

    pub fn cancel(&self) { self.progress.cancel.store(true, Ordering::Relaxed) }
    pub fn is_cancelled(&self) -> bool { self.progress.cancel.load(Ordering::Relaxed) }
    /// The result once finished (taken; None while running or after it was taken).
    pub fn take(&mut self) -> Option<Result<T, String>> {
        let r = self.result.try_recv().ok();
        if r.is_some() { self.finished = Some(self.started.elapsed()); }
        r
    }
    pub fn is_running(&self) -> bool { self.finished.is_none() }
    pub fn elapsed(&self) -> Duration { self.finished.unwrap_or_else(|| self.started.elapsed()) }
}
