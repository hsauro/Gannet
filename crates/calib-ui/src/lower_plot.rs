//! The plot under the fit plot: Residuals, Profiles or Bootstrap, chosen with a switch above it. The divider
//! between the two plots can be dragged, and Enlarge gives the lower plot the whole column. Profiles show one plot
//! per parameter or all together (against the fold change from the best value); the bootstrap shows histograms or
//! a scatter of one parameter against another. A parameter list chooses which parameters are shown.

use crate::fit::FitResult;
use crate::{num, series_color};
use calib_core::Compiled;
use egui_plot::{Bar, BarChart, HLine, Legend, Line, LineStyle, Plot, Points, VLine};
use elegance::{Accent, Button, ButtonSize, SegmentedControl};

#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum View { #[default] Residuals, Profiles, Bootstrap }

pub(crate) struct LowerState {
    pub(crate) view: View,
    /// Share of the column's height the fit plot takes.
    pub(crate) split: f32,
    /// The lower plot has the whole column.
    pub(crate) enlarged: bool,
    /// Profiles all on one plot (else one plot each).
    pub(crate) together: bool,
    /// Bootstrap as a scatter of two parameters (else histograms).
    pub(crate) pair: bool,
    pub(crate) pair_xy: (usize, usize),
    /// Free-parameter indices the user hid.
    pub(crate) hidden: Vec<usize>,
}

impl Default for LowerState {
    fn default() -> Self { LowerState { view: View::Residuals, split: 0.64, enlarged: false, together: false, pair: false, pair_xy: (0, 1), hidden: vec![] } }
}

/// What the lower plot asks the workspace to do.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum LowerAction { None, RunProfiles, RunBootstrap }

/// The draggable bar between the fit plot and the lower plot; changes `split` (of `total` points of height).
pub(crate) fn divider(ui: &mut egui::Ui, st: &mut LowerState, total: f32) {
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 10.0), egui::Sense::drag());
    let hot = resp.hovered() || resp.dragged();
    if hot { ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeVertical); }
    if resp.dragged() && total > 0.0 { st.split = (st.split + resp.drag_delta().y / total).clamp(0.2, 0.85); }
    if resp.double_clicked() { st.split = 0.64; }
    let c = if hot { ui.visuals().widgets.hovered.fg_stroke.color } else { ui.visuals().widgets.noninteractive.bg_stroke.color };
    let mid = rect.center();
    ui.painter().line_segment([egui::pos2(mid.x - 24.0, mid.y), egui::pos2(mid.x + 24.0, mid.y)], egui::Stroke::new(3.0, c));
    resp.on_hover_text("Drag to share the height between the plots; double-click to reset");
}

/// The switch row above the lower plot (with Enlarge at its right), and under it the options of the current view.
pub(crate) fn header(ui: &mut egui::Ui, st: &mut LowerState, r: Option<&FitResult>) {
    ui.horizontal(|ui| {
        let mut k = st.view as usize;
        ui.add(SegmentedControl::new(&mut k, ["Residuals", "Profiles", "Bootstrap"]).size(elegance::SegmentedSize::Small).id_salt("calib_lower_switch"));
        st.view = [View::Residuals, View::Profiles, View::Bootstrap][k.min(2)];
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let (label, tip) = if st.enlarged { ("Restore", "Give the fit plot its space back") } else { ("Enlarge", "Give this plot the whole column") };
            if ui.add(Button::new(label).size(ButtonSize::Small).outline()).on_hover_text(tip).clicked() { st.enlarged = !st.enlarged; }
        });
    });
    let c = r.map(|r| &r.compiled);
    match st.view {
        View::Residuals => {}
        View::Profiles => if let (Some(c), Some(p)) = (c, r.and_then(|r| r.profiles.as_ref())) {
            ui.horizontal(|ui| {
                let mut t = st.together as usize;
                ui.add(SegmentedControl::new(&mut t, ["One each", "All together"]).size(elegance::SegmentedSize::Small).id_salt("calib_prof_layout"));
                st.together = t == 1;
                ui.add_space(8.0);
                params_menu(ui, st, c, &p.params.iter().map(|v| v.free_index).collect::<Vec<_>>());
            });
        },
        View::Bootstrap => if let (Some(c), Some(b)) = (c, r.and_then(|r| r.boot.as_ref())) {
            ui.horizontal(|ui| {
                let mut t = st.pair as usize;
                ui.add(SegmentedControl::new(&mut t, ["Histograms", "Pair"]).size(elegance::SegmentedSize::Small).id_salt("calib_boot_layout"));
                st.pair = t == 1;
                ui.add_space(8.0);
                let idx: Vec<usize> = b.params.iter().map(|v| v.free_index).collect();
                if st.pair { pair_menus(ui, st, c, &idx); } else { params_menu(ui, st, c, &idx); }
            });
        },
    }
}

