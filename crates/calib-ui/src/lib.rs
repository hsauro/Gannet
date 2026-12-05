//! Model calibration screens, drawn into a `Ui` the host gives them (the standalone app now, Hwacha later).
//!
//! [`Calibration`] owns the project and switches between Setup (Model, Data, Connect data to model) and the Fit
//! workspace. The host supplies the model editor, so Hwacha can use its own.

mod fit;
mod plots;
mod setup;

use calib_core::{Compiled, Issue, Level, ModelInfo, Project, Step};
use elegance::SegmentedControl;
use std::sync::Arc;

/// The model editor the host provides: draw it into the Ui, edit the text, return true if it changed.
pub type Editor<'a> = &'a mut dyn FnMut(&mut egui::Ui, &mut String) -> bool;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode { Setup, Fit }

pub struct Calibration {
    project: Project,
    /// Bumped on every edit of the project.
    rev: u64,
    saved_rev: u64,
    info: Result<ModelInfo, String>,
    info_for: String,
    issues: Vec<Issue>,
    issues_rev: u64,
    /// The project compiled at `compiled.0` (None: not yet, or Setup has errors).
    compiled: Option<(u64, Result<Arc<Compiled>, String>)>,
    mode: Mode,
    setup: setup::Setup,
    fit: fit::FitWorkspace,
}

impl Default for Calibration {
    fn default() -> Self { Self::new(Project::new()) }
}

impl Calibration {
    pub fn new(project: Project) -> Self {
        let mut c = Calibration {
            project, rev: 1, saved_rev: 1, info: Err(String::new()), info_for: "\u{0}".into(), issues: vec![], issues_rev: 0,
            compiled: None, mode: Mode::Setup, setup: setup::Setup::default(), fit: fit::FitWorkspace::default(),
        };
        c.refresh();
        c.saved_rev = c.rev;
        if c.issues.iter().all(|i| i.level < Level::Error || i.step == Step::Fit) && !c.project.datasets.is_empty() { c.mode = Mode::Fit; }
        c
    }

    pub fn project(&self) -> &Project { &self.project }
    /// Replace the project (New, Open): all screens start afresh.
    pub fn set_project(&mut self, project: Project) { *self = Calibration::new(project); }
    pub fn is_dirty(&self) -> bool { self.rev != self.saved_rev }
    pub fn mark_saved(&mut self) { self.saved_rev = self.rev; }

    fn touch(&mut self) { self.rev += 1; }

    /// Re-read the model when its text changed; when the project changed, bring the parameter settings in line
    /// (new model parameters, unknown condition values) and redo the checks.
    fn refresh(&mut self) {
        if self.info_for != self.project.model {
            self.info = ModelInfo::from_antimony(&self.project.model);
            self.info_for = self.project.model.clone();
            if let Ok(info) = &self.info {
                let species = info.species_ids();
                for d in &mut self.project.datasets {
                    for c in d.columns.iter_mut().filter(|c| c.role == calib_core::Role::Measured && c.target.is_empty()) {
                        c.target = calib_core::data::match_species(&c.name, &species).unwrap_or_default();
                    }
                }
            }
            self.rev += 1;
        }
        if self.issues_rev != self.rev {
            if let Ok(info) = &self.info {
                let before = self.project.params.clone();
                self.project.sync_params(info);
                if before != self.project.params { self.rev += 1; }
            }
            self.issues = calib_core::check(&self.project, &self.info);
            self.issues_rev = self.rev;
        }
    }

    fn setup_ok(&self) -> bool {
        !self.issues.iter().any(|i| i.level == Level::Error && i.step != Step::Fit)
            && !matches!(&self.compiled, Some((r, Err(_))) if *r == self.rev)
    }

    /// The project compiled for the current revision. Recompiled only when no widget is being dragged, so a
    /// dragged start value does not recompile every frame (the last compiled problem serves meanwhile).
    fn compiled(&mut self, ctx: &egui::Context) -> Option<Result<Arc<Compiled>, String>> {
        if !self.setup_ok() { return None; }
        let fresh = self.compiled.as_ref().is_some_and(|c| c.0 == self.rev);
        if !fresh && (ctx.dragged_id().is_none() || self.compiled.is_none()) {
            if let Ok(info) = &self.info {
                self.compiled = Some((self.rev, calib_core::compile(&self.project, info).map(Arc::new)));
            }
        }
        self.compiled.as_ref().map(|c| c.1.clone())
    }

