//! Alternative models fitted to the same data and compared (M6). An expert step beyond the standard workflow: the
//! project's own model stays the main one, and nothing here changes how it is set up or fitted.
//!
//! An alternative is either a variant of the main model (a parameter fixed, a reaction removed) or a model of its
//! own (Antimony or SBML text). Either way it is turned into an ordinary one-model project ([`alt_project`]): the
//! same data sets, its connections matched by name, its parameter settings following the main project's by name.
//! That project compiles and fits like any other, one model at a time. [`compare`] then ranks the fits.

use crate::data::{Measure, Role};
use crate::model::ModelInfo;
use crate::project::{ParamSetting, Project};
use serde::{Deserialize, Serialize};

/// One change a variant makes to the main model.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Edit {
    /// A parameter held at a value (not estimated): "k3 fixed at 0" switches a term off.
    Fix { id: String, value: f64 },
    /// A reaction taken out of the model.
    Remove { reaction: String },
}

impl Edit {
    pub fn describe(&self) -> String {
        match self {
            Edit::Fix { id, value } => format!("{id} fixed at {}", crate::num(*value)),
            Edit::Remove { reaction } => format!("reaction {reaction} removed"),
        }
    }
}

/// A model to compare with the main one.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Alternative {
    pub name: String,
    /// Left out of Fit all and the comparison, kept in the project.
    #[serde(default = "yes")]
    pub enabled: bool,
    /// A variant's changes to the main model (used when `model` is empty).
    #[serde(default)]
    pub edits: Vec<Edit>,
    /// A model of its own, Antimony or SBML; empty for a variant.
    #[serde(default)]
    pub model: String,
    /// Its parameter settings that differ from the main project's, by id (and those of its own parameters).
    #[serde(default)]
    pub params: Vec<ParamSetting>,
    /// Its connections that differ: (data set, column, model quantity; empty for not connected).
    #[serde(default)]
    pub connections: Vec<(String, String, String)>,
}

fn yes() -> bool { true }

impl Alternative {
    pub fn variant(name: &str) -> Alternative { Alternative { name: name.into(), enabled: true, ..Default::default() } }
    pub fn own_model(name: &str, text: &str) -> Alternative { Alternative { name: name.into(), enabled: true, model: text.into(), ..Default::default() } }
    pub fn is_variant(&self) -> bool { self.model.trim().is_empty() }
    /// "variant: k3 fixed at 0, reaction J4 removed" or "its own model".
    pub fn summary(&self) -> String {
        if !self.is_variant() { return "its own model".into(); }
        if self.edits.is_empty() { return "variant: no changes yet".into(); }
        format!("variant: {}", self.edits.iter().map(Edit::describe).collect::<Vec<_>>().join(", "))
    }
}

/// An alternative as a project of its own, ready to compile and fit.
pub struct AltProject {
    pub project: Project,
    pub info: ModelInfo,
    /// What differs from the main project, in the user's terms ("Column pERK: not connected in B").
    pub notes: Vec<String>,
}

/// The main model's SBML with a variant's edits made.
pub fn apply_edits(sbml: &str, edits: &[Edit]) -> Result<String, String> {
    if edits.is_empty() { return Ok(sbml.to_string()); }
    let read = sbml_io::read(sbml).map_err(|e| format!("{e:?}"))?;
    let mut doc = read.document;
    let m = doc.model.as_mut().ok_or("The model is empty.")?;
    for e in edits {
        match e {
            Edit::Fix { id, value } => match m.parameters.iter_mut().find(|p| &p.id == id) {
                Some(p) => p.value = Some(*value),
                None => return Err(format!("{id} is not a parameter of the main model.")),
            },
            Edit::Remove { reaction } => {
                let before = m.reactions.len();
                m.reactions.retain(|r| &r.id != reaction);
                if m.reactions.len() == before { return Err(format!("{reaction} is not a reaction of the main model.")); }
            }
        }
    }
    Ok(sbml_io::write(&doc))
}

/// The reactions of an SBML model, for a variant's "remove a reaction".
pub fn reaction_ids(sbml: &str) -> Vec<String> {
    sbml_io::read(sbml).ok().and_then(|r| r.document.model).map_or(vec![], |m| m.reactions.iter().map(|r| r.id.clone()).collect())
}

