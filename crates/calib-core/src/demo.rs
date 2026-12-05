//! The built-in M0 demo: a two-step decay model, S1 -> S2 -> (nothing), with k1 and k2 to estimate from noisy
//! time courses of S1 and S2. The data are simulated by the engine at k1 = 0.4, k2 = 0.25, plus Gaussian noise
//! (sd 0.2) from a fixed seed, so every run of the app sees the same data.
//!
//! This stands in for what Setup (Model, Data, Connect) will produce from M1 on.

use roadrunner_nitro::fit::predict::{PredPoint, Prediction};
use roadrunner_nitro::fit::{Measurement, Noise, ObservableDef, ParamDef, Problem, ProblemDef, Scale};

pub const MODEL: &str = "model two_step
    compartment C = 1
    species S1 in C, S2 in C
    J1: S1 -> S2; k1*S1
    J2: S2 -> ; k2*S2
    S1 = 10; S2 = 0
    k1 = 1; k2 = 1
end";

const TRUE_K: [f64; 2] = [0.4, 0.25];
const NOISE_SD: f64 = 0.2;
const DATA_TIMES: [f64; 13] = [0.0, 0.5, 1.0, 1.5, 2.0, 3.0, 4.0, 5.0, 6.0, 8.0, 10.0, 12.0, 15.0];
const CURVE_END: f64 = 15.0;
const CURVE_POINTS: usize = 151;
const CONDITION: &str = "c1";

/// The measured points of one quantity: its name and (time, value) pairs.
#[derive(Clone, Debug)]
pub struct Observed {
    pub name: String,
    pub points: Vec<[f64; 2]>,
}

pub struct Demo {
    pub antimony: String,
    pub def: ProblemDef,
    /// Shared with fit jobs on worker threads.
    pub problem: std::sync::Arc<Problem>,
    /// The measured quantities, in the order of `outputs` and of the curves.
    pub observed: Vec<Observed>,
    /// Model symbols plotted as curves (here the same as the measured quantities).
    pub outputs: Vec<String>,
    curve: Prediction,
    curve_times: Vec<f64>,
}

impl Demo {
    pub fn new() -> Result<Demo, String> {
        let sbml = crate::antimony_to_sbml(MODEL)?;
        let outputs: Vec<String> = vec!["S1".into(), "S2".into()];
        let par = |id: &str| ParamDef { id: id.into(), scale: Scale::Log10, lb: 1e-3, ub: 1e2, nominal: 1.0, estimate: true, prior: None };
        let obs = |s: &str| ObservableDef { id: format!("obs_{s}"), formula: s.into(), noise_formula: format!("{NOISE_SD}"),
                                          noise: Noise::Normal, transform: Scale::Lin };
        let mut def = ProblemDef {
            sbml,
            params: vec![par("k1"), par("k2")],
            conditions: vec![(CONDITION.into(), vec![])],
            observables: outputs.iter().map(|s| obs(s)).collect(),
            ..Default::default()
        };

        // Simulated data: the model at the true values, plus seeded noise.
        let truth_points: Vec<PredPoint> = outputs.iter()
            .flat_map(|o| DATA_TIMES.iter().map(move |&t| PredPoint { condition: CONDITION.into(), preeq: String::new(), output: o.clone(), time: t }))
            .collect();
        let truth = Prediction::new(&def, &[], &truth_points, 1e-8, 1e-12)?;
        let theta_true: Vec<f64> = TRUE_K.iter().map(|k| k.log10()).collect();
        let clean = truth.values(&theta_true)?;
        let mut rng = Gauss::new(20261204);
        let mut observed: Vec<Observed> = outputs.iter().map(|o| Observed { name: o.clone(), points: vec![] }).collect();
        for (pt, y) in truth_points.iter().zip(clean) {
            let v = y + NOISE_SD * rng.next();
            def.measurements.push(Measurement { condition: CONDITION.into(), observable: format!("obs_{}", pt.output), time: pt.time, value: v, ..Default::default() });
            let i = outputs.iter().position(|o| *o == pt.output).unwrap();
            observed[i].points.push([pt.time, v]);
        }

        let problem = std::sync::Arc::new(Problem::new(def.clone())?);
        let curve_times: Vec<f64> = (0..CURVE_POINTS).map(|i| CURVE_END * i as f64 / (CURVE_POINTS - 1) as f64).collect();
        let curve_points: Vec<PredPoint> = outputs.iter()
            .flat_map(|o| curve_times.iter().map(move |&t| PredPoint { condition: CONDITION.into(), preeq: String::new(), output: o.clone(), time: t }))
            .collect();
        let curve = Prediction::new(&def, &[], &curve_points, 1e-8, 1e-12)?;
        Ok(Demo { antimony: MODEL.into(), def, problem, observed, outputs, curve, curve_times })
    }

    /// Model curves at theta (free parameters on their scales), one per output.
    pub fn curves(&self, theta: &[f64]) -> Result<Vec<Vec<[f64; 2]>>, String> {
        let v = self.curve.values(theta)?;
        let n = self.curve_times.len();
        Ok((0..self.outputs.len()).map(|k| self.curve_times.iter().zip(&v[k * n..(k + 1) * n]).map(|(&t, &y)| [t, y]).collect()).collect())
    }

    /// Residuals (data minus model) at theta, one series of (time, residual) per output.
    pub fn residuals(&self, theta: &[f64]) -> Result<Vec<Vec<[f64; 2]>>, String> {
        let (y, _sigma) = self.problem.predict(theta)?;
        let mut out = vec![vec![]; self.outputs.len()];
        for (m, yi) in self.def.measurements.iter().zip(y) {
            if let Some(k) = self.outputs.iter().position(|o| format!("obs_{o}") == m.observable) {
                out[k].push([m.time, m.value - yi]);
            }
        }
        Ok(out)
    }

    /// Free parameter ids, with their bounds and start values in model units.
    pub fn params(&self) -> Vec<(String, f64, f64, f64)> {
        self.def.params.iter().filter(|p| p.estimate).map(|p| (p.id.clone(), p.lb, p.ub, p.nominal)).collect()
    }

    pub fn n_measurements(&self) -> usize { self.def.measurements.len() }
}

/// Seeded standard normal draws (xorshift64* + Box-Muller): deterministic demo data.
struct Gauss { s: u64, spare: Option<f64> }

impl Gauss {
    fn new(seed: u64) -> Gauss { Gauss { s: seed.max(1), spare: None } }
    fn unif(&mut self) -> f64 {
        self.s ^= self.s >> 12;
        self.s ^= self.s << 25;
        self.s ^= self.s >> 27;
        ((self.s.wrapping_mul(0x2545F4914F6CDD1D) >> 11) as f64 + 0.5) / (1u64 << 53) as f64
    }
    fn next(&mut self) -> f64 {
        if let Some(z) = self.spare.take() { return z; }
        let (u, v) = (self.unif(), self.unif());
        let r = (-2.0 * u.ln()).sqrt();
        let a = std::f64::consts::TAU * v;
        self.spare = Some(r * a.sin());
        r * a.cos()
    }
}
