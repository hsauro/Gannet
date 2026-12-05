//! What the screens need to know about a model: its species, the parameters that can be estimated, and a quick
//! time-course simulation.

use roadrunner_nitro::rr::RoadRunner;

/// The model text is SBML rather than Antimony.
pub fn is_sbml(text: &str) -> bool { text.trim_start().starts_with('<') }

/// A model read from Antimony (or SBML).
#[derive(Clone, Debug)]
pub struct ModelInfo {
    pub sbml: String,
    /// Floating species, then boundary species: (id, initial value).
    pub species: Vec<(String, f64)>,
    /// Global parameters that can be estimated (not set by a rule, an event or an initial assignment): (id, value).
    pub params: Vec<(String, f64)>,
    pub compartments: Vec<(String, f64)>,
}

impl ModelInfo {
    /// A model from Antimony text, or from SBML (text starting with '<', as a PEtab import brings).
    pub fn from_antimony(text: &str) -> Result<ModelInfo, String> {
        if text.trim().is_empty() { return Err("The model is empty.".into()); }
        let sbml = if is_sbml(text) { text.to_string() } else { crate::antimony_to_sbml(text)? };
        let (_, info) = roadrunner_nitro::sbml::from_sbml(&sbml).map_err(|e| e.to_string())?;
        let val = |id: &String| info.values.get(id).copied().unwrap_or(f64::NAN);
        let fixed = |id: &String| info.changing.contains(id) || info.ia.iter().any(|(s, _)| s == id);
        let species = info.ids[0].iter().chain(&info.ids[1]).map(|s| (s.clone(), val(s))).collect();
        let params = info.ids[2].iter().filter(|p| !fixed(p)).map(|p| (p.clone(), val(p))).collect();
        let compartments = info.ids[3].iter().map(|c| (c.clone(), val(c))).collect();
        Ok(ModelInfo { sbml, species, params, compartments })
    }

    pub fn species_ids(&self) -> Vec<String> { self.species.iter().map(|s| s.0.clone()).collect() }
    /// Every species, parameter and compartment id (what a formula may refer to).
    pub fn symbols(&self) -> Vec<String> {
        self.species.iter().chain(&self.params).chain(&self.compartments).map(|s| s.0.clone()).collect()
    }
    pub fn param_ids(&self) -> Vec<String> { self.params.iter().map(|s| s.0.clone()).collect() }
    /// What an Input column or a condition can set: parameters, species (initial values) and compartments, with
    /// a description for the drop-downs.
    pub fn settable(&self) -> Vec<(String, String)> {
        let mut v: Vec<(String, String)> = self.params.iter().map(|p| (p.0.clone(), format!("{} (parameter)", p.0))).collect();
        v.extend(self.species.iter().map(|s| (s.0.clone(), format!("{}, starting amount", s.0))));
        v.extend(self.compartments.iter().map(|c| (c.0.clone(), format!("{} (compartment size)", c.0))));
        v
    }
    /// The model value of a parameter, species or compartment.
    pub fn value_of(&self, id: &str) -> Option<f64> {
        self.params.iter().chain(&self.species).chain(&self.compartments).find(|x| x.0 == id).map(|x| x.1)
    }
    pub fn param_value(&self, id: &str) -> Option<f64> { self.params.iter().find(|p| p.0 == id).map(|p| p.1) }

    /// Species concentrations over [0, end] at `points` times: (times, one series per species).
    pub fn simulate(&self, end: f64, points: usize) -> Result<(Vec<f64>, Vec<(String, Vec<f64>)>), String> {
        let mut rr = RoadRunner::new();
        rr.load_sbml(&self.sbml, None)?;
        let ids = self.species_ids();
        let mut sel = vec!["time".to_string()];
        sel.extend(ids.iter().map(|s| format!("[{s}]")));
        rr.set_selections(&sel)?;
        (rr.start, rr.end, rr.points) = (0.0, end, points.max(2));
        let m = rr.simulate()?;
        let times = (0..m.nr).map(|i| m.get(i, 0)).collect();
        let cols = ids.into_iter().enumerate().map(|(k, id)| (id, (0..m.nr).map(|i| m.get(i, k + 1)).collect())).collect();
        Ok((times, cols))
    }
}
