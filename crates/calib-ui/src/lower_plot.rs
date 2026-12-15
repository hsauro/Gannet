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
    /// Bootstrap as a grid of every pair (a corner plot): scatters below the diagonal, histograms on it.
    pub(crate) corner: bool,
    pub(crate) pair_xy: (usize, usize),
    /// Free-parameter indices the user hid.
    pub(crate) hidden: Vec<usize>,
    /// Columns of the profile and histogram grids: 0 is automatic (all the plots at once where they fit).
    pub(crate) cols: usize,
    /// The grid's plots ignore the mouse wheel and dragging, so the wheel scrolls the whole grid.
    pub(crate) lock_plots: bool,
    /// Profiles of log-scale parameters drawn against the value itself (else against log10 of it).
    pub(crate) prof_linear: bool,
    /// Bootstrap histograms and scatter of log-scale parameters drawn against the value itself (else log10).
    pub(crate) boot_linear: bool,
    /// Where the lower plot was drawn last frame: the size its Save plot button saves it at.
    pub(crate) last_rect: Option<egui::Rect>,
    /// Save plot was chosen this frame: true for PDF, false for PNG.
    pub(crate) save: Option<bool>,
}

impl Default for LowerState {
    fn default() -> Self { LowerState { view: View::Residuals, split: 0.64, enlarged: false, together: false, pair: false, corner: false, pair_xy: (0, 1), hidden: vec![], cols: 0, lock_plots: true, prof_linear: false, boot_linear: false, last_rect: None, save: None } }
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
            if st.last_rect.is_some() { st.save = crate::export::button(ui); }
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
                if !st.together {
                    grid_options(ui, st);
                    ui.checkbox(&mut st.prof_linear, egui::RichText::new("Linear axis").small()).on_hover_text(
                        "Draw the profiles of parameters fitted on a log scale against the value itself, not its log10. \
                         Easier to read for a well-determined parameter, and it shows plainly when zero fits; but a side \
                         that stays open over several decades is squeezed against zero, so check open sides on the log axis.");
                }
            });
        },
        View::Bootstrap => if let (Some(c), Some(b)) = (c, r.and_then(|r| r.boot.as_ref())) {
            ui.horizontal(|ui| {
                let mut t = if st.corner { 2 } else { st.pair as usize };
                ui.add(SegmentedControl::new(&mut t, ["Histograms", "Pair", "All pairs"]).size(elegance::SegmentedSize::Small).id_salt("calib_boot_layout"));
                (st.pair, st.corner) = (t == 1, t == 2);
                ui.add_space(8.0);
                let idx: Vec<usize> = b.params.iter().map(|v| v.free_index).collect();
                if st.pair { pair_menus(ui, st, c, &idx); }
                else if st.corner { params_menu(ui, st, c, &idx); lock_option(ui, st); }
                else { params_menu(ui, st, c, &idx); grid_options(ui, st); }
                ui.checkbox(&mut st.boot_linear, egui::RichText::new("Linear axis").small()).on_hover_text(
                    "Draw parameters fitted on a log scale against the value itself, not its log10 (the histograms are \
                     then binned on that axis). Easier to read for a well-determined parameter; a spread over several \
                     decades is squeezed against zero, so check wide ones on the log axis.");
            });
        },
    }
}

/// The grid's options: how many columns, and whether its plots catch the mouse wheel.
fn grid_options(ui: &mut egui::Ui, st: &mut LowerState) {
    ui.add_space(8.0);
    let label = |n: usize| if n == 0 { "Columns: auto".to_string() } else { format!("Columns: {n}") };
    egui::ComboBox::from_id_salt("calib_grid_cols").selected_text(egui::RichText::new(label(st.cols)).small()).show_ui(ui, |ui| {
        for n in 0..=4 { ui.selectable_value(&mut st.cols, n, label(n)); }
    }).response.on_hover_text("Auto: as few columns as show every plot at once, without scrolling, where they fit");
    lock_option(ui, st);
}

/// "Lock the plots": the grid's plots ignore the mouse wheel and dragging.
fn lock_option(ui: &mut egui::Ui, st: &mut LowerState) {
    ui.checkbox(&mut st.lock_plots, egui::RichText::new("Lock the plots").small()).on_hover_text(
        "The plots ignore the mouse wheel and dragging, so the wheel scrolls the whole set. Untick to zoom into one plot \
         (Ctrl + wheel, or drag a box with the right button); a double-click resets its view.");
}