/// "Parameters (n of m)": tick which parameters to show.
fn params_menu(ui: &mut egui::Ui, st: &mut LowerState, c: &Compiled, idx: &[usize]) {
    let shown = idx.iter().filter(|k| !st.hidden.contains(k)).count();
    ui.menu_button(egui::RichText::new(format!("Parameters ({shown} of {})", idx.len())).small(), |ui| {
        ui.horizontal(|ui| {
            if ui.small_button("All").clicked() { st.hidden.retain(|k| !idx.contains(k)); }
            if ui.small_button("None").clicked() { for k in idx { if !st.hidden.contains(k) { st.hidden.push(*k); } } }
        });
        ui.separator();
        for &k in idx {
            let mut on = !st.hidden.contains(&k);
            if ui.checkbox(&mut on, &c.free[k].label).changed() {
                if on { st.hidden.retain(|h| *h != k); } else { st.hidden.push(k); }
            }
        }
    });
}

/// The two parameters of the bootstrap scatter.
fn pair_menus(ui: &mut egui::Ui, st: &mut LowerState, c: &Compiled, idx: &[usize]) {
    if idx.len() < 2 { return; }
    if !idx.contains(&st.pair_xy.0) { st.pair_xy.0 = idx[0]; }
    if !idx.contains(&st.pair_xy.1) || st.pair_xy.1 == st.pair_xy.0 { st.pair_xy.1 = *idx.iter().find(|&&k| k != st.pair_xy.0).unwrap(); }
    for (salt, which) in [("calib_pair_x", 0), ("calib_pair_y", 1)] {
        ui.label(if which == 0 { "x" } else { "y" });
        let cur = if which == 0 { st.pair_xy.0 } else { st.pair_xy.1 };
        egui::ComboBox::from_id_salt(salt).selected_text(c.free[cur].label.clone()).show_ui(ui, |ui| {
            for &k in idx {
                let slot = if which == 0 { &mut st.pair_xy.0 } else { &mut st.pair_xy.1 };
                ui.selectable_value(slot, k, &c.free[k].label);
            }
        });
    }
}

/// When there is nothing to draw: say why, and offer to run it (or show its progress).
fn empty(ui: &mut egui::Ui, text: &str, running: Option<(usize, usize)>, button: &str) -> bool {
    ui.add_space(20.0);
    let mut go = false;
    ui.vertical_centered(|ui| {
        ui.label(text);
        ui.add_space(8.0);
        match running {
            Some((d, n)) => { ui.horizontal(|ui| { ui.spinner(); ui.label(format!("Running: {d} of {n}")); }); }
            None => { go = ui.add(Button::new(button).accent(Accent::Blue).size(ButtonSize::Small)).clicked(); }
        }
    });
    go
}

