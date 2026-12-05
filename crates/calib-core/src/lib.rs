//! Model calibration core: everything except drawing.
//!
//! M0 holds a built-in demo problem ([`demo`]) and the background fit runner ([`job`]). The project
//! model and the compiler from data sets and connections to the engine's `ProblemDef` come in M1.

pub mod demo;
pub mod job;

pub use demo::{Demo, Observed};
pub use job::{Effort, FitEvent, FitJob, FitSummary, Progress};

/// Antimony text to SBML, with the parser's messages as the error.
pub fn antimony_to_sbml(source: &str) -> Result<String, String> {
    let loaded = antimony::parse(source);
    if loaded.has_errors() {
        return Err(loaded.diagnostics.to_string());
    }
    Ok(antimony::sbml::write_sbml(&loaded.document))
}
