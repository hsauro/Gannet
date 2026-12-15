# Gannet

A desktop GUI for model calibration: fitting Antimony models to experimental data, built on
[libroadrunner_nitro](../libroadrunner_nitro) with egui and egui-elegance. It is
designed to be easy for novices and complete for experienced modellers, and to be
embeddable later in Hwacha.

Specification: https://claude.ai/artifact/2UWUxfYeeVFwfM7epAp32E

## Layout

| Path | Contents |
|------|----------|
| `crates/calib-core` | No UI: demo problem (M0), fit job runner; later the project model and the compiler to the engine's `ProblemDef` |
| `crates/calib-ui` | The calibration screens, drawn into a `Ui` the host provides |
| `app` | Gannet, the standalone app: window, Setup / Fit switch, theme (program `gannet`) |

The engine is used from the local checkout at `../libroadrunner_nitro` (a path
dependency). egui 0.37, egui-elegance 0.21 and egui_plot 0.38 match Hwacha.

## Build and run

```
cargo run -p gannet            # debug build (dependencies optimised)
cargo run -p gannet --release  # target/release/gannet.exe
```

## Status

M1 (level 0, end to end): Setup with Model (editor, errors, quick simulation),
Data (CSV/TSV import or paste, roles guessed per column) and Connect data to model
("Column S1 is S1", errors from a column or estimated); the Fit workspace with the
parameter grid and its tools (Suggest, Set ranges, Use fitted as new start, ...),
Quick/Thorough/Very thorough fits on worker threads, fit and residual plots,
Fisher-based verdicts; projects saved as one `.calib` JSON file. File > Open
example loads a complete project.

M2 (levels 1 to 3): Input and Group columns (each distinct value is a run);
conditions per data set ("same as the model", Change..., "unknown - estimate
it") and per group; identical conditions merged so they share one simulation;
"Before each run the system ... Values are read ..." (from the model's initial
values, at rest with the inputs at 0, at rest under the run's conditions, or from
a later start; at each time, at a fixed time, or at steady state); all
measurement-error choices (from a column, estimated constant / proportional /
combined, relative to the data with a weight multiplier, robust); each data set's
share of the total error; dose-response plots on a log axis. File > Open example:
dose response shows these.

M3 (level 4 and uncertainty): a column can be its quantity exactly, times a scale
factor, times a scale factor plus a background (per data set or shared by column
name), or an expression (S1 + S2); data can be compared on a log scale. Results
gain correlation notes and the correlation matrix; Uncertainty runs profile
likelihoods (their verdicts replace the quick ones) and the bootstrap (parametric
or resampled, with histograms); Predict extends a run in time or to a new dose
with a 95% band from the Fisher information or the bootstrap; Runs keeps every
fit (saved with the project) to compare or reuse as start values; Save report
writes a one-page HTML report with inline plots.

M4 (expert features): File > Import PEtab (v1 or v2; the model stays SBML, and
anything that does not map onto the screens is listed) and Export PEtab (v1
tables, model and YAML of the problem as built); the PEtab view shows those tables
read-only; the command palette (Ctrl+K or Ctrl+Shift+P, or the Commands button)
reaches every action, the host's included (open, save, examples, PEtab, themes).
