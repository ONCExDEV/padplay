//! Rustig, professioneel thema in de stijl van moderne muziek-apps: zwevende, ronde panelen zonder
//! lijnen en één groene accentkleur, in een lichte en een donkere variant (of die van Windows).
//! Segoe UI als letter en Segoe Fluent Icons voor pictogrammen.
//! Kleur hoort bij de pads en de lichten, niet bij de bediening.

pub use crate::config::ThemeMode;
use crate::device::Rgb;
use eframe::egui::{self, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Margin, RichText, Sense, Stroke, Vec2};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

// ---- Thema ----

/// Donker of niet; bij "Systeem" volgt PadPlay Windows.
pub fn wants_dark(mode: ThemeMode, ctx: &egui::Context) -> bool {
    match mode {
        ThemeMode::System => ctx.system_theme() != Some(egui::Theme::Light),
        ThemeMode::Light => false,
        ThemeMode::Dark => true,
    }
}

struct Palette {
    bg: Color32,
    panel: Color32,
    raised: Color32,
    hover: Color32,
    pressed: Color32,
    border: Color32,
    border_strong: Color32,
    text: Color32,
    muted: Color32,
    faint: Color32,
    accent: Color32,
    accent_dim: Color32,
    device: Color32,
}

const LIGHT: Palette = Palette {
    bg: Color32::from_rgb(226, 229, 233),
    panel: Color32::from_rgb(246, 247, 249),
    raised: Color32::from_rgb(236, 238, 241),
    hover: Color32::from_rgb(227, 230, 234),
    pressed: Color32::from_rgb(216, 220, 225),
    border: Color32::from_rgb(220, 223, 228),
    border_strong: Color32::from_rgb(195, 200, 207),
    text: Color32::from_rgb(22, 24, 29),
    muted: Color32::from_rgb(104, 110, 120),
    faint: Color32::from_rgb(158, 163, 172),
    accent: Color32::from_rgb(16, 178, 122),
    accent_dim: Color32::from_rgb(222, 246, 236),
    device: Color32::from_rgb(26, 27, 31),
};

const DARK: Palette = Palette {
    bg: Color32::from_rgb(5, 5, 7),
    panel: Color32::from_rgb(13, 14, 17),
    raised: Color32::from_rgb(20, 21, 25),
    hover: Color32::from_rgb(27, 29, 34),
    pressed: Color32::from_rgb(37, 39, 45),
    border: Color32::from_rgb(31, 33, 38),
    border_strong: Color32::from_rgb(52, 55, 62),
    text: Color32::from_rgb(232, 234, 238),
    muted: Color32::from_rgb(142, 147, 157),
    faint: Color32::from_rgb(92, 97, 107),
    accent: Color32::from_rgb(30, 196, 137),
    accent_dim: Color32::from_rgb(14, 44, 35),
    device: Color32::from_rgb(4, 4, 6),
};

static DARK_MODE: AtomicBool = AtomicBool::new(false);

fn pal() -> &'static Palette {
    if DARK_MODE.load(Ordering::Relaxed) { &DARK } else { &LIGHT }
}

pub fn is_dark() -> bool {
    DARK_MODE.load(Ordering::Relaxed)
}

