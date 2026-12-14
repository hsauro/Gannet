//! Saving any plot as a PDF or a PNG, drawn off screen. A plot's right-click menu (and the lower plot's Save
//! button, for a whole grid) asks where to save; the plot is then drawn again in a separate, invisible egui
//! context, in the light theme and at the plot's size on screen, and its shapes are written out:
//! - PDF: as vector graphics, lines, markers, fills and text (Helvetica, placed glyph by glyph where egui put it);
//! - PNG: tessellated by egui and filled in software, at three pixels per point (about 290 dpi).
//!
//! Nothing on screen changes, whatever the theme: saved plots are for printing, on white.

use egui::epaint::{ClippedShape, Primitive, Shape, TextShape};
use egui::{Color32, Context, Pos2, Rect, Vec2};
use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, Mutex};

/// Pixels per point of a saved PNG.
const PNG_SCALE: f32 = 3.0;

/// What the last save did, shown for a few seconds: (message, failed, when).
type Note = Arc<Mutex<Option<(String, bool, f64)>>>;
fn note_id() -> egui::Id { egui::Id::unique("calib_export_note") }

/// The right-click menu of a plot: save it as a PDF or a PNG. `name`: the file name offered; `draw` draws the
/// plot again (the same call that drew it on screen).
pub fn menu(resp: &egui::Response, name: &str, draw: &dyn Fn(&mut egui::Ui)) {
    resp.context_menu(|ui| {
        for (label, pdf) in [("Save plot as PDF...", true), ("Save plot as PNG...", false)] {
            if ui.button(label).clicked() { ui.close(); save_as(ui.ctx(), resp.rect.size(), name, pdf, draw); }
        }
    });
}

/// A "Save plot..." menu button: which format was chosen (true: PDF), if any. The caller then calls `save_as`.
pub fn button(ui: &mut egui::Ui) -> Option<bool> {
    let mut chosen = None;
    ui.menu_button(egui::RichText::new("Save plot...").small(), |ui| {
        if ui.button("as PDF...").clicked() { ui.close(); chosen = Some(true); }
        if ui.button("as PNG...").clicked() { ui.close(); chosen = Some(false); }
    }).response.on_hover_text("Save the plots below, at their size on screen, as a PDF (vector) or a PNG picture, on white");
    chosen
}

/// Ask where to save, then draw `draw` off screen at `size` (points) and write it as PDF or PNG.
pub fn save_as(ctx: &Context, size: Vec2, name: &str, pdf: bool, draw: &dyn Fn(&mut egui::Ui)) {
    let (ext, kind) = if pdf { ("pdf", "PDF") } else { ("png", "PNG image") };
    let Some(mut path) = rfd::FileDialog::new().add_filter(kind, &[ext]).set_file_name(format!("{name}.{ext}")).save_file() else { return };
    if path.extension().is_none_or(|e| !e.eq_ignore_ascii_case(ext)) { path.set_extension(ext); }
    let res = write(&path, size, pdf, draw);
    let now = ctx.input(|i| i.time);
    let msg = match res {
        Ok(()) => (format!("Saved {}", path.display()), false, now),
        Err(e) => (format!("Could not save {}: {e}", path.display()), true, now),
    };
    let note: Note = ctx.data_mut(|d| d.get_temp_mut_or_default::<Note>(note_id()).clone());
    *note.lock().unwrap() = Some(msg);
    ctx.request_repaint();
}

/// Each frame: show the last save's result for a few seconds.
pub fn poll(ctx: &Context) {
    let note: Note = ctx.data_mut(|d| d.get_temp_mut_or_default::<Note>(note_id()).clone());
    let shown = note.lock().unwrap().clone();
    let Some((msg, failed, when)) = shown else { return };
    if ctx.input(|i| i.time) - when > 5.0 { *note.lock().unwrap() = None; return; }
    egui::Area::new(egui::Id::unique("calib_export_toast")).anchor(egui::Align2::CENTER_BOTTOM, egui::vec2(0.0, -24.0)).show(ctx, |ui| {
        egui::Frame::popup(ui.style()).show(ui, |ui| {
            if failed { ui.colored_label(ui.visuals().error_fg_color, msg); } else { ui.label(msg); }
        });
    });
    ctx.request_repaint_after(std::time::Duration::from_millis(500));
}

