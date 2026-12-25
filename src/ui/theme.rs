//! Het uiterlijk van PadPlay: ronde panelen die los van elkaar op het venster liggen, veel lucht en per
//! thema één accentkleur. Alle kleuren, maten en bouwstenen staan hier; schermen kiezen nooit zelf een kleur.
//! Kleur hoort verder bij de pads en de lichten, niet bij de bediening.

pub use crate::config::{ThemeColors, ThemeMode};
use crate::device::Rgb;
use eframe::egui::{self, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Margin, Rect, RichText, Sense, Stroke, Vec2};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, RwLock};

// ---- Thema ----

/// Het thema dat je ziet; bij "Zoals Windows" is dat Nacht of Dag.
pub fn resolve(mode: ThemeMode, ctx: &egui::Context) -> ThemeMode {
    match mode {
        ThemeMode::System if ctx.system_theme() == Some(egui::Theme::Light) => ThemeMode::Daylight,
        ThemeMode::System => ThemeMode::Night,
        m => m,
    }
}

#[derive(Clone, Copy)]
struct Palette {
    dark: bool,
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
    /// Tekst op een accentvlak.
    on_accent: Color32,
    device: Color32,
}

/// Nacht: inktzwart met limoen, de kleur van het logo.
const NIGHT: Palette = Palette {
    dark: true,
    bg: Color32::from_rgb(11, 12, 15),
    panel: Color32::from_rgb(19, 21, 25),
    raised: Color32::from_rgb(28, 31, 37),
    hover: Color32::from_rgb(37, 41, 48),
    pressed: Color32::from_rgb(48, 53, 62),
    border: Color32::from_rgb(35, 39, 46),
    border_strong: Color32::from_rgb(65, 72, 85),
    text: Color32::from_rgb(241, 243, 245),
    muted: Color32::from_rgb(160, 167, 178),
    faint: Color32::from_rgb(108, 115, 128),
    accent: Color32::from_rgb(198, 242, 78),
    accent_dim: Color32::from_rgb(40, 50, 26),
    on_accent: Color32::from_rgb(20, 25, 10),
    device: Color32::from_rgb(8, 9, 11),
};

/// Grafiet: neutraal grijs met groen, zoals een studioprogramma.
const GRAPHITE: Palette = Palette {
    dark: true,
    bg: Color32::from_rgb(23, 24, 26),
    panel: Color32::from_rgb(32, 33, 36),
    raised: Color32::from_rgb(42, 43, 47),
    hover: Color32::from_rgb(52, 54, 58),
    pressed: Color32::from_rgb(64, 66, 71),
    border: Color32::from_rgb(48, 50, 54),
    border_strong: Color32::from_rgb(84, 87, 94),
    text: Color32::from_rgb(236, 237, 239),
    muted: Color32::from_rgb(169, 172, 178),
    faint: Color32::from_rgb(119, 122, 129),
    accent: Color32::from_rgb(61, 220, 151),
    accent_dim: Color32::from_rgb(31, 58, 48),
    on_accent: Color32::from_rgb(6, 33, 15),
    device: Color32::from_rgb(13, 14, 16),
};

/// Oceaan: diep blauw met ijsblauw.
const OCEAN: Palette = Palette {
    dark: true,
    bg: Color32::from_rgb(7, 18, 26),
    panel: Color32::from_rgb(13, 28, 39),
    raised: Color32::from_rgb(21, 40, 54),
    hover: Color32::from_rgb(29, 52, 70),
    pressed: Color32::from_rgb(39, 67, 87),
    border: Color32::from_rgb(26, 47, 63),
    border_strong: Color32::from_rgb(59, 93, 118),
    text: Color32::from_rgb(233, 243, 248),
    muted: Color32::from_rgb(152, 176, 192),
    faint: Color32::from_rgb(98, 124, 143),
    accent: Color32::from_rgb(76, 201, 240),
    accent_dim: Color32::from_rgb(18, 57, 74),
    on_accent: Color32::from_rgb(4, 33, 44),
    device: Color32::from_rgb(5, 12, 18),
};

/// Gloed: warm bruinzwart met oranje.
const EMBER: Palette = Palette {
    dark: true,
    bg: Color32::from_rgb(20, 15, 13),
    panel: Color32::from_rgb(29, 23, 20),
    raised: Color32::from_rgb(41, 33, 29),
    hover: Color32::from_rgb(52, 42, 37),
    pressed: Color32::from_rgb(67, 54, 47),
    border: Color32::from_rgb(49, 39, 31),
    border_strong: Color32::from_rgb(95, 78, 68),
    text: Color32::from_rgb(247, 240, 235),
    muted: Color32::from_rgb(184, 169, 159),
    faint: Color32::from_rgb(130, 114, 104),
    accent: Color32::from_rgb(255, 138, 76),
    accent_dim: Color32::from_rgb(69, 40, 24),
    on_accent: Color32::from_rgb(42, 16, 5),
    device: Color32::from_rgb(13, 10, 8),
};

/// Dag: wit papier met kobaltblauw.
const DAYLIGHT: Palette = Palette {
    dark: false,
    bg: Color32::from_rgb(231, 233, 237),
    panel: Color32::from_rgb(255, 255, 255),
    raised: Color32::from_rgb(243, 244, 246),
    hover: Color32::from_rgb(233, 235, 239),
    pressed: Color32::from_rgb(220, 223, 228),
    border: Color32::from_rgb(225, 228, 232),
    border_strong: Color32::from_rgb(188, 194, 203),
    text: Color32::from_rgb(20, 22, 26),
    muted: Color32::from_rgb(89, 96, 107),
    faint: Color32::from_rgb(133, 140, 151),
    accent: Color32::from_rgb(42, 99, 240),
    accent_dim: Color32::from_rgb(227, 235, 255),
    on_accent: Color32::from_rgb(255, 255, 255),
    device: Color32::from_rgb(26, 27, 31),
};

/// Zand: warm crème met terracotta.
const SAND: Palette = Palette {
    dark: false,
    bg: Color32::from_rgb(232, 224, 211),
    panel: Color32::from_rgb(251, 247, 240),
    raised: Color32::from_rgb(242, 236, 225),
    hover: Color32::from_rgb(232, 224, 210),
    pressed: Color32::from_rgb(218, 207, 189),
    border: Color32::from_rgb(228, 219, 203),
    border_strong: Color32::from_rgb(192, 179, 158),
    text: Color32::from_rgb(42, 35, 27),
    muted: Color32::from_rgb(106, 95, 81),
    faint: Color32::from_rgb(147, 134, 116),
    accent: Color32::from_rgb(176, 69, 42),
    accent_dim: Color32::from_rgb(245, 221, 210),
    on_accent: Color32::from_rgb(255, 255, 255),
    device: Color32::from_rgb(33, 28, 23),
};

const PALETTES: [&Palette; 6] = [&NIGHT, &GRAPHITE, &OCEAN, &EMBER, &DAYLIGHT, &SAND];

fn index(mode: ThemeMode) -> usize {
    match mode {
        ThemeMode::System | ThemeMode::Night => 0,
        ThemeMode::Graphite => 1,
        ThemeMode::Ocean => 2,
        ThemeMode::Ember => 3,
        ThemeMode::Daylight => 4,
        ThemeMode::Sand => 5,
    }
}

