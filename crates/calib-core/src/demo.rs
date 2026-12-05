//! Example projects, built through the same path as a user's project.
//!
//! - [`example_project`]: a two-step decay model, S1 -> S2 -> (nothing), and one time course of S1 and S2
//!   simulated at k1 = 0.4, k2 = 0.25 with Gaussian noise (sd 0.2). Level 0.
//! - [`example_dose_response`]: a receptor activated by a ligand L. A dose response of Rp read at steady state
//!   (L is an Input; errors from a column; runs start at rest without ligand), and a time course of Rp after
//!   L = 10 is added (a condition on the data set). Simulated at kon = 2, Km = 5, koff = 0.5. Levels 1 and 2.
//!
//! The models start away from the true values, so a fit has something to do.

use crate::data::{CondSetting, Dataset};
use crate::model::ModelInfo;
use crate::project::Project;
use roadrunner_nitro::rr::RoadRunner;

pub const MODEL: &str = "// Two-step decay: S1 -> S2 -> (degraded)
model two_step
    compartment C = 1
    species S1 in C, S2 in C
    J1: S1 -> S2; k1*S1
    J2: S2 -> ; k2*S2
    S1 = 10; S2 = 0
    k1 = 1; k2 = 1
end
";

pub const RECEPTOR: &str = "// A receptor R activated by a ligand L (a parameter: the dose)
model receptor
    compartment C = 1
    species R in C, Rp in C
    J1: R -> Rp; kon*L/(Km + L)*R
    J2: Rp -> R; koff*Rp
    R = 1; Rp = 0
    L = 0
    kon = 1; Km = 1; koff = 1
end
";

const TIMES: [f64; 13] = [0.0, 0.5, 1.0, 1.5, 2.0, 3.0, 4.0, 5.0, 6.0, 8.0, 10.0, 12.0, 15.0];

fn simulate(model: &str, sel: &[&str], times: &[f64]) -> Result<Vec<Vec<f64>>, String> {
    let info = ModelInfo::from_antimony(model)?;
    let mut rr = RoadRunner::new();
    rr.load_sbml(&info.sbml, None)?;
    let mut s = vec!["time".to_string()];
    s.extend(sel.iter().map(|x| format!("[{x}]")));
    rr.set_selections(&s)?;
    rr.times = Some(times.to_vec());
    let m = rr.simulate()?;
    Ok((0..m.nr).map(|i| (0..m.nc).map(|j| m.get(i, j)).collect()).collect())
}

fn project(model: &str, tables: Vec<(String, &str)>) -> Result<Project, String> {
    let info = ModelInfo::from_antimony(model)?;
    let mut p = Project::new();
    p.model = model.into();
    for (csv, name) in tables {
        let mut d = Dataset::parse(&csv, name, "example")?;
        d.guess_roles(&info.species_ids(), &info.param_ids());
        p.datasets.push(d);
    }
    p.sync_params(&info);
    Ok(p)
}

pub fn example_project() -> Result<Project, String> {
    let rows = simulate(&MODEL.replace("k1 = 1; k2 = 1", "k1 = 0.4; k2 = 0.25"), &["S1", "S2"], &TIMES)?;
    let mut g = Gauss::new(20261204);
    let mut csv = String::from("time,S1,S2\n");
    for r in rows { csv += &format!("{},{:.4},{:.4}\n", r[0], r[1] + 0.2 * g.next(), r[2] + 0.2 * g.next()); }
    project(MODEL, vec![(csv, "Time course")])
}

pub fn example_dose_response() -> Result<Project, String> {
    let (kon, km, koff) = (2.0, 5.0, 0.5);
    let mut g = Gauss::new(7);
    let mut dose = String::from("L,Rp,Rp_sd\n");
    for l in [0.1, 0.3, 1.0, 3.0, 10.0, 30.0, 100.0] {
        let a = kon * l / (km + l);
        dose += &format!("{l},{:.4},0.02\n", a / (a + koff) + 0.02 * g.next());
    }
    let truth = RECEPTOR.replace("L = 0", "L = 10").replace("kon = 1; Km = 1; koff = 1", "kon = 2; Km = 5; koff = 0.5");
    let times = [0.0, 0.25, 0.5, 1.0, 1.5, 2.0, 3.0, 4.0, 6.0, 8.0, 12.0];
    let mut tc = String::from("time,Rp\n");
    for r in simulate(&truth, &["Rp"], &times)? { tc += &format!("{},{:.4}\n", r[0], r[1] + 0.03 * g.next()); }
    let mut p = project(RECEPTOR, vec![(dose, "Dose response"), (tc, "Time course, L = 10")])?;
    p.datasets[1].conditions.push(CondSetting::known("L", 10.0));
    let info = ModelInfo::from_antimony(RECEPTOR)?;
    p.sync_params(&info);
    Ok(p)
}

/// Seeded standard normal draws (xorshift64* + Box-Muller): deterministic example data.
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