fn write(path: &Path, size: Vec2, pdf: bool, draw: &dyn Fn(&mut egui::Ui)) -> Result<(), String> {
    let size = egui::vec2(size.x.max(50.0).round(), size.y.max(50.0).round());
    let r = render(size, if pdf { 1.0 } else { PNG_SCALE }, draw);
    let bytes = if pdf { pdf_of(&r.shapes, size) } else { png_of(&r)? };
    std::fs::write(path, bytes).map_err(|e| e.to_string())
}

/// A plot drawn off screen: its shapes, and what is needed to rasterize them.
struct Rendered { shapes: Vec<ClippedShape>, ctx: Context, ppp: f32, size: Vec2, font: Option<egui::ColorImage> }

/// Draw `draw` in a fresh, invisible context of `size` points in the light theme, on white. Run three times:
/// egui_plot sizes its axes from the frame before, and fonts and layouts settle.
fn render(size: Vec2, ppp: f32, draw: &dyn Fn(&mut egui::Ui)) -> Rendered {
    let ctx = Context::default();
    ctx.set_theme(egui::ThemePreference::Light);
    ctx.set_pixels_per_point(ppp);
    let input = || egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)), ..Default::default() };
    let mut font: Option<egui::ColorImage> = None;
    let mut shapes = vec![];
    for _ in 0..3 {
        let o = ctx.run_ui(input(), |ui| {
            ui.painter().rect_filled(ui.max_rect(), 0.0, Color32::WHITE);
            draw(ui);
        });
        // the font atlas: set whole, then patched as glyphs are added
        for (id, deltas) in &o.textures_delta.set {
            if *id != egui::TextureId::default() { continue; }
            for d in deltas {
                let egui::ImageData::Color(img) = &d.image;
                match (d.pos, font.as_mut()) {
                    (None, _) => font = Some((**img).clone()),
                    (Some([x, y]), Some(f)) => {
                        for r in 0..img.size[1] {
                            for c in 0..img.size[0] {
                                if y + r < f.size[1] && x + c < f.size[0] { f.pixels[(y + r) * f.size[0] + x + c] = img.pixels[r * img.size[0] + c]; }
                            }
                        }
                    }
                    (Some(_), None) => {}
                }
            }
        }
        shapes = o.shapes;
    }
    Rendered { shapes, ctx, ppp, size, font }
}

// ------------------------------------------------------------------ PNG

