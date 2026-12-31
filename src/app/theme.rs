//! Theme tokens (light / dark), control sizing, shared button recipe, AccessKit labels, visuals and logo.

use std::sync::atomic::{AtomicBool, Ordering};

use eframe::egui::{self, Color32, CornerRadius, FontId, RichText, Stroke, vec2};

// ---------- Theme: semantic color tokens (light / dark), control sizes, one button recipe ----------
// Names follow the owner's design system: bg (page), surface (cards, fields), surface2 (hover, recessed), fg (text),
// muted (secondary text), line (borders), brand (selected item), accent (the main action, one per screen), and a
// mark + soft background per state. Text on accent is dark: white on this teal fails 4.5:1.
pub(super) static DARK: AtomicBool = AtomicBool::new(false);
pub(super) fn dark() -> bool {
    DARK.load(Ordering::Relaxed)
}
const fn hex(v: u32) -> Color32 {
    Color32::from_rgb((v >> 16) as u8, (v >> 8) as u8, v as u8)
}
fn pick(light: u32, dark_v: u32) -> Color32 {
    hex(if dark() { dark_v } else { light })
}
pub(super) fn bg() -> Color32 { pick(0xeef2f5, 0x12181c) }
pub(super) fn surface() -> Color32 { pick(0xffffff, 0x1a2227) }
pub(super) fn surface2() -> Color32 { pick(0xf3f6f8, 0x232d33) }
pub(super) fn fg() -> Color32 { pick(0x1c2a33, 0xe6eef1) }
pub(super) fn muted() -> Color32 { pick(0x4f5f69, 0x9fb0b8) }
pub(super) fn line() -> Color32 { pick(0xd9e1e6, 0x34424a) }
pub(super) fn brand() -> Color32 { pick(0x1b7880, 0x3cc7d1) }
pub(super) fn on_brand() -> Color32 { pick(0xffffff, 0x062226) }
pub(super) fn accent() -> Color32 { pick(0x2fb3bd, 0x3cc7d1) }
pub(super) fn on_accent() -> Color32 { hex(0x062226) }
pub(super) fn ok() -> Color32 { pick(0x0c7a63, 0x5fdcbf) }
pub(super) fn ok_soft() -> Color32 { pick(0xd5f3eb, 0x14403a) }
pub(super) fn amber() -> Color32 { pick(0x8a5a00, 0xf2b544) }
pub(super) fn amber_soft() -> Color32 { pick(0xfdf0d0, 0x3b3015) }
pub(super) fn bad() -> Color32 { pick(0xb3322a, 0xff9087) }
pub(super) fn bad_soft() -> Color32 { pick(0xfbe3e0, 0x47232a) }
pub(super) fn bad_fill() -> Color32 { pick(0xb3322a, 0xff9087) }
pub(super) fn on_bad() -> Color32 { pick(0xffffff, 0x3a0f0a) }
/// The activity list stays dark in both themes, like a terminal.
pub(super) fn console_bg() -> Color32 { pick(0x1f2a30, 0x0b1013) }

/// Control heights for a desktop tool: row actions, the default, the main action of a screen. Radius 8 everywhere.
pub(super) const CONTROL_SM: f32 = 32.0;
pub(super) const CONTROL: f32 = 36.0;
pub(super) const CONTROL_LG: f32 = 40.0;
pub(super) const RADIUS: u8 = 8;

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Tone {
    /// The main action (accent, dark text).
    Primary,
    /// Every other action (surface, border).
    Neutral,
    /// Remove, stop a program (bad).
    Danger,
    /// The selected view in the side menu (brand).
    Nav,
}

/// The one button recipe: same radius, same text size per height, fixed height.
pub(super) fn button<'a>(text: impl Into<String>, tone: Tone, height: f32) -> egui::Button<'a> {
    let (fill, text_col, stroke) = match tone {
        Tone::Primary => (accent(), on_accent(), accent()),
        Tone::Neutral => (surface(), fg(), line()),
        Tone::Danger => (bad_fill(), on_bad(), bad_fill()),
        Tone::Nav => (brand(), on_brand(), brand()),
    };
    let size = if height >= CONTROL_LG { 14.5 } else if height <= CONTROL_SM { 13.0 } else { 14.0 };
    let mut rt = RichText::new(text.into()).size(size).color(text_col);
    if tone != Tone::Neutral {
        rt = rt.strong();
    }
    egui::Button::new(rt).fill(fill).stroke(Stroke::new(1.0, stroke)).corner_radius(CornerRadius::same(RADIUS)).min_size(vec2(0.0, height))
}