// ---- Kleuren ----
// Functies (geen constanten), zodat licht/donker direct wisselt.
/// Vensterachtergrond (tussen de panelen).
#[allow(non_snake_case)]
pub fn BG() -> Color32 {
    pal().bg
}
/// Panelen (zijbalk, hoofdvlak, spelerbalk).
#[allow(non_snake_case)]
pub fn PANEL() -> Color32 {
    pal().panel
}
/// Kaarten en velden binnen een paneel.
#[allow(non_snake_case)]
pub fn RAISED() -> Color32 {
    pal().raised
}
#[allow(non_snake_case)]
pub fn HOVER() -> Color32 {
    pal().hover
}
#[allow(non_snake_case)]
pub fn PRESSED() -> Color32 {
    pal().pressed
}
#[allow(non_snake_case)]
pub fn BORDER() -> Color32 {
    pal().border
}
#[allow(non_snake_case)]
pub fn BORDER_STRONG() -> Color32 {
    pal().border_strong
}
#[allow(non_snake_case)]
pub fn TEXT() -> Color32 {
    pal().text
}
#[allow(non_snake_case)]
pub fn MUTED() -> Color32 {
    pal().muted
}
#[allow(non_snake_case)]
pub fn FAINT() -> Color32 {
    pal().faint
}
#[allow(non_snake_case)]
pub fn ACCENT() -> Color32 {
    pal().accent
}
#[allow(non_snake_case)]
pub fn ACCENT_DIM() -> Color32 {
    pal().accent_dim
}
/// Behuizing van de Launchpad op het scherm (altijd donker, zoals het echte apparaat).
#[allow(non_snake_case)]
pub fn DEVICE() -> Color32 {
    pal().device
}
/// Tekst op een accentvlak.
pub const ON_ACCENT: Color32 = Color32::WHITE;
pub const GOOD: Color32 = Color32::from_rgb(16, 170, 116);
pub const WARN: Color32 = Color32::from_rgb(214, 140, 20);
pub const BAD: Color32 = Color32::from_rgb(222, 64, 64);
/// Opnemen.
pub const REC: Color32 = Color32::from_rgb(230, 40, 80);
/// Uit-pads en randknoppen van de Launchpad op het scherm.
pub const DEVICE_PAD: Color32 = Color32::from_rgb(48, 50, 56);
pub const DEVICE_SIDE: Color32 = Color32::from_rgb(40, 42, 47);
pub const DEVICE_TEXT: Color32 = Color32::from_rgb(160, 164, 172);

/// Ronding van panelen en kaarten.
pub const PANEL_RADIUS: u8 = 18;
pub const CARD_RADIUS: u8 = 14;
/// Knoppen zijn pillen.
pub const PILL: u8 = 16;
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
    pub const HEART: &str = "\u{EB51}";
    pub const HEART_FILL: &str = "\u{EB52}";
    pub const STAR: &str = "\u{E734}";
    pub const STAR_FILL: &str = "\u{E735}";
    pub const RECORD: &str = "\u{E7C8}";
    pub const LOOP: &str = "\u{E8EE}";
    pub const DRUM: &str = "\u{E8D6}";
    pub const EXPORT: &str = "\u{EDE1}";
    pub const IMPORT: &str = "\u{E8B5}";
    pub const REDO: &str = "\u{E7A6}";
    pub const SORT: &str = "\u{E8CB}";
    pub const EDIT: &str = "\u{E70F}";
    pub const COPY: &str = "\u{E8C8}";
    pub const PASTE: &str = "\u{E77F}";
    pub const METRONOME: &str = "\u{E916}";
    pub const PALETTE: &str = "\u{E790}";
    pub const CHEVRON_DOWN: &str = "\u{E70D}";
    pub const CHEVRON_RIGHT: &str = "\u{E76C}";
    pub const UP: &str = "\u{E74A}";
    pub const DOWN: &str = "\u{E74B}";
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

/// Eenmalig: letters en afstanden. Daarna `set_dark` voor de kleuren.
pub fn apply(ctx: &egui::Context, dark: bool) {
    install_fonts(ctx);
    ctx.all_styles_mut(|s| {
        s.spacing.item_spacing = Vec2::new(10.0, 8.0);
        s.spacing.button_padding = Vec2::new(16.0, 7.0);
        s.spacing.interact_size.y = 28.0;
        s.spacing.slider_rail_height = 4.0;
        s.spacing.menu_margin = Margin::same(14);
        s.spacing.combo_width = 170.0;
        s.spacing.scroll = egui::style::ScrollStyle::floating();
        s.text_styles.insert(egui::TextStyle::Body, FontId::proportional(14.0));
        s.text_styles.insert(egui::TextStyle::Button, FontId::proportional(14.0));
        s.text_styles.insert(egui::TextStyle::Heading, FontId::new(24.0, semibold()));
        s.text_styles.insert(egui::TextStyle::Small, FontId::proportional(12.0));
        s.text_styles.insert(egui::TextStyle::Monospace, FontId::monospace(13.0));
    });
    set_dark(ctx, dark);
}