/// The shapes tessellated by egui and filled in software: textured, anti-aliased triangles (egui feathers the
/// edges), premultiplied colour blended over white.
fn png_of(r: &Rendered) -> Result<Vec<u8>, String> {
    let (w, h) = ((r.size.x * r.ppp).round() as usize, (r.size.y * r.ppp).round() as usize);
    let mut px = vec![[255f32; 3]; w * h];
    let prims = r.ctx.tessellate(r.shapes.clone(), r.ppp);
    for p in &prims {
        let Primitive::Mesh(m) = &p.primitive else { continue };
        let tex = if m.texture_id == egui::TextureId::default() { r.font.as_ref() } else { None };
        let clip = p.clip_rect;
        let (cx0, cy0) = ((clip.min.x * r.ppp).floor().max(0.0) as i64, (clip.min.y * r.ppp).floor().max(0.0) as i64);
        let (cx1, cy1) = (((clip.max.x * r.ppp).ceil() as i64).min(w as i64), ((clip.max.y * r.ppp).ceil() as i64).min(h as i64));
        for t in m.indices.chunks_exact(3) {
            let v = [&m.vertices[t[0] as usize], &m.vertices[t[1] as usize], &m.vertices[t[2] as usize]];
            let q: Vec<[f32; 2]> = v.iter().map(|v| [v.pos.x * r.ppp, v.pos.y * r.ppp]).collect();
            let area = (q[1][0] - q[0][0]) * (q[2][1] - q[0][1]) - (q[2][0] - q[0][0]) * (q[1][1] - q[0][1]);
            if area.abs() < 1e-9 { continue; }
            let x0 = (q.iter().map(|p| p[0]).fold(f32::INFINITY, f32::min).floor() as i64).max(cx0);
            let x1 = (q.iter().map(|p| p[0]).fold(f32::NEG_INFINITY, f32::max).ceil() as i64).min(cx1);
            let y0 = (q.iter().map(|p| p[1]).fold(f32::INFINITY, f32::min).floor() as i64).max(cy0);
            let y1 = (q.iter().map(|p| p[1]).fold(f32::NEG_INFINITY, f32::max).ceil() as i64).min(cy1);
            for y in y0..y1 {
                for x in x0..x1 {
                    let (sx, sy) = (x as f32 + 0.5, y as f32 + 0.5);
                    let b0 = ((q[1][0] - sx) * (q[2][1] - sy) - (q[2][0] - sx) * (q[1][1] - sy)) / area;
                    let b1 = ((q[2][0] - sx) * (q[0][1] - sy) - (q[0][0] - sx) * (q[2][1] - sy)) / area;
                    let b2 = 1.0 - b0 - b1;
                    if b0 < -1e-4 || b1 < -1e-4 || b2 < -1e-4 { continue; }
                    let b = [b0, b1, b2];
                    let mut c = [0f32; 4];
                    for k in 0..3 {
                        let vc = v[k].color;
                        for (ci, cv) in c.iter_mut().zip([vc.r(), vc.g(), vc.b(), vc.a()]) { *ci += b[k] * cv as f32; }
                    }
                    if let Some(f) = tex {
                        let u = b0 * v[0].uv.x + b1 * v[1].uv.x + b2 * v[2].uv.x;
                        let vv = b0 * v[0].uv.y + b1 * v[1].uv.y + b2 * v[2].uv.y;
                        let tx = ((u * f.size[0] as f32) as usize).min(f.size[0] - 1);
                        let ty = ((vv * f.size[1] as f32) as usize).min(f.size[1] - 1);
                        let t = f.pixels[ty * f.size[0] + tx];
                        for (ci, tv) in c.iter_mut().zip([t.r(), t.g(), t.b(), t.a()]) { *ci *= tv as f32 / 255.0; }
                    }
                    let a = c[3] / 255.0;
                    let d = &mut px[y as usize * w + x as usize];
                    for k in 0..3 { d[k] = c[k] + d[k] * (1.0 - a); }
                }
            }
        }
    }
    let rgb: Vec<u8> = px.iter().flat_map(|p| p.map(|v| v.round().clamp(0.0, 255.0) as u8)).collect();
    let mut out = vec![];
    {
        let mut enc = png::Encoder::new(&mut out, w as u32, h as u32);
        enc.set_color(png::ColorType::Rgb);
        enc.set_depth(png::BitDepth::Eight);
        // the pixel density, so documents place the picture at the plot's size on screen
        let ppm = (r.ppp as f64 * 96.0 / 0.0254).round() as u32;
        enc.set_pixel_dims(Some(png::PixelDimensions { xppu: ppm, yppu: ppm, unit: png::Unit::Meter }));
        let mut wr = enc.write_header().map_err(|e| e.to_string())?;
        wr.write_image_data(&rgb).map_err(|e| e.to_string())?;
    }
    Ok(out)
}

// ------------------------------------------------------------------ PDF

/// The shapes as a one-page vector PDF, the page the plot's size (an egui point is 1/96 inch: 0.75 PDF points).
fn pdf_of(shapes: &[ClippedShape], size: Vec2) -> Vec<u8> {
    let mut w = PdfPage::default();
    // egui's coordinates: y downwards, in points of 1/96 inch
    w.ops.push_str(&format!("0.75 0 0 -0.75 0 {:.2} cm\n", size.y * 0.75));
    for cs in shapes {
        let c = cs.clip_rect;
        w.ops.push_str(&format!("q {:.2} {:.2} {:.2} {:.2} re W n\n", c.min.x, c.min.y, c.width(), c.height()));
        w.shape(&cs.shape);
        w.ops.push_str("Q\n");
    }
    w.finish(size.x as f64 * 0.75, size.y as f64 * 0.75)
}