static CURRENT: AtomicUsize = AtomicUsize::new(0);

/// De thema's met jouw eigen kleuren erin.
static OWN: RwLock<Vec<ThemeColors>> = RwLock::new(Vec::new());
static NOW: RwLock<Palette> = RwLock::new(NIGHT);

fn pal() -> Palette {
    *NOW.read().unwrap_or_else(|e| e.into_inner())
}

/// Een thema zoals het nu is, met je eigen kleuren.
fn palette(mode: ThemeMode) -> Palette {
    let plain = PALETTES[index(mode)];
    let own = OWN.read().unwrap_or_else(|e| e.into_inner());
    own.iter().find(|c| index(c.theme) == index(mode)).map_or(*plain, |c| tinted(plain, c))
}

/// Hoe licht een kleur voor het oog is (0..1, volgens WCAG).
fn light(c: Color32) -> f32 {
    let f = |v: u8| {
        let v = f32::from(v) / 255.0;
        if v <= 0.03928 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
    };
    0.2126 * f(c.r()) + 0.7152 * f(c.g()) + 0.0722 * f(c.b())
}

/// Contrast volgens WCAG (1 = gelijk, 21 = zwart op wit).
fn contrast(a: Color32, b: Color32) -> f32 {
    let (a, b) = (light(a) + 0.05, light(b) + 0.05);
    a.max(b) / a.min(b)
}

/// `c` net zo ver naar `to` tot het klopt; wie een goede kleur koos ziet precies die.
fn until(c: Color32, to: Color32, ok: impl Fn(Color32) -> bool) -> Color32 {
    (0..=40).map(|i| c.lerp_to_gamma(to, i as f32 / 40.0)).find(|c| ok(*c)).unwrap_or(to)
}

/// Een thema met een eigen accent of achtergrond. Alle andere kleuren gaan mee, en tekst blijft leesbaar.
fn tinted(plain: &Palette, own: &ThemeColors) -> Palette {
    let rgb = |c: [u8; 3]| Color32::from_rgb(c[0], c[1], c[2]);
    let mut p = *plain;
    if let Some(back) = own.back.map(rgb) {
        p.dark = light(back) < 0.3;
        let (near, far) = if p.dark { (Color32::BLACK, Color32::WHITE) } else { (Color32::WHITE, Color32::BLACK) };
        let ink = if p.dark { Color32::from_rgb(241, 243, 245) } else { Color32::from_rgb(20, 22, 26) };
        let step = |c: Color32, t: f32| c.lerp_to_gamma(far, t);
        // Een lichte achtergrond heeft panelen die nog lichter zijn, een donkere ook.
        let layers = |bg: Color32| if p.dark { [step(bg, 0.045), step(bg, 0.085)] } else { [bg.lerp_to_gamma(near, 0.8), bg.lerp_to_gamma(near, 0.4)] };
        p.bg = until(back, near, |c| layers(c).into_iter().chain([c]).all(|x| contrast(ink, x) >= 9.0));
        [p.panel, p.raised] = layers(p.bg);
        p.text = ink;
        (p.hover, p.pressed) = (step(p.raised, 0.05), step(p.raised, 0.11));
        (p.border, p.border_strong) = (step(p.panel, 0.08), step(p.panel, 0.22));
        let on_all = |c: Color32, min: f32| [p.bg, p.panel, p.raised].into_iter().all(|b| contrast(c, b) >= min);
        p.muted = until(p.panel.lerp_to_gamma(ink, 0.6), ink, |c| on_all(c, 4.6));
        p.faint = until(p.panel.lerp_to_gamma(ink, 0.4), ink, |c| on_all(c, 2.8));
        p.device = if p.dark { p.bg.lerp_to_gamma(Color32::BLACK, 0.35) } else { plain.device };
    }
    let accent = own.accent.map_or(plain.accent, rgb);
    p.accent = until(accent, if p.dark { Color32::WHITE } else { Color32::BLACK }, |c| [p.bg, p.panel, p.raised].into_iter().all(|b| contrast(c, b) >= 3.0));
    if p.accent != plain.accent || own.back.is_some() {
        p.accent_dim = p.panel.lerp_to_gamma(p.accent, if p.dark { 0.17 } else { 0.11 });
        // Zwart met een vleugje van de kleur; bij een middentint gewoon zwart of wit, wat het best leest.
        let ink = [p.accent.lerp_to_gamma(Color32::BLACK, 0.88), Color32::BLACK, Color32::WHITE];
        let best = if contrast(ink[1], p.accent) >= contrast(ink[2], p.accent) { ink[1] } else { ink[2] };
        p.on_accent = if best == ink[1] && contrast(ink[0], p.accent) >= 4.6 { ink[0] } else { best };
    }
    p
}

/// Je eigen kleuren per thema. `true` = er veranderde iets, dan moet het thema opnieuw gezet worden.
pub fn own_colors(all: &[ThemeColors]) -> bool {
    if *OWN.read().unwrap_or_else(|e| e.into_inner()) == *all {
        return false;
    }
    *OWN.write().unwrap_or_else(|e| e.into_inner()) = all.to_vec();
    true
}

/// De kleuren van het logo (accent, tegel) bij het thema van nu.
pub fn logo_colors() -> ([u8; 3], [u8; 3]) {
    let p = pal();
    let rgb = |c: Color32| [c.r(), c.g(), c.b()];
    (rgb(p.accent), rgb(if p.dark { p.panel } else { Color32::WHITE }))
}

pub fn is_dark() -> bool {
    pal().dark
}