/// The parameters an SBML model still uses in its maths (reactions, rules, events, initial assignments).
fn used_ids(sbml: &str) -> Option<Vec<String>> {
    let doc = sbml_io::read(sbml).ok()?.document;
    let m = doc.model.as_ref()?;
    let text = format!("{:?}{:?}{:?}{:?}", m.reactions, m.rules, m.events, m.initial_assignments);
    Some(m.parameters.iter().filter(|p| text.contains(&format!("Ident({:?})", p.id))).map(|p| p.id.clone()).collect())
}

/// The project an alternative is fitted as: the main project's data, its own model, its connections matched by
/// name and its parameter settings following the main project's.
pub fn alt_project(main: &Project, main_info: &ModelInfo, alt: &Alternative) -> Result<AltProject, String> {
    let name = &alt.name;
    let mut notes = vec![];
    let model = if alt.is_variant() { apply_edits(&main_info.sbml, &alt.edits)? } else { alt.model.clone() };
    let info = ModelInfo::from_antimony(&model).map_err(|e| format!("{name}: {e}"))?;
    let mut p = main.clone();
    (p.model, p.alternatives, p.runs) = (model, vec![], vec![]);
    // connections: the main project's where the quantity exists here, else matched by the column's name, else none
    let species = info.species_ids();
    for d in &mut p.datasets {
        for c in d.columns.iter_mut().filter(|c| c.role == Role::Measured) {
            if let Some(o) = alt.connections.iter().find(|o| o.0 == d.name && o.1 == c.name) {
                c.target = o.2.clone();
                if c.target.is_empty() { c.role = Role::Ignore; notes.push(format!("{}: column {} is left out in {name}.", d.name, c.name)); }
                continue;
            }
            if c.measure == Measure::Expression || species.contains(&c.target) { continue; }
            match crate::data::match_species(&c.name, &species) {
                Some(s) => { notes.push(format!("{}: column {} is {s} in {name} ({} in the main model).", d.name, c.name, c.target)); c.target = s; }
                None => {
                    // left out, so the alternative still fits; the comparison then says the data differ
                    notes.push(format!("{}: column {} is left out in {name}: {} is not in it. Connect it below to compare on the same data.", d.name, c.name, c.target));
                    c.role = Role::Ignore;
                }
            }
        }
    }
    // parameters: the main project's settings by name; a parameter new in this model is estimated by default (a
    // rival mechanism's constants are what the comparison is about); the alternative's own settings win
    p.sync_params(&info);
    for q in p.params.iter_mut().filter(|q| !q.generated() && !main.params.iter().any(|m| m.id == q.id)) {
        q.estimate = q.range_ok();
        notes.push(format!("{} is new in {name}: estimated, from {} (change it below).", q.id, crate::num(q.start)));
    }
    for e in &alt.edits {
        if let Edit::Fix { id, value } = e {
            if let Some(q) = p.params.iter_mut().find(|q| &q.id == id) { (q.estimate, q.start) = (false, *value); }
        }
    }
    // a parameter no longer in the maths (its reaction removed) cannot be estimated
    if let Some(used) = used_ids(&info.sbml) {
        for q in p.params.iter_mut().filter(|q| q.estimate && !q.generated() && !used.contains(&q.id)) {
            q.estimate = false;
            notes.push(format!("{} is no longer used in {name}, so it is not estimated.", q.id));
        }
    }
    for o in &alt.params {
        match p.params.iter_mut().find(|q| q.id == o.id) { Some(q) => *q = o.clone(), None => {} }
    }
    Ok(AltProject { project: p, info, notes })
}

/// One fitted model, as the comparison sees it.
#[derive(Clone, Debug)]
pub struct ModelFit {
    pub name: String,
    /// Estimated values (parameters and error levels).
    pub k: usize,
    /// Measurements.
    pub n: usize,
    pub nllh: f64,
    /// Parameters the data do not determine (Fisher verdicts).
    pub not_determined: usize,
    /// Whether the starts agreed on the best fit.
    pub starts_agree: bool,
    /// The data the model was fitted to: (measurement time, value) bit patterns, sorted.
    pub data: Vec<(u64, u64)>,
}

impl ModelFit {
    /// The fit `s` of the compiled problem `c`, named `name`.
    pub fn of(name: &str, c: &crate::compile::Compiled, s: &crate::job::FitSummary) -> ModelFit {
        let not_determined = c.verdicts(&s.theta).map_or(0, |v| v.iter().flatten().filter(|v| v.kind == crate::compile::VerdictKind::NotDetermined).count());
        let n_starts = s.objectives.len();
        let mut data: Vec<(u64, u64)> = c.def.measurements.iter().map(|m| (m.time.to_bits(), m.value.to_bits())).collect();
        data.sort();
        ModelFit {
            name: name.into(), k: c.free.len(), n: c.def.measurements.len(), nllh: s.neg_log_lik(), not_determined,
            starts_agree: n_starts > 1 && (s.n_at_best >= 3 || s.n_at_best * 5 >= n_starts), data,
        }
    }
}

