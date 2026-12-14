//! Model calibration screens, drawn into a `Ui` the host gives them (the standalone app now, Hwacha later).
//!
//! [`Calibration`] owns the project and switches between Setup (Model, Data, Connect data to model) and the Fit
//! workspace. The host supplies the model editor, so Hwacha can use its own.

mod alternatives;
mod export;
mod fit;
mod fit_detail;
mod fit_tabs;
mod guide;
mod lower_plot;
mod palette;
mod petab_view;
mod plots;
mod setup;

pub use fit::FitAction;

use calib_core::{Compiled, Issue, Level, ModelInfo, Project, Step};
use elegance::SegmentedControl;
use std::sync::Arc;

/// The model editor the host provides: draw it into the Ui, edit the text, return true if it changed.
pub type Editor<'a> = &'a mut dyn FnMut(&mut egui::Ui, &mut String) -> bool;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode { Setup, Fit, Petab, Alternatives }

pub struct Calibration {
    project: Project,
    /// Bumped on every edit of the project.
    rev: u64,
    saved_rev: u64,
    info: Result<ModelInfo, String>,
    info_for: String,
    issues: Vec<Issue>,
    /// Scale factors whose initial guess the program set (id, value): guessed again while the user leaves them.
    auto_scales: Vec<(String, f64)>,
    issues_rev: u64,
    /// The project compiled at `compiled.0` (None: not yet, or Setup has errors).
    compiled: Option<(u64, Result<Arc<Compiled>, String>)>,
    mode: Mode,
    setup: setup::Setup,
    fit: fit::FitWorkspace,
    alt: alternatives::AltScreen,
    palette: palette::Palette,
    petab_tab: usize,
    /// Notes to show once (a PEtab import's mapping notes, an export's).
    notes: Option<(String, Vec<String>)>,
    /// The "I want to..." guide being followed, if any.
    guide: Option<guide::Guide>,
    /// The guides are offered (the "I want to..." button, the offers, the palette entries); the host's setting.
    guides_on: bool,
}

impl Default for Calibration {
    fn default() -> Self { Self::new(Project::new()) }
}

impl Calibration {
    pub fn new(project: Project) -> Self {
        let mut c = Calibration {
            project, rev: 1, saved_rev: 1, info: Err(String::new()), info_for: "\u{0}".into(), issues: vec![], auto_scales: vec![], issues_rev: 0,
            compiled: None, mode: Mode::Setup, setup: setup::Setup::default(), fit: fit::FitWorkspace::default(),
            alt: alternatives::AltScreen::default(), palette: palette::Palette::default(), petab_tab: 0, notes: None, guide: None, guides_on: true,
        };
        c.refresh();
        c.saved_rev = c.rev;
        if c.issues.iter().all(|i| i.level < Level::Error || i.step == Step::Fit) && !c.project.datasets.is_empty() { c.mode = Mode::Fit; }
        c
    }

    pub fn project(&self) -> &Project { &self.project }
    /// Replace the project (New, Open): all screens start afresh.
    pub fn set_project(&mut self, project: Project) {
        // a guide in progress carries on with the new project (its first step may be to open one)
        let (guide, on) = (self.guide.take(), self.guides_on);
        *self = Calibration::new(project);
        (self.guide, self.guides_on) = (guide, on);
    }

    /// Turn the guides on or off: off hides the "I want to..." button, the offers and the palette entries, and
    /// closes a guide being followed.
    pub fn set_guides(&mut self, on: bool) {
        self.guides_on = on;
        if !on { self.guide = None; }
    }
    pub fn guides_on(&self) -> bool { self.guides_on }

    /// Replace the project with an imported PEtab problem, and show what did not map cleanly.
    pub fn set_imported(&mut self, imported: calib_core::petab::Imported) {
        self.set_project(imported.project);
        self.rev += 1; // an import is unsaved work
        if !imported.notes.is_empty() { self.notes = Some(("Imported from PEtab".into(), imported.notes)); }
    }

