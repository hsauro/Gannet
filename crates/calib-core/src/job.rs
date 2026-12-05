//! A multistart fit on background threads, with live progress and cancel.
//!
//! The engine's multistart (`fit::fit_observed`) reports progress as numbers only, without the parameter values,
//! so the live plot could not show the best fit so far. This runner therefore drives the starts itself: one
//! engine call per start (`n_starts: 1`, the start as `x0`), the starts in parallel on rayon. Each finished start
//! that improves on the best sends its parameters, so the UI can redraw the model curve. Per-evaluation progress
//! (evaluation count, best objective) is kept in atomics that the UI reads each frame.

use rayon::prelude::*;
use roadrunner_nitro::fit::optimize::latin_hypercube;
use roadrunner_nitro::fit::{FitOptions, Method, Problem, fit_observed};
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
}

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
    pub fn spawn(problem: Arc<Problem>, x0: Vec<f64>, effort: Effort, seed: u64, wake: impl Fn() + Send + Sync + 'static) -> FitJob {
        let progress = Arc::new(Progress { best_bits: AtomicU64::new(f64::INFINITY.to_bits()), ..Default::default() });
        let (tx, events) = channel();
        let p2 = progress.clone();
        std::thread::spawn(move || {
            let msg = run(&problem, x0, effort, seed, &p2, &tx, &wake);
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

fn run(p: &Problem, x0: Vec<f64>, effort: Effort, seed: u64, progress: &Progress, tx: &Sender<FitEvent>, wake: &(dyn Fn() + Sync)) -> FitEvent {
    let t0 = Instant::now();
    let n = p.n_free();
    if n == 0 { return FitEvent::Failed("No parameter is ticked for estimation.".into()); }
    if x0.len() != n { return FitEvent::Failed(format!("{} start values for {n} parameters", x0.len())); }
    let (lb, ub) = p.bounds();
    if lb.iter().chain(&ub).any(|v| !v.is_finite()) { return FitEvent::Failed("Every estimated parameter needs a finite range.".into()); }

    let n_starts = effort.starts();
    let mut starts = latin_hypercube(n_starts, &lb, &ub, seed);
    starts[0] = x0.iter().zip(lb.iter().zip(&ub)).map(|(&x, (&l, &u))| x.clamp(l, u)).collect();
    progress.starts_total.store(n_starts, Ordering::Relaxed);

    let best_start = Mutex::new(f64::INFINITY);
    let results: Vec<Option<(f64, Vec<f64>)>> = starts.par_iter().enumerate().map(|(i, s)| {
        if progress.cancel.load(Ordering::Relaxed) { return None; }
        let o = FitOptions { n_starts: 1, x0: Some(s.clone()), seed, method: Method::Auto, threads: 0, ..Default::default() };
        let on_eval = |_start: usize, _nfev: usize, v: f64| {
            progress.evaluations.fetch_add(1, Ordering::Relaxed);
            progress.offer(v);
            progress.cancel.load(Ordering::Relaxed)
        };
        let r = fit_observed(p, &o, None, Some(&on_eval));
        progress.starts_done.fetch_add(1, Ordering::Relaxed);
        let best = r.ok().map(|f| f.best().clone())?;
        if !best.nllh.is_finite() { return None; }
        let mut b = best_start.lock().unwrap();
        if best.nllh < *b {
            *b = best.nllh;
            let _ = tx.send(FitEvent::Improved { start: i, theta: best.x.clone(), nllh: best.nllh });
            wake();
        }
        Some((best.nllh, best.x))
    }).collect();

    let mut ok: Vec<(f64, Vec<f64>)> = results.into_iter().flatten().collect();
    if ok.is_empty() {
        return FitEvent::Failed(if progress.cancel.load(Ordering::Relaxed) { "Stopped before any start finished.".into() } else { "Every start failed.".into() });
    }
    ok.sort_by(|a, b| a.0.total_cmp(&b.0));
    let nllh = ok[0].0;
    FitEvent::Finished(FitSummary {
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