/// A row of the comparison table.
#[derive(Clone, Debug)]
pub struct Ranked {
    pub name: String,
    pub k: usize,
    pub nllh: f64,
    pub aic: f64,
    pub aicc: f64,
    pub bic: f64,
    /// AICc above the best model's.
    pub delta: f64,
    /// Akaike weight (from AICc): the support for this model among those compared.
    pub weight: f64,
    pub not_determined: usize,
    pub starts_agree: bool,
}

pub struct Comparison {
    /// Best first.
    pub rows: Vec<Ranked>,
    /// The verdict in plain words.
    pub verdict: String,
    /// What makes the comparison questionable (a model with disagreeing starts, ...).
    pub warnings: Vec<String>,
}

/// Rank fitted models by AICc, or say why they cannot be compared (different data).
pub fn compare(fits: &[ModelFit]) -> Result<Comparison, String> {
    let first = fits.first().ok_or("Nothing fitted yet.")?;
    for f in &fits[1..] {
        if f.data != first.data {
            return Err(format!("{} and {} were fitted to different data ({} and {} measurements, or other values), so their fits cannot be compared. Connect the same columns in both.",
                               first.name, f.name, first.n, f.n));
        }
    }
    let mut rows: Vec<Ranked> = fits.iter().map(|f| {
        let (aic, aicc, bic) = crate::tables::criteria(f.nllh, f.n, f.k);
        Ranked { name: f.name.clone(), k: f.k, nllh: f.nllh, aic, aicc, bic, delta: 0.0, weight: 0.0, not_determined: f.not_determined, starts_agree: f.starts_agree }
    }).collect();
    rows.sort_by(|a, b| a.aicc.total_cmp(&b.aicc));
    let best = rows[0].aicc;
    for r in &mut rows { r.delta = r.aicc - best; }
    let total: f64 = rows.iter().map(|r| (-r.delta / 2.0).exp()).sum();
    for r in &mut rows { r.weight = (-r.delta / 2.0).exp() / total; }
    let mut warnings = vec![];
    for r in rows.iter().filter(|r| !r.starts_agree) {
        warnings.push(format!("{}: too few starts reached its best fit, so a better one may exist; it could look worse than it is. Fit all with more starts.", r.name));
    }
    for r in rows.iter().filter(|r| r.not_determined > 0) {
        warnings.push(format!("{} has {} {} the data do not determine.", r.name, r.not_determined, if r.not_determined == 1 { "parameter" } else { "parameters" }));
    }
    Ok(Comparison { verdict: verdict(&rows), rows, warnings })
}

/// The comparison in words, from the AICc differences (under 2: no real difference; over 10: decisive).
fn verdict(rows: &[Ranked]) -> String {
    let Some(b) = rows.first() else { return String::new() };
    let Some(s) = rows.get(1) else { return format!("Only {} has been fitted.", b.name) };
    let d = s.delta;
    let tied: Vec<&str> = rows.iter().filter(|r| r.delta < 2.0).map(|r| r.name.as_str()).collect();
    if tied.len() > 1 {
        return format!("{} cannot be told apart by these data (AICc within 2 of each other). An experiment where their predictions differ would separate them.",
                       join_and(&tied));
    }
    let extra = b.k as i64 - s.k as i64;
    let why = if extra > 0 { format!(", and the better fit is worth its {extra} extra estimated {}", if extra == 1 { "value" } else { "values" }) }
        else if extra < 0 { format!(", and with {} fewer estimated {}", -extra, if extra == -1 { "value" } else { "values" }) }
        else { String::new() };
    let strength = if d > 10.0 { "decisively" } else if d > 6.0 { "clearly" } else { "somewhat" };
    format!("{} is {strength} better supported than {} (AICc {d:.1} lower{why}). Akaike weight {:.0}%.", b.name, s.name, 100.0 * b.weight)
}