/// Licht of donker zetten (direct, zonder herstart).
pub fn set_dark(ctx: &egui::Context, dark: bool) {
    DARK_MODE.store(dark, Ordering::Relaxed);
    let mut v = if dark { egui::Visuals::dark() } else { egui::Visuals::light() };
    v.panel_fill = BG();
    v.window_fill = PANEL();
    // Geen lijnen: pop-ups zweven met een zachte schaduw.
    v.window_stroke = Stroke::NONE;
    v.extreme_bg_color = RAISED();
    v.faint_bg_color = RAISED();
    v.override_text_color = None;
    v.selection.bg_fill = ACCENT_DIM();
    v.selection.stroke = Stroke::new(1.0, ACCENT());
    v.hyperlink_color = ACCENT();
    let shade = if dark { 120 } else { 28 };
    v.window_shadow = egui::epaint::Shadow { offset: [0, 10], blur: 30, spread: 0, color: Color32::from_black_alpha(shade) };
    v.popup_shadow = egui::epaint::Shadow { offset: [0, 8], blur: 24, spread: 0, color: Color32::from_black_alpha(shade + 2) };
    let r = CornerRadius::same(10);
    for w in [&mut v.widgets.noninteractive, &mut v.widgets.inactive, &mut v.widgets.hovered, &mut v.widgets.active, &mut v.widgets.open] {
        w.corner_radius = r;
        w.expansion = 0.0;
        w.bg_stroke = Stroke::NONE;
    }
    v.widgets.noninteractive.bg_fill = RAISED();
    v.widgets.noninteractive.weak_bg_fill = RAISED();
    v.widgets.noninteractive.fg_stroke = Stroke::new(1.0, TEXT());
    // bg_fill = sliderrails en vinkjes, weak_bg_fill = knoppen.
    // Sliderrails en vinkjes: iets dieper dan het vlak eromheen.
    v.widgets.inactive.bg_fill = PRESSED();
    v.widgets.inactive.weak_bg_fill = HOVER();
    v.widgets.inactive.fg_stroke = Stroke::new(1.0, TEXT());
    v.widgets.hovered.bg_fill = BORDER_STRONG();
    v.widgets.hovered.weak_bg_fill = PRESSED();
    v.widgets.hovered.fg_stroke = Stroke::new(1.0, TEXT());
    v.widgets.active.bg_fill = ACCENT();
    v.widgets.active.weak_bg_fill = BORDER_STRONG();
    v.widgets.active.fg_stroke = Stroke::new(1.0, TEXT());
    v.widgets.open.weak_bg_fill = HOVER();
    v.widgets.open.fg_stroke = Stroke::new(1.0, TEXT());
    v.slider_trailing_fill = true;
    v.handle_shape = egui::style::HandleShape::Circle;
    v.window_corner_radius = CornerRadius::same(CARD_RADIUS);
    v.menu_corner_radius = CornerRadius::same(12);
    let theme = if dark { egui::Theme::Dark } else { egui::Theme::Light };
    ctx.set_visuals_of(theme, v);
    ctx.set_theme(theme);
}

/// Grijs voor golfvormen en hulplijnen dat in beide thema's rustig oogt.
pub fn line(alpha: f32) -> Color32 {
    TEXT().gamma_multiply(alpha)
}
/// LED-kleur naar schermkleur (iets opgehelderd, want LEDs ogen feller dan pixels).
pub fn led(c: Rgb) -> Color32 {
    let f = |v: u8| -> u8 { (255.0 * (v as f32 / 255.0).powf(0.62)).round() as u8 };
    Color32::from_rgb(f(c.r), f(c.g), f(c.b))
}

// ---- Tekst ----

pub fn title(text: impl Into<String>) -> RichText {
    RichText::new(text).size(22.0).family(semibold()).color(TEXT())
}

pub fn strong(text: impl Into<String>) -> RichText {
    RichText::new(text).family(semibold()).color(TEXT())
}

pub fn dim(text: impl Into<String>) -> RichText {
    RichText::new(text).color(MUTED())
}

pub fn small_label(text: impl Into<String>) -> RichText {
    RichText::new(text).size(12.0).color(MUTED())
}

/// Kopje boven een groep instellingen: klein, rustig, in hoofdletters.
pub fn overline(text: &str) -> RichText {
    RichText::new(text.to_uppercase()).size(11.0).family(semibold()).color(FAINT())
}

