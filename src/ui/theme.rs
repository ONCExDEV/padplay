//! Rustig, professioneel donker thema: neutrale grijstinten, één accentkleur,
//! Segoe UI als letter en Segoe Fluent Icons voor pictogrammen.
//! Kleur hoort bij de pads en de lichten, niet bij de bediening.

use crate::device::Rgb;
use eframe::egui::{self, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Margin, RichText, Sense, Stroke, Vec2};
use std::sync::Arc;

// ---- Kleuren ----
pub const BG: Color32 = Color32::from_rgb(13, 14, 16);
pub const SURFACE: Color32 = Color32::from_rgb(19, 20, 23);
pub const RAISED: Color32 = Color32::from_rgb(26, 27, 31);
pub const HOVER: Color32 = Color32::from_rgb(34, 35, 40);
pub const PRESSED: Color32 = Color32::from_rgb(42, 44, 50);
pub const BORDER: Color32 = Color32::from_rgb(38, 40, 45);
pub const BORDER_STRONG: Color32 = Color32::from_rgb(56, 58, 65);
pub const TEXT: Color32 = Color32::from_rgb(230, 231, 235);
pub const MUTED: Color32 = Color32::from_rgb(142, 145, 153);
pub const FAINT: Color32 = Color32::from_rgb(96, 99, 107);
pub const ACCENT: Color32 = Color32::from_rgb(92, 141, 255);
pub const ACCENT_DIM: Color32 = Color32::from_rgb(34, 50, 86);
pub const GOOD: Color32 = Color32::from_rgb(76, 194, 128);
pub const WARN: Color32 = Color32::from_rgb(226, 172, 72);
pub const BAD: Color32 = Color32::from_rgb(232, 96, 96);

/// Pictogrammen uit Segoe Fluent Icons (Windows 11; valt terug op lege ruimte als ze ontbreken).
pub mod icon {
    pub const PLAY: &str = "\u{E768}";
    pub const PAUSE: &str = "\u{E769}";
    pub const STOP: &str = "\u{E71A}";
    pub const PREV: &str = "\u{E892}";
    pub const NEXT: &str = "\u{E893}";
    pub const RESTART: &str = "\u{E72C}";
    pub const SETTINGS: &str = "\u{E713}";
    pub const LIBRARY: &str = "\u{E8F1}";
    pub const STUDIO: &str = "\u{E793}";
    pub const GAME: &str = "\u{E7FC}";
    pub const MUSIC: &str = "\u{EC4F}";
    pub const ADD: &str = "\u{E710}";
    pub const DELETE: &str = "\u{E74D}";
    pub const FOLDER: &str = "\u{E8B7}";
    pub const SEARCH: &str = "\u{E721}";
    pub const LINK: &str = "\u{E71B}";
    pub const CUT: &str = "\u{E8C6}";
    pub const VOLUME: &str = "\u{E767}";
    pub const CHECK: &str = "\u{E73E}";
    pub const CLOSE: &str = "\u{E711}";
    pub const INFO: &str = "\u{E946}";
    pub const WARNING: &str = "\u{E7BA}";
    pub const SAVE: &str = "\u{E74E}";
    pub const BOLT: &str = "\u{E945}";
    pub const KEYBOARD: &str = "\u{E765}";
    pub const TROPHY: &str = "\u{EC24}";
    pub const UNDO: &str = "\u{E7A7}";
    pub const EYE: &str = "\u{E7B3}";
    pub const GRID: &str = "\u{F0E2}";
    pub const SPEAKER: &str = "\u{E7F5}";
    pub const DICE: &str = "\u{F158}";
    pub const TARGET: &str = "\u{F272}";
    pub const SYNC: &str = "\u{E895}";
    pub const SLIDERS: &str = "\u{E9E9}";
}