fn join_and(v: &[&str]) -> String {
    match v {
        [] => String::new(),
        [a] => a.to_string(),
        [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
    }
}

/// One measured column predicted by an ensemble of models.
#[derive(Clone, Debug)]
pub struct EnsembleCurve {
    pub column: String,
    pub times: Vec<f64>,
    /// The weighted mean over the models, and its 95% band (each model's own uncertainty plus the spread between
    /// the models).
    pub value: Vec<f64>,
    pub lower: Vec<f64>,
    pub upper: Vec<f64>,
    /// Each model's own prediction: (name, weight, values).
    pub models: Vec<(String, f64, Vec<f64>)>,
    /// Per time, the share of the band's variance that comes from the models disagreeing (0 to 1).
    pub between: Vec<f64>,
}

/// A model's part in an ensemble: its name, Akaike weight, compiled problem and fitted values, and where its own
/// band comes from: its bootstrap refits (members x free, row-major) when given, else its covariance (None when the
/// Fisher information is not available: the model then adds no uncertainty of its own).
pub struct Member<'a> {
    pub name: &'a str,
    pub weight: f64,
    pub compiled: &'a crate::compile::Compiled,
    pub theta: &'a [f64],
    pub cov: Option<&'a [f64]>,
    pub boot: Option<&'a [f64]>,
}

/// Bootstrap every model of an ensemble in turn (each `n` refits, parametric or not), reporting progress over all
/// of them through `progress(done, total, best)`, which returns true to stop. The refits per model, in the order
/// given.
pub fn bootstrap_models(models: &[(std::sync::Arc<crate::compile::Compiled>, Vec<f64>)], n: usize, parametric: bool, seed: u64, threads: usize,
                        progress: &(dyn Fn(usize, usize, f64) -> bool + Sync)) -> Result<Vec<Vec<f64>>, String> {
    let total = n * models.len();
    let mut out = vec![];
    for (m, (c, theta)) in models.iter().enumerate() {
        let cb = |done: usize, _: usize, best: f64| progress(m * n + done, total, best);
        let kind = if parametric { crate::uncertainty::BootKind::Parametric } else { crate::uncertainty::BootKind::Resampled };
        let b = crate::uncertainty::run_bootstrap(c, theta, n, kind, 1, seed + m as u64, threads, &cb)?;
        if b.n_used == 0 { return Err("A bootstrap had no usable refits.".into()); }
        out.push(b.thetas);
    }
    Ok(out)
}

/// Predict run `run` (from 0 to `t_end`, optionally at a new `dose`) with every model, and combine the
/// predictions by Akaike weight: the mean, and a band from the total variance (within each model plus between
/// the models). Models whose weight is below 0.1% are left out.
pub fn ensemble_predict(members: &[Member], run: usize, t_end: f64, dose: Option<f64>) -> Result<Vec<EnsembleCurve>, String> {
    use crate::uncertainty::Band;
    let members: Vec<&Member> = members.iter().filter(|m| m.weight >= 1e-3).collect();
    let total: f64 = members.iter().map(|m| m.weight).sum();
    if members.is_empty() || !(total > 0.0) { return Err("No model has weight in the comparison.".into()); }
    let mut per_model = vec![];
    for m in &members {
        let zero;
        let cov = match m.cov { Some(c) => c, None => { zero = vec![0.0; m.theta.len() * m.theta.len()]; &zero[..] } };
        let band = match m.boot { Some(b) => Band::Ensemble(b), None => Band::Linear(cov) };
        let curves = m.compiled.predict(run, t_end, dose, m.theta, band).map_err(|e| format!("{}: {e}", m.name))?;
        per_model.push(curves);
    }
    let z = 1.959964;
    let mut out = vec![];
    for (k, first) in per_model[0].iter().enumerate() {
        let n = first.times.len();
        let (mut value, mut lower, mut upper, mut between) = (vec![0.0; n], vec![0.0; n], vec![0.0; n], vec![0.0; n]);
        // the same column in every model (the data are shared, so the columns are too)
        let cols: Vec<&crate::uncertainty::PredCurve> = per_model.iter().map(|c| c.iter().find(|x| x.column == first.column).unwrap_or(&c[k])).collect();
        for t in 0..n {
            let mean: f64 = members.iter().zip(&cols).map(|(m, c)| m.weight * c.value[t]).sum::<f64>() / total;
            let (mut within, mut spread) = (0.0, 0.0);
            for (m, c) in members.iter().zip(&cols) {
                let sd = (c.upper[t] - c.lower[t]).abs() / (2.0 * z);
                within += m.weight * sd * sd;
                spread += m.weight * (c.value[t] - mean).powi(2);
            }
            let (within, spread) = (within / total, spread / total);
            let sd = (within + spread).sqrt();
            (value[t], lower[t], upper[t]) = (mean, mean - z * sd, mean + z * sd);
            between[t] = if within + spread > 0.0 { spread / (within + spread) } else { 0.0 };
        }
        let models = members.iter().zip(&cols).map(|(m, c)| (m.name.to_string(), m.weight / total, c.value.clone())).collect();
        out.push(EnsembleCurve { column: first.column.clone(), times: first.times.clone(), value, lower, upper, models, between });
    }
    Ok(out)
}

