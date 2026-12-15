# Gannet

Gannet is a desktop program for fitting models of biochemical networks to experimental data, and for finding
out how far the answer can be trusted. You write or open a model in Antimony (or SBML), bring in your
measurements, and Gannet estimates the parameters, tells you which ones the data actually determine, and shows
the uncertainty around the fitted curves and predictions.

It is built for two kinds of user at once: a newcomer can get a first fit in a few clicks, guided by plain-language
verdicts, while an experienced modeller has profile likelihoods, several bootstraps, priors, model comparison and
PEtab exchange to hand. The simulation and fitting engine is
[libroadrunner_nitro](https://github.com/hsauro/libroadrunner_nitro).

![Gannet's Fit workspace](docs/images/gannet.png)

## What it does

### Setting up a fit

- **Model.** Write the model in Antimony in the built-in editor, or open an Antimony or SBML file. Errors are
  shown as you type, and a quick simulation shows what the model does before you fit anything.
- **Data.** Import a CSV or tab-separated file, or paste a table. Gannet guesses what each column is (time, a
  measured quantity, an input such as a dose, a group, a standard deviation) and you can correct it.
- **Connecting data to model.** Columns named like the model's quantities connect themselves. A column can also
  be a quantity times a scale factor, plus a background, or an expression (S1 + S2), which covers data in
  arbitrary units such as blots, plates and fluorescence.
- **Experiments.** Several data sets, groups that differ in a parameter, conditions per data set (a dose, an
  initial amount, or "unknown: estimate it"), changes during a run such as a washout, and systems that had
  settled somewhere else before the experiment started.
- **Measurement error.** From a column of standard deviations, or estimated: constant, proportional or combined,
  relative to the data, or robust to outliers. Data can be compared on a log scale.

### Fitting

- **Multistart fits** with any number of starts, and a plot showing whether the starts agree on the best fit.
- **Local optimizers:** trust-region least squares, Levenberg-Marquardt, L-BFGS-B and Nelder-Mead.
  **Global searches** before the local fit: particle swarm, differential evolution and SHADE.
- **Suggest** picks the parameters worth estimating from the data you have; ranges, log scales and starting
  values are set in one grid.
- **Priors** on any parameter, for what you already know from other measurements.
- **Results** in plain words: every estimate with its 95% interval and a verdict (well determined, poorly
  determined, lower or upper limit only, not determined), plus the statistics (AIC, AICc, BIC, fit quality per
  data set) and correlations.

### How sure is the answer?

- **Profile likelihoods** for every parameter, the most reliable intervals, which show plainly when the data do
  not bound a parameter on one side.
- **Bootstrap**, in three kinds (parametric, residual and resampled), with one or more starts per replicate. The
  results show as histograms, as a scatter of any two parameters, or as a grid of all pairs (a corner plot).
- **Confidence and prediction bands** around the fitted curves, from the Fisher information or the bootstrap,
  with or without the measurement noise.
- **Predict** a new experiment, run longer or at a new dose, with its 95% band.

### More than one model

- **Alternative models** of the same data, as edits of the base model or as separate models, fitted side by
  side and compared by AICc weights, likelihood-ratio tests for nested models, and a bootstrap of the choice.
- **Ensemble predictions** that average the models by their weights, with a band that includes the
  disagreement between them.
- **Model search** over switches (reactions or parameters turned on or off) for the simplest model the data
  support.

### Sharing results

- **Projects** are saved as a single file, and every fit is kept so you can compare runs or reuse one as a start.
- **Reports** as a one-page HTML file with the estimates, statistics and plots, and a report of a model
  comparison.
- **Any plot** can be saved as a vector PDF or a high-resolution PNG, on white, ready for a paper or slides:
  right-click the plot.
- **PEtab** import and export (v1 and v2 import), for exchanging problems with pyPESTO, AMICI, Data2Dynamics
  and other PEtab tools.

### Finding your way

- A start page with examples, a setup rail that says what each step is for, and step-by-step guides
  ("I want to...") that can be turned off.
- A command palette (Ctrl+K) that reaches every action.
- Four themes: Slate, Charcoal, Frost and Paper.
- A cookbook of tested recipes, `docs/manual/recipes.pdf`, from a first fit to model comparison.

## Building and running

Gannet is written in Rust with [egui](https://github.com/emilk/egui). It uses the engine from a local checkout of
libroadrunner_nitro next to this folder (`../libroadrunner_nitro`).

```
cargo run -p gannet --release      # builds and starts target/release/gannet
```

A debug build (`cargo run -p gannet`) also works; the engine is optimised even then.

## Layout

| Path | Contents |
|------|----------|
| `crates/calib-core` | Everything except drawing: the project, the compiler to the engine's problem, fits, uncertainty, model comparison, PEtab, reports |
| `crates/calib-ui` | The screens, drawn into an area the host program provides, so they can also be embedded in another egui app |
| `app` | Gannet itself: the window, File menu, themes and model editor (program `gannet`) |
| `docs/manual` | The cookbook (`recipes.tex`, `recipes.pdf`) and its figures |
| `docs/examples` | Example models and data, with the scripts that made them |
| `docs/usability` | Tasks and example files for usability sessions |

Specification: https://claude.ai/artifact/2UWUxfYeeVFwfM7epAp32E
