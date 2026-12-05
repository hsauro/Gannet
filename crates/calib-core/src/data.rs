//! Data sets: tables whose columns each play one role, read from CSV or TSV text, with the roles guessed; plus
//! what the Connect step records about a data set (conditions, how runs start, when values are read).

use serde::{Deserialize, Serialize};

/// What a column is.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Role {
    Time,
    /// An amount the experimenter set (dose, inhibitor, initial concentration): each distinct value is a run.
    Input,
    /// Labels rows that belong to separate runs (cell line, treatment, replicate series).
    Group,
    Measured,
    /// Standard deviation of the Measured column named `of`.
    Error { of: String },
    Ignore,
}

impl Role {
    pub fn label(&self) -> String {
        match self {
            Role::Time => "Time".into(),
            Role::Input => "Input".into(),
            Role::Group => "Group".into(),
            Role::Measured => "Measured".into(),
            Role::Error { of } => format!("Error of {of}"),
            Role::Ignore => "Ignore".into(),
        }
    }
}

/// How the measurement error of a Measured column is obtained.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum NoiseChoice {
    /// From the Error column when there is one, else estimated (the same for all points).
    #[default]
    Auto,
    FromColumn,
    /// One estimated level, the same for all points.
    Constant,
    /// Estimated, grows with the value.
    Proportional,
    /// Estimated, a constant plus a part that grows with the value.
    Combined,
    /// Relative to the data (COPASI style): the mean |value| of the column.
    RelMean,
    /// The root mean square of the column.
    RelMeanSquare,
    /// The standard deviation of the column.
    RelSd,
    /// Estimated, Laplace instead of normal: robust to outliers.
    Robust,
    /// The error (SD) as a formula of model quantities (the column's `noise_expr`); names that are not in the
    /// model are estimated error parameters.
    Formula,
}

/// Names a formula uses that are neither model quantities (`known`) nor functions or constants: the
/// parameters an error formula brings, in order of first use.
pub fn formula_params(expr: &str, known: &[String]) -> Vec<String> {
    const BUILTIN: [&str; 30] = ["exp", "ln", "log", "log10", "log2", "sqrt", "pow", "abs", "min", "max", "sin", "cos", "tan", "sinh", "cosh",
                                 "tanh", "asin", "acos", "atan", "floor", "ceil", "pi", "time", "avogadro", "piecewise", "and", "or", "not",
                                 "true", "false"];
    let mut out: Vec<String> = vec![];
    let b = expr.as_bytes();
    let mut i = 0;
    while i < b.len() {
        let c = b[i];
        if c.is_ascii_digit() || c == b'.' {
            // a number, with its exponent (1e-3 is not the name e)
            while i < b.len() && (b[i].is_ascii_digit() || b[i] == b'.') { i += 1; }
            if i < b.len() && (b[i] == b'e' || b[i] == b'E') {
                let mut j = i + 1;
                if j < b.len() && (b[j] == b'+' || b[j] == b'-') { j += 1; }
                if j < b.len() && b[j].is_ascii_digit() { i = j; while i < b.len() && b[i].is_ascii_digit() { i += 1; } }
            }
        } else if c.is_ascii_alphabetic() || c == b'_' {
            let s = i;
            while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_') { i += 1; }
            let id = &expr[s..i];
            if !BUILTIN.contains(&id) && !known.iter().any(|k| k == id) && !out.iter().any(|o| o == id) { out.push(id.to_string()); }
        } else { i += 1; }
    }
    out
}

impl NoiseChoice {
    pub const ALL: [NoiseChoice; 9] = [NoiseChoice::FromColumn, NoiseChoice::Constant, NoiseChoice::Proportional, NoiseChoice::Combined,
                                       NoiseChoice::RelMean, NoiseChoice::RelMeanSquare, NoiseChoice::RelSd, NoiseChoice::Robust, NoiseChoice::Formula];
    pub fn label(self) -> &'static str {
        match self {
            NoiseChoice::Auto => "automatic",
            NoiseChoice::FromColumn => "from the error column",
            NoiseChoice::Constant => "estimated by the program, the same for all points",
            NoiseChoice::Proportional => "estimated, grows with the value",
            NoiseChoice::Combined => "estimated, constant plus growing with the value",
            NoiseChoice::RelMean => "relative to the data: by the mean",
            NoiseChoice::RelMeanSquare => "relative to the data: by the mean square",
            NoiseChoice::RelSd => "relative to the data: by the spread (SD)",
            NoiseChoice::Robust => "estimated, robust to outliers",
            NoiseChoice::Formula => "as a formula...",
        }
    }
    /// Uses the data's own scale with a per-data-set weight multiplier.
    pub fn is_relative(self) -> bool { matches!(self, NoiseChoice::RelMean | NoiseChoice::RelMeanSquare | NoiseChoice::RelSd) }
}