pub fn icon_text(icon: &str, text: &str) -> String {
    if text.is_empty() { icon.to_string() } else { format!("{icon}   {text}") }
}

// ---- Bouwstenen ----

/// Zwevend, rond paneel dat de beschikbare ruimte vult (zijbalk, hoofdvlak, spelerbalk).
pub fn panel<R>(ui: &mut egui::Ui, margin: Margin, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
    egui::Frame::new()
        .fill(PANEL())
        .corner_radius(CornerRadius::same(PANEL_RADIUS))
        .inner_margin(margin)
        .show(ui, |ui| {
            ui.set_min_size(ui.available_size());
            add(ui)
        })
        .inner
}

/// Kaart: iets lichter, rond vlak.
pub fn card<R>(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
    egui::Frame::new().fill(RAISED()).corner_radius(CornerRadius::same(CARD_RADIUS)).inner_margin(Margin::same(18)).show(ui, add).inner
}

/// Bewaarde open/dicht-standen van [`fold`], per id.
static FOLDS: std::sync::Mutex<std::collections::BTreeMap<String, bool>> = std::sync::Mutex::new(std::collections::BTreeMap::new());
static FOLDS_DIRTY: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Bij het starten: de bewaarde standen uit de instellingen.
pub fn load_folds(saved: &std::collections::BTreeMap<String, bool>) {
    if let Ok(mut m) = FOLDS.lock() {
        *m = saved.clone();
    }
}

/// Gewijzigde standen om te bewaren (alleen na een klik).
pub fn take_folds() -> Option<std::collections::BTreeMap<String, bool>> {
    if !FOLDS_DIRTY.swap(false, std::sync::atomic::Ordering::Relaxed) {
        return None;
    }
    FOLDS.lock().ok().map(|m| m.clone())
}

/// Uitklapbare categorie: een rond vlak met een kop (pijltje, titel, optioneel een korte
/// samenvatting rechts) en daaronder de inhoud. Onthoudt open/dicht per `id`.
pub fn fold<R>(ui: &mut egui::Ui, id: impl std::hash::Hash + std::fmt::Debug, heading: &str, summary: &str, default_open: bool, add: impl FnOnce(&mut egui::Ui) -> R) -> Option<R> {
    // Open/dicht blijft ook na herstarten bewaard (zie `load_folds` / `take_folds`).
    let key = format!("{id:?}");
    let default_open = FOLDS.lock().ok().and_then(|m| m.get(&key).copied()).unwrap_or(default_open);
    let id = ui.make_persistent_id(id);
    let mut state = egui::collapsing_header::CollapsingState::load_with_default_open(ui.ctx(), id, default_open);
    let was_open = state.is_open();
    let mut out = None;
    egui::Frame::new().fill(RAISED()).corner_radius(CornerRadius::same(CARD_RADIUS)).inner_margin(Margin::symmetric(16, 4)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        let open = state.is_open();
        let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 40.0), Sense::click());
        if resp.clicked() {
            state.toggle(ui);
            if let Ok(mut m) = FOLDS.lock() {
                m.insert(key.clone(), !was_open);
                FOLDS_DIRTY.store(true, std::sync::atomic::Ordering::Relaxed);
            }
        }
        let p = ui.painter();
        let col = if resp.hovered() { TEXT() } else { MUTED() };
        p.text(rect.left_center() + Vec2::new(6.0, 0.0), egui::Align2::CENTER_CENTER, if open { icon::CHEVRON_DOWN } else { icon::CHEVRON_RIGHT }, FontId::proportional(11.0), col);
        p.text(rect.left_center() + Vec2::new(22.0, 0.0), egui::Align2::LEFT_CENTER, heading, FontId::new(14.0, semibold()), TEXT());
        if !summary.is_empty() {
            let max_w = rect.width() * 0.5;
            let galley = p.layout(summary.to_string(), FontId::proportional(12.0), FAINT(), max_w);
            let pos = egui::pos2(rect.right() - galley.size().x, rect.center().y - galley.size().y / 2.0);
            p.galley(pos, galley, FAINT());
        }
        state.show_body_unindented(ui, |ui| {
            ui.add_space(4.0);
            out = Some(add(ui));
            ui.add_space(12.0);
        });
    });
    out
}

