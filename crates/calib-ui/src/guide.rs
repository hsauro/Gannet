//! Guides: the "I want to..." entries in the command palette. A guide walks the user through a task on the
//! ordinary screens, one step at a time, with a button that does each step. It keeps no record of its own of
//! what was done: each step is done or not by what the project and the screens show, so the user can do any
//! step by hand, in any order, or undo one, and the guide follows.

use calib_core::Step;
use elegance::{Button, ButtonSize};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum GuideKind { CompareTwo }

impl GuideKind {
    pub(crate) const ALL: [GuideKind; 1] = [GuideKind::CompareTwo];
    pub(crate) fn id(self) -> &'static str { match self { GuideKind::CompareTwo => "guide:compare" } }
    pub(crate) fn label(self) -> &'static str { match self { GuideKind::CompareTwo => "I want to: compare two models of the same data" } }
    fn title(self) -> &'static str { match self { GuideKind::CompareTwo => "Compare two models" } }
    pub(crate) fn from_id(id: &str) -> Option<GuideKind> { Self::ALL.into_iter().find(|k| k.id() == id) }
    /// The task in a few words, for menus and offers: the label without "I want to: ".
    pub(crate) fn task(self) -> &'static str { self.label().trim_start_matches("I want to: ") }
}

/// What the guide sees of the project and the screens this frame.
pub(crate) struct Seen {
    pub has_model: bool,
    pub has_data: bool,
    /// Setup has no errors: Fit can open.
    pub setup_ok: bool,
    pub estimating: bool,
    pub in_alternatives: bool,
    pub alternatives: usize,
    /// An included alternative that differs from the main model.
    pub second: bool,
    pub fitting: bool,
    pub compared: bool,
    pub choice_running: bool,
    pub choice_done: bool,
    pub report_saved: bool,
}

/// What a guide's button asks for.
#[derive(Clone, Copy)]
pub(crate) enum Act { Host(&'static str), Step(Step), Suggest, OpenAlternatives, AddVariant, AddOwn, FitAll, Choice, Report }

struct GuideStep {
    short: &'static str,
    done: bool,
    /// What to do now, when this is the current step.
    what: String,
    /// (button label, hover text, what it does)
    acts: Vec<(&'static str, &'static str, Act)>,
}

pub(crate) struct Guide { pub kind: GuideKind }

impl Guide {
    pub(crate) fn new(kind: GuideKind) -> Self { Guide { kind } }

    fn steps(&self, s: &Seen) -> Vec<GuideStep> {
        match self.kind { GuideKind::CompareTwo => compare_two(s) }
    }

    /// Draw the guide as a strip under the top bar. Returns what a button asked for, and whether to close.
    pub(crate) fn show(&self, ui: &mut egui::Ui, s: &Seen) -> (Option<Act>, bool) {
        let steps = self.steps(s);
        let current = steps.iter().position(|st| !st.done);
        let (mut act, mut close) = (None, false);
        egui::Panel::top("calib_guide").show(ui, |ui| {
            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                ui.strong(format!("Guide: {}", self.kind.title()));
                ui.add_space(8.0);
                for (i, st) in steps.iter().enumerate() {
                    // done steps are marked; the current one is bold and coloured, the rest faint
                    let mark = if st.done { "[x] " } else { "" };
                    let text = egui::RichText::new(format!("{mark}{} {}", i + 1, st.short));
                    let text = if Some(i) == current { text.strong().color(ui.visuals().hyperlink_color) } else if st.done { text } else { text.weak() };
                    ui.label(text);
                    ui.add_space(4.0);
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.add(Button::new("Close guide").size(ButtonSize::Small).outline())
                        .on_hover_text("Close the guide; what you made stays. Ctrl+K, \"I want to\" opens it again.").clicked() { close = true; }
                });
            });
            ui.add_space(2.0);
            match current {
                Some(i) => {
                    let st = &steps[i];
                    ui.horizontal_wrapped(|ui| {
                        ui.label(egui::RichText::new(format!("Step {} of {}:", i + 1, steps.len())).strong());
                        ui.label(&st.what);
                    });
                    if !st.acts.is_empty() {
                        ui.horizontal(|ui| {
                            for (k, (label, hover, a)) in st.acts.iter().enumerate() {
                                let b = if k == 0 { Button::new(*label).accent(elegance::Accent::Blue) } else { Button::new(*label).outline() };
                                if ui.add(b.size(ButtonSize::Small)).on_hover_text(*hover).clicked() { act = Some(*a); }
                            }
                        });
                    }
                }
                None => {
                    ui.label("All done. To go further: change the second model and press Fit all again, add a third model, or \
                              try Ensemble prediction to see what the models predict together.");
                }
            }
            ui.add_space(4.0);
        });
        (act, close)
    }
}

