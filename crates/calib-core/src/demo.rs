//! The example project: a two-step decay model, S1 -> S2 -> (nothing), and one data set of S1 and S2 time
//! courses simulated at k1 = 0.4, k2 = 0.25 with Gaussian noise (sd 0.2, fixed seed). The model starts at
//! k1 = k2 = 1, so a fit has something to do. It goes through the same path as a user's project.

use crate::data::Dataset;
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

const TIMES: [f64; 13] = [0.0, 0.5, 1.0, 1.5, 2.0, 3.0, 4.0, 5.0, 6.0, 8.0, 10.0, 12.0, 15.0];

pub fn example_project() -> Result<Project, String> {
    let truth = ModelInfo::from_antimony(&MODEL.replace("k1 = 1; k2 = 1", "k1 = 0.4; k2 = 0.25"))?;
    let mut rr = RoadRunner::new();
    rr.load_sbml(&truth.sbml, None)?;
    rr.set_selections(&["time".into(), "[S1]".into(), "[S2]".into()])?;
    rr.times = Some(TIMES.to_vec());
    let m = rr.simulate()?;
    let mut g = Gauss::new(20261204);
    let mut csv = String::from("time,S1,S2\n");
    for i in 0..m.nr {
        csv += &format!("{},{:.4},{:.4}\n", m.get(i, 0), m.get(i, 1) + 0.2 * g.next(), m.get(i, 2) + 0.2 * g.next());
    }
    let info = ModelInfo::from_antimony(MODEL)?;
    let mut d = Dataset::parse(&csv, "Time course", "example")?;
    d.guess_roles(&info.species_ids());
    let mut p = Project::new();
    p.model = MODEL.into();
    p.datasets.push(d);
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