/// The grid of small plots: columns (the user's, or the fewest that show all `n` at once where they fit, each at
/// least 220 points wide and 100 high) and each cell's height (the rows share `h` when they all fit).
fn grid(n: usize, width: f32, h: f32, cols: usize) -> (usize, f32) {
    const MIN_W: f32 = 220.0;
    const MIN_H: f32 = 100.0;
    const EXTRA: f32 = 34.0; // the title line and the gap under each row
    let most = ((width + 12.0) / (MIN_W + 12.0)).floor().max(1.0) as usize;
    let cols = if cols > 0 { cols.min(n.max(1)) } else {
        (1..=most.min(4).min(n.max(1))).find(|&c| (h - 8.0) / n.div_ceil(c) as f32 - EXTRA >= MIN_H).unwrap_or(most.min(4).min(n.max(1)))
    };
    let rows = n.div_ceil(cols);
    let all = (h - 8.0) / rows as f32 - EXTRA;
    let cell_h = if all >= MIN_H { all } else { ((h - 8.0) / rows.min(2) as f32 - EXTRA).max(120.0) };
    (cols, cell_h)
}

/// Room left of every grid row, so the left-hand plots' axis numbers and titles are not cut at the panel's edge.
const GRID_LEFT: f32 = 14.0;

/// Tick numbers for the small panels of a grid: none in the outer 8% of the axis, where they would run into the
/// neighbouring panel's.
fn edge_free(mark: egui_plot::GridMark, range: &std::ops::RangeInclusive<f64>) -> String {
    let (lo, hi) = (*range.start(), *range.end());
    let edge = 0.08 * (hi - lo);
    if mark.value < lo + edge || mark.value > hi - edge { String::new() } else { num(mark.value) }
}

/// A small plot of the grid, locked or not.
fn grid_plot<'a>(pl: Plot<'a>, st: &LowerState) -> Plot<'a> {
    if st.lock_plots { pl.allow_scroll(false).allow_zoom(false).allow_drag(false).allow_boxed_zoom(false) } else { pl }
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
        let shown_plot = Plot::new("calib_prof_all").height(h - 34.0).legend(Legend::default()).x_axis_label("log10(value / best value)").y_axis_label("worse by (-log L)")
            .show(ui, |pl| {
                pl.hline(HLine::new("95% threshold", p.threshold).color(warn).style(LineStyle::dashed_dense()));
                for (i, v) in &shown {
                    let best = c.free[v.free_index].unscale(r.summary.theta[v.free_index]);
                    if !(best > 0.0) { skipped.push(v.label.clone()); continue; }
                    let pts: Vec<[f64; 2]> = v.points.iter().filter(|q| q[0] > 0.0).map(|q| [(q[0] / best).log10(), q[1]]).collect();
                    pl.line(Line::new(v.label.clone(), pts).color(series_color(*i, dark)).width(2.0));
                }
            });
        crate::export::menu(&shown_plot.response, "profiles-together", &|ui| { profiles(ui, st, Some(r), None); });
        if skipped.is_empty() { ui.weak("Steep, narrow valley: well determined. Wide or open at a side: poorly determined there."); }
        else { ui.weak(format!("Not shown here (best value not above 0): {}. Use One each.", skipped.join(", "))); }
    } else {
        let (cols, cell_h) = grid(shown.len(), ui.available_width() - GRID_LEFT, h, st.cols);
        let w = (ui.available_width() - GRID_LEFT - 12.0 * (cols as f32 - 1.0)) / cols as f32;
        egui::ScrollArea::vertical().id_salt("calib_prof_scroll").show(ui, |ui| {
            for chunk in shown.chunks(cols) {
                ui.horizontal(|ui| {
                    ui.add_space(GRID_LEFT);
                    for (i, v) in chunk {
                        // one cell, its title and plot: drawn here, and again off screen when saved
                        let cell = |ui: &mut egui::Ui| -> egui::Response {
                            let dark = ui.visuals().dark_mode;
                            let warn = ui.visuals().warn_fg_color;
                            ui.vertical(|ui| {
                                ui.horizontal(|ui| {
                                    ui.strong(&v.label);
                                    crate::fit::verdict_label(ui, v.verdict.kind);
                                    ui.weak(format!("{} to {}", num(v.verdict.lower), num(v.verdict.upper)));
                                });
                                let f = c.free_param(v.free_index);
                                let log = f.log && !st.prof_linear;
                                let tx = |x: f64| if log { x.log10() } else { x };
                                let pts: Vec<[f64; 2]> = v.points.iter().map(|q| [tx(q[0]), q[1]]).collect();
                                let best = tx(f.unscale(r.summary.theta[v.free_index]));
                                let weak = ui.visuals().weak_text_color();
                                grid_plot(Plot::new(("calib_profile_r", *i)), st).width(w).height(cell_h)
                                    .x_axis_label(if log { format!("{} (log10)", v.label) } else { v.label.clone() }).y_axis_label("worse by")
                                    .show(ui, |pl| {
                                        pl.hline(HLine::new("95% threshold", p.threshold).color(warn).style(LineStyle::dashed_dense()));
                                        pl.vline(VLine::new("best fit", best).color(weak).style(LineStyle::dotted_dense()));
                                        pl.line(Line::new(v.label.clone(), pts).color(series_color(*i, dark)).width(2.0));
                                    }).response
                            }).inner
                        };
                        let shown = ui.allocate_ui(egui::vec2(w, cell_h + 26.0), |ui| { cell(ui); }).response;
                        crate::export::menu(&shown, &format!("profile-{}", v.label), &|ui| { cell(ui); });
                    }
                });
                ui.add_space(4.0);
            }
        });
    }
    LowerAction::None
}

