//! The command palette: Ctrl+K (or Ctrl+Shift+P) opens a box; typing filters the commands; Up/Down choose;
//! Enter runs; Esc closes. Every action of the screens is reachable without the mouse.

#[derive(Default)]
pub struct Palette {
    pub open: bool,
    query: String,
    sel: usize,
    focus: bool,
}

impl Palette {
    /// The shortcut was pressed this frame.
    pub fn shortcut(ctx: &egui::Context) -> bool {
        ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::K) || i.consume_key(egui::Modifiers::COMMAND | egui::Modifiers::SHIFT, egui::Key::P))
    }

    pub fn toggle(&mut self) {
        self.open = !self.open;
        (self.query, self.sel, self.focus) = (String::new(), 0, true);
    }

    /// Draw the palette over everything (when open). `commands` are (id, label); returns the id chosen.
    pub fn show(&mut self, ctx: &egui::Context, commands: &[(String, String)]) -> Option<String> {
        if !self.open { return None; }
        let q = self.query.to_lowercase();
        let words: Vec<&str> = q.split_whitespace().collect();
        let hits: Vec<&(String, String)> = commands.iter().filter(|c| { let l = c.1.to_lowercase(); words.iter().all(|w| l.contains(w)) }).collect();
        self.sel = self.sel.min(hits.len().saturating_sub(1));
        let (up, down, enter, esc) = ctx.input_mut(|i| (
            i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowUp), i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowDown),
            i.consume_key(egui::Modifiers::NONE, egui::Key::Enter), i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)));
        if esc { self.open = false; return None; }
        if up { self.sel = self.sel.saturating_sub(1); }
        if down && self.sel + 1 < hits.len() { self.sel += 1; }
        let mut chosen = if enter { hits.get(self.sel).map(|c| c.0.clone()) } else { None };
        egui::Window::new("Commands").title_bar(false).resizable(false).collapsible(false).fixed_size([520.0, 380.0])
            .anchor(egui::Align2::CENTER_TOP, [0.0, 80.0]).show(ctx, |ui| {
                let r = ui.add(egui::TextEdit::singleline(&mut self.query).hint_text("Type a command (Esc to close)").desired_width(f32::INFINITY));
                if self.focus { r.request_focus(); self.focus = false; }
                if r.changed() { self.sel = 0; }
                ui.separator();
                egui::ScrollArea::vertical().max_height(320.0).show(ui, |ui| {
                    if hits.is_empty() { ui.weak("No command matches."); }
                    for (k, (id, label)) in hits.iter().map(|c| (&c.0, &c.1)).enumerate() {
                        let resp = ui.selectable_label(k == self.sel, label.as_str());
                        if k == self.sel && (up || down) { resp.scroll_to_me(None); }
                        if resp.clicked() { chosen = Some(id.clone()); }
                    }
                });
            });
        if chosen.is_some() { self.open = false; }
        chosen
    }
}