/// De kleuren van een thema voor een voorbeeldje: venster, paneel, tekst, accent.
pub fn sample(mode: ThemeMode) -> [Color32; 4] {
    let p = palette(mode);
    [p.bg, p.panel, p.text, p.accent]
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
#[allow(non_snake_case)]
pub fn ON_ACCENT() -> Color32 {
    pal().on_accent
}
pub const GOOD: Color32 = Color32::from_rgb(16, 170, 116);
pub const WARN: Color32 = Color32::from_rgb(214, 140, 20);
pub const BAD: Color32 = Color32::from_rgb(222, 64, 64);
/// Opnemen.
pub const REC: Color32 = Color32::from_rgb(230, 40, 80);
/// Uit-pads en randknoppen van de Launchpad op het scherm.
pub const DEVICE_PAD: Color32 = Color32::from_rgb(48, 50, 56);
pub const DEVICE_SIDE: Color32 = Color32::from_rgb(40, 42, 47);
pub const DEVICE_TEXT: Color32 = Color32::from_rgb(160, 164, 172);

/// Ronding van de panelen op het venster, van kaarten daarin, en van knoppen en velden.
pub const PANEL_RADIUS: u8 = 16;
pub const CARD_RADIUS: u8 = 12;
pub const PILL: u8 = 8;
/// Ruimte tussen de panelen.
pub const GAP: f32 = 8.0;
/// Pictogrammen uit Segoe Fluent Icons (Windows 11; valt terug op lege ruimte als ze ontbreken).
pub mod icon {
    pub const PLAY: &str = "\u{E768}";
    pub const PAUSE: &str = "\u{E769}";
    pub const STOP: &str = "\u{E71A}";
    pub const PREV: &str = "\u{E892}";
    pub const BACK: &str = "\u{E72B}";
    pub const NEXT: &str = "\u{E893}";
    pub const RESTART: &str = "\u{E72C}";
    pub const SETTINGS: &str = "\u{E713}";
    pub const LIBRARY: &str = "\u{E8F1}";
    pub const STUDIO: &str = "\u{E771}";
    pub const GAME: &str = "\u{E7FC}";
    pub const MUSIC: &str = "\u{EC4F}";
    pub const ADD: &str = "\u{E710}";
    pub const DELETE: &str = "\u{E74D}";
    pub const FOLDER: &str = "\u{E8B7}";
    pub const SEARCH: &str = "\u{E721}";
    pub const LINK: &str = "\u{E71B}";
    pub const LAYERS: &str = "\u{E81E}";
    pub const CUT: &str = "\u{E8C6}";
    pub const VOLUME: &str = "\u{E767}";
    pub const BRIGHTNESS: &str = "\u{E706}";
    pub const MUTE: &str = "\u{E74F}";
    pub const LARGER: &str = "\u{E740}";
    pub const SMALLER: &str = "\u{E73F}";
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
    pub const RECORD: &str = "\u{E7C8}";
    pub const LOOP: &str = "\u{E8EE}";
    pub const DRUM: &str = "\u{E8D6}";
    pub const EXPORT: &str = "\u{EDE1}";
    pub const IMPORT: &str = "\u{E8B5}";
    pub const REDO: &str = "\u{E7A6}";
    pub const EDIT: &str = "\u{E70F}";
    pub const COPY: &str = "\u{E8C8}";
    pub const PASTE: &str = "\u{E77F}";
    pub const METRONOME: &str = "\u{E916}";
    pub const PALETTE: &str = "\u{E790}";
    pub const CHEVRON_DOWN: &str = "\u{E70D}";
    pub const CHEVRON_LEFT: &str = "\u{E76B}";
    pub const CHEVRON_RIGHT: &str = "\u{E76C}";
    pub const UP: &str = "\u{E74A}";
    pub const DOWN: &str = "\u{E74B}";
    pub const LIST: &str = "\u{E8FD}";
    pub const MORE: &str = "\u{E712}";
    pub const HISTORY: &str = "\u{E81C}";
    pub const INBOX: &str = "\u{E8A5}";
    pub const HOME: &str = "\u{E80F}";
    pub const STAGE: &str = "\u{E7F4}";
    pub const SAMPLES: &str = "\u{E9D9}";
}

/// Lettertypen: Segoe UI (+ semibold) en Segoe Fluent Icons uit Windows zelf.
fn install_fonts(ctx: &egui::Context) {
    ctx.set_fonts(fonts());
}

/// Ook voor video's die zonder venster gemaakt worden.
pub fn fonts() -> FontDefinitions {
    let mut fonts = FontDefinitions::default();
    let dir = std::path::Path::new("C:\\Windows\\Fonts");
    let load = |file: &str| std::fs::read(dir.join(file)).ok();
    let mut regular = Vec::new();
    // Windows 11 heeft de nieuwe Segoe UI Variable: één bestand met alle diktes. Anders de gewone.
    let variable = load("SegUIVar.ttf");
    let weight = |w: f32, size: f32| egui::FontTweak { coords: egui::epaint::text::VariationCoords::new([(b"wght", w), (b"opsz", size)]), ..Default::default() };
    if let Some(b) = variable.clone() {
        fonts.font_data.insert("segoe".into(), Arc::new(FontData::from_owned(b).tweak(weight(400.0, 10.5))));
        regular.push("segoe".to_string());
    } else if let Some(b) = load("segoeui.ttf") {
        fonts.font_data.insert("segoe".into(), Arc::new(FontData::from_owned(b)));
        regular.push("segoe".to_string());
    }
    let mut semibold = Vec::new();
    if let Some(b) = variable {
        fonts.font_data.insert("segoe-sb".into(), Arc::new(FontData::from_owned(b).tweak(weight(620.0, 14.0))));
        semibold.push("segoe-sb".to_string());
    } else if let Some(b) = load("seguisb.ttf") {
        fonts.font_data.insert("segoe-sb".into(), Arc::new(FontData::from_owned(b)));
        semibold.push("segoe-sb".to_string());
    }
    let mut icons = Vec::new();
    for f in ["SegoeIcons.ttf", "segmdl2.ttf"] {
        if let Some(b) = load(f) {
            // De pictogrammen staan zelf iets hoger dan de letters; zo staan ze precies in het midden.
            let tweak = egui::FontTweak { y_offset_factor: 0.09, ..Default::default() };
            fonts.font_data.insert(format!("icons-{f}"), Arc::new(FontData::from_owned(b).tweak(tweak)));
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
    fonts
}

pub fn semibold() -> FontFamily {
    FontFamily::Name("semibold".into())
}

/// Eenmalig: letters en afstanden. Daarna `set` voor de kleuren.
pub fn apply(ctx: &egui::Context, mode: ThemeMode) {
    install_fonts(ctx);
    ctx.all_styles_mut(|s| {
        s.spacing.item_spacing = Vec2::new(8.0, 6.0);
        s.spacing.button_padding = Vec2::new(14.0, 6.0);
        s.spacing.interact_size.y = 26.0;
        s.spacing.slider_rail_height = 3.0;
        s.spacing.menu_margin = Margin::same(6);
        s.spacing.combo_width = 160.0;
        s.spacing.scroll = egui::style::ScrollStyle::floating();
        s.text_styles.insert(egui::TextStyle::Body, FontId::proportional(13.0));
        s.text_styles.insert(egui::TextStyle::Button, FontId::proportional(13.0));
        s.text_styles.insert(egui::TextStyle::Heading, FontId::new(20.0, semibold()));
        s.text_styles.insert(egui::TextStyle::Small, FontId::proportional(11.0));
        s.text_styles.insert(egui::TextStyle::Monospace, FontId::monospace(13.0));
    });
    set(ctx, mode);
}

/// Is dit thema al in gebruik?
pub fn is_set(mode: ThemeMode) -> bool {
    CURRENT.load(Ordering::Relaxed) == index(mode)
}

/// Een ander thema (direct, zonder herstart).
pub fn set(ctx: &egui::Context, mode: ThemeMode) {
    CURRENT.store(index(mode), Ordering::Relaxed);
    *NOW.write().unwrap_or_else(|e| e.into_inner()) = palette(mode);
    let dark = is_dark();
    let mut v = if dark { egui::Visuals::dark() } else { egui::Visuals::light() };
    v.panel_fill = BG();
    v.window_fill = PANEL();
    // Pop-ups: haarlijn en een korte schaduw.
    v.window_stroke = Stroke::new(1.0, BORDER_STRONG());
    v.extreme_bg_color = RAISED();
    v.faint_bg_color = RAISED();
    v.override_text_color = None;
    // Ook het gevulde deel van een schuif.
    v.selection.bg_fill = ACCENT_DIM().lerp_to_gamma(ACCENT(), 0.45);
    v.selection.stroke = Stroke::new(1.0, TEXT());
    v.hyperlink_color = ACCENT();
    let shade = if dark { 110 } else { 24 };
    v.window_shadow = egui::epaint::Shadow { offset: [0, 6], blur: 18, spread: 0, color: Color32::from_black_alpha(shade) };
    v.popup_shadow = egui::epaint::Shadow { offset: [0, 4], blur: 12, spread: 0, color: Color32::from_black_alpha(shade) };
    let r = CornerRadius::same(PILL);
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
    v.handle_shape = egui::style::HandleShape::Rect { aspect_ratio: 0.42 };
    v.window_corner_radius = CornerRadius::same(CARD_RADIUS);
    v.menu_corner_radius = CornerRadius::same(CARD_RADIUS);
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

/// LED-kleur zo verzadigd en fel mogelijk (Podium): de sterkste kleur gaat richting vol, de
/// verhouding tussen rood, groen en blauw blijft, dus rood wordt niet roze en blauw niet grijs.
pub fn led_vivid(c: Rgb) -> Color32 {
    let max = f32::from(c.max_channel());
    if max <= 0.0 {
        return Color32::BLACK;
    }
    let level = 255.0 * (max / 255.0).powf(0.5);
    let f = |v: u8| -> u8 { (level * (f32::from(v) / max).powf(0.8)).round() as u8 };
    Color32::from_rgb(f(c.r), f(c.g), f(c.b))
}

// ---- Tekst ----

pub fn title(text: impl Into<String>) -> RichText {
    RichText::new(text).size(20.0).family(semibold()).color(TEXT())
}

pub fn strong(text: impl Into<String>) -> RichText {
    RichText::new(text).family(semibold()).color(TEXT())
}

pub fn dim(text: impl Into<String>) -> RichText {
    RichText::new(text).color(MUTED())
}

pub fn small_label(text: impl Into<String>) -> RichText {
    RichText::new(text).size(11.5).color(MUTED())
}

/// Kopje boven een groep instellingen: klein, rustig, in hoofdletters.
pub fn overline(text: &str) -> RichText {
    RichText::new(text.to_uppercase()).size(11.0).family(semibold()).color(FAINT())
}

pub fn icon_text(icon: &str, text: &str) -> String {
    if text.is_empty() { icon.to_string() } else { format!("{icon}   {text}") }
}

// ---- Bouwstenen ----

/// Los paneel op het venster (navigatie, browser, werkvlak, afspeelbalk).
pub fn panel_frame(margin: Margin) -> egui::Frame {
    egui::Frame::new().fill(PANEL()).corner_radius(CornerRadius::same(PANEL_RADIUS)).inner_margin(margin)
}

/// Het logo in de accentkleur van het thema: zes pads in de vorm van een afspeelteken.
pub fn paint_logo(p: &egui::Painter, r: Rect, tile: bool) {
    use crate::logo;
    let s = r.width();
    if tile {
        p.rect_filled(r, CornerRadius::same((s * logo::TILE_RADIUS) as u8), ACCENT_DIM());
    }
    for (x, y, light) in logo::PADS {
        let pad = Rect::from_center_size(r.min + Vec2::new(x, y) * s, Vec2::splat(logo::CELL * s));
        p.rect_filled(pad, CornerRadius::same((logo::RADIUS * s).round().max(1.0) as u8), ACCENT().gamma_multiply(light));
    }
}

/// Knop in de navigatie links: pictogram met de naam eronder.
pub fn rail_button(ui: &mut egui::Ui, icon: &str, text: &str, selected: bool, h: f32) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), h), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Tab, true, text));
    let on = ui.ctx().animate_bool_with_time(resp.id.with("on"), selected, 0.14);
    let p = ui.painter();
    if selected || on > 0.0 {
        p.rect_filled(rect, CornerRadius::same(CARD_RADIUS), ACCENT_DIM().gamma_multiply(on));
    }
    if resp.hovered() && !selected {
        p.rect_filled(rect, CornerRadius::same(CARD_RADIUS), RAISED());
    }
    let base = if resp.hovered() { TEXT() } else { MUTED() };
    let col = base.lerp_to_gamma(ACCENT(), on);
    p.text(rect.center() - Vec2::new(0.0, 9.0), egui::Align2::CENTER_CENTER, icon, FontId::proportional(18.0), col);
    let font = FontId::new(10.5, if selected { semibold() } else { FontFamily::Proportional });
    p.text(rect.center() + Vec2::new(0.0, 14.0), egui::Align2::CENTER_CENTER, text, font, if selected { TEXT() } else { base });
    resp
}

