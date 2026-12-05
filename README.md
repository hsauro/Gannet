# Model Calibration

A desktop GUI for fitting Antimony models to experimental data, built on
[libroadrunner_nitro](../libroadrunner_nitro) with egui and egui-elegance. It is
designed to be easy for novices and complete for experienced modellers, and to be
embeddable later in Hwacha.

Specification: https://claude.ai/artifact/2UWUxfYeeVFwfM7epAp32E

## Layout

| Path | Contents |
|------|----------|
| `crates/calib-core` | No UI: demo problem (M0), fit job runner; later the project model and the compiler to the engine's `ProblemDef` |
| `crates/calib-ui` | The calibration screens, drawn into a `Ui` the host provides |
| `app` | Standalone shell: window, Setup / Fit switch, theme |

The engine is used from the local checkout at `../libroadrunner_nitro` (a path
dependency). egui 0.37, egui-elegance 0.21 and egui_plot 0.38 match Hwacha.

## Build and run

```
cargo run -p calib-app            # debug build (dependencies optimised)
cargo run -p calib-app --release
```

## Status

M1 (level 0, end to end): Setup with Model (editor, errors, quick simulation),
Data (CSV/TSV import or paste, roles guessed per column) and Connect data to model
("Column S1 is S1", errors from a column or estimated); the Fit workspace with the
parameter grid and its tools (Suggest, Set ranges, Use fitted as new start, ...),
Quick/Thorough/Very thorough fits on worker threads, fit and residual plots,
Fisher-based verdicts; projects saved as one `.calib` JSON file. File > Open
example loads a complete project.
