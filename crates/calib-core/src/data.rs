//! Data sets: tables whose columns each play one role, read from CSV or TSV text, with the roles guessed.

use serde::{Deserialize, Serialize};

/// What a column is. Input and Group come in M2.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Role {
    Time,
    Measured,
    /// Standard deviation of the Measured column named `of`.
    Error { of: String },
    Ignore,
}

impl Role {
    pub fn label(&self) -> String {
        match self {
            Role::Time => "Time".into(),
            Role::Measured => "Measured".into(),
            Role::Error { of } => format!("Error of {of}"),
            Role::Ignore => "Ignore".into(),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Column {
    pub name: String,
    pub role: Role,
    /// None: a blank or missing cell (never read as zero).
    pub values: Vec<Option<f64>>,
    /// Every non-blank cell is a number.
    pub numeric: bool,
    /// Measured columns: the model quantity it is ("" = not connected).
    #[serde(default)]
    pub target: String,
    /// Measured columns: take errors from an Error column when there is one (false: estimate them).
    #[serde(default = "yes")]
    pub use_error_column: bool,
    /// The role was guessed, not chosen (shown as a suggestion).
    #[serde(default)]
    pub guessed: bool,
}

fn yes() -> bool { true }

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Dataset {
    pub name: String,
    /// Where it came from (a file name, or "pasted").
    pub source: String,
    pub columns: Vec<Column>,
    /// Ticked in the data set list: included in the fit.
    #[serde(default = "yes")]
    pub enabled: bool,
}

impl Dataset {
    pub fn n_rows(&self) -> usize { self.columns.first().map_or(0, |c| c.values.len()) }
    pub fn time_column(&self) -> Option<&Column> { self.columns.iter().find(|c| c.role == Role::Time) }
    pub fn measured(&self) -> impl Iterator<Item = &Column> { self.columns.iter().filter(|c| c.role == Role::Measured) }
    /// The Error column of Measured column `name`, if any.
    pub fn error_column(&self, name: &str) -> Option<&Column> {
        self.columns.iter().find(|c| matches!(&c.role, Role::Error { of } if of == name))
    }
    pub fn n_values(&self) -> usize { self.measured().map(|c| c.values.iter().flatten().count()).sum() }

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
            Column { name, role: Role::Ignore, values, numeric, target: String::new(), use_error_column: true, guessed: false }
        }).collect();
        Ok(Dataset { name: name.to_string(), source: source.to_string(), columns, enabled: true })
    }

    /// Guess every column's role, and connect Measured columns whose name matches a model species.
    pub fn guess_roles(&mut self, species: &[String]) {
        let names: Vec<String> = self.columns.iter().map(|c| c.name.clone()).collect();
        let mut have_time = false;
        for c in &mut self.columns {
            c.guessed = true;
            c.role = if !c.numeric { Role::Ignore }
                else if !have_time && is_time_name(&c.name) { have_time = true; Role::Time }
                else if let Some(of) = error_of(&c.name, &names) { Role::Error { of } }
                else { Role::Measured };
        }
        // No column named like time: a first column that never decreases is taken as time.
        if !have_time {
            if let Some(c) = self.columns.first_mut() {
                let v: Vec<f64> = c.values.iter().flatten().copied().collect();
                if c.role == Role::Measured && v.len() >= 2 && v.windows(2).all(|w| w[1] >= w[0]) { c.role = Role::Time; }
            }
        }
        for c in &mut self.columns {
            if c.role == Role::Measured && c.target.is_empty() { c.target = match_species(&c.name, species).unwrap_or_default(); }
        }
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
pub fn match_species(name: &str, species: &[String]) -> Option<String> {
    let n = name.trim();
    if let Some(s) = species.iter().find(|s| *s == n) { return Some(s.clone()); }
    let base = n.trim_start_matches('[').split([']', ' ', '(']).next().unwrap_or("").trim().to_ascii_lowercase();
    species.iter().find(|s| s.to_ascii_lowercase() == base).cloned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roles_are_guessed() {
        let t = "time,S1,S1_sd,S2,note\n0,1,0.1,,a\n1,2,0.1,3,b\n2,NA,0.2,4,c\n";
        let mut d = Dataset::parse(t, "run", "x.csv").unwrap();
        d.guess_roles(&["S1".into(), "S2".into()]);
        let roles: Vec<Role> = d.columns.iter().map(|c| c.role.clone()).collect();
        assert_eq!(roles, vec![Role::Time, Role::Measured, Role::Error { of: "S1".into() }, Role::Measured, Role::Ignore]);
        assert_eq!(d.columns[1].values, vec![Some(1.0), Some(2.0), None]);
        assert_eq!(d.columns[3].target, "S2");
        assert_eq!(d.n_values(), 4);
    }

    #[test]
    fn tsv_and_unnamed_time() {
        let t = "min\tpERK\n0\t0.1\n5\t0.6\n10\t0.9\n";
        let mut d = Dataset::parse(t, "run", "x.tsv").unwrap();
        d.guess_roles(&["ERK".into()]);
        assert_eq!(d.columns[0].role, Role::Time);
        assert_eq!(d.columns[1].role, Role::Measured);
        assert_eq!(d.columns[1].target, "");
    }
}