#[derive(Default)]
struct PdfPage {
    ops: String,
    /// opacity (0-255) -> graphics state name
    alphas: HashMap<u8, String>,
}

impl PdfPage {
    /// The opacity and colour operators for a fill (`rg`) or a stroke (`RG`); None when fully transparent.
    fn color(&mut self, c: Color32, fill: bool) -> Option<String> {
        if c.a() == 0 { return None; }
        // egui's colours are premultiplied: back to straight colour
        let a = c.a() as f32 / 255.0;
        let un = |v: u8| ((v as f32 / a).min(255.0)) / 255.0;
        let n = self.alphas.len();
        let gs = self.alphas.entry(c.a()).or_insert_with(|| format!("GS{n}")).clone();
        Some(format!("/{gs} gs {:.3} {:.3} {:.3} {}\n", un(c.r()), un(c.g()), un(c.b()), if fill { "rg" } else { "RG" }))
    }

    fn path(&mut self, pts: &[Pos2], closed: bool, fill: Color32, stroke: (f32, Color32)) {
        if pts.len() < 2 { return; }
        let mut p = format!("{:.2} {:.2} m", pts[0].x, pts[0].y);
        for q in &pts[1..] { p += &format!(" {:.2} {:.2} l", q.x, q.y); }
        if closed { p += " h"; }
        if closed { if let Some(c) = self.color(fill, true) { self.ops += &format!("{c}{p} f\n"); } }
        if stroke.0 > 0.0 { if let Some(c) = self.color(stroke.1, false) { self.ops += &format!("{c}{:.2} w 1 J 1 j {p} S\n", stroke.0); } }
    }

    fn circle(&mut self, c: Pos2, r: f32, fill: Color32, stroke: egui::Stroke) {
        // four Bezier arcs
        let k = 0.552_284_8 * r;
        let p = format!(
            "{:.2} {:.2} m {:.2} {:.2} {:.2} {:.2} {:.2} {:.2} c {:.2} {:.2} {:.2} {:.2} {:.2} {:.2} c {:.2} {:.2} {:.2} {:.2} {:.2} {:.2} c {:.2} {:.2} {:.2} {:.2} {:.2} {:.2} c h",
            c.x + r, c.y,
            c.x + r, c.y + k, c.x + k, c.y + r, c.x, c.y + r,
            c.x - k, c.y + r, c.x - r, c.y + k, c.x - r, c.y,
            c.x - r, c.y - k, c.x - k, c.y - r, c.x, c.y - r,
            c.x + k, c.y - r, c.x + r, c.y - k, c.x + r, c.y);
        if let Some(col) = self.color(fill, true) { self.ops += &format!("{col}{p} f\n"); }
        if stroke.width > 0.0 { if let Some(col) = self.color(stroke.color, false) { self.ops += &format!("{col}{:.2} w {p} S\n", stroke.width); } }
    }

    fn shape(&mut self, s: &Shape) {
        match s {
            Shape::Vec(v) => { for x in v { self.shape(x); } }
            Shape::LineSegment { points, stroke } => self.path(points, false, Color32::TRANSPARENT, (stroke.width, stroke.color)),
            Shape::Path(p) => {
                let sc = match &p.stroke.color { egui::epaint::ColorMode::Solid(c) => *c, _ => Color32::TRANSPARENT };
                self.path(&p.points, p.closed, p.fill, (p.stroke.width, sc));
            }
            Shape::Circle(c) => self.circle(c.center, c.radius, c.fill, c.stroke),
            Shape::Rect(r) => {
                let q = r.rect;
                self.path(&[q.left_top(), q.right_top(), q.right_bottom(), q.left_bottom()], true, r.fill, (r.stroke.width, r.stroke.color));
            }
            // filled areas (bands): each triangle in its colour; textured meshes (pictures) are left out
            Shape::Mesh(m) if m.vertices.iter().all(|v| v.uv == egui::epaint::WHITE_UV) => {
                for t in m.indices.chunks_exact(3) {
                    let v = [&m.vertices[t[0] as usize], &m.vertices[t[1] as usize], &m.vertices[t[2] as usize]];
                    if let Some(col) = self.color(v[0].color, true) {
                        self.ops += &format!("{col}{:.2} {:.2} m {:.2} {:.2} l {:.2} {:.2} l h f\n", v[0].pos.x, v[0].pos.y, v[1].pos.x, v[1].pos.y, v[2].pos.x, v[2].pos.y);
                    }
                }
            }
            Shape::Text(t) => self.text(t),
            _ => {}
        }
    }