/// Kaart: iets lichter vlak met een haarlijn.
pub fn card<R>(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
    egui::Frame::new().fill(RAISED()).stroke(Stroke::new(1.0, BORDER())).corner_radius(CornerRadius::same(CARD_RADIUS)).inner_margin(Margin::same(12)).show(ui, add).inner
}

/// Dunne horizontale scheidingslijn over de volle breedte.
pub fn hairline(ui: &mut egui::Ui) {
    let (r, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 1.0), Sense::hover());
    ui.painter().rect_filled(r, 0.0, BORDER());
}

/// Tabs op een rij; de gekozen tab is een rustig vlak. Geeft de nieuwe index bij een klik.
pub fn tab_strip(ui: &mut egui::Ui, tabs: &[&str], selected: usize, size: f32) -> Option<usize> {
    const GAP: f32 = 2.0;
    let mut out = None;
    let h = (size * 2.4).max(32.0);
    let galleys: Vec<_> = tabs
        .iter()
        .enumerate()
        .map(|(i, t)| ui.painter().layout_no_wrap(t.to_string(), if i == selected { FontId::new(size, semibold()) } else { FontId::proportional(size) }, Color32::PLACEHOLDER))
        .collect();
    let total: f32 = galleys.iter().map(|g| g.size().x + 20.0 + GAP).sum();
    // Eén vlak voor de hele rij: zo staan de tabs op dezelfde hoogte als de rest van de balk.
    let (strip, _) = ui.allocate_exact_size(Vec2::new((total - GAP).max(0.0), h), Sense::hover());
    let mut x = strip.left();
    for (i, (t, galley)) in tabs.iter().zip(galleys).enumerate() {
        let sel = i == selected;
        let rect = Rect::from_min_size(egui::pos2(x, strip.top()), Vec2::new(galley.size().x + 20.0, h));
        x = rect.right() + GAP;
        let resp = ui.interact(rect, ui.scope_id().with(("tab", *t)), Sense::click());
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Tab, true, *t));
        let col = if sel {
            TEXT()
        } else if resp.hovered() {
            TEXT().gamma_multiply(0.85)
        } else {
            MUTED()
        };
        let p = ui.painter();
        if sel {
            p.rect_filled(rect, CornerRadius::same(PILL), HOVER());
        } else if resp.hovered() {
            p.rect_filled(rect, CornerRadius::same(PILL), RAISED());
        }
        p.galley(rect.center() - galley.size() / 2.0, galley, col);
        if resp.clicked() && !sel {
            out = Some(i);
        }
    }
    out
}

/// Kop van een browsergroep (klein, grijs) met optioneel een knop rechts.
pub fn browser_heading(ui: &mut egui::Ui, text: &str) {
    ui.add_space(6.0);
    ui.horizontal(|ui| {
        ui.add_space(8.0);
        ui.label(RichText::new(text).size(11.0).family(semibold()).color(FAINT()));
    });
    ui.add_space(2.0);
}

