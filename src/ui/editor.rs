//! Studio: een geladen liedje helemaal zelf inrichten.
//! - Licht: per pad de kleur en de lichtanimatie kiezen (vorm, kleuren, richting, snelheid…),
//!   met meer dan honderd presets, lagen en een live voorbeeld op scherm én Launchpad.
//! - Indeling: knippunten, welk stukje op welke pad, kleuren per deel en tempo.

use super::App;
use super::fx_search::{self, FxSources};
use super::pad_view::{self, PadOptions, PadState};
use super::theme::{self, icon};
use crate::analysis::{self, TempoEdit};
use crate::device::{Frame, Pad, Rgb};
use crate::lights::edge;
use crate::lights::fx::{Direction, Instance, LightFx, Palette, Shape, ShapeGroup};
use crate::lights::presets::{self, Category, UserPreset};
use crate::lights::{self, LayerOrder, LightEngine};
use crate::song::kit::Shown;
use crate::song::{Difficulty, SongMap, map};
use crate::util::{Rng, fmt_time};
use eframe::egui::{self, Align2, Color32, CornerRadius, CursorIcon, FontId, Pos2, Rect, RichText, Sense, Stroke, Vec2};

/// Gekopieerde stijl van een pad (kleur + lichtlagen), als tekst op het klembord.
#[derive(Clone, serde::Serialize, serde::Deserialize)]
struct StyleClip {
    padplay_style: u32,
    color: Rgb,
    lights: Vec<LightFx>,
    #[serde(default)]
    order: LayerOrder,
    /// Hoe de padkleur brandt (gaat mee met kopiëren en plakken).
    #[serde(default)]
    glow: crate::song::map::PadGlow,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum StudioTab {
    #[default]
    Light,
    Arrange,
    Record,
    Drums,
}

impl StudioTab {
    pub fn name(self) -> &'static str {
        match self {
            StudioTab::Light => "Licht",
            StudioTab::Arrange => "Indeling",
            StudioTab::Record => "Opnemen",
            StudioTab::Drums => "Drums",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
enum PresetFilter {
    #[default]
    All,
    /// Lichtclips uit de geïmporteerde projecten (als tekeningen op hun eigen plek).
    Projects,
    /// Randlicht: looks en getekende animaties voor de knoppen boven, rechts en het logo.
    Edge,
    Cat(Category),
}

impl PresetFilter {
    fn name(self) -> &'static str {
        match self {
            PresetFilter::All => "Alle soorten",
            PresetFilter::Projects => "Uit projecten",
            PresetFilter::Edge => "Randlicht",
            PresetFilter::Cat(c) => c.name(),
        }
    }
}

/// Projectlichten, gelezen in een achtergrondtaak (None = nog bezig).
type ProjectLights = std::sync::Arc<std::sync::Mutex<Option<Vec<crate::project::light_presets::ProjectLight>>>>;

fn project_light_names(cache: &mut Option<ProjectLights>) -> Option<Vec<(String, u32)>> {
    // Projecten bijgekomen of weg sinds het inlezen: opnieuw inlezen.
    static READ_AT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(u64::MAX);
    let generation = crate::project::store::generation();
    if READ_AT.swap(generation, std::sync::atomic::Ordering::Relaxed) != generation {
        *cache = None;
    }
    let shared = cache.get_or_insert_with(|| {
        let slot: ProjectLights = Default::default();
        let worker = slot.clone();
        std::thread::spawn(move || {
            let list = crate::project::light_presets::collect_library();
            if let Ok(mut g) = worker.lock() {
                *g = Some(list);
            }
        });
        slot
    });
    shared.lock().ok()?.as_ref().map(|list| list.iter().filter(|l| l.listed).map(|l| (l.drawing.name.clone(), l.drawing.id)).collect())
}

/// Alleen het randlicht van de projectlichten: (naam, tekening). `None` = nog bezig met lezen.
fn project_edge_names(cache: &mut Option<ProjectLights>) -> Option<Vec<(String, u32)>> {
    project_light_names(cache)?;
    let shared = cache.as_ref()?;
    shared.lock().ok()?.as_ref().map(|list| list.iter().filter_map(|l| l.edge.as_ref().map(|e| (e.name.clone(), e.id))).collect())
}

/// Projectlichten voor het zoekmenu: hele clips en apart hun randlicht.
fn project_light_lists(cache: &mut Option<ProjectLights>) -> Option<fx_search::ProjectLists> {
    let lights = project_light_names(cache)?;
    Some((lights, project_edge_names(cache).unwrap_or_default()))
}

/// Welk stukje een druk op groep `g` in de Studio speelt, zoals bij Meespelen: het volgende
/// stukje van het liedje als dat op deze pad staat, nog eens het vorige als je dezelfde pad
/// opnieuw drukt, en anders het eerste stukje van de pad.
fn studio_pick(map: &crate::song::map::SongMap, g: usize, cursor: Option<(usize, usize)>) -> Option<usize> {
    if let Some((prev, next)) = cursor {
        if map.slices.get(next).is_some_and(|s| s.group == g) {
            return Some(next);
        }
        if map.slices.get(prev).is_some_and(|s| s.group == g) {
            return Some(prev);
        }
    }
    map.representative_slice(g)
}

/// Bewerk je druk `current` van pad `g`, dan is nog eens drukken de volgende druk (na de laatste
/// weer de eerste). None = `current` hoort bij een andere pad.
fn next_press(map: &SongMap, g: usize, current: usize) -> Option<usize> {
    let presses = map.presses_of(g);
    let k = presses.iter().position(|&i| i == current)?;
    Some(presses[(k + 1) % presses.len()])
}

/// Wat er bij "Licht per druk" gekozen is.
enum PressAct {
    /// Deze druk bewerken (None = elke druk).
    Pick(Option<usize>),
    /// Deze druk weer het gewone licht van de pad geven.
    Reset(usize),
}

/// Keuze welke druk van pad `g` je bewerkt: "Elke druk" of druk 1, 2, 3, … Een druk met een eigen
/// licht heeft een streepje in zijn kleuren. `false` = de pad speelt maar één stukje.
fn press_picker(ui: &mut egui::Ui, m: &SongMap, g: usize, current: Option<usize>, act: &mut Option<PressAct>) -> bool {
    let presses = m.presses_of(g);
    if presses.len() < 2 {
        return false;
    }
    let own = presses.iter().filter(|&&i| m.has_press_light(i, g)).count();
    ui.horizontal(|ui| {
        ui.label(theme::strong("Licht per druk"));
        theme::info(
            ui,
            "Druk je vaker op deze pad, dan speelt elke druk een volgend stukje.\n'Elke druk' = het gewone licht van de pad.\nKies een nummer om alleen die druk een ander licht te geven. Druk je daarna op de pad, dan ga je naar de volgende druk.\nCtrl+C / Ctrl+V werkt ook van druk naar druk.",
        );
        if own > 0 {
            ui.label(theme::small_label(format!("{own} eigen")));
        }
    });
    ui.add_space(4.0);
    egui::ScrollArea::vertical().id_salt("press_picker").max_height(104.0).auto_shrink([false, true]).show(ui, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(4.0, 4.0);
            if theme::pill(ui, "Elke druk", current.is_none()).on_hover_text("Het gewone licht van de pad, voor elke druk zonder eigen licht").clicked() {
                *act = Some(PressAct::Pick(None));
            }
            for (k, &i) in presses.iter().enumerate() {
                let sel = current == Some(i);
                let special = m.has_press_light(i, g);
                let (r, resp) = ui.allocate_exact_size(Vec2::new(30.0, 26.0), Sense::click());
                resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, sel, format!("Druk {}", k + 1)));
                let fill = if resp.hovered() { theme::HOVER() } else { theme::RAISED() };
                let p = ui.painter();
                p.rect_filled(r, CornerRadius::same(5), fill);
                p.rect_stroke(r, CornerRadius::same(5), Stroke::new(if sel { 1.5 } else { 1.0 }, if sel { theme::ACCENT() } else { theme::BORDER() }), egui::StrokeKind::Inside);
                let up = if special { 2.5 } else { 0.0 };
                p.text(r.center() - Vec2::new(0.0, up), Align2::CENTER_CENTER, (k + 1).to_string(), FontId::proportional(12.0), if sel || special { theme::TEXT() } else { theme::MUTED() });
                if special {
                    let colors = layers_colors(m.press_lights(i, g).0);
                    let strip = Rect::from_min_max(Pos2::new(r.left() + 6.0, r.bottom() - 6.0), Pos2::new(r.right() - 6.0, r.bottom() - 3.0));
                    if colors.is_empty() {
                        p.rect_stroke(strip, CornerRadius::ZERO, Stroke::new(1.0, theme::FAINT()), egui::StrokeKind::Inside);
                    } else {
                        let w = strip.width() / colors.len() as f32;
                        for (n, c) in colors.iter().enumerate() {
                            p.rect_filled(Rect::from_min_size(strip.min + Vec2::new(n as f32 * w, 0.0), Vec2::new(w, strip.height())), CornerRadius::ZERO, theme::led(*c));
                        }
                    }
                }
                let tip =
                    format!("Druk {} · {} in het liedje\n{}", k + 1, fmt_time(m.slices[i].start), if special { "Heeft een eigen licht" } else { "Zelfde licht als de pad · klik om te veranderen" });
                if resp.on_hover_text(tip).clicked() {
                    *act = Some(PressAct::Pick(Some(i)));
                }
            }
        });
    });
    if let Some((k, i)) = current.and_then(|i| Some((presses.iter().position(|&x| x == i)?, i))) {
        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(format!("Je bewerkt alleen druk {}", k + 1)).size(12.0).color(theme::ACCENT()));
            if m.has_press_light(i, g) && ui.small_button(theme::icon_text(icon::UNDO, "Zelfde als de pad")).on_hover_text("Het eigen licht van deze druk weghalen").clicked() {
                *act = Some(PressAct::Reset(i));
            }
        });
    }
    true
}

pub struct EditorState {
    pub sub: StudioTab,
    pub page: u8,
    pad_state: PadState,
    // ---- Licht ----
    pub(super) sel_pads: Vec<Pad>,
    /// De druk (het stukje) van de gekozen pad waarvan je het licht bewerkt; None = elke druk.
    pub(super) press: Option<usize>,
    /// Gekozen randknoppen (bovenrij, logo, rechterkolom) voor het randlicht.
    pub(super) sel_edges: Vec<Pad>,
    /// Wanneer elke randknop in de Studio het laatst is aangeklikt (voorbeeld van "Bij indrukken").
    pub(super) edge_presses: [f64; crate::lights::edge::EDGE_COUNT],
    /// Wanneer elke pad in de Studio het laatst is aangeklikt (randlicht dat op een druk start).
    pub(super) pad_presses: [f64; 64],
    /// Waar je in de Studio bent in het liedje: (vorige stukje, volgende stukje). Een druk volgt de
    /// volgorde zoals Meespelen: is het volgende stukje van deze pad, dan speelt dat.
    studio_cursor: Option<(usize, usize)>,
    pub(super) layer: usize,
    /// Gekozen lagen in de lagenlijst (Ctrl/Shift+klik); bevat altijd `layer`.
    layer_sel: Vec<usize>,
    filter: PresetFilter,
    /// Volgorde van de presets na "Andere volgorde" (leeg = de gewone), en of de lijst weer bovenaan begint.
    shuffled: Vec<u16>,
    presets_to_top: bool,
    /// Eigen licht dat nu een andere naam krijgt: welk, de tekst en of het veld net open is.
    light_naming: Option<(LightRef, String, bool)>,
    preset_search: String,
    project_lights: Option<ProjectLights>,
    /// Eigen klok voor de presetvoorbeelden (loopt met de voorbeeldsnelheid): (klok, vorige tijd).
    preview_clock: (f64, f64),
    pub fx_engine: LightEngine,
    new_preset_name: String,
    rng: Rng,
    // ---- Indeling ----
    pub selected_slice: Option<usize>,
    pub selected_group: Option<usize>,
    /// Pixels per seconde (0 = automatisch).
    pub zoom: f32,
    /// Tijd (s) aan de linkerkant van de tijdlijn.
    pub scroll: f64,
    drag_cut: Option<usize>,
    /// Klik op een pad koppelt het gekozen stukje aan die pad.
    pub link_mode: bool,
    /// Indeling: klik op pads zet ze bij het gekozen stukje (samen gedrukt).
    pub chord_add: bool,
    arrange_pad_state: PadState,
    context_t: f64,
    /// (begin, eind, starttijd) van het voorbeeld dat nu speelt.
    pub(super) audio_preview: Option<(f64, f64, f64)>,
    // ---- Ongedaan maken ----
    pub history: History,
    // ---- Opnemen ----
    pub rec: Option<crate::game::record::Recording>,
    /// Deel waar de opname begint (None = begin van het liedje).
    pub rec_section: Option<usize>,
    pub rec_last_beat: Option<i64>,
    /// Pagina waarop opgenomen wordt.
    pub rec_page: u8,
    /// Opnemen vanaf een lege Launchpad: wordt een nieuwe versie.
    pub rec_blank: bool,
    /// Afgeronde opname die nog nagekeken wordt (nog niet in de indeling).
    pub take: Option<super::take::TakeReview>,
    pub(super) draft_checked: bool,
    pub(super) saved_take: Option<crate::game::record::Draft>,
    pub(super) rec_cursor: Option<f64>,
    // ---- Kopiëren / slepen ----
    /// Gekopieerde stijl: padkleur + lichtlagen.
    clip: Option<StyleClip>,
    /// Gekopieerde kleuren (zonder effect), om op andere pads of lagen te zetten.
    pub colors_clip: Vec<Rgb>,
    /// Pad onder de muis (vorig beeldje), voor het markeren bij slepen.
    grid_hover: Option<Pad>,
    /// Pad waarop het laatst met rechts geklikt is (snelmenu).
    menu_pad: Option<Pad>,
    // ---- Drums ----
    pub kit_sel: Option<usize>,
    pub drums: super::drums::DrumsState,
    /// Drumslagen die je tijdens het gewone opnemen speelt.
    pub rec_drums: Vec<crate::game::drumrun::Hit>,
    /// Tot waar (songtijd) de drums van de cover tijdens het opnemen al klaarstaan.
    pub kit_ahead: f64,
    /// Na het splitsen krijgen de drumpads de klanken van het liedje.
    pub kit_from_song: bool,
    pub drum_pad_state: PadState,
    pub rec_pad_state: PadState,
}

impl EditorState {
    /// Is dit het stuk dat als laatste als voorbeeld gestart is?
    pub(super) fn previewing(&self, from: f64, to: f64) -> bool {
        self.audio_preview.is_some_and(|(a, b, _)| (a, b) == (from, to))
    }
}

impl Default for EditorState {
    fn default() -> Self {
        let mut fx_engine = LightEngine::new();
        fx_engine.settings.background = false;
        Self {
            sub: StudioTab::Light,
            page: 0,
            pad_state: PadState::default(),
            sel_pads: Vec::new(),
            press: None,
            sel_edges: Vec::new(),
            edge_presses: [f64::NEG_INFINITY; crate::lights::edge::EDGE_COUNT],
            pad_presses: [f64::NEG_INFINITY; 64],
            studio_cursor: None,
            layer: 0,
            layer_sel: Vec::new(),
            filter: PresetFilter::All,
            shuffled: Vec::new(),
            presets_to_top: false,
            light_naming: None,
            preset_search: String::new(),
            project_lights: None,
            preview_clock: (0.0, 0.0),
            fx_engine,
            new_preset_name: String::new(),
            rng: Rng::new(0xF00D),
            selected_slice: None,
            selected_group: None,
            zoom: 0.0,
            scroll: 0.0,
            drag_cut: None,
            link_mode: false,
            chord_add: false,
            arrange_pad_state: PadState::default(),
            context_t: 0.0,
            audio_preview: None,
            history: History::default(),
            rec: None,
            rec_section: None,
            rec_last_beat: None,
            rec_page: 0,
            rec_blank: false,
            take: None,
            draft_checked: false,
            saved_take: None,
            rec_cursor: None,
            clip: None,
            colors_clip: Vec::new(),
            grid_hover: None,
            menu_pad: None,
            kit_sel: None,
            kit_from_song: false,
            drums: Default::default(),
            rec_drums: Vec::new(),
            kit_ahead: 0.0,
            drum_pad_state: PadState::default(),
            rec_pad_state: PadState::default(),
        }
    }
}

enum Edit {
    None,
    /// Alleen opslaan (kleur, effect, plek).
    Save,
    /// Indeling veranderd: opslaan en het spel resetten.
    Structure,
}

/// Snelle kleuren die mooi ogen op de Launchpad.
const QUICK_COLORS: [Rgb; 16] = [
    Rgb::new(255, 0, 0),
    Rgb::new(255, 80, 0),
    Rgb::new(255, 160, 0),
    Rgb::new(255, 230, 0),
    Rgb::new(150, 255, 0),
    Rgb::new(0, 255, 60),
    Rgb::new(0, 255, 170),
    Rgb::new(0, 220, 255),
    Rgb::new(0, 120, 255),
    Rgb::new(30, 40, 255),
    Rgb::new(120, 40, 255),
    Rgb::new(190, 0, 255),
    Rgb::new(255, 0, 200),
    Rgb::new(255, 60, 130),
    Rgb::new(255, 190, 120),
    Rgb::new(255, 255, 255),
];

/// "Alles één kleur": de rustige standaardkleur en de snelle kleuren.
const ONE_COLORS: [Rgb; 17] = {
    let mut out = [map::PLAIN; 17];
    let mut i = 0;
    while i < 16 {
        out[i + 1] = QUICK_COLORS[i];
        i += 1;
    }
    out
};

/// Eigen kleuren die met rechtsklik uit de rij zijn gehaald (de app verwerkt ze per beeldje).
static REMOVED_RECENT: std::sync::Mutex<Vec<Rgb>> = std::sync::Mutex::new(Vec::new());

/// Met rechtsklik verwijderde eigen kleuren ophalen.
pub(super) fn take_removed_recent() -> Vec<Rgb> {
    REMOVED_RECENT.lock().map(|mut v| std::mem::take(&mut *v)).unwrap_or_default()
}

/// Kleurkiezer: snelle kleuren, je eigen kleuren (rechtsklik = uit de rij) en een eigen kleur
/// kiezen met vrij slepen; pas bij "Toepassen" verandert de kleur.
pub(super) fn color_row(ui: &mut egui::Ui, value: &mut Rgb, recent: &[Rgb]) -> bool {
    let mut changed = false;
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = Vec2::new(3.0, 3.0);
        for c in QUICK_COLORS {
            if theme::swatch(ui, theme::led(c), *value == c, 22.0).on_hover_text(c.to_hex()).clicked() {
                *value = c;
                changed = true;
            }
        }
        for c in recent.iter().filter(|c| !QUICK_COLORS.contains(c)).take(8) {
            let r = theme::swatch(ui, theme::led(*c), *value == *c, 22.0).on_hover_text(format!("{} · rechtsklik = uit de rij", c.to_hex()));
            if r.clicked() {
                *value = *c;
                changed = true;
            }
            if r.secondary_clicked()
                && let Ok(mut v) = REMOVED_RECENT.lock()
            {
                v.push(*c);
            }
        }
        if let Some(c) = custom_color_button(ui, *value, false) {
            *value = c;
            changed = true;
        }
    });
    changed
}

/// Kiest waar een laag begint: bij de ingedrukte pad, of altijd bij een vaste pad (anker). Het
/// effect zelf blijft hetzelfde. `own` = de pad die bewerkt wordt (gemarkeerd in het raster).
pub(super) fn anchor_picker(ui: &mut egui::Ui, fx: &mut LightFx, own: Option<(u8, u8)>) -> bool {
    let before = fx.anchor;
    let current = usize::from(fx.anchor != 0);
    if let Some(i) =
        theme::segmented(ui, &["Ingedrukte pad", "Vaste pad"], current, &["Het effect begint bij de pad die je indrukt", "Het effect begint altijd bij de gekozen pad, welke pad je ook indrukt"])
    {
        if i == 0 {
            fx.set_anchor(None);
        } else if fx.anchor == 0 {
            fx.set_anchor(Some(own.unwrap_or((3, 3))));
        }
    }
    if fx.anchor != 0 {
        ui.label(theme::small_label("Klik de pad aan waar het effect begint. Omlijnd = de pad die je bewerkt."));
        let chosen = fx.anchor_pos().map(|(c, r)| (c as u8, r as u8));
        let cell = 20.0;
        let (rect, resp) = ui.allocate_exact_size(Vec2::splat(cell * 8.0 + 8.0), Sense::click());
        let p = ui.painter();
        p.rect_filled(rect, CornerRadius::same(8), theme::DEVICE());
        let inner = rect.shrink(4.0);
        for r in 0..8u8 {
            for c in 0..8u8 {
                let cr = Rect::from_min_size(inner.min + Vec2::new(f32::from(c) * cell + 1.5, f32::from(r) * cell + 1.5), Vec2::splat(cell - 3.0));
                let hover = resp.hover_pos().is_some_and(|q| cr.contains(q));
                let fill = if chosen == Some((c, r)) {
                    theme::ACCENT()
                } else if hover {
                    theme::HOVER()
                } else {
                    theme::DEVICE_PAD
                };
                p.rect_filled(cr, CornerRadius::same(3), fill);
                if own == Some((c, r)) {
                    p.rect_stroke(cr, CornerRadius::same(3), Stroke::new(1.5, theme::TEXT()), egui::StrokeKind::Inside);
                }
                if resp.clicked() && resp.interact_pointer_pos().is_some_and(|q| cr.contains(q)) {
                    fx.set_anchor(Some((c, r)));
                }
            }
        }
        if fx.shape == Shape::Drawing {
            ui.label(theme::small_label("Een tekening die niet meeschuift met de pad, blijft op haar eigen plek."));
        }
    }
    fx.anchor != before
}

/// Bewerkt een randlichtlaag: welke animatie, welke kleuren en hoe zwak de rustige stand is.
/// Blijven, snelheid en helderheid regelen de gewone vakken van de laag.
fn edge_layer_editor(ui: &mut egui::Ui, fx: &mut LightFx, recent: &[Rgb]) -> bool {
    use crate::lights::edge::EdgeAnim;
    let before = *fx;
    ui.label(theme::small_label("Licht op de pijlknoppen boven en rechts (en het logo), gestart door een druk op deze pad."));
    ui.label(theme::overline("Animatie"));
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = Vec2::new(5.0, 5.0);
        for a in EdgeAnim::ALL {
            if theme::pill(ui, a.name(), fx.edge_anim == a).on_hover_text(a.hint()).clicked() {
                fx.edge_anim = a;
            }
        }
    });
    if fx.edge_anim.uses_colors() {
        ui.label(theme::overline("Kleuren"));
        let mut list = fx.color_list();
        super::designer::color_list_editor(ui, &mut list, &mut fx.hard, recent);
        if list.n > 0 {
            fx.color = list.colors[0];
        }
        fx.stops = list;
    }
    if fx.edge_anim.uses_low() {
        let mut l = fx.edge_low * 100.0;
        theme::row(ui, "Zwakste stand", |ui| {
            if theme::number(ui, &mut l, 0.0..=100.0, 0, " %") {
                fx.edge_low = l / 100.0;
            }
        });
    }
    *fx != before
}

fn drawing_layer_color(ui: &mut egui::Ui, label: &str, value: &mut Option<Rgb>, recent: &[Rgb]) -> Option<Rgb> {
    let mut custom = value.is_some();
    theme::row(ui, label, |ui| {
        theme::toggle(ui, &mut custom).on_hover_text("Uit gebruikt de originele kleuren van de tekening");
    });
    if !custom {
        *value = None;
        return None;
    }
    let color = value.get_or_insert(Rgb::WHITE);
    color_row(ui, color, recent).then_some(*color)
}

/// Knop "eigen kleur": een venstertje met een kleurvlak en tintbalk waarin je vrij sleept, een
/// voorbeeld (oud en nieuw), hex-code, en Toepassen/Annuleren. Geeft de kleur bij Toepassen.
/// Met `swatch` is de knop een vlakje in de huidige kleur (voor kleurenlijsten).
pub(super) fn custom_color_button(ui: &mut egui::Ui, current: Rgb, swatch: bool) -> Option<Rgb> {
    use egui::ecolor::Hsva;
    let resp = if swatch {
        theme::swatch(ui, theme::led(current), false, 22.0).on_hover_text(format!("{} · klik = andere kleur", current.to_hex()))
    } else {
        theme::icon_button_sized(ui, icon::PALETTE, "Eigen kleur kiezen", 24.0, false)
    };
    let popup = egui::Popup::from_toggle_button_response(&resp).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside);
    let key = popup.get_id().with("hsva");
    if resp.clicked() {
        let c = Color32::from_rgb(current.r, current.g, current.b);
        ui.data_mut(|d| d.insert_temp(key, Hsva::from(c)));
    }
    let mut out = None;
    popup.show(|ui| {
        ui.set_width(260.0);
        let mut hsva: Hsva = ui.data(|d| d.get_temp(key)).unwrap_or_else(|| Hsva::from(Color32::from_rgb(current.r, current.g, current.b)));
        ui.spacing_mut().slider_width = 240.0;
        egui::color_picker::color_picker_hsva_2d(ui, &mut hsva, egui::color_picker::Alpha::Opaque);
        let [r, g, b] = hsva.to_srgb();
        let new = Rgb::new(r, g, b);
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            let (rect, _) = ui.allocate_exact_size(Vec2::new(60.0, 24.0), Sense::hover());
            let half = Rect::from_min_max(rect.min, egui::pos2(rect.center().x, rect.max.y));
            ui.painter().rect_filled(half, CornerRadius { nw: 6, sw: 6, ne: 0, se: 0 }, theme::led(current));
            ui.painter().rect_filled(Rect::from_min_max(egui::pos2(rect.center().x, rect.min.y), rect.max), CornerRadius { nw: 0, sw: 0, ne: 6, se: 6 }, theme::led(new));
            ui.label(theme::small_label(new.to_hex()));
        });
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            if theme::button(ui, icon::CHECK, "Toepassen").clicked() {
                out = Some(new);
                ui.close();
            }
            if ui.button("Annuleren").clicked() {
                ui.close();
            }
        });
        ui.data_mut(|d| d.insert_temp(key, hsva));
    });
    out
}

/// Neem alleen de velden over die in de editor veranderd zijn (voor meerdere pads tegelijk).
fn apply_diff(before: &LightFx, after: &LightFx, target: &mut LightFx) {
    if before.shape != after.shape {
        target.shape = after.shape;
    }
    if before.palette != after.palette {
        target.palette = after.palette;
    }
    if before.color != after.color {
        target.color = after.color;
    }
    if before.color2 != after.color2 {
        target.color2 = after.color2;
    }
    if before.direction != after.direction {
        target.direction = after.direction;
    }
    if before.speed != after.speed {
        target.speed = after.speed;
    }
    if before.size != after.size {
        target.size = after.size;
    }
    if before.brightness != after.brightness {
        target.brightness = after.brightness;
    }
    if before.length != after.length {
        target.length = after.length;
    }
    if before.neon != after.neon {
        target.neon = after.neon;
    }
    // Velden uit de licht-ontwerper.
    macro_rules! same {
        ($($f:ident),*) => {$( if before.$f != after.$f { target.$f = after.$f; } )*};
    }
    same!(
        stops,
        hard,
        color_speed,
        pattern,
        delay,
        fade_in,
        fade_out,
        pulse_rate,
        pulse_depth,
        flicker,
        saturation,
        hue_drift,
        latch,
        drawing,
        drawing_grid_color,
        drawing_edge_color,
        drawing_recolor,
        anchor,
        edge_anim,
        edge_low,
        spill,
        freeze,
        held
    );
    // Elk veld van een laag moet hierboven staan: anders springt een schakelaar in de inspector
    // terug (zo ging het met "Ook op de randknoppen"). Een nieuw veld zonder plek hier geeft een
    // compileerfout.
    let LightFx {
        shape: _,
        palette: _,
        color: _,
        color2: _,
        direction: _,
        speed: _,
        size: _,
        brightness: _,
        length: _,
        neon: _,
        stops: _,
        hard: _,
        color_speed: _,
        pattern: _,
        delay: _,
        fade_in: _,
        fade_out: _,
        pulse_rate: _,
        pulse_depth: _,
        flicker: _,
        saturation: _,
        hue_drift: _,
        latch: _,
        drawing: _,
        drawing_grid_color: _,
        drawing_edge_color: _,
        drawing_recolor: _,
        anchor: _,
        edge_anim: _,
        edge_low: _,
        spill: _,
        freeze: _,
        held: _,
    } = *after;
}

/// Ongedaan maken en opnieuw in de Studio: elke handeling is één stap (slepen telt als één).
#[derive(Default)]
pub struct History {
    undo: Vec<SongMap>,
    redo: Vec<SongMap>,
    /// Er werd vorig beeldje al iets veranderd terwijl de muis ingedrukt bleef (slepen = één stap).
    pub changing: bool,
    /// Liedje en cover waar deze stappen bij horen.
    owner: Option<(String, Option<usize>)>,
}

