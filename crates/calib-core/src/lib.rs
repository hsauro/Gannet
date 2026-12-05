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
pub mod petab;
pub mod project;
pub mod report;
pub mod uncertainty;

pub use compile::{Axis, Compiled, FitStats, FreeParam, SeriesStats, Issue, Level, ParamKind, Quick, RunInfo, Step, Verdict, VerdictKind, check, compile, condition_summaries, suggest};
pub use data::{Column, CondSetting, Dataset, GroupSetting, Measure, NoiseChoice, ReadOut, Role, StartChoice};
pub use job::{Effort, FitConfig, cores, default_threads, method_label, status_text, FitEvent, FitJob, FitSummary, Progress, Task};
pub use model::ModelInfo;
pub use project::{FitSettings, GlobalSearch, LocalMethod, ParamSetting, Project, RunRecord};
pub use uncertainty::{Band, BootResult, PredCurve, ProfileResult};

/// Antimony text to SBML, with the parser's messages as the error.
pub fn antimony_to_sbml(source: &str) -> Result<String, String> {
    let loaded = antimony::parse(source);
    if loaded.has_errors() {
        return Err(loaded.diagnostics.to_string());
    }
    Ok(antimony::sbml::write_sbml(&loaded.document))
}