/// Lettertypen: Segoe UI (+ semibold) en Segoe Fluent Icons uit Windows zelf.
fn install_fonts(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();
    let dir = std::path::Path::new("C:\\Windows\\Fonts");
    let load = |file: &str| std::fs::read(dir.join(file)).ok();
    let mut regular = Vec::new();
    if let Some(b) = load("segoeui.ttf") {
        fonts.font_data.insert("segoe".into(), Arc::new(FontData::from_owned(b)));
        regular.push("segoe".to_string());
    }
    let mut semibold = Vec::new();
    if let Some(b) = load("seguisb.ttf") {
        fonts.font_data.insert("segoe-sb".into(), Arc::new(FontData::from_owned(b)));
        semibold.push("segoe-sb".to_string());
    }
    let mut icons = Vec::new();
    for f in ["SegoeIcons.ttf", "segmdl2.ttf"] {
        if let Some(b) = load(f) {
            fonts.font_data.insert(format!("icons-{f}"), Arc::new(FontData::from_owned(b)));
            icons.push(format!("icons-{f}"));
        }
    }
    let mut symbols = Vec::new();
    if let Some(b) = load("seguisym.ttf") {
        fonts.font_data.insert("segoe-sym".into(), Arc::new(FontData::from_owned(b)));
        symbols.push("segoe-sym".to_string());
    }
    let defaults = fonts.families.get(&FontFamily::Proportional).cloned().unwrap_or_default();
    let mut prop = regular.clone();
    prop.extend(icons.iter().cloned());
    prop.extend(symbols.iter().cloned());
    prop.extend(defaults.iter().cloned());
    fonts.families.insert(FontFamily::Proportional, prop);
    let mut sb = if semibold.is_empty() { regular.clone() } else { semibold };
    sb.extend(icons.iter().cloned());
    sb.extend(symbols.iter().cloned());
    sb.extend(defaults.iter().cloned());
    fonts.families.insert(FontFamily::Name("semibold".into()), sb);
    if let Some(mono) = fonts.families.get_mut(&FontFamily::Monospace) {
        mono.extend(icons);
    }
    ctx.set_fonts(fonts);
}

pub fn semibold() -> FontFamily {
    FontFamily::Name("semibold".into())
}