/// Kop van een browsergroep met een knop rechts; true = geklikt.
pub fn browser_heading_action(ui: &mut egui::Ui, text: &str, icon: &str, tooltip: &str) -> bool {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 28.0), Sense::hover());
    ui.painter().text(rect.left_center() + Vec2::new(8.0, 0.0), egui::Align2::LEFT_CENTER, text, FontId::new(11.0, semibold()), FAINT());
    icon_at(ui, Rect::from_center_size(rect.right_center() - Vec2::new(15.0, 0.0), Vec2::splat(24.0)), icon, 11.0, tooltip).clicked()
}

/// Is er iets van dit soort op deze rij losgelaten? Tekent ook het kader terwijl je erboven hangt.
pub fn dropped<T: std::any::Any + Send + Sync>(ui: &egui::Ui, r: &egui::Response) -> Option<Arc<T>> {
    if r.dnd_hover_payload::<T>().is_some() {
        ui.painter().rect_stroke(r.rect, CornerRadius::same(PILL), Stroke::new(1.5, ACCENT()), egui::StrokeKind::Inside);
    }
    r.dnd_release_payload::<T>()
}

/// Hoe het typen van een naam staat.
#[derive(PartialEq)]
pub enum Naming {
    Busy,
    Done,
    Cancel,
}

/// Naamveld op de plek van een rij. `fresh` = net geopend: dan staat de hele naam geselecteerd.
pub fn name_field(ui: &mut egui::Ui, icon: &str, text: &mut String, fresh: &mut bool) -> Naming {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 28.0), Sense::hover());
    name_field_at(ui, rect, icon, text, fresh)
}

pub fn name_field_at(ui: &mut egui::Ui, rect: Rect, icon: &str, text: &mut String, fresh: &mut bool) -> Naming {
    ui.painter().rect(rect, CornerRadius::same(PILL), RAISED(), Stroke::new(1.0, ACCENT()), egui::StrokeKind::Inside);
    let mut x = rect.left() + 10.0;
    if !icon.is_empty() {
        ui.painter().text(egui::pos2(x + 7.0, rect.center().y), egui::Align2::CENTER_CENTER, icon, FontId::proportional(13.0), ACCENT());
        x += 24.0;
    }
    let field = Rect::from_min_max(egui::pos2(x, rect.top()), egui::pos2(rect.right() - 8.0, rect.bottom()));
    let mut inner = ui.new_child(egui::UiBuilder::new().max_rect(field).id_salt("name_field"));
    let r = inner.put(field, egui::TextEdit::singleline(text).frame(egui::Frame::NONE).margin(Margin::ZERO).align(egui::Align2::LEFT_CENTER).background_color(Color32::TRANSPARENT));
    if std::mem::take(fresh) {
        r.request_focus();
        let mut st = egui::TextEdit::load_state(ui.ctx(), r.id).unwrap_or_default();
        st.cursor.set_char_range(Some(egui::text::CCursorRange::two(egui::text::CCursor::new(0), egui::text::CCursor::new(text.chars().count()))));
        st.store(ui.ctx(), r.id);
        return Naming::Busy;
    }
    if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
        Naming::Cancel
    } else if r.lost_focus() {
        Naming::Done
    } else {
        Naming::Busy
    }
}

/// Rij in een browserlijst: pictogram, naam en rechts een telling.
pub fn browser_row(ui: &mut egui::Ui, icon: &str, text: &str, count: Option<usize>, selected: bool) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 28.0), Sense::click());
    let p = ui.painter();
    if selected {
        p.rect_filled(rect, CornerRadius::same(PILL), PRESSED());
    } else if resp.hovered() {
        p.rect_filled(rect, CornerRadius::same(PILL), HOVER());
    }
    let col = if selected { TEXT() } else { TEXT().gamma_multiply(0.82) };
    let mut x = rect.left() + 10.0;
    if !icon.is_empty() {
        p.text(egui::pos2(x + 7.0, rect.center().y), egui::Align2::CENTER_CENTER, icon, FontId::proportional(13.0), if selected { ACCENT() } else { MUTED() });
        x += 24.0;
    }
    let right = count.map(|n| n.to_string());
    let max_w = rect.right() - x - if right.is_some() { 40.0 } else { 8.0 };
    let font = if selected { FontId::new(13.0, semibold()) } else { FontId::proportional(13.0) };
    let text = super::library::fit(ui, text, &font, max_w.max(20.0));
    let galley = p.layout_no_wrap(text, font, col);
    p.galley(egui::pos2(x, rect.center().y - galley.size().y / 2.0), galley, col);
    if let Some(n) = right {
        p.text(rect.right_center() - Vec2::new(10.0, 0.0), egui::Align2::RIGHT_CENTER, n, FontId::proportional(11.5), FAINT());
    }
    resp
}

/// Eigenschap-rij voor inspectors: label met vaste breedte links, bediening rechts ervan.
pub fn prop_row(ui: &mut egui::Ui, label: &str, add: impl FnOnce(&mut egui::Ui)) {
    ui.horizontal(|ui| {
        ui.set_min_height(28.0);
        let (r, _) = ui.allocate_exact_size(Vec2::new(96.0, 20.0), Sense::hover());
        ui.painter().text(r.left_center(), egui::Align2::LEFT_CENTER, label, FontId::proportional(12.5), MUTED());
        add(ui);
    });
}

/// Rustige tekst voor een leeg vlak (midden), met een kop en één regel uitleg.
pub fn empty_hint(ui: &mut egui::Ui, icon: &str, heading: &str, text: &str) {
    ui.vertical_centered(|ui| {
        ui.add_space((ui.available_height() * 0.3).max(24.0));
        ui.label(RichText::new(icon).size(26.0).color(FAINT()));
        ui.add_space(8.0);
        ui.label(RichText::new(heading).size(15.0).family(semibold()).color(TEXT()));
        ui.add_space(2.0);
        ui.label(RichText::new(text).size(12.5).color(MUTED()));
    });
}

/// Zoekveld met vergrootglas, volle breedte.
pub fn search_field(ui: &mut egui::Ui, text: &mut String, hint: &str) -> egui::Response {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), CONTROL_H), Sense::hover());
    ui.painter().rect_filled(rect, CornerRadius::same(PILL), RAISED());
    let clear = !text.is_empty();
    let field = Rect::from_min_max(rect.min + Vec2::new(30.0, 0.0), rect.max - Vec2::new(if clear { 30.0 } else { 10.0 }, 0.0));
    let mut inner = ui.new_child(egui::UiBuilder::new().max_rect(field).layout(egui::Layout::left_to_right(egui::Align::Center)).id_salt("search_field"));
    let mut resp = inner.add_sized(
        field.size(),
        egui::TextEdit::singleline(text).hint_text(hint).frame(egui::Frame::NONE).margin(Margin::ZERO).align(egui::Align2::LEFT_CENTER).background_color(Color32::TRANSPARENT),
    );
    let stroke = if resp.has_focus() { ACCENT() } else { BORDER() };
    let p = ui.painter();
    p.rect_stroke(rect, CornerRadius::same(PILL), Stroke::new(1.0, stroke), egui::StrokeKind::Inside);
    p.text(egui::pos2(rect.left() + 16.0, rect.center().y), egui::Align2::CENTER_CENTER, icon::SEARCH, FontId::proportional(12.5), MUTED());
    if clear {
        let r = Rect::from_center_size(egui::pos2(rect.right() - 16.0, rect.center().y), Vec2::splat(22.0));
        if icon_at(ui, r, icon::CLOSE, 10.0, t!("Wissen", "Clear")).clicked() {
            text.clear();
            resp.mark_changed();
        }
    }
    resp
}

