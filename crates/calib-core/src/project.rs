//! The project: model text, data sets with their column roles and connections, and parameter settings. Saved as
//! one JSON file (.calib) that holds everything, so a project moves between machines as one file.

use crate::data::Dataset;
use crate::model::ModelInfo;
use serde::{Deserialize, Serialize};

pub const FORMAT: u32 = 1;

/// A model parameter's setting in the parameter grid. Values are in model units.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ParamSetting {
    pub id: String,
    pub estimate: bool,
    pub start: f64,
    pub lower: f64,
    pub upper: f64,
    /// The optimizer works in log10 (needs lower > 0).
    pub log: bool,
}

impl ParamSetting {
    /// Defaults for a model value: range value / 100 to value x 100 on log10; not estimated.
    pub fn default_for(id: &str, value: f64) -> ParamSetting {
        if value > 0.0 {
            ParamSetting { id: id.into(), estimate: false, start: value, lower: value / 100.0, upper: value * 100.0, log: true }
        } else {
            // 0 or negative: no usable default range; the grid flags it.
            ParamSetting { id: id.into(), estimate: false, start: value, lower: value, upper: value, log: false }
        }
    }
    /// A range the optimizer can use.
    pub fn range_ok(&self) -> bool {
        self.lower.is_finite() && self.upper.is_finite() && self.lower < self.upper && (!self.log || self.lower > 0.0)
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Project {
    pub format: u32,
    pub model: String,
    pub datasets: Vec<Dataset>,
    pub params: Vec<ParamSetting>,
    /// Fit effort: 0 quick, 1 thorough, 2 very thorough.
    #[serde(default)]
    pub effort: usize,
}

impl Project {
    pub fn new() -> Project { Project { format: FORMAT, effort: 1, ..Default::default() } }

    pub fn to_json(&self) -> Result<String, String> { serde_json::to_string_pretty(self).map_err(|e| e.to_string()) }

    pub fn from_json(text: &str) -> Result<Project, String> {
        let p: Project = serde_json::from_str(text).map_err(|e| format!("Not a calibration project: {e}"))?;
        if p.format > FORMAT { return Err(format!("This project was saved by a newer version (format {}).", p.format)); }
        Ok(p)
    }

    /// Bring the parameter settings in line with the model: add new parameters with defaults, drop vanished
    /// ones, and keep the user's settings for the rest.
    pub fn sync_params(&mut self, info: &ModelInfo) {
        let old = std::mem::take(&mut self.params);
        self.params = info.params.iter().map(|(id, v)| old.iter().find(|p| &p.id == id).cloned()
            .unwrap_or_else(|| ParamSetting::default_for(id, *v))).collect();
    }

    pub fn param(&self, id: &str) -> Option<&ParamSetting> { self.params.iter().find(|p| p.id == id) }

    /// Data sets ticked for the fit.
    pub fn enabled(&self) -> impl Iterator<Item = (usize, &Dataset)> { self.datasets.iter().enumerate().filter(|(_, d)| d.enabled) }
}
