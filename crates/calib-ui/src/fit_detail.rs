//! The Statistics and Estimates tabs: the numbers an expert wants after a fit, grouped so that Results can stay
//! short. Statistics: how the optimizer ran and how well the model fits, overall, per data set and per measured
//! quantity. Estimates: each parameter's initial guess, fitted value, standard error and interval, and the
//! correlation and covariance matrices. The tables come from `calib_core::tables` (the HTML report uses the same);
//! each tab can be copied as plain text.

use crate::fit::{FitWorkspace, verdict_label};
use calib_core::Project;
use calib_core::tables::{self, Row};
use elegance::{Button, ButtonSize};

/// A label/value section with explanations on hover.
fn rows_ui(ui: &mut egui::Ui, id: &str, rows: &[Row], warn_status: bool) {
    egui::Grid::new(id).num_columns(2).spacing([24.0, 6.0]).show(ui, |ui| {
        for (label, value, tip) in rows {
            ui.label(label.as_str()).on_hover_text(*tip);
            if warn_status && label == "Status" { ui.colored_label(ui.visuals().warn_fg_color, value.as_str()); } else { ui.strong(value.as_str()); }
            ui.end_row();
        }
    });
}

/// A table with a header (cells left-aligned: a right-to-left cell in the last column would stretch to the panel
/// edge).
fn table_ui(ui: &mut egui::Ui, id: &str, head: &[&str], rows: &[Vec<String>], tips: &[(&str, &str)]) {
    egui::Grid::new(id).striped(true).num_columns(head.len()).spacing([24.0, 6.0]).show(ui, |ui| {
        for h in head {
            let r = ui.strong(*h);
            if let Some((_, t)) = tips.iter().find(|t| t.0 == *h) { r.on_hover_text(*t); }
        }
        ui.end_row();
        for r in rows {
            for c in r { ui.label(c.as_str()); }
            ui.end_row();
        }
    });
}

fn heading(ui: &mut egui::Ui, text: &str) {
    ui.add_space(10.0);
    ui.label(egui::RichText::new(text).strong().size(16.0));
    ui.add_space(4.0);
}

/// "Copy as text" at the right of a tab's first line, with "Copied" beside it for two seconds; returns true when
/// pressed.
fn copy_button(ui: &mut egui::Ui, what: &str) -> bool {
    let id = ui.scope_id().with(("calib_copied", what));
    let now = ui.input(|i| i.time);
    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
        let pressed = ui.add(Button::new("Copy as text").size(ButtonSize::Small).outline()).on_hover_text(format!("Copy {what} to the clipboard as plain text")).clicked();
        if pressed { ui.ctx().data_mut(|d| d.insert_temp(id, now)); }
        if let Some(t) = ui.ctx().data(|d| d.get_temp::<f64>(id)) {
            if now - t < 2.0 { ui.weak("Copied to the clipboard"); ui.ctx().request_repaint_after(std::time::Duration::from_millis(250)); }
        }
        pressed
    }).inner
}

/// The correlation matrix, coloured by strength.
fn corr_ui(ui: &mut egui::Ui, labels: &[String], corr: &[f64]) {
    let m = labels.len();
    egui::Grid::new("calib_corr").spacing([6.0, 2.0]).show(ui, |ui| {
        ui.label("");
        for l in labels { ui.weak(short(l)); }
        ui.end_row();
        for a in 0..m {
            ui.weak(short(&labels[a]));
            for b in 0..m {
                let v = corr[a * m + b];
                let strength = if v.is_finite() { v.abs() as f32 } else { 0.0 };
                let base = if v >= 0.0 { egui::Color32::from_rgb(0x2e, 0x7d, 0xd2) } else { egui::Color32::from_rgb(0xd5, 0x5e, 0x00) };
                let fill = base.gamma_multiply(0.15 + 0.75 * strength);
                egui::Frame::NONE.fill(fill).inner_margin(egui::Margin::symmetric(6, 2)).show(ui, |ui| {
                    ui.label(if v.is_finite() { format!("{v:.2}") } else { "-".into() });
                });
            }
            ui.end_row();
        }
    });
}

fn short(s: &str) -> String { if s.chars().count() > 14 { format!("{}...", s.chars().take(12).collect::<String>()) } else { s.to_string() } }