/// Getalveld waarin je zelf een waarde typt; komma en punt mogen allebei ("2,5" of "2.5").
/// Ook slepen werkt. Geeft true als de waarde veranderd is.
pub fn number(ui: &mut egui::Ui, value: &mut f32, range: std::ops::RangeInclusive<f32>, decimals: usize, suffix: &str) -> bool {
    let suffix = suffix.to_string();
    let lo = *range.start();
    let hi = *range.end();
    let speed = ((hi - lo) / 300.0).max(0.01);
    let dv = egui::DragValue::new(value)
        .range(range)
        .speed(speed)
        .max_decimals(decimals)
        .min_decimals(0)
        .custom_formatter(move |v, _| {
            let s = format!("{v:.decimals$}");
            let s = if s.contains('.') { s.trim_end_matches('0').trim_end_matches('.').to_string() } else { s };
            format!("{}{suffix}", s.replace('.', ","))
        })
        .custom_parser(|t| {
            let clean: String = t.trim().replace(',', ".").chars().filter(|c| c.is_ascii_digit() || *c == '.' || *c == '-').collect();
            clean.parse::<f64>().ok()
        });
    let resp = egui::Frame::new().fill(HOVER()).corner_radius(CornerRadius::same(PILL)).inner_margin(Margin::symmetric(8, 2)).show(ui, |ui| ui.add_sized(Vec2::new(64.0, 26.0), dv)).inner;
    resp.on_hover_text("Klik om zelf een waarde te typen (komma of punt), of sleep").changed()
}

/// Een rij met een label links en de bediening rechts (rustige opties-lijst).
pub fn row(ui: &mut egui::Ui, label: &str, add: impl FnOnce(&mut egui::Ui)) {
    ui.horizontal(|ui| {
        ui.set_min_height(32.0);
        ui.label(RichText::new(label).size(13.0).color(MUTED()));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), add);
    });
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

/// Hoofdknop: mintgroene pil.
pub fn primary_button(ui: &mut egui::Ui, icon: &str, text: &str) -> egui::Response {
    let b = egui::Button::new(RichText::new(icon_text(icon, text)).color(ON_ACCENT).family(semibold()))
        .fill(if ui.is_enabled() { ACCENT() } else { HOVER() })
        .stroke(Stroke::NONE)
        .corner_radius(CornerRadius::same(PILL))
        .min_size(Vec2::new(0.0, 32.0));
    ui.add(b)
}

/// Gewone knop met pictogram (pil).
pub fn button(ui: &mut egui::Ui, icon: &str, text: &str) -> egui::Response {
    ui.add(egui::Button::new(icon_text(icon, text)).corner_radius(CornerRadius::same(PILL)).min_size(Vec2::new(0.0, 32.0)))
}

/// Pil die aan of uit staat (filters, opties).
pub fn pill(ui: &mut egui::Ui, text: &str, on: bool) -> egui::Response {
    let txt = if on { RichText::new(text).color(ON_ACCENT).family(semibold()) } else { RichText::new(text).color(TEXT()) };
    ui.add(egui::Button::new(txt).fill(if on { ACCENT() } else { PRESSED() }).stroke(Stroke::NONE).corner_radius(CornerRadius::same(PILL)).min_size(Vec2::new(0.0, 32.0)))
}

/// Opneemknop: rode pil, knippert tijdens opnemen.
pub fn record_button(ui: &mut egui::Ui, text: &str, recording: bool, t: f64) -> egui::Response {
    let a = if recording { 0.65 + 0.35 * ((t * 4.0).sin() as f32).abs() } else { 1.0 };
    let fill = if recording { REC.gamma_multiply(a) } else { HOVER() };
    let col = if recording { Color32::WHITE } else { REC };
    let b = egui::Button::new(RichText::new(icon_text(icon::RECORD, text)).color(col).family(semibold()))
        .fill(fill)
        .stroke(Stroke::NONE)
        .corner_radius(CornerRadius::same(PILL))
        .min_size(Vec2::new(0.0, 32.0));
    ui.add(b)
}