impl History {
    const LIMIT: usize = 60;

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    /// Een ander liedje of een andere cover: de oude stappen gelden niet meer.
    fn own(&mut self, owner: Option<(String, Option<usize>)>) {
        if self.owner != owner {
            *self = Self { owner, ..Self::default() };
        }
    }

    /// Hetzelfde werk heet nu anders (de eerste aanpassing maakt een eigen cover): alles blijft.
    pub(super) fn renamed(&mut self, key: &str, active: Option<usize>) {
        if let Some(o) = self.owner.as_mut().filter(|o| o.0 == key) {
            o.1 = active;
        }
    }

    /// De indeling van vóór één handeling.
    fn record(&mut self, before: SongMap) {
        self.undo.push(before);
        if self.undo.len() > Self::LIMIT {
            self.undo.remove(0);
        }
        self.redo.clear();
    }

    /// Een verandering in dit beeldje; zolang de muis ingedrukt blijft (slepen) is het één stap.
    fn record_frame(&mut self, before: SongMap, dragging: bool) {
        if !self.changing {
            self.record(before);
        }
        self.changing = dragging;
    }

    /// De vorige stap in plaats van `current`.
    pub fn undo(&mut self, current: &SongMap) -> Option<SongMap> {
        let prev = self.undo.pop()?;
        self.redo.push(current.clone());
        self.changing = false;
        Some(prev)
    }

    pub fn redo(&mut self, current: &SongMap) -> Option<SongMap> {
        let next = self.redo.pop()?;
        self.undo.push(current.clone());
        self.changing = false;
        Some(next)
    }
}

/// Felle neonkleuren voor het snelmenu.
const NEON_COLORS: [Rgb; 8] =
    [Rgb::new(255, 20, 147), Rgb::new(255, 0, 60), Rgb::new(255, 95, 0), Rgb::new(255, 240, 0), Rgb::new(57, 255, 20), Rgb::new(0, 255, 255), Rgb::new(0, 140, 255), Rgb::new(170, 0, 255)];

/// Vormen die je in het snelmenu met één klik kiest.
const QUICK_SHAPES: [Shape; 10] = [Shape::Glow, Shape::Ripple, Shape::Burst, Shape::Sweep, Shape::Equalizer, Shape::Plasma, Shape::Fire, Shape::Sparkle, Shape::Rain, Shape::Tunnel];

/// Wat er in het rechtsklikmenu van een pad gekozen is.
#[derive(Clone, Copy, Debug)]
enum PadAction {
    /// Pad en lichteffect deze kleur.
    Color(Rgb),
    /// Kleur plus neon aan.
    NeonColor(Rgb),
    /// Elke pad een andere kleur (regenboog).
    Spread,
    /// Elke pad een willekeurige kleur.
    Shuffle,
    Neon(bool),
    Length(f32),
    Shape(Shape),
    Preview,
    Copy,
    Paste,
    ClearFx,
    /// De volgende stukjes ook op deze pad (None = tot het eind van het deel).
    Continue(Option<usize>),
    /// Elk stukje van deze pad in tikken hakken: elke zoveel tellen (1 = per tel, 0,5 = per ½ tel).
    Chop(f32),
    /// Een eigen preset (uit de licht-ontwerper) op de pad zetten.
    Preset(LightFx),
    /// De licht-ontwerper openen met het effect van deze pad.
    Designer,
    /// De teken-editor openen voor deze pad.
    Draw,
}

/// Wat het menu moet weten over de pad(s) waarop rechts geklikt is.
struct PadMenuInfo {
    title: String,
    sub: String,
    multi: bool,
    neon: bool,
    length: f32,
    shape: Option<Shape>,
    can_paste: bool,
    /// Eigen presets: (naam, effect).
    mine: Vec<(String, LightFx)>,
}

/// Getallen die je in het snelmenu zelf invult (blijven staan zolang de app open is).
#[derive(Clone, Copy)]
struct MenuNumbers {
    length: f32,
    more: f32,
    step: f32,
}

impl Default for MenuNumbers {
    fn default() -> Self {
        Self { length: 6.0, more: 3.0, step: 1.0 }
    }
}

fn pad_menu(ui: &mut egui::Ui, info: &PadMenuInfo, act: &mut Option<PadAction>) {
    ui.set_width(372.0);
    ui.spacing_mut().item_spacing = Vec2::new(6.0, 8.0);
    let num_id = egui::Id::unique("pad_menu_numbers");
    let mut nums: MenuNumbers = ui.data(|d| d.get_temp(num_id)).unwrap_or_default();
    let mut pick = |a: PadAction, ui: &mut egui::Ui, close: bool| {
        *act = Some(a);
        if close {
            ui.close();
        }
    };
    // ---- Kop ----
    ui.horizontal(|ui| {
        ui.add_space(4.0);
        ui.label(theme::strong(&info.title).size(15.0));
        ui.label(theme::small_label(&info.sub));
    });
    ui.add_space(2.0);

    // ---- Kleur ----
    theme::fold(ui, "pm_color", "Kleur", "", true, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(6.0, 6.0);
            for c in QUICK_COLORS {
                if theme::swatch(ui, theme::led(c), false, 22.0).on_hover_text(c.to_hex()).clicked() {
                    pick(PadAction::Color(c), ui, false);
                }
            }
        });
        ui.add_space(4.0);
        ui.label(theme::small_label("Neon"));
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(6.0, 6.0);
            for c in NEON_COLORS {
                if theme::swatch(ui, theme::led(c), false, 22.0).on_hover_text("Neonkleur: zet ook neon aan").clicked() {
                    pick(PadAction::NeonColor(c), ui, false);
                }
            }
        });
        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            let tip = if info.multi { "De gekozen pads krijgen elk een andere kleur" } else { "Alle pads op deze pagina krijgen elk een andere kleur" };
            if theme::pill(ui, "Elke pad een andere kleur", false).on_hover_text(tip).clicked() {
                pick(PadAction::Spread, ui, false);
            }
            if theme::pill(ui, "Verrassing", false).on_hover_text("Willekeurige kleuren").clicked() {
                pick(PadAction::Shuffle, ui, false);
            }
        });
    });
    ui.add_space(4.0);

    // ---- Lichteffect ----
    let shape_name = info.shape.map(|s| s.name()).unwrap_or("geen");
    theme::fold(ui, "pm_light", "Lichteffect", shape_name, true, |ui| {
        theme::row(ui, "Neon", |ui| {
            let mut neon = info.neon;
            if theme::toggle(ui, &mut neon).on_hover_text("Felle kleur, witte kern, bredere gloed").changed() {
                pick(PadAction::Neon(neon), ui, false);
            }
        });
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(6.0, 6.0);
            for s in QUICK_SHAPES {
                if theme::pill(ui, s.name(), info.shape == Some(s)).clicked() {
                    pick(PadAction::Shape(s), ui, false);
                }
            }
        });
        if !info.mine.is_empty() {
            ui.add_space(6.0);
            ui.label(theme::small_label("Van mij"));
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = Vec2::new(6.0, 6.0);
                for (name, fx) in &info.mine {
                    if theme::pill(ui, name, false).on_hover_text(fx.summary()).clicked() {
                        pick(PadAction::Preset(*fx), ui, false);
                    }
                }
            });
        }
        ui.add_space(6.0);
        if theme::button(ui, icon::PALETTE, "Licht-ontwerper…").on_hover_text("Eigen effect maken: kleuren, timing, helderheid en meer").clicked() {
            pick(PadAction::Designer, ui, true);
        }
        if theme::button(ui, icon::EDIT, "Licht tekenen…").on_hover_text("Zelf een licht tekenen, beeldje voor beeldje").clicked() {
            pick(PadAction::Draw, ui, true);
        }
    });
    ui.add_space(4.0);

    // ---- Duur ----
    let dur_sum = if info.length == 0.0 { "normaal".to_string() } else { format!("{} s", fmt_num(info.length)) };
    theme::fold(ui, "pm_length", "Hoe lang het licht doorgaat", &dur_sum, true, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(6.0, 6.0);
            for (len, label) in LENGTHS {
                let on = if len == 0.0 { info.length == 0.0 } else { (info.length - len).abs() < 0.01 };
                if theme::pill(ui, label, on).clicked() {
                    pick(PadAction::Length(len), ui, false);
                }
            }
        });
        theme::row(ui, "Eigen duur", |ui| {
            if theme::pill(ui, "Toepassen", false).clicked() {
                pick(PadAction::Length(nums.length), ui, false);
            }
            if theme::number(ui, &mut nums.length, 0.1..=lights::fx::MAX_LENGTH, 2, " s") {
                pick(PadAction::Length(nums.length), ui, false);
            }
        });
    });
    ui.add_space(4.0);

    // ---- Vaker drukken ----
    theme::fold(ui, "pm_more", "Vaker op deze pad drukken", "", false, |ui| {
        ui.horizontal(|ui| {
            ui.label(theme::overline("Doorgaan"));
            theme::info(ui, "De volgende stukjes van het liedje komen ook op deze pad.\nDruk er een paar keer op en het liedje gaat gewoon verder.");
        });
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(6.0, 6.0);
            for (n, label) in [(Some(1), "+1"), (Some(2), "+2"), (Some(4), "+4"), (None, "tot eind van het deel")] {
                if theme::pill(ui, label, false).on_hover_text("Volgende stukjes ook op deze pad").clicked() {
                    pick(PadAction::Continue(n), ui, true);
                }
            }
        });
        theme::row(ui, "Eigen aantal stukjes", |ui| {
            if theme::pill(ui, "Toepassen", false).clicked() {
                pick(PadAction::Continue(Some(nums.more.round().max(1.0) as usize)), ui, true);
            }
            theme::number(ui, &mut nums.more, 1.0..=64.0, 0, "");
        });
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            ui.label(theme::overline("Tikken"));
            theme::info(ui, "Elk stukje van deze pad wordt in tikken gehakt.\nEigen waarde in tellen: 1 = per tel, 0,5 = per halve tel, 0,25 = per kwart tel, 2 = om de twee tellen.");
        });
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(6.0, 6.0);
            for (step, label) in [(1.0, "per tel"), (0.5, "per ½ tel"), (0.25, "per ¼ tel"), (2.0, "per 2 tellen")] {
                if theme::pill(ui, label, false).clicked() {
                    pick(PadAction::Chop(step), ui, true);
                }
            }
        });
        theme::row(ui, "Elke zoveel tellen", |ui| {
            if theme::pill(ui, "Toepassen", false).clicked() {
                pick(PadAction::Chop(nums.step), ui, true);
            }
            theme::number(ui, &mut nums.step, 0.0625..=16.0, 3, " tel");
        });
    });
    ui.data_mut(|d| d.insert_temp(num_id, nums));

    // ---- Acties ----
    ui.add_space(6.0);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        if theme::button(ui, icon::PLAY, "Voorbeeld").clicked() {
            pick(PadAction::Preview, ui, false);
        }
        if theme::icon_button(ui, icon::COPY, "Kleur en effect kopiëren").clicked() {
            pick(PadAction::Copy, ui, true);
        }
        ui.add_enabled_ui(info.can_paste, |ui| {
            if theme::icon_button(ui, icon::PASTE, "Plakken").clicked() {
                pick(PadAction::Paste, ui, true);
            }
        });
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if theme::button(ui, icon::DELETE, "Effect weg").clicked() {
                pick(PadAction::ClearFx, ui, true);
            }
        });
    });
}

/// Getal zonder overbodige nullen, met een komma ("2,5", "4").
pub(super) fn light_favorite_button(ui: &mut egui::Ui, saved: bool) -> bool {
    let (icon, label) = if saved { (icon::HEART_FILL, "Uit favorieten") } else { (icon::HEART, "Favoriet maken") };
    theme::button(ui, icon, label).clicked()
}

pub(super) fn fmt_num(v: f32) -> String {
    let s = format!("{v:.2}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    s.replace('.', ",")
}

/// Snelle keuzes voor de duur van het licht (0 = automatisch).
const LENGTHS: [(f32, &str); 6] = [(0.0, "Normaal"), (2.0, "2 s"), (4.0, "4 s"), (8.0, "8 s"), (10.0, "10 s"), (16.0, "16 s")];

/// Duur van een lichteffect kiezen: snelle knoppen plus een schuifje. Geeft true bij een wijziging.
fn length_picker(ui: &mut egui::Ui, fx: &mut LightFx) -> bool {
    let mut changed = false;
    let cycle = fx.cycle() as f32;
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = Vec2::new(5.0, 5.0);
        for (len, label) in LENGTHS {
            let on = (fx.length - len).abs() < 0.01;
            if theme::pill(ui, label, on).clicked() {
                fx.length = len;
                changed = true;
            }
        }
    });
    let mut len = fx.length;
    let slider =
        egui::Slider::new(&mut len, 0.0..=lights::fx::MAX_LENGTH).step_by(0.05).custom_formatter(move |v, _| if v == 0.0 { format!("automatisch ({cycle:.2} s)") } else { format!("{v:.2} s") });
    if ui.add(slider).on_hover_text("De duur vanaf het moment dat het licht begint. Een kortere duur versnelt de animatie.").changed() {
        fx.length = len;
        changed = true;
    }
    changed
}

/// Hoe de padkleur zelf op de Launchpad brandt: wanneer, hoe lang, hoe hij beweegt en hoe fel.
/// Geeft true als er iets veranderd is.
pub(super) fn glow_picker(ui: &mut egui::Ui, glow: &mut crate::song::map::PadGlow, base: Rgb) -> bool {
    use crate::song::map::{PadAnim, PadShow};
    let mut changed = false;
    ui.horizontal(|ui| {
        ui.label(theme::overline("Op de Launchpad"));
        theme::info(
            ui,
            "Wanneer de padkleur zelf brandt tijdens het spelen. Altijd: zwak, zodat je ziet waar de pad is. Na een druk: pas als je erop drukt, een aantal seconden of tot je een andere pad indrukt. Nooit: alleen je lichteffecten.\nOp een lege Launchpad branden pads met 'Na een druk' ook.",
        );
    });
    let shows = [PadShow::Always, PadShow::Press, PadShow::Off];
    let cur = shows.iter().position(|s| *s == glow.show).unwrap_or(0);
    if let Some(i) = theme::segmented(ui, &["Altijd", "Na een druk", "Nooit"], cur, &["Altijd zwak in de padkleur", "Pas als je erop drukt", "De padkleur brandt niet; alleen de lichteffecten"]) {
        glow.show = shows[i];
        changed = true;
    }
    if glow.show == PadShow::Off {
        return changed;
    }
    if glow.show == PadShow::Press {
        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(5.0, 5.0);
            for (label, stay) in [("0,5 s", 0.5), ("1 s", 1.0), ("2 s", 2.0), ("4 s", 4.0), ("Tot de volgende pad", 0.0)] {
                if theme::pill(ui, label, (glow.stay - stay).abs() < 1e-3).clicked() {
                    glow.stay = stay;
                    changed = true;
                }
            }
        });
        ui.horizontal(|ui| {
            ui.label(theme::small_label("Blijft"));
            let mut stay = glow.stay;
            let slider = egui::Slider::new(&mut stay, 0.0..=30.0).step_by(0.05).custom_formatter(|v, _| if v == 0.0 { "tot de volgende pad".to_string() } else { format!("{v:.2} s") });
            if ui.add(slider).changed() {
                glow.stay = stay;
                changed = true;
            }
        });
        ui.horizontal(|ui| {
            ui.label(theme::small_label("Uitdoven"));
            let mut fade = glow.fade;
            if ui.add(egui::Slider::new(&mut fade, 0.0..=5.0).step_by(0.05).suffix(" s")).changed() {
                glow.fade = fade;
                changed = true;
            }
        });
    }
    ui.add_space(4.0);
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = Vec2::new(5.0, 5.0);
        for a in PadAnim::ALL {
            if theme::pill(ui, a.name(), glow.anim == a).clicked() && glow.anim != a {
                glow.anim = a;
                changed = true;
            }
        }
    });
    if glow.anim != PadAnim::Steady {
        ui.horizontal(|ui| {
            ui.label(theme::small_label("Snelheid"));
            let mut speed = glow.speed;
            if ui.add(egui::Slider::new(&mut speed, 0.05..=8.0).logarithmic(true).custom_formatter(|v, _| format!("{v:.2}× per s"))).changed() {
                glow.speed = speed;
                changed = true;
            }
        });
    }
    ui.horizontal(|ui| {
        ui.label(theme::small_label("Helderheid"));
        let mut level = glow.level;
        let standard = if glow.show == PadShow::Always { "zwak" } else { "fel" };
        if ui.add(egui::Slider::new(&mut level, 0.0..=1.0).step_by(0.01).custom_formatter(move |v, _| if v == 0.0 { standard.to_string() } else { format!("{:.0} %", v * 100.0) })).changed() {
            glow.level = level;
            changed = true;
        }
    });
    // Klein voorbeeldje van hoe de pad nu brandt (een druk elke 3 seconden).
    let now = ui.ctx().input(|i| i.time);
    let pressed = now - now.rem_euclid(3.0);
    let shown = glow.color(base, 0.22, now, Some(pressed), None).unwrap_or(Rgb::BLACK);
    ui.horizontal(|ui| {
        let (r, _) = ui.allocate_exact_size(Vec2::splat(18.0), Sense::hover());
        ui.painter().rect_filled(r, CornerRadius::same(4), theme::led(shown));
        ui.painter().rect_stroke(r, CornerRadius::same(4), Stroke::new(1.0, theme::BORDER_STRONG()), egui::StrokeKind::Inside);
        ui.label(theme::small_label(if glow.show == PadShow::Press { "voorbeeld: een druk elke 3 s" } else { "voorbeeld" }));
    });
    ui.ctx().request_repaint_after(std::time::Duration::from_millis(33));
    changed
}

/// Hoe lang een effect blijft: één keer de animatie, een aantal seconden, of tot de volgende pad
/// (in dezelfde groep). Geeft true als er iets veranderd is.
pub(super) fn stay_picker(ui: &mut egui::Ui, fx: &mut LightFx, origin: (f32, f32)) -> bool {
    let mut changed = false;
    #[derive(PartialEq)]
    enum Mode {
        Once,
        Seconds,
        Next,
        Held,
    }
    let mode = if fx.held {
        Mode::Held
    } else if fx.latch > 0 {
        Mode::Next
    } else if fx.length > 0.0 {
        Mode::Seconds
    } else {
        Mode::Once
    };
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = Vec2::new(5.0, 5.0);
        if theme::pill(ui, "Eén keer", mode == Mode::Once).on_hover_text("De animatie speelt één keer en dooft dan uit").clicked() && mode != Mode::Once {
            fx.held = false;
            fx.latch = 0;
            fx.length = 0.0;
            changed = true;
        }
        if theme::pill(ui, "Seconden", mode == Mode::Seconds).on_hover_text("Het licht blijft een vast aantal seconden (de animatie loopt door of herhaalt)").clicked() && mode != Mode::Seconds {
            fx.held = false;
            fx.latch = 0;
            if fx.length <= 0.0 {
                fx.length = 2.0;
            }
            changed = true;
        }
        if theme::pill(ui, "Tot de volgende pad", mode == Mode::Next).on_hover_text("Het licht blijft tot je een andere pad indrukt en dooft dan uit").clicked() && mode != Mode::Next {
            fx.held = false;
            fx.latch = 1;
            changed = true;
        }
        if theme::pill(ui, "Zolang je vasthoudt", mode == Mode::Held)
            .on_hover_text("Het licht blijft zolang je de pad ingedrukt houdt en dooft uit als je loslaat. Staat het op het volle beeld stil, dan blijft het op die kleur tot je loslaat.")
            .clicked()
            && mode != Mode::Held
        {
            fx.held = true;
            fx.latch = 0;
            fx.length = 0.0;
            // Op de kleur blijven staan (het volle beeld); uit te zetten met de schakelaar hieronder.
            if fx.freeze <= 0.0 {
                fx.freeze = fx.fullest_point(origin);
            }
            changed = true;
        }
    });
    match mode {
        Mode::Once => {
            ui.label(theme::small_label(format!("Duurt {} s (de natuurlijke duur van de animatie).", fmt_num(fx.cycle() as f32))));
        }
        Mode::Seconds => {
            if length_picker(ui, fx) {
                changed = true;
            }
        }
        Mode::Next => {
            if latch_picker(ui, &mut fx.latch) {
                changed = true;
            }
        }
        Mode::Held => {
            ui.label(theme::small_label("Blijft zolang je de pad vasthoudt (minstens één keer de animatie). Bij loslaten dooft hij uit met de uitdoof-tijd."));
        }
    }
    if mode != Mode::Once && freeze_picker(ui, fx, origin) {
        changed = true;
    }
    changed
}

/// Stilstaan: de animatie loopt tot een punt en blijft daar op volle kleur staan, tot het licht
/// uitdooft (bij de volgende pad of na de seconden). Ook te slepen in de lichttijdlijn.
pub(super) fn freeze_picker(ui: &mut egui::Ui, fx: &mut LightFx, origin: (f32, f32)) -> bool {
    let mut changed = false;
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        let mut on = fx.freeze > 0.0;
        if theme::toggle(ui, &mut on).changed() {
            // Aan: het punt waar de animatie het meeste licht geeft (vanaf deze pad).
            fx.freeze = if on { fx.fullest_point(origin) } else { 0.0 };
            changed = true;
        }
        ui.label("Stilstaan op het volle beeld");
        theme::info(
            ui,
            "De animatie speelt tot het gekozen punt en blijft dan op volle kleur staan, bijvoorbeeld een lijn die helemaal naar links is gelopen. Pas bij loslaten, de volgende pad of na de seconden (wat je bij Blijven koos) dooft hij uit met de uitdoof-tijd.\nIn de lichttijdlijn sleep je het ruitje op de balk om het punt te kiezen.",
        );
    });
    if fx.freeze > 0.0 {
        let cycle = fx.cycle() as f32;
        let mut at = fx.freeze * 100.0;
        let slider = egui::Slider::new(&mut at, 1.0..=100.0).step_by(1.0).custom_formatter(move |v, _| format!("op {v:.0} % ({:.2} s)", v as f32 / 100.0 * cycle));
        if ui.add(slider).on_hover_text("Waar in de animatie hij blijft staan: 100 % = het eindbeeld").changed() {
            fx.freeze = (at / 100.0).clamp(0.01, 1.0);
            changed = true;
        }
    }
    changed
}

/// "Blijven tot de volgende": uit, of een groep 1..8. Geeft true als er iets veranderd is.
pub(super) fn latch_picker(ui: &mut egui::Ui, latch: &mut u8) -> bool {
    let mut changed = false;
    ui.horizontal(|ui| {
        ui.label(theme::overline("Blijven tot de volgende"));
        theme::info(
            ui,
            "Groep 1: het licht blijft tot je een andere pad indrukt (ook een pad zonder licht), en dooft dan uit met de uitdoof-tijd.\nGroep 2–8: blijft staan tot een pad met een blijvend licht in dezelfde groep. Zo kan bv. een achtergrondlicht blijven terwijl groep 1 wisselt.",
        );
    });
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = Vec2::new(4.0, 4.0);
        if theme::pill(ui, "Uit", *latch == 0).clicked() && *latch != 0 {
            *latch = 0;
            changed = true;
        }
        for g in 1..=crate::lights::fx::LATCH_GROUPS {
            if theme::pill(ui, &g.to_string(), *latch == g).on_hover_text(format!("Groep {g}")).clicked() && *latch != g {
                *latch = g;
                changed = true;
            }
        }
    });
    changed
}

/// Klein 8×8-voorbeeld van een effect dat steeds opnieuw afspeelt.
pub(super) fn paint_preview(painter: &egui::Painter, rect: Rect, fx: &LightFx, origin: (f32, f32), now: f64, seed: u64) {
    paint_preview_layers(painter, rect, std::slice::from_ref(fx), origin, now, seed, LayerOrder::Together);
}

/// Voorbeeld van een of meer lagen samen (combinaties). Een blijvend licht speelt hier gewoon
/// steeds opnieuw af, anders zou het voorbeeld nooit herhalen.
fn paint_preview_layers(painter: &egui::Painter, rect: Rect, layers: &[LightFx], origin: (f32, f32), now: f64, seed: u64, order: LayerOrder) {
    let layers: Vec<LightFx> = layers.iter().map(|f| LightFx { latch: 0, ..*f }).collect();
    let period = order.schedule(&layers).map(|(offset, fx)| offset + fx.wait() + fx.duration()).fold(0.0, f64::max) + 0.35;
    let loop_n = (now / period).floor() as u32;
    let t = now.rem_euclid(period);
    let insts: Vec<Instance> = order.schedule(&layers).enumerate().map(|(i, (offset, fx))| Instance::new(fx, origin, offset, 1.0, (seed ^ loop_n as u64).wrapping_add(i as u64), loop_n)).collect();
    let cell = rect.width() / 8.0;
    let gap = (cell * 0.12).max(1.0);
    painter.rect_filled(rect.expand(gap), CornerRadius::same((cell * 0.4) as u8), theme::DEVICE());
    for r in 0..8 {
        for c in 0..8 {
            let col = insts.iter().fold(Rgb::BLACK, |acc, inst| acc.add(inst.sample(c as f32, r as f32, t)));
            let fill = if col.is_off() { theme::DEVICE_PAD } else { theme::led(col) };
            let rr = Rect::from_min_size(rect.min + Vec2::new(c as f32 * cell + gap / 2.0, r as f32 * cell + gap / 2.0), Vec2::splat(cell - gap));
            painter.rect_filled(rr, CornerRadius::same((cell * 0.18) as u8), fill);
        }
    }
    // Waar gedrukt wordt.
    let o = rect.min + Vec2::new((origin.0 + 0.5) * cell, (origin.1 + 0.5) * cell);
    painter.circle_stroke(o, cell * 0.36, Stroke::new(1.0, Color32::from_white_alpha(90)));
}

/// Plek van cel (kolom, rij) in een 9×9-voorbeeld: rij -1 = bovenrij, kolom 8 = rechterkolom
/// (met het logo rechtsboven). Randknoppen iets kleiner, het logo nog kleiner, zoals op de Launchpad.
pub(super) fn full_cell_rect(rect: Rect, col: i32, row: i32) -> Option<Rect> {
    let grid = (0..8).contains(&col) && (0..8).contains(&row);
    let edge = crate::lights::drawing::edge_slot_at(col, row);
    if !grid && edge.is_none() {
        return None;
    }
    let cell = rect.width() / 9.0;
    let gap = (cell * 0.12).max(1.0);
    let full = Rect::from_min_size(rect.min + Vec2::new(col as f32 * cell + gap / 2.0, (row + 1) as f32 * cell + gap / 2.0), Vec2::splat(cell - gap));
    Some(match edge {
        Some(8) => full.shrink(cell * 0.22),
        Some(_) => full.shrink(cell * 0.1),
        None => full,
    })
}

/// De hele Launchpad als voorbeeld: 8×8 pads met de bovenrij, de rechterkolom en het logo.
/// `color(kolom, rij)` geeft de kleur per cel (rij -1 en kolom 8 zijn de rand).
pub(super) fn paint_full(painter: &egui::Painter, rect: Rect, color: impl Fn(i32, i32) -> Rgb) {
    let cell = rect.width() / 9.0;
    painter.rect_filled(rect.expand((cell * 0.12).max(1.0)), CornerRadius::same((cell * 0.4) as u8), theme::DEVICE());
    for r in -1..8 {
        for c in 0..9 {
            let Some(rr) = full_cell_rect(rect, c, r) else { continue };
            let col = color(c, r);
            let fill = if col.is_off() { theme::DEVICE_PAD } else { theme::led(col) };
            painter.rect_filled(rr, CornerRadius::same((cell * 0.18) as u8), fill);
        }
    }
}

/// Voorbeeld van een of meer lagen op de hele Launchpad. De rand doet mee bij tekeningen met
/// randlicht, en bij andere effecten alleen als ze over de rand doorlopen (`spill`).
fn paint_preview_full(painter: &egui::Painter, rect: Rect, (layers, order): (&[LightFx], LayerOrder), (origin, spill): ((f32, f32), bool), now: f64, seed: u64) {
    // Patronen die nog nooit in beeld waren, worden op de achtergrond klaargezet: tot dan even donker.
    if layers.iter().filter(|f| f.shape == Shape::Pattern).any(|f| !lights::pattern::ready(f.pattern, f.anchor_pos().unwrap_or(origin))) {
        paint_full(painter, rect, |_, _| Rgb::BLACK);
        painter.ctx().request_repaint();
        return;
    }
    let layers: Vec<LightFx> = layers.iter().map(|f| LightFx { latch: 0, ..*f }).collect();
    let period = order.schedule(&layers).map(|(offset, fx)| offset + fx.wait() + fx.duration()).fold(0.0, f64::max) + 0.35;
    let loop_n = (now / period).floor() as u32;
    let t = now.rem_euclid(period);
    let insts: Vec<Instance> = order.schedule(&layers).enumerate().map(|(i, (offset, fx))| Instance::new(fx, origin, offset, 1.0, (seed ^ loop_n as u64).wrapping_add(i as u64), loop_n)).collect();
    paint_full(painter, rect, |c, r| {
        let edge = !((0..8).contains(&c) && (0..8).contains(&r));
        insts.iter().filter(|i| !edge || spill || i.draws_edges()).fold(Rgb::BLACK, |acc, inst| acc.add(inst.sample(c as f32, r as f32, t)))
    });
    let cell = rect.width() / 9.0;
    let o = rect.min + Vec2::new((origin.0 + 0.5) * cell, (origin.1 + 1.5) * cell);
    painter.circle_stroke(o, cell * 0.36, Stroke::new(1.0, Color32::from_white_alpha(90)));
}