/// The ensemble in words: where the models disagree more than each is uncertain.
pub fn ensemble_summary(curves: &[EnsembleCurve]) -> String {
    let mut worst: Option<(f64, f64, &str)> = None;
    for c in curves {
        for (t, b) in c.times.iter().zip(&c.between) {
            if worst.is_none_or(|w| *b > w.0) { worst = Some((*b, *t, c.column.as_str())); }
        }
    }
    let n = curves.first().map_or(0, |c| c.models.len());
    if n < 2 { return "Only one model has weight: the prediction is that model's.".into(); }
    match worst {
        Some((b, t, col)) if b > 0.5 => format!("The models disagree: for {col} near time {}, {:.0}% of the band comes from the spread between them. A measurement there would help tell them apart.", crate::num(t), 100.0 * b),
        Some((b, _, _)) if b > 0.2 => "The models differ somewhat; the band includes their spread as well as their own uncertainty.".into(),
        _ => "The models agree: the band is mostly each model's own uncertainty.".into(),
    }
}

/// How a search over switches proceeds.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum SearchMethod {
    /// From the main model, apply one more switch at a time while that lowers AICc.
    #[default]
    Backward,
    /// From the simplest model (every switch applied), take one switch back at a time while that lowers AICc.
    Forward,
    /// Every combination of the switches (up to 2^8 models).
    All,
}

impl SearchMethod {
    pub const ALL: [SearchMethod; 3] = [SearchMethod::Backward, SearchMethod::Forward, SearchMethod::All];
    pub fn label(self) -> &'static str {
        match self {
            SearchMethod::Backward => "from the main model, simplify while the data allow it",
            SearchMethod::Forward => "from the simplest model, add back while the data need it",
            SearchMethod::All => "every combination",
        }
    }
}

/// The most switches an exhaustive search takes on.
pub const MAX_ALL_SWITCHES: usize = 8;

/// The search's setup, saved with the project: the candidate switches and the method.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SearchSetup {
    pub switches: Vec<Edit>,
    #[serde(default)]
    pub method: SearchMethod,
}

/// One model the search fitted: which switches it applies, and its AICc (infinite when it could not be fitted).
#[derive(Clone, Debug)]
pub struct Tried { pub on: Vec<bool>, pub aicc: f64, pub k: usize, pub note: String }

/// A search in progress: propose candidates, record their AICc, until no step improves.
#[derive(Clone, Debug)]
pub struct Search {
    pub setup: SearchSetup,
    pub tried: Vec<Tried>,
    pub best: Option<usize>,
    pub round: usize,
    pub done: bool,
}

impl Search {
    pub fn new(setup: SearchSetup) -> Result<Search, String> {
        if setup.switches.is_empty() { return Err("Add at least one switch to search over.".into()); }
        if setup.method == SearchMethod::All && setup.switches.len() > MAX_ALL_SWITCHES {
            return Err(format!("Every combination of {} switches is {} models; use at most {MAX_ALL_SWITCHES}, or a stepwise search.", setup.switches.len(), 1u64 << setup.switches.len()));
        }
        Ok(Search { setup, tried: vec![], best: None, round: 0, done: false })
    }

    /// The models to fit next (each as on/off per switch); empty once the search is over.
    pub fn candidates(&self) -> Vec<Vec<bool>> {
        if self.done { return vec![]; }
        let n = self.setup.switches.len();
        let seen = |c: &Vec<bool>| self.tried.iter().any(|t| &t.on == c);
        match (self.setup.method, self.best) {
            (SearchMethod::All, _) => (0..1usize << n).map(|m| (0..n).map(|i| m >> i & 1 == 1).collect()).filter(|c| !seen(c)).collect(),
            (SearchMethod::Backward, None) => vec![vec![false; n]],
            (SearchMethod::Forward, None) => vec![vec![true; n]],
            (m, Some(b)) => {
                let from = &self.tried[b].on;
                // backward applies one more switch; forward takes one back
                (0..n).filter(|&i| from[i] == (m == SearchMethod::Forward)).map(|i| { let mut c = from.clone(); c[i] = !c[i]; c }).filter(|c| !seen(c)).collect()
            }
        }
    }