/// Alleen een pictogram, zonder kader (werkbalken).
pub fn icon_button(ui: &mut egui::Ui, icon: &str, tooltip: &str) -> egui::Response {
    icon_button_sized(ui, icon, tooltip, 32.0, false)
}

pub fn icon_button_sized(ui: &mut egui::Ui, icon: &str, tooltip: &str, size: f32, active: bool) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(size), Sense::click());
    let fill = if active {
        ACCENT_DIM()
    } else if resp.is_pointer_button_down_on() {
        PRESSED()
    } else if resp.hovered() {
        HOVER()
    } else {
        Color32::TRANSPARENT
    };
    let p = ui.painter();
    p.circle_filled(rect.center(), size / 2.0, fill);
    let col = if !ui.is_enabled() {
        FAINT()
    } else if active {
        ACCENT()
    } else if resp.hovered() {
        TEXT()
    } else {
        MUTED()
    };
    p.text(rect.center(), egui::Align2::CENTER_CENTER, icon, FontId::proportional(size * 0.47), col);
    if tooltip.is_empty() { resp } else { resp.on_hover_text(tooltip) }
}

/// Grote ronde afspeelknop (donker op licht).
pub fn round_button(ui: &mut egui::Ui, icon: &str, tooltip: &str, size: f32) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(size), Sense::click());
    let enabled = ui.is_enabled();
    let fill = if !enabled {
        HOVER()
    } else if resp.hovered() {
        TEXT().lerp_to_gamma(MUTED(), 0.25)
    } else {
        TEXT()
    };
    let r = if resp.hovered() && enabled { size / 2.0 + 1.0 } else { size / 2.0 };
    ui.painter().circle_filled(rect.center(), r, fill);
    ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, icon, FontId::proportional(size * 0.4), if enabled { PANEL() } else { FAINT() });
    resp.on_hover_text(tooltip)
}

/// Aan/uit-schakelaar (zoals op een telefoon).
pub fn toggle(ui: &mut egui::Ui, on: &mut bool) -> egui::Response {
    let size = Vec2::new(40.0, 22.0);
    let (rect, mut resp) = ui.allocate_exact_size(size, Sense::click());
    if resp.clicked() {
        *on = !*on;
        resp.mark_changed();
    }
    let t = ui.ctx().animate_bool_responsive(resp.id, *on);
    let fill = BORDER_STRONG().lerp_to_gamma(ACCENT(), t);
    let p = ui.painter();
    p.rect_filled(rect, CornerRadius::same(11), fill);
    let x = egui::lerp(rect.left() + 11.0..=rect.right() - 11.0, t);
    p.circle_filled(egui::pos2(x, rect.center().y + 0.5), 8.5, Color32::from_black_alpha(25));
    p.circle_filled(egui::pos2(x, rect.center().y), 8.5, Color32::WHITE);
    resp
}

/// Klein (i)-pictogram met uitleg bij aanwijzen, in plaats van lange zinnen.
pub fn info(ui: &mut egui::Ui, text: &str) {
    ui.label(RichText::new(icon::INFO).size(13.0).color(FAINT())).on_hover_text(text);
}

/// Grote ronde knop met een plus (nieuwe versie e.d.).
pub fn add_button(ui: &mut egui::Ui, tooltip: &str, size: f32) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(size), Sense::click());
    let fill = if resp.hovered() { ACCENT() } else { ACCENT_DIM() };
    ui.painter().circle_filled(rect.center(), size / 2.0, fill);
    ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, icon::ADD, FontId::proportional(size * 0.42), if resp.hovered() { Color32::WHITE } else { ACCENT() });
    resp.on_hover_text(tooltip)
}