/// How a Measured column relates to the model (level 4 beyond `Is`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Measure {
    /// The value of the connected quantity.
    #[default]
    Is,
    /// Proportional to it: a scale factor is estimated (arbitrary units: blots, fluorescence).
    Scaled,
    /// Proportional, plus a background: a scale factor and a background are estimated.
    ScaledWithBackground,
    /// Any expression of model quantities (sums, ratios, reporters).
    Expression,
}

impl Measure {
    pub fn label(self) -> &'static str {
        match self {
            Measure::Is => "exactly",
            Measure::Scaled => "times a scale factor",
            Measure::ScaledWithBackground => "times a scale factor, plus a background",
            Measure::Expression => "as an expression...",
        }
    }
}

/// Something that differed in a run: a model quantity and its value, or unknown (estimated).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CondSetting {
    pub target: String,
    pub value: f64,
    #[serde(default)]
    pub unknown: bool,
    /// For an unknown: the name of a shared unknown (one estimated value for every run, in any data set, that
    /// marks the same quantity unknown under the same name); empty: the unknown is this data set's (or group's) own.
    #[serde(default)]
    pub shared: String,
}

/// Something set to a new value at a time during each run: a dose added at t = 10, a washout.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TimedChange { pub time: f64, pub set: CondSetting }

impl CondSetting {
    pub fn known(target: &str, value: f64) -> CondSetting { CondSetting { target: target.into(), value, unknown: false, shared: String::new() } }
    pub fn unknown(target: &str) -> CondSetting { CondSetting { target: target.into(), value: 0.0, unknown: true, shared: String::new() } }
}

/// What was different for one value of a Group column.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct GroupSetting {
    pub value: String,
    pub conditions: Vec<CondSetting>,
}

/// How each run starts.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub enum StartChoice {
    /// From the model's initial values.
    #[default]
    ModelInitial,
    /// At rest (steady state) with the inputs at 0, then the run's own values are applied.
    AtRestBaseline,
    /// At rest under the run's own conditions.
    AtRestOwn,
    /// From the model's initial values, at a time other than 0.
    StartAt(f64),
    /// At rest under other conditions (the data set's `preeq_conditions`, differences from the model), then the
    /// run's own values are applied: for example serum-starved, then stimulated.
    AtRestOther,
}

impl StartChoice {
    pub fn label(self) -> String {
        match self {
            StartChoice::ModelInitial => "starts from the model's initial values".into(),
            StartChoice::AtRestBaseline => "is at rest, with the inputs at 0".into(),
            StartChoice::AtRestOwn => "is at rest under this run's conditions".into(),
            StartChoice::StartAt(t) => format!("starts at time {t}"),
            StartChoice::AtRestOther => "is at rest under other conditions (below)".into(),
        }
    }
}

/// When values are read.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub enum ReadOut {
    /// At each time of the Time column.
    #[default]
    EachTime,
    /// At a fixed time after the start of the run.
    FixedTime(f64),
    /// At steady state.
    SteadyState,
}