/// Every pair of the shown parameters on a grid (a corner plot): below the diagonal, row i's parameter against
/// column j's, a dot per replicate and the best fit marked; on the diagonal, each parameter's histogram. A
/// parameter keeps its axis range down its column and across its row, so the panels line up; names only on the
/// bottom row and the left column. Panels at least 80 points square: more parameters scroll.
fn corner(ui: &mut egui::Ui, st: &LowerState, r: &FitResult, b: &calib_core::BootResult, h: f32) {
    let c = &r.compiled;
    // per shown parameter: label, axis label, values on its axis, best fit on its axis
    let mut ps: Vec<(String, String, Vec<f64>, f64)> = vec![];
    let shown: Vec<&calib_core::uncertainty::BootView> = b.params.iter().filter(|v| !st.hidden.contains(&v.free_index)).collect();
    let logs: Vec<bool> = shown.iter().map(|v| c.free_param(v.free_index).log && !st.boot_linear).collect();
    // short axis names: the parameter alone, the scale said once under the grid; only a mixed grid marks its log axes
    let mixed = logs.iter().any(|&l| l) && !logs.iter().all(|&l| l);
    for (v, &log) in shown.iter().zip(&logs) {
        let f = c.free_param(v.free_index);
        let tx = |x: f64| if log { x.log10() } else { x };
        ps.push((v.label.clone(), if log && mixed { format!("{} (log10)", v.label) } else { v.label.clone() },
                 v.values.iter().map(|&x| tx(x)).collect(), tx(f.unscale(r.summary.theta[v.free_index]))));
    }
    let scale_note = if logs.iter().all(|&l| l) { " The axes are log10 of each value." } else if mixed { "" } else { " The axes are the values themselves." };
    let n = ps.len();
    if n < 2 { ui.weak("All pairs needs at least two parameters ticked in Parameters."); return; }
    let range = |xs: &[f64]| {
        let (lo, hi) = xs.iter().filter(|x| x.is_finite()).fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), &x| (a.min(x), b.max(x)));
        let pad = ((hi - lo) * 0.05).max(1e-9);
        (lo - pad, hi + pad)
    };
    let ranges: Vec<(f64, f64)> = ps.iter().map(|p| range(&p.2)).collect();
    let gap = 2.0;
    let left = 56.0; // room for the left column's axis
    // the whole grid fits the area it is given: panels sized from the width and the height left after the axes
    // (the left column's, the bottom row's 30) and the note under the grid; at least 24 points each, past which
    // (very many parameters) the grid scrolls
    let (bottom_axis, note, scrollbar) = (30.0, 40.0, 12.0);
    let by_w = (ui.available_width() - GRID_LEFT - left - scrollbar - gap * n as f32) / n as f32;
    let by_h = (h - bottom_axis - note - gap * n as f32) / n as f32;
    let cell = by_w.min(by_h).max(24.0);
    egui::ScrollArea::both().id_salt("calib_corner_scroll").show(ui, |ui| {
        ui.spacing_mut().item_spacing = egui::vec2(gap, gap);
        for i in 0..n {
            ui.horizontal(|ui| {
                ui.add_space(GRID_LEFT);
                for j in 0..=i {
                    // one panel: drawn here in the grid, and off screen on its own (with both axes) when saved
                    let panel = |ui: &mut egui::Ui, alone: bool| -> egui::Response {
                        let dark = ui.visuals().dark_mode;
                        let warn = ui.visuals().warn_fg_color;
                        let (bottom, first) = (alone || i == n - 1, alone || j == 0);
                        // saved on its own, a panel is drawn at a readable size, whatever its size in the grid
                        let cell = if alone { cell.max(220.0) } else { cell };
                        let w = cell + if first { left } else { 0.0 };
                        let hh = cell + if bottom { 30.0 } else { 0.0 };
                        let (xl, xh) = ranges[j];
                        let mut pl = grid_plot(Plot::new(("calib_corner", i, j)), st).width(w).height(hh)
                            .show_axes([bottom, first]).y_axis_min_width(if first { left - 8.0 } else { 0.0 })
                            // no numbers in the outer 8% of an axis, where they would run into the next panel's
                            .x_axis_formatter(edge_free).y_axis_formatter(edge_free)
                            .include_x(xl).include_x(xh).set_margin_fraction(egui::vec2(0.0, 0.0));
                        if bottom { pl = pl.x_axis_label(ps[j].1.clone()); }
                        if i == j {
                            // the diagonal: this parameter's histogram
                            let xs: Vec<f64> = ps[i].2.iter().copied().filter(|x| x.is_finite()).collect();
                            let nb = 20usize;
                            let bw = ((xh - xl) / nb as f64).max(1e-12);
                            let mut counts = vec![0usize; nb];
                            for x in &xs { counts[(((x - xl) / bw) as usize).min(nb - 1)] += 1; }
                            let bars: Vec<Bar> = counts.iter().enumerate().map(|(k, &m)| Bar::new(xl + (k as f64 + 0.5) * bw, m as f64).width(bw * 0.9)).collect();
                            // the shape of each histogram is what counts here: no count numbers on the left axis,
                            // which also kept them from running into the row below
                            if first { pl = pl.y_axis_label("replicates").y_axis_formatter(|_, _| String::new()); }
                            pl.include_y(0.0).show(ui, |p| {
                                p.bar_chart(BarChart::new(ps[i].0.clone(), bars).color(series_color(i, dark)));
                                p.vline(VLine::new("best fit", ps[i].3).color(warn).width(1.5));
                            }).response
                        } else {
                            // below the diagonal: row i's parameter (y) against column j's (x)
                            let (yl, yh) = ranges[i];
                            if first { pl = pl.y_axis_label(ps[i].1.clone()); }
                            let pts: Vec<[f64; 2]> = ps[j].2.iter().zip(&ps[i].2).map(|(&x, &y)| [x, y]).filter(|q| q[0].is_finite() && q[1].is_finite()).collect();
                            pl.include_y(yl).include_y(yh).show(ui, |p| {
                                p.points(Points::new("replicates", pts).color(series_color(0, dark).gamma_multiply(0.6)).radius(1.5).filled(true));
                                p.points(Points::new("best fit", vec![[ps[j].3, ps[i].3]]).color(warn).radius(4.0).shape(egui_plot::MarkerShape::Diamond).filled(true));
                            }).response
                        }
                    };
                    let shown = panel(ui, false);
                    let name = if i == j { format!("bootstrap-{}", ps[i].0) } else { format!("bootstrap-{}-{}", ps[i].0, ps[j].0) };
                    // saved on its own, at its size with both axes
                    let alone = egui::vec2(cell.max(220.0) + left + 16.0, cell.max(220.0) + 46.0);
                    shown.context_menu(|ui| {
                        for (label, pdf) in [("Save plot as PDF...", true), ("Save plot as PNG...", false)] {
                            if ui.button(label).clicked() { ui.close(); crate::export::save_as(ui.ctx(), alone, &name, pdf, &|ui| { panel(ui, true); }); }
                        }
                    });
                }
            });
        }
        ui.add_space(4.0);
        ui.weak(format!("Below the diagonal, one parameter against another, a dot per replicate: a tilted or curved cloud means \
                 the two trade off against each other. On the diagonal, each parameter's own spread.{scale_note}"));
    });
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
    if st.corner { corner(ui, st, r, b, h); return LowerAction::None; }
    if st.pair {
        let (Some(vx), Some(vy)) = (b.params.iter().find(|v| v.free_index == st.pair_xy.0), b.params.iter().find(|v| v.free_index == st.pair_xy.1)) else {
            ui.weak("The scatter needs two estimated parameters."); return LowerAction::None;
        };
        let (fx, fy) = (c.free_param(vx.free_index), c.free_param(vy.free_index));
        let (lx, ly) = (fx.log && !st.boot_linear, fy.log && !st.boot_linear);
        let tx = |x: f64| if lx { x.log10() } else { x };
        let ty = |y: f64| if ly { y.log10() } else { y };
        let pts: Vec<[f64; 2]> = vx.values.iter().zip(&vy.values).map(|(&x, &y)| [tx(x), ty(y)]).filter(|p| p[0].is_finite() && p[1].is_finite()).collect();
        let best = [tx(fx.unscale(r.summary.theta[vx.free_index])), ty(fy.unscale(r.summary.theta[vy.free_index]))];
        let lab = |l: &str, log: bool| if log { format!("{l} (log10)") } else { l.to_string() };
        let shown_plot = Plot::new("calib_boot_pair").height(h - 34.0).legend(Legend::default()).x_axis_label(lab(&vx.label, lx)).y_axis_label(lab(&vy.label, ly))
            .show(ui, |pl| {
                pl.points(Points::new("replicates", pts).color(series_color(0, dark).gamma_multiply(0.7)).radius(2.5).filled(true));
                pl.points(Points::new("best fit", vec![best]).color(warn).radius(6.0).shape(egui_plot::MarkerShape::Diamond).filled(true));
            });
        crate::export::menu(&shown_plot.response, &format!("bootstrap-{}-{}", vy.label, vx.label), &|ui| { bootstrap(ui, st, Some(r), None); });
        ui.weak("Each dot is one replicate fit. A tilted or curved cloud: the two trade off against each other.");
        return LowerAction::None;
    }
    let shown: Vec<(usize, &calib_core::uncertainty::BootView)> = b.params.iter().enumerate().filter(|(_, v)| !st.hidden.contains(&v.free_index)).collect();
    if shown.is_empty() { ui.weak("No parameter is ticked in Parameters."); return LowerAction::None; }
    let (cols, cell_h) = grid(shown.len(), ui.available_width() - GRID_LEFT, h, st.cols);
    let w = (ui.available_width() - GRID_LEFT - 12.0 * (cols as f32 - 1.0)) / cols as f32;
    egui::ScrollArea::vertical().id_salt("calib_boot_scroll").show(ui, |ui| {
        for chunk in shown.chunks(cols) {
            ui.horizontal(|ui| {
                ui.add_space(GRID_LEFT);
                for (i, v) in chunk {
                    // one cell, its title and histogram: drawn here, and again off screen when saved
                    let cell = |ui: &mut egui::Ui| {
                        let dark = ui.visuals().dark_mode;
                        let warn = ui.visuals().warn_fg_color;
                        ui.vertical(|ui| {
                            ui.horizontal(|ui| {
                                ui.strong(&v.label);
                                ui.weak(format!("median {}, 95%: {} to {}", num(v.median), num(v.lower), num(v.upper)));
                                if v.at_bound { ui.colored_label(warn, "at a bound").on_hover_text("The fit is at a bound: this interval can look narrower than it is. Check the profile."); }
                            });
                            let f = c.free_param(v.free_index);
                            let log = f.log && !st.boot_linear;
                            let tx = |x: f64| if log { x.log10() } else { x };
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
                            grid_plot(Plot::new(("calib_boot_r", *i)), st).width(w).height(cell_h).include_y(0.0)
                                .x_axis_label(if log { format!("{} (log10)", v.label) } else { v.label.clone() }).y_axis_label("replicates")
                                .show(ui, |pl| {
                                    pl.bar_chart(BarChart::new(v.label.clone(), bars).color(series_color(*i, dark)));
                                    pl.vline(VLine::new("best fit", best).color(warn).width(2.0));
                                    for x in [v.lower, v.upper] { pl.vline(VLine::new("95% interval", tx(x)).color(weak).style(LineStyle::dashed_dense())); }
                                });
                        });
                    };
                    let shown = ui.allocate_ui(egui::vec2(w, cell_h + 26.0), |ui| { cell(ui); }).response;
                    crate::export::menu(&shown, &format!("bootstrap-{}", v.label), &|ui| { cell(ui); });
                }
            });
            ui.add_space(4.0);
        }
    });
    LowerAction::None
}