/// Gesegmenteerde keuze als pillen in een rond vlak. Geeft de gekozen index terug als die verandert.
pub fn segmented(ui: &mut egui::Ui, options: &[&str], selected: usize, tooltips: &[&str]) -> Option<usize> {
    let mut out = None;
    egui::Frame::new().fill(HOVER()).corner_radius(CornerRadius::same(PILL + 2)).inner_margin(Margin::same(3)).show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            // In een rij van rechts naar links omgekeerd tekenen, zodat de volgorde klopt.
            let rtl = ui.layout().prefer_right_to_left();
            let order: Vec<usize> = if rtl { (0..options.len()).rev().collect() } else { (0..options.len()).collect() };
            for i in order {
                let o = &options[i];
                let sel = i == selected;
                let txt = if sel { RichText::new(*o).color(TEXT()).family(semibold()) } else { RichText::new(*o).color(MUTED()) };
                let b = egui::Button::new(txt).fill(if sel { PANEL() } else { Color32::TRANSPARENT }).stroke(Stroke::NONE).corner_radius(CornerRadius::same(PILL)).min_size(Vec2::new(0.0, 28.0));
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
        p.rect_filled(rect, CornerRadius::same(10), HOVER());
    } else if resp.hovered() {
        p.rect_filled(rect, CornerRadius::same(10), RAISED());
    }
    let col = if selected || resp.hovered() { TEXT() } else { MUTED() };
    p.text(rect.left_center() + Vec2::new(16.0, 0.0), egui::Align2::LEFT_CENTER, icon, FontId::proportional(17.0), if selected { ACCENT() } else { col });
    let font = if selected { FontId::new(14.5, semibold()) } else { FontId::proportional(14.5) };
    p.text(rect.left_center() + Vec2::new(46.0, 0.0), egui::Align2::LEFT_CENTER, text, font, col);
    resp
}

/// Kopje boven een groep in de zijbalk.
pub fn nav_section(ui: &mut egui::Ui, text: &str) {
    ui.horizontal(|ui| {
        ui.add_space(16.0);
        ui.label(RichText::new(text.to_uppercase()).size(10.5).family(semibold()).color(FAINT()));
    });
    ui.add_space(2.0);
}

/// Knop om de zijbalk in en uit te klappen: een rond paneel met een verticaal streepje.
/// `open` (0..1, geanimeerd) schuift het streepje mee; het vlak links ervan is de zijbalk.
pub fn sidebar_toggle(ui: &mut egui::Ui, open: f32, tooltip: &str) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(30.0), Sense::click());
    let p = ui.painter();
    let hover = resp.hovered();
    if hover {
        p.rect_filled(rect, CornerRadius::same(8), RAISED());
    }
    let col = if hover { TEXT() } else { MUTED() };
    let icon = egui::Rect::from_center_size(rect.center(), Vec2::new(18.0, 15.0));
    let pressed = ui.ctx().animate_bool_with_time(resp.id.with("press"), resp.is_pointer_button_down_on(), 0.08);
    // Het streepje staat bij een open zijbalk links (smal vlak), ingeklapt bijna tegen de rand.
    // Bij aanwijzen schuift het alvast een stukje de kant op waarheen het gaat.
    let hover_t = ui.ctx().animate_bool_with_time(resp.id.with("hover"), hover, 0.12);
    let target = egui::lerp(0.18..=0.42, open) + if open > 0.5 { -0.08 } else { 0.08 } * hover_t;
    let x = icon.left() + icon.width() * target;
    let fill = egui::Rect::from_min_max(icon.min, egui::pos2(x, icon.bottom()));
    p.rect_filled(fill.shrink(1.5), CornerRadius::same(2), col.gamma_multiply(0.18 + 0.22 * open));
    p.rect_stroke(icon, CornerRadius::same(4), Stroke::new(1.5, col), egui::StrokeKind::Inside);
    let w = 1.5 + pressed;
    p.line_segment([egui::pos2(x, icon.top() + 1.5), egui::pos2(x, icon.bottom() - 1.5)], Stroke::new(w, col));
    resp.on_hover_text(tooltip)
}

/// Menu-item als alleen een pictogram (ingeklapt menu); de naam staat in de tooltip.
pub fn nav_icon(ui: &mut egui::Ui, icon: &str, text: &str, selected: bool) -> egui::Response {
    let w = ui.available_width();
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, 36.0), Sense::click());
    let p = ui.painter();
    if selected {
        p.rect_filled(rect, CornerRadius::same(10), HOVER());
    } else if resp.hovered() {
        p.rect_filled(rect, CornerRadius::same(10), RAISED());
    }
    let col = if selected {
        ACCENT()
    } else if resp.hovered() {
        TEXT()
    } else {
        MUTED()
    };
    p.text(rect.center(), egui::Align2::CENTER_CENTER, icon, FontId::proportional(17.0), col);
    resp.on_hover_text(text)
}