/// Screen reader name for a button whose visible text repeats on every row ("Stop" -> "Stop MySQL").
pub(super) fn named(r: egui::Response, label: impl Into<String>) -> egui::Response {
    let label = label.into();
    let on = r.enabled();
    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, on, label.clone()));
    r
}

/// Same, for a button of a group where one is the current choice (views, theme): the screen reader says on/off.
pub(super) fn toggle_named(r: egui::Response, label: &str, selected: bool) -> egui::Response {
    let on = r.enabled();
    r.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, on, selected, label));
    r
}


/// egui's own colors and spacing from the tokens (called again when the theme changes).
pub(super) fn style(ctx: &egui::Context) {
    let mut v = if dark() { egui::Visuals::dark() } else { egui::Visuals::light() };
    v.panel_fill = surface();
    v.window_fill = surface();
    v.extreme_bg_color = surface2();
    v.faint_bg_color = surface2();
    v.selection.bg_fill = accent();
    v.selection.stroke = Stroke::new(1.0, on_accent());
    v.hyperlink_color = brand();
    v.window_stroke = Stroke::new(1.0, line());
    v.widgets.noninteractive.bg_stroke = Stroke::new(1.0, line());
    v.widgets.noninteractive.fg_stroke = Stroke::new(1.0, fg());
    v.widgets.inactive.weak_bg_fill = surface();
    v.widgets.inactive.bg_fill = surface2();
    v.widgets.inactive.bg_stroke = Stroke::new(1.0, line());
    v.widgets.inactive.fg_stroke = Stroke::new(1.0, fg());
    v.widgets.hovered.weak_bg_fill = surface2();
    v.widgets.hovered.bg_fill = surface2();
    v.widgets.hovered.bg_stroke = Stroke::new(1.0, brand());
    v.widgets.hovered.fg_stroke = Stroke::new(1.5, fg());
    v.widgets.active.weak_bg_fill = surface2();
    v.widgets.active.bg_stroke = Stroke::new(2.0, brand());
    v.widgets.open.weak_bg_fill = surface2();
    v.window_corner_radius = CornerRadius::same(12);
    // A disabled button stays readable: text on a faded light button needs more than half opacity to keep 3:1.
    v.disabled_alpha = if dark() { 0.5 } else { 0.7 };
    v.menu_corner_radius = CornerRadius::same(RADIUS);
    for w in [&mut v.widgets.inactive, &mut v.widgets.hovered, &mut v.widgets.active, &mut v.widgets.open] {
        w.corner_radius = CornerRadius::same(RADIUS);
    }
    ctx.set_visuals(v);
    ctx.all_styles_mut(|st| {
        st.spacing.item_spacing = vec2(8.0, 8.0);
        st.spacing.button_padding = vec2(12.0, 6.0);
        st.spacing.interact_size.y = CONTROL_SM;
        // A click a few pixels outside a button still counts (egui's default is 5), and the window X is bigger.
        st.interaction.interact_radius = 10.0;
        st.spacing.icon_width = 18.0;
        st.spacing.icon_width_inner = 10.0;
        st.text_styles.insert(egui::TextStyle::Body, FontId::proportional(14.0));
        st.text_styles.insert(egui::TextStyle::Button, FontId::proportional(14.0));
        st.text_styles.insert(egui::TextStyle::Small, FontId::proportional(12.0));
    });
}

/// The logo (assets/ninho-64.png, made from assets/ninho.svg) as a texture for the header.
pub(super) fn load_logo(ctx: &egui::Context) -> Option<egui::TextureHandle> {
    let img = image::load_from_memory(include_bytes!("../../assets/ninho-64.png")).ok()?.to_rgba8();
    let size = [img.width() as usize, img.height() as usize];
    let color = egui::ColorImage::from_rgba_unmultiplied(size, img.as_raw());
    Some(ctx.load_texture("ninho-logo", color, egui::TextureOptions::LINEAR))
}