    /// Draw the calibration screens into `ui`. `editor` draws the model editor.
    pub fn show(&mut self, ui: &mut egui::Ui, editor: Editor) {
        self.refresh();
        let ok = self.setup_ok();
        if !ok { self.mode = Mode::Setup; }
        egui::Panel::top("calib_mode_bar").show(ui, |ui| {
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                let mut m = if self.mode == Mode::Setup { 0 } else { 1 };
                ui.add(SegmentedControl::new(&mut m, ["Setup", "Fit"]));
                self.mode = if m == 1 && ok { Mode::Fit } else { Mode::Setup };
                ui.add_space(12.0);
                if ok { ui.weak(self.summary_line()); }
                else { ui.colored_label(ui.visuals().warn_fg_color, "Fix the red items in Setup to open Fit."); }
            });
            ui.add_space(4.0);
        });
        let mut changed = false;
        match self.mode {
            Mode::Setup => {
                let compiled = self.compiled(ui.ctx());
                let shares = self.fit.shares();
                let cx = setup::SetupCtx { info: &self.info, issues: &self.issues, compiled, shares: &shares };
                changed = self.setup.show(ui, &mut self.project, cx, editor);
            }
            Mode::Fit => {
                let compiled = self.compiled(ui.ctx());
                if let Ok(info) = &self.info {
                    changed = self.fit.show(ui, &mut self.project, info, compiled, self.rev, &self.issues);
                }
            }
        }
        if changed { self.touch(); }
    }

    fn summary_line(&self) -> String {
        let sets = self.project.enabled().count();
        let n: usize = self.project.enabled().map(|(_, d)| d.n_values()).sum();
        let mut q: Vec<&str> = self.project.enabled().flat_map(|(_, d)| d.measured().map(|c| c.name.as_str())).collect();
        q.sort();
        q.dedup();
        let est = self.project.params.iter().filter(|p| p.estimate).count();
        format!("{sets} data set{} - {n} measurements - {} measured quantit{} - {est} parameter{} to estimate",
                if sets == 1 { "" } else { "s" }, q.len(), if q.len() == 1 { "y" } else { "ies" }, if est == 1 { "" } else { "s" })
    }
}

/// Series colours (Okabe-Ito order), readable on the dark and light elegance palettes.
pub fn series_color(i: usize, dark: bool) -> egui::Color32 {
    const DARK: [u32; 8] = [0x56B4E9, 0xE69F00, 0x009E73, 0xF0E442, 0xCC79A7, 0xD55E00, 0x7FA6FF, 0xBBBBBB];
    const LIGHT: [u32; 8] = [0x0072B2, 0xD55E00, 0x009E73, 0xB8860B, 0xCC79A7, 0x8B4513, 0x4B5FC8, 0x555555];
    let c = if dark { DARK } else { LIGHT }[i % 8];
    egui::Color32::from_rgb((c >> 16) as u8, (c >> 8) as u8, c as u8)
}

/// A number for a table cell: 4 significant digits, scientific outside 1e-3..1e5.
pub fn num(v: f64) -> String {
    if !v.is_finite() { return "-".into(); }
    let a = v.abs();
    if a == 0.0 { return "0".into(); }
    if !(1e-3..1e5).contains(&a) { return format!("{v:.3e}"); }
    let digits = (3 - a.log10().floor() as i32).max(0) as usize;
    let s = format!("{v:.digits$}");
    if s.contains('.') { s.trim_end_matches('0').trim_end_matches('.').to_string() } else { s }
}

/// Colour for a check level.
fn level_color(ui: &egui::Ui, l: Level) -> egui::Color32 {
    match l { Level::Error => ui.visuals().error_fg_color, Level::Warning => ui.visuals().warn_fg_color, Level::Note => ui.visuals().weak_text_color() }
}