/// Kop van een scherm: titel met het aantal ernaast, en rechts de bediening (van rechts naar links).
pub fn toolbar(ui: &mut egui::Ui, heading: &str, sub: &str, controls: impl FnOnce(&mut egui::Ui)) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 36.0), Sense::hover());
    let mut right = ui.new_child(egui::UiBuilder::new().max_rect(rect).layout(egui::Layout::right_to_left(egui::Align::Center)).id_salt("toolbar"));
    right.spacing_mut().item_spacing.x = 8.0;
    controls(&mut right);
    // De titel krijgt wat er overblijft.
    let max = right.min_rect().left() - rect.left() - 16.0;
    let font = FontId::new(20.0, semibold());
    let small = FontId::proportional(12.5);
    let sub_w = ui.painter().layout_no_wrap(sub.to_string(), small.clone(), MUTED()).size().x;
    let with_sub = !sub.is_empty() && max > sub_w + 90.0;
    let t = super::library::fit(ui, heading, &font, if with_sub { max - sub_w - 12.0 } else { max }.max(20.0));
    let g = ui.painter().layout_no_wrap(t, font, TEXT());
    let y = rect.center().y;
    let (gw, gh) = (g.size().x, g.size().y);
    ui.painter().galley(egui::pos2(rect.left(), y - gh / 2.0), g, TEXT());
    if with_sub {
        ui.painter().text(egui::pos2(rect.left() + gw + 12.0, y + 2.0), egui::Align2::LEFT_CENTER, sub, small, MUTED());
    }
}

/// Twee of drie gelijke tabs over de hele breedte van een kolom.
pub fn split_tabs(ui: &mut egui::Ui, tabs: &[&str], selected: usize) -> Option<usize> {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), CONTROL_H), Sense::hover());
    ui.painter().rect(rect, CornerRadius::same(PILL), RAISED(), Stroke::new(1.0, BORDER()), egui::StrokeKind::Inside);
    let w = (rect.width() - 4.0) / tabs.len().max(1) as f32;
    let mut out = None;
    for (k, t) in tabs.iter().enumerate() {
        let r = Rect::from_min_size(rect.min + Vec2::new(2.0 + w * k as f32, 2.0), Vec2::new(w, CONTROL_H - 4.0));
        let resp = ui.interact(r, ui.scope_id().with(("split", *t)), Sense::click());
        if k == selected {
            ui.painter().rect_filled(r, CornerRadius::same(PILL - 1), PRESSED());
        }
        let on = k == selected;
        let font = if on { FontId::new(13.0, semibold()) } else { FontId::proportional(13.0) };
        ui.painter().text(r.center(), egui::Align2::CENTER_CENTER, *t, font, if on || resp.hovered() { TEXT() } else { MUTED() });
        resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Tab, true, on, *t));
        if resp.clicked() && !on {
            out = Some(k);
        }
    }
    out
}

/// Knop met een vaste breedte, tekst in het midden.
pub fn wide_button(ui: &mut egui::Ui, icon: &str, text: &str, w: f32) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, CONTROL_H), Sense::click());
    ui.painter().rect(rect, CornerRadius::same(PILL), if resp.hovered() { HOVER() } else { RAISED() }, Stroke::new(1.0, BORDER()), egui::StrokeKind::Inside);
    let ig = ui.painter().layout_no_wrap(icon.to_string(), FontId::proportional(13.0), MUTED());
    let tg = ui.painter().layout_no_wrap(text.to_string(), FontId::proportional(13.0), TEXT());
    let (iw, total) = (ig.size().x, ig.size().x + 8.0 + tg.size().x);
    let x = rect.center().x - total / 2.0;
    let y = rect.center().y;
    ui.painter().galley(egui::pos2(x, y - ig.size().y / 2.0), ig, MUTED());
    ui.painter().galley(egui::pos2(x + iw + 8.0, y - tg.size().y / 2.0), tg, TEXT());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, text));
    resp
}

/// Keuzelijst in dezelfde stijl en hoogte als het zoekveld.
pub fn dropdown(ui: &mut egui::Ui, id: &str, text: &str, width: f32, add: impl FnOnce(&mut egui::Ui)) {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(width, CONTROL_H), Sense::click());
    let p = ui.painter();
    p.rect(rect, CornerRadius::same(PILL), if resp.hovered() { HOVER() } else { RAISED() }, Stroke::new(1.0, BORDER()), egui::StrokeKind::Inside);
    p.text(egui::pos2(rect.left() + 12.0, rect.center().y), egui::Align2::LEFT_CENTER, text, FontId::proportional(13.0), TEXT());
    p.text(egui::pos2(rect.right() - 14.0, rect.center().y), egui::Align2::CENTER_CENTER, icon::CHEVRON_DOWN, FontId::proportional(9.0), MUTED());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::ComboBox, true, text));
    egui::Popup::menu(&resp).id(egui::Id::unique(("dropdown", id))).show(|ui| {
        ui.set_min_width(width - 12.0);
        add(ui);
    });
}

/// Het pijltje van een keuzelijst van egui, gelijk aan dat van [`dropdown`].
pub fn caret(ui: &egui::Ui, rect: Rect, _: &egui::style::WidgetVisuals, _open: bool) {
    ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, icon::CHEVRON_DOWN, FontId::proportional(9.0), MUTED());
}

/// Raster of lijst: twee knoppen in één vlak.
pub fn view_switch(ui: &mut egui::Ui, grid: &mut bool) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(68.0, CONTROL_H), Sense::hover());
    ui.painter().rect(rect, CornerRadius::same(PILL), RAISED(), Stroke::new(1.0, BORDER()), egui::StrokeKind::Inside);
    for (k, (ic, tip, on)) in [(icon::GRID, t!("Als raster", "As a grid"), true), (icon::LIST, t!("Als lijst", "As a list"), false)].into_iter().enumerate() {
        let r = Rect::from_min_size(rect.min + Vec2::new(2.0 + 32.0 * k as f32, 2.0), Vec2::new(32.0, CONTROL_H - 4.0));
        let resp = ui.interact(r, ui.scope_id().with(("view", k)), Sense::click());
        let sel = *grid == on;
        if sel {
            ui.painter().rect_filled(r, CornerRadius::same(PILL - 1), PRESSED());
        }
        let col = if sel || resp.hovered() { TEXT() } else { MUTED() };
        ui.painter().text(r.center(), egui::Align2::CENTER_CENTER, ic, FontId::proportional(13.0), col);
        if resp.on_hover_text(tip).clicked() {
            *grid = on;
        }
    }
}

/// Hoogte van zoekvelden, knoppen en keuzelijsten in een kop, zodat ze op één lijn staan.
pub const CONTROL_H: f32 = 32.0;

