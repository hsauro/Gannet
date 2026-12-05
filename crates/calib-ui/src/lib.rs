//! Model calibration screens, drawn into a `Ui` the host gives them (the standalone app now, Hwacha later).
//!
//! M0: the Fit workspace only, on the built-in demo problem. The plot, the parameter grid and Run stay on
//! screen; the tabs above the grid change what the user reads. See the spec's "Fit workspace" section.

mod fit;
mod plots;

pub use fit::FitWorkspace;

/// Series colours (Okabe-Ito order), readable on the dark and light elegance palettes.
pub fn series_color(i: usize, dark: bool) -> egui::Color32 {
    const DARK: [u32; 8] = [0x56B4E9, 0xE69F00, 0x009E73, 0xF0E442, 0xCC79A7, 0xD55E00, 0x7FA6FF, 0xBBBBBB];
    const LIGHT: [u32; 8] = [0x0072B2, 0xD55E00, 0x009E73, 0xB8860B, 0xCC79A7, 0x8B4513, 0x4B5FC8, 0x555555];
    let c = if dark { DARK } else { LIGHT }[i % 8];
    egui::Color32::from_rgb((c >> 16) as u8, (c >> 8) as u8, c as u8)
}

/// A number for a table cell: 4 significant digits, scientific outside 1e-3..1e5.
pub fn num(v: f64) -> String {
    if !v.is_finite() { return "-".into(); }
    let a = v.abs();
    if a != 0.0 && !(1e-3..1e5).contains(&a) { format!("{v:.3e}") } else { format!("{}", (v * 1e4).round() / 1e4) }
}