    /// Write the problem as it stands to `dir` as PEtab v1. Returns notes on what PEtab v1 cannot hold.
    pub fn export_petab(&mut self, dir: &std::path::Path) -> Result<Vec<String>, String> {
        let info = self.info.as_ref().map_err(|e| format!("The model has errors: {e}"))?.clone();
        let c = calib_core::compile(&self.project, &info)?;
        let names: Vec<String> = self.project.datasets.iter().map(|d| d.name.clone()).collect();
        calib_core::petab::export(&c, &names, dir)
    }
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
                // data imported before the model had its roles guessed without the model's names (a dose column L
                // taken for the time): guess again while every role is still a guess, the user has chosen none
                let params = info.param_ids();
                for d in &mut self.project.datasets {
                    if d.columns.iter().all(|c| c.guessed) {
                        let mut again = d.clone();
                        again.guess_roles(&species, &params);
                        if again.columns.iter().zip(&d.columns).any(|(a, b)| a.role != b.role) { *d = again; }
                    }
                }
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
                // a scale factor still at its default starts at the ratio of its data to the model, not at 1 (once
                // the model gives something to compare, e.g. after the dose is set)
                let ours = &self.auto_scales;
                if self.project.params.iter().any(|p| p.label.as_deref().is_some_and(|l| l.contains(" scale factor"))
                    && (p.start == 1.0 || ours.iter().any(|o| o.0 == p.id && o.1 == p.start))) {
                    for (id, s) in calib_core::guess_scales(&mut self.project, info, ours) {
                        self.auto_scales.retain(|o| o.0 != id);
                        self.auto_scales.push((id, s));
                    }
                }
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

