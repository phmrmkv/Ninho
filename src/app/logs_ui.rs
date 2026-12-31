//! Bottom activity log panel and live per-module log viewer window.

use super::*;

/// Live log viewer: the end of a log file, read again every second while the window is open.
#[derive(Default)]
pub(super) struct LogWin {
    pub open: bool,
    pub title: String,
    pub file: PathBuf,
    pub filter: String,
    pub text: String,
    pub len: u64,
    pub last_read: Option<std::time::Instant>,
}


impl NinhoApp {
    /// Activity list at the bottom, with the time of each line.
    pub(super) fn log_panel(&mut self, ui: &mut egui::Ui) {
        egui::Panel::bottom("log")
            .resizable(true)
            .default_size(150.0)
            .size_range(80.0..=400.0)
            .frame(egui::Frame::NONE.fill(console_bg()).inner_margin(Margin::symmetric(12, 8)))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                egui::ScrollArea::vertical().id_salt("log").auto_shrink([false, false]).stick_to_bottom(true).show(ui, |ui| {
                    let log = self.shared.log.lock().unwrap().clone();
                    let lang = self.s.language;
                    for line in log.iter().rev().take(200).rev() {
                        let (time, msg) = line.split_at(line.len().min(8));
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(time).font(FontId::monospace(12.0)).color(Color32::from_rgb(0x7f, 0x95, 0x9e)));
                            let low = msg.to_lowercase();
                            let (sad, glad) = crate::i18n::moods(lang);
                            let col = if low.contains("could not") || low.contains("failed") || low.contains("in use") || sad.iter().any(|w| low.contains(w.as_str())) { Color32::from_rgb(0xff, 0x9b, 0x8f) } else if low.contains("started") || low.contains("installed") || glad.iter().any(|w| low.contains(w.as_str())) { Color32::from_rgb(0x8f, 0xe3, 0xa5) } else { Color32::from_rgb(0xe6, 0xee, 0xf0) };
                            ui.label(RichText::new(msg.trim_start()).font(FontId::monospace(12.0)).color(col));
                        });
                    }
                });
            });
    }


    /// The last 256 KB of the log, read again each second (only when the file changed).
    pub(super) fn log_window(&mut self, ctx: &egui::Context) {
        let w = &mut self.log_win;
        if w.last_read.is_none_or(|t| t.elapsed() > std::time::Duration::from_secs(1)) {
            w.last_read = Some(std::time::Instant::now());
            let len = std::fs::metadata(&w.file).map(|m| m.len()).unwrap_or(0);
            if len != w.len {
                w.len = len;
                use std::io::{Read, Seek, SeekFrom};
                if let Ok(mut f) = std::fs::File::open(&w.file) {
                    let start = len.saturating_sub(256 * 1024);
                    let _ = f.seek(SeekFrom::Start(start));
                    let mut buf = Vec::new();
                    let _ = f.read_to_end(&mut buf);
                    let mut text = String::from_utf8_lossy(&buf).into_owned();
                    if start > 0 {
                        // Drop the first, cut line.
                        text = text.split_once('\n').map(|(_, r)| r.to_string()).unwrap_or(text);
                    }
                    w.text = text;
                }
            }
            ctx.request_repaint_after(std::time::Duration::from_secs(1));
        }
        let mut open = w.open;
        let title = fill(tr(self.s.language, "log_title"), &[("name", &self.log_win.title)]);
        let (filter_hint, open_label, lines_label, copy_label) = (tr(self.s.language, "filter"), tr(self.s.language, "open_notepad"), tr(self.s.language, "lines"), tr(self.s.language, "copy"));
        let w = &mut self.log_win;
        egui::Window::new(title)
            .open(&mut open)
            .collapsible(false)
            .resizable(true)
            .default_size(vec2(760.0, 440.0))
            .pivot(egui::Align2::CENTER_CENTER)
            .default_pos(ctx.content_rect().center())
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.add_sized([220.0, CONTROL_SM], egui::TextEdit::singleline(&mut w.filter).hint_text(filter_hint));
                    if ui.add(button(open_label, Tone::Neutral, CONTROL_SM)).clicked() {
                        open_text(&w.file);
                    }
                    ui.label(RichText::new(w.file.to_string_lossy()).size(12.0).color(muted()));
                });
                let f = w.filter.to_lowercase();
                let lines: Vec<&str> = w.text.lines().filter(|l| f.is_empty() || l.to_lowercase().contains(&f)).collect();
                ui.horizontal(|ui| {
                    ui.label(RichText::new(format!("{} {lines_label}", lines.len())).size(12.0).color(muted()));
                    if ui.add(button(copy_label, Tone::Neutral, CONTROL_SM)).clicked() {
                        ui.ctx().copy_text(lines.join("\n"));
                    }
                });
                egui::ScrollArea::both().auto_shrink([false, false]).stick_to_bottom(true).show(ui, |ui| {
                    ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Extend);
                    for l in lines.iter().rev().take(2000).rev() {
                        let low = l.to_lowercase();
                        let col = if low.contains("error") || low.contains("fatal") { bad() } else if low.contains("warn") { amber() } else { fg() };
                        ui.label(RichText::new(*l).font(FontId::monospace(12.0)).color(col));
                    }
                });
            });
        self.log_win.open = open;
    }

}