/// Klein label met een gekleurde stip (status, delen van een liedje).
pub fn dot_label(ui: &mut egui::Ui, color: Color32, text: impl Into<String>) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        let (r, _) = ui.allocate_exact_size(Vec2::new(8.0, 14.0), Sense::hover());
        ui.painter().circle_filled(r.center(), 4.0, color);
        ui.label(RichText::new(text).size(12.5).color(MUTED()));
    });
}

/// Een sectie-chip: rustig rond vlak met een kleurstip.
pub fn chip(ui: &mut egui::Ui, color: Color32, text: &str) {
    egui::Frame::new().fill(HOVER()).corner_radius(CornerRadius::same(PILL)).inner_margin(Margin::symmetric(10, 3)).show(ui, |ui| {
        dot_label(ui, color, text);
    });
}

/// Kleurvlakje (kleurstaal) dat klikbaar is.
pub fn swatch(ui: &mut egui::Ui, color: Color32, selected: bool, size: f32) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(size), Sense::click());
    let p = ui.painter();
    p.circle_filled(rect.center(), size / 2.0 - 2.0, color);
    if selected {
        p.circle_stroke(rect.center(), size / 2.0 - 0.5, Stroke::new(2.0, TEXT()));
    } else if resp.hovered() {
        p.circle_stroke(rect.center(), size / 2.0 - 0.5, Stroke::new(1.0, BORDER_STRONG()));
    }
    resp
}

/// Lege toestand in het midden van een pagina.
pub fn empty_state(ui: &mut egui::Ui, icon: &str, heading: &str, text: &str) {
    ui.add_space((ui.available_height() * 0.28).max(40.0));
    ui.vertical_centered(|ui| {
        let (r, _) = ui.allocate_exact_size(Vec2::splat(72.0), Sense::hover());
        ui.painter().circle_filled(r.center(), 36.0, RAISED());
        ui.painter().text(r.center(), egui::Align2::CENTER_CENTER, icon, FontId::proportional(30.0), MUTED());
        ui.add_space(12.0);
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

/// Dunne voortgangsbalk met ronde uiteinden.
pub fn progress_bar(ui: &mut egui::Ui, width: f32, frac: f32, color: Color32) -> egui::Response {
    let (r, resp) = ui.allocate_exact_size(Vec2::new(width, 12.0), Sense::click_and_drag());
    let y = r.center().y;
    let h = if resp.hovered() { 5.0 } else { 4.0 };
    let track = egui::Rect::from_min_max(egui::pos2(r.left(), y - h / 2.0), egui::pos2(r.right(), y + h / 2.0));
    ui.painter().rect_filled(track, CornerRadius::same(3), HOVER());
    let f = frac.clamp(0.0, 1.0);
    let done = egui::Rect::from_min_max(track.min, egui::pos2(track.left() + track.width() * f, track.bottom()));
    ui.painter().rect_filled(done, CornerRadius::same(3), if resp.hovered() { ACCENT() } else { color });
    if resp.hovered() {
        ui.painter().circle_filled(egui::pos2(done.right(), y), 6.0, TEXT());
    }
    resp
}

/// Rond hoesje: afbeelding als die er is, anders een rustig vlak met een noot.
pub fn cover(ui: &mut egui::Ui, tex: Option<&egui::TextureHandle>, size: f32, tint: Color32) -> egui::Response {
    let (r, resp) = ui.allocate_exact_size(Vec2::splat(size), Sense::click());
    paint_cover(ui.painter(), r, tex, tint);
    resp
}

pub fn paint_cover(p: &egui::Painter, r: egui::Rect, tex: Option<&egui::TextureHandle>, tint: Color32) {
    let radius = CornerRadius::same((r.width() * 0.16).clamp(4.0, 12.0) as u8);
    match tex {
        Some(t) => {
            let uv = egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0));
            p.add(egui::epaint::RectShape::filled(r, radius, Color32::WHITE).with_texture(t.id(), uv));
        }
        None => {
            p.rect_filled(r, radius, HOVER());
            p.text(r.center(), egui::Align2::CENTER_CENTER, icon::MUSIC, FontId::proportional(r.width() * 0.4), tint);
        }
    }
}
