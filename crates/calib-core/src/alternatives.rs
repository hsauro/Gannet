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

/// A model's part in an ensemble: its name, Akaike weight, compiled problem, fitted values and covariance (None
/// when the Fisher information is not available: the model then adds no uncertainty of its own).
pub struct Member<'a> { pub name: &'a str, pub weight: f64, pub compiled: &'a crate::compile::Compiled, pub theta: &'a [f64], pub cov: Option<&'a [f64]> }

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
        let curves = m.compiled.predict(run, t_end, dose, m.theta, Band::Linear(cov)).map_err(|e| format!("{}: {e}", m.name))?;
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