pub fn apply(ctx: &egui::Context) {
    install_fonts(ctx);
    let mut v = egui::Visuals::dark();
    v.panel_fill = SURFACE;
    v.window_fill = RAISED;
    v.window_stroke = Stroke::new(1.0, BORDER_STRONG);
    v.extreme_bg_color = Color32::from_rgb(15, 16, 18);
    v.faint_bg_color = RAISED;
    v.override_text_color = None;
    v.selection.bg_fill = ACCENT_DIM;
    v.selection.stroke = Stroke::new(1.0, ACCENT);
    v.hyperlink_color = ACCENT;
    v.window_shadow = egui::epaint::Shadow { offset: [0, 6], blur: 18, spread: 0, color: Color32::from_black_alpha(110) };
    v.popup_shadow = egui::epaint::Shadow { offset: [0, 4], blur: 12, spread: 0, color: Color32::from_black_alpha(100) };
    let r = CornerRadius::same(6);
    for w in [&mut v.widgets.noninteractive, &mut v.widgets.inactive, &mut v.widgets.hovered, &mut v.widgets.active, &mut v.widgets.open] {
        w.corner_radius = r;
        w.expansion = 0.0;
    }
    v.widgets.noninteractive.bg_fill = RAISED;
    v.widgets.noninteractive.weak_bg_fill = RAISED;
    v.widgets.noninteractive.bg_stroke = Stroke::new(1.0, BORDER);
    v.widgets.noninteractive.fg_stroke = Stroke::new(1.0, TEXT);
    // bg_fill = sliderrails en vinkjes, weak_bg_fill = knoppen.
    v.widgets.inactive.bg_fill = Color32::from_rgb(48, 50, 56);
    v.widgets.inactive.weak_bg_fill = RAISED;
    v.widgets.inactive.bg_stroke = Stroke::new(1.0, BORDER);
    v.widgets.inactive.fg_stroke = Stroke::new(1.0, TEXT);
    v.widgets.hovered.bg_fill = Color32::from_rgb(60, 62, 70);
    v.widgets.hovered.weak_bg_fill = HOVER;
    v.widgets.hovered.bg_stroke = Stroke::new(1.0, BORDER_STRONG);
    v.widgets.hovered.fg_stroke = Stroke::new(1.0, Color32::WHITE);
    v.widgets.active.bg_fill = ACCENT;
    v.widgets.active.weak_bg_fill = PRESSED;
    v.widgets.active.bg_stroke = Stroke::new(1.0, BORDER_STRONG);
    v.widgets.active.fg_stroke = Stroke::new(1.0, Color32::WHITE);
    v.widgets.open.weak_bg_fill = HOVER;
    v.widgets.open.bg_stroke = Stroke::new(1.0, BORDER_STRONG);
    v.slider_trailing_fill = true;
    v.handle_shape = egui::style::HandleShape::Circle;
    v.window_corner_radius = CornerRadius::same(10);
    v.menu_corner_radius = CornerRadius::same(8);
    ctx.set_theme(egui::Theme::Dark);
    ctx.set_visuals_of(egui::Theme::Dark, v);
    ctx.all_styles_mut(|s| {
        s.spacing.item_spacing = Vec2::new(8.0, 6.0);
        s.spacing.button_padding = Vec2::new(12.0, 5.0);
        s.spacing.interact_size.y = 24.0;
        s.spacing.slider_rail_height = 4.0;
        s.spacing.menu_margin = Margin::same(6);
        s.spacing.combo_width = 160.0;
        s.text_styles.insert(egui::TextStyle::Body, FontId::proportional(14.0));
        s.text_styles.insert(egui::TextStyle::Button, FontId::proportional(14.0));
        s.text_styles.insert(egui::TextStyle::Heading, FontId::new(22.0, semibold()));
        s.text_styles.insert(egui::TextStyle::Small, FontId::proportional(12.0));
        s.text_styles.insert(egui::TextStyle::Monospace, FontId::monospace(13.0));
        s.visuals.widgets.inactive.fg_stroke = Stroke::new(1.0, TEXT);
    });
}

/// LED-kleur naar schermkleur (iets opgehelderd, want LEDs ogen feller dan pixels).
pub fn led(c: Rgb) -> Color32 {
    let f = |v: u8| -> u8 { (255.0 * (v as f32 / 255.0).powf(0.62)).round() as u8 };
    Color32::from_rgb(f(c.r), f(c.g), f(c.b))
}

// ---- Tekst ----

pub fn title(text: impl Into<String>) -> RichText {
    RichText::new(text).size(22.0).family(semibold()).color(TEXT)
}

pub fn strong(text: impl Into<String>) -> RichText {
    RichText::new(text).family(semibold()).color(TEXT)
}

pub fn dim(text: impl Into<String>) -> RichText {
    RichText::new(text).color(MUTED)
}

pub fn small_label(text: impl Into<String>) -> RichText {
    RichText::new(text).size(12.0).color(MUTED)
}

/// Kopje boven een groep instellingen: klein, rustig, in hoofdletters.
pub fn overline(text: &str) -> RichText {
    RichText::new(text.to_uppercase()).size(11.0).family(semibold()).color(FAINT)
}

pub fn icon_text(icon: &str, text: &str) -> String {
    if text.is_empty() { icon.to_string() } else { format!("{icon}   {text}") }
}

// ---- Bouwstenen ----

/// Kaart: iets lichter vlak met een dunne rand.
pub fn card<R>(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
    egui::Frame::new()
        .fill(RAISED)
        .stroke(Stroke::new(1.0, BORDER))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(Margin::same(16))
        .show(ui, add)
        .inner
}