/// Gesleepte kleuren (zonder effect): op een pad gezet krijgen al zijn lichtlagen deze kleuren.
#[derive(Clone)]
struct ColorDrag(Vec<Rgb>);

/// Kleursets om mee te beginnen bij "Kleuren".
const COLOR_SETS: [(&str, &[Rgb]); 6] = [
    ("Neon", &[Rgb::new(255, 20, 147), Rgb::new(0, 255, 255), Rgb::new(57, 255, 20)]),
    ("Zonsondergang", &[Rgb::new(255, 60, 0), Rgb::new(255, 0, 90), Rgb::new(120, 0, 200)]),
    ("Oceaan", &[Rgb::new(0, 40, 255), Rgb::new(0, 160, 255), Rgb::new(0, 255, 200)]),
    ("Vuur", &[Rgb::new(255, 0, 0), Rgb::new(255, 90, 0), Rgb::new(255, 220, 0)]),
    ("IJs", &[Rgb::new(255, 255, 255), Rgb::new(120, 200, 255), Rgb::new(0, 90, 255)]),
    ("Regenboog", &[Rgb::new(255, 0, 0), Rgb::new(255, 160, 0), Rgb::new(255, 255, 0), Rgb::new(0, 255, 0), Rgb::new(0, 120, 255), Rgb::new(160, 0, 255)]),
];

/// Alle kleuren van een rij lagen, zonder dubbele, hoogstens 8.
pub(super) fn layers_colors(layers: &[LightFx]) -> Vec<Rgb> {
    let mut out: Vec<Rgb> = Vec::new();
    for c in layers.iter().flat_map(LightFx::colors) {
        if !out.contains(&c) && out.len() < crate::lights::drawing::MAX_COLORS {
            out.push(c);
        }
    }
    out
}

/// Elke lichtlaag krijgt deze kleuren (vorm, timing en beweging blijven).
pub(super) fn recolor_layers(lights: &mut [LightFx], colors: &[Rgb]) {
    for l in lights {
        *l = l.with_colors(colors);
    }
}

/// Een rijtje kleine kleurvlakjes onderin `rect` (voor de presetkaartjes).
fn paint_color_strip(p: &egui::Painter, rect: Rect, colors: &[Rgb]) {
    if colors.is_empty() {
        return;
    }
    let h = 6.0;
    let strip = Rect::from_min_max(Pos2::new(rect.left() + 3.0, rect.bottom() - h - 3.0), Pos2::new(rect.right() - 3.0, rect.bottom() - 3.0));
    let w = strip.width() / colors.len() as f32;
    p.rect_filled(strip.expand(1.0), CornerRadius::same(2), Color32::from_black_alpha(160));
    for (i, c) in colors.iter().enumerate() {
        let r = Rect::from_min_size(Pos2::new(strip.left() + i as f32 * w, strip.top()), Vec2::new(w, h));
        p.rect_filled(r, CornerRadius::ZERO, theme::led(*c));
    }
}

/// Een kaartje in de presetlijst.
#[derive(Clone)]
struct Card {
    name: String,
    layers: Vec<LightFx>,
    /// Een eigen preset (te verwijderen).
    mine: bool,
    /// Een favoriet: precies zoals bewaard, met eigen kleuren.
    favorite: bool,
    order: LayerOrder,
    /// Een eigen tekening (te verwijderen naar Onlangs verwijderd).
    drawing: Option<u32>,
}

impl Card {
    fn new(name: &str, layers: Vec<LightFx>) -> Self {
        Card { name: name.to_string(), layers, mine: false, favorite: false, order: LayerOrder::Together, drawing: None }
    }
}

/// Een plek in de presetlijst. Van de ingebouwde presets zijn er duizenden: daarvan wordt pas een
/// kaartje gemaakt als hij in beeld is.
enum Item {
    Own(Card),
    Built(&'static presets::Preset),
}

impl Item {
    /// Het kaartje, met de ingebouwde presets in de kleur van de pad. `own_color` = de zelf gekozen
    /// effectkleur geldt ook voor patronen met een eigen kleurenset.
    fn card(&self, pad: Rgb, own_color: bool) -> std::borrow::Cow<'_, Card> {
        match self {
            Item::Own(c) => std::borrow::Cow::Borrowed(c),
            Item::Built(p) => {
                let mut layers = p.apply_all(pad);
                if own_color {
                    layers.iter_mut().for_each(|fx| *fx = lights::library::in_color(*fx, pad));
                }
                // De naam van de kleurenset klopt dan niet meer.
                let name = if own_color && p.fx.shape == Shape::Pattern { p.fx.shape_name() } else { &p.name };
                std::borrow::Cow::Owned(Card::new(name, layers))
            }
        }
    }
}

/// Een eigen licht dat een andere naam kan krijgen.
#[derive(Clone, Debug, PartialEq)]
enum LightRef {
    Drawing(u32),
    Preset(String),
    /// Herkend aan de lagen: twee favorieten mogen dezelfde naam hebben.
    Favorite(Vec<LightFx>),
}

impl LightRef {
    fn of(c: &Card) -> Option<Self> {
        match c.drawing {
            Some(id) => Some(LightRef::Drawing(id)),
            None if c.mine => Some(LightRef::Preset(c.name.clone())),
            None if c.favorite => Some(LightRef::Favorite(c.layers.clone())),
            None => None,
        }
    }
}

/// Wat er gesleept wordt: een lichtpreset (een of meer lagen, met de padkleur waarmee hij gemaakt is).
#[derive(Clone)]
struct PresetDrag {
    layers: Vec<LightFx>,
    base: Option<Rgb>,
    /// De effectkleur gaat ook naar de pad (lagen ongewijzigd vanaf de gekozen laag).
    paint: bool,
    order: Option<LayerOrder>,
}

impl PresetDrag {
    /// De kleur die de pad krijgt als `paint` aan staat (niet bij tekeningen: die hebben eigen kleuren).
    fn pad_color(&self) -> Option<Rgb> {
        let first = self.layers.first()?;
        (self.paint && !matches!(first.shape, Shape::Drawing | Shape::Edge)).then_some(first.color)
    }

    fn layers_for(&self, color: Rgb) -> Vec<LightFx> {
        match self.base.filter(|_| !self.paint) {
            Some(base) => self.layers.iter().map(|&fx| adapt_fx(fx, base, color)).collect(),
            None => self.layers.clone(),
        }
    }

    fn apply(&self, lights: &mut Vec<LightFx>, layer: usize, color: Rgb) {
        if self.base.is_none() && !self.paint {
            lights.clear();
        }
        put_layers(lights, layer, &self.layers_for(color));
    }

    /// Er is geen grens aan het aantal lagen: alleen een lege preset past niet.
    fn fits(&self) -> bool {
        !self.layers.is_empty()
    }

    fn insert_at(&self, lights: &mut Vec<LightFx>, layer: usize, color: Rgb) {
        let at = layer.min(lights.len());
        lights.splice(at..at, self.layers_for(color));
    }
}

/// Een randpreset als lichtlaag van een pad: start bij een druk op die pad.
fn edge_layer_drag(look: &crate::lights::edge::EdgeLook) -> PresetDrag {
    PresetDrag { layers: vec![LightFx::edge(look)], base: None, paint: false, order: None }
}

/// Een laag uit de lagenlijst die versleept wordt (index in de lijst van de bewerkte pad).
#[derive(Clone, Copy)]
struct LayerDrag(usize);

/// Wat er op een plek in de lagenlijst is losgelaten.
enum LayerDrop {
    /// Een preset of randpreset: lagen erbij.
    Preset(std::sync::Arc<PresetDrag>),
    /// Een laag uit de lijst zelf: verplaatsen (met de andere gekozen lagen).
    Move(usize),
}

fn layer_drop_target(ui: &egui::Ui, response: &egui::Response, y: f32) -> Option<LayerDrop> {
    use super::edge_panel::EdgeDrag;
    if response.dnd_hover_payload::<PresetDrag>().is_some() || response.dnd_hover_payload::<EdgeDrag>().is_some() || response.dnd_hover_payload::<LayerDrag>().is_some() {
        let rect = response.rect;
        ui.painter().line_segment([Pos2::new(rect.left() + 4.0, y), Pos2::new(rect.right() - 4.0, y)], Stroke::new(2.0, theme::ACCENT()));
    }
    // Eerst het soort bekijken: egui haalt de sleepdata ook weg bij een verkeerd soort.
    if egui::DragAndDrop::has_payload_of_type::<LayerDrag>(&response.ctx) {
        return response.dnd_release_payload::<LayerDrag>().map(|d| LayerDrop::Move(d.0));
    }
    if egui::DragAndDrop::has_payload_of_type::<EdgeDrag>(&response.ctx) {
        return response.dnd_release_payload::<EdgeDrag>().map(|d| LayerDrop::Preset(std::sync::Arc::new(edge_layer_drag(&d.0))));
    }
    response.dnd_release_payload::<PresetDrag>().map(LayerDrop::Preset)
}

/// Wat het rechtsklikmenu van de lagenlijst met de gekozen lagen doet.
#[derive(Clone, Copy, Debug, PartialEq)]
enum LayerAct {
    Duplicate,
    Delete,
    Up,
    Down,
    Top,
    Bottom,
    Color(Rgb),
    Speed(f32),
    Brightness(f32),
    Once,
    Seconds(f32),
    UntilNext,
    Neon(bool),
    Anchor(Option<(u8, u8)>),
}

/// Gekozen lagen: gesorteerd, zonder dubbele, binnen de lijst.
fn clean_sel(sel: &[usize], n: usize) -> Vec<usize> {
    let mut s: Vec<usize> = sel.iter().copied().filter(|&i| i < n).collect();
    s.sort_unstable();
    s.dedup();
    s
}

/// De gekozen lagen samen naar plek `to` verplaatsen (`to` = plek in de lijst vóór het
/// verplaatsen; de lagen komen ervóór). Geeft hun nieuwe plekken.
fn move_layers(lights: &mut Vec<LightFx>, sel: &[usize], to: usize) -> Vec<usize> {
    let sel = clean_sel(sel, lights.len());
    if sel.is_empty() {
        return sel;
    }
    let moved: Vec<LightFx> = sel.iter().map(|&i| lights[i]).collect();
    let before = sel.iter().filter(|&&i| i < to).count();
    for &i in sel.iter().rev() {
        lights.remove(i);
    }
    let at = to.saturating_sub(before).min(lights.len());
    lights.splice(at..at, moved);
    (at..at + sel.len()).collect()
}

/// Een menukeuze op de gekozen lagen toepassen. Geeft de nieuwe keuze.
fn apply_layer_act(lights: &mut Vec<LightFx>, sel: &[usize], act: LayerAct) -> Vec<usize> {
    let sel = clean_sel(sel, lights.len());
    let (Some(&first), Some(&last)) = (sel.first(), sel.last()) else { return sel };
    match act {
        LayerAct::Duplicate => {
            let copies: Vec<LightFx> = sel.iter().map(|&i| lights[i]).collect();
            let at = last + 1;
            let n = copies.len();
            lights.splice(at..at, copies);
            (at..at + n).collect()
        }
        LayerAct::Delete => {
            for &i in sel.iter().rev() {
                lights.remove(i);
            }
            if lights.is_empty() { Vec::new() } else { vec![first.min(lights.len() - 1)] }
        }
        LayerAct::Up => move_layers(lights, &sel, first.saturating_sub(1)),
        LayerAct::Down => move_layers(lights, &sel, last + 2),
        LayerAct::Top => move_layers(lights, &sel, 0),
        LayerAct::Bottom => move_layers(lights, &sel, lights.len()),
        _ => {
            for &i in &sel {
                let fx = &mut lights[i];
                match act {
                    LayerAct::Color(c) => match fx.shape {
                        // Tekening: eigen kleur over speelveld en rand (getekende helderheid blijft).
                        Shape::Drawing => {
                            fx.drawing_recolor = false;
                            fx.drawing_grid_color = Some(c);
                            fx.drawing_edge_color = Some(c);
                        }
                        _ => {
                            fx.color = c;
                            fx.palette = Palette::Solid;
                            fx.stops = crate::lights::fx::Stops::from_slice(&[c]);
                        }
                    },
                    LayerAct::Speed(s) => fx.speed = s,
                    LayerAct::Brightness(b) => fx.brightness = b,
                    LayerAct::Once => {
                        fx.latch = 0;
                        fx.length = 0.0;
                    }
                    LayerAct::Seconds(s) => {
                        fx.latch = 0;
                        fx.length = s;
                    }
                    LayerAct::UntilNext => {
                        if fx.latch == 0 {
                            fx.latch = 1;
                        }
                    }
                    LayerAct::Neon(on) => fx.neon = on,
                    LayerAct::Anchor(at) => fx.set_anchor(at),
                    _ => {}
                }
            }
            sel
        }
    }
}

/// Rechtsklikmenu voor de gekozen lagen. `own` = de bewerkte pad (voor "vanaf deze pad").
fn layer_menu(ui: &mut egui::Ui, n: usize, own: Option<(u8, u8)>, recent: &[Rgb], act: &mut Option<LayerAct>) {
    let what = if n == 1 { "1 laag".to_string() } else { format!("{n} lagen") };
    ui.label(theme::small_label(what));
    let mut pick = |ui: &mut egui::Ui, label: &str, a: LayerAct| {
        if ui.button(label).clicked() {
            *act = Some(a);
            ui.close();
        }
    };
    pick(ui, "Dupliceren", LayerAct::Duplicate);
    ui.menu_button("Verplaatsen", |ui| {
        let mut pick = |ui: &mut egui::Ui, label: &str, a: LayerAct| {
            if ui.button(label).clicked() {
                *act = Some(a);
                ui.close();
            }
        };
        pick(ui, "Omhoog", LayerAct::Up);
        pick(ui, "Omlaag", LayerAct::Down);
        pick(ui, "Helemaal boven", LayerAct::Top);
        pick(ui, "Helemaal onder", LayerAct::Bottom);
    });
    ui.menu_button("Kleur", |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.set_max_width(200.0);
            for &c in NEON_COLORS.iter().chain(QUICK_COLORS.iter()).chain(recent.iter().take(8)) {
                if theme::swatch(ui, theme::led(c), false, 20.0).on_hover_text(c.to_hex()).clicked() {
                    *act = Some(LayerAct::Color(c));
                    ui.close();
                }
            }
        });
        if let Some(c) = custom_color_button(ui, Rgb::WHITE, false) {
            *act = Some(LayerAct::Color(c));
            ui.close();
        }
    });
    ui.menu_button("Snelheid", |ui| {
        for s in [0.25f32, 0.5, 0.75, 1.0, 1.5, 2.0, 3.0, 4.0] {
            if ui.button(format!("{}×", fmt_num(s))).clicked() {
                *act = Some(LayerAct::Speed(s));
                ui.close();
            }
        }
    });
    ui.menu_button("Helderheid", |ui| {
        for b in [0.25f32, 0.5, 0.75, 1.0] {
            if ui.button(format!("{:.0} %", b * 100.0)).clicked() {
                *act = Some(LayerAct::Brightness(b));
                ui.close();
            }
        }
    });
    ui.menu_button("Blijven", |ui| {
        if ui.button("Eén keer").clicked() {
            *act = Some(LayerAct::Once);
            ui.close();
        }
        for s in [1.0f32, 2.0, 4.0, 8.0, 16.0] {
            if ui.button(format!("{} s", fmt_num(s))).clicked() {
                *act = Some(LayerAct::Seconds(s));
                ui.close();
            }
        }
        if ui.button("Tot de volgende pad").clicked() {
            *act = Some(LayerAct::UntilNext);
            ui.close();
        }
    });
    ui.menu_button("Vanaf", |ui| {
        if ui.button("De ingedrukte pad").clicked() {
            *act = Some(LayerAct::Anchor(None));
            ui.close();
        }
        if let Some(p) = own
            && ui.button(format!("Altijd pad {}", pad_view::pad_name(Pad::grid(p.0, p.1)))).clicked()
        {
            *act = Some(LayerAct::Anchor(Some(p)));
            ui.close();
        }
    });
    ui.menu_button("Neon", |ui| {
        if ui.button("Aan").clicked() {
            *act = Some(LayerAct::Neon(true));
            ui.close();
        }
        if ui.button("Uit").clicked() {
            *act = Some(LayerAct::Neon(false));
            ui.close();
        }
    });
    ui.separator();
    if ui.button(RichText::new(if n == 1 { "Verwijderen" } else { "Alle gekozen verwijderen" }).color(theme::BAD)).clicked() {
        *act = Some(LayerAct::Delete);
        ui.close();
    }
}

/// Lagen van een preset vanaf laag `layer` op een pad zetten (vervangt wat daar stond).
fn put_layers(lights: &mut Vec<LightFx>, layer: usize, new: &[LightFx]) {
    let start = layer.min(lights.len());
    for (i, f) in new.iter().enumerate() {
        let at = start + i;
        if at < lights.len() {
            lights[at] = *f;
        } else {
            lights.push(*f);
        }
    }
}

/// Alleen de gekozen laag vervangen (extra presetlagen komen er direct achter), of toevoegen.
fn insert_choice(lights: &mut Vec<LightFx>, replace: Option<usize>, layers: Vec<LightFx>) {
    let Some(index) = replace else {
        lights.extend(layers);
        return;
    };
    if layers.is_empty() {
        return;
    }
    let index = index.min(lights.len());
    let end = (index + 1).min(lights.len());
    lights.splice(index..end, layers);
}

/// Een effect aan een pad geven; presets met de voorbeeldkleur nemen de kleur van de pad aan.
fn adapt_fx(fx: LightFx, base: Rgb, pad_color: Rgb) -> LightFx {
    let mut f = fx;
    if fx.color == base {
        f.color = pad_color;
    }
    if fx.color2 == base {
        f.color2 = pad_color;
    }
    f
}

fn preset_card(ui: &mut egui::Ui, name: &str, (layers, order): (&[LightFx], LayerOrder), place: ((f32, f32), bool), now: f64, selected: bool, w: f32) -> egui::Response {
    let seed = crate::util::fnv1a(name.as_bytes());
    let colors = layers_colors(layers);
    let resp = card_frame(ui, name, selected, w, Sense::click_and_drag(), |p, inner| {
        paint_preview_full(p, inner, (layers, order), place, now, seed);
        paint_color_strip(p, inner, &colors);
    });
    let hex = colors.iter().map(|c| c.to_hex()).collect::<Vec<_>>().join("  ");
    let what = if layers.len() > 1 {
        format!("{} lagen: {}", layers.len(), layers.iter().map(|f| f.summary()).collect::<Vec<_>>().join("  +  "))
    } else {
        layers.first().map(|f| f.summary()).unwrap_or_default()
    };
    resp.on_hover_text(format!("{name}\n{what}\nKleuren: {hex}\nKlik = op gekozen pads · sleep = naar een pad of tussen lichtlagen\nRechtsklik voor favorieten en kleuren kopiëren"))
}

/// Een kaartje in de presetlijst: voorbeeld (vierkant) met de naam eronder.
pub(super) fn card_frame(ui: &mut egui::Ui, name: &str, selected: bool, w: f32, sense: Sense, paint: impl FnOnce(&egui::Painter, Rect)) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, w + 18.0), sense);
    if !ui.is_rect_visible(rect) {
        return resp;
    }
    let p = ui.painter();
    let fill = if selected {
        theme::ACCENT_DIM()
    } else if resp.hovered() {
        theme::HOVER()
    } else {
        theme::RAISED()
    };
    p.rect_filled(rect, CornerRadius::same(10), fill);
    if selected {
        p.rect_stroke(rect, CornerRadius::same(10), Stroke::new(1.5, theme::ACCENT()), egui::StrokeKind::Inside);
    }
    let inner = Rect::from_min_size(rect.min + Vec2::splat(7.0), Vec2::splat(w - 14.0));
    paint(p, inner);
    let font = FontId::proportional(11.5);
    let fits = |s: &str| p.layout_no_wrap(s.to_string(), font.clone(), Color32::WHITE).size().x <= w - 10.0;
    let mut label = name.to_string();
    if !fits(&label) {
        let mut chars: Vec<char> = name.chars().collect();
        while chars.len() > 2 {
            chars.pop();
            let candidate: String = chars.iter().collect::<String>() + "…";
            if fits(&candidate) {
                break;
            }
        }
        label = chars.iter().collect::<String>() + "…";
    }
    p.text(Pos2::new(rect.center().x, rect.bottom() - 11.0), Align2::CENTER_CENTER, label, font, theme::TEXT());
    resp
}

impl App {
    /// Wat het randlicht in de Studio nodig heeft: tel en luidheid van het spel, met de drukken op
    /// randknoppen en pads in de Studio.
    pub(super) fn studio_edge_ctx(&self, now: f64) -> crate::lights::edge::EdgeCtx {
        let mut c = self.game.edge_ctx(now, self.game.audio.as_ref().map(|a| a.level()).unwrap_or(0.0));
        c.now = now;
        c.presses = self.editor.edge_presses;
        c.pad_presses = self.editor.pad_presses;
        c
    }

    /// Randlicht uit de geïmporteerde projecten (gelezen in de achtergrond; `None` = nog bezig).
    pub(super) fn project_edge_presets(&mut self) -> Option<Vec<(String, u32)>> {
        project_edge_names(&mut self.editor.project_lights)
    }

