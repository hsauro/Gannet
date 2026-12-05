//! Model calibration core: everything except drawing.
//!
//! - [`model`]: what the screens need from an Antimony model.
//! - [`data`]: data sets, column roles and role guessing.
//! - [`project`]: the saved project (model, data, connections, parameter settings).
//! - [`compile`]: project to the engine's fitting problem, the Setup checks, verdicts and Suggest.
//! - [`job`]: multistart fits on background threads.
//! - [`demo`]: the example project.

pub mod compile;
pub mod data;
pub mod demo;
pub mod job;
pub mod model;
pub mod project;

pub use compile::{Axis, Compiled, FreeParam, Issue, Level, ParamKind, Step, Verdict, VerdictKind, check, compile, condition_summaries, suggest};
pub use data::{Column, CondSetting, Dataset, GroupSetting, NoiseChoice, ReadOut, Role, StartChoice};
pub use job::{Effort, FitEvent, FitJob, FitSummary, Progress};
pub use model::ModelInfo;
pub use project::{ParamSetting, Project};

/// Antimony text to SBML, with the parser's messages as the error.
pub fn antimony_to_sbml(source: &str) -> Result<String, String> {
    let loaded = antimony::parse(source);
    if loaded.has_errors() {
        return Err(loaded.diagnostics.to_string());
    }
    Ok(antimony::sbml::write_sbml(&loaded.document))
}