/// Kaart met een kopje.
pub fn section<R>(ui: &mut egui::Ui, heading: &str, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
    card(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.label(strong(heading).size(15.0));
        ui.add_space(6.0);
        add(ui)
    })
}

/// Hoofdknop in de accentkleur.
pub fn primary_button(ui: &mut egui::Ui, icon: &str, text: &str) -> egui::Response {
    let b = egui::Button::new(RichText::new(icon_text(icon, text)).color(Color32::WHITE).family(semibold()))
        .fill(ACCENT)
        .stroke(Stroke::NONE)
        .min_size(Vec2::new(0.0, 32.0));
    ui.add(b)
}

/// Gewone knop met pictogram.
pub fn button(ui: &mut egui::Ui, icon: &str, text: &str) -> egui::Response {
    ui.add(egui::Button::new(icon_text(icon, text)).min_size(Vec2::new(0.0, 30.0)))
}

/// Alleen een pictogram, zonder kader (werkbalken).
pub fn icon_button(ui: &mut egui::Ui, icon: &str, tooltip: &str) -> egui::Response {
    icon_button_sized(ui, icon, tooltip, 30.0, false)
}

pub fn icon_button_sized(ui: &mut egui::Ui, icon: &str, tooltip: &str, size: f32, active: bool) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(size), Sense::click());
    let fill = if active {
        ACCENT_DIM
    } else if resp.is_pointer_button_down_on() {
        PRESSED
    } else if resp.hovered() {
        HOVER
    } else {
        Color32::TRANSPARENT
    };
    let p = ui.painter();
    p.rect_filled(rect, CornerRadius::same(6), fill);
    let col = if !ui.is_enabled() {
        FAINT
    } else if active {
        ACCENT
    } else if resp.hovered() {
        Color32::WHITE
    } else {
        TEXT
    };
    p.text(rect.center(), egui::Align2::CENTER_CENTER, icon, FontId::proportional(size * 0.5), col);
    if tooltip.is_empty() { resp } else { resp.on_hover_text(tooltip) }
}

/// Grote ronde afspeelknop.
pub fn round_button(ui: &mut egui::Ui, icon: &str, tooltip: &str, size: f32) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(size), Sense::click());
    let enabled = ui.is_enabled();
    let fill = if !enabled {
        HOVER
    } else if resp.hovered() {
        Color32::WHITE
    } else {
        Color32::from_rgb(236, 237, 240)
    };
    ui.painter().circle_filled(rect.center(), size / 2.0, fill);
    ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, icon, FontId::proportional(size * 0.4), if enabled { BG } else { FAINT });
    resp.on_hover_text(tooltip)
}

/// Gesegmenteerde keuze (bv. moeilijkheid). Geeft de gekozen index terug als die verandert.
pub fn segmented(ui: &mut egui::Ui, options: &[&str], selected: usize, tooltips: &[&str]) -> Option<usize> {
    let mut out = None;
    egui::Frame::new().fill(BG).stroke(Stroke::new(1.0, BORDER)).corner_radius(CornerRadius::same(8)).inner_margin(Margin::same(3)).show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            // In een rij van rechts naar links omgekeerd tekenen, zodat de volgorde klopt.
            let rtl = ui.layout().prefer_right_to_left();
            let order: Vec<usize> = if rtl { (0..options.len()).rev().collect() } else { (0..options.len()).collect() };
            for i in order {
                let o = &options[i];
                let sel = i == selected;
                let txt = if sel { RichText::new(*o).color(Color32::WHITE).family(semibold()) } else { RichText::new(*o).color(MUTED) };
                let b = egui::Button::new(txt).fill(if sel { HOVER } else { Color32::TRANSPARENT }).stroke(if sel { Stroke::new(1.0, BORDER_STRONG) } else { Stroke::NONE }).min_size(Vec2::new(0.0, 26.0));
                let mut r = ui.add(b);
                if let Some(t) = tooltips.get(i).filter(|t| !t.is_empty()) {
                    r = r.on_hover_text(*t);
                }
                if r.clicked() && !sel {
                    out = Some(i);
                }
            }
        });
    });
    out
}