/// Pictogramknop op een vaste plek (voor eigen getekende balken en kaarten).
pub fn icon_at(ui: &mut egui::Ui, rect: Rect, icon: &str, size: f32, tooltip: &str) -> egui::Response {
    let resp = ui.interact(rect, ui.scope_id().with(("icon_at", rect.min.x as i32, rect.min.y as i32, icon)), Sense::click());
    if resp.hovered() {
        ui.painter().rect_filled(rect, CornerRadius::same(PILL), HOVER());
    }
    ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, icon, FontId::proportional(size), if resp.hovered() { TEXT() } else { MUTED() });
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, tooltip));
    if tooltip.is_empty() { resp } else { resp.on_hover_text(tooltip) }
}

/// Driehoek of pauzeteken, getekend: staat altijd precies in het midden.
pub fn paint_play(p: &egui::Painter, c: egui::Pos2, r: f32, pause: bool, color: Color32) {
    if pause {
        for x in [-0.48, 0.48] {
            p.rect_filled(Rect::from_center_size(c + Vec2::new(x * r, 0.0), Vec2::new(r * 0.5, r * 1.7)), CornerRadius::same(1), color);
        }
    } else {
        // Zwaartepunt in het midden: de driehoek oogt dan niet te ver naar links.
        let pts = vec![c + Vec2::new(-0.58 * r, -0.95 * r), c + Vec2::new(1.0 * r, 0.0), c + Vec2::new(-0.58 * r, 0.95 * r)];
        p.add(egui::Shape::convex_polygon(pts, color, Stroke::NONE));
    }
}

/// Hartje voor favorieten.
pub fn heart_button(ui: &mut egui::Ui, on: bool) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(28.0), Sense::click());
    let col = if on {
        ACCENT()
    } else if resp.hovered() {
        TEXT()
    } else {
        FAINT()
    };
    ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, if on { icon::HEART_FILL } else { icon::HEART }, FontId::proportional(14.5), col);
    resp.on_hover_text(if on { t!("Uit favorieten", "Remove from favourites") } else { t!("Aan favorieten toevoegen", "Add to favourites") })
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
    // Vlak, met een haarlijn eronder: zoals de secties in een DAW-inspector.
    egui::Frame::new().inner_margin(Margin::symmetric(2, 0)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        let open = state.is_open();
        let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 32.0), Sense::click());
        ui.painter().line_segment([rect.left_bottom(), rect.right_bottom()], Stroke::new(1.0, BORDER()));
        if resp.clicked() {
            state.toggle(ui);
            if let Ok(mut m) = FOLDS.lock() {
                m.insert(key.clone(), !was_open);
                FOLDS_DIRTY.store(true, std::sync::atomic::Ordering::Relaxed);
            }
        }
        let p = ui.painter();
        let col = if resp.hovered() { TEXT() } else { MUTED() };
        p.text(rect.left_center() + Vec2::new(6.0, 0.0), egui::Align2::CENTER_CENTER, if open { icon::CHEVRON_DOWN } else { icon::CHEVRON_RIGHT }, FontId::proportional(9.0), col);
        p.text(rect.left_center() + Vec2::new(20.0, 0.0), egui::Align2::LEFT_CENTER, heading, FontId::new(12.5, semibold()), TEXT());
        if !summary.is_empty() {
            let max_w = rect.width() * 0.5;
            let galley = p.layout(summary.to_string(), FontId::proportional(11.5), FAINT(), max_w);
            let pos = egui::pos2(rect.right() - galley.size().x, rect.center().y - galley.size().y / 2.0);
            p.galley(pos, galley, FAINT());
        }
        state.show_body_unindented(ui, |ui| {
            ui.add_space(8.0);
            out = Some(add(ui));
            ui.add_space(10.0);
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
    let resp = egui::Frame::new()
        .fill(RAISED())
        .stroke(Stroke::new(1.0, BORDER()))
        .corner_radius(CornerRadius::same(PILL))
        .inner_margin(Margin::symmetric(6, 0))
        .show(ui, |ui| ui.add_sized(Vec2::new(60.0, 24.0), dv))
        .inner;
    resp.on_hover_text(t!("Klik om zelf een waarde te typen, of sleep", "Click to type a value, or drag")).changed()
}

/// Een rij met een label links en de bediening rechts (rustige opties-lijst).
pub fn row(ui: &mut egui::Ui, label: &str, add: impl FnOnce(&mut egui::Ui)) {
    ui.horizontal(|ui| {
        ui.set_min_height(28.0);
        ui.label(RichText::new(label).size(12.5).color(MUTED()));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), add);
    });
}

/// Kaart met een kopje.
pub fn section<R>(ui: &mut egui::Ui, heading: &str, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
    card(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.label(strong(heading).size(13.0));
        ui.add_space(4.0);
        add(ui)
    })
}

/// Hoofdknop in de accentkleur. Eén per scherm.
pub fn primary_button(ui: &mut egui::Ui, icon: &str, text: &str) -> egui::Response {
    let b = egui::Button::new(RichText::new(icon_text(icon, text)).color(ON_ACCENT()).family(semibold()))
        .fill(if ui.is_enabled() { ACCENT() } else { HOVER() })
        .stroke(Stroke::NONE)
        .corner_radius(CornerRadius::same(PILL))
        .min_size(Vec2::new(0.0, 32.0));
    ui.add(b)
}

/// Hoofdknop in de kop van een scherm: even hoog als het zoekveld.
pub fn header_button(ui: &mut egui::Ui, icon: &str, text: &str) -> egui::Response {
    ui.scope(|ui| {
        ui.spacing_mut().button_padding = Vec2::new(14.0, 7.0);
        primary_button(ui, icon, text)
    })
    .inner
}

/// Typt iemand nu (of nog net) in een veld? De Enter die een naam bevestigt, mag daarna niet ook nog
/// een liedje starten.
pub fn typing(ctx: &egui::Context) -> bool {
    let id = egui::Id::unique("padplay_typing");
    let pass = ctx.cumulative_pass_nr();
    if ctx.memory(|m| m.focused().is_some()) {
        ctx.data_mut(|d| d.insert_temp(id, pass));
        return true;
    }
    ctx.data(|d| d.get_temp::<u64>(id)).is_some_and(|last| pass <= last + 1)
}

/// Venstertje midden in beeld, met overal evenveel ruimte langs de rand.
pub fn modal(ctx: &egui::Context, id: &str) -> egui::Modal {
    egui::Modal::new(egui::Id::unique(id)).frame(egui::Frame::popup(&ctx.global_style()).inner_margin(Margin::same(18)))
}

/// Schuifregelaars zo breed als in deze kolom past, naast een label en de waarde.
pub fn fit_sliders(ui: &mut egui::Ui) {
    ui.spacing_mut().slider_width = (ui.available_width() - 150.0).clamp(36.0, 120.0);
}

/// Gewone knop met pictogram.
pub fn button(ui: &mut egui::Ui, icon: &str, text: &str) -> egui::Response {
    ui.add(egui::Button::new(icon_text(icon, text)).fill(RAISED()).stroke(Stroke::new(1.0, BORDER())).corner_radius(CornerRadius::same(PILL)).min_size(Vec2::new(0.0, 32.0)))
}