    /// Record a round of fitted candidates; the search ends when the round improves nothing (or for All, at once).
    pub fn record(&mut self, round: Vec<Tried>) {
        let before = self.best.map(|b| self.tried[b].aicc);
        self.tried.extend(round);
        self.round += 1;
        let best = self.tried.iter().enumerate().filter(|(_, t)| t.aicc.is_finite()).min_by(|a, b| a.1.aicc.total_cmp(&b.1.aicc)).map(|(i, _)| i);
        self.best = best;
        let improved = match (before, best) { (None, Some(_)) => true, (Some(a), Some(b)) => self.tried[b].aicc < a, _ => false };
        if self.setup.method == SearchMethod::All || !improved || self.candidates().is_empty() { self.done = true; }
    }

    /// The edits a candidate applies.
    pub fn edits(&self, on: &[bool]) -> Vec<Edit> { self.setup.switches.iter().zip(on).filter(|x| *x.1).map(|x| x.0.clone()).collect() }

    /// A candidate's name: "main model", or its switches ("k3 fixed at 0 + reaction J4 removed").
    pub fn name(&self, on: &[bool]) -> String {
        let e = self.edits(on);
        if e.is_empty() { "main model".into() } else { e.iter().map(Edit::describe).collect::<Vec<_>>().join(" + ") }
    }

    /// The tried models, best first, with AICc above the best.
    pub fn ranked(&self) -> Vec<(&Tried, f64)> {
        let best = self.best.map_or(f64::NAN, |b| self.tried[b].aicc);
        let mut v: Vec<(&Tried, f64)> = self.tried.iter().map(|t| (t, t.aicc - best)).collect();
        v.sort_by(|a, b| a.0.aicc.total_cmp(&b.0.aicc));
        v
    }

    /// The outcome in words.
    pub fn summary(&self) -> String {
        let Some(b) = self.best else { return "No model could be fitted.".into() };
        let r = self.ranked();
        let best = &self.tried[b];
        let close: Vec<String> = r.iter().skip(1).filter(|x| x.1 < 2.0).map(|x| self.name(&x.0.on)).collect();
        let mut s = format!("Best supported: {} ({} models fitted).", self.name(&best.on), self.tried.len());
        if !close.is_empty() {
            s += &format!(" Within 2 of its AICc, so not clearly worse: {}. Add them as alternatives to compare their predictions.", close.join("; "));
        }
        s
    }
}

/// A search candidate as an alternative (a variant of the main model).
pub fn candidate_alternative(search: &Search, on: &[bool]) -> Alternative {
    let mut a = Alternative::variant(&search.name(on));
    a.edits = search.edits(on);
    a
}

/// How often each model is the best supported when the data are resampled: a bootstrap of the model choice.
#[derive(Clone, Debug)]
pub struct ChoiceBoot {
    pub names: Vec<String>,
    /// Replicates each model won (lowest AICc).
    pub wins: Vec<usize>,
    /// Replicates with a winner.
    pub used: usize,
    /// Replicates where no model could be refitted (or that were stopped).
    pub failed: usize,
}

impl ChoiceBoot {
    /// The share of replicates model `i` won.
    pub fn share(&self, i: usize) -> f64 { if self.used == 0 { 0.0 } else { self.wins[i] as f64 / self.used as f64 } }

    /// The bootstrap in words: how stable the choice of the best model is.
    pub fn summary(&self) -> String {
        if self.used == 0 { return "No replicate could be refitted.".into(); }
        let mut order: Vec<usize> = (0..self.names.len()).collect();
        order.sort_by(|a, b| self.wins[*b].cmp(&self.wins[*a]));
        let (b, s) = (order[0], self.share(order[0]));
        let head = format!("{} was the best supported in {:.0}% of {} resamples of the data", self.names[b], 100.0 * s, self.used);
        let tail = if s >= 0.9 { "; the choice is stable.".to_string() }
            else if s >= 0.6 { format!("; {} won {:.0}%: the choice is fairly but not fully stable.", self.names[order[1]], 100.0 * self.share(order[1])) }
            else { format!("; {} won {:.0}%: the data do not settle which model is better, so use both (the ensemble prediction).", self.names[order[1]], 100.0 * self.share(order[1])) };
        head + &tail
    }
}

