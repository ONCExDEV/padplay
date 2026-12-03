//! Donker thema met RGB-accenten.

use crate::device::Rgb;
use eframe::egui::{self, Color32, CornerRadius, FontId, Pos2, Rect, RichText, Stroke, Vec2};

pub const BG: Color32 = Color32::from_rgb(12, 13, 18);
pub const PANEL: Color32 = Color32::from_rgb(20, 22, 30);
pub const CARD: Color32 = Color32::from_rgb(27, 30, 40);
pub const CARD_HOVER: Color32 = Color32::from_rgb(36, 40, 54);
pub const TEXT: Color32 = Color32::from_rgb(225, 228, 240);
pub const MUTED: Color32 = Color32::from_rgb(140, 146, 168);
pub const ACCENT: Color32 = Color32::from_rgb(190, 90, 255);
pub const ACCENT2: Color32 = Color32::from_rgb(0, 220, 255);
pub const GOOD: Color32 = Color32::from_rgb(70, 230, 140);
pub const WARN: Color32 = Color32::from_rgb(255, 190, 60);
pub const BAD: Color32 = Color32::from_rgb(255, 80, 100);

pub fn apply(ctx: &egui::Context) {
    let mut v = egui::Visuals::dark();
    v.panel_fill = PANEL;
    v.window_fill = PANEL;
    v.extreme_bg_color = Color32::from_rgb(10, 11, 15);
    v.faint_bg_color = CARD;
    v.override_text_color = Some(TEXT);
    v.selection.bg_fill = Color32::from_rgb(110, 50, 170);
    v.selection.stroke = Stroke::new(1.0, Color32::WHITE);
    v.hyperlink_color = ACCENT2;
    let r = CornerRadius::same(8);
    for w in [&mut v.widgets.noninteractive, &mut v.widgets.inactive, &mut v.widgets.hovered, &mut v.widgets.active, &mut v.widgets.open] {
        w.corner_radius = r;
    }
    // bg_fill = sliderrails en vinkjes: duidelijk lichter dan de kaarten.
    v.widgets.inactive.bg_fill = Color32::from_rgb(58, 62, 84);
    v.widgets.inactive.weak_bg_fill = Color32::from_rgb(34, 37, 50);
    v.widgets.inactive.fg_stroke = Stroke::new(1.0, TEXT);
    v.slider_trailing_fill = true;
    v.widgets.hovered.bg_fill = CARD_HOVER;
    v.widgets.hovered.weak_bg_fill = CARD_HOVER;
    v.widgets.active.bg_fill = Color32::from_rgb(60, 50, 90);
    v.widgets.active.weak_bg_fill = Color32::from_rgb(60, 50, 90);
    v.widgets.noninteractive.bg_stroke = Stroke::new(1.0, Color32::from_rgb(38, 42, 56));
    v.window_corner_radius = CornerRadius::same(12);
    ctx.set_theme(egui::Theme::Dark);
    ctx.set_visuals_of(egui::Theme::Dark, v);
    ctx.all_styles_mut(|s| {
        s.spacing.item_spacing = Vec2::new(8.0, 8.0);
        s.spacing.button_padding = Vec2::new(12.0, 6.0);
        s.spacing.interact_size.y = 28.0;
        s.text_styles.insert(egui::TextStyle::Body, FontId::proportional(15.0));
        s.text_styles.insert(egui::TextStyle::Button, FontId::proportional(15.0));
        s.text_styles.insert(egui::TextStyle::Heading, FontId::proportional(22.0));
        s.text_styles.insert(egui::TextStyle::Small, FontId::proportional(12.0));
    });
}

/// LED-kleur naar schermkleur (iets opgehelderd, want LEDs ogen feller dan pixels).
pub fn led(c: Rgb) -> Color32 {
    let f = |v: u8| -> u8 { (255.0 * (v as f32 / 255.0).powf(0.62)).round() as u8 };
    Color32::from_rgb(f(c.r), f(c.g), f(c.b))
}

pub fn rgb(c: Rgb) -> Color32 {
    Color32::from_rgb(c.r, c.g, c.b)
}

pub fn hue(h: f32) -> Color32 {
    rgb(Rgb::hsv(h.rem_euclid(1.0), 0.85, 1.0))
}

/// Bewegende regenboogstreep.
pub fn rainbow_bar(painter: &egui::Painter, rect: Rect, t: f64) {
    let n = 96;
    let w = rect.width() / n as f32;
    for i in 0..n {
        let h = i as f32 / n as f32 + (t * 0.05) as f32;
        let r = Rect::from_min_size(Pos2::new(rect.left() + i as f32 * w, rect.top()), Vec2::new(w + 0.5, rect.height()));
        painter.rect_filled(r, 0.0, hue(h));
    }
}

/// Tekst met per letter een regenboogkleur.
pub fn rainbow_text(ui: &mut egui::Ui, text: &str, size: f32, t: f64) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        let n = text.chars().count().max(1) as f32;
        for (i, ch) in text.chars().enumerate() {
            let h = i as f32 / n * 0.8 + (t * 0.08) as f32;
            ui.label(RichText::new(ch.to_string()).size(size).strong().color(hue(h)));
        }
    });
}

pub fn card<R>(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
    egui::Frame::new()
        .fill(CARD)
        .corner_radius(CornerRadius::same(12))
        .inner_margin(egui::Margin::same(12))
        .show(ui, add)
        .inner
}

/// Grote gekleurde knop.
pub fn big_button(ui: &mut egui::Ui, text: &str, color: Color32, selected: bool, width: f32) -> egui::Response {
    let fill = if selected { color.gamma_multiply(0.85) } else { color.gamma_multiply(0.18) };
    let txt = if selected { RichText::new(text).strong().color(Color32::BLACK) } else { RichText::new(text).strong().color(color) };
    let b = egui::Button::new(txt.size(16.0))
        .fill(fill)
        .stroke(Stroke::new(1.5, color.gamma_multiply(if selected { 1.0 } else { 0.6 })))
        .corner_radius(CornerRadius::same(10))
        .min_size(Vec2::new(width, 40.0));
    ui.add(b)
}

pub fn small_label(text: impl Into<String>) -> RichText {
    RichText::new(text).size(12.0).color(MUTED)
}