impl FitWorkspace {
    pub(crate) fn statistics_tab(&mut self, ui: &mut egui::Ui, project: &Project) {
        let Some(r) = &self.result else { ui.label("Run a fit to see how the optimizer ran and how well the model fits."); return; };
        let st = match &r.stats { Ok(s) => s, Err(e) => { ui.colored_label(ui.visuals().warn_fg_color, format!("No statistics: {e}")); return; } };
        let (run, fit) = (tables::run_rows(&r.summary, Some(r.threads)), tables::fit_rows(&r.summary, st));
        let (per_set, per_q) = tables::breakdown(project, st);
        let show_q = per_q.len() > per_set.len();
        let mut copy = false;
        ui.horizontal(|ui| {
            ui.label(egui::RichText::new("How the fit ran").strong().size(16.0));
            copy = copy_button(ui, "these statistics");
        });
        ui.add_space(4.0);
        rows_ui(ui, "calib_stat_run", &run, !r.summary.converged);
        heading(ui, "How well the model fits");
        rows_ui(ui, "calib_stat_fit", &fit, false);
        ui.weak("Hover a name for what it means.");
        heading(ui, "Per data set");
        table_ui(ui, "calib_stat_sets", &tables::SET_HEAD, &per_set, &[("Share", tables::SHARE_TIP)]);
        if show_q {
            heading(ui, "Per measured quantity");
            table_ui(ui, "calib_stat_q", &tables::Q_HEAD, &per_q, &[("Share", tables::SHARE_TIP)]);
        }
        if copy {
            let mut t = String::from("How the fit ran\n") + &tables::text_rows(&run) + "\nHow well the model fits\n" + &tables::text_rows(&fit)
                + "\n" + &tables::text_table(&tables::SET_HEAD, &per_set);
            if show_q { t += "\n"; t += &tables::text_table(&tables::Q_HEAD, &per_q); }
            ui.ctx().copy_text(t);
        }
    }

    pub(crate) fn estimates_tab(&mut self, ui: &mut egui::Ui) {
        let Some(r) = &self.result else { ui.label("Run a fit to see the estimates, their standard errors and correlations."); return; };
        let rows = tables::estimate_rows(&r.compiled, &r.summary, r.quick.as_ref().ok(), r.profiles.as_ref());
        let mut copy = false;
        ui.horizontal(|ui| {
            ui.label(egui::RichText::new("Parameter estimates").strong().size(16.0));
            copy = copy_button(ui, "the estimates and matrices");
        });
        ui.add_space(4.0);
        let last = tables::EST_HEAD.len() - 1;
        egui::Grid::new("calib_est").striped(true).num_columns(tables::EST_HEAD.len()).spacing([24.0, 6.0]).show(ui, |ui| {
            for h in tables::EST_HEAD { let l = ui.strong(h); if let Some((_, t)) = tables::EST_TIPS.iter().find(|t| t.0 == h) { l.on_hover_text(*t); } }
            ui.end_row();
            for row in &rows {
                for (j, c) in row.cells.iter().enumerate() {
                    if j == 0 { ui.label(c.as_str()); }
                    else if j == last { match row.verdict { Some(k) => { verdict_label(ui, k).on_hover_text(format!("From the {}", row.from)); } None => { ui.weak(c.as_str()); } } }
                    else { ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| ui.label(c.as_str())); }
                }
                ui.end_row();
            }
        });
        ui.add_space(4.0);
        ui.weak("Standard errors assume the model is close to linear near the best fit. For log-scale parameters they are approximate; profiles (Uncertainty tab) are more reliable.");
        let cells: Vec<Vec<String>> = rows.iter().map(|r| r.cells.clone()).collect();
        let mut text = tables::text_table(&tables::EST_HEAD, &cells);
        let priors: Vec<Vec<String>> = tables::priors(&r.compiled).into_iter().map(|(l, d)| vec![l, d]).collect();
        if !priors.is_empty() {
            heading(ui, "Priors");
            table_ui(ui, "calib_priors", &["Parameter", "Prior"], &priors, &[]);
            ui.weak("The estimates combine the data with these priors. Right-click a parameter in the grid to change one.");
            text += "\nPriors\n";
            text += &tables::text_table(&["Parameter", "Prior"], &priors);
        }
        match &r.quick {
            Ok(q) => if let Some((labels, corr, cov)) = tables::matrices(&r.compiled, &r.summary, q) {
                heading(ui, "Correlation matrix");
                corr_ui(ui, &labels, &corr);
                for n in r.compiled.correlation_notes(q) { ui.colored_label(ui.visuals().warn_fg_color, n); }
                heading(ui, "Covariance matrix");
                let head: Vec<&str> = std::iter::once("").chain(labels.iter().map(|l| l.as_str())).collect();
                let cov_rows = tables::matrix_rows(&labels, &cov, tables::cov_cell);
                table_ui(ui, "calib_cov", &head, &cov_rows, &[]);
                ui.weak("In the parameters' own units. Noise levels are left out of both matrices.");
                text += "\nCorrelation matrix\n";
                text += &tables::text_table(&head, &tables::matrix_rows(&labels, &corr, tables::corr_cell));
                text += "\nCovariance matrix\n";
                text += &tables::text_table(&head, &cov_rows);
            },
            Err(e) => { ui.colored_label(ui.visuals().warn_fg_color, crate::fit::quick_unavailable(&r.compiled, e).replace("No quick verdicts", "No standard errors")); }
        }
        if copy { ui.ctx().copy_text(text); }
    }
}