impl ReadOut {
    pub fn label(self) -> String {
        match self {
            ReadOut::EachTime => "at each time point".into(),
            ReadOut::FixedTime(t) => format!("at time {t} after the dose"),
            ReadOut::SteadyState => "at steady state".into(),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Column {
    pub name: String,
    pub role: Role,
    /// None: a blank or missing cell (never read as zero).
    pub values: Vec<Option<f64>>,
    /// The cells as written (Group labels may be text).
    #[serde(default)]
    pub text: Vec<String>,
    /// Every non-blank cell is a number.
    pub numeric: bool,
    /// Measured columns: the model quantity it is ("" = not connected).
    #[serde(default)]
    pub target: String,
    /// Measured columns, M1 files: false meant "estimate errors" (see `noise`).
    #[serde(default = "yes")]
    pub use_error_column: bool,
    #[serde(default)]
    pub noise: NoiseChoice,
    /// Measured columns: how the column relates to the model.
    #[serde(default)]
    pub measure: Measure,
    /// Measured columns with `Measure::Expression`: the expression over model quantities.
    #[serde(default)]
    pub expr: String,
    /// Measured columns: the scale factor (and background) is shared with every data set that has a column of
    /// this name, rather than its own.
    #[serde(default)]
    pub share_scale: bool,
    /// Measured columns: an estimated error of its own, separate from other data sets that measure the same
    /// quantity (another lab or instrument); otherwise one estimated error per measured quantity.
    #[serde(default)]
    pub own_error: bool,
    /// Measured columns with `NoiseChoice::Formula`: the error (SD) as a formula, for example sa + sb * pERK.
    #[serde(default)]
    pub noise_expr: String,
    /// Measured columns with a scale factor: one per value of the data set's Group column (each blot or plate),
    /// rather than one for the data set.
    #[serde(default)]
    pub scale_per_group: bool,
    /// Measured columns: the data are compared on a log scale (fold changes, log-normal data): log10, or the
    /// natural log when `log_natural`.
    #[serde(default)]
    pub log_data: bool,
    #[serde(default)]
    pub log_natural: bool,
    /// Input columns: the model quantity it sets ("" = not connected).
    #[serde(default)]
    pub sets: String,
    /// Input columns: lab units to model units.
    #[serde(default = "one")]
    pub factor: f64,
    /// The role was guessed, not chosen (shown as a suggestion).
    #[serde(default)]
    pub guessed: bool,
}

fn yes() -> bool { true }
fn one() -> f64 { 1.0 }

impl Column {
    /// The column is connected: to a quantity, or through an expression.
    pub fn connected(&self) -> bool { if self.measure == Measure::Expression { !self.expr.trim().is_empty() } else { !self.target.is_empty() } }
    /// What the column shows as its model side: the quantity (with its scale factor and background), or the expression.
    pub fn model_side(&self) -> String {
        match self.measure {
            Measure::Is => self.target.clone(),
            Measure::Scaled => format!("scale x {}", self.target),
            Measure::ScaledWithBackground => format!("scale x {} + background", self.target),
            Measure::Expression => self.expr.clone(),
        }
    }
    /// The error choice in effect, given whether the data set has an Error column for it.
    pub fn noise_in_effect(&self, has_error_column: bool) -> NoiseChoice {
        match self.noise {
            NoiseChoice::Auto if has_error_column && self.use_error_column => NoiseChoice::FromColumn,
            NoiseChoice::Auto => NoiseChoice::Constant,
            NoiseChoice::FromColumn if !has_error_column => NoiseChoice::Constant,
            n => n,
        }
    }
    /// Cell text of row r (from `text`, else the number).
    /// The log the data are compared on: "log10" or "ln".
    pub fn log_unit(&self) -> &'static str { if self.log_natural { "ln" } else { "log10" } }
    pub fn cell(&self, r: usize) -> String {
        self.text.get(r).cloned().unwrap_or_else(|| self.values.get(r).copied().flatten().map_or(String::new(), |v| v.to_string()))
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Dataset {
    pub name: String,
    /// Where it came from (a file name, or "pasted").
    pub source: String,
    pub columns: Vec<Column>,
    /// Ticked in the data set list: included in the fit.
    #[serde(default = "yes")]
    pub enabled: bool,
    /// What was different from the model in every run of this data set.
    #[serde(default)]
    pub conditions: Vec<CondSetting>,
    /// What was different per value of the Group column.
    #[serde(default)]
    pub group_settings: Vec<GroupSetting>,
    #[serde(default)]
    pub start: StartChoice,
    /// With `StartChoice::AtRestOther`: what differs from the model while the system comes to rest.
    #[serde(default)]
    pub preeq_conditions: Vec<CondSetting>,
    /// What is set to a new value at a time during each run (in time order on screen).
    #[serde(default)]
    pub changes: Vec<TimedChange>,
    #[serde(default)]
    pub readout: ReadOut,
    /// Weight multiplier for errors relative to the data (COPASI style).
    #[serde(default = "one")]
    pub weight: f64,
}

impl Dataset {
    /// Column `c` (a Measured column of this data set) has one scale factor per value of the Group column.
    pub fn scales_per_group(&self, c: &Column) -> bool {
        c.scale_per_group && !c.share_scale && matches!(c.measure, Measure::Scaled | Measure::ScaledWithBackground) && self.group_column().is_some()
    }
    /// The pre-equilibration conditions in effect (only with `StartChoice::AtRestOther`).
    pub fn preeq_in_effect(&self) -> &[CondSetting] { if self.start == StartChoice::AtRestOther { &self.preeq_conditions } else { &[] } }
    pub fn n_rows(&self) -> usize { self.columns.first().map_or(0, |c| c.values.len()) }
    pub fn time_column(&self) -> Option<&Column> { self.columns.iter().find(|c| c.role == Role::Time) }
    pub fn inputs(&self) -> impl Iterator<Item = &Column> { self.columns.iter().filter(|c| c.role == Role::Input) }
    pub fn group_column(&self) -> Option<&Column> { self.columns.iter().find(|c| c.role == Role::Group) }
    pub fn measured(&self) -> impl Iterator<Item = &Column> { self.columns.iter().filter(|c| c.role == Role::Measured) }
    /// The Error column of Measured column `name`, if any.
    pub fn error_column(&self, name: &str) -> Option<&Column> {
        self.columns.iter().find(|c| matches!(&c.role, Role::Error { of } if of == name))
    }
    pub fn n_values(&self) -> usize { self.measured().map(|c| c.values.iter().flatten().count()).sum() }
    /// The distinct labels of the Group column, in order of appearance.
    pub fn group_values(&self) -> Vec<String> {
        let Some(g) = self.group_column() else { return vec![] };
        let mut v: Vec<String> = vec![];
        for r in 0..self.n_rows() { let s = g.cell(r); if !s.trim().is_empty() && !v.contains(&s) { v.push(s); } }
        v
    }
    /// The settings of group value `g` (empty if none).
    pub fn group_conditions(&self, g: &str) -> &[CondSetting] {
        self.group_settings.iter().find(|s| s.value == g).map_or(&[], |s| s.conditions.as_slice())
    }
    /// The data set has inputs or groups, or is not read along a time course: the start and read-out line applies.
    pub fn needs_start_line(&self) -> bool {
        self.inputs().next().is_some() || self.group_column().is_some() || self.readout != ReadOut::EachTime || !self.conditions.is_empty() || !self.changes.is_empty()
    }

    /// Parse CSV, TSV or semicolon-separated text with a header row.
    pub fn parse(text: &str, name: &str, source: &str) -> Result<Dataset, String> {
        let lines: Vec<&str> = text.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')).collect();
        let Some(header) = lines.first() else { return Err("The table is empty.".into()) };
        let sep = if header.contains('\t') { '\t' } else if header.contains(',') { ',' } else if header.contains(';') { ';' } else { ' ' };
        let split = |l: &str| -> Vec<String> {
            let parts: Vec<&str> = if sep == ' ' { l.split_whitespace().collect() } else { l.split(sep).collect() };
            parts.into_iter().map(|s| s.trim().trim_matches('"').trim().to_string()).collect()
        };
        let names = split(header);
        if names.len() < 2 { return Err("Need at least two columns (for example time and one measured quantity).".into()); }
        let mut cells: Vec<Vec<String>> = vec![vec![]; names.len()];
        for (r, l) in lines[1..].iter().enumerate() {
            let row = split(l);
            if row.len() > names.len() { return Err(format!("Row {} has {} cells; the header has {}.", r + 2, row.len(), names.len())); }
            for (k, col) in cells.iter_mut().enumerate() { col.push(row.get(k).cloned().unwrap_or_default()); }
        }
        if cells[0].is_empty() { return Err("The table has a header but no rows.".into()); }
        let columns = names.into_iter().zip(cells).enumerate().map(|(k, (n, raw))| {
            let name = if n.is_empty() { format!("column {}", k + 1) } else { n };
            let values: Vec<Option<f64>> = raw.iter().map(|s| parse_number(s)).collect();
            let numeric = raw.iter().zip(&values).all(|(s, v)| v.is_some() || is_blank(s));
            Column { name, role: Role::Ignore, values, text: raw, numeric, target: String::new(), use_error_column: true, noise: NoiseChoice::Auto, own_error: false, noise_expr: String::new(), scale_per_group: false,
                     measure: Measure::Is, expr: String::new(), share_scale: false, log_data: false, log_natural: false, sets: String::new(), factor: 1.0, guessed: false }
        }).collect();
        Ok(Dataset { name: name.to_string(), source: source.to_string(), columns, enabled: true, conditions: vec![], group_settings: vec![], preeq_conditions: vec![], changes: vec![],
                     start: StartChoice::ModelInitial, readout: ReadOut::EachTime, weight: 1.0 })
    }

    /// Guess every column's role, connect Measured columns named like a species and Input columns named like a
    /// model quantity, and pick the start and read-out that suit the roles.
    pub fn guess_roles(&mut self, species: &[String], params: &[String]) {
        let names: Vec<String> = self.columns.iter().map(|c| c.name.clone()).collect();
        let rows = self.n_rows();
        let mut have_time = self.columns.iter().any(|c| c.numeric && is_time_name(&c.name));
        let time_named = have_time;
        let mut time_taken = false;
        for (k, c) in self.columns.iter_mut().enumerate() {
            c.guessed = true;
            let distinct = { let mut v: Vec<u64> = c.values.iter().flatten().map(|x| x.to_bits()).collect(); v.sort(); v.dedup(); v.len() };
            let names_param = match_name(&c.name, params).is_some();
            let names_species = match_species(&c.name, species).is_some();
            c.role = if !c.numeric {
                let mut t: Vec<&String> = c.text.iter().filter(|s| !s.trim().is_empty()).collect();
                t.sort();
                t.dedup();
                if t.len() >= 2 && t.len() < rows { Role::Group } else { Role::Ignore }
            }
            else if !time_taken && is_time_name(&c.name) { time_taken = true; Role::Time }
            else if let Some(of) = error_of(&c.name, &names) { Role::Error { of } }
            else if names_param || is_dose_name(&c.name) { Role::Input }
            // beside a time column, a numeric column with few distinct values is a setting, not a measurement
            else if time_named && !names_species && distinct >= 2 && distinct * 3 <= rows { Role::Input }
            // no time column: a first column that never decreases is the time (or, named like a dose, an input)
            else if !have_time && k == 0 && c.values.iter().flatten().collect::<Vec<_>>().windows(2).all(|w| w[1] >= w[0]) && distinct >= 2 {
                have_time = true;
                Role::Time
            }
            else { Role::Measured };
        }
        for c in &mut self.columns {
            if c.role == Role::Measured && c.target.is_empty() { c.target = match_species(&c.name, species).unwrap_or_default(); }
            if c.role == Role::Input && c.sets.is_empty() {
                c.sets = match_name(&c.name, params).or_else(|| match_species(&c.name, species)).unwrap_or_default();
            }
        }
        self.default_start_readout();
    }

    /// The start and read-out that suit the roles: a data set with inputs starts at rest; one without a time
    /// column is read at steady state.
    pub fn default_start_readout(&mut self) {
        self.readout = if self.time_column().is_some() { ReadOut::EachTime } else { ReadOut::SteadyState };
        self.start = if self.inputs().next().is_some() { StartChoice::AtRestBaseline } else { StartChoice::ModelInitial };
    }
}

fn is_blank(s: &str) -> bool { matches!(s.trim().to_ascii_lowercase().as_str(), "" | "na" | "nan" | "n/a" | "-" | "null") }

fn parse_number(s: &str) -> Option<f64> {
    if is_blank(s) { return None; }
    s.trim().parse::<f64>().ok().filter(|v| v.is_finite())
}

fn is_time_name(n: &str) -> bool {
    let l = n.trim().to_ascii_lowercase();
    l == "t" || l.starts_with("time") || l.starts_with("t (") || l.starts_with("t [") || l.starts_with("t_")
}

fn is_dose_name(n: &str) -> bool {
    let l = n.trim().to_ascii_lowercase();
    ["dose", "conc", "ngml", "ng/ml", "ligand", "stimulus", "inhib"].iter().any(|w| l.contains(w))
}

/// `S1_sd`, `S1 sd`, `S1_err`, `S1_error`, `S1_sem`, `sd_S1`, `SD(S1)`: the Error of S1, if S1 is a column.
fn error_of(n: &str, names: &[String]) -> Option<String> {
    let l = n.trim().to_ascii_lowercase();
    for other in names {
        let o = other.trim().to_ascii_lowercase();
        if o == l { continue; }
        for suffix in ["_sd", " sd", "_err", "_error", " error", "_sem", " sem", "_std", " std", "_stdev"] {
            if l == format!("{o}{suffix}") { return Some(other.clone()); }
        }
        for prefix in ["sd_", "sd ", "err_", "sem_", "std_"] {
            if l == format!("{prefix}{o}") { return Some(other.clone()); }
        }
        if l == format!("sd({o})") || l == format!("sd[{o}]") { return Some(other.clone()); }
    }
    None
}

/// The species a column name refers to: exact, then ignoring case and brackets ([S1], S1 (uM)).
pub fn match_species(name: &str, species: &[String]) -> Option<String> { match_name(name, species) }

/// The id among `ids` that a column name refers to: exact, then ignoring case, brackets and units.
pub fn match_name(name: &str, ids: &[String]) -> Option<String> {
    let n = name.trim();
    if let Some(s) = ids.iter().find(|s| *s == n) { return Some(s.clone()); }
    let base = n.trim_start_matches('[').split([']', ' ', '(']).next().unwrap_or("").trim().to_ascii_lowercase();
    if let Some(s) = ids.iter().find(|s| s.to_ascii_lowercase() == base) { return Some(s.clone()); }
    // a unit after an underscore: EGF_ngml is EGF
    let stem = base.split('_').next().unwrap_or("");
    if stem.is_empty() || stem == base { return None; }
    ids.iter().find(|s| s.to_ascii_lowercase() == stem).cloned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roles_are_guessed() {
        let t = "time,S1,S1_sd,S2,note\n0,1,0.1,,a\n1,2,0.1,3,b\n2,NA,0.2,4,c\n";
        let mut d = Dataset::parse(t, "run", "x.csv").unwrap();
        d.guess_roles(&["S1".into(), "S2".into()], &[]);
        let roles: Vec<Role> = d.columns.iter().map(|c| c.role.clone()).collect();
        assert_eq!(roles, vec![Role::Time, Role::Measured, Role::Error { of: "S1".into() }, Role::Measured, Role::Ignore]);
        assert_eq!(d.columns[1].values, vec![Some(1.0), Some(2.0), None]);
        assert_eq!(d.columns[3].target, "S2");
        assert_eq!(d.n_values(), 4);
        assert_eq!((d.start, d.readout), (StartChoice::ModelInitial, ReadOut::EachTime));
    }

    #[test]
    fn tsv_and_unnamed_time() {
        let t = "min\tpERK\n0\t0.1\n5\t0.6\n10\t0.9\n";
        let mut d = Dataset::parse(t, "run", "x.tsv").unwrap();
        d.guess_roles(&["ERK".into()], &[]);
        assert_eq!(d.columns[0].role, Role::Time);
        assert_eq!(d.columns[1].role, Role::Measured);
        assert_eq!(d.columns[1].target, "");
    }

    #[test]
    fn time_course_at_several_doses() {
        let t = "time,EGF_ngml,pERK,pERK_sd\n0,0,0.02,0.01\n5,0,0.03,0.01\n0,10,0.02,0.01\n5,10,0.61,0.05\n0,50,0.02,0.01\n5,50,0.88,0.06\n";
        let mut d = Dataset::parse(t, "egf", "x.csv").unwrap();
        d.guess_roles(&["EGF".into(), "pERK".into()], &["k1".into()]);
        let roles: Vec<Role> = d.columns.iter().map(|c| c.role.clone()).collect();
        assert_eq!(roles, vec![Role::Time, Role::Input, Role::Measured, Role::Error { of: "pERK".into() }]);
        assert_eq!(d.columns[1].sets, "EGF");
        assert_eq!((d.start, d.readout), (StartChoice::AtRestBaseline, ReadOut::EachTime));
    }

    #[test]
    fn dose_response_and_groups() {
        let t = "L,line,Rp\n0.1,wt,0.1\n1,wt,0.4\n10,wt,0.8\n0.1,ko,0.05\n1,ko,0.2\n10,ko,0.5\n";
        let mut d = Dataset::parse(t, "dr", "x.csv").unwrap();
        d.guess_roles(&["R".into(), "Rp".into()], &["L".into(), "kon".into()]);
        let roles: Vec<Role> = d.columns.iter().map(|c| c.role.clone()).collect();
        assert_eq!(roles, vec![Role::Input, Role::Group, Role::Measured]);
        assert_eq!(d.columns[0].sets, "L");
        assert_eq!(d.group_values(), vec!["wt".to_string(), "ko".to_string()]);
        assert_eq!((d.start, d.readout), (StartChoice::AtRestBaseline, ReadOut::SteadyState));
    }
}
