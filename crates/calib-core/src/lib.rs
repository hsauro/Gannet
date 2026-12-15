//! Model calibration core: everything except drawing.
//!
//! - [`model`]: what the screens need from an Antimony model.
//! - [`data`]: data sets, column roles and role guessing.
//! - [`project`]: the saved project (model, data, connections, parameter settings).
//! - [`compile`]: project to the engine's fitting problem, the Setup checks, verdicts and Suggest.
//! - [`job`]: multistart fits on background threads.
//! - [`demo`]: the example project.

pub mod alternatives;
pub mod compile;
pub mod data;
pub mod demo;
pub mod job;
pub mod model;
pub mod petab;
pub mod project;
pub mod report;
pub mod tables;
pub mod uncertainty;

pub use compile::{Axis, Compiled, FitStats, FreeParam, SeriesStats, Issue, Level, ParamKind, Quick, RunInfo, Step, Verdict, VerdictKind, Suggestion, check, compile, condition_summaries, guess_scales, suggest, suggest_pick, value_in_name};
pub use data::{Column, CondSetting, TimedChange, Dataset, GroupSetting, Measure, NoiseChoice, ReadOut, Role, StartChoice};
pub use job::{Effort, FitConfig, cores, default_threads, method_label, status_text, FitEvent, FitJob, FitSummary, Progress, Task};
pub use alternatives::{AltProject, Alternative, Comparison, Edit, EnsembleCurve, Member, ModelFit, Ranked, Search, SearchMethod, SearchSetup, Tried, ChoiceBoot, Lrt, NestedFit, alt_project, nested_tests, bootstrap_choice, bootstrap_models, candidate_alternative, compare, ensemble_predict, ensemble_summary};
pub use model::ModelInfo;
pub use project::{FitSettings, GlobalSearch, LocalMethod, ParamSetting, PriorKind, PriorSetting, Project, RunRecord};
pub use uncertainty::{Band, BootKind, BootResult, PredCurve, ProfileResult};

/// A number for a table cell: 4 significant digits, scientific outside 1e-3..1e5.
/// The engine's version (libroadrunner_nitro), as built in: for the About box.
pub fn engine_version() -> &'static str { roadrunner_nitro::version_str() }

pub fn num(v: f64) -> String {
    if !v.is_finite() { return "-".into(); }
    let a = v.abs();
    if a == 0.0 { return "0".into(); }
    if !(1e-3..1e5).contains(&a) { return format!("{v:.3e}"); }
    let digits = (3 - a.log10().floor() as i32).max(0) as usize;
    let s = format!("{v:.digits$}");
    if s.contains('.') { s.trim_end_matches('0').trim_end_matches('.').to_string() } else { s }
}

/// Antimony text to SBML, with the parser's messages as the error.
pub fn antimony_to_sbml(source: &str) -> Result<String, String> {
    let loaded = antimony::parse(source);
    if loaded.has_errors() {
        return Err(loaded.diagnostics.to_string());
    }
    Ok(antimony::sbml::write_sbml(&loaded.document))
}