/// Profiles, as `st` says. `running`: progress of a profile run, if one is going.
pub(crate) fn profiles(ui: &mut egui::Ui, st: &LowerState, r: Option<&FitResult>, running: Option<(usize, usize)>) -> LowerAction {
    let Some(r) = r else { ui.weak("Run a fit first."); return LowerAction::None; };
    let Some(p) = &r.profiles else {
        let go = empty(ui, "No profiles yet. Each parameter is moved step by step while the others are re-fitted; where the fit gets clearly worse, its 95% interval ends.",
                       running, "Check with profiles");
        return if go { LowerAction::RunProfiles } else { LowerAction::None };
    };
    let dark = ui.visuals().dark_mode;
    let warn = ui.visuals().warn_fg_color;
    let c = &r.compiled;
    let shown: Vec<(usize, &calib_core::uncertainty::ProfileView)> = p.params.iter().enumerate().filter(|(_, v)| !st.hidden.contains(&v.free_index)).collect();
    if shown.is_empty() { ui.weak("No parameter is ticked in Parameters."); return LowerAction::None; }
    let h = ui.available_height().max(120.0);
    if st.together {
        // every profile against log10(value / best value), so parameters of any size share the axis
        let mut skipped = vec![];
        Plot::new("calib_prof_all").height(h - 34.0).legend(Legend::default()).x_axis_label("log10(value / best value)").y_axis_label("worse by (-log L)")
            .show(ui, |pl| {
                pl.hline(HLine::new("95% threshold", p.threshold).color(warn).style(LineStyle::dashed_dense()));
                for (i, v) in &shown {
                    let best = c.free[v.free_index].unscale(r.summary.theta[v.free_index]);
                    if !(best > 0.0) { skipped.push(v.label.clone()); continue; }
                    let pts: Vec<[f64; 2]> = v.points.iter().filter(|q| q[0] > 0.0).map(|q| [(q[0] / best).log10(), q[1]]).collect();
                    pl.line(Line::new(v.label.clone(), pts).color(series_color(*i, dark)).width(2.0));
                }
            });
        if skipped.is_empty() { ui.weak("Steep, narrow valley: well determined. Wide or open at a side: poorly determined there."); }
        else { ui.weak(format!("Not shown here (best value not above 0): {}. Use One each.", skipped.join(", "))); }
    } else {
        let cols = if ui.available_width() > 480.0 && shown.len() > 1 { 2 } else { 1 };
        let rows = shown.len().div_ceil(cols);
        let cell_h = ((h - 8.0) / rows.min(2) as f32 - 34.0).max(120.0);
        let w = (ui.available_width() - 12.0 * (cols as f32 - 1.0)) / cols as f32;
        egui::ScrollArea::vertical().id_salt("calib_prof_scroll").show(ui, |ui| {
            for chunk in shown.chunks(cols) {
                ui.horizontal(|ui| {
                    for (i, v) in chunk {
                        ui.allocate_ui(egui::vec2(w, cell_h + 26.0), |ui| {
                            ui.vertical(|ui| {
                                ui.horizontal(|ui| {
                                    ui.strong(&v.label);
                                    crate::fit::verdict_label(ui, v.verdict.kind);
                                    ui.weak(format!("{} to {}", num(v.verdict.lower), num(v.verdict.upper)));
                                });
                                let f = c.free_param(v.free_index);
                                let tx = |x: f64| if f.log { x.log10() } else { x };
                                let pts: Vec<[f64; 2]> = v.points.iter().map(|q| [tx(q[0]), q[1]]).collect();
                                let best = tx(f.unscale(r.summary.theta[v.free_index]));
                                let weak = ui.visuals().weak_text_color();
                                Plot::new(("calib_profile_r", *i)).width(w).height(cell_h)
                                    .x_axis_label(if f.log { format!("{} (log10)", v.label) } else { v.label.clone() }).y_axis_label("worse by")
                                    .show(ui, |pl| {
                                        pl.hline(HLine::new("95% threshold", p.threshold).color(warn).style(LineStyle::dashed_dense()));
                                        pl.vline(VLine::new("best fit", best).color(weak).style(LineStyle::dotted_dense()));
                                        pl.line(Line::new(v.label.clone(), pts).color(series_color(*i, dark)).width(2.0));
                                    });
                            });
                        });
                    }
                });
                ui.add_space(4.0);
            }
        });
    }
    LowerAction::None
}