    /// Text as Helvetica, a run per row and colour, starting where egui put the run and stretched (Tz) to the
    /// width egui gave it, so the layout is egui's and the letter spacing Helvetica's own.
    fn text(&mut self, t: &TextShape) {
        let size = t.galley.job.sections.first().map_or(12.0, |s| s.format.font_id.size);
        let (sin, cos) = t.angle.sin_cos();
        for row in &t.galley.rows {
            let glyphs = &row.row.glyphs;
            let color_of = |g: &egui::epaint::text::Glyph| {
                let mut c = row.row.visuals.mesh.vertices.get(g.first_vertex as usize).map_or(t.fallback_color, |v| v.color);
                if g.chr.is_whitespace() || c == Color32::PLACEHOLDER { c = t.fallback_color; }
                t.override_text_color.unwrap_or(c)
            };
            let mut k = 0;
            while k < glyphs.len() {
                // a run: glyphs of one colour (spaces join the run they are in)
                let c = color_of(&glyphs[k]);
                let mut e = k + 1;
                while e < glyphs.len() && (glyphs[e].chr.is_whitespace() || color_of(&glyphs[e]) == c) { e += 1; }
                let run = &glyphs[k..e];
                let (first, last) = (&run[0], &run[run.len() - 1]);
                let egui_w = last.pos.x + last.advance_width - first.pos.x;
                let bytes: Vec<u8> = run.iter().map(|g| match g.chr { '\u{2212}' => b'-', c if (c as u32) < 256 => c as u8, _ => b'?' }).collect();
                let helv_w: f32 = bytes.iter().map(|&b| helvetica_width(b)).sum::<f32>() * size / 1000.0;
                let stretch = if helv_w > 0.0 && egui_w > 0.0 { 100.0 * egui_w / helv_w } else { 100.0 };
                let s: String = bytes.iter().map(|&b| match b { b'(' | b')' | b'\\' => format!("\\{}", b as char), b if b < 128 => (b as char).to_string(), b => format!("\\{b:03o}") }).collect();
                // the run's baseline start in the galley, turned about the text's position by the shape's angle
                let (dx, dy) = (row.pos.x + first.pos.x, row.pos.y + first.pos.y);
                let (x, y) = (t.pos.x + dx * cos - dy * sin, t.pos.y + dx * sin + dy * cos);
                if !s.trim().is_empty() {
                    if let Some(col) = self.color(c, true) {
                        // the page is flipped (y down): flip the text back, and turn it with the shape
                        self.ops += &format!("{col}BT /F1 {size:.2} Tf {stretch:.1} Tz {cos:.4} {sin:.4} {sin:.4} {:.4} {x:.2} {y:.2} Tm ({s}) Tj ET\n", -cos);
                    }
                }
                k = e;
            }
        }
    }

    fn finish(self, pw: f64, ph: f64) -> Vec<u8> {
        let content = miniz_oxide::deflate::compress_to_vec_zlib(self.ops.as_bytes(), 6);
        let mut gs = String::new();
        for (a, name) in &self.alphas { let f = *a as f32 / 255.0; gs += &format!("/{name} << /ca {f:.3} /CA {f:.3} >> "); }
        let mut out: Vec<u8> = b"%PDF-1.4\n%\xE2\xE3\xCF\xD3\n".to_vec();
        let mut offsets = vec![];
        let mut obj = |out: &mut Vec<u8>, body: Vec<u8>| { offsets.push(out.len()); out.extend(body); };
        obj(&mut out, b"1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n".to_vec());
        obj(&mut out, b"2 0 obj\n<< /Type /Pages /Kids [3 0 R] /Count 1 >>\nendobj\n".to_vec());
        obj(&mut out, format!("3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {pw:.2} {ph:.2}] /Resources << /Font << /F1 4 0 R >> /ExtGState << {gs}>> >> /Contents 5 0 R >>\nendobj\n").into_bytes());
        obj(&mut out, b"4 0 obj\n<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>\nendobj\n".to_vec());
        let mut c = format!("5 0 obj\n<< /Length {} /Filter /FlateDecode >>\nstream\n", content.len()).into_bytes();
        c.extend(&content);
        c.extend(b"\nendstream\nendobj\n");
        obj(&mut out, c);
        let xref = out.len();
        out.extend(format!("xref\n0 {}\n0000000000 65535 f \n", offsets.len() + 1).into_bytes());
        for o in &offsets { out.extend(format!("{o:010} 00000 n \n").into_bytes()); }
        out.extend(format!("trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n", offsets.len() + 1).into_bytes());
        out
    }
}