/// Bootstrap the choice between fitted models: resample the measurements (cases, with replacement), refit every
/// model from its best fit to the same resample, and count which model has the lowest AICc. The models must have
/// been fitted to the same data. progress(done, total, -) returns true to stop.
pub fn bootstrap_choice(models: &[(String, std::sync::Arc<crate::compile::Compiled>, Vec<f64>)], n: usize, seed: u64, threads: usize,
                        progress: &(dyn Fn(usize, usize, f64) -> bool + Sync)) -> Result<ChoiceBoot, String> {
    use rayon::prelude::*;
    use roadrunner_nitro::fit::{Data, Method, refit};
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    if models.len() < 2 { return Err("Two or more fitted models are needed.".into()); }
    // the measurements of each model in one shared order, so a resample means the same data points for all
    let key = |m: &roadrunner_nitro::fit::Measurement| (m.time.to_bits(), m.value.to_bits());
    let orders: Vec<Vec<usize>> = models.iter().map(|(_, c, _)| {
        let mut o: Vec<usize> = (0..c.def.measurements.len()).collect();
        o.sort_by_key(|&i| key(&c.def.measurements[i]));
        o
    }).collect();
    let sig = |m: usize| -> Vec<(u64, u64)> { orders[m].iter().map(|&i| key(&models[m].1.def.measurements[i])).collect() };
    let first = sig(0);
    for m in 1..models.len() {
        if sig(m) != first { return Err(format!("{} and {} were fitted to different data.", models[0].0, models[m].0)); }
    }
    let nm = first.len();
    let (stop, done) = (AtomicBool::new(false), AtomicUsize::new(0));
    let one = |b: usize| -> Option<usize> {
        if stop.load(Ordering::Relaxed) { return None; }
        // a resample: how many times each data point is drawn
        let mut s = seed ^ (b as u64).wrapping_mul(0x9E3779B97F4A7C15) ^ 0xD1B54A32D192ED03;
        let mut next = || { s ^= s >> 12; s ^= s << 25; s ^= s >> 27; s.wrapping_mul(0x2545F4914F6CDD1D) };
        let mut counts = vec![0.0; nm];
        for _ in 0..nm { counts[(next() % nm as u64) as usize] += 1.0; }
        let aicc: Vec<f64> = models.iter().enumerate().map(|(m, (_, c, theta))| {
            let mut w = vec![0.0; nm];
            for (j, &i) in orders[m].iter().enumerate() { w[i] = counts[j]; }
            let d = Data { values: c.def.measurements.iter().map(|x| x.value).collect(), weights: w };
            match refit(&c.problem, theta, &d, Method::Auto) {
                Ok((_, nllh)) if nllh.is_finite() => crate::tables::criteria(nllh, nm, c.free.len()).1,
                _ => f64::INFINITY,
            }
        }).collect();
        let k = done.fetch_add(1, Ordering::Relaxed) + 1;
        if progress(k, n, f64::NAN) { stop.store(true, Ordering::Relaxed); }
        aicc.iter().enumerate().filter(|x| x.1.is_finite()).min_by(|a, b| a.1.total_cmp(b.1)).map(|x| x.0)
    };
    let pool = rayon::ThreadPoolBuilder::new().num_threads(threads).build().map_err(|e| e.to_string())?;
    let winners: Vec<Option<usize>> = pool.install(|| (0..n).into_par_iter().map(one).collect());
    let mut wins = vec![0; models.len()];
    for w in winners.iter().flatten() { wins[*w] += 1; }
    let used = wins.iter().sum();
    Ok(ChoiceBoot { names: models.iter().map(|m| m.0.clone()).collect(), wins, used, failed: n - used })
}

/// A likelihood-ratio test between nested models: `restricted` is `full` with some freedom taken away.
#[derive(Clone, Debug)]
pub struct Lrt {
    pub restricted: String,
    pub full: String,
    /// 2 x (restricted -log L - full -log L), at least 0.
    pub d: f64,
    /// Degrees of freedom: estimated values in full minus in restricted.
    pub df: usize,
    pub p: f64,
    /// Some of the restriction sits at the edge of a range (a term switched off at 0, a reaction removed): the
    /// p-value from the chi-square is then conservative (too large, up to about twice).
    pub at_edge: bool,
}