/// The bootstrap, as `st` says.
pub(crate) fn bootstrap(ui: &mut egui::Ui, st: &LowerState, r: Option<&FitResult>, running: Option<(usize, usize)>) -> LowerAction {
    let Some(r) = r else { ui.weak("Run a fit first."); return LowerAction::None; };
    let Some(b) = &r.boot else {
        let go = empty(ui, "No bootstrap yet. The fit is repeated on many new data sets; the spread of the estimates shows how well the data fix them. \
                            The number and kind of replicates are on the Uncertainty tab.", running, "Run the bootstrap");
        return if go { LowerAction::RunBootstrap } else { LowerAction::None };
    };
    let dark = ui.visuals().dark_mode;
    let c = &r.compiled;
    let h = ui.available_height().max(120.0);
    let warn = ui.visuals().warn_fg_color;
    if st.pair {
        let (Some(vx), Some(vy)) = (b.params.iter().find(|v| v.free_index == st.pair_xy.0), b.params.iter().find(|v| v.free_index == st.pair_xy.1)) else {
            ui.weak("The scatter needs two estimated parameters."); return LowerAction::None;
        };
        let (fx, fy) = (c.free_param(vx.free_index), c.free_param(vy.free_index));
        let tx = |x: f64| if fx.log { x.log10() } else { x };
        let ty = |y: f64| if fy.log { y.log10() } else { y };
        let pts: Vec<[f64; 2]> = vx.values.iter().zip(&vy.values).map(|(&x, &y)| [tx(x), ty(y)]).filter(|p| p[0].is_finite() && p[1].is_finite()).collect();
        let best = [tx(fx.unscale(r.summary.theta[vx.free_index])), ty(fy.unscale(r.summary.theta[vy.free_index]))];
        let lab = |l: &str, log: bool| if log { format!("{l} (log10)") } else { l.to_string() };
        Plot::new("calib_boot_pair").height(h - 34.0).legend(Legend::default()).x_axis_label(lab(&vx.label, fx.log)).y_axis_label(lab(&vy.label, fy.log))
            .show(ui, |pl| {
                pl.points(Points::new("replicates", pts).color(series_color(0, dark).gamma_multiply(0.7)).radius(2.5).filled(true));
                pl.points(Points::new("best fit", vec![best]).color(warn).radius(6.0).shape(egui_plot::MarkerShape::Diamond).filled(true));
            });
        ui.weak("Each dot is one replicate fit. A tilted or curved cloud: the two trade off against each other.");
        return LowerAction::None;
    }
    let shown: Vec<(usize, &calib_core::uncertainty::BootView)> = b.params.iter().enumerate().filter(|(_, v)| !st.hidden.contains(&v.free_index)).collect();
    if shown.is_empty() { ui.weak("No parameter is ticked in Parameters."); return LowerAction::None; }
    let cols = if ui.available_width() > 480.0 && shown.len() > 1 { 2 } else { 1 };
    let rows = shown.len().div_ceil(cols);
    let cell_h = ((h - 8.0) / rows.min(2) as f32 - 34.0).max(110.0);
    let w = (ui.available_width() - 12.0 * (cols as f32 - 1.0)) / cols as f32;
    egui::ScrollArea::vertical().id_salt("calib_boot_scroll").show(ui, |ui| {
        for chunk in shown.chunks(cols) {
            ui.horizontal(|ui| {
                for (i, v) in chunk {
                    ui.allocate_ui(egui::vec2(w, cell_h + 26.0), |ui| {
                        ui.vertical(|ui| {
                            ui.horizontal(|ui| {
                                ui.strong(&v.label);
                                ui.weak(format!("median {}, 95%: {} to {}", num(v.median), num(v.lower), num(v.upper)));
                                if v.at_bound { ui.colored_label(warn, "at a bound").on_hover_text("The fit is at a bound: this interval can look narrower than it is. Check the profile."); }
                            });
                            let f = c.free_param(v.free_index);
                            let tx = |x: f64| if f.log { x.log10() } else { x };
                            let xs: Vec<f64> = v.values.iter().map(|&x| tx(x)).filter(|x| x.is_finite()).collect();
                            if xs.len() < 2 { ui.weak("Too few replicates to draw."); return; }
                            let (lo, hi) = (xs.iter().copied().fold(f64::INFINITY, f64::min), xs.iter().copied().fold(f64::NEG_INFINITY, f64::max));
                            let nb = 24usize;
                            let bw = ((hi - lo) / nb as f64).max(1e-12);
                            let mut counts = vec![0usize; nb];
                            for x in &xs { counts[(((x - lo) / bw) as usize).min(nb - 1)] += 1; }
                            let bars: Vec<Bar> = counts.iter().enumerate().map(|(k, &n)| Bar::new(lo + (k as f64 + 0.5) * bw, n as f64).width(bw * 0.9)).collect();
                            let best = tx(f.unscale(r.summary.theta[v.free_index]));
                            let weak = ui.visuals().weak_text_color();
                            Plot::new(("calib_boot_r", *i)).width(w).height(cell_h).include_y(0.0)
                                .x_axis_label(if f.log { format!("{} (log10)", v.label) } else { v.label.clone() }).y_axis_label("replicates")
                                .show(ui, |pl| {
                                    pl.bar_chart(BarChart::new(v.label.clone(), bars).color(series_color(*i, dark)));
                                    pl.vline(VLine::new("best fit", best).color(warn).width(2.0));
                                    for x in [v.lower, v.upper] { pl.vline(VLine::new("95% interval", tx(x)).color(weak).style(LineStyle::dashed_dense())); }
                                });
                        });
                    });
                }
            });
            ui.add_space(4.0);
        }
    });
    LowerAction::None
}