/// Item in de zijbalk.
pub fn nav_item(ui: &mut egui::Ui, icon: &str, text: &str, selected: bool) -> egui::Response {
    let w = ui.available_width();
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, 36.0), Sense::click());
    let p = ui.painter();
    if selected {
        p.rect_filled(rect, CornerRadius::same(6), HOVER);
        let bar = egui::Rect::from_min_size(rect.left_top() + Vec2::new(0.0, 9.0), Vec2::new(3.0, 18.0));
        p.rect_filled(bar, CornerRadius::same(2), ACCENT);
    } else if resp.hovered() {
        p.rect_filled(rect, CornerRadius::same(6), RAISED);
    }
    let col = if selected { Color32::WHITE } else if resp.hovered() { TEXT } else { MUTED };
    p.text(rect.left_center() + Vec2::new(16.0, 0.0), egui::Align2::LEFT_CENTER, icon, FontId::proportional(16.0), if selected { ACCENT } else { col });
    let font = if selected { FontId::new(14.0, semibold()) } else { FontId::proportional(14.0) };
    p.text(rect.left_center() + Vec2::new(46.0, 0.0), egui::Align2::LEFT_CENTER, text, font, col);
    resp
}

/// Klein label met een gekleurde stip (status, delen van een liedje).
pub fn dot_label(ui: &mut egui::Ui, color: Color32, text: impl Into<String>) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        let (r, _) = ui.allocate_exact_size(Vec2::new(8.0, 14.0), Sense::hover());
        ui.painter().circle_filled(r.center(), 4.0, color);
        ui.label(RichText::new(text).size(12.5).color(MUTED));
    });
}

/// Een sectie-chip: rustig vlak met een kleurstip.
pub fn chip(ui: &mut egui::Ui, color: Color32, text: &str) {
    egui::Frame::new().fill(RAISED).stroke(Stroke::new(1.0, BORDER)).corner_radius(CornerRadius::same(12)).inner_margin(Margin::symmetric(9, 2)).show(ui, |ui| {
        dot_label(ui, color, text);
    });
}

/// Kleurvlakje (kleurstaal) dat klikbaar is.
pub fn swatch(ui: &mut egui::Ui, color: Color32, selected: bool, size: f32) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(size), Sense::click());
    let p = ui.painter();
    p.rect_filled(rect.shrink(2.0), CornerRadius::same(5), color);
    if selected {
        p.rect_stroke(rect, CornerRadius::same(6), Stroke::new(2.0, Color32::WHITE), egui::StrokeKind::Inside);
    } else if resp.hovered() {
        p.rect_stroke(rect, CornerRadius::same(6), Stroke::new(1.0, BORDER_STRONG), egui::StrokeKind::Inside);
    }
    resp
}

/// Lege toestand in het midden van een pagina.
pub fn empty_state(ui: &mut egui::Ui, icon: &str, heading: &str, text: &str) {
    ui.add_space((ui.available_height() * 0.28).max(40.0));
    ui.vertical_centered(|ui| {
        ui.label(RichText::new(icon).size(40.0).color(FAINT));
        ui.add_space(10.0);
        ui.label(strong(heading).size(18.0));
        ui.add_space(2.0);
        ui.label(dim(text));
    });
}

/// Paginakop: titel + ondertitel links, acties rechts.
pub fn page_header(ui: &mut egui::Ui, heading: &str, subtitle: &str, actions: impl FnOnce(&mut egui::Ui)) {
    ui.horizontal(|ui| {
        ui.vertical(|ui| {
            ui.label(title(heading));
            if !subtitle.is_empty() {
                ui.label(dim(subtitle));
            }
        });
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), actions);
    });
    ui.add_space(14.0);
}