impl Lrt {
    pub fn sentence(&self) -> String {
        let p = if self.p < 0.001 { "p < 0.001".to_string() } else { format!("p = {:.3}", self.p) };
        let verdict = if self.p < 0.05 {
            format!("the data need the extra freedom of {}", self.full)
        } else {
            format!("{} fits no worse than chance would explain, so the simpler model is enough", self.restricted)
        };
        let edge = if self.at_edge { " A switched-off term or a removed reaction sits at the edge of its range, so this p-value is conservative (the true one is smaller)." } else { "" };
        format!("{} against {}: {verdict} ({p}, {} degree{} of freedom).{edge}", self.restricted, self.full, self.df, if self.df == 1 { "" } else { "s" })
    }
}

/// One fitted model for the nested tests: its name, its changes to the main model (None for a model of its own:
/// never taken as nested), -log L and the number of estimated values.
pub struct NestedFit<'a> { pub name: &'a str, pub edits: Option<&'a [Edit]>, pub nllh: f64, pub k: usize }

/// Likelihood-ratio tests for every nested pair: a model whose changes include all of another's (and more) is
/// nested in it; the main model has no changes. Pairs whose estimated values do not differ are left out.
pub fn nested_tests(fits: &[NestedFit]) -> Vec<Lrt> {
    let mut out = vec![];
    for r in fits {
        for f in fits {
            let (Some(er), Some(ef)) = (r.edits, f.edits) else { continue };
            if r.name == f.name || er.len() <= ef.len() || !ef.iter().all(|e| er.contains(e)) || r.k >= f.k { continue; }
            if !(r.nllh.is_finite() && f.nllh.is_finite()) { continue; }
            let d = (2.0 * (r.nllh - f.nllh)).max(0.0);
            let df = f.k - r.k;
            let extra: Vec<&Edit> = er.iter().filter(|e| !ef.contains(e)).collect();
            let at_edge = extra.iter().any(|e| matches!(e, Edit::Remove { .. } | Edit::Fix { value: 0.0, .. }));
            out.push(Lrt { restricted: r.name.to_string(), full: f.name.to_string(), d, df, p: chi2_sf(d, df as f64), at_edge });
        }
    }
    out
}

/// The chi-square survival function: P(X > x) for `k` degrees of freedom.
pub fn chi2_sf(x: f64, k: f64) -> f64 {
    if !(x > 0.0) { return 1.0; }
    1.0 - gamma_p(k / 2.0, x / 2.0)
}

/// The regularized lower incomplete gamma function P(a, x), by its series (x < a + 1) or continued fraction.
fn gamma_p(a: f64, x: f64) -> f64 {
    let ln_front = a * x.ln() - x - ln_gamma(a);
    if x < a + 1.0 {
        let (mut sum, mut term, mut ap) = (1.0 / a, 1.0 / a, a);
        for _ in 0..500 { ap += 1.0; term *= x / ap; sum += term; if term.abs() < sum.abs() * 1e-15 { break; } }
        (sum.ln() + ln_front).exp().min(1.0)
    } else {
        // Lentz's continued fraction for Q(a, x)
        let tiny = 1e-300;
        let (mut b, mut c, mut d) = (x + 1.0 - a, 1.0 / tiny, 1.0 / (x + 1.0 - a));
        let mut h = d;
        for i in 1..500 {
            let an = -(i as f64) * (i as f64 - a);
            b += 2.0;
            d = an * d + b; if d.abs() < tiny { d = tiny; }
            c = b + an / c; if c.abs() < tiny { c = tiny; }
            d = 1.0 / d;
            let del = d * c;
            h *= del;
            if (del - 1.0).abs() < 1e-15 { break; }
        }
        (1.0 - (ln_front.exp() * h)).max(0.0)
    }
}

/// ln Gamma(x) for x > 0 (Lanczos).
fn ln_gamma(x: f64) -> f64 {
    const G: [f64; 9] = [0.99999999999980993, 676.5203681218851, -1259.1392167224028, 771.32342877765313, -176.61502916214059,
                         12.507343278686905, -0.13857109526572012, 9.9843695780195716e-6, 1.5056327351493116e-7];
    if x < 0.5 { return (std::f64::consts::PI / (std::f64::consts::PI * x).sin()).ln() - ln_gamma(1.0 - x); }
    let x = x - 1.0;
    let mut a = G[0];
    let t = x + 7.5;
    for (i, g) in G.iter().enumerate().skip(1) { a += g / (x + i as f64); }
    0.5 * (2.0 * std::f64::consts::PI).ln() + (x + 0.5) * t.ln() - t + a.ln()
}