/// Helvetica's advance widths (thousandths of the font size), WinAnsi codes 32 to 126; others as a digit.
fn helvetica_width(b: u8) -> f32 {
    const W: [u16; 95] = [
        278, 278, 355, 556, 556, 889, 667, 191, 333, 333, 389, 584, 278, 333, 278, 278, // space to /
        556, 556, 556, 556, 556, 556, 556, 556, 556, 556, 278, 278, 584, 584, 584, 556, // 0 to ?
        1015, 667, 667, 722, 722, 667, 611, 778, 722, 278, 500, 667, 556, 833, 722, 778, // @ to O
        667, 778, 722, 667, 611, 722, 667, 944, 667, 667, 611, 278, 278, 278, 469, 556, // P to _
        333, 556, 556, 500, 556, 556, 278, 556, 556, 222, 222, 500, 222, 833, 556, 556, // ` to o
        556, 556, 333, 500, 278, 556, 500, 722, 500, 500, 500, 334, 260, 334, 584,      // p to ~
    ];
    if (32..=126).contains(&b) { W[(b - 32) as usize] as f32 } else { 556.0 }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn demo(ui: &mut egui::Ui) {
        egui_plot::Plot::new("t").height(ui.available_height()).x_axis_label("time").y_axis_label("value").show(ui, |p| {
            p.line(egui_plot::Line::new("curve", vec![[0.0, 0.0], [1.0, 1.0], [2.0, 0.5]]).color(Color32::from_rgb(0, 114, 178)).width(2.0));
            p.points(egui_plot::Points::new("data", vec![[0.5, 0.4], [1.5, 0.9]]).radius(4.0).filled(true));
        });
    }

    fn count(s: &Shape, n: &mut [usize; 3]) {
        match s {
            Shape::Vec(v) => { for x in v { count(x, n); } }
            Shape::Text(_) => n[0] += 1,
            Shape::Path(_) | Shape::LineSegment { .. } => n[1] += 1,
            Shape::Circle(_) => n[2] += 1,
            _ => {}
        }
    }

    /// Off screen, a plot gives its shapes: text, lines and markers.
    #[test]
    fn plots_render_off_screen() {
        let r = render(egui::vec2(400.0, 300.0), 1.0, &demo);
        let mut n = [0; 3];
        for c in &r.shapes { count(&c.shape, &mut n); }
        assert!(n[0] >= 4 && n[1] >= 2 && n[2] >= 2, "text, lines, circles: {n:?}");
    }

    /// The PDF: well formed (each cross-reference points at its object), with text, strokes and the curve's colour.
    #[test]
    fn pdf_is_well_formed() {
        let r = render(egui::vec2(400.0, 300.0), 1.0, &demo);
        let pdf = pdf_of(&r.shapes, egui::vec2(400.0, 300.0));
        let find = |pat: &[u8]| pdf.windows(pat.len()).position(|w| w == pat).unwrap();
        let ascii = |a: usize, b: usize| std::str::from_utf8(&pdf[a..b]).unwrap().to_string();
        assert!(pdf.starts_with(b"%PDF-1.4") && pdf.ends_with(b"%%EOF\n"));
        let sx = find(b"startxref\n") + 10;
        let xref: usize = ascii(sx, sx + pdf[sx..].iter().position(|&c| c == b'\n').unwrap()).parse().unwrap();
        assert!(pdf[xref..].starts_with(b"xref"));
        for (k, line) in ascii(xref, sx).lines().skip(3).take(5).enumerate() {
            let off: usize = line[..10].parse().unwrap();
            assert!(pdf[off..].starts_with(format!("{} 0 obj", k + 1).as_bytes()), "object {} at {off}", k + 1);
        }
        let start = find(b"stream\n") + 7;
        let l = find(b"5 0 obj\n<< /Length ") + 19;
        let len: usize = ascii(l, l + pdf[l..].iter().position(|&c| c == b' ').unwrap()).parse().unwrap();
        let ops = String::from_utf8(miniz_oxide::inflate::decompress_to_vec_zlib(&pdf[start..start + len]).unwrap()).unwrap();
        assert!(ops.contains(" Tj ET") && ops.contains("(time)") && ops.contains(" S\n"), "text and strokes");
        assert!(ops.contains("0.000 0.447 0.698 RG"), "the curve's colour");
    }

    /// Sample files to look at (not run by default): CALIB_EXPORT_SAMPLES=<folder> cargo test -p calib-ui samples -- --ignored
    #[test]
    #[ignore]
    fn samples() {
        let Ok(dir) = std::env::var("CALIB_EXPORT_SAMPLES") else { return };
        let draw = |ui: &mut egui::Ui| {
            let t: Vec<f64> = (0..=40).map(|k| k as f64 * 0.5).collect();
            let s1: Vec<[f64; 2]> = t.iter().map(|&x| [x, 10.0 * (-0.4 * x).exp()]).collect();
            let s2: Vec<[f64; 2]> = t.iter().map(|&x| [x, 10.0 * 0.4 / 0.15 * ((-0.25 * x).exp() - (-0.4 * x).exp())]).collect();
            let lo: Vec<f64> = s2.iter().map(|p| p[1] - 0.4).collect();
            let hi: Vec<f64> = s2.iter().map(|p| p[1] + 0.4).collect();
            let xs: Vec<f64> = t.clone();
            egui_plot::Plot::new("sample").height(ui.available_height()).legend(egui_plot::Legend::default()).x_axis_label("time").y_axis_label("concentration").show(ui, |p| {
                let blue = Color32::from_rgb(0, 114, 178);
                let orange = Color32::from_rgb(213, 94, 0);
                p.add(egui_plot::FilledArea::new("S2 95% band", &xs, &lo, &hi).fill_color(orange.gamma_multiply(0.35)));
                p.line(egui_plot::Line::new("S1 model", s1.clone()).color(blue).width(2.0));
                p.line(egui_plot::Line::new("S2 model", s2.clone()).color(orange).width(2.0));
                p.points(egui_plot::Points::new("S1 data", s1.iter().step_by(4).map(|q| [q[0], q[1] + 0.2]).collect::<Vec<_>>()).color(blue).radius(4.0).filled(true));
                p.points(egui_plot::Points::new("S2 data", s2.iter().step_by(4).map(|q| [q[0], q[1] - 0.2]).collect::<Vec<_>>()).color(orange).radius(4.0).filled(true));
            });
        };
        write(&Path::new(&dir).join("sample.pdf"), egui::vec2(640.0, 400.0), true, &draw).unwrap();
        write(&Path::new(&dir).join("sample.png"), egui::vec2(640.0, 400.0), false, &draw).unwrap();
    }

    /// The PNG: the plot's size at three pixels per point, white in a corner, ink somewhere.
    #[test]
    fn png_is_drawn() {
        let r = render(egui::vec2(200.0, 150.0), PNG_SCALE, &demo);
        let bytes = png_of(&r).unwrap();
        let mut rd = png::Decoder::new(std::io::Cursor::new(bytes)).read_info().unwrap();
        let mut buf = vec![0; rd.output_buffer_size().unwrap()];
        let info = rd.next_frame(&mut buf).unwrap();
        assert_eq!((info.width, info.height), (600, 450));
        assert_eq!(&buf[..3], &[255, 255, 255]);
        let dark = buf.chunks(3).filter(|p| p.iter().all(|&v| v < 128)).count();
        assert!(dark > 200, "dark pixels: {dark}");
    }
}
