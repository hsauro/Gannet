//! The PEtab view: the problem as built, in PEtab's tables (read-only). The same text Export writes, so what is
//! shown here is what a PEtab tool reads.

use elegance::TabBar;
use std::sync::Arc;

const TABS: [&str; 6] = ["Parameters", "Conditions", "Observables", "Measurements", "problem.yaml", "Model (SBML)"];
const FILES: [&str; 6] = ["parameters.tsv", "conditions.tsv", "observables.tsv", "measurements.tsv", "problem.yaml", "model.xml"];

pub fn show(ui: &mut egui::Ui, tab: &mut usize, compiled: Option<Result<Arc<calib_core::Compiled>, String>>) {
    egui::CentralPanel::default().show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.heading("PEtab view");
            ui.weak("The problem as built from the screens, in PEtab's tables. Read-only: change it in Setup and Fit. File > Export PEtab writes these files.");
        });
        let c = match compiled {
            None => { ui.label("Fix the red items in Setup first; then the problem can be built."); return; }
            Some(Err(e)) => { ui.colored_label(ui.visuals().error_fg_color, e); return; }
            Some(Ok(c)) => c,
        };
        ui.add(TabBar::new(tab, TABS));
        ui.add_space(6.0);
        let tables = calib_core::petab::tables(&c.def);
        let Some((_, text)) = tables.iter().find(|t| t.0 == FILES[(*tab).min(5)]) else { return };
        egui::ScrollArea::both().id_salt(("calib_petab", *tab)).auto_shrink([false, false]).show(ui, |ui| {
            if FILES[*tab].ends_with(".tsv") {
                let mut lines = text.lines();
                let head: Vec<&str> = lines.next().unwrap_or("").split('\t').collect();
                let rows: Vec<Vec<&str>> = lines.map(|l| l.split('\t').collect()).collect();
                ui.weak(format!("{} rows", rows.len()));
                egui::Grid::new(("calib_petab_grid", *tab)).striped(true).spacing([16.0, 4.0]).show(ui, |ui| {
                    for h in &head { ui.strong(*h); }
                    ui.end_row();
                    for r in rows.iter().take(2000) {
                        for k in 0..head.len() { ui.label(egui::RichText::new(*r.get(k).unwrap_or(&"")).monospace()); }
                        ui.end_row();
                    }
                });
                if rows.len() > 2000 { ui.weak(format!("... {} more rows", rows.len() - 2000)); }
            } else {
                ui.label(egui::RichText::new(text).monospace());
            }
        });
    });
}