    /// Draw the calibration screens into `ui`. `editor` draws the model editor. `host` lists the host's own
    /// commands (id, label) for the command palette; the id of one the user chose is returned for the host to do.
    pub fn show(&mut self, ui: &mut egui::Ui, editor: Editor, host: &[(String, String)]) -> Option<String> {
        export::poll(ui.ctx());
        // before anything draws, so a focused text box (the model editor) never sees the shortcut
        if palette::Palette::shortcut(ui.ctx()) { self.palette.toggle(); }
        self.refresh();
        let ok = self.setup_ok();
        if !ok && self.mode == Mode::Fit { self.mode = Mode::Setup; }
        let mut turn_off = false;
        egui::Panel::top("calib_mode_bar").show(ui, |ui| {
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                let mut m = match self.mode { Mode::Setup => 0, Mode::Fit => 1, Mode::Petab => 2, Mode::Alternatives => 3 };
                let before = m;
                // large, filled and wide: the switch between the two ways of working must not go unnoticed
                ui.allocate_ui(egui::vec2(320.0, 40.0), |ui| {
                    ui.add(SegmentedControl::new(&mut m, ["Setup", "Fit"]).size(elegance::SegmentedSize::Large)
                        .accent(elegance::Accent::Blue).fill().id_salt("calib_mode_switch"));
                });
                if m != before { self.mode = if m == 1 && ok { Mode::Fit } else { Mode::Setup }; }
                ui.add_space(12.0);
                if ok { ui.weak(self.summary_line()); }
                else {
                    // name the first thing to fix and where, rather than send the user looking for red
                    let first = self.issues.iter().find(|i| i.level == Level::Error && i.step != Step::Fit);
                    let text = match first {
                        Some(i) => {
                            let step = match i.step { Step::Model => "1 Model", Step::Data => "2 Data", _ => "3 Connect" };
                            let more = self.issues.iter().filter(|i| i.level == Level::Error && i.step != Step::Fit).count() - 1;
                            let more = if more > 0 { format!(" ({more} more)") } else { String::new() };
                            format!("To open Fit: {} (step {step}){more}", i.text.trim_end_matches('.'))
                        }
                        None => "Fix the red items in Setup to open Fit.".into(),
                    };
                    ui.colored_label(ui.visuals().warn_fg_color, text);
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.add(elegance::Button::new("Commands (Ctrl+K)").size(elegance::ButtonSize::Small).outline()).clicked() { self.palette.toggle(); }
                    // the guides, where everyone can see them: what the program can walk you through
                    if self.guides_on { ui.menu_button("I want to...", |ui| {
                        for k in guide::GuideKind::ALL {
                            if ui.button(k.task()).on_hover_text("A guide strip walks you through it on the usual screens").clicked() {
                                self.guide = Some(guide::Guide::new(k));
                                ui.close();
                            }
                        }
                        ui.separator();
                        if ui.button("Search all commands (Ctrl+K)").clicked() { self.palette.toggle(); ui.close(); }
                        if ui.button("Turn guides off").on_hover_text("Hide this button and the offers of guides; View > Show guides brings them back").clicked() {
                            turn_off = true;
                            ui.close();
                        }
                    }).response.on_hover_text("Guides that walk you through a task, step by step"); }
                    // alternative models: an expert step, shown here only once the project has some
                    if !self.project.alternatives.is_empty() || self.mode == Mode::Alternatives {
                        let label = if self.mode == Mode::Alternatives { "Close alternatives".to_string() } else { format!("Alternatives ({})", self.project.alternatives.len()) };
                        if ui.add(elegance::Button::new(label).size(elegance::ButtonSize::Small).outline())
                            .on_hover_text("Other models fitted to the same data and compared with this one").clicked() {
                            self.mode = if self.mode == Mode::Alternatives { Mode::Setup } else { Mode::Alternatives };
                        }
                    }
                    let label = if self.mode == Mode::Petab { "Close PEtab view" } else { "PEtab view" };
                    if ui.add(elegance::Button::new(label).size(elegance::ButtonSize::Small).outline())
                        .on_hover_text("The problem as built, in PEtab's tables (read-only)").clicked() {
                        self.mode = if self.mode == Mode::Petab { Mode::Setup } else { Mode::Petab };
                    }
                });
            });
            ui.add_space(4.0);
        });
        let mut changed = false;
        let mut host_cmd = None;
        if turn_off { self.set_guides(false); host_cmd = Some("guides-off".to_string()); }
        self.setup.no_guide_offer = self.guide.is_some() || !self.guides_on;
        self.fit.no_guide_offer = self.setup.no_guide_offer || !self.project.alternatives.is_empty();
        if let Some(g) = &self.guide {
            let seen = self.seen(ok);
            let (act, close) = g.show(ui, &seen);
            if close { self.guide = None; }
            if let Some(a) = act { (changed, host_cmd) = self.guide_act(a); }
        }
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
            Mode::Petab => {
                let compiled = self.compiled(ui.ctx());
                petab_view::show(ui, &mut self.petab_tab, compiled);
            }
            Mode::Alternatives => {
                let compiled = self.compiled(ui.ctx());
                match self.info.clone() {
                    Ok(info) => changed = self.alt.show(ui, &mut self.project, &info, compiled, self.rev),
                    Err(_) => { egui::CentralPanel::default().show(ui, |ui| { ui.label("Set up the main model first (Setup, step 1)."); }); }
                }
            }
        }
        if changed { self.touch(); }
        if std::mem::take(&mut self.setup.open_alternatives) { self.mode = Mode::Alternatives; ui.ctx().request_repaint(); }
        if let Some(k) = self.setup.start_guide.take().or_else(|| self.fit.start_guide.take()).filter(|_| self.guides_on) {
            self.guide = Some(guide::Guide::new(k));
            ui.ctx().request_repaint();
        }
        self.notes_window(ui.ctx());
        let mut cmds = self.commands(ok);
        cmds.extend(host.iter().cloned());
        if let Some(id) = self.setup.host_request.take() { return Some(id.to_string()); }
        if host_cmd.is_some() { return host_cmd; }
        let chosen = self.palette.show(ui.ctx(), &cmds)?;
        if self.run_command(&chosen, ok) { return None; }
        Some(chosen)
    }

    fn notes_window(&mut self, ctx: &egui::Context) {
        let Some((title, notes)) = &self.notes else { return };
        let mut open = true;
        egui::Window::new(title.as_str()).open(&mut open).default_width(520.0).collapsible(false).show(ctx, |ui| {
            ui.label("Some parts did not map exactly onto the screens:");
            for n in notes { ui.label(format!("- {n}")); }
        });
        if !open { self.notes = None; }
    }

    /// What a guide needs to know of the project and the screens.
    fn seen(&self, ok: bool) -> guide::Seen {
        let p = &self.project;
        let second = p.alternatives.iter().any(|a| a.enabled && if a.is_variant() { !a.edits.is_empty() } else { a.model.trim() != p.model.trim() });
        guide::Seen {
            has_model: !p.model.trim().is_empty(), has_data: !p.datasets.is_empty(), setup_ok: ok && !p.datasets.is_empty(),
            estimating: p.params.iter().any(|q| q.estimate), in_alternatives: self.mode == Mode::Alternatives,
            alternatives: p.alternatives.len(), second, fitting: self.alt.running(), compared: self.alt.compared(self.rev),
            choice_running: self.alt.choice_running(), choice_done: self.alt.choice_done(), report_saved: self.alt.report_saved(),
        }
    }

    /// Do what a guide's button asked for. Returns whether the project changed, and a command for the host.
    fn guide_act(&mut self, a: guide::Act) -> (bool, Option<String>) {
        use guide::Act;
        let next = |p: &Project| format!("Model {}", (b'B' + p.alternatives.len() as u8).min(b'Z') as char);
        match a {
            Act::Host(id) => return (false, Some(id.to_string())),
            Act::Step(s) => { self.mode = Mode::Setup; self.setup.step = s; }
            Act::Suggest => {
                if let Ok(info) = &self.info {
                    match calib_core::suggest_pick(&self.project, info) {
                        Ok(s) => {
                            for (id, _) in &s.picked { if let Some(p) = self.project.params.iter_mut().find(|p| &p.id == id) { p.estimate = true; } }
                            return (true, None);
                        }
                        Err(e) => self.notes = Some(("Suggest".into(), vec![e])),
                    }
                }
            }
            Act::OpenAlternatives => self.mode = Mode::Alternatives,
            Act::AddVariant | Act::AddOwn => {
                let name = next(&self.project);
                let alt = if matches!(a, Act::AddVariant) { calib_core::Alternative::variant(&name) } else { calib_core::Alternative::own_model(&name, &self.project.model) };
                self.project.alternatives.push(alt);
                self.alt.select(self.project.alternatives.len() - 1);
                self.mode = Mode::Alternatives;
                return (true, None);
            }
            Act::FitAll => { self.mode = Mode::Alternatives; self.alt.pending = Some(alternatives::AltAction::FitAll); }
            Act::Choice => { self.mode = Mode::Alternatives; self.alt.pending = Some(alternatives::AltAction::Choice); }
            Act::Report => { self.mode = Mode::Alternatives; self.alt.pending = Some(alternatives::AltAction::Report); }
        }
        (false, None)
    }

    /// The screens' own commands for the palette: (id, label).
    fn commands(&self, ok: bool) -> Vec<(String, String)> {
        let mut v: Vec<(&str, &str)> = if self.guides_on { guide::GuideKind::ALL.iter().map(|k| (k.id(), k.label())).collect() } else { vec![] };
        v.extend([
            ("calib:model", "Setup: Model"), ("calib:data", "Setup: Data"), ("calib:connect", "Setup: Connect data to model"),
            ("calib:petab", "PEtab view: the problem as built"),
            ("calib:alt", "Alternatives: compare other models with this one"),
        ]);
        if ok {
            v.extend([("calib:fit", "Fit workspace"), ("calib:run", "Fit: Run"), ("calib:stop", "Fit: Stop"), ("calib:suggest", "Fit: Suggest parameters to estimate"),
                      ("calib:profiles", "Uncertainty: Check with profiles"), ("calib:bootstrap", "Uncertainty: Run the bootstrap"),
                      ("calib:report", "Results: Save report..."), ("calib:settings", "Fit: Settings (method, global search, seed, threads, tolerances)..."), ("calib:tab0", "Fit: Results tab"), ("calib:tab1", "Fit: Statistics tab"),
                      ("calib:tab2", "Fit: Estimates tab"), ("calib:tab3", "Fit: Uncertainty tab"), ("calib:tab4", "Fit: Predict tab"), ("calib:tab5", "Fit: Runs tab")]);
        }
        v.into_iter().map(|(a, b)| (a.to_string(), b.to_string())).collect()
    }

    /// Do one of the screens' own commands. Returns false if `id` is not one (it is the host's).
    fn run_command(&mut self, id: &str, ok: bool) -> bool {
        let step = |s: &mut Self, st: Step| { s.mode = Mode::Setup; s.setup.step = st; };
        let fit = |s: &mut Self, a: FitAction| { if ok { s.mode = Mode::Fit; s.fit.pending = Some(a); } };
        match id {
            "calib:model" => step(self, Step::Model),
            "calib:data" => step(self, Step::Data),
            "calib:connect" => step(self, Step::Connect),
            "calib:petab" => self.mode = Mode::Petab,
            "calib:alt" => self.mode = Mode::Alternatives,
            g if guide::GuideKind::from_id(g).is_some() => self.guide = guide::GuideKind::from_id(g).map(guide::Guide::new),
            "calib:fit" => if ok { self.mode = Mode::Fit },
            "calib:run" => fit(self, FitAction::Run),
            "calib:stop" => fit(self, FitAction::Stop),
            "calib:suggest" => fit(self, FitAction::Suggest),
            "calib:profiles" => fit(self, FitAction::Profiles),
            "calib:bootstrap" => fit(self, FitAction::Bootstrap),
            "calib:report" => fit(self, FitAction::Report),
            "calib:settings" => fit(self, FitAction::Settings),
            t if t.starts_with("calib:tab") => fit(self, FitAction::Tab(t[9..].parse().unwrap_or(0))),
            _ => return false,
        }
        true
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

/// A right-click menu for a text box: Cut, Copy, Paste (editable boxes) and Select all. The clipboard actions
/// give the box its focus back and send egui's own clipboard commands, so they do what Ctrl+X / Ctrl+C / Ctrl+V do
/// (in the browser too).
pub fn text_context_menu(response: &egui::Response, text: &str, editable: bool) {
    let id = response.id;
    response.context_menu(|ui| {
        let ctx = ui.ctx().clone();
        let selected = egui::TextEdit::load_state(&ctx, id).and_then(|s| s.cursor.char_range()).is_some_and(|r| r.primary.index != r.secondary.index);
        let send = |c: egui::ViewportCommand| { response.request_focus(); ctx.send_viewport_cmd(c); };
        if editable && ui.add_enabled(selected, egui::Button::new("Cut")).clicked() { send(egui::ViewportCommand::RequestCut); ui.close(); }
        if ui.add_enabled(selected, egui::Button::new("Copy")).clicked() { send(egui::ViewportCommand::RequestCopy); ui.close(); }
        if editable && ui.button("Paste").clicked() { send(egui::ViewportCommand::RequestPaste); ui.close(); }
        ui.separator();
        if ui.button("Select all").clicked() {
            let mut s = egui::TextEdit::load_state(&ctx, id).unwrap_or_default();
            s.cursor.set_char_range(Some(egui::text::CCursorRange::select_all_str(text)));
            egui::TextEdit::store_state(&ctx, id, s);
            response.request_focus();
            ui.close();
        }
    });
}

/// Series colours (Okabe-Ito order), readable on the dark and light elegance palettes.
pub fn series_color(i: usize, dark: bool) -> egui::Color32 {
    const DARK: [u32; 8] = [0x56B4E9, 0xE69F00, 0x009E73, 0xF0E442, 0xCC79A7, 0xD55E00, 0x7FA6FF, 0xBBBBBB];
    const LIGHT: [u32; 8] = [0x0072B2, 0xD55E00, 0x009E73, 0xB8860B, 0xCC79A7, 0x8B4513, 0x4B5FC8, 0x555555];
    let c = if dark { DARK } else { LIGHT }[i % 8];
    egui::Color32::from_rgb((c >> 16) as u8, (c >> 8) as u8, c as u8)
}

pub use calib_core::num;

/// Colour for a check level.
fn level_color(ui: &egui::Ui, l: Level) -> egui::Color32 {
    match l { Level::Error => ui.visuals().error_fg_color, Level::Warning => ui.visuals().warn_fg_color, Level::Note => ui.visuals().weak_text_color() }
}