    pub(super) fn editor_view(&mut self, ui: &mut egui::Ui) {
        if self.game.song.is_none() {
            self.studio_frame = None;
            if self.load_job.is_some() {
                ui.add_space(ui.available_height() * 0.3);
                ui.vertical_centered(|ui| {
                    ui.add(egui::Spinner::new().size(22.0).color(theme::MUTED()));
                    ui.add_space(8.0);
                    ui.label(theme::dim("Liedje wordt geanalyseerd…"));
                });
                return;
            }
            theme::empty_state(ui, icon::STUDIO, "Studio", "Open een liedje om de pads, kleuren en lichteffecten zelf in te richten.");
            ui.add_space(14.0);
            ui.vertical_centered(|ui| {
                if theme::button(ui, icon::LIBRARY, "Kies een liedje").clicked() {
                    self.tab = super::Tab::Library;
                }
            });
            return;
        }
        let now = self.now();
        let info = {
            let s = self.game.song.as_ref().unwrap();
            let open = s.map.unplaced_count();
            if open == 0 { format!("{} pads", s.map.groups.len()) } else { format!("{} van {} stukjes op een pad", s.map.groups.len() - open, s.map.groups.len()) }
        };
        let (mut undo, mut redo, mut import) = (false, false, false);
        let mut export_with_audio = None;
        self.sync_history();
        let (can_undo, can_redo) = (self.editor.history.can_undo(), self.editor.history.can_redo());
        // Werkbalk: de onderdelen van de Studio als tabs, rechts ongedaan maken en de cover.
        let subs = [StudioTab::Light, StudioTab::Arrange, StudioTab::Record, StudioTab::Drums];
        let mut go: Option<StudioTab> = None;
        ui.allocate_ui_with_layout(Vec2::new(ui.available_width(), 34.0), egui::Layout::left_to_right(egui::Align::Center), |ui| {
            let names: Vec<&str> = subs.iter().map(|s| s.name()).collect();
            let cur = subs.iter().position(|s| *s == self.editor.sub).unwrap_or(0);
            if let Some(i) = theme::tab_strip(ui, &names, cur, 13.0) {
                go = Some(subs[i]);
            }
            ui.add_space(12.0);
            if ui.available_width() > 600.0 {
                ui.label(theme::small_label(&info));
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let more = theme::icon_button(ui, icon::MORE, "Delen en ophalen");
                egui::Popup::menu(&more).show(|ui| {
                    if ui.button(theme::icon_text(icon::EXPORT, "Exporteren met liedje (.zip)")).clicked() {
                        export_with_audio = Some(true);
                        ui.close();
                    }
                    if ui.button(theme::icon_text(icon::EXPORT, "Exporteren zonder liedje (.padplay)")).clicked() {
                        export_with_audio = Some(false);
                        ui.close();
                    }
                    ui.separator();
                    if ui.button(theme::icon_text(icon::IMPORT, "Cover importeren…")).on_hover_text("Een .padplay, of een cover met liedje (.zip)").clicked() {
                        import = true;
                        ui.close();
                    }
                });
                ui.add_space(6.0);
                ui.add_enabled_ui(can_redo, |ui| {
                    if theme::icon_button(ui, icon::REDO, "Opnieuw (Ctrl+Y)").clicked() {
                        redo = true;
                    }
                });
                ui.add_enabled_ui(can_undo, |ui| {
                    if theme::icon_button(ui, icon::UNDO, "Ongedaan maken (Ctrl+Z)").clicked() {
                        undo = true;
                    }
                });
                if !self.editor.rec_blank && !self.studio_recording() {
                    ui.add_space(6.0);
                    self.part_menu(ui);
                }
                if self.editor.sub == StudioTab::Light {
                    ui.add_space(6.0);
                    self.autoshow_button(ui, now);
                }
            });
        });
        theme::hairline(ui);
        ui.add_space(12.0);
        if let Some(s) = go {
            self.set_studio_tab(s);
        }
        if undo {
            self.studio_undo();
        }
        if redo {
            self.studio_redo();
        }
        if let Some(with_audio) = export_with_audio {
            self.export_cover(with_audio);
        }
        if import && let Some(p) = super::dialog::open("Cover openen", &[("PadPlay-cover", &["padplay", "zip"])]) {
            self.import_cover(&p);
        }
        // Alles wat in dit beeldje aan de indeling verandert, wordt één stap om ongedaan te maken.
        let before = self.game.song.as_ref().map(|s| s.map.clone());
        self.load_recording_draft();
        match self.editor.sub {
            StudioTab::Light => {
                self.focus_press();
                self.light_view(ui, now);
                self.unfocus_press();
            }
            StudioTab::Arrange => {
                self.studio_frame = None;
                self.studio_events.clear();
                self.arrange_view(ui, now);
            }
            StudioTab::Record => self.record_view(ui, now),
            StudioTab::Drums => self.drums_view(ui, now),
        }
        let after_changed = match (&before, &self.game.song) {
            (Some(b), Some(s)) => *b != s.map,
            _ => false,
        };
        let dragging = ui.input(|i| i.pointer.any_down());
        match before {
            Some(b) if after_changed => self.editor.history.record_frame(b, dragging),
            _ if !dragging => self.editor.history.changing = false,
            _ => {}
        }
    }

    /// Naar een ander onderdeel van de Studio (ook vanuit de zijbalk). Een lopende opname stopt.
    pub(super) fn set_studio_tab(&mut self, sub: StudioTab) {
        if sub == self.editor.sub {
            return;
        }
        let now = self.now();
        self.studio_stop(now);
        if let Some(a) = &self.game.audio {
            a.stop_all();
        }
        self.editor.rec_blank = false;
        self.editor.sub = sub;
    }

    /// Is er één druk gekozen, dan bewerkt alles hierna alleen het licht van die druk (tot
    /// `unfocus_press`). Past de druk niet meer bij de gekozen pad, dan geldt weer elke druk.
    pub(super) fn focus_press(&mut self) {
        // Bij Licht horen de drums gewoon bij de pads.
        if self.editor.sub == StudioTab::Light
            && let Some(s) = self.game.song.as_mut().filter(|s| !s.map.drums_lent())
        {
            s.map.lend_drums(self.editor.page);
        }
        let Some(i) = self.editor.press else {
            self.unfocus_only();
            return;
        };
        let groups = self.selected_groups();
        let ok = self.editor.sub == StudioTab::Light && matches!(groups.as_slice(), [g] if self.editor.sel_pads.len() == 1 && self.game.song.as_mut().is_some_and(|s| s.map.focus_press(i, *g)));
        if !ok {
            self.unfocus_only();
            self.editor.press = None;
        }
    }

    fn unfocus_only(&mut self) {
        if let Some(s) = self.game.song.as_mut() {
            s.map.unfocus_press();
        }
    }

    /// De cover weer zoals hij bewaard wordt. Geeft of er iets anders stond.
    pub(super) fn unfocus_press(&mut self) -> bool {
        let Some(s) = self.game.song.as_mut() else { return false };
        let focused = s.map.unfocus_press().is_some();
        s.map.take_back_drums().is_some() || focused
    }

    /// Het licht van druk `i` van de gekozen pad gaan bewerken (None = elke druk), en hem laten
    /// zien en horen.
    pub(super) fn choose_press(&mut self, press: Option<usize>, now: f64) {
        self.editor.press = press;
        self.editor.layer = 0;
        self.focus_press();
        let Some(i) = self.editor.press else { return };
        if let Some((c, r)) = self.editor.sel_pads.first().and_then(|p| p.grid_pos()) {
            self.editor.pad_presses[r as usize * 8 + c as usize] = now;
        }
        self.preview_selection(now);
        if let Some((a, b, last)) = self.game.play_like_playing(i, now) {
            self.editor.studio_cursor = Some((i, last + 1));
            self.editor.audio_preview = Some((a, b, now));
        }
    }

    pub(super) fn save_map(&mut self) {
        if let Some(s) = &mut self.game.song {
            let focus = s.map.unfocus_press();
            let lent = s.map.take_back_drums();
            s.map.edited = true;
            // Een knop die weer een stukje kreeg: zijn bewaarde lichten terug.
            s.map.restore_kept_lights();
            // Gebruikte tekeningen gaan met de cover mee.
            s.map.keep_drawings(&self.cfg.drawings);
            map::save(&s.key, &s.map);
            if let Some(page) = lent {
                s.map.lend_drums(page);
            }
            if let Some((i, g)) = focus {
                s.map.focus_press(i, g);
            }
        }
    }

    pub(super) fn preview(&mut self, start: f64, end: f64) {
        if let Some(a) = &self.game.audio {
            a.play_seconds(start, end, true);
        }
        self.editor.audio_preview = Some((start, end, self.now()));
    }

    // =====================================================================
    // Licht
    // =====================================================================

    fn light_view(&mut self, ui: &mut egui::Ui, now: f64) {
        // Drukken op de echte Launchpad = pad kiezen en voorbeeld.
        let events = std::mem::take(&mut self.studio_events);
        for ev in events.into_iter().filter(|e| e.pressed) {
            self.studio_press(ev.pad, false, now);
        }
        // Indeling: de Launchpad in het midden met links de pad en zijn lichtlagen en rechts de
        // instellingen van de gekozen laag; daaronder de tijdlijn van de lichten van de gekozen pad.
        // De presets staan in de browser links.
        let avail = ui.available_size();
        let gap = 16.0;
        // Smalle ruimte (brede browser, laptop): eerst de zijkolommen smaller, dan de Launchpad
        // kleiner; alles blijft binnen het werkvlak, zodat de randknoppen nooit onder een kolom vallen.
        let side_min = (avail.x * 0.26).clamp(170.0, 240.0);
        // Ruimte onder de Launchpad voor de paginaknoppen.
        let below_grid = 56.0;
        let timeline_h = self.timeline_height(ui.ctx());
        let grid = (avail.y - timeline_h - gap - below_grid).min(avail.x - 2.0 * side_min - 2.0 * gap).clamp(160.0, 560.0);
        let top_h = (avail.y - timeline_h - gap).max(grid + below_grid);
        let side_w = ((avail.x - grid - 2.0 * gap) / 2.0).max(120.0);
        let origin = ui.cursor().min;
        let left_rect = Rect::from_min_size(origin, Vec2::new(side_w, top_h));
        let grid_rect = Rect::from_min_size(origin + Vec2::new(side_w + gap, 0.0), Vec2::new(grid, top_h));
        let right_rect = Rect::from_min_size(origin + Vec2::new(side_w + gap + grid + gap, 0.0), Vec2::new(side_w, top_h));
        ui.allocate_rect(Rect::from_min_size(origin, Vec2::new(avail.x, top_h)), Sense::hover());
        let column = |ui: &mut egui::Ui, r: Rect, id: &str| {
            let clip = r.intersect(ui.clip_rect());
            let mut c = ui.new_child(egui::UiBuilder::new().max_rect(r).layout(egui::Layout::top_down(egui::Align::Min)).id_salt(id));
            c.set_clip_rect(clip);
            c
        };
        let mut center = column(ui, grid_rect, "studio_center");
        self.studio_grid(&mut center, grid, now);
        let mut left = column(ui, left_rect, "studio_left");
        let mut right = column(ui, right_rect, "studio_right");
        egui::ScrollArea::vertical().id_salt("studio_inspector").auto_shrink([false, false]).max_height(top_h).show(&mut left, |l| {
            egui::ScrollArea::vertical().id_salt("studio_layer").auto_shrink([false, false]).max_height(top_h).show(&mut right, |r| {
                self.inspector(l, r, now);
            });
        });
        ui.add_space(gap);
        self.light_timeline(ui, now);
    }

    /// Wat de echte Launchpad in de Studio toont. Standaard leeg: alleen pads met een eigen kleur
    /// (`own`), wat de weergave er zelf bij zet (`extra`) en de lichteffecten. De knoppen rechts en
    /// boven zoals op het scherm. Met "indeling op de Launchpad" gewoon het scherm.
    pub(super) fn studio_device(&mut self, screen: &Frame, page: u8, own: bool, extra: &[(Pad, Rgb)], now: f64) -> Frame {
        if self.cfg.game.device_layout {
            return screen.clone();
        }
        let mut f = Frame::default();
        if own && let Some(s) = &self.game.song {
            for (_, g) in s.map.groups_on_page(page) {
                if g.color != map::PLAIN {
                    f.set(g.pad, g.color.scale(0.3));
                }
            }
        }
        for (p, c) in extra {
            f.set(*p, *c);
        }
        self.editor.fx_engine.render(&mut f, now, None);
        for p in edge::all() {
            f.set(p, screen.get(p));
        }
        f
    }

    /// Groepen (pads met een stukje) die nu geselecteerd zijn.
    pub(super) fn selected_groups(&self) -> Vec<usize> {
        let Some(s) = &self.game.song else { return Vec::new() };
        let page = self.editor.page;
        self.editor.sel_pads.iter().filter_map(|p| s.map.group_at(page, *p)).collect()
    }

    fn studio_press(&mut self, pad: Pad, ctrl: bool, now: f64) {
        let Some(s) = &self.game.song else { return };
        // Randknop: kiezen voor het randlicht (Ctrl+klik = meer knoppen).
        if let Some(slot) = edge::slot(pad) {
            self.editor.edge_presses[slot] = now;
            self.editor.sel_pads.clear();
            if ctrl {
                if let Some(k) = self.editor.sel_edges.iter().position(|p| *p == pad) {
                    self.editor.sel_edges.remove(k);
                } else {
                    self.editor.sel_edges.push(pad);
                }
            } else {
                self.editor.sel_edges = vec![pad];
            }
            return;
        }
        let Some((c, r)) = pad.grid_pos() else { return };
        self.editor.pad_presses[r as usize * 8 + c as usize] = now;
        self.editor.sel_edges.clear();
        if ctrl {
            if let Some(k) = self.editor.sel_pads.iter().position(|p| *p == pad) {
                self.editor.sel_pads.remove(k);
            } else {
                self.editor.sel_pads.push(pad);
            }
        } else if self.editor.sel_pads.first() != Some(&pad) || self.editor.sel_pads.len() != 1 {
            self.editor.sel_pads = vec![pad];
        }
        let Some(g) = s.map.group_at(self.editor.page, pad) else { return };
        // Een drum: zijn eigen klank en licht.
        if let Some(k) = s.map.lent_drum(g) {
            let grp = &s.map.groups[g];
            self.editor.fx_engine.start_drum(&grp.lights, pad, now, 1.0, grp.light_order);
            self.editor.press = None;
            self.game.play_kit_sound(k, 0.9);
            return;
        }
        let pick = self.editor.press.and_then(|i| next_press(&s.map, g, i)).or_else(|| studio_pick(&s.map, g, self.editor.studio_cursor));
        let (layers, order) = s.map.press_lights(pick.unwrap_or(usize::MAX), g);
        self.editor.fx_engine.trigger_ordered(layers, pad, now, 1.0, order);
        // Bewerk je per druk, dan gaat de keuze mee met het stukje dat je nu hoort.
        if self.editor.press.is_some() {
            self.editor.press = pick;
            self.focus_press();
        }
        if let Some(i) = pick
            && let Some((a, b, last)) = self.game.play_like_playing(i, now)
        {
            self.editor.studio_cursor = Some((i, last + 1));
            self.editor.audio_preview = Some((a, b, now));
        }
    }

    fn studio_grid(&mut self, ui: &mut egui::Ui, size: f32, now: f64) {
        let Some(s) = self.game.song.as_ref() else { return };
        let m = &s.map;
        self.editor.page = self.editor.page.min(m.pages.saturating_sub(1));
        let page = self.editor.page;
        let mut frame = Frame::default();
        for (_, g) in m.groups_on_page(page) {
            let sel = self.editor.sel_pads.contains(&g.pad);
            frame.set(g.pad, g.color.scale(if sel { 0.55 } else { 0.2 }));
        }
        self.editor.fx_engine.render(&mut frame, now, None);
        // Randknoppen: hun eigen randlicht (of zwak, zodat je ziet dat je ze kunt kiezen).
        let pad_edges = self.editor.fx_engine.edge_light(now, m.edge.spill);
        LightEngine::add_edge_light(&mut frame, &pad_edges);
        let ectx = self.studio_edge_ctx(now);
        m.edge.draw_under(&mut frame, &ectx, &pad_edges);
        let mut sel = self.editor.sel_pads.clone();
        sel.extend(self.editor.sel_edges.iter().copied());
        // Slepen: een preset uit de lijst, of de stijl van een andere pad.
        let ctx = ui.ctx().clone();
        let preset_drag = egui::DragAndDrop::has_payload_of_type::<PresetDrag>(&ctx) || egui::DragAndDrop::has_payload_of_type::<ColorDrag>(&ctx);
        let edge_drag = egui::DragAndDrop::has_payload_of_type::<super::edge_panel::EdgeDrag>(&ctx);
        let pad_drag = self.editor.pad_state.drag_from.filter(|f| self.editor.grid_hover.is_some_and(|h| h != *f));
        let hover_target = self.editor.grid_hover.filter(|h| m.group_at(page, *h).is_some());
        let drop_target = if edge_drag {
            // Op een randknop: dat randlicht. Op een pad: een randlaag die die pad start.
            self.editor.grid_hover.filter(|h| edge::is_edge(*h)).or(hover_target)
        } else if preset_drag || pad_drag.is_some() {
            hover_target
        } else {
            None
        };
        let names: Vec<(Pad, String)> = m.kit.iter().flat_map(|k| k.shown_pads()).map(|(_, p)| (p.pad, p.name.clone())).collect();
        let name = |p: Pad| names.iter().find(|n| n.0 == p).map(|n| n.1.clone());
        let opts = PadOptions { selected: &sel, drop_target, pad_name: Some(&name), ..Default::default() };
        let r = pad_view::launchpad(ui, &frame, size, &mut self.editor.pad_state, &opts);
        self.studio_frame = Some(self.studio_device(&frame, page, true, &[], now));
        self.editor.grid_hover = r.hovered;
        let ctrl = ui.input(|i| i.modifiers.command || i.modifiers.shift);
        // Alleen de eerste druk telt (over de pads schuiven = slepen, niet kiezen).
        let origin = self.editor.pad_state.drag_from;
        for p in r.pressed {
            if origin.is_none_or(|o| o == p) {
                self.studio_press(p, ctrl, now);
            }
        }
        if let Some((from, to)) = r.dragged {
            self.drop_style_on_pad(from, to, now);
        }
        if preset_drag
            && ui.input(|i| i.pointer.any_released())
            && let Some(pad) = r.hovered
            && let Some(d) = egui::DragAndDrop::take_payload::<PresetDrag>(&ctx)
        {
            self.drop_preset_on_pad((*d).clone(), pad, now);
        }
        if preset_drag
            && ui.input(|i| i.pointer.any_released())
            && let Some(pad) = r.hovered
            && let Some(d) = egui::DragAndDrop::take_payload::<ColorDrag>(&ctx)
        {
            self.drop_colors_on_pad(&d.0, pad, now);
        }
        // Een randpreset op één randknop.
        if edge_drag
            && ui.input(|i| i.pointer.any_released())
            && let Some(pad) = r.hovered.filter(|p| edge::is_edge(*p))
            && let Some(d) = egui::DragAndDrop::take_payload::<super::edge_panel::EdgeDrag>(&ctx)
        {
            self.set_edge_looks(d.0, &[pad]);
            // Meteen kiezen, zodat kleur, snelheid en blijven ernaast te veranderen zijn.
            self.editor.sel_pads.clear();
            self.editor.sel_edges = vec![pad];
            if let Some(s) = edge::slot(pad) {
                self.editor.edge_presses[s] = now;
            }
            self.toast_good(format!("Randlicht op {}", pad_view::edge_name(pad)));
        }
        // Een randpreset op een pad: als extra lichtlaag van die pad.
        if edge_drag
            && ui.input(|i| i.pointer.any_released())
            && let Some(pad) = r.hovered.filter(|p| !edge::is_edge(*p))
            && let Some(d) = egui::DragAndDrop::take_payload::<super::edge_panel::EdgeDrag>(&ctx)
        {
            self.add_edge_layer_on_pad(&d.0, pad, now);
        }
        // Rechtsklik: snelmenu voor de pad (of de hele selectie als die pad erbij hoort).
        if let Some(p) = r.secondary {
            self.editor.menu_pad = Some(p);
            if p.is_grid() && !self.editor.sel_pads.contains(&p) {
                self.editor.sel_pads = vec![p];
            }
        }
        if let Some(resp) = &r.response {
            let info = if self.editor.menu_pad.is_some_and(|p| p.is_grid()) { self.pad_menu_info() } else { None };
            let mut act: Option<PadAction> = None;
            if let Some(info) = info {
                // Open laten bij klikken in het menu: zo kies je kleur, neon en duur na elkaar.
                egui::Popup::context_menu(resp).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show(|ui| pad_menu(ui, &info, &mut act));
            }
            if let Some(a) = act {
                self.apply_pad_action(a, now);
            }
        }
        ui.add_space(8.0);
        // Pagina's en selectie.
        let pages = self.game.song.as_ref().map(|s| s.map.pages).unwrap_or(1);
        ui.horizontal(|ui| {
            if pages > 1 {
                let names: Vec<String> = (1..=pages).map(|p| format!("{p}")).collect();
                let refs: Vec<&str> = names.iter().map(|s| s.as_str()).collect();
                if let Some(i) = theme::segmented(ui, &refs, self.editor.page as usize, &[]) {
                    self.editor.page = i as u8;
                    self.editor.sel_pads.clear();
                }
            }
            // Meer drumsets: welke je hier ziet.
            if let Some(kit) = self.game.song.as_mut().and_then(|s| s.map.kit.as_mut()).filter(|k| k.sets.len() > 1) {
                ui.label(theme::small_label("Drums"));
                let short: Vec<&str> = kit.sets.iter().map(|s| s.name.rsplit(' ').next().unwrap_or(&s.name)).collect();
                let tips: Vec<&str> = kit.sets.iter().map(|s| s.name.as_str()).collect();
                if let Some(i) = theme::segmented(ui, &short, kit.shown.0, &tips) {
                    kit.shown = Shown(i);
                    self.editor.sel_pads.clear();
                }
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if !self.editor.sel_pads.is_empty() && theme::icon_button(ui, icon::CLOSE, "Selectie wissen").clicked() {
                    self.editor.sel_pads.clear();
                }
                if theme::icon_button(ui, icon::GRID, "Alle pads op deze pagina selecteren").clicked()
                    && let Some(s) = &self.game.song
                {
                    self.editor.sel_pads = s.map.groups_on_page(self.editor.page).map(|(_, g)| g.pad).collect();
                }
                // Kleurthema voor het hele liedje.
                let r = theme::icon_button(ui, icon::PALETTE, "Kleuren voor het hele liedje");
                let mut pick: Option<usize> = None;
                let mut one: Option<Rgb> = None;
                let mut no_lights = false;
                egui::Popup::menu(&r).show(|ui| {
                    ui.set_min_width(220.0);
                    ui.label(theme::overline("Alles één kleur"));
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = Vec2::new(4.0, 4.0);
                        ui.set_max_width(220.0);
                        for c in ONE_COLORS {
                            if theme::swatch(ui, theme::led(c), false, 20.0).clicked() {
                                one = Some(c);
                                ui.close();
                            }
                        }
                    });
                    ui.add_space(4.0);
                    if ui.add(egui::Button::new("Alle lichteffecten weg").frame(false)).on_hover_text("Alleen de padkleuren blijven over").clicked() {
                        no_lights = true;
                        ui.close();
                    }
                    ui.separator();
                    ui.label(theme::overline("Kleurthema"));
                    for (i, (name, colors)) in crate::device::color::COLOR_THEMES.iter().enumerate() {
                        let resp = ui.horizontal(|ui| {
                            for c in colors {
                                let (sw, _) = ui.allocate_exact_size(Vec2::splat(14.0), Sense::hover());
                                ui.painter().circle_filled(sw.center(), 6.0, theme::led(*c));
                            }
                            ui.add_space(4.0);
                            ui.add(egui::Button::new(*name).frame(false))
                        });
                        if resp.inner.clicked() {
                            pick = Some(i);
                            ui.close();
                        }
                    }
                });
                if let Some(i) = pick
                    && self.game.song.is_some()
                {
                    let (name, colors) = crate::device::color::COLOR_THEMES[i];
                    self.studio_undoable(|a| {
                        if let Some(s) = a.game.song.as_mut() {
                            s.map.apply_color_theme(&colors);
                        }
                    });
                    self.save_map();
                    self.toast_good(format!("Kleurthema: {name}"));
                }
                if let Some(c) = one
                    && self.game.song.is_some()
                {
                    self.studio_undoable(|a| {
                        if let Some(s) = a.game.song.as_mut() {
                            s.map.apply_color_theme(&[c]);
                        }
                    });
                    self.save_map();
                    self.toast_good("Alle pads hebben nu dezelfde kleur");
                }
                if no_lights && self.game.song.is_some() {
                    self.studio_undoable(|a| {
                        if let Some(s) = a.game.song.as_mut() {
                            s.map.clear_all_lights();
                        }
                    });
                    self.save_map();
                    self.toast_good("Alle lichteffecten weggehaald");
                }
            });
        });
    }

    /// Preset op een pad laten vallen. Hoort de pad bij de selectie, dan krijgt de hele selectie hem.
    fn drop_preset_on_pad(&mut self, d: PresetDrag, pad: Pad, now: f64) {
        let page = self.editor.page;
        let layer = self.editor.layer;
        let Some(s) = self.game.song.as_mut() else { return };
        let Some(g) = s.map.group_at(page, pad) else { return };
        let targets: Vec<usize> = if self.editor.sel_pads.contains(&pad) {
            self.editor.sel_pads.iter().filter_map(|p| s.map.group_at(page, *p)).collect()
        } else {
            self.editor.sel_pads = vec![pad];
            vec![g]
        };
        let many = targets.len();
        for t in targets {
            let col = s.map.groups[t].color;
            d.apply(&mut s.map.groups[t].lights, layer, col);
            if let Some(order) = d.order {
                s.map.groups[t].light_order = order;
            }
            // Bij één druk blijft de kleur van de pad zelf zoals hij is.
            if let Some(c) = d.pad_color()
                && !s.map.press_focused()
            {
                s.map.set_group_color(t, c);
            }
        }
        self.save_map();
        if many > 1 {
            self.toast_info(format!("Preset op {many} gekozen pads gezet · Ctrl+Z zet het terug"));
        }
        self.preview_selection(now);
    }

    /// Kleuren op een pad gesleept (of op de gekozen pads als die pad erbij hoort): alle lichtlagen
    /// krijgen deze kleuren, het effect zelf blijft.
    fn drop_colors_on_pad(&mut self, colors: &[Rgb], pad: Pad, now: f64) {
        let page = self.editor.page;
        let Some(s) = self.game.song.as_mut() else { return };
        let Some(g) = s.map.group_at(page, pad) else { return };
        let targets: Vec<usize> = if self.editor.sel_pads.contains(&pad) {
            self.editor.sel_pads.iter().filter_map(|p| s.map.group_at(page, *p)).collect()
        } else {
            self.editor.sel_pads = vec![pad];
            vec![g]
        };
        let n = targets.len();
        let lit = targets.iter().any(|&t| !s.map.groups[t].lights.is_empty());
        for t in targets {
            recolor_layers(&mut s.map.groups[t].lights, colors);
        }
        self.save_map();
        if !lit {
            self.toast_info("Deze pad heeft nog geen licht om te kleuren");
        } else if n > 1 {
            self.toast_info(format!("Kleuren op {n} pads gezet · Ctrl+Z zet het terug"));
        }
        self.preview_selection(now);
    }

    /// Randpreset op een pad gesleept: komt er als laag bij (de andere lagen blijven staan).
    pub(super) fn add_edge_layer_on_pad(&mut self, look: &crate::lights::edge::EdgeLook, pad: Pad, now: f64) {
        let page = self.editor.page;
        let Some(s) = self.game.song.as_mut() else { return };
        let Some(g) = s.map.group_at(page, pad) else {
            self.toast_info(format!("Pad {} heeft nog geen stukje om licht aan te geven", pad_view::pad_name(pad)));
            return;
        };
        let targets: Vec<usize> = if self.editor.sel_pads.contains(&pad) {
            self.editor.sel_pads.iter().filter_map(|p| s.map.group_at(page, *p)).collect()
        } else {
            self.editor.sel_pads = vec![pad];
            vec![g]
        };
        let d = edge_layer_drag(look);
        for &t in &targets {
            let group = &mut s.map.groups[t];
            let at = group.lights.len();
            d.insert_at(&mut group.lights, at, group.color);
        }
        self.editor.layer = s.map.groups[g].lights.len() - 1;
        self.editor.sel_edges.clear();
        self.save_map();
        self.preview_selection(now);
        self.toast_good(format!("Randlicht als laag op {}", pad_view::pad_name(pad)));
    }

    /// Pad naar pad slepen: kleur en lichteffect gaan mee.
    fn drop_style_on_pad(&mut self, from: Pad, to: Pad, now: f64) {
        let page = self.editor.page;
        let Some(s) = self.game.song.as_mut() else { return };
        let (Some(a), Some(b)) = (s.map.group_at(page, from), s.map.group_at(page, to)) else { return };
        s.map.copy_style(a, &[b]);
        self.editor.sel_pads = vec![to];
        self.save_map();
        self.preview_selection(now);
        self.toast_info(format!("Stijl van {} naar {}", pad_view::pad_name(from), pad_view::pad_name(to)));
    }

    /// Wat het rechtsklikmenu over de gekozen pads moet weten (None = geen pad met een stukje).
    fn pad_menu_info(&self) -> Option<PadMenuInfo> {
        let groups = self.selected_groups();
        let s = self.game.song.as_ref()?;
        let &first = groups.first()?;
        let g = &s.map.groups[first];
        let fx = g.lights.get(self.editor.layer.min(g.lights.len().saturating_sub(1)));
        let (title, sub) = if groups.len() == 1 {
            let n = s.map.slices.iter().filter(|sl| sl.group == first).count();
            (format!("Pad {}", pad_view::pad_name(g.pad)), format!("{n} stukje{}", if n == 1 { "" } else { "s" }))
        } else {
            (format!("{} pads", groups.len()), "samen".to_string())
        };
        Some(PadMenuInfo {
            title,
            sub,
            multi: groups.len() > 1,
            neon: fx.is_some_and(|f| f.neon),
            length: fx.map(|f| f.length).unwrap_or(0.0),
            shape: fx.map(|f| f.shape),
            can_paste: self.editor.clip.is_some(),
            mine: self.cfg.user_presets.iter().map(|u| (u.name.clone(), u.fx)).collect(),
        })
    }

    /// Een keuze uit het rechtsklikmenu uitvoeren op de gekozen pads.
    fn apply_pad_action(&mut self, act: PadAction, now: f64) {
        let groups = self.selected_groups();
        if groups.is_empty() {
            return;
        }
        let page = self.editor.page;
        let layer = self.editor.layer;
        match act {
            PadAction::Preview => {
                self.preview_selection(now);
                return;
            }
            PadAction::Copy => {
                self.studio_copy_style();
                return;
            }
            PadAction::Paste => {
                self.studio_paste_style(None);
                return;
            }
            PadAction::ClearFx => {
                self.studio_clear_fx();
                return;
            }
            PadAction::Designer => {
                self.open_designer_for_selection();
                return;
            }
            PadAction::Draw => {
                self.open_drawer_for_selection();
                return;
            }
            _ => {}
        }
        let Some(song) = self.game.song.as_mut() else { return };
        if matches!(act, PadAction::Continue(_) | PadAction::Chop(_)) && groups.iter().any(|&g| song.map.lent_drum(g).is_some()) {
            self.toast_info("Dit kan alleen met pads van het liedje, niet met drums");
            return;
        }
        let m = &mut song.map;
        // Lagen van een pad; zonder effect komt er een gloed bij, zodat de keuze iets doet.
        fn ensure_layer(m: &mut SongMap, g: usize) {
            if m.groups[g].lights.is_empty() {
                let c = m.groups[g].color;
                m.groups[g].lights.push(LightFx::new(Shape::Glow, c));
            }
        }
        let mut structure = false;
        match act {
            PadAction::Color(c) | PadAction::NeonColor(c) => {
                for &g in &groups {
                    if !m.press_focused() {
                        m.set_group_color(g, c);
                    }
                    for fx in m.groups[g].lights.iter_mut() {
                        fx.color = c;
                    }
                    if matches!(act, PadAction::NeonColor(_)) {
                        ensure_layer(m, g);
                        for fx in m.groups[g].lights.iter_mut() {
                            fx.neon = true;
                        }
                    }
                }
                self.cfg.recent_colors.retain(|x| *x != c);
                self.cfg.recent_colors.insert(0, c);
                self.cfg.recent_colors.truncate(12);
            }
            PadAction::Spread | PadAction::Shuffle => {
                // Eén pad gekozen: de hele pagina. Op volgorde van de grid (rij na rij).
                let mut targets: Vec<usize> = if groups.len() > 1 { groups.clone() } else { m.groups_on_page(page).map(|(g, _)| g).collect() };
                targets.sort_by_key(|&g| m.groups[g].pad.grid_pos().map(|(c, r)| (r, c)).unwrap_or((9, 9)));
                let n = targets.len().max(1);
                let mut last: Option<usize> = None;
                for (k, &g) in targets.iter().enumerate() {
                    let c = if matches!(act, PadAction::Spread) {
                        Rgb::hsv(k as f32 / n as f32 * 0.9, 1.0, 1.0)
                    } else {
                        // Willekeurig uit de snelle kleuren (zonder wit), nooit twee keer dezelfde na elkaar.
                        let mut i = self.editor.rng.below(QUICK_COLORS.len() - 1);
                        if Some(i) == last {
                            i = (i + 1) % (QUICK_COLORS.len() - 1);
                        }
                        last = Some(i);
                        QUICK_COLORS[i]
                    };
                    m.set_group_color(g, c);
                    for fx in m.groups[g].lights.iter_mut() {
                        fx.color = c;
                    }
                }
            }
            PadAction::Neon(on) => {
                for &g in &groups {
                    if on {
                        ensure_layer(m, g);
                    }
                    for fx in m.groups[g].lights.iter_mut() {
                        fx.neon = on;
                    }
                }
            }
            PadAction::Length(len) => {
                for &g in &groups {
                    if len > 0.0 {
                        ensure_layer(m, g);
                    }
                    for fx in m.groups[g].lights.iter_mut() {
                        fx.length = len;
                    }
                }
            }
            PadAction::Shape(shape) => {
                for &g in &groups {
                    ensure_layer(m, g);
                    let lights = &mut m.groups[g].lights;
                    let l = layer.min(lights.len() - 1);
                    lights[l].shape = shape;
                }
            }
            PadAction::Continue(n) => {
                let Some(&g) = groups.first() else { return };
                let (moved, _) = m.continue_on_pad(g, n);
                if moved == 0 {
                    self.toast_info("Daarna komt er niets meer om op deze pad te zetten");
                    return;
                }
                structure = true;
                self.toast_good(format!("{moved} {} nu ook op deze pad: druk er een paar keer op en het liedje gaat verder", if moved == 1 { "stukje staat" } else { "stukjes staan" }));
            }
            PadAction::Preset(fx) => {
                for &g in &groups {
                    let lights = &mut m.groups[g].lights;
                    if layer < lights.len() {
                        lights[layer] = fx;
                    } else {
                        lights.push(fx);
                    }
                }
            }
            PadAction::Chop(step) => {
                let mut extra = 0;
                // Hakken maakt geen nieuwe groepen, dus de nummers blijven kloppen.
                for &g in &groups {
                    extra += m.chop_group(g, &song.analysis, step as f64);
                }
                if extra == 0 {
                    self.toast_info("Deze stukjes zijn al zo kort als een tel");
                    return;
                }
                structure = true;
                self.editor.press = None;
                self.toast_good(format!("{extra} extra tikken op dezelfde pad"));
            }
            PadAction::Preview | PadAction::Copy | PadAction::Paste | PadAction::ClearFx | PadAction::Designer | PadAction::Draw => {}
        }
        self.save_map();
        if structure {
            self.game.reset();
        } else {
            self.preview_selection(now);
        }
    }

    /// Een wijziging van buiten de Studio-weergave (sneltoets) als één stap ongedaan te maken.
    pub(super) fn studio_undoable(&mut self, f: impl FnOnce(&mut Self)) {
        self.sync_history();
        // De stappen bewaren altijd de gewone cover; daarbinnen geldt de gekozen druk.
        let outer = self.unfocus_press();
        let before = self.game.song.as_ref().map(|s| s.map.clone());
        if self.tab == super::Tab::Studio {
            self.focus_press();
        }
        f(self);
        self.unfocus_press();
        if let (Some(b), Some(s)) = (before, &self.game.song)
            && b != s.map
        {
            self.editor.history.record(b);
        }
        if outer {
            self.focus_press();
        }
    }

    /// De geschiedenis hoort bij één liedje en één cover: bij een wissel begint ze opnieuw, zodat
    /// Ctrl+Z nooit de indeling van een ander liedje of een andere cover terugzet.
    pub(super) fn sync_history(&mut self) {
        let owner = self.game.song.as_ref().map(|s| (s.key.clone(), self.versions.active));
        self.editor.history.own(owner);
    }

    /// Ctrl+A: alle pads op deze pagina kiezen.
    pub(super) fn studio_select_all(&mut self) {
        if self.editor.sub != StudioTab::Light {
            return;
        }
        if let Some(s) = &self.game.song {
            self.editor.sel_pads = s.map.groups_on_page(self.editor.page).map(|(_, g)| g.pad).collect();
            self.editor.sel_edges.clear();
        }
    }

    /// Delete: lichteffecten van de gekozen pads weghalen.
    pub(super) fn studio_clear_fx(&mut self) {
        if self.editor.sub != StudioTab::Light {
            return;
        }
        let groups = self.selected_groups();
        if groups.is_empty() {
            return;
        }
        let mut cleared = 0;
        if let Some(s) = self.game.song.as_mut() {
            for g in groups {
                if !s.map.groups[g].lights.is_empty() {
                    cleared += 1;
                }
                s.map.groups[g].lights.clear();
            }
        }
        if cleared > 0 {
            self.toast_info(format!("Lichten van {cleared} {} weggehaald · Ctrl+Z zet ze terug", if cleared == 1 { "pad" } else { "pads" }));
        }
        self.editor.layer = 0;
        self.save_map();
    }

    /// Ctrl+C: kleur + effect van de gekozen pad onthouden.
    pub(super) fn studio_copy_style(&mut self) {
        let groups = self.selected_groups();
        let Some(s) = &self.game.song else { return };
        let Some(&g) = groups.first() else { return };
        let grp = &s.map.groups[g];
        let (lights, order) = s.map.press_lights(self.editor.press.unwrap_or(usize::MAX), g);
        let clip = StyleClip { padplay_style: 1, color: grp.color, lights: lights.to_vec(), order, glow: grp.glow };
        // Ook op het klembord: zo komt Ctrl+V altijd binnen, ook in een ander liedje.
        if let Ok(text) = serde_json::to_string(&clip) {
            self.ctx.copy_text(text);
        }
        self.editor.clip = Some(clip);
        self.toast_info("Stijl gekopieerd");
    }

    /// Ctrl+V: gekopieerde kleur + effect op de gekozen pads zetten. `text` = inhoud van het klembord.
    pub(super) fn studio_paste_style(&mut self, text: Option<&str>) {
        let groups = self.selected_groups();
        if let Some(clip) = text.and_then(|t| serde_json::from_str::<StyleClip>(t.trim()).ok()).filter(|c| c.padplay_style == 1) {
            self.editor.clip = Some(clip);
        }
        let Some(clip) = &self.editor.clip else {
            self.toast_info("Kopieer eerst een pad met Ctrl+C");
            return;
        };
        if groups.is_empty() {
            return;
        }
        if let Some(s) = self.game.song.as_mut() {
            if s.map.press_focused() {
                // Eén druk: alleen het licht, de pad zelf blijft gelijk.
                for &g in &groups {
                    s.map.groups[g].lights = clip.lights.clone();
                    s.map.groups[g].light_order = clip.order;
                }
            } else {
                s.map.paste_style(clip.color, &clip.lights, clip.order, &groups);
                for &g in &groups {
                    s.map.groups[g].glow = clip.glow;
                }
            }
        }
        self.save_map();
        let now = self.now();
        self.preview_selection(now);
    }

    /// Links: de gekozen pad(s), padkleur en lichtlagen. Rechts (`right`): de gekozen laag.
    fn inspector(&mut self, ui: &mut egui::Ui, right: &mut egui::Ui, now: f64) {
        if self.editor.sel_pads.is_empty() && !self.editor.sel_edges.is_empty() {
            self.edge_inspector(ui);
            return;
        }
        let groups = self.selected_groups();
        theme::fit_sliders(ui);
        theme::fit_sliders(right);
        if self.game.song.as_ref().is_some_and(|s| groups.first().and_then(|&g| s.map.groups.get(g)).is_some_and(|g| g.lights.is_empty())) {
            theme::card(right, |ui| {
                ui.set_width(ui.available_width());
                ui.label(theme::strong("Lichteffect"));
                ui.label(theme::small_label("Sleep een preset op de pad of voeg links een laag toe"));
            });
        }
        let Some(&primary) = groups.first() else {
            theme::card(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.label(theme::strong(if self.editor.sel_pads.is_empty() { "Kies een pad" } else { "Lege pad" }));
                    theme::info(ui, "Klik = kiezen · Ctrl+klik = meer pads · Ctrl+A = alle\nKlik een knop boven of rechts, of het logo = eigen randlicht\nRechtsklik = snelmenu: kleur, neon, duur, vaker drukken\nSleep een preset naar een pad\nSleep pad → pad = kleur en effect kopiëren\nCtrl+C / Ctrl+V = stijl kopiëren en plakken\nDelete = effect weg · alles wordt vanzelf bewaard\nOp je echte Launchpad branden alleen pads met een eigen kleur (grijze pads blijven uit)");
                });
            });
            return;
        };
        let recent = self.cfg.recent_colors.clone();
        let mut edit = false;
        let mut remember_color: Option<Rgb> = None;
        let mut preview = false;
        let mut preview_solo = false;
        let mut save_preset: Option<UserPreset> = None;
        let mut favorite = None;
        let mut open_designer = false;
        let mut open_drawer = false;
        let mut drawing_place: Option<(u32, bool)> = None;
        let (mut copy, mut paste) = (false, false);
        let mut press_act: Option<PressAct> = None;
        let has_clip = self.editor.clip.is_some();
        let song_fx = self.game.song.as_ref().map(|s| fx_search::song_effects(&s.map.groups, &groups, pad_view::pad_name)).unwrap_or_default();
        let sources = FxSources { mine: &self.cfg.user_presets, favorites: &self.cfg.light_favorites, drawings: &self.cfg.drawings, edge_mine: &self.cfg.edge_presets, song: &song_fx };
        {
            let Some(song) = self.game.song.as_mut() else { return };
            let analysis = &song.analysis;
            let m = &mut song.map;
            // ---- Kop ----
            let grp = m.groups[primary].clone();
            let n_slices = m.slices.iter().filter(|s| s.group == primary).count();
            let drum = m.lent_drum(primary).and_then(|k| m.kit.as_ref()?.pads.get(k)).map(|p| p.name.clone());
            let section_name = analysis.sections.iter().find(|s| s.label == grp.label).map(|s| s.name.clone()).unwrap_or_default();
            ui.horizontal(|ui| {
                let (r, _) = ui.allocate_exact_size(Vec2::splat(36.0), Sense::hover());
                ui.painter().rect_filled(r, CornerRadius::same(7), theme::led(grp.color));
                ui.vertical(|ui| {
                    if groups.len() == 1 {
                        let title = drum.clone().unwrap_or_else(|| "Pad".to_string());
                        ui.label(theme::strong(format!("{title} {}", pad_view::pad_name(grp.pad))).size(16.0));
                        ui.label(theme::small_label(if drum.is_some() {
                            "Drum die jij speelt".to_string()
                        } else {
                            format!("{section_name} · {n_slices} stukje{}", if n_slices == 1 { "" } else { "s" })
                        }));
                    } else {
                        ui.label(theme::strong(format!("{} pads", groups.len())).size(16.0));
                        ui.label(theme::small_label("samen bewerken"));
                    }
                });
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.add_enabled_ui(has_clip, |ui| {
                        if theme::icon_button(ui, icon::PASTE, "Stijl plakken (Ctrl+V)").clicked() {
                            paste = true;
                        }
                    });
                    if theme::icon_button(ui, icon::COPY, "Kleur + effect kopiëren (Ctrl+C)").clicked() {
                        copy = true;
                    }
                });
            });
            ui.add_space(14.0);

            // ---- Per druk ----
            if groups.len() == 1 && press_picker(ui, m, primary, self.editor.press, &mut press_act) {
                ui.add_space(10.0);
            }

            // ---- Padkleur ----
            // Hoort bij de pad zelf, dus niet bij één druk.
            if !m.press_focused() {
                theme::fold(ui, "insp_color", "Padkleur", &grp.color.to_hex(), true, |ui| {
                    let mut c = grp.color;
                    if color_row(ui, &mut c, &recent) {
                        for &g in &groups {
                            m.set_group_color(g, c);
                        }
                        remember_color = Some(c);
                        edit = true;
                    }
                    // Hoe de padkleur op de Launchpad brandt (tijdens het spelen).
                    if drum.is_some() {
                        return;
                    }
                    ui.add_space(8.0);
                    let mut glow = grp.glow;
                    if glow_picker(ui, &mut glow, grp.color) {
                        for &g in &groups {
                            m.groups[g].glow = glow;
                        }
                        edit = true;
                    }
                });
                ui.add_space(8.0);
            }

            // ---- Kleuren: alleen de kleuren kopiëren en op pads zetten ----
            let own = layers_colors(&m.groups[primary].lights);
            let clip_n = self.editor.colors_clip.len();
            let colors_sum = if clip_n > 0 { format!("{clip_n} gekopieerd") } else { String::new() };
            theme::fold(ui, "insp_colors", "Kleuren", &colors_sum, false, |ui| {
                ui.horizontal(|ui| {
                    ui.label(theme::small_label("In dit licht"));
                    theme::info(ui, "De kleuren die de lichtlagen van deze pad laten zien. Kopieer ze om ze op een andere pad te zetten; het effect zelf gaat niet mee.");
                });
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(3.0, 3.0);
                    for c in &own {
                        if theme::swatch(ui, theme::led(*c), false, 20.0).on_hover_text(format!("{} · klik = bij de gekopieerde kleuren", c.to_hex())).clicked() && !self.editor.colors_clip.contains(c)
                        {
                            self.editor.colors_clip.push(*c);
                        }
                    }
                    if own.is_empty() {
                        ui.label(theme::small_label("nog geen licht"));
                    } else if ui.small_button(theme::icon_text(icon::COPY, "Kopiëren")).on_hover_text("Deze kleuren kopiëren (zonder effect)").clicked() {
                        self.editor.colors_clip = own.clone();
                    }
                });
                ui.add_space(6.0);
                ui.label(theme::small_label("Gekopieerd · klik = aanpassen, sleep = naar een pad"));
                let mut remove = None;
                let mut drag_started = false;
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(3.0, 3.0);
                    for i in 0..self.editor.colors_clip.len() {
                        let c = self.editor.colors_clip[i];
                        let (r, resp) = ui.allocate_exact_size(Vec2::splat(22.0), Sense::click_and_drag());
                        ui.painter().rect_filled(r, CornerRadius::same(4), theme::led(c));
                        ui.painter().rect_stroke(r, CornerRadius::same(4), Stroke::new(1.0, theme::BORDER_STRONG()), egui::StrokeKind::Inside);
                        if resp.drag_started() {
                            drag_started = true;
                        }
                        let resp = resp.on_hover_text(c.to_hex());
                        egui::Popup::from_toggle_button_response(&resp).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
                            ui.set_width(220.0);
                            let mut v = c;
                            if color_row(ui, &mut v, &recent) {
                                self.editor.colors_clip[i] = v;
                            }
                            if ui.button(theme::icon_text(icon::DELETE, "Weghalen")).clicked() {
                                remove = Some(i);
                                ui.close();
                            }
                        });
                    }
                    if self.editor.colors_clip.len() < crate::lights::drawing::MAX_COLORS && theme::icon_button_sized(ui, icon::ADD, "Eigen kleur toevoegen", 22.0, false).clicked() {
                        let next = self.editor.colors_clip.last().copied().unwrap_or(grp.color);
                        self.editor.colors_clip.push(next);
                    }
                });
                if let Some(i) = remove {
                    self.editor.colors_clip.remove(i);
                }
                if drag_started && !self.editor.colors_clip.is_empty() {
                    egui::DragAndDrop::set_payload(ui.ctx(), ColorDrag(self.editor.colors_clip.clone()));
                }
                if egui::DragAndDrop::has_payload_of_type::<ColorDrag>(ui.ctx())
                    && let Some(pos) = ui.ctx().pointer_interact_pos()
                {
                    let painter = ui.ctx().layer_painter(egui::LayerId::new(egui::Order::Tooltip, egui::Id::unique("colors_drag")));
                    let r = Rect::from_min_size(pos + Vec2::new(14.0, 14.0), Vec2::new(18.0 * self.editor.colors_clip.len().max(1) as f32, 18.0));
                    painter.rect_filled(r.expand(3.0), CornerRadius::same(4), theme::RAISED());
                    let w = r.width() / self.editor.colors_clip.len().max(1) as f32;
                    for (k, c) in self.editor.colors_clip.iter().enumerate() {
                        painter.rect_filled(Rect::from_min_size(r.min + Vec2::new(k as f32 * w, 0.0), Vec2::new(w, r.height())), CornerRadius::ZERO, theme::led(*c));
                    }
                }
                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(5.0, 5.0);
                    for (name, set) in COLOR_SETS {
                        if theme::pill(ui, name, self.editor.colors_clip.as_slice() == set).on_hover_text("Deze kleurset gebruiken").clicked() {
                            self.editor.colors_clip = set.to_vec();
                        }
                    }
                });
                ui.add_space(6.0);
                let ok = !self.editor.colors_clip.is_empty() && !m.groups[primary].lights.is_empty();
                ui.add_enabled_ui(ok, |ui| {
                    let label = if groups.len() > 1 { format!("Op de {} gekozen pads zetten", groups.len()) } else { "Op deze pad zetten".to_string() };
                    if ui.button(theme::icon_text(icon::PASTE, &label)).on_hover_text("Alle lichtlagen krijgen deze kleuren; vorm, timing en beweging blijven").clicked() {
                        for &g in &groups {
                            recolor_layers(&mut m.groups[g].lights, &self.editor.colors_clip);
                        }
                        edit = true;
                        preview = true;
                    }
                });
            });
            ui.add_space(8.0);

            // ---- Lagen ----
            let n_layers_now = m.groups[primary].lights.len();
            let layers_sum = match n_layers_now {
                0 => "geen".to_string(),
                1 => "1 laag".to_string(),
                n => format!("{n} lagen"),
            };
            theme::fold(ui, "insp_layers", "Lichteffect", &layers_sum, true, |ui| {
                ui.horizontal(|ui| {
                    let current = usize::from(!m.groups[primary].light_order.is_together());
                    if let Some(i) = theme::segmented(
                        ui,
                        &["Tegelijk", "Na elkaar"],
                        current,
                        &["Alle lichtlagen starten samen, met hun eigen wachttijd", "Speelt van boven naar beneden. Alleen de laatste laag kan blijven (tot de volgende druk of zolang je vasthoudt)."],
                    ) {
                        let order = [LayerOrder::Together, LayerOrder::Sequential][i];
                        for &g in &groups {
                            m.groups[g].light_order = order;
                        }
                        edit = true;
                        preview = true;
                    }
                    theme::info(ui, "Sleep een laag om de volgorde te veranderen\nCtrl of Shift + klik = meer lagen kiezen\nRechtsklik = menu");
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let add = theme::icon_button_sized(ui, icon::ADD, "Laag toevoegen: zoek een effect, preset of tekening", 24.0, false);
                        if let Some(choice) = fx_search::fx_search_popup(&add, &sources, || project_light_lists(&mut self.editor.project_lights)) {
                            let first = m.groups[primary].lights.len();
                            for &g in &groups {
                                let group = &mut m.groups[g];
                                if group.lights.is_empty()
                                    && let Some(order) = choice.order()
                                {
                                    group.light_order = order;
                                }
                                insert_choice(&mut group.lights, None, choice.layers(group.color));
                            }
                            self.editor.layer = first.min(m.groups[primary].lights.len().saturating_sub(1));
                            edit = true;
                            preview = true;
                        }
                    });
                });
                let n_layers = m.groups[primary].lights.len();
                let dragging = egui::DragAndDrop::has_payload_of_type::<PresetDrag>(ui.ctx())
                    || egui::DragAndDrop::has_payload_of_type::<super::edge_panel::EdgeDrag>(ui.ctx())
                    || egui::DragAndDrop::has_payload_of_type::<LayerDrag>(ui.ctx());
                if n_layers == 0 {
                    ui.label(theme::small_label("Sleep een preset hierheen of klik op +"));
                }
                self.editor.layer = self.editor.layer.min(n_layers.saturating_sub(1));
                let mut layer_sel = clean_sel(&self.editor.layer_sel, n_layers);
                if !layer_sel.contains(&self.editor.layer) {
                    layer_sel = vec![self.editor.layer];
                }
                let mods = ui.input(|i| i.modifiers);
                let mut remove: Option<usize> = None;
                let mut insert = None;
                let mut menu_act: Option<LayerAct> = None;
                let (top, top_resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), if dragging || n_layers == 0 { 14.0 } else { 6.0 }), Sense::hover());
                if let Some(drop) = layer_drop_target(ui, &top_resp, top.center().y) {
                    insert = Some((0, drop));
                }
                for (i, fx) in m.groups[primary].lights.iter().enumerate() {
                    let sel = layer_sel.contains(&i);
                    let mut name = presets::matching(fx).map(|p| p.name.to_string()).unwrap_or_else(|| fx.summary());
                    if let Some((c, r)) = fx.anchor_pos() {
                        name = format!("{name} · vanaf {}", pad_view::pad_name(Pad::grid(c as u8, r as u8)));
                    }
                    let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 32.0), Sense::click_and_drag());
                    // Slepen = verplaatsen (met de andere gekozen lagen als deze erbij hoort).
                    resp.dnd_set_drag_payload(LayerDrag(i));
                    if resp.dragged()
                        && let Some(pos) = ui.ctx().pointer_interact_pos()
                    {
                        let n = if sel { layer_sel.len() } else { 1 };
                        let label = if n > 1 { format!("{n} lagen") } else { name.clone() };
                        let painter = ui.ctx().layer_painter(egui::LayerId::new(egui::Order::Tooltip, egui::Id::unique("layer_drag")));
                        let galley = painter.layout_no_wrap(label, FontId::proportional(13.0), theme::TEXT());
                        let r = Rect::from_min_size(pos + Vec2::new(14.0, 8.0), galley.size() + Vec2::new(16.0, 10.0));
                        painter.rect_filled(r, CornerRadius::same(6), theme::PANEL());
                        painter.galley(r.min + Vec2::new(8.0, 5.0), galley, theme::TEXT());
                    }
                    // Rechtsklik op een laag buiten de keuze: alleen die kiezen.
                    if resp.secondary_clicked() && !sel {
                        self.editor.layer = i;
                        layer_sel = vec![i];
                    }
                    let own = grp.pad.grid_pos();
                    let n_sel = layer_sel.len();
                    resp.context_menu(|ui| layer_menu(ui, n_sel, own, &recent, &mut menu_act));
                    let p = ui.painter();
                    let fill = if i == self.editor.layer {
                        theme::PRESSED()
                    } else if sel {
                        theme::PRESSED().gamma_multiply(0.6)
                    } else if resp.hovered() {
                        theme::HOVER()
                    } else {
                        Color32::TRANSPARENT
                    };
                    p.rect_filled(rect, CornerRadius::same(8), fill);
                    if sel && n_sel > 1 {
                        p.rect_filled(Rect::from_min_size(rect.min + Vec2::new(0.0, 6.0), Vec2::new(3.0, rect.height() - 12.0)), CornerRadius::same(2), theme::ACCENT());
                    }
                    let sw = Rect::from_center_size(rect.left_center() + Vec2::new(16.0, 0.0), Vec2::splat(12.0));
                    p.rect_filled(sw, CornerRadius::same(3), theme::led(fx.color));
                    if fx.palette == Palette::Gradient {
                        let sw2 = Rect::from_center_size(rect.left_center() + Vec2::new(24.0, 0.0), Vec2::splat(12.0));
                        p.rect_filled(sw2, CornerRadius::same(3), theme::led(fx.color2));
                    }
                    p.text(rect.left_center() + Vec2::new(36.0, 0.0), Align2::LEFT_CENTER, format!("{}  {}", i + 1, name), FontId::proportional(13.0), theme::TEXT());
                    let del = Rect::from_center_size(rect.right_center() - Vec2::new(16.0, 0.0), Vec2::splat(22.0));
                    let over_del = resp.hover_pos().is_some_and(|pp| del.contains(pp));
                    if resp.hovered() {
                        p.text(del.center(), Align2::CENTER_CENTER, icon::DELETE, FontId::proportional(12.0), if over_del { theme::BAD } else { theme::MUTED() });
                    }
                    if resp.clicked() {
                        if over_del {
                            remove = Some(i);
                        } else if mods.shift {
                            // Van de huidige laag tot hier.
                            let (a, b) = (self.editor.layer.min(i), self.editor.layer.max(i));
                            layer_sel = (a..=b).collect();
                            self.editor.layer = i;
                        } else if mods.command {
                            if sel && layer_sel.len() > 1 {
                                layer_sel.retain(|&k| k != i);
                                if self.editor.layer == i {
                                    self.editor.layer = layer_sel[0];
                                }
                            } else {
                                layer_sel.push(i);
                                self.editor.layer = i;
                            }
                        } else {
                            self.editor.layer = i;
                            layer_sel = vec![i];
                        }
                    }
                    let below = ui.input(|input| input.pointer.interact_pos().is_some_and(|p| p.y > rect.center().y));
                    if let Some(drop) = layer_drop_target(ui, &resp, if below { rect.bottom() } else { rect.top() }) {
                        insert = Some((i + usize::from(below), drop));
                    }
                    let (gap, gap_resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), if dragging { 14.0 } else { 6.0 }), Sense::hover());
                    if let Some(drop) = layer_drop_target(ui, &gap_resp, gap.center().y) {
                        insert = Some((i + 1, drop));
                    }
                }
                match insert {
                    Some((i, LayerDrop::Preset(preset))) if preset.fits() => {
                        for &g in &groups {
                            let group = &mut m.groups[g];
                            if group.lights.is_empty()
                                && let Some(order) = preset.order
                            {
                                group.light_order = order;
                            }
                            preset.insert_at(&mut group.lights, i, group.color);
                        }
                        self.editor.layer = i;
                        layer_sel = vec![i];
                        edit = true;
                        preview = true;
                    }
                    Some((to, LayerDrop::Move(from))) => {
                        // Een gekozen laag neemt de andere gekozen lagen mee.
                        let moving = if layer_sel.contains(&from) { layer_sel.clone() } else { vec![from] };
                        let mut new_sel = Vec::new();
                        for &g in &groups {
                            let placed = move_layers(&mut m.groups[g].lights, &moving, to);
                            if g == primary {
                                new_sel = placed;
                            }
                        }
                        if let Some(&first) = new_sel.first() {
                            self.editor.layer = first;
                            layer_sel = new_sel;
                        }
                        edit = true;
                        preview = true;
                    }
                    _ => {
                        if let Some(i) = remove {
                            for &g in &groups {
                                if i < m.groups[g].lights.len() {
                                    m.groups[g].lights.remove(i);
                                }
                            }
                            self.editor.layer = self.editor.layer.saturating_sub(1);
                            layer_sel = vec![self.editor.layer];
                            edit = true;
                        } else if let Some(act) = menu_act {
                            let mut new_sel = Vec::new();
                            for &g in &groups {
                                let placed = apply_layer_act(&mut m.groups[g].lights, &layer_sel, act);
                                if g == primary {
                                    new_sel = placed;
                                }
                            }
                            self.editor.layer = new_sel.first().copied().unwrap_or(0);
                            layer_sel = if new_sel.is_empty() { vec![0] } else { new_sel };
                            edit = true;
                            preview = true;
                        }
                    }
                }
                self.editor.layer_sel = layer_sel;
            });

            // ---- Laag bewerken (rechterkolom) ----
            let ui = &mut *right;
            let layer = self.editor.layer;
            if let Some(before) = m.groups[primary].lights.get(layer).copied() {
                let mut fx = before;
                let mut replace_layer = None;
                let extra = self.editor.layer_sel.iter().filter(|&&k| k != layer).count();
                let title = if extra > 0 { format!("Laag {} + {extra} andere", layer + 1) } else { format!("Laag {}", layer + 1) };
                theme::fold(ui, "insp_fx", &title, fx.shape_name(), true, |ui| {
                    ui.spacing_mut().item_spacing.y = 8.0;
                    // Vorm.
                    ui.horizontal(|ui| {
                        ui.label(theme::overline("Vorm"));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            let find = theme::button(ui, icon::SEARCH, "Zoeken").on_hover_text("Deze laag vervangen door een effect, preset of tekening");
                            if let Some(choice) = fx_search::fx_search_popup(&find, &sources, || project_light_lists(&mut self.editor.project_lights)) {
                                replace_layer = Some(choice);
                            }
                        });
                    });
                    egui::ComboBox::from_id_salt("fx_shape").width(ui.available_width()).height(420.0).selected_text(fx.shape_name()).show_ui(ui, |ui| {
                        for group in ShapeGroup::ALL {
                            ui.label(theme::overline(group.name()));
                            for sh in Shape::ALL.iter().filter(|s| s.group() == group) {
                                ui.selectable_value(&mut fx.shape, *sh, sh.name());
                            }
                        }
                        ui.label(theme::overline("Randknoppen"));
                        ui.selectable_value(&mut fx.shape, Shape::Edge, Shape::Edge.name()).on_hover_text("Licht op de pijlknoppen boven en rechts, gestart door deze pad");
                    });
                    if fx.shape != Shape::Pattern {
                        fx.pattern = 0;
                    }
                    if fx.shape == Shape::Edge {
                        if edge_layer_editor(ui, &mut fx, &recent) {
                            preview = true;
                        }
                        return;
                    }
                    if fx.shape == Shape::Drawing {
                        if let Some(dr) = lights::drawing::get(fx.drawing) {
                            ui.label(theme::overline("Waar begint het licht?"));
                            if let Some(i) = theme::segmented(
                                ui,
                                &["Vanaf de pad", "Altijd op dezelfde plek"],
                                usize::from(!dr.follow_pad),
                                &["Net als de presets: de tekening begint op de pad die je indrukt", "De tekening staat altijd waar ze getekend is, welke pad je ook indrukt"],
                            ) {
                                drawing_place = Some((fx.drawing, i == 0));
                            }
                            ui.horizontal_wrapped(|ui| {
                                ui.label(theme::small_label("Geldt voor deze tekening op alle pads."));
                                if ui.small_button(theme::icon_text(icon::EDIT, "Bewerken")).on_hover_text("De tekening openen in de teken-editor (startpunt, beeldjes, kleuren)").clicked() {
                                    open_drawer = true;
                                }
                            });
                            ui.add_space(4.0);
                        }
                        ui.label(theme::overline("Kleuren van de tekening"));
                        let mode = if fx.drawing_recolor {
                            2
                        } else if fx.drawing_grid_color.is_some() || fx.drawing_edge_color.is_some() {
                            1
                        } else {
                            0
                        };
                        if let Some(m) = theme::segmented(
                            ui,
                            &["Origineel", "Eigen kleur", "Kleurenpalet"],
                            mode,
                            &[
                                "De kleuren zoals getekend (of uit het project)",
                                "Eén eigen kleur voor het speelveld en/of de rand; de getekende helderheid blijft",
                                "Verloop, regenboog of een kleurenlijst over de tekening; vormen en helderheid blijven",
                            ],
                        ) {
                            fx.drawing_recolor = m == 2;
                            if m != 1 {
                                fx.drawing_grid_color = None;
                                fx.drawing_edge_color = None;
                            } else if mode != 1 {
                                fx.drawing_grid_color = Some(fx.color);
                                fx.drawing_edge_color = Some(fx.color);
                            }
                            if m == 2 && fx.palette == Palette::Solid {
                                fx.palette = Palette::Rainbow;
                            }
                        }
                        if !fx.drawing_recolor {
                            if mode == 1 || fx.drawing_grid_color.is_some() || fx.drawing_edge_color.is_some() {
                                if let Some(color) = ui.push_id("drawing_grid_color", |ui| drawing_layer_color(ui, "Eigen kleur speelveld", &mut fx.drawing_grid_color, &recent)).inner {
                                    remember_color = Some(color);
                                }
                                if let Some(color) = ui.push_id("drawing_edge_color", |ui| drawing_layer_color(ui, "Eigen kleur randknoppen en logo", &mut fx.drawing_edge_color, &recent)).inner {
                                    remember_color = Some(color);
                                }
                            }
                            return;
                        }
                    }
                    // Kleur.
                    ui.label(theme::overline("Kleur"));
                    let old_palette = fx.palette;
                    egui::ComboBox::from_id_salt("fx_palette").width(ui.available_width()).selected_text(fx.palette.name()).show_ui(ui, |ui| {
                        for p in Palette::ALL {
                            ui.selectable_value(&mut fx.palette, p, p.name()).on_hover_text(p.help());
                        }
                    });
                    // Naar een lijst met meer kleuren: begin met de twee kleuren die er al waren.
                    if fx.palette != old_palette && fx.palette.uses_stops() && fx.stops.n < 2 {
                        fx.stops = crate::lights::fx::Stops::from_slice(&[fx.color, fx.color2]);
                    }
                    if !matches!(fx.palette, Palette::Random) && !fx.palette.uses_stops() {
                        let label = match fx.palette {
                            Palette::Gradient => "Van",
                            Palette::Rainbow | Palette::RainbowFlow | Palette::Cycle => "Startkleur",
                            _ => "",
                        };
                        if !label.is_empty() {
                            ui.label(theme::small_label(label));
                        }
                        if color_row(ui, &mut fx.color, &recent) {
                            remember_color = Some(fx.color);
                        }
                    }
                    if fx.palette.uses_second_color() {
                        ui.label(theme::small_label("Naar"));
                        if color_row(ui, &mut fx.color2, &recent) {
                            remember_color = Some(fx.color2);
                        }
                        // Meer dan twee kleuren: door naar het verloop met een kleurenlijst.
                        if theme::button(ui, icon::ADD, "Meer kleuren in het verloop").clicked() {
                            let third = Rgb::hsv(crate::lights::fx::hue_of(fx.color2) + 0.15, 1.0, 1.0);
                            fx.stops = crate::lights::fx::Stops::from_slice(&[fx.color, fx.color2, third]);
                            fx.palette = Palette::Multi;
                        }
                    }
                    if fx.palette.uses_stops() {
                        // De kleurenlijst hier zelf bewerken: kleur aanklikken, toevoegen, volgorde, weghalen.
                        let mut list = fx.color_list();
                        super::designer::color_list_editor(ui, &mut list, &mut fx.hard, &recent);
                        fx.stops = list;
                        if matches!(fx.palette, Palette::MultiFlow | Palette::MultiFade) {
                            ui.label(theme::overline("Kleursnelheid"));
                            ui.add(egui::Slider::new(&mut fx.color_speed, 0.05..=8.0).logarithmic(true).custom_formatter(|v, _| format!("{v:.2}×")));
                        }
                    }
                    // Richting.
                    ui.add_enabled_ui(fx.shape.uses_direction() || fx.drawing_recolor, |ui| {
                        ui.label(theme::overline("Richting"));
                        ui.horizontal(|ui| {
                            egui::Grid::new("fx_dir").spacing(Vec2::new(3.0, 3.0)).show(ui, |ui| {
                                use Direction::*;
                                for row in [[UpLeft, Up, UpRight], [Left, Auto, Right], [DownLeft, Down, DownRight], [Horizontal, Vertical, Outward]] {
                                    for d in row {
                                        if theme::icon_button_sized(ui, d.arrow(), d.name(), 28.0, fx.direction == d).clicked() {
                                            fx.direction = d;
                                        }
                                    }
                                    ui.end_row();
                                }
                            });
                            ui.add_space(6.0);
                            ui.vertical(|ui| {
                                ui.add_space(4.0);
                                ui.add(egui::Label::new(theme::small_label(fx.direction.name())).truncate());
                            });
                        });
                    });
                });
                ui.add_space(8.0);
                let stay = if fx.latched() {
                    format!("tot de volgende pad · groep {}", fx.latch)
                } else if fx.held {
                    "zolang je vasthoudt".into()
                } else if fx.length > 0.0 {
                    format!("{} s", fmt_num(fx.length))
                } else {
                    "één keer".into()
                };
                theme::fold(ui, "insp_stay", "Blijven", &stay, true, |ui| {
                    if stay_picker(ui, &mut fx, lights::pos(grp.pad)) {
                        preview = true;
                    }
                });
                ui.add_space(8.0);
                // Doorlopen over de randknoppen (per laag).
                ui.horizontal(|ui| {
                    if theme::toggle(ui, &mut fx.spill).changed() {
                        preview = true;
                    }
                    ui.label("Ook op de randknoppen");
                    theme::info(
                        ui,
                        "Het effect loopt door over de knoppen boven, rechts en het logo, alsof de rand bij de pads hoort. Een regenboog van linksonder naar rechtsboven gaat zo verder op de rand.",
                    );
                });
                ui.add_space(8.0);
                let from = fx.anchor_pos().map_or("ingedrukte pad".to_string(), |(c, r)| format!("pad {}", pad_view::pad_name(Pad::grid(c as u8, r as u8))));
                theme::fold(ui, "insp_anchor", "Vanaf", &from, false, |ui| {
                    if anchor_picker(ui, &mut fx, grp.pad.grid_pos()) {
                        preview = true;
                    }
                });
                ui.add_space(8.0);
                theme::fold(ui, "insp_timing", "Snelheid en helderheid", "", true, |ui| {
                    ui.spacing_mut().item_spacing.y = 8.0;
                    // Schuifjes.
                    ui.label(theme::overline("Snelheid"));
                    ui.add(egui::Slider::new(&mut fx.speed, 0.25..=4.0).logarithmic(true).custom_formatter(|v, _| format!("{v:.2}×")));
                    ui.label(theme::overline("Grootte"));
                    ui.add(egui::Slider::new(&mut fx.size, 0.5..=4.0).custom_formatter(|v, _| format!("{v:.1}")));
                    ui.label(theme::overline("Helderheid"));
                    ui.add(egui::Slider::new(&mut fx.brightness, 0.1..=1.0).custom_formatter(|v, _| format!("{:.0}%", v * 100.0)));
                    ui.horizontal(|ui| {
                        ui.label(theme::overline("Neon"));
                        theme::info(ui, "Felle, verzadigde kleur met een witte kern en een bredere gloed");
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if theme::toggle(ui, &mut fx.neon).changed() {
                                preview = true;
                            }
                        });
                    });
                });
                ui.add_space(10.0);
                ui.horizontal_wrapped(|ui| {
                    if theme::button(ui, icon::PLAY, "Voorbeeld").clicked() {
                        preview = true;
                    }
                    if theme::button(ui, icon::PLAY, "Alleen deze laag").clicked() {
                        preview_solo = true;
                    }
                    if theme::button(ui, icon::DICE, "Verras me").on_hover_text("Een willekeurige preset uit de hele lijst").clicked() {
                        let list = presets::patterns();
                        let pick = &list[self.editor.rng.below(list.len())];
                        // Wanneer de laag begint en waar hij vastzit, blijft zoals het was.
                        fx = LightFx { delay: fx.delay, latch: fx.latch, held: fx.held, anchor: fx.anchor, spill: fx.spill, ..pick.apply(m.groups[primary].color) };
                        preview = true;
                    }
                    let mut layers = m.groups[primary].lights.clone();
                    layers[layer] = fx;
                    let order = m.groups[primary].light_order;
                    if light_favorite_button(ui, self.cfg.is_light_favorite(&layers, order)) {
                        let label = if layers.len() > 1 { format!("{} · {} lagen", layers[0].shape_name(), layers.len()) } else { format!("{} · {}×", fx.shape_name(), fmt_num(fx.speed)) };
                        favorite = Some((label, layers, order));
                    }
                });
                if let Some(choice) = replace_layer {
                    for &g in &groups {
                        let group = &mut m.groups[g];
                        if group.lights.len() <= 1
                            && let Some(order) = choice.order()
                        {
                            group.light_order = order;
                        }
                        insert_choice(&mut group.lights, Some(layer), choice.layers(group.color));
                    }
                    edit = true;
                    preview = true;
                } else if fx != before {
                    // Alle gekozen lagen krijgen dezelfde wijziging (alleen wat veranderd is).
                    let targets = self.editor.layer_sel.clone();
                    for &g in &groups {
                        let lights = &mut m.groups[g].lights;
                        if layer < lights.len() {
                            apply_diff(&before, &fx, &mut lights[layer]);
                        } else {
                            lights.push(fx);
                        }
                        for &k in targets.iter().filter(|&&k| k != layer) {
                            if k < lights.len() {
                                apply_diff(&before, &fx, &mut lights[k]);
                            }
                        }
                    }
                    edit = true;
                    // Direct laten zien wat er veranderd is.
                    if fx.shape != before.shape
                        || fx.palette != before.palette
                        || fx.direction != before.direction
                        || fx.drawing_grid_color != before.drawing_grid_color
                        || fx.drawing_edge_color != before.drawing_edge_color
                        || fx.drawing_recolor != before.drawing_recolor
                        || fx.anchor != before.anchor
                        || fx.edge_anim != before.edge_anim
                    {
                        preview = true;
                    }
                }
                // Als preset bewaren, of verder in de licht-ontwerper.
                ui.add_space(10.0);
                theme::fold(ui, "insp_preset", "Eigen preset", "", false, |ui| {
                    ui.horizontal(|ui| {
                        let te = egui::TextEdit::singleline(&mut self.editor.new_preset_name).hint_text("Naam").desired_width(ui.available_width() - 44.0);
                        ui.add(te);
                        let ok = !self.editor.new_preset_name.trim().is_empty();
                        ui.add_enabled_ui(ok, |ui| {
                            if theme::icon_button(ui, icon::SAVE, "Bewaar dit effect bij 'Van mij'").clicked() {
                                save_preset = Some(UserPreset { name: self.editor.new_preset_name.trim().to_string(), fx });
                            }
                        });
                    });
                    ui.add_space(4.0);
                    if theme::button(ui, icon::PALETTE, "Licht-ontwerper…").on_hover_text("Meerdere kleuren, timing, kloppen, flikkeren en meer").clicked() {
                        open_designer = true;
                    }
                    if theme::button(ui, icon::EDIT, "Licht tekenen…").on_hover_text("Zelf tekenen, beeldje voor beeldje (of dit effect omzetten naar beeldjes)").clicked() {
                        open_drawer = true;
                    }
                });
            } else {
                ui.add_space(10.0);
                if theme::button(ui, icon::PALETTE, "Licht-ontwerper…").on_hover_text("Eigen effect maken en als preset bewaren").clicked() {
                    open_designer = true;
                }
                if theme::button(ui, icon::EDIT, "Licht tekenen…").on_hover_text("Zelf een licht tekenen, beeldje voor beeldje").clicked() {
                    open_drawer = true;
                }
            }

            // ---- Kopiëren ----
            ui.add_space(8.0);
            theme::fold(ui, "insp_copy", "Ook gebruiken op", "", false, |ui| {
                ui.horizontal(|ui| {
                    ui.label(theme::small_label("Wat kopiëren"));
                    theme::info(ui, "Effect = alleen het lichteffect\nKleur + effect = de hele stijl");
                });
                let id = ui.scope_id().with("copy_with_color");
                let mut with_color = ui.data(|d| d.get_temp::<bool>(id).unwrap_or(false));
                if let Some(i) = theme::segmented(ui, &["Effect", "Kleur + effect"], with_color as usize, &[]) {
                    with_color = i == 1;
                }
                ui.data_mut(|d| d.insert_temp(id, with_color));
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(6.0, 6.0);
                    let page = self.editor.page;
                    let label = grp.label;
                    let mut targets: Option<Vec<usize>> = None;
                    if theme::pill(ui, "Pagina", false).clicked() {
                        targets = Some(m.groups_on_page(page).map(|(g, _)| g).collect());
                    }
                    if theme::pill(ui, &section_name, false).on_hover_text("Alle pads van dit deel").clicked() {
                        targets = Some(m.groups.iter().enumerate().filter(|(_, g)| g.label == label).map(|(i, _)| i).collect());
                    }
                    if theme::pill(ui, "Alle pads", false).clicked() {
                        targets = Some((0..m.groups.len()).collect());
                    }
                    if let Some(t) = targets {
                        if with_color {
                            m.copy_style(primary, &t);
                        } else {
                            m.copy_lights(primary, &t);
                        }
                        edit = true;
                    }
                });
            });
        }
        if open_designer {
            self.open_designer_for_selection();
        }
        if open_drawer {
            self.open_drawer_for_selection();
        }
        if let Some((id, follow)) = drawing_place {
            self.set_drawing_follow(id, follow);
            preview = true;
        }
        if let Some(c) = remember_color {
            self.cfg.recent_colors.retain(|x| *x != c);
            self.cfg.recent_colors.insert(0, c);
            self.cfg.recent_colors.truncate(12);
        }
        if let Some((label, layers, order)) = favorite {
            self.toggle_light_favorite(&label, layers, order);
        }
        if let Some(p) = save_preset {
            self.cfg.user_presets.retain(|u| u.name != p.name);
            let name = p.name.clone();
            self.cfg.user_presets.push(p);
            self.editor.new_preset_name.clear();
            self.cfg.own_lights = true;
            self.toast_good(format!("Preset '{name}' bewaard"));
        }
        match press_act {
            Some(PressAct::Pick(i)) => self.choose_press(i, now),
            Some(PressAct::Reset(i)) => {
                if let Some(s) = self.game.song.as_mut() {
                    s.map.clear_press_light(i, primary);
                }
                self.editor.layer = 0;
                edit = true;
                preview = true;
            }
            None => {}
        }
        if edit {
            self.save_map();
        }
        if preview_solo {
            let layer = self.editor.layer;
            self.preview_layers(now, Some(layer));
        } else if preview {
            self.preview_selection(now);
        }
        if copy {
            self.studio_copy_style();
        }
        if paste {
            self.studio_undoable(|a| a.studio_paste_style(None));
        }
    }

    /// De teken-editor openen voor de gekozen pads en laag.
    pub(super) fn open_drawer_for_selection(&mut self) {
        let groups = self.selected_groups();
        let layer = self.editor.layer;
        self.open_drawer(groups, layer);
    }

    /// Een preset openen in de licht-ontwerper: alle instellingen van het effect aan te passen en
    /// als eigen preset te bewaren (bij een eigen preset onder dezelfde naam).
    fn edit_preset_in_designer(&mut self, name: &str, fx: LightFx, mine: bool) {
        let groups = self.selected_groups();
        let origin = groups.first().and_then(|&g| self.game.song.as_ref().map(|s| lights::pos(s.map.groups[g].pad))).unwrap_or((3.0, 4.0));
        let mut d = super::designer::Designer::new(fx, origin, groups, self.editor.layer);
        d.name = if mine { name.to_string() } else { format!("{name} (eigen)") };
        self.designer = Some(d);
        egui::Popup::close_all(&self.ctx);
    }

    /// Een preset uit elkaar halen in de teken-editor: alle lagen samen omgezet naar beeldjes
    /// (50 ms per beeldje), elke pad en elk beeldje apart aan te passen. Een tekening of
    /// projectlicht opent als kopie.
    fn edit_preset_in_drawer(&mut self, name: &str, layers: &[LightFx]) {
        let groups = self.selected_groups();
        let origin = groups.first().and_then(|&g| self.game.song.as_ref().map(|s| lights::pos(s.map.groups[g].pad))).unwrap_or((3.0, 4.0));
        let mut d = crate::lights::drawing::Drawing::new(format!("{name} (bewerkt)"));
        if let [one] = layers
            && one.shape == Shape::Drawing
            && let Some(src) = lights::drawing::get(one.drawing)
        {
            let id = d.id;
            d = (*src).clone();
            d.id = id;
            d.name = format!("{name} (bewerkt)");
        } else {
            d.frames = super::drawing::bake_layers(layers, origin, 50);
            // Het effect begon op de gekozen pad: die plek wordt het ankerpunt.
            d.anchor = (origin.0.round().clamp(0.0, 7.0) as i8, origin.1.round().clamp(0.0, 7.0) as i8);
        }
        let layer = self.editor.layer;
        self.drawer = Some(super::drawing::DrawEditor::new(d, groups, layer, None));
        if let Some(dr) = self.drawer.as_mut() {
            dr.dirty = true;
        }
        egui::Popup::close_all(&self.ctx);
    }

    /// De licht-ontwerper openen met het effect (en de plek) van de gekozen pad.
    pub(super) fn open_designer_for_selection(&mut self) {
        let groups = self.selected_groups();
        let layer = self.editor.layer;
        let (fx, origin) = match (groups.first(), &self.game.song) {
            (Some(&g), Some(s)) => {
                let grp = &s.map.groups[g];
                let fx = grp.lights.get(layer.min(grp.lights.len().saturating_sub(1))).copied().unwrap_or_else(|| LightFx::new(Shape::Ripple, grp.color));
                (fx, lights::pos(grp.pad))
            }
            _ => (LightFx::new(Shape::Ripple, Rgb::new(0, 200, 255)), (3.0, 4.0)),
        };
        let layer = groups.first().and_then(|&g| self.game.song.as_ref().map(|s| layer.min(s.map.groups[g].lights.len()))).unwrap_or(0);
        let mut d = super::designer::Designer::new(fx, origin, groups, layer);
        if let Some(p) = self.cfg.user_presets.iter().find(|u| u.fx == fx) {
            d.name = p.name.clone();
        }
        self.designer = Some(d);
        // Een open snelmenu hoort niet boven de ontwerper te blijven staan.
        egui::Popup::close_all(&self.ctx);
    }

    /// Laat de effecten van de gekozen pads zien (zonder geluid).
    fn preview_selection(&mut self, now: f64) {
        self.preview_layers(now, None);
    }

    fn preview_layers(&mut self, now: f64, solo: Option<usize>) {
        let Some(s) = &self.game.song else { return };
        self.editor.fx_engine.clear();
        let page = self.editor.page;
        for p in self.editor.sel_pads.clone() {
            if let Some(g) = s.map.group_at(page, p) {
                let group = &s.map.groups[g];
                if let Some(i) = solo {
                    if let Some(fx) = group.lights.get(i) {
                        self.editor.fx_engine.trigger(&LightFx { latch: 0, ..*fx }, p, now, 1.0);
                    }
                } else {
                    self.editor.fx_engine.trigger_ordered(&group.lights, p, now, 1.0, group.light_order);
                }
            }
        }
    }

    pub(super) fn toggle_light_favorite(&mut self, label: &str, layers: Vec<LightFx>, order: LayerOrder) {
        if self.cfg.toggle_light_favorite(label, layers, order) {
            self.toast_good("Lichtvariant bewaard bij Favorieten");
        } else {
            self.toast_info("Lichtvariant uit Favorieten verwijderd");
        }
    }

    /// Een eigen tekening, preset of favoriet een andere naam geven.
    fn rename_light(&mut self, w: LightRef, name: &str) {
        if name.is_empty() {
            return;
        }
        match w {
            LightRef::Drawing(id) => {
                let Some(d) = self.cfg.drawings.iter_mut().find(|d| d.id == id) else { return };
                d.name = name.to_string();
                lights::drawing::register(d);
                let d = d.clone();
                // De kopie in deze cover heet dan ook zo.
                if let Some(x) = self.game.song.as_mut().and_then(|s| s.map.drawings.iter_mut().find(|x| x.id == id)) {
                    x.name = d.name;
                    self.save_map();
                }
            }
            LightRef::Preset(old) => {
                let others: Vec<String> = self.cfg.user_presets.iter().filter(|u| u.name != old).map(|u| u.name.clone()).collect();
                if let Some(u) = self.cfg.user_presets.iter_mut().find(|u| u.name == old) {
                    u.name = crate::config::free_name(name, others.iter().map(String::as_str));
                }
            }
            LightRef::Favorite(layers) => {
                if let Some(f) = self.cfg.light_favorites.iter_mut().find(|f| f.layers == layers) {
                    f.name = name.to_string();
                }
            }
        }
    }

    /// Lichten in de browserkolom. "Presets" = alles van PadPlay, "Van mij" = je eigen tekeningen,
    /// presets en favorieten. Klik = op de gekozen pads, slepen = op een pad of tussen lagen.
    pub(super) fn preset_tree(&mut self, ui: &mut egui::Ui) {
        let now = self.now();
        ui.add_space(2.0);
        if let Some(i) = theme::split_tabs(ui, &["Presets", "Van mij"], usize::from(self.cfg.own_lights)) {
            self.cfg.own_lights = i == 1;
        }
        let own = self.cfg.own_lights;
        ui.add_space(8.0);
        let recent = self.cfg.recent_colors.clone();
        let mut cfg_changed = false;
        let mut filter = self.editor.filter;
        let (mut open_designer, mut open_drawer) = (false, false);
        if own {
            theme::search_field(ui, &mut self.editor.preset_search, "Zoek in mijn lichten");
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                let w = (ui.available_width() - 6.0) / 2.0;
                open_drawer = theme::wide_button(ui, icon::EDIT, "Tekenen", w)
                    .on_hover_text("Zelf een licht tekenen, beeldje voor beeldje. Staat er een tekening op de gekozen laag, dan gaat die open")
                    .clicked();
                open_designer = theme::wide_button(ui, icon::PALETTE, "Ontwerpen", w).on_hover_text("Een eigen preset maken met vorm, kleuren, timing en meer").clicked();
            });
        } else {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                let w = ui.available_width() - theme::CONTROL_H - 6.0;
                ui.allocate_ui_with_layout(Vec2::new(w, theme::CONTROL_H), egui::Layout::left_to_right(egui::Align::Center), |ui| {
                    theme::search_field(ui, &mut self.editor.preset_search, "Zoek een licht")
                });
                // Kleur en snelheid van de voorbeelden: één knop, want je stelt het zelden in.
                let b = theme::icon_button_sized(ui, icon::SLIDERS, "Kleur en snelheid", theme::CONTROL_H, self.cfg.preset_paints_pad);
                egui::Popup::menu(&b).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
                    ui.set_min_width(230.0);
                    ui.horizontal(|ui| {
                        cfg_changed |= theme::toggle(ui, &mut self.cfg.preset_paints_pad).changed();
                        ui.label("Eigen effectkleur")
                            .on_hover_text("Aan: het effect houdt de kleur die je kiest, en de pad krijgt die kleur ook (ook als de pad grijs is).\nUit: het effect neemt de kleur van de pad over.");
                    });
                    ui.add_space(6.0);
                    ui.label(theme::small_label("Snelheid van de voorbeelden"));
                    let speeds = [0.5f32, 1.0, 2.0];
                    let cur = speeds.iter().position(|s| (s - self.cfg.preset_preview_speed).abs() < 0.01).unwrap_or(1);
                    if let Some(i) = theme::segmented(ui, &["½×", "1×", "2×"], cur, &[]) {
                        self.cfg.preset_preview_speed = speeds[i];
                        cfg_changed = true;
                    }
                });
            });
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                theme::dropdown(ui, "preset_filter", filter.name(), ui.available_width() - theme::CONTROL_H - 6.0, |ui| {
                    egui::ScrollArea::vertical().max_height(420.0).show(ui, |ui| {
                        ui.selectable_value(&mut filter, PresetFilter::All, PresetFilter::All.name());
                        for c in Category::PATTERNS {
                            ui.selectable_value(&mut filter, PresetFilter::Cat(c), c.name());
                        }
                        ui.separator();
                        for f in [PresetFilter::Edge, PresetFilter::Projects] {
                            ui.selectable_value(&mut filter, f, f.name());
                        }
                        ui.separator();
                        ui.label(theme::overline("Klassiek"));
                        for c in Category::CLASSIC {
                            ui.selectable_value(&mut filter, PresetFilter::Cat(c), c.name());
                        }
                    });
                });
                if theme::icon_button_sized(ui, icon::DICE, "Andere volgorde: laat steeds andere presets bovenaan zien", theme::CONTROL_H, false).clicked() {
                    let mut order: Vec<u16> = (0..presets::patterns().len() as u16).collect();
                    for i in (1..order.len()).rev() {
                        order.swap(i, self.editor.rng.below(i + 1));
                    }
                    self.editor.shuffled = order;
                    self.editor.presets_to_top = true;
                }
            });
            self.editor.presets_to_top |= filter != self.editor.filter;
        }
        self.editor.filter = filter;
        if open_designer {
            self.open_designer_for_selection();
        }
        if open_drawer {
            self.open_drawer_for_selection();
        }
        ui.add_space(4.0);
        if self.cfg.preset_paints_pad && !own {
            let mut c = self.cfg.preset_color;
            if color_row(ui, &mut c, &recent) {
                self.cfg.preset_color = c;
                self.cfg.recent_colors.retain(|x| *x != c);
                self.cfg.recent_colors.insert(0, c);
                self.cfg.recent_colors.truncate(12);
                cfg_changed = true;
            }
        }
        if cfg_changed {
            self.cfg.save();
        }
        ui.add_space(8.0);
        // Eigen klok: vertragen of versnellen zonder sprong in de animatie.
        let (clock, last) = self.editor.preview_clock;
        let dt = if last > 0.0 { (now - last).clamp(0.0, 0.25) } else { 0.0 };
        let clock = clock + dt * self.cfg.preset_preview_speed as f64;
        self.editor.preview_clock = (clock, now);
        let now = clock;

        let groups = self.selected_groups();
        let primary = groups.first().copied();
        let paints = self.cfg.preset_paints_pad && !own;
        let (pad_color, origin, current, current_order) = match (primary, &self.game.song) {
            (Some(g), Some(s)) => {
                let grp = &s.map.groups[g];
                (if paints { self.cfg.preset_color } else { grp.color }, lights::pos(grp.pad), grp.lights.as_slice(), grp.light_order)
            }
            _ => (if paints { self.cfg.preset_color } else { Rgb::new(0, 200, 255) }, (3.0, 4.0), &[][..], LayerOrder::Together),
        };
        let q = self.editor.preset_search.to_lowercase();
        let filter = self.editor.filter;
        if filter == PresetFilter::Edge && !own {
            self.edge_preset_grid(ui, now, &q);
            return;
        }
        let spill = self.game.song.as_ref().is_some_and(|s| s.map.edge.spill);
        // Kaartjes per groep, elk met een kop.
        let mut sections: Vec<(String, Vec<Item>, bool)> = Vec::new();
        if own {
            let list: Vec<Item> = self
                .cfg
                .drawings
                .iter()
                .filter(|d| q.is_empty() || d.name.to_lowercase().contains(&q) || "tekening".contains(&q))
                .map(|d| Item::Own(Card { drawing: Some(d.id), ..Card::new(&d.name, vec![LightFx::drawn(d.id)]) }))
                .collect();
            if !list.is_empty() || q.is_empty() {
                sections.push(("Tekeningen".into(), list, q.is_empty()));
            }
            let list: Vec<Item> =
                self.cfg.user_presets.iter().filter(|u| q.is_empty() || u.name.to_lowercase().contains(&q)).map(|u| Item::Own(Card { mine: true, ..Card::new(&u.name, vec![u.fx]) })).collect();
            if !list.is_empty() {
                sections.push(("Presets".into(), list, false));
            }
            let list: Vec<Item> = self
                .cfg
                .light_favorites
                .iter()
                .filter(|f| f.name.to_lowercase().contains(&q))
                .map(|f| Item::Own(Card { order: f.order, favorite: true, ..Card::new(&f.name, f.layers.clone()) }))
                .collect();
            if !list.is_empty() {
                sections.push(("Favorieten".into(), list, false));
            }
        }
        let mut loading_projects = false;
        if filter == PresetFilter::Projects && !own {
            match project_light_names(&mut self.editor.project_lights) {
                Some(list) => {
                    let list = list.into_iter().filter(|(name, _)| q.is_empty() || name.to_lowercase().contains(&q)).map(|(name, id)| Item::Own(Card::new(&name, vec![LightFx::drawn(id)]))).collect();
                    sections.push(("Uit projecten".into(), list, false));
                }
                None => {
                    loading_projects = true;
                    ui.ctx().request_repaint_after(std::time::Duration::from_millis(200));
                }
            }
        }
        if !own && matches!(filter, PresetFilter::All | PresetFilter::Cat(_)) {
            let fits = |p: &&'static presets::Preset| !matches!(filter, PresetFilter::Cat(only) if only != p.category) && p.matches(&q);
            // Alle patronen door elkaar: zo staat er naast elk kaartje iets heel anders.
            let (patterns, order) = (presets::patterns(), &self.editor.shuffled);
            let list: Vec<Item> = if order.len() == patterns.len() {
                order.iter().map(|i| &patterns[usize::from(*i)]).filter(fits).map(Item::Built).collect()
            } else {
                patterns.iter().filter(fits).map(Item::Built).collect()
            };
            if !list.is_empty() {
                let title = if let PresetFilter::Cat(c) = filter { c.name() } else { "Presets" };
                sections.push((title.into(), list, false));
            }
            for c in Category::CLASSIC {
                let list: Vec<Item> = presets::all()[patterns.len()..].iter().filter(|p| p.category == c).filter(fits).map(Item::Built).collect();
                if !list.is_empty() {
                    sections.push((format!("Klassiek · {}", c.name()), list, false));
                }
            }
        }
        // Eén soort: de kop is al de keuzelijst.
        let headers = own || sections.len() > 1;
        let empty = sections.iter().all(|(_, list, new)| list.is_empty() && !new);
        if empty {
            ui.add_space(20.0);
            ui.label(theme::dim(match filter {
                PresetFilter::Projects if loading_projects => "Lichten uit je geïmporteerde projecten worden gelezen…",
                PresetFilter::Projects if q.is_empty() => "Nog geen lichten: importeer eerst een project bij Projecten.",
                _ => "Niets gevonden",
            }));
            return;
        }
        let mut apply = None;
        let mut delete: Option<String> = None;
        let mut trash_drawing: Option<u32> = None;
        let mut new_drawing = false;
        let mut favorite = None;
        let mut edit_designer: Option<(String, LightFx, bool)> = None;
        let mut edit_drawer: Option<(String, Vec<LightFx>)> = None;
        let mut copy_colors: Option<Vec<Rgb>> = None;
        let mut renamed: Option<(LightRef, String)> = None;
        // Effectkleur op de pad: de lagen blijven zoals ze zijn (geen aanpassing aan de pad).
        let base = (!paints).then_some(pad_color);
        let w = ui.available_width();
        let card_w = if w > 520.0 { 112.0 } else { 100.0 };
        let per_row = ((w + 8.0) / (card_w + 8.0)).floor().max(1.0) as usize;
        let card_w = ((w - 8.0 * (per_row as f32 - 1.0)) / per_row as f32).floor() - 1.0;
        // Rijen: koppen en rijen kaartjes (None = het kaartje "Nieuwe tekening").
        enum Row<'a> {
            Head(&'a str, usize),
            Cards(Vec<Option<&'a Item>>),
        }
        let mut rows: Vec<Row> = Vec::new();
        for (title, list, new) in &sections {
            if headers {
                rows.push(Row::Head(title, list.len()));
            }
            let items: Vec<Option<&Item>> = new.then_some(None).into_iter().chain(list.iter().map(Some)).collect();
            for chunk in items.chunks(per_row) {
                rows.push(Row::Cards(chunk.to_vec()));
            }
        }
        const HEAD_H: f32 = 30.0;
        let row_h = card_w + 18.0 + 8.0;
        let heights: Vec<f32> = rows.iter().map(|r| if matches!(r, Row::Head(..)) { HEAD_H } else { row_h }).collect();
        let total: f32 = heights.iter().sum();
        let mut scroll = egui::ScrollArea::vertical().id_salt("preset_scroll").auto_shrink([false, false]);
        if std::mem::take(&mut self.editor.presets_to_top) {
            scroll = scroll.vertical_scroll_offset(0.0);
        }
        scroll.show_viewport(ui, |ui, view| {
            ui.set_height(total);
            let origin_pt = ui.min_rect().min;
            let mut y = 0.0;
            for (row, h) in rows.iter().zip(&heights) {
                let top = y;
                y += h;
                if top > view.max.y || top + h < view.min.y {
                    continue;
                }
                let rect = Rect::from_min_size(origin_pt + Vec2::new(0.0, top), Vec2::new(w, *h));
                let mut ui = ui.new_child(egui::UiBuilder::new().max_rect(rect).layout(egui::Layout::left_to_right(egui::Align::Min)));
                let ui = &mut ui;
                match row {
                    Row::Head(title, n) => {
                        ui.vertical(|ui| {
                            ui.add_space(8.0);
                            ui.horizontal(|ui| {
                                ui.label(theme::overline(title));
                                ui.label(theme::small_label(if *n < 1000 { n.to_string() } else { format!("{}.{:03}", n / 1000, n % 1000) }));
                            });
                        });
                    }
                    Row::Cards(items) => {
                        ui.spacing_mut().item_spacing.x = 8.0;
                        for item in items {
                            let Some(c) = item else {
                                // Nieuwe tekening voor de gekozen pad.
                                let r = card_frame(ui, "Nieuwe tekening", false, card_w, Sense::click(), |p, inner| {
                                    p.rect_stroke(inner.shrink(4.0), CornerRadius::same(8), Stroke::new(1.0, theme::BORDER_STRONG()), egui::StrokeKind::Inside);
                                    p.text(inner.center(), Align2::CENTER_CENTER, icon::ADD, FontId::proportional(22.0), theme::ACCENT());
                                });
                                if r.on_hover_text("Zelf een licht tekenen, beeldje voor beeldje; daarna met Op pad zetten op de gekozen pad").clicked() {
                                    new_drawing = true;
                                }
                                continue;
                            };
                            let c = &*c.card(pad_color, paints);
                            let (name, layers, mine, order) = (&c.name, &c.layers, c.mine, c.order);
                            let selected = if c.favorite { current == layers.as_slice() && current_order == order } else { current.get(self.editor.layer).is_some_and(|x| layers.first() == Some(x)) };
                            // Naam wijzigen: het veld komt op de plek van de naam.
                            let this = LightRef::of(c);
                            if let Some((which, text, fresh)) = self.editor.light_naming.as_mut().filter(|n| Some(&n.0) == this.as_ref()) {
                                let (cell, _) = ui.allocate_exact_size(Vec2::new(card_w, card_w + 18.0), Sense::hover());
                                let art = Rect::from_min_size(cell.min + Vec2::splat(7.0), Vec2::splat(card_w - 14.0));
                                paint_preview_full(ui.painter(), art, (layers, order), (origin, spill), now, 1);
                                let field = Rect::from_min_max(Pos2::new(cell.left(), cell.bottom() - 24.0), cell.max);
                                match theme::name_field_at(ui, field, "", text, fresh) {
                                    theme::Naming::Busy => {}
                                    theme::Naming::Cancel => self.editor.light_naming = None,
                                    theme::Naming::Done => {
                                        renamed = Some((which.clone(), text.clone()));
                                        self.editor.light_naming = None;
                                    }
                                }
                                continue;
                            }
                            let r = preset_card(ui, name, (layers, order), (origin, spill), now, selected, card_w);
                            let r = if c.favorite {
                                let settings = layers.iter().map(|fx| format!("{} · {}× · {} s wachttijd", fx.color.to_hex(), fmt_num(fx.speed), fmt_num(fx.delay))).collect::<Vec<_>>().join("\n");
                                r.on_hover_text(format!("{settings}\nSleep tussen lichtlagen om de favoriet toe te voegen."))
                            } else {
                                r
                            };
                            let payload = || PresetDrag { layers: layers.clone(), base: base.filter(|_| !c.favorite), paint: paints && !c.favorite, order: c.favorite.then_some(order) };
                            if r.clicked() {
                                apply = Some(payload());
                            }
                            r.dnd_set_drag_payload(payload());
                            if r.dragged()
                                && let Some(pos) = ui.ctx().pointer_interact_pos()
                            {
                                // Zwevend voorbeeldje onder de muis.
                                let layer = egui::LayerId::new(egui::Order::Tooltip, egui::Id::unique("preset_drag"));
                                let painter = ui.ctx().layer_painter(layer);
                                let rect = Rect::from_center_size(pos + Vec2::new(30.0, 30.0), Vec2::splat(52.0));
                                painter.add(egui::epaint::Shadow { offset: [0, 6], blur: 16, spread: 0, color: Color32::from_black_alpha(50) }.as_shape(rect, CornerRadius::same(10)));
                                paint_preview_full(&painter, rect.shrink(4.0), (layers, order), (origin, spill), now, 1);
                            }
                            r.context_menu(|ui| {
                                if let Some(w) = LightRef::of(c)
                                    && ui.button(theme::icon_text(icon::EDIT, "Naam wijzigen")).clicked()
                                {
                                    self.editor.light_naming = Some((w, name.clone(), true));
                                    ui.close();
                                }
                                let drawn = layers.iter().all(|f| f.shape == Shape::Drawing);
                                if !drawn
                                    && let Some(first) = layers.first()
                                    && ui
                                        .button(theme::icon_text(icon::PALETTE, "Bewerken in de licht-ontwerper"))
                                        .on_hover_text(if layers.len() > 1 {
                                            "Alle instellingen van de eerste laag; bewaren als eigen preset"
                                        } else {
                                            "Alle instellingen van dit effect; bewaren als eigen preset"
                                        })
                                        .clicked()
                                {
                                    edit_designer = Some((name.clone(), *first, mine));
                                    ui.close();
                                }
                                let label = if drawn { "Bewerken in de teken-editor" } else { "Uit elkaar halen in de teken-editor" };
                                if ui.button(theme::icon_text(icon::GRID, label)).on_hover_text("Elk beeldje en elke pad apart aanpassen; bewaren als eigen tekening").clicked() {
                                    edit_drawer = Some((name.clone(), layers.clone()));
                                    ui.close();
                                }
                                let colors = layers_colors(layers);
                                if !colors.is_empty()
                                    && ui.button(theme::icon_text(icon::COPY, "Kleuren kopiëren")).on_hover_text("Alleen de kleuren, niet het effect: zet ze daarna bij Kleuren op een pad").clicked()
                                {
                                    copy_colors = Some(colors);
                                    ui.close();
                                }
                                ui.separator();
                                if light_favorite_button(ui, self.cfg.is_light_favorite(layers, order)) {
                                    favorite = Some((name.clone(), layers.clone(), order));
                                    ui.close();
                                }
                                if mine && ui.button(theme::icon_text(icon::DELETE, "Preset verwijderen")).clicked() {
                                    delete = Some(name.clone());
                                    ui.close();
                                }
                                if let Some(id) = c.drawing
                                    && ui.button(theme::icon_text(icon::DELETE, "Tekening verwijderen")).on_hover_text("Terug te zetten in de teken-editor bij Onlangs verwijderd").clicked()
                                {
                                    trash_drawing = Some(id);
                                    ui.close();
                                }
                            });
                        }
                    }
                }
            }
        });
        if let Some((w, text)) = renamed {
            self.rename_light(w, text.trim());
        }
        if let Some(id) = trash_drawing {
            self.trash_drawing(id);
        }
        if new_drawing {
            self.open_drawer_new();
        }
        if let Some(n) = delete {
            self.cfg.user_presets.retain(|u| u.name != n);
        }
        if let Some(colors) = copy_colors {
            self.toast_info(format!("{} kleur{} gekopieerd · zet ze bij Kleuren op een pad", colors.len(), if colors.len() == 1 { "" } else { "en" }));
            self.editor.colors_clip = colors;
        }
        if let Some((name, fx, mine)) = edit_designer {
            self.edit_preset_in_designer(&name, fx, mine);
        }
        if let Some((name, layers)) = edit_drawer {
            self.edit_preset_in_drawer(&name, &layers);
        }
        if let Some((label, layers, order)) = favorite {
            self.toggle_light_favorite(&label, layers, order);
        }
        if let Some(preset) = apply {
            if groups.is_empty() {
                self.toast_info("Kies eerst een pad op de grid");
                return;
            }
            let layer = self.editor.layer;
            if groups.len() > 1 {
                self.toast_info(format!("Preset op {} gekozen pads gezet · Ctrl+Z zet het terug", groups.len()));
            }
            if let Some(s) = self.game.song.as_mut() {
                for &g in &groups {
                    let col = s.map.groups[g].color;
                    preset.apply(&mut s.map.groups[g].lights, layer, col);
                    if let Some(order) = preset.order {
                        s.map.groups[g].light_order = order;
                    }
                    if let Some(c) = preset.pad_color()
                        && !s.map.press_focused()
                    {
                        s.map.set_group_color(g, c);
                    }
                }
            }
            if preset.layers.len() > 1 && preset.base.is_some() {
                self.toast_info(format!("Combinatie van {} lagen gezet vanaf laag {}", preset.layers.len(), layer + 1));
            }
            self.save_map();
            self.preview_selection(now);
        }
    }

    // =====================================================================
    // Indeling
    // =====================================================================

    fn arrange_view(&mut self, ui: &mut egui::Ui, now: f64) {
        let mut edit = Edit::None;
        self.arrange_toolbar(ui, &mut edit);
        ui.add_space(10.0);
        self.timeline(ui, now, &mut edit);
        ui.add_space(12.0);
        ui.horizontal_top(|ui| {
            let size = (ui.available_height() - 60.0).min(ui.available_width() * 0.42).clamp(220.0, 520.0);
            ui.vertical(|ui| {
                self.arrange_pads(ui, size, &mut edit);
            });
            ui.add_space(20.0);
            ui.vertical(|ui| {
                ui.set_width(ui.available_width());
                egui::ScrollArea::vertical().id_salt("arrange_side").show(ui, |ui| {
                    self.slice_panel(ui, &mut edit);
                    ui.add_space(10.0);
                    self.section_colors(ui, &mut edit);
                });
            });
        });
        match edit {
            Edit::None => {}
            Edit::Save => self.save_map(),
            Edit::Structure => {
                self.save_map();
                self.game.reset();
            }
        }
    }

    fn arrange_toolbar(&mut self, ui: &mut egui::Ui, edit: &mut Edit) {
        ui.horizontal(|ui| {
            ui.label(theme::overline("Stukgrootte"));
            let names: Vec<&str> = Difficulty::ALL.iter().map(|d| d.slice_description()).collect();
            let cur = Difficulty::ALL.iter().position(|d| *d == self.game.difficulty).unwrap_or(0);
            if let Some(i) = theme::segmented(ui, &names, cur, &[]) {
                self.set_difficulty(Difficulty::ALL[i]);
                let sub = self.editor.sub;
                self.editor = EditorState { sub, ..Default::default() };
            }
            ui.add_space(12.0);
            let mut tempo: Option<TempoEdit> = None;
            ui.menu_button(theme::icon_text(icon::SLIDERS, "Tempo"), |ui| {
                ui.set_min_width(240.0);
                ui.label(theme::overline("Tempo"));
                if ui.button("× 2").on_hover_text("Te traag herkend").clicked() {
                    tempo = Some(TempoEdit::Double);
                }
                if ui.button("÷ 2").on_hover_text("Te snel herkend").clicked() {
                    tempo = Some(TempoEdit::Halve);
                }
                ui.add_space(6.0);
                ui.label(theme::overline("Maatstreep"));
                if ui.button("Een tel eerder").clicked() {
                    tempo = Some(TempoEdit::ShiftDownbeat(-1));
                }
                if ui.button("Een tel later").clicked() {
                    tempo = Some(TempoEdit::ShiftDownbeat(1));
                }
                ui.add_space(6.0);
                ui.label(theme::overline("Alle tellen"));
                if ui.button("10 ms eerder").clicked() {
                    tempo = Some(TempoEdit::Nudge(-0.01));
                }
                if ui.button("10 ms later").clicked() {
                    tempo = Some(TempoEdit::Nudge(0.01));
                }
            });
            if let Some(te) = tempo {
                // Nieuwe tellen = nieuwe automatische indeling; bewaarde versies blijven zoals ze zijn.
                self.versions.active = None;
                if let Some(s) = &mut self.game.song {
                    s.analysis.edit_tempo(te);
                    analysis::save_cached(&s.key, &s.analysis);
                    map::delete_saved(&s.key, s.map.difficulty);
                    s.map = map::generate(&s.analysis, s.map.difficulty);
                }
                self.editor.selected_slice = None;
                self.editor.selected_group = None;
                *edit = Edit::Structure;
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if theme::button(ui, icon::SYNC, "Automatisch").on_hover_text("Terug naar de PadPlay-cover (je eigen covers blijven bewaard)").clicked() {
                    self.activate_version(None);
                    self.game.reset();
                }
            });
        });
    }

    fn timeline(&mut self, ui: &mut egui::Ui, now: f64, edit: &mut Edit) {
        let width = ui.available_width();
        let height = 168.0;
        let (rect, resp) = ui.allocate_exact_size(Vec2::new(width, height), Sense::click_and_drag());
        let Some(song) = self.game.song.as_mut() else { return };
        let dur = song.analysis.duration.max(0.1);
        let ed = &mut self.editor;
        if ed.zoom <= 0.0 {
            ed.zoom = (width / 40.0).max(width / dur as f32);
        }
        let min_zoom = width / dur as f32;
        // Zoomen (Ctrl+wiel) en scrollen (wiel).
        if resp.hovered() {
            let (scroll, zoom_delta, ptr) = ui.input(|i| (i.smooth_scroll_delta, i.zoom_delta(), i.pointer.hover_pos()));
            if zoom_delta != 1.0 {
                let anchor_t = ptr.map(|p| ed.scroll + ((p.x - rect.left()) / ed.zoom) as f64).unwrap_or(ed.scroll);
                ed.zoom = (ed.zoom * zoom_delta).min(2000.0).max(min_zoom);
                if let Some(p) = ptr {
                    ed.scroll = anchor_t - ((p.x - rect.left()) / ed.zoom) as f64;
                }
            }
            let d = if scroll.x.abs() > scroll.y.abs() { scroll.x } else { scroll.y };
            ed.scroll -= (d / ed.zoom) as f64;
        }
        let view = (width / ed.zoom) as f64;
        ed.scroll = ed.scroll.clamp(0.0, (dur - view).max(0.0));
        let t0 = ed.scroll;
        let zoom = ed.zoom;
        let x_of = |t: f64| rect.left() + ((t - t0) as f32) * zoom;
        let t_of = |x: f32| t0 + ((x - rect.left()) / zoom) as f64;

        let p = ui.painter_at(rect);
        p.rect_filled(rect, CornerRadius::same(theme::CARD_RADIUS), theme::RAISED());
        let sec_band = Rect::from_min_size(rect.min + Vec2::new(0.0, 4.0), Vec2::new(width, 18.0));
        let wave = Rect::from_min_max(Pos2::new(rect.left(), rect.top() + 26.0), Pos2::new(rect.right(), rect.bottom() - 40.0));
        let slice_band = Rect::from_min_max(Pos2::new(rect.left(), rect.bottom() - 36.0), Pos2::new(rect.right(), rect.bottom() - 6.0));

        let a = &song.analysis;
        let m = &song.map;
        // Delen.
        for sec in &a.sections {
            let s0 = a.bars.get(sec.start_bar).copied().unwrap_or(0.0);
            let s1 = a.bar_end(sec.end_bar.saturating_sub(1));
            let (x0, x1) = (x_of(s0), x_of(s1));
            if x1 < rect.left() || x0 > rect.right() {
                continue;
            }
            let c = theme::led(m.label_colors.get(sec.label).copied().unwrap_or_default());
            let r = Rect::from_x_y_ranges(x0.max(rect.left()) + 1.0..=x1.min(rect.right()) - 1.0, sec_band.y_range());
            p.rect_filled(Rect::from_min_size(r.min + Vec2::new(0.0, 14.0), Vec2::new(r.width(), 2.0)), 1.0, c);
            p.text(Pos2::new(r.left() + 4.0, r.top() + 6.0), Align2::LEFT_CENTER, &sec.name, FontId::proportional(11.0), theme::MUTED());
        }
        // Tellen en maten.
        for (i, &b) in a.beats.iter().enumerate() {
            let x = x_of(b);
            if x < rect.left() || x > rect.right() {
                continue;
            }
            let is_bar = i >= a.downbeat_phase && (i - a.downbeat_phase) % 4 == 0;
            let c = if is_bar { theme::line(0.14) } else { theme::line(0.05) };
            p.line_segment([Pos2::new(x, wave.top()), Pos2::new(x, wave.bottom())], Stroke::new(1.0, c));
        }
        // Golfvorm.
        let wf = &a.waveform;
        let wf_rate = 100.0;
        let step = 2.0f32;
        let mut x = rect.left();
        while x < rect.right() {
            let ta = t_of(x);
            let tb = t_of(x + step);
            let ia = ((ta * wf_rate) as isize).max(0) as usize;
            let ib = ((tb * wf_rate).ceil() as usize).min(wf.len());
            if ia < ib {
                let v = wf[ia..ib].iter().cloned().fold(0.0f32, f32::max);
                let h = v * wave.height() * 0.48;
                p.line_segment([Pos2::new(x, wave.center().y - h), Pos2::new(x, wave.center().y + h)], Stroke::new(step - 0.6, theme::BORDER_STRONG()));
            }
            x += step;
        }
        // Stukjes.
        let pointer = ui.input(|i| i.pointer.hover_pos());
        let mut hover_cut: Option<usize> = None;
        for (i, sl) in m.slices.iter().enumerate() {
            let (x0, x1) = (x_of(sl.start), x_of(sl.end));
            if x1 < rect.left() || x0 > rect.right() {
                continue;
            }
            let g = &m.groups[sl.group];
            let placed = g.placed();
            // Nog niet op een pad: grijs, zodat je ziet wat er nog te doen is.
            let c = if placed { theme::led(g.color) } else { theme::BORDER_STRONG() };
            let r = Rect::from_x_y_ranges(x0 + 1.0..=x1 - 1.0, slice_band.y_range());
            let sel = self.editor.selected_slice == Some(i);
            p.rect_filled(r, 4.0, if sel || !placed { c } else { c.gamma_multiply(0.45) });
            if sel {
                p.rect_stroke(r, 4.0, Stroke::new(1.5, theme::TEXT()), egui::StrokeKind::Outside);
                p.rect_filled(Rect::from_x_y_ranges(x0..=x1, wave.y_range()), 0.0, theme::line(0.05));
            }
            if r.width() > 26.0 {
                let (mut label, col) = if !placed {
                    ("+".to_string(), theme::MUTED())
                } else if m.pages > 1 {
                    (format!("{}·{}", g.page + 1, pad_view::pad_name(g.pad)), Color32::BLACK)
                } else {
                    (pad_view::pad_name(g.pad), Color32::BLACK)
                };
                // Samen gedrukt: hoeveel pads er nog bij horen.
                if !sl.with.is_empty() && r.width() > 44.0 {
                    label.push_str(&format!(" +{}", sl.with.len()));
                }
                p.text(r.center(), Align2::CENTER_CENTER, label, FontId::new(11.0, theme::semibold()), col);
            }
            // Een stipje per extra pad, in zijn kleur, onderin het stukje.
            if !sl.with.is_empty() {
                let n = sl.with.len().min(((r.width() - 6.0) / 7.0).max(0.0) as usize);
                for (k, &w) in sl.with.iter().take(n).enumerate() {
                    let c = m.groups.get(w).map(|x| theme::led(x.color)).unwrap_or(theme::MUTED());
                    let pos = Pos2::new(r.left() + 5.0 + k as f32 * 7.0, r.bottom() - 4.0);
                    p.circle_filled(pos, 2.5, c);
                    p.circle_stroke(pos, 2.5, Stroke::new(0.8, Color32::BLACK.gamma_multiply(0.6)));
                }
            }
            // Knippunt.
            if i > 0 {
                let near = pointer.is_some_and(|pp| rect.contains(pp) && (pp.x - x0).abs() < 5.0);
                if near {
                    hover_cut = Some(i);
                }
                let active = near || self.editor.drag_cut == Some(i);
                p.line_segment([Pos2::new(x0, wave.top()), Pos2::new(x0, slice_band.bottom())], Stroke::new(if active { 2.0 } else { 1.0 }, if active { theme::ACCENT() } else { theme::line(0.25) }));
            }
        }
        // Afspeelpositie van het voorbeeld.
        if let (Some((s0, s1, _)), Some(audio)) = (self.editor.audio_preview, &self.game.audio) {
            if let Some(pos) = audio.position() {
                let pos = pos - audio.output_latency();
                if pos >= s0 - 0.05 && pos <= s1 + 0.05 {
                    let x = x_of(pos);
                    p.line_segment([Pos2::new(x, rect.top()), Pos2::new(x, rect.bottom())], Stroke::new(1.5, theme::TEXT()));
                }
            } else {
                self.editor.audio_preview = None;
            }
        }
        // Tijd-labels.
        p.text(Pos2::new(rect.left() + 6.0, rect.bottom() - 38.0), Align2::LEFT_BOTTOM, fmt_time(t0), FontId::proportional(10.5), theme::FAINT());
        p.text(Pos2::new(rect.right() - 6.0, rect.bottom() - 38.0), Align2::RIGHT_BOTTOM, fmt_time(t0 + view), FontId::proportional(10.5), theme::FAINT());
        let _ = now;

        // ---- Interactie ----
        if hover_cut.is_some() || self.editor.drag_cut.is_some() {
            ui.ctx().set_cursor_icon(CursorIcon::ResizeHorizontal);
        }
        if resp.drag_started() {
            self.editor.drag_cut = hover_cut;
        }
        if let (Some(i), Some(pp)) = (self.editor.drag_cut, resp.interact_pointer_pos())
            && resp.dragged()
        {
            let mut t = t_of(pp.x);
            // Vastklikken op tellen (Alt = vrij).
            if !ui.input(|i| i.modifiers.alt) {
                let a = &song.analysis;
                let b = a.beat_at(t);
                for cand in [a.beats.get(b), a.beats.get(b + 1)].into_iter().flatten() {
                    if ((cand - t) as f32 * zoom).abs() < 8.0 {
                        t = *cand;
                    }
                }
            }
            song.map.move_cut(i, t);
        }
        if resp.drag_stopped() && self.editor.drag_cut.take().is_some() {
            *edit = Edit::Structure;
        }
        if resp.dragged() && self.editor.drag_cut.is_none() {
            self.editor.scroll -= (resp.drag_delta().x / zoom) as f64;
        }
        let mut play: Option<(f64, f64)> = None;
        if resp.clicked()
            && let Some(pp) = resp.interact_pointer_pos()
        {
            let t = t_of(pp.x);
            if let Some(i) = song.map.slice_at_time(t) {
                self.editor.selected_slice = Some(i);
                let g = song.map.slices[i].group;
                self.editor.selected_group = Some(g);
                if song.map.groups[g].placed() {
                    self.editor.page = song.map.groups[g].page;
                }
                play = Some((song.map.slices[i].start, song.map.slices[i].end));
            }
        }
        if resp.secondary_clicked()
            && let Some(pp) = resp.interact_pointer_pos()
        {
            self.editor.context_t = t_of(pp.x);
        }
        let ct = self.editor.context_t;
        let mut structure = false;
        resp.context_menu(|ui| {
            let Some(i) = song.map.slice_at_time(ct) else {
                ui.close();
                return;
            };
            ui.label(theme::small_label(format!("Stukje {} · {}", i + 1, fmt_time(ct))));
            if ui.button(theme::icon_text(icon::CUT, "Hier knippen")).clicked() {
                if song.map.split_slice(i, ct) {
                    structure = true;
                }
                ui.close();
            }
            if ui.button(theme::icon_text(icon::LINK, "Samenvoegen met volgende")).clicked() {
                if song.map.merge_with_next(i) {
                    structure = true;
                }
                ui.close();
            }
            if ui.button(theme::icon_text(icon::ADD, "Eigen pad geven")).clicked() {
                if song.map.detach_slice(i).is_some() {
                    structure = true;
                }
                ui.close();
            }
            if ui.button(theme::icon_text(icon::PLAY, "Afspelen")).clicked() {
                play = Some((song.map.slices[i].start, song.map.slices[i].end));
                ui.close();
            }
        });
        if structure {
            self.editor.selected_slice = None;
            *edit = Edit::Structure;
        }
        ui.horizontal(|ui| {
            theme::info(ui, "Wiel = scrollen · Ctrl+wiel = zoomen\nSleep een knippunt (Alt = vrij)\nRechtsklik = knippen of samenvoegen");
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let mut z = self.editor.zoom;
                ui.spacing_mut().slider_width = 120.0;
                ui.add(egui::Slider::new(&mut z, min_zoom..=800.0).logarithmic(true).show_value(false));
                ui.label(theme::small_label("Zoom"));
                self.editor.zoom = z;
            });
        });
        if let Some((a, b)) = play {
            self.preview(a, b);
        }
    }

    fn arrange_pads(&mut self, ui: &mut egui::Ui, size: f32, edit: &mut Edit) {
        let Some(song) = self.game.song.as_mut() else { return };
        let m: &mut SongMap = &mut song.map;
        self.editor.page = self.editor.page.min(m.pages.saturating_sub(1));
        let page = self.editor.page;
        let mut frame = Frame::default();
        for (_, g) in m.groups_on_page(page) {
            frame.set(g.pad, g.color.scale(0.85));
        }
        // Bij één pagina valt er niets te kiezen: dan blijft het hele bord donker.
        for p in (0..m.pages.min(8)).filter(|_| m.pages > 1) {
            frame.set(Pad::right(p), if p == page { Rgb::WHITE.scale(0.7) } else { Rgb::new(40, 40, 48) });
        }
        let mut sel_pad: Vec<Pad> = self.editor.selected_group.and_then(|g| m.groups.get(g)).filter(|g| g.page == page).map(|g| g.pad).into_iter().collect();
        // Een stukje met pads die samen gedrukt worden: die pads ook aangeven.
        if let Some(sl) = self.editor.selected_slice.and_then(|i| m.slices.get(i))
            && !sl.with.is_empty()
        {
            for g in sl.groups() {
                if let Some(grp) = m.groups.get(g).filter(|x| x.placed() && x.page == page)
                    && !sel_pad.contains(&grp.pad)
                {
                    sel_pad.push(grp.pad);
                }
            }
        }
        let counts: Vec<(Pad, usize)> = m.groups_on_page(page).map(|(gi, g)| (g.pad, m.slices.iter().filter(|s| s.has_group(gi)).count())).collect();
        let text_fn = |p: Pad| -> Option<String> { counts.iter().find(|(pp, _)| *pp == p).map(|(_, c)| format!("×{c}")) };
        let opts = PadOptions { selected: &sel_pad, pad_text: Some(&text_fn), ..Default::default() };
        let r = pad_view::launchpad(ui, &frame, size, &mut self.editor.arrange_pad_state, &opts);
        let mut play: Option<(f64, f64)> = None;
        let mut seamless: Option<usize> = None;
        if let Some((from, to)) = r.dragged
            && from.is_grid()
            && to.is_grid()
            && let Some(g) = m.group_at(page, from)
        {
            m.move_group(g, page, to);
            *edit = Edit::Save;
        }
        if let Some(p) = r.clicked {
            if let Some(i) = p.right_index() {
                if i < m.pages {
                    self.editor.page = i;
                }
            } else if p.is_grid() {
                let existing = m.group_at(page, p);
                // Gekozen stukje dat nog op geen pad staat (lege Launchpad).
                let sel = self.editor.selected_slice.filter(|&si| si < m.slices.len());
                let unplaced = sel.map(|si| m.slices[si].group).filter(|&g| !m.groups[g].placed());
                if self.editor.chord_add
                    && let Some(si) = sel
                {
                    // Pad erbij zetten (of er weer af, als hij er al bij stond).
                    let g_here = existing.filter(|&g| m.slices[si].with.contains(&g));
                    match g_here {
                        Some(g) => {
                            m.remove_from_chord(si, g);
                        }
                        None => {
                            m.add_to_chord(si, page, p);
                        }
                    }
                    *edit = Edit::Structure;
                } else if self.editor.link_mode {
                    if let Some(si) = sel {
                        match (existing, unplaced) {
                            (Some(g), Some(u)) => m.merge_group_into(u, g),
                            (Some(g), None) => m.assign_slice(si, g),
                            (None, Some(u)) => m.place_group(u, page, p),
                            (None, None) => {
                                if let Some(newg) = m.detach_slice(si) {
                                    m.move_group(newg, page, p);
                                }
                            }
                        }
                        self.editor.selected_group = m.slices.get(si).map(|s| s.group);
                        *edit = Edit::Structure;
                    }
                } else if let (Some(si), Some(u), None) = (sel, unplaced, existing) {
                    // Klik op een lege pad: het gekozen stukje (en zijn herhalingen) komt erop.
                    m.place_group(u, page, p);
                    self.editor.selected_group = Some(u);
                    *edit = Edit::Structure;
                    // Meteen door naar het volgende stukje dat nog nergens staat.
                    let next = (si + 1..m.slices.len()).find(|&j| !m.groups[m.slices[j].group].placed());
                    self.editor.selected_slice = next.or(Some(si));
                    if let Some(j) = next {
                        play = Some((m.slices[j].start, m.slices[j].end));
                    }
                } else if let Some(g) = existing {
                    self.editor.selected_group = Some(g);
                    // Zoals bij Spelen: in de volgorde van het liedje, naadloos.
                    seamless = studio_pick(m, g, self.editor.studio_cursor);
                }
            }
        }
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            if m.pages < map::MAX_PAGES && theme::button(ui, icon::ADD, "Pagina").on_hover_text("Extra pagina met lege pads").clicked() {
                m.pages += 1;
                self.editor.page = m.pages - 1;
                *edit = Edit::Save;
            }
            let link = self.editor.link_mode;
            if theme::icon_button_sized(ui, icon::LINK, "Koppelen: kies een stukje in de tijdlijn, klik dan op een pad (lege pad = nieuwe pad)", 30.0, link).clicked() {
                self.editor.link_mode = !link;
            }
            if link {
                ui.label(RichText::new("Koppelen aan").color(theme::ACCENT()));
            }
            if let Some(g) = self.editor.selected_group.filter(|&g| m.groups.get(g).is_some_and(|g| g.placed() && g.page == page))
                && theme::button(ui, icon::CLOSE, "Leegmaken").on_hover_text("Haal dit stukje van de pad; het speelt dan vanzelf").clicked()
            {
                m.unplace_group(g);
                *edit = Edit::Structure;
            }
            theme::info(ui, "Sleep een pad om te verplaatsen · klik = luisteren · rechts = pagina's\nGrijze stukjes staan nog op geen pad: kies er een in de tijdlijn en klik op een lege pad");
        });
        let open = m.unplaced_count();
        if open > 0 {
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.label(theme::small_label(format!("{open} {} nog niet op een pad · die spelen vanzelf", if open == 1 { "stukje" } else { "stukjes" })));
                if theme::button(ui, icon::NEXT, "Volgende plaatsen").on_hover_text("Kies het eerste stukje dat nog nergens staat").clicked()
                    && let Some(j) = m.slices.iter().position(|s| !m.groups[s.group].placed())
                {
                    self.editor.selected_slice = Some(j);
                    self.editor.selected_group = Some(m.slices[j].group);
                    play = Some((m.slices[j].start, m.slices[j].end));
                }
            });
        }
        if let Some((a, b)) = play {
            self.preview(a, b);
        }
        if let Some(i) = seamless {
            let now = self.now();
            if let Some((a, b, last)) = self.game.play_like_playing(i, now) {
                self.editor.studio_cursor = Some((i, last + 1));
                self.editor.audio_preview = Some((a, b, now));
            }
        }
    }

    fn slice_panel(&mut self, ui: &mut egui::Ui, edit: &mut Edit) {
        let Some(song) = self.game.song.as_mut() else { return };
        let m = &mut song.map;
        let mut play = None;
        let mut to_light: Option<(u8, Pad)> = None;
        theme::section(ui, "Stukje", |ui| {
            let Some(i) = self.editor.selected_slice.filter(|i| *i < m.slices.len()) else {
                ui.label(theme::small_label("Kies een stukje in de tijdlijn"));
                return;
            };
            let sl = m.slices[i].clone();
            let g = &m.groups[sl.group];
            let place = if g.placed() { format!("pad {} · p{}", pad_view::pad_name(g.pad), g.page + 1) } else { "nog op geen pad · klik op een lege pad".into() };
            ui.label(theme::dim(format!("{} / {} · {} – {} · {place}", i + 1, m.slices.len(), fmt_time(sl.start), fmt_time(sl.end))));
            ui.add_space(4.0);
            // Pads die samen met de hoofdpad gedrukt worden (een akkoord).
            ui.horizontal_wrapped(|ui| {
                ui.label(theme::overline("Samen gedrukt"));
                theme::info(ui, "Pads die je tegelijk met de hoofdpad drukt: samen één stukje, elk met zijn eigen licht. Bij 'Klinkt' kies je of het geluid meteen komt of pas als je ze allemaal drukt.\nZet 'Pad erbij' aan en klik op pads om ze toe te voegen; klik nog eens om er een weer af te halen.");
            });
            let mut chord_edit: Option<(usize, bool)> = None;
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = Vec2::new(6.0, 6.0);
                let name = |g: &map::Group| if g.placed() { if m.pages > 1 { format!("{}·{}", g.page + 1, pad_view::pad_name(g.pad)) } else { pad_view::pad_name(g.pad) } } else { "geen pad".into() };
                for (k, gi) in sl.groups().enumerate() {
                    let Some(grp) = m.groups.get(gi) else { continue };
                    egui::Frame::new().fill(theme::RAISED()).corner_radius(CornerRadius::same(6)).inner_margin(egui::Margin::symmetric(8, 3)).show(ui, |ui| {
                        ui.horizontal(|ui| {
                            let (r, _) = ui.allocate_exact_size(Vec2::splat(10.0), Sense::hover());
                            ui.painter().rect_filled(r, 2.0, theme::led(grp.color));
                            ui.label(RichText::new(name(grp)).size(12.0).color(theme::TEXT()));
                            if k == 0 {
                                if !sl.with.is_empty() {
                                    ui.label(theme::small_label("hoofdpad"));
                                }
                            } else {
                                if theme::icon_button_sized(ui, icon::STAR, "Hoofdpad maken", 20.0, false).clicked() {
                                    chord_edit = Some((gi, true));
                                }
                                if theme::icon_button_sized(ui, icon::CLOSE, "Van dit stukje afhalen", 20.0, false).clicked() {
                                    chord_edit = Some((gi, false));
                                }
                            }
                        });
                    });
                }
                let on = self.editor.chord_add;
                if theme::pill(ui, if on { "Klaar" } else { "+ Pad erbij" }, on).on_hover_text("Klik daarna op pads in de Launchpad hiernaast").clicked() {
                    self.editor.chord_add = !on;
                    if !on {
                        self.editor.link_mode = false;
                    }
                }
            });
            if self.editor.chord_add {
                ui.label(RichText::new("Klik op pads om ze bij dit stukje te zetten").size(12.0).color(theme::ACCENT()));
            }
            // Hoe samen gedrukte pads klinken (voor de hele cover).
            if !sl.with.is_empty() {
                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    ui.label(theme::overline("Klinkt"));
                    let cur = if m.chord_play == map::ChordPlay::All { 1 } else { 0 };
                    let tips = [
                        "Het geluid komt meteen bij de eerste pad; de andere pads geven alleen hun licht. Er valt nooit iets stil.",
                        "Het geluid komt pas als je alle pads van dit stukje gedrukt hebt (binnen 0,3 s). Eén pad alleen doet niets.",
                    ];
                    if let Some(k) = theme::segmented(ui, &["Meteen", "Als alle pads gedrukt zijn"], cur, &tips) {
                        m.chord_play = if k == 1 { map::ChordPlay::All } else { map::ChordPlay::First };
                        *edit = Edit::Save;
                    }
                    theme::info(ui, "Geldt voor alle stukjes met meer pads in deze cover.");
                });
            }
            match chord_edit {
                Some((g, true)) if m.make_chord_main(i, g) => {
                    self.editor.selected_group = Some(g);
                    *edit = Edit::Structure;
                }
                Some((g, false)) if m.remove_from_chord(i, g) => {
                    self.editor.selected_group = m.slices.get(i).map(|s| s.group);
                    *edit = Edit::Structure;
                }
                _ => {}
            }
            let sl = m.slices[i].clone();
            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                if theme::button(ui, icon::PLAY, "Afspelen").clicked() {
                    play = Some((sl.start, sl.end));
                }
                if theme::icon_button(ui, icon::PREV, "Vorige").clicked() && i > 0 {
                    self.editor.selected_slice = Some(i - 1);
                    play = Some((m.slices[i - 1].start, m.slices[i - 1].end));
                }
                if theme::icon_button(ui, icon::NEXT, "Volgende").clicked() && i + 1 < m.slices.len() {
                    self.editor.selected_slice = Some(i + 1);
                    play = Some((m.slices[i + 1].start, m.slices[i + 1].end));
                }
                if m.groups[sl.group].placed()
                    && theme::button(ui, icon::PALETTE, "Licht van dit stukje").on_hover_text("Alleen dit stukje een ander licht geven, ook als er meer op deze pad staan").clicked()
                {
                    let g = &m.groups[sl.group];
                    to_light = Some((g.page, g.pad));
                }
                if theme::button(ui, icon::CUT, "In tweeën").clicked() && m.split_slice(i, (sl.start + sl.end) / 2.0) {
                    *edit = Edit::Structure;
                }
                if theme::button(ui, icon::LINK, "Samenvoegen").on_hover_text("Met het volgende stukje").clicked() && m.merge_with_next(i) {
                    *edit = Edit::Structure;
                }
                if theme::button(ui, icon::ADD, "Eigen pad").clicked()
                    && let Some(g) = m.detach_slice(i)
                {
                    self.editor.selected_group = Some(g);
                    *edit = Edit::Structure;
                }
            });
            // Snelle stukjes: hetzelfde stukje in tikken op dezelfde pad.
            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                ui.label(theme::overline("Tikken op deze pad"));
                let beats: Vec<f64> = song.analysis.beats.iter().copied().filter(|&b| b > sl.start && b < sl.end).collect();
                let period = song.analysis.beat_period();
                let mut cuts: Option<Vec<f64>> = None;
                for (label, tip, per_beat) in [("Per tel", "Een tik op elke tel", 1usize), ("½ tel", "Twee tikken per tel", 2), ("¼ tel", "Vier tikken per tel (heel snel)", 4)] {
                    if theme::pill(ui, label, false).on_hover_text(tip).clicked() {
                        // Tellen binnen het stukje, plus de onderverdeling daartussen.
                        let mut grid: Vec<f64> = Vec::new();
                        let first = song.analysis.beats.iter().copied().rfind(|&b| b <= sl.start).unwrap_or(sl.start);
                        let mut t = first;
                        while t < sl.end {
                            let next = beats.iter().copied().find(|&b| b > t + 1e-6).unwrap_or(t + period);
                            for k in 0..per_beat {
                                grid.push(t + (next - t) * k as f64 / per_beat as f64);
                            }
                            t = next;
                        }
                        cuts = Some(grid);
                    }
                }
                for n in [2usize, 3, 4] {
                    if theme::pill(ui, &format!("{n}×"), false).on_hover_text(format!("In {n} gelijke tikken")).clicked() {
                        cuts = Some((1..n).map(|k| sl.start + sl.duration() * k as f64 / n as f64).collect());
                    }
                }
                if let Some(c) = cuts {
                    if m.chop_slice(i, &c) > 0 {
                        *edit = Edit::Structure;
                    } else {
                        play = Some((sl.start, sl.end));
                    }
                }
            });
            // Volgende stukjes op dezelfde pad: vaker drukken en het liedje gaat verder.
            if m.groups[sl.group].placed() {
                ui.horizontal_wrapped(|ui| {
                    ui.label(theme::overline("Doorgaan op deze pad"));
                    theme::info(ui, "De volgende stukjes van het liedje komen ook op deze pad.\nDruk er een paar keer op en het liedje gaat gewoon verder,\nzonder hetzelfde stukje te herhalen.");
                    for (n, label) in [(Some(1), "+1"), (Some(2), "+2"), (Some(4), "+4"), (None, "Tot eind van het deel")] {
                        if theme::pill(ui, label, false).clicked() {
                            let (moved, g) = m.continue_on_pad(sl.group, n);
                            if moved > 0 {
                                self.editor.selected_group = Some(g);
                                *edit = Edit::Structure;
                            }
                        }
                    }
                });
            }
        });
        if let Some((page, pad)) = to_light {
            // Is het het enige stukje op de pad, dan is het licht van de pad zelf genoeg.
            let press = self.editor.selected_slice.filter(|&i| self.game.song.as_ref().and_then(|s| Some(s.map.presses_of(s.map.slices.get(i)?.group).len() > 1)).unwrap_or(false));
            self.set_studio_tab(StudioTab::Light);
            self.editor.page = page;
            self.editor.sel_pads = vec![pad];
            self.editor.sel_edges.clear();
            self.editor.press = press;
            self.editor.layer = 0;
        }
        if let Some((a, b)) = play {
            self.preview(a, b);
        }
    }

    fn section_colors(&mut self, ui: &mut egui::Ui, edit: &mut Edit) {
        let Some(song) = self.game.song.as_mut() else { return };
        theme::section(ui, "Kleuren per deel", |ui| {
            let mut names: Vec<(usize, String)> = Vec::new();
            for s in &song.analysis.sections {
                if !names.iter().any(|(l, _)| *l == s.label) {
                    names.push((s.label, s.name.clone()));
                }
            }
            egui::Grid::new("sec_colors").num_columns(2).spacing(Vec2::new(16.0, 6.0)).show(ui, |ui| {
                for (label, name) in names {
                    let cur = song.map.label_colors.get(label).copied().unwrap_or_default();
                    ui.label(name);
                    if let Some(c) = custom_color_button(ui, cur, true) {
                        song.map.set_label_color(label, c);
                        *edit = Edit::Save;
                    }
                    ui.end_row();
                }
            });
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn undo_takes_back_one_action_at_a_time_and_only_for_this_cover() {
        let song = crate::game::synthetic_song(120.0, 8, 22050, crate::song::Difficulty::Normal);
        let state = |speed: f32| {
            let mut m = song.map.clone();
            for g in &mut m.groups {
                g.lights = vec![LightFx { speed, ..LightFx::new(Shape::Glow, Rgb::WHITE) }];
            }
            m
        };
        let (a, b, c) = (state(1.0), state(1.5), state(2.0));
        let mut h = History::default();
        h.own(Some(("liedje".into(), None)));
        // Twee losse handelingen (twee presets na elkaar): twee stappen.
        h.record_frame(a.clone(), false);
        h.record_frame(b.clone(), false);
        assert_eq!(h.undo(&c), Some(b.clone()), "Ctrl+Z zet alleen de laatste handeling terug");
        assert_eq!(h.undo(&b), Some(a.clone()));
        assert_eq!(h.redo(&a), Some(b.clone()));
        // Slepen: alle beeldjes met de muis ingedrukt zijn samen één stap.
        let mut drag = History::default();
        drag.record_frame(a.clone(), true);
        drag.record_frame(b.clone(), true);
        drag.record_frame(c.clone(), false);
        assert_eq!(drag.undo(&c), Some(a.clone()));
        assert!(!drag.can_undo());
        // Een andere cover of een ander liedje: geen stappen van daarvoor.
        h.own(Some(("liedje".into(), Some(0))));
        assert!(!h.can_undo() && !h.can_redo());
    }

    #[test]
    fn switching_a_layer_onto_the_edge_buttons_sticks() {
        let before = LightFx::new(Shape::Glow, Rgb::WHITE);
        let after = LightFx { spill: true, ..before };
        let mut target = before;
        apply_diff(&before, &after, &mut target);
        assert!(target.spill, "'Ook op de randknoppen' blijft aan");
        let mut back = after;
        apply_diff(&after, &before, &mut back);
        assert!(!back.spill, "en weer uit");
    }

    #[test]
    fn studio_press_follows_the_song_order_like_playing() {
        let song = crate::game::synthetic_song(120.0, 8, 22050, crate::song::Difficulty::Normal);
        let mut m = song.map.clone();
        // Stukje 3 en 4 op dezelfde pad, stukje 9 ook (ver weg in het liedje).
        let g = m.slices[3].group;
        m.slices[4].group = g;
        m.slices[9].group = g;
        let first = m.representative_slice(g).unwrap();
        assert_eq!(studio_pick(&m, g, None), Some(first), "zonder plek: het eerste stukje van de pad");
        // Net stukje 3 gespeeld: dezelfde pad speelt nu stukje 4, niet stukje 9.
        assert_eq!(studio_pick(&m, g, Some((3, 4))), Some(4));
        // Stukje 4 gespeeld, volgende (5) is van een andere pad: dezelfde pad herhaalt 4.
        assert_eq!(studio_pick(&m, g, Some((4, 5))), Some(4));
        // Bewerk je per druk, dan loop je alle drukken van de pad af en begint het opnieuw.
        assert_eq!([3, 4, 9].map(|i| next_press(&m, g, i)), [Some(4), Some(9), Some(first)]);
        assert_eq!(next_press(&m, g, 5), None);
        // De pad van het volgende stukje speelt dat.
        let other = m.slices[5].group;
        assert_eq!(studio_pick(&m, other, Some((4, 5))), Some(5));
    }

    #[test]
    fn dropping_a_preset_inserts_its_layers_in_order_without_replacing_existing_lights() {
        let ctx = egui::Context::default();
        let existing = LightFx::new(Shape::Glow, Rgb::WHITE);
        let drawing = LightFx::drawn(42);
        let pulse = LightFx { delay: 0.4, ..LightFx::new(Shape::Pulse, Rgb::BLUE) };
        let preset = PresetDrag { layers: vec![drawing, pulse], base: None, paint: false, order: None };
        let bounds = std::cell::Cell::new(Rect::NOTHING);
        let lights = std::cell::RefCell::new(vec![existing, existing]);
        let mut draw = |ui: &mut egui::Ui| {
            let (rect, response) = ui.allocate_exact_size(Vec2::new(240.0, 14.0), Sense::hover());
            bounds.set(rect);
            match layer_drop_target(ui, &response, rect.center().y) {
                Some(LayerDrop::Preset(payload)) => {
                    assert!(payload.fits());
                    payload.insert_at(&mut lights.borrow_mut(), 1, Rgb::GREEN);
                }
                Some(LayerDrop::Move(from)) => {
                    move_layers(&mut lights.borrow_mut(), &[from], 0);
                }
                None => {}
            }
        };
        ctx.run_ui(egui::RawInput::default(), &mut draw).textures_delta.clear();
        let pos = bounds.get().center();
        let input = |pressed| egui::RawInput {
            events: vec![egui::Event::PointerMoved(pos), egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE }],
            ..Default::default()
        };
        ctx.run_ui(input(true), &mut draw).textures_delta.clear();
        egui::DragAndDrop::set_payload(&ctx, preset.clone());
        ctx.run_ui(input(false), &mut draw).textures_delta.clear();
        assert_eq!(*lights.borrow(), [existing, drawing, pulse, existing]);
        assert!(preset.fits(), "geen grens: er kan altijd nog meer bij");
        // Een randpreset in de lagenlijst slepen wordt een randlaag.
        let look = crate::lights::edge::EdgeLook::default();
        ctx.run_ui(input(true), &mut draw).textures_delta.clear();
        egui::DragAndDrop::set_payload(&ctx, super::super::edge_panel::EdgeDrag(look));
        ctx.run_ui(input(false), &mut draw).textures_delta.clear();
        assert_eq!(lights.borrow().len(), 5);
        assert_eq!(lights.borrow()[1].shape, Shape::Edge);
        // Een laag uit de lijst zelf loslaten: verplaatsen (hier naar boven), niets erbij.
        ctx.run_ui(input(true), &mut draw).textures_delta.clear();
        egui::DragAndDrop::set_payload(&ctx, LayerDrag(4));
        ctx.run_ui(input(false), &mut draw).textures_delta.clear();
        assert_eq!(lights.borrow().len(), 5);
        assert_eq!(lights.borrow()[0], existing);
        assert_eq!(lights.borrow()[2].shape, Shape::Edge, "de rest schuift door");
    }

    #[test]
    fn layers_can_be_moved_together_and_edited_from_the_menu() {
        let a = LightFx::new(Shape::Glow, Rgb::RED);
        let b = LightFx::new(Shape::Ripple, Rgb::BLUE);
        let edge = LightFx::edge(&crate::lights::edge::EdgeLook::default());
        let arrow = LightFx::new(Shape::Sweep, Rgb::GREEN);
        // Randlicht boven de pijl schuiven.
        let mut lights = vec![a, arrow, b, edge];
        let at = move_layers(&mut lights, &[3], 1);
        assert_eq!(lights, [a, edge, arrow, b]);
        assert_eq!(at, [1]);
        // Twee gekozen lagen samen omlaag en helemaal naar boven.
        let at = apply_layer_act(&mut lights, &[0, 1], LayerAct::Down);
        assert_eq!(lights, [arrow, a, edge, b]);
        assert_eq!(at, [1, 2]);
        let at = apply_layer_act(&mut lights, &[2, 3], LayerAct::Top);
        assert_eq!(lights, [edge, b, arrow, a]);
        assert_eq!(at, [0, 1]);
        // Kleur, snelheid, blijven en anker voor alle gekozen lagen tegelijk.
        apply_layer_act(&mut lights, &[2, 3], LayerAct::Color(Rgb::WHITE));
        apply_layer_act(&mut lights, &[2, 3], LayerAct::Speed(2.0));
        apply_layer_act(&mut lights, &[2, 3], LayerAct::Seconds(4.0));
        apply_layer_act(&mut lights, &[2, 3], LayerAct::Anchor(Some((1, 2))));
        for fx in &lights[2..] {
            assert_eq!((fx.color, fx.speed, fx.length, fx.latch), (Rgb::WHITE, 2.0, 4.0, 0));
            assert_eq!(fx.anchor_pos(), Some((1.0, 2.0)));
        }
        assert_eq!(lights[1], b, "niet gekozen lagen blijven gelijk");
        // Dupliceren komt achter de keuze; verwijderen haalt alle gekozen weg.
        let at = apply_layer_act(&mut lights, &[0, 1], LayerAct::Duplicate);
        assert_eq!(lights.len(), 6);
        assert_eq!(at, [2, 3]);
        assert_eq!(lights[2], edge);
        apply_layer_act(&mut lights, &[2, 3, 99], LayerAct::Delete);
        assert_eq!(lights.len(), 4);
    }

    #[test]
    fn a_pad_can_have_many_more_than_four_layers() {
        let a = LightFx::new(Shape::Glow, Rgb::RED);
        let mut lights = vec![a; 4];
        insert_choice(&mut lights, None, vec![a; 20]);
        assert_eq!(lights.len(), 24);
        put_layers(&mut lights, 23, &[a, a, a]);
        assert_eq!(lights.len(), 26);
    }

    #[test]
    fn picker_preserves_other_layers_when_adding_or_replacing() {
        let a = LightFx::new(Shape::Glow, Rgb::RED);
        let b = LightFx::new(Shape::Ripple, Rgb::BLUE);
        let drawing = LightFx::drawn(42);
        let mut lights = vec![a, b];
        insert_choice(&mut lights, Some(0), vec![drawing, a, drawing, a]);
        assert_eq!(lights, [drawing, a, drawing, a, b], "laag 1 vervangen, de rest erachter, b blijft");
        insert_choice(&mut lights, Some(1), vec![b, a]);
        assert_eq!(lights, [drawing, b, a, drawing, a, b]);
        insert_choice(&mut lights, None, vec![a]);
        assert_eq!(lights, [drawing, b, a, drawing, a, b, a]);
    }

    #[test]
    fn favorite_application_preserves_exact_colors_and_all_saved_layers() {
        let a = LightFx { delay: 0.3, ..LightFx::new(Shape::CenterSweep, Rgb::RED) };
        let b = LightFx { speed: 1.01, ..LightFx::new(Shape::Pulse, Rgb::BLUE) };
        let mut lights = vec![b; 4];
        PresetDrag { layers: vec![a, b], base: None, paint: false, order: None }.apply(&mut lights, 3, Rgb::GREEN);
        assert_eq!(lights, [a, b]);
        PresetDrag { layers: vec![a], base: Some(Rgb::RED), paint: false, order: None }.apply(&mut lights, 1, Rgb::GREEN);
        assert_eq!(lights[1].color, Rgb::GREEN);
    }

    #[test]
    fn painting_presets_keep_their_colour_and_give_it_to_the_pad() {
        let a = LightFx::new(Shape::Ripple, Rgb::RED);
        let d = PresetDrag { layers: vec![a], base: None, paint: true, order: None };
        let mut lights = vec![LightFx::new(Shape::Glow, map::PLAIN)];
        d.apply(&mut lights, 0, map::PLAIN);
        assert_eq!(lights[0].color, Rgb::RED, "het effect wordt niet grijs");
        assert_eq!(d.pad_color(), Some(Rgb::RED), "de pad krijgt de effectkleur");
        let drawn = PresetDrag { layers: vec![LightFx::drawn(7)], base: None, paint: true, order: None };
        assert_eq!(drawn.pad_color(), None, "tekeningen hebben eigen kleuren");
    }

    #[test]
    fn combination_presets_fill_the_layers_from_the_chosen_one() {
        let a = LightFx::new(Shape::Glow, Rgb::RED);
        let b = LightFx::new(Shape::Ripple, Rgb::BLUE);
        let mut lights = vec![a];
        put_layers(&mut lights, 0, &[b, b]);
        assert_eq!(lights, vec![b, b], "laag 1 vervangen, laag 2 erbij");
        let mut lights = vec![a, a, a];
        put_layers(&mut lights, 2, &[b, b, b]);
        assert_eq!(lights.len(), 5, "alle lagen van de combinatie, zonder grens");
        assert_eq!(lights[..2], [a, a]);
        let mut lights = Vec::new();
        put_layers(&mut lights, 3, &[b]);
        assert_eq!(lights, vec![b], "lege pad: gewoon de eerste laag");
    }
}