fn compare_two(s: &Seen) -> Vec<GuideStep> {
    let example = ("Use the example", "Open the example time course (model and data) to try the guide on", Act::Host("ex0"));
    let setup = if !s.has_model {
        GuideStep { short: "Model and data", done: false,
            what: "Load the model you have now. It becomes the main model; the second model is made from it or written beside it.".into(),
            acts: vec![("Go to Model", "Setup, step 1", Act::Step(Step::Model)), example] }
    } else if !s.has_data {
        GuideStep { short: "Model and data", done: false,
            what: "Load the data both models will be fitted to.".into(),
            acts: vec![("Go to Data", "Setup, step 2", Act::Step(Step::Data)), example] }
    } else {
        GuideStep { short: "Model and data", done: s.setup_ok,
            what: "Finish Setup: the line at the top names what is left to do.".into(),
            acts: vec![("Connect data to model", "Setup, step 3", Act::Step(Step::Connect))] }
    };
    let second_what = if s.alternatives == 0 {
        "Make the second model. A variant is the main model with one change: a parameter fixed (0 switches its term off) or a \
         reaction removed. Use it to ask \"is this step needed?\". A model of its own is a different mechanism, written in \
         Antimony starting from a copy of the main model."
    } else {
        "The second model is still the same as the main model. In the middle column, add a change (+ Fix a parameter, \
         + Remove a reaction) or edit its text, and make sure \"Include in Fit all\" is ticked."
    };
    let second_acts = if s.alternatives == 0 {
        vec![("Make a variant", "The main model with a parameter fixed or a reaction removed", Act::AddVariant),
             ("Write a model of its own", "A different mechanism, in Antimony", Act::AddOwn)]
    } else { vec![] };
    vec![
        setup,
        GuideStep { short: "What to estimate", done: s.estimating,
            what: "Tick the parameters to estimate. Suggest ticks the ones the data can inform; the second model follows these ticks by name.".into(),
            acts: vec![("Suggest", "Tick the parameters the data can inform", Act::Suggest)] },
        GuideStep { short: "Open Alternatives", done: s.in_alternatives,
            what: "Open the Alternatives screen. It holds the models compared with the main one; the main model stays as it is in Setup.".into(),
            acts: vec![("Open Alternatives", "The screen for comparing models", Act::OpenAlternatives)] },
        GuideStep { short: "Second model", done: s.second, what: second_what.into(), acts: second_acts },
        GuideStep { short: "Fit both", done: s.compared,
            what: if s.fitting { "Fitting the models, one after the other...".into() }
                  else { "Fit all fits the main model and the second model to the same data, from several starts each, and compares them.".into() },
            acts: if s.fitting { vec![] } else { vec![("Fit all", "Fit every included model to the data", Act::FitAll)] } },
        GuideStep { short: "Read the verdict", done: s.choice_done,
            what: if s.choice_running { "Resampling the data and refitting both models...".into() } else {
                "The verdict is the sentence in bold on the right. In the table, Delta is each model's AICc above the best: under 2 is \
                 no real difference, over 10 is decisive; Weight is each model's share of the support. Then check how stable the \
                 choice is: the data are resampled and both models refitted many times.".into() },
            acts: if s.choice_running { vec![] } else { vec![("Bootstrap the choice", "Resample the data and count how often each model wins", Act::Choice)] } },
        GuideStep { short: "Keep a record", done: s.report_saved,
            what: "Save the comparison as an HTML page: the verdict, the table, both fits and both models.".into(),
            acts: vec![("Save comparison report...", "An HTML page you can keep or send", Act::Report)] },
    ]
}