/// Keuze die aan of uit staat (filters, opties): rustig, alleen de actieve krijgt het accent.
pub fn pill(ui: &mut egui::Ui, text: &str, on: bool) -> egui::Response {
    let txt = if on { RichText::new(text).color(ACCENT()).family(semibold()) } else { RichText::new(text).color(TEXT().gamma_multiply(0.85)) };
    ui.add(
        egui::Button::new(txt)
            .fill(if on { ACCENT_DIM() } else { RAISED() })
            .stroke(Stroke::new(1.0, if on { ACCENT().gamma_multiply(0.35) } else { BORDER() }))
            .corner_radius(CornerRadius::same(PILL))
            .min_size(Vec2::new(0.0, 30.0)),
    )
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
    icon_button_sized(ui, icon, tooltip, 28.0, false)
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
    p.rect_filled(rect, CornerRadius::same(PILL), fill);
    let col = if !ui.is_enabled() {
        FAINT()
    } else if active {
        ACCENT()
    } else if resp.hovered() {
        TEXT()
    } else {
        MUTED()
    };
    p.text(rect.center(), egui::Align2::CENTER_CENTER, icon, FontId::proportional((size * 0.5).min(15.0)), col);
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
    let size = Vec2::new(32.0, 18.0);
    let (rect, mut resp) = ui.allocate_exact_size(size, Sense::click());
    if resp.clicked() {
        *on = !*on;
        resp.mark_changed();
    }
    let t = ui.ctx().animate_bool_responsive(resp.id, *on);
    let fill = PRESSED().lerp_to_gamma(ACCENT(), t);
    let p = ui.painter();
    p.rect_filled(rect, CornerRadius::same(9), fill);
    let x = egui::lerp(rect.left() + 9.0..=rect.right() - 9.0, t);
    p.circle_filled(egui::pos2(x, rect.center().y), 6.5, Color32::WHITE.gamma_multiply(0.6 + 0.4 * t));
    resp
}

/// Klein (i)-pictogram met uitleg bij aanwijzen, in plaats van lange zinnen.
pub fn info(ui: &mut egui::Ui, text: &str) {
    ui.label(RichText::new(icon::INFO).size(13.0).color(FAINT())).on_hover_text(text);
}

/// Past `width` niet meer op deze regel, ga dan naar de volgende (alleen in een rij die afbreekt).
pub fn room_for(ui: &mut egui::Ui, width: f32) {
    if ui.layout().main_wrap() && ui.available_size_before_wrap().x < width && ui.cursor().left() > ui.max_rect().left() + 1.0 {
        ui.end_row();
    }
}

/// Gesegmenteerde keuze als pillen in een rond vlak. Geeft de gekozen index terug als die verandert.
pub fn segmented(ui: &mut egui::Ui, options: &[&str], selected: usize, tooltips: &[&str]) -> Option<usize> {
    let mut out = None;
    // In een smalle kolom schuiven de keuzes dichter op elkaar, zodat er geen buiten beeld valt.
    let n = options.len().max(1) as f32;
    let font = FontId::new(egui::TextStyle::Button.resolve(ui.style()).size, semibold());
    let text: f32 = options.iter().map(|o| ui.painter().layout_no_wrap(o.to_string(), font.clone(), TEXT()).size().x).sum();
    room_for(ui, text + 2.0 * n * ui.spacing().button_padding.x.max(10.0) + 2.0 * (n - 1.0) + 8.0);
    let pad = ((ui.available_width() - 6.0 - 2.0 * (n - 1.0) - text) / (2.0 * n)).clamp(3.0, ui.spacing().button_padding.x.max(10.0));
    egui::Frame::new().fill(RAISED()).stroke(Stroke::new(1.0, BORDER())).corner_radius(CornerRadius::same(PILL + 1)).inner_margin(Margin::same(2)).show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            ui.spacing_mut().button_padding.x = pad;
            // In een rij van rechts naar links omgekeerd tekenen, zodat de volgorde klopt.
            let rtl = ui.layout().prefer_right_to_left();
            let order: Vec<usize> = if rtl { (0..options.len()).rev().collect() } else { (0..options.len()).collect() };
            for i in order {
                let o = &options[i];
                let sel = i == selected;
                let txt = if sel { RichText::new(*o).color(TEXT()).family(semibold()) } else { RichText::new(*o).color(MUTED()) };
                let b = egui::Button::new(txt).fill(if sel { PANEL() } else { Color32::TRANSPARENT }).stroke(Stroke::NONE).corner_radius(CornerRadius::same(PILL)).min_size(Vec2::new(0.0, 32.0));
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
        let (r, _) = ui.allocate_exact_size(Vec2::splat(56.0), Sense::hover());
        ui.painter().rect_filled(r, CornerRadius::same(CARD_RADIUS + 4), RAISED());
        ui.painter().text(r.center(), egui::Align2::CENTER_CENTER, icon, FontId::proportional(24.0), MUTED());
        ui.add_space(12.0);
        ui.label(strong(heading).size(16.0));
        ui.add_space(2.0);
        ui.label(dim(text));
    });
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

pub fn paint_cover(p: &egui::Painter, r: egui::Rect, tex: Option<&egui::TextureHandle>, tint: Color32) {
    let radius = CornerRadius::same((r.width() * 0.04).clamp(3.0, 6.0) as u8);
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

#[cfg(test)]
mod tests {
    use super::*;

    fn readable(p: &Palette, what: &str) {
        for back in [p.bg, p.panel, p.raised] {
            assert!(contrast(p.text, back) >= 7.0, "{what}: tekst");
            assert!(contrast(p.muted, back) >= 4.5, "{what}: rustige tekst {}", contrast(p.muted, back));
            assert!(contrast(p.faint, back) >= 2.7, "{what}: kopjes {}", contrast(p.faint, back));
            assert!(contrast(p.accent, back) >= 3.0, "{what}: accent {}", contrast(p.accent, back));
        }
        assert!(contrast(p.on_accent, p.accent) >= 4.5, "{what}: tekst op accent {}", contrast(p.on_accent, p.accent));
    }

    #[test]
    fn every_theme_is_easy_to_read() {
        for m in ThemeMode::ALL {
            readable(PALETTES[index(m)], &format!("{m:?}"));
        }
    }

    #[test]
    fn any_colour_you_choose_stays_easy_to_read() {
        let steps = [0u8, 64, 128, 192, 255];
        let all = || steps.into_iter().flat_map(move |r| steps.into_iter().flat_map(move |g| steps.into_iter().map(move |b| [r, g, b])));
        for m in [ThemeMode::Night, ThemeMode::Daylight] {
            for c in all() {
                let own = |accent, back| tinted(PALETTES[index(m)], &ThemeColors { theme: m, accent, back });
                readable(&own(Some(c), None), &format!("{m:?} accent {c:?}"));
                readable(&own(None, Some(c)), &format!("{m:?} achtergrond {c:?}"));
                readable(&own(Some([255 - c[0], c[1], c[2]]), Some(c)), &format!("{m:?} allebei {c:?}"));
            }
        }
        let p = tinted(&NIGHT, &ThemeColors { theme: ThemeMode::Night, accent: Some([255, 120, 200]), back: None });
        assert_eq!((p.accent, p.bg), (Color32::from_rgb(255, 120, 200), NIGHT.bg), "een goede kleur blijft precies zoals je hem koos");
    }

    #[test]
    fn old_theme_names_still_work() {
        assert_eq!(serde_json::from_str::<ThemeMode>("\"Dark\"").unwrap(), ThemeMode::Night);
        assert_eq!(serde_json::from_str::<ThemeMode>("\"Light\"").unwrap(), ThemeMode::Daylight);
    }
}
