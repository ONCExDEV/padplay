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
            StudioTab::Light => t!("Licht", "Lights"),
            StudioTab::Arrange => t!("Indeling", "Layout"),
            StudioTab::Record => t!("Opnemen", "Record"),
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
    fn name(self) -> std::borrow::Cow<'static, str> {
        match self {
            PresetFilter::All => t!("Alle soorten", "All kinds").into(),
            PresetFilter::Projects => t!("Uit projecten", "From projects").into(),
            PresetFilter::Edge => t!("Randlicht", "Edge lights").into(),
            PresetFilter::Cat(c) => c.label(),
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
        ui.label(theme::strong(t!("Licht per druk", "Lights per press")));
        theme::info(
            ui,
            t!("Druk je vaker op deze pad, dan speelt elke druk een volgend stukje.\n'Elke druk' = het gewone licht van de pad.\nKies een nummer om alleen die druk een ander licht te geven. Druk je daarna op de pad, dan ga je naar de volgende druk.\nCtrl+C / Ctrl+V werkt ook van druk naar druk.", "Press this pad more than once and every press plays the next slice.\n'Every press' = the pad's normal lights.\nPick a number to give only that press different lights. Press the pad after that to move on to the next press.\nCtrl+C / Ctrl+V also works from press to press."),
        );
        if own > 0 {
            ui.label(theme::small_label(tf!("{own} eigen", "{own} of its own")));
        }
    });
    ui.add_space(4.0);
    egui::ScrollArea::vertical().id_salt("press_picker").max_height(104.0).auto_shrink([false, true]).show(ui, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(4.0, 4.0);
            if theme::pill(ui, t!("Elke druk", "Every press"), current.is_none())
                .on_hover_text(t!("Het gewone licht van de pad, voor elke druk zonder eigen licht", "The pad's normal lights, for every press without its own lights"))
                .clicked()
            {
                *act = Some(PressAct::Pick(None));
            }
            for (k, &i) in presses.iter().enumerate() {
                let sel = current == Some(i);
                let special = m.has_press_light(i, g);
                let (r, resp) = ui.allocate_exact_size(Vec2::new(30.0, 26.0), Sense::click());
                resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, sel, tf!("Druk {}", "Press {}", k + 1)));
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
                let tip = tf!(
                    "Druk {} · {} in het liedje\n{}",
                    "Press {} · {} into the song\n{}",
                    k + 1,
                    fmt_time(m.slices[i].start),
                    if special { t!("Heeft een eigen licht", "Has its own lights") } else { t!("Zelfde licht als de pad · klik om te veranderen", "Same lights as the pad · click to change") }
                );
                if resp.on_hover_text(tip).clicked() {
                    *act = Some(PressAct::Pick(Some(i)));
                }
            }
        });
    });
    if let Some((k, i)) = current.and_then(|i| Some((presses.iter().position(|&x| x == i)?, i))) {
        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(tf!("Je bewerkt alleen druk {}", "You are editing press {} only", k + 1)).size(12.0).color(theme::ACCENT()));
            if m.has_press_light(i, g)
                && ui
                    .small_button(theme::icon_text(icon::UNDO, t!("Zelfde als de pad", "Same as the pad")))
                    .on_hover_text(t!("Het eigen licht van deze druk weghalen", "Remove this press's own lights"))
                    .clicked()
            {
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
    /// De inspector toont de pad zelf (kleur, gloed) in plaats van zijn lichten.
    insp_pad: bool,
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
    /// De drums zoals ze bij het nakijken klinken, met de nieuwe opname erin.
    pub(super) heard: Option<super::studio::Heard>,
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
            insp_pad: false,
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
            heard: None,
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
            let r = theme::swatch(ui, theme::led(*c), *value == *c, 22.0).on_hover_text(tf!("{} · rechtsklik = uit de rij", "{} · right-click = remove from the row", c.to_hex()));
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
    if let Some(i) = theme::segmented(
        ui,
        &[t!("Ingedrukte pad", "Pressed pad"), t!("Vaste pad", "Fixed pad")],
        current,
        &[
            t!("Het effect begint bij de pad die je indrukt", "The effect starts at the pad you press"),
            t!("Het effect begint altijd bij de gekozen pad, welke pad je ook indrukt", "The effect always starts at the chosen pad, whichever pad you press"),
        ],
    ) {
        if i == 0 {
            fx.set_anchor(None);
        } else if fx.anchor == 0 {
            fx.set_anchor(Some(own.unwrap_or((3, 3))));
        }
    }
    if fx.anchor != 0 {
        ui.label(theme::small_label(t!("Klik de pad aan waar het effect begint. Omlijnd = de pad die je bewerkt.", "Click the pad where the effect starts. Outlined = the pad you are editing.")));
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
            ui.label(theme::small_label(t!("Een tekening die niet meeschuift met de pad, blijft op haar eigen plek.", "A drawing that does not move with the pad stays in its own place.")));
        }
    }
    fx.anchor != before
}

/// Bewerkt een randlichtlaag: welke animatie, welke kleuren en hoe zwak de rustige stand is.
/// Blijven, snelheid en helderheid regelen de gewone vakken van de laag.
fn edge_layer_editor(ui: &mut egui::Ui, fx: &mut LightFx, recent: &[Rgb]) -> bool {
    use crate::lights::edge::EdgeAnim;
    let before = *fx;
    ui.label(theme::small_label(t!(
        "Licht op de pijlknoppen boven en rechts (en het logo), gestart door een druk op deze pad.",
        "Lights on the arrow buttons at the top and right (and the logo), started by pressing this pad."
    )));
    ui.label(theme::overline(t!("Animatie", "Animation")));
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = Vec2::new(5.0, 5.0);
        for a in EdgeAnim::ALL {
            if theme::pill(ui, a.name(), fx.edge_anim == a).on_hover_text(a.hint()).clicked() {
                fx.edge_anim = a;
            }
        }
    });
    if fx.edge_anim.uses_colors() {
        ui.label(theme::overline(t!("Kleuren", "Colours")));
        let mut list = fx.color_list();
        super::designer::color_list_editor(ui, &mut list, &mut fx.hard, recent);
        if list.n > 0 {
            fx.color = list.colors[0];
        }
        fx.stops = list;
    }
    if fx.edge_anim.uses_low() {
        let mut l = fx.edge_low * 100.0;
        theme::row(ui, t!("Zwakste stand", "Dimmest level"), |ui| {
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
        theme::toggle(ui, &mut custom).on_hover_text(t!("Uit gebruikt de originele kleuren van de tekening", "Off uses the drawing's original colours"));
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
        theme::swatch(ui, theme::led(current), false, 22.0).on_hover_text(tf!("{} · klik = andere kleur", "{} · click = other colour", current.to_hex()))
    } else {
        theme::icon_button_sized(ui, icon::PALETTE, t!("Eigen kleur kiezen", "Choose your own colour"), 24.0, false)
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
            if theme::button(ui, icon::CHECK, t!("Toepassen", "Apply")).clicked() {
                out = Some(new);
                ui.close();
            }
            if ui.button(t!("Annuleren", "Cancel")).clicked() {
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
    theme::fold(ui, "pm_color", t!("Kleur", "Colour"), "", true, |ui| {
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
                if theme::swatch(ui, theme::led(c), false, 22.0).on_hover_text(t!("Neonkleur: zet ook neon aan", "Neon colour: also turns on neon")).clicked() {
                    pick(PadAction::NeonColor(c), ui, false);
                }
            }
        });
        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            let tip = if info.multi {
                t!("De gekozen pads krijgen elk een andere kleur", "Each selected pad gets a different colour")
            } else {
                t!("Alle pads op deze pagina krijgen elk een andere kleur", "Every pad on this page gets a different colour")
            };
            if theme::pill(ui, t!("Elke pad een andere kleur", "A different colour for every pad"), false).on_hover_text(tip).clicked() {
                pick(PadAction::Spread, ui, false);
            }
            if theme::pill(ui, t!("Verrassing", "Surprise"), false).on_hover_text(t!("Willekeurige kleuren", "Random colours")).clicked() {
                pick(PadAction::Shuffle, ui, false);
            }
        });
    });
    ui.add_space(4.0);

    // ---- Lichteffect ----
    let shape_name = info.shape.map_or(t!("geen", "none").into(), |s| lights::names::shown(s.name()));
    theme::fold(ui, "pm_light", t!("Lichteffect", "Light effect"), &shape_name, true, |ui| {
        theme::row(ui, "Neon", |ui| {
            let mut neon = info.neon;
            if theme::toggle(ui, &mut neon).on_hover_text(t!("Felle kleur, witte kern, bredere gloed", "Bright colour, white core, wider glow")).changed() {
                pick(PadAction::Neon(neon), ui, false);
            }
        });
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(6.0, 6.0);
            for s in QUICK_SHAPES {
                if theme::pill(ui, &lights::names::shown(s.name()), info.shape == Some(s)).clicked() {
                    pick(PadAction::Shape(s), ui, false);
                }
            }
        });
        if !info.mine.is_empty() {
            ui.add_space(6.0);
            ui.label(theme::small_label(t!("Van mij", "Mine")));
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
        if theme::button(ui, icon::PALETTE, t!("Licht-ontwerper…", "Light designer…"))
            .on_hover_text(t!("Eigen effect maken: kleuren, timing, helderheid en meer", "Make your own effect: colours, timing, brightness and more"))
            .clicked()
        {
            pick(PadAction::Designer, ui, true);
        }
        if theme::button(ui, icon::EDIT, t!("Licht tekenen…", "Draw lights…")).on_hover_text(t!("Zelf een licht tekenen, beeldje voor beeldje", "Draw your own lights, frame by frame")).clicked() {
            pick(PadAction::Draw, ui, true);
        }
    });
    ui.add_space(4.0);

    // ---- Duur ----
    let dur_sum = if info.length == 0.0 { t!("normaal", "normal").to_string() } else { format!("{} s", fmt_num(info.length)) };
    theme::fold(ui, "pm_length", t!("Hoe lang het licht doorgaat", "How long the light goes on"), &dur_sum, true, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(6.0, 6.0);
            for len in LENGTHS {
                let on = if len == 0.0 { info.length == 0.0 } else { (info.length - len).abs() < 0.01 };
                if theme::pill(ui, &length_name(len), on).clicked() {
                    pick(PadAction::Length(len), ui, false);
                }
            }
        });
        theme::row(ui, t!("Eigen duur", "Custom length"), |ui| {
            if theme::pill(ui, t!("Toepassen", "Apply"), false).clicked() {
                pick(PadAction::Length(nums.length), ui, false);
            }
            if theme::number(ui, &mut nums.length, 0.1..=lights::fx::MAX_LENGTH, 2, " s") {
                pick(PadAction::Length(nums.length), ui, false);
            }
        });
    });
    ui.add_space(4.0);

    // ---- Vaker drukken ----
    theme::fold(ui, "pm_more", t!("Vaker op deze pad drukken", "Press this pad more often"), "", false, |ui| {
        ui.horizontal(|ui| {
            ui.label(theme::overline(t!("Doorgaan", "Continue")));
            theme::info(
                ui,
                t!(
                    "De volgende stukjes van het liedje komen ook op deze pad.\nDruk er een paar keer op en het liedje gaat gewoon verder.",
                    "The next slices of the song go on this pad too.\nPress it a few times and the song simply carries on."
                ),
            );
        });
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(6.0, 6.0);
            for (n, label) in [(Some(1), "+1"), (Some(2), "+2"), (Some(4), "+4"), (None, t!("tot eind van het deel", "to the end of the part"))] {
                if theme::pill(ui, label, false).on_hover_text(t!("Volgende stukjes ook op deze pad", "Next slices on this pad too")).clicked() {
                    pick(PadAction::Continue(n), ui, true);
                }
            }
        });
        theme::row(ui, t!("Eigen aantal stukjes", "Your own number of slices"), |ui| {
            if theme::pill(ui, t!("Toepassen", "Apply"), false).clicked() {
                pick(PadAction::Continue(Some(nums.more.round().max(1.0) as usize)), ui, true);
            }
            theme::number(ui, &mut nums.more, 1.0..=64.0, 0, "");
        });
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            ui.label(theme::overline(t!("Tikken", "Taps")));
            theme::info(
                ui,
                t!(
                    "Elk stukje van deze pad wordt in tikken gehakt.\nEigen waarde in tellen: 1 = per tel, 0,5 = per halve tel, 0,25 = per kwart tel, 2 = om de twee tellen.",
                    "Every slice on this pad is chopped into taps.\nYour own value in beats: 1 = every beat, 0.5 = every half beat, 0.25 = every quarter beat, 2 = every two beats."
                ),
            );
        });
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(6.0, 6.0);
            for (step, label) in [(1.0, t!("per tel", "every beat")), (0.5, t!("per ½ tel", "every ½ beat")), (0.25, t!("per ¼ tel", "every ¼ beat")), (2.0, t!("per 2 tellen", "every 2 beats"))] {
                if theme::pill(ui, label, false).clicked() {
                    pick(PadAction::Chop(step), ui, true);
                }
            }
        });
        theme::row(ui, t!("Elke zoveel tellen", "Every so many beats"), |ui| {
            if theme::pill(ui, t!("Toepassen", "Apply"), false).clicked() {
                pick(PadAction::Chop(nums.step), ui, true);
            }
            theme::number(ui, &mut nums.step, 0.0625..=16.0, 3, t!(" tel", " beats"));
        });
    });
    ui.data_mut(|d| d.insert_temp(num_id, nums));

    // ---- Acties ----
    ui.add_space(6.0);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        if theme::button(ui, icon::PLAY, t!("Voorbeeld", "Preview")).clicked() {
            pick(PadAction::Preview, ui, false);
        }
        if theme::icon_button(ui, icon::COPY, t!("Kleur en effect kopiëren", "Copy colour and effect")).clicked() {
            pick(PadAction::Copy, ui, true);
        }
        ui.add_enabled_ui(info.can_paste, |ui| {
            if theme::icon_button(ui, icon::PASTE, t!("Plakken", "Paste")).clicked() {
                pick(PadAction::Paste, ui, true);
            }
        });
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if theme::button(ui, icon::DELETE, t!("Effect weg", "Remove effect")).clicked() {
                pick(PadAction::ClearFx, ui, true);
            }
        });
    });
}

/// Getal zonder overbodige nullen, met een komma ("2,5", "4").
pub(super) fn light_favorite_button(ui: &mut egui::Ui, saved: bool) -> bool {
    let (icon, label) = if saved { (icon::HEART_FILL, t!("Uit favorieten", "Remove from favourites")) } else { (icon::HEART, t!("Favoriet maken", "Add to favourites")) };
    theme::button(ui, icon, label).clicked()
}

pub(super) fn fmt_num(v: f32) -> String {
    let s = format!("{v:.2}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if crate::i18n::english() { s.to_owned() } else { s.replace('.', ",") }
}

/// Snelle keuzes voor de duur van het licht (0 = automatisch).
const LENGTHS: [f32; 6] = [0.0, 2.0, 4.0, 8.0, 10.0, 16.0];

fn length_name(len: f32) -> String {
    if len == 0.0 { t!("Normaal", "Normal").into() } else { format!("{} s", fmt_num(len)) }
}

/// Duur van een lichteffect kiezen: snelle knoppen plus een schuifje. Geeft true bij een wijziging.
fn length_picker(ui: &mut egui::Ui, fx: &mut LightFx) -> bool {
    let mut changed = false;
    let cycle = fx.cycle() as f32;
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = Vec2::new(5.0, 5.0);
        for len in LENGTHS {
            let on = (fx.length - len).abs() < 0.01;
            if theme::pill(ui, &length_name(len), on).clicked() {
                fx.length = len;
                changed = true;
            }
        }
    });
    let mut len = fx.length;
    let slider = egui::Slider::new(&mut len, 0.0..=lights::fx::MAX_LENGTH)
        .step_by(0.05)
        .custom_formatter(move |v, _| if v == 0.0 { tf!("automatisch ({cycle:.2} s)", "automatic ({cycle:.2} s)") } else { format!("{v:.2} s") });
    if ui
        .add(slider)
        .on_hover_text(t!(
            "De duur vanaf het moment dat het licht begint. Een kortere duur versnelt de animatie.",
            "The length from the moment the light starts. A shorter length speeds up the animation."
        ))
        .changed()
    {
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
        ui.label(theme::overline(t!("Op de Launchpad", "On the Launchpad")));
        theme::info(
            ui,
            t!("Wanneer de padkleur zelf brandt tijdens het spelen. Altijd: zwak, zodat je ziet waar de pad is. Na een druk: pas als je erop drukt, een aantal seconden of tot je een andere pad indrukt. Nooit: alleen je lichteffecten.\nOp een lege Launchpad branden pads met 'Na een druk' ook.", "When the pad colour itself is lit while you play. Always: dimly, so you can see where the pad is. After a press: only once you press it, for a number of seconds or until you press another pad. Never: only your light effects.\nOn an empty Launchpad, pads set to 'After a press' light up too."),
        );
    });
    let shows = [PadShow::Always, PadShow::Press, PadShow::Off];
    let cur = shows.iter().position(|s| *s == glow.show).unwrap_or(0);
    if let Some(i) = theme::segmented(
        ui,
        &[t!("Altijd", "Always"), t!("Na een druk", "After a press"), t!("Nooit", "Never")],
        cur,
        &[
            t!("Altijd zwak in de padkleur", "Always dim in the pad colour"),
            t!("Pas als je erop drukt", "Only when you press it"),
            t!("De padkleur brandt niet; alleen de lichteffecten", "The pad colour stays off; only the light effects show"),
        ],
    ) {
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
            for (label, stay) in [("0,5 s", 0.5), ("1 s", 1.0), ("2 s", 2.0), ("4 s", 4.0), (t!("Tot de volgende pad", "Until the next pad"), 0.0)] {
                if theme::pill(ui, label, (glow.stay - stay).abs() < 1e-3).clicked() {
                    glow.stay = stay;
                    changed = true;
                }
            }
        });
        ui.horizontal(|ui| {
            ui.label(theme::small_label(t!("Blijft", "Stays on")));
            let mut stay = glow.stay;
            let slider = egui::Slider::new(&mut stay, 0.0..=30.0)
                .step_by(0.05)
                .custom_formatter(|v, _| if v == 0.0 { t!("tot de volgende pad", "until the next pad").to_string() } else { format!("{v:.2} s") });
            if ui.add(slider).changed() {
                glow.stay = stay;
                changed = true;
            }
        });
        ui.horizontal(|ui| {
            ui.label(theme::small_label(t!("Uitdoven", "Fade out")));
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
            ui.label(theme::small_label(t!("Snelheid", "Speed")));
            let mut speed = glow.speed;
            if ui.add(egui::Slider::new(&mut speed, 0.05..=8.0).logarithmic(true).custom_formatter(|v, _| tf!("{v:.2}× per s", "{v:.2}× per s"))).changed() {
                glow.speed = speed;
                changed = true;
            }
        });
    }
    ui.horizontal(|ui| {
        ui.label(theme::small_label(t!("Helderheid", "Brightness")));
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
        ui.label(theme::small_label(if glow.show == PadShow::Press { t!("voorbeeld: een druk elke 3 s", "preview: one press every 3 s") } else { "voorbeeld" }));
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
        if theme::pill(ui, t!("Eén keer", "Once"), mode == Mode::Once).on_hover_text(t!("De animatie speelt één keer en dooft dan uit", "The animation plays once and then fades out")).clicked()
            && mode != Mode::Once
        {
            fx.held = false;
            fx.latch = 0;
            fx.length = 0.0;
            changed = true;
        }
        if theme::pill(ui, t!("Seconden", "Seconds"), mode == Mode::Seconds)
            .on_hover_text(t!(
                "Het licht blijft een vast aantal seconden (de animatie loopt door of herhaalt)",
                "The light stays on for a fixed number of seconds (the animation carries on or repeats)"
            ))
            .clicked()
            && mode != Mode::Seconds
        {
            fx.held = false;
            fx.latch = 0;
            if fx.length <= 0.0 {
                fx.length = 2.0;
            }
            changed = true;
        }
        if theme::pill(ui, t!("Tot de volgende pad", "Until the next pad"), mode == Mode::Next)
            .on_hover_text(t!("Het licht blijft tot je een andere pad indrukt en dooft dan uit", "The light stays on until you press another pad, then fades out"))
            .clicked()
            && mode != Mode::Next
        {
            fx.held = false;
            fx.latch = 1;
            changed = true;
        }
        if theme::pill(ui, t!("Zolang je vasthoudt", "While you hold"), mode == Mode::Held)
            .on_hover_text(t!(
                "Het licht blijft zolang je de pad ingedrukt houdt en dooft uit als je loslaat. Staat het op het volle beeld stil, dan blijft het op die kleur tot je loslaat.",
                "The light stays on while you hold the pad and fades out when you let go. If it freezes on the full picture, it keeps that colour until you let go."
            ))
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
            ui.label(theme::small_label(tf!("Duurt {} s (de natuurlijke duur van de animatie).", "Lasts {} s (the animation's own length).", fmt_num(fx.cycle() as f32))));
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
            ui.label(theme::small_label(t!(
                "Blijft zolang je de pad vasthoudt (minstens één keer de animatie). Bij loslaten dooft hij uit met de uitdoof-tijd.",
                "Stays on while you hold the pad (at least one run of the animation). When you let go it fades out over the fade-out time."
            )));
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
        ui.label(t!("Stilstaan op het volle beeld", "Freeze on the full picture"));
        theme::info(
            ui,
            t!("De animatie speelt tot het gekozen punt en blijft dan op volle kleur staan, bijvoorbeeld een lijn die helemaal naar links is gelopen. Pas bij loslaten, de volgende pad of na de seconden (wat je bij Blijven koos) dooft hij uit met de uitdoof-tijd.\nIn de lichttijdlijn sleep je het ruitje op de balk om het punt te kiezen.", "The animation plays up to the chosen point and then stays there in full colour, for example a line that has moved all the way to the left. It fades out over the fade-out time only when you let go, press the next pad or the seconds are over (whatever you chose under Stays on).\nIn the light timeline, drag the diamond on the bar to choose the point."),
        );
    });
    if fx.freeze > 0.0 {
        let cycle = fx.cycle() as f32;
        let mut at = fx.freeze * 100.0;
        let slider = egui::Slider::new(&mut at, 1.0..=100.0).step_by(1.0).custom_formatter(move |v, _| tf!("op {v:.0} % ({:.2} s)", "at {v:.0} % ({:.2} s)", v as f32 / 100.0 * cycle));
        if ui.add(slider).on_hover_text(t!("Waar in de animatie hij blijft staan: 100 % = het eindbeeld", "Where in the animation it freezes: 100 % = the last picture")).changed() {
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
        ui.label(theme::overline(t!("Blijven tot de volgende", "Stay until the next")));
        theme::info(
            ui,
            t!("Groep 1: het licht blijft tot je een andere pad indrukt (ook een pad zonder licht), en dooft dan uit met de uitdoof-tijd.\nGroep 2–8: blijft staan tot een pad met een blijvend licht in dezelfde groep. Zo kan bv. een achtergrondlicht blijven terwijl groep 1 wisselt.", "Group 1: the light stays on until you press another pad (even one without lights), then fades out over the fade-out time.\nGroups 2–8: stays on until a pad with a staying light in the same group. That way a background light can stay while group 1 changes."),
        );
    });
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = Vec2::new(4.0, 4.0);
        if theme::pill(ui, t!("Uit", "Off"), *latch == 0).clicked() && *latch != 0 {
            *latch = 0;
            changed = true;
        }
        for g in 1..=crate::lights::fx::LATCH_GROUPS {
            if theme::pill(ui, &g.to_string(), *latch == g).on_hover_text(tf!("Groep {g}", "Group {g}")).clicked() && *latch != g {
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

/// Kleuren voor het hele liedje in één keer.
#[derive(Clone, Copy)]
enum SongColors {
    /// Plek in `color_themes()`.
    Theme(usize),
    One(Rgb),
    NoLights,
}

/// Wat je bij Licht met de muis kunt doen, in rustige kolommen (zoveel als er passen).
fn light_tips(ui: &egui::Ui, area: Rect) {
    let tips = [
        (t!("Preset slepen", "Drag a preset"), t!("naar een pad", "onto a pad")),
        (t!("Pad slepen", "Drag a pad"), t!("kopieert zijn licht", "copies its lights")),
        (t!("Rechtsklik", "Right-click"), t!("snelmenu van een pad", "a pad's quick menu")),
        (t!("Ctrl + klik", "Ctrl + click"), t!("meer pads kiezen", "select more pads")),
        (t!("Rand aanklikken", "Click the edge"), t!("eigen randlicht", "its own lights")),
    ];
    let n = ((area.width() / 132.0).floor() as usize).clamp(1, tips.len());
    let w = area.width() / n as f32;
    let y = area.top() + 24.0;
    for (i, (what, does)) in tips.into_iter().take(n).enumerate() {
        let x = area.left() + (i as f32 + 0.5) * w;
        ui.painter().text(Pos2::new(x, y), Align2::CENTER_CENTER, what, FontId::new(12.5, theme::semibold()), theme::MUTED());
        ui.painter().text(Pos2::new(x, y + 18.0), Align2::CENTER_CENTER, does, FontId::proportional(11.5), theme::FAINT());
    }
}

/// Kleurthema's, "alles één kleur" en alle lichten weg: voor het hele liedje.
fn song_colors(ui: &mut egui::Ui) -> Option<SongColors> {
    let mut act = None;
    ui.label(theme::overline(t!("Kleurthema", "Colour theme")));
    ui.spacing_mut().item_spacing.y = 2.0;
    for (i, (name, colors)) in crate::device::color::color_themes().iter().enumerate() {
        let (rect, r) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 28.0), Sense::click());
        r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, *name));
        if r.hovered() {
            ui.painter().rect_filled(rect, CornerRadius::same(theme::PILL), theme::HOVER());
        }
        ui.painter().text(Pos2::new(rect.left() + 8.0, rect.center().y), Align2::LEFT_CENTER, *name, FontId::proportional(13.0), theme::TEXT());
        for (k, c) in colors.iter().rev().enumerate() {
            ui.painter().circle_filled(Pos2::new(rect.right() - 14.0 - k as f32 * 16.0, rect.center().y), 6.0, theme::led(*c));
        }
        if r.on_hover_text(t!("Elk deel van het liedje krijgt een kleur uit dit thema", "Every part of the song gets a colour from this theme")).clicked() {
            act = Some(SongColors::Theme(i));
        }
    }
    ui.add_space(8.0);
    ui.label(theme::overline(t!("Alles één kleur", "All one colour")));
    ui.add_space(2.0);
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = Vec2::new(4.0, 4.0);
        for c in ONE_COLORS {
            if theme::swatch(ui, theme::led(c), false, 20.0).on_hover_text(c.to_hex()).clicked() {
                act = Some(SongColors::One(c));
            }
        }
    });
    ui.add_space(8.0);
    if theme::button(ui, icon::DELETE, t!("Alle lichteffecten weg", "Remove all light effects"))
        .on_hover_text(t!("Alleen de padkleuren blijven over. Ctrl+Z zet alles terug", "Only the pad colours remain. Ctrl+Z brings everything back"))
        .clicked()
    {
        act = Some(SongColors::NoLights);
    }
    act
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
                let name = if own_color && p.fx.shape == Shape::Pattern { lights::names::shape(&p.fx) } else { lights::names::preset(p) };
                std::borrow::Cow::Owned(Card::new(&name, layers))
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
    let what = crate::i18n::count(n, t!("laag", "layer"), t!("lagen", "layers"));
    ui.label(theme::small_label(what));
    let mut pick = |ui: &mut egui::Ui, label: &str, a: LayerAct| {
        if ui.button(label).clicked() {
            *act = Some(a);
            ui.close();
        }
    };
    pick(ui, t!("Dupliceren", "Duplicate"), LayerAct::Duplicate);
    ui.menu_button(t!("Verplaatsen", "Move"), |ui| {
        let mut pick = |ui: &mut egui::Ui, label: &str, a: LayerAct| {
            if ui.button(label).clicked() {
                *act = Some(a);
                ui.close();
            }
        };
        pick(ui, t!("Omhoog", "Up"), LayerAct::Up);
        pick(ui, t!("Omlaag", "Down"), LayerAct::Down);
        pick(ui, t!("Helemaal boven", "To the top"), LayerAct::Top);
        pick(ui, t!("Helemaal onder", "To the bottom"), LayerAct::Bottom);
    });
    ui.menu_button(t!("Kleur", "Colour"), |ui| {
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
    ui.menu_button(t!("Snelheid", "Speed"), |ui| {
        for s in [0.25f32, 0.5, 0.75, 1.0, 1.5, 2.0, 3.0, 4.0] {
            if ui.button(format!("{}×", fmt_num(s))).clicked() {
                *act = Some(LayerAct::Speed(s));
                ui.close();
            }
        }
    });
    ui.menu_button(t!("Helderheid", "Brightness"), |ui| {
        for b in [0.25f32, 0.5, 0.75, 1.0] {
            if ui.button(format!("{:.0} %", b * 100.0)).clicked() {
                *act = Some(LayerAct::Brightness(b));
                ui.close();
            }
        }
    });
    ui.menu_button(t!("Blijven", "Stays on"), |ui| {
        if ui.button(t!("Eén keer", "Once")).clicked() {
            *act = Some(LayerAct::Once);
            ui.close();
        }
        for s in [1.0f32, 2.0, 4.0, 8.0, 16.0] {
            if ui.button(format!("{} s", fmt_num(s))).clicked() {
                *act = Some(LayerAct::Seconds(s));
                ui.close();
            }
        }
        if ui.button(t!("Tot de volgende pad", "Until the next pad")).clicked() {
            *act = Some(LayerAct::UntilNext);
            ui.close();
        }
    });
    ui.menu_button(t!("Vanaf", "Starts from"), |ui| {
        if ui.button(t!("De ingedrukte pad", "The pressed pad")).clicked() {
            *act = Some(LayerAct::Anchor(None));
            ui.close();
        }
        if let Some(p) = own
            && ui.button(tf!("Altijd pad {}", "Always pad {}", pad_view::pad_name(Pad::grid(p.0, p.1)))).clicked()
        {
            *act = Some(LayerAct::Anchor(Some(p)));
            ui.close();
        }
    });
    ui.menu_button("Neon", |ui| {
        if ui.button(t!("Aan", "On")).clicked() {
            *act = Some(LayerAct::Neon(true));
            ui.close();
        }
        if ui.button(t!("Uit", "Off")).clicked() {
            *act = Some(LayerAct::Neon(false));
            ui.close();
        }
    });
    ui.separator();
    if ui.button(RichText::new(if n == 1 { t!("Verwijderen", "Delete") } else { t!("Alle gekozen verwijderen", "Delete all selected") }).color(theme::BAD)).clicked() {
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
        tf!("{} lagen: {}", "{} layers: {}", layers.len(), layers.iter().map(|f| f.summary()).collect::<Vec<_>>().join("  +  "))
    } else {
        layers.first().map(|f| f.summary()).unwrap_or_default()
    };
    resp.on_hover_text(tf!(
        "{name}\n{what}\nKleuren: {hex}\nKlik = op gekozen pads · sleep = naar een pad of tussen lichtlagen\nRechtsklik voor favorieten en kleuren kopiëren",
        "{name}\n{what}\nColours: {hex}\nClick = on the selected pads · drag = onto a pad or between layers\nRight-click for favourites and copying colours"
    ))
}

/// Hoogte van de naam onder een kaartje (twee regels).
pub(super) const CARD_TEXT: f32 = 36.0;

/// De naam van een kaartje over twee regels: "Kring · Lava" wordt "Kring" met "Lava" eronder, en
/// een lange naam zonder punt gaat op een spatie door op de tweede regel.
fn card_lines(name: &str, fits: impl Fn(&str) -> bool) -> (String, String) {
    if let Some((a, b)) = name.split_once(" · ") {
        return (a.to_owned(), b.to_owned());
    }
    if fits(name) {
        return (name.to_owned(), String::new());
    }
    let cut = name.char_indices().filter(|(_, c)| *c == ' ').map(|(i, _)| i).take_while(|&i| fits(&name[..i])).last();
    cut.map_or_else(|| (name.to_owned(), String::new()), |i| (name[..i].to_owned(), name[i + 1..].to_owned()))
}

/// Eén regel in de inspector: het label links in een vaste kolom, de bediening ernaast.
fn prop(ui: &mut egui::Ui, label: &str, add: impl FnOnce(&mut egui::Ui)) {
    ui.horizontal(|ui| {
        let (r, _) = ui.allocate_exact_size(Vec2::new(76.0, theme::CONTROL_H), Sense::hover());
        let font = FontId::proportional(12.5);
        ui.painter().text(r.left_center(), Align2::LEFT_CENTER, super::library::fit(ui, label, &font, r.width()), font, theme::MUTED());
        ui.spacing_mut().slider_width = (ui.available_width() - 66.0).max(60.0);
        add(ui);
    });
}

/// De naam van een laag zonder bijpassende preset: de vorm, of de naam van de tekening.
fn layer_name(fx: &LightFx) -> String {
    match fx.shape {
        Shape::Drawing => lights::drawing::get(fx.drawing).map_or_else(|| t!("Tekening ontbreekt", "Missing drawing").into(), |d| d.name.clone()),
        Shape::Edge => tf!("Randlicht · {}", "Edge lights · {}", fx.edge_anim.name()),
        _ => lights::names::shape(fx).into_owned(),
    }
}

/// De tweede regel van een laag: hoe lang hij blijft, wanneer hij begint en vanaf waar.
fn layer_details(fx: &LightFx) -> String {
    let mut parts = vec![if fx.latched() {
        t!("tot de volgende pad", "until the next pad").to_owned()
    } else if fx.held {
        t!("zolang je vasthoudt", "while you hold").to_owned()
    } else {
        format!("{} s", fmt_num(fx.preview_duration() as f32))
    }];
    if fx.delay > 0.0 {
        parts.push(tf!("na {} s", "after {} s", fmt_num(fx.delay)));
    }
    if let Some((c, r)) = fx.anchor_pos() {
        parts.push(tf!("vanaf {}", "from {}", pad_view::pad_name(Pad::grid(c as u8, r as u8))));
    }
    if fx.neon {
        parts.push("neon".to_owned());
    }
    parts.join(" · ")
}

/// Zelf een licht maken: tekenen of ontwerpen.
fn make_buttons(ui: &mut egui::Ui, designer: &mut bool, drawer: &mut bool) {
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = Vec2::splat(6.0);
        *drawer |= theme::button(ui, icon::EDIT, t!("Tekenen", "Draw"))
            .on_hover_text(t!("Zelf tekenen, beeldje voor beeldje (of dit effect omzetten naar beeldjes)", "Draw it yourself, frame by frame (or turn this effect into frames)"))
            .clicked();
        *designer |= theme::button(ui, icon::PALETTE, t!("Ontwerpen", "Design"))
            .on_hover_text(t!("Meerdere kleuren, timing, kloppen, flikkeren en meer", "More colours, timing, pulsing, flicker and more"))
            .clicked();
    });
}

/// Een kaartje in de presetlijst: voorbeeld (vierkant) met de naam eronder.
pub(super) fn card_frame(ui: &mut egui::Ui, name: &str, selected: bool, w: f32, sense: Sense, paint: impl FnOnce(&egui::Painter, Rect)) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, w + CARD_TEXT), sense);
    if !ui.is_rect_visible(rect) {
        return resp;
    }
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, selected, name));
    let p = ui.painter();
    let round = CornerRadius::same(theme::PILL + 2);
    if selected {
        p.rect(rect, round, theme::ACCENT_DIM(), Stroke::new(1.5, theme::ACCENT()), egui::StrokeKind::Inside);
    } else if resp.hovered() {
        p.rect_filled(rect, round, theme::HOVER());
    }
    paint(p, Rect::from_min_size(rect.min + Vec2::splat(6.0), Vec2::splat(w - 12.0)));
    let (font, small) = (FontId::new(11.5, theme::semibold()), FontId::proportional(11.0));
    let room = w - 10.0;
    let (first, second) = card_lines(name, |s| p.layout_no_wrap(s.to_owned(), font.clone(), theme::TEXT()).size().x <= room);
    let x = rect.left() + 6.0;
    p.text(Pos2::new(x, rect.top() + w + 6.0), Align2::LEFT_CENTER, super::library::fit(ui, &first, &font, room), font, theme::TEXT());
    if !second.is_empty() {
        p.text(Pos2::new(x, rect.top() + w + 21.0), Align2::LEFT_CENTER, super::library::fit(ui, &second, &small, room), small, theme::MUTED());
    }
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
                    ui.label(theme::dim(t!("Liedje wordt geanalyseerd…", "Analysing the song…")));
                });
                return;
            }
            theme::empty_state(
                ui,
                icon::STUDIO,
                "Studio",
                t!("Open een liedje om de pads, kleuren en lichteffecten zelf in te richten.", "Open a song to set up the pads, colours and light effects yourself."),
            );
            ui.add_space(14.0);
            ui.vertical_centered(|ui| {
                if theme::button(ui, icon::LIBRARY, t!("Kies een liedje", "Choose a song")).clicked() {
                    self.tab = super::Tab::Library;
                }
            });
            return;
        }
        let now = self.now();
        let (mut undo, mut redo, mut import) = (false, false, false);
        let mut export_with_audio = None;
        self.sync_history();
        let (can_undo, can_redo) = (self.editor.history.can_undo(), self.editor.history.can_redo());
        // Werkbalk: links de stappen van de Studio, rechts ongedaan maken, het deel en de lichtshow.
        let subs = [StudioTab::Light, StudioTab::Arrange, StudioTab::Record, StudioTab::Drums];
        let mut go: Option<StudioTab> = None;
        ui.allocate_ui_with_layout(Vec2::new(ui.available_width(), 38.0), egui::Layout::left_to_right(egui::Align::Center), |ui| {
            // Op een klein scherm: de knoppen rechts zonder tekst.
            let tight = ui.available_width() < 720.0;
            let names: Vec<&str> = subs.iter().map(|s| s.name()).collect();
            let tips = [
                t!("Kleuren en lichteffecten van elke pad", "Colours and light effects for every pad"),
                t!("Welk stukje van het liedje op welke pad staat", "Which slice of the song goes on which pad"),
                t!("Je eigen spel opnemen", "Record your own playing"),
                t!("Zelf de drums spelen", "Play the drums yourself"),
            ];
            let cur = subs.iter().position(|s| *s == self.editor.sub).unwrap_or(0);
            if let Some(i) = theme::segmented(ui, &names, cur, &tips) {
                go = Some(subs[i]);
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                let more = theme::icon_button(ui, icon::MORE, t!("Delen en ophalen", "Share and import"));
                egui::Popup::menu(&more).show(|ui| {
                    if ui.button(theme::icon_text(icon::EXPORT, t!("Exporteren met liedje (.zip)", "Export with the song (.zip)"))).clicked() {
                        export_with_audio = Some(true);
                        ui.close();
                    }
                    if ui.button(theme::icon_text(icon::EXPORT, t!("Exporteren zonder liedje (.padplay)", "Export without the song (.padplay)"))).clicked() {
                        export_with_audio = Some(false);
                        ui.close();
                    }
                    ui.separator();
                    if ui
                        .button(theme::icon_text(icon::IMPORT, t!("Cover importeren…", "Import a cover…")))
                        .on_hover_text(t!("Een .padplay, of een cover met liedje (.zip)", "A .padplay file, or a cover with its song (.zip)"))
                        .clicked()
                    {
                        import = true;
                        ui.close();
                    }
                });
                if self.editor.sub == StudioTab::Light {
                    self.autoshow_button(ui, now, tight);
                }
                if !self.editor.rec_blank && !self.studio_recording() {
                    self.part_menu(ui);
                }
                ui.add_space(4.0);
                ui.add_enabled_ui(can_redo, |ui| {
                    if theme::icon_button(ui, icon::REDO, t!("Opnieuw (Ctrl+Y)", "Redo (Ctrl+Y)")).clicked() {
                        redo = true;
                    }
                });
                ui.add_enabled_ui(can_undo, |ui| {
                    if theme::icon_button(ui, icon::UNDO, t!("Ongedaan maken (Ctrl+Z)", "Undo (Ctrl+Z)")).clicked() {
                        undo = true;
                    }
                });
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
        if import && let Some(p) = super::dialog::open(t!("Cover openen", "Open a cover"), &[(t!("PadPlay-cover", "PadPlay cover"), &["padplay", "zip"])]) {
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
        // Links de Launchpad met daaronder de tijdlijn van de gekozen pad, rechts de inspector over de
        // hele hoogte. De presets staan in de browser.
        let area = ui.available_rect_before_wrap();
        ui.allocate_rect(area, Sense::hover());
        let gap = 16.0;
        // Smalle ruimte: eerst de inspector smaller, dan de Launchpad kleiner.
        let side_w = (area.width() * 0.34).clamp(264.0, 340.0);
        let (stage, side) = area.split_left_right_at_x(area.right() - side_w);
        let stage = stage.with_max_x(stage.right() - gap);
        // De strook onder de Launchpad houdt altijd dezelfde hoogte: zo verspringen de pads niet als
        // je er een aanklikt. Zonder gekozen licht staat er wat je hier kunt doen.
        let timeline_h = self.timeline_height(ui.ctx(), (stage.height() * 0.17).clamp(92.0, 140.0));
        let top = stage.with_max_y(stage.bottom() - timeline_h - gap);
        // Ruimte onder de Launchpad voor de knoppen.
        const BELOW: f32 = 44.0;
        let grid = (top.height() - BELOW).min(stage.width()).clamp(160.0, 680.0);
        let left = stage.center().x - grid / 2.0;
        // Hoe hoger het vak, hoe meer lucht erboven: de Launchpad blijft ongeveer in het midden.
        let above = ((top.height() - BELOW - grid) * 0.4).max(0.0);
        let column = |ui: &mut egui::Ui, r: Rect, id: &str| {
            let clip = r.expand(12.0).intersect(ui.clip_rect());
            let mut c = ui.new_child(egui::UiBuilder::new().max_rect(r).layout(egui::Layout::top_down(egui::Align::Min)).id_salt(id));
            c.set_clip_rect(clip);
            c
        };
        let mut center = column(ui, Rect::from_min_size(Pos2::new(left, top.top() + above), Vec2::new(grid, grid + BELOW)), "studio_center");
        self.studio_grid(&mut center, grid, now);
        self.side_panel(ui, side, "studio_inspector", |app, ui| app.inspector(ui, now));
        let below = stage.with_min_y(stage.bottom() - timeline_h);
        let lit = self.selected_groups().first().is_some_and(|&g| self.game.song.as_ref().is_some_and(|s| !s.map.groups[g].lights.is_empty()));
        if lit {
            self.light_timeline(&mut column(ui, below, "studio_timeline"), now);
        } else if !self.cfg.timeline_hidden {
            light_tips(ui, below);
        }
    }

    /// De inspector rechts: een vlak over de hele hoogte dat zelf schuift.
    fn side_panel(&mut self, ui: &mut egui::Ui, rect: Rect, id: &str, add: impl FnOnce(&mut Self, &mut egui::Ui)) {
        ui.painter().rect(rect, CornerRadius::same(theme::CARD_RADIUS), theme::PANEL(), Stroke::new(1.0, theme::BORDER()), egui::StrokeKind::Inside);
        let area = rect.shrink2(Vec2::new(1.0, 1.0)).with_min_x(rect.left() + 14.0);
        let mut ui = ui.new_child(egui::UiBuilder::new().max_rect(area).layout(egui::Layout::top_down(egui::Align::Min)).id_salt(id));
        ui.set_clip_rect(rect.shrink(1.0).intersect(ui.clip_rect()));
        egui::ScrollArea::vertical().id_salt(id).auto_shrink([false, false]).show(&mut ui, |ui| {
            // De schuifbalk loopt langs de rand van het vlak, nooit over een knop.
            ui.set_width(rect.width() - 28.0);
            ui.add_space(14.0);
            add(self, ui);
            ui.add_space(14.0);
        });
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
            self.toast_good(tf!("Randlicht op {}", "Edge lights on {}", pad_view::edge_name(pad)));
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
                // Kleurthema voor het hele liedje.
                let r = theme::icon_button(ui, icon::PALETTE, t!("Kleuren voor het hele liedje", "Colours for the whole song"));
                let mut act = None;
                egui::Popup::menu(&r).show(|ui| {
                    ui.set_width(236.0);
                    act = song_colors(ui);
                    if act.is_some() {
                        ui.close();
                    }
                });
                if theme::icon_button(ui, icon::GRID, t!("Alle pads op deze pagina kiezen (Ctrl+A)", "Select every pad on this page (Ctrl+A)")).clicked() {
                    self.studio_select_all();
                }
                if !self.editor.sel_pads.is_empty() && theme::icon_button(ui, icon::CLOSE, t!("Selectie wissen", "Clear selection")).clicked() {
                    self.editor.sel_pads.clear();
                }
                self.apply_song_colors(act);
            });
        });
    }

    fn apply_song_colors(&mut self, act: Option<SongColors>) {
        let Some(act) = act.filter(|_| self.game.song.is_some()) else { return };
        self.studio_undoable(|a| {
            let Some(s) = a.game.song.as_mut() else { return };
            match act {
                SongColors::Theme(i) => s.map.apply_color_theme(&crate::device::color::color_themes()[i].1),
                SongColors::One(c) => s.map.apply_color_theme(&[c]),
                SongColors::NoLights => s.map.clear_all_lights(),
            }
        });
        self.save_map();
        self.toast_good(match act {
            SongColors::Theme(i) => {
                let name = crate::device::color::color_themes()[i].0;
                tf!("Kleurthema: {name}", "Colour theme: {name}")
            }
            SongColors::One(_) => t!("Alle pads hebben nu dezelfde kleur", "All pads now have the same colour").into(),
            SongColors::NoLights => t!("Alle lichteffecten weggehaald", "All light effects removed").into(),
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
            self.toast_info(tf!("Preset op {many} gekozen pads gezet · Ctrl+Z zet het terug", "Preset put on {many} selected pads · Ctrl+Z undoes it"));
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
            self.toast_info(t!("Deze pad heeft nog geen licht om te kleuren", "This pad has no lights to colour yet"));
        } else if n > 1 {
            self.toast_info(tf!("Kleuren op {n} pads gezet · Ctrl+Z zet het terug", "Colours put on {n} pads · Ctrl+Z undoes it"));
        }
        self.preview_selection(now);
    }

    /// Randpreset op een pad gesleept: komt er als laag bij (de andere lagen blijven staan).
    pub(super) fn add_edge_layer_on_pad(&mut self, look: &crate::lights::edge::EdgeLook, pad: Pad, now: f64) {
        let page = self.editor.page;
        let Some(s) = self.game.song.as_mut() else { return };
        let Some(g) = s.map.group_at(page, pad) else {
            self.toast_info(tf!("Pad {} heeft nog geen stukje om licht aan te geven", "Pad {} has no slice to give lights to yet", pad_view::pad_name(pad)));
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
        self.toast_good(tf!("Randlicht als laag op {}", "Edge lights as a layer on {}", pad_view::pad_name(pad)));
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
        self.toast_info(tf!("Stijl van {} naar {}", "Style copied from {} to {}", pad_view::pad_name(from), pad_view::pad_name(to)));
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
            (format!("Pad {}", pad_view::pad_name(g.pad)), crate::i18n::count(n, t!("stukje", "slice"), t!("stukjes", "slices")))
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
            self.toast_info(t!("Dit kan alleen met pads van het liedje, niet met drums", "This only works with pads from the song, not with drums"));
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
                    self.toast_info(t!("Daarna komt er niets meer om op deze pad te zetten", "There is nothing after it to put on this pad"));
                    return;
                }
                structure = true;
                self.toast_good(if moved == 1 {
                    t!("1 stukje staat nu ook op deze pad: druk er een paar keer op en het liedje gaat verder", "1 slice is now on this pad too: press it a few times and the song carries on")
                        .to_owned()
                } else {
                    tf!(
                        "{moved} stukjes staan nu ook op deze pad: druk er een paar keer op en het liedje gaat verder",
                        "{moved} slices are now on this pad too: press it a few times and the song carries on"
                    )
                });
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
                    self.toast_info(t!("Deze stukjes zijn al zo kort als een tel", "These slices are already as short as a beat"));
                    return;
                }
                structure = true;
                self.editor.press = None;
                self.toast_good(tf!("{extra} extra tikken op dezelfde pad", "{extra} extra taps on the same pad"));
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
            self.toast_info(tf!("Lichten van {} weggehaald · Ctrl+Z zet ze terug", "Lights removed from {} · Ctrl+Z undoes it", crate::i18n::count(cleared, "pad", "pads")));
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
        self.toast_info(t!("Stijl gekopieerd", "Style copied"));
    }

    /// Ctrl+V: gekopieerde kleur + effect op de gekozen pads zetten. `text` = inhoud van het klembord.
    pub(super) fn studio_paste_style(&mut self, text: Option<&str>) {
        let groups = self.selected_groups();
        if let Some(clip) = text.and_then(|t| serde_json::from_str::<StyleClip>(t.trim()).ok()).filter(|c| c.padplay_style == 1) {
            self.editor.clip = Some(clip);
        }
        let Some(clip) = &self.editor.clip else {
            self.toast_info(t!("Kopieer eerst een pad met Ctrl+C", "Copy a pad with Ctrl+C first"));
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

    /// Rechts bij Licht: de gekozen pad(s). "Licht" toont de lagen en de gekozen laag, "Pad" de
    /// padkleur en wat er over meer pads gaat. Zonder pad: wat je hier kunt doen.
    fn inspector(&mut self, ui: &mut egui::Ui, now: f64) {
        if self.editor.sel_pads.is_empty() && !self.editor.sel_edges.is_empty() {
            self.edge_inspector(ui);
            return;
        }
        let groups = self.selected_groups();
        theme::fit_sliders(ui);
        let Some(&primary) = groups.first() else {
            self.inspector_empty(ui);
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
            let section_name = analysis.sections.iter().find(|s| s.label == grp.label).map(|s| lights::names::section(&s.name).into_owned()).unwrap_or_default();
            ui.horizontal(|ui| {
                let (r, _) = ui.allocate_exact_size(Vec2::splat(36.0), Sense::hover());
                ui.painter().rect_filled(r, CornerRadius::same(theme::PILL), theme::led(grp.color));
                ui.painter().rect_stroke(r, CornerRadius::same(theme::PILL), Stroke::new(1.0, theme::BORDER_STRONG()), egui::StrokeKind::Inside);
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 1.0;
                    if groups.len() == 1 {
                        let title = drum.clone().unwrap_or_else(|| "Pad".to_string());
                        ui.label(theme::strong(format!("{title} {}", pad_view::pad_name(grp.pad))).size(15.0));
                        ui.label(theme::small_label(if drum.is_some() {
                            t!("Drum die jij speelt", "Drum that you play").to_string()
                        } else {
                            format!("{section_name} · {}", crate::i18n::count(n_slices, t!("stukje", "slice"), t!("stukjes", "slices")))
                        }));
                    } else {
                        ui.label(theme::strong(format!("{} pads", groups.len())).size(15.0));
                        ui.label(theme::small_label(t!("Samen bewerken", "Editing together")));
                    }
                });
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 2.0;
                    ui.add_enabled_ui(has_clip, |ui| {
                        if theme::icon_button(ui, icon::PASTE, t!("Stijl plakken (Ctrl+V)", "Paste style (Ctrl+V)")).clicked() {
                            paste = true;
                        }
                    });
                    if theme::icon_button(ui, icon::COPY, t!("Kleur en effect kopiëren (Ctrl+C)", "Copy colour and effect (Ctrl+C)")).clicked() {
                        copy = true;
                    }
                });
            });
            ui.add_space(12.0);
            if let Some(i) = theme::split_tabs(ui, &[t!("Licht", "Lights"), "Pad"], usize::from(self.editor.insp_pad)) {
                self.editor.insp_pad = i == 1;
            }
            let pad_side = self.editor.insp_pad;
            ui.add_space(12.0);

            if pad_side {
                // ---- Padkleur ----
                // Hoort bij de pad zelf, dus niet bij één druk.
                if !m.press_focused() {
                    theme::fold(ui, "li_color", t!("Padkleur", "Pad colour"), &grp.color.to_hex(), true, |ui| {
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
                let colors_sum = if clip_n > 0 { tf!("{clip_n} gekopieerd", "{clip_n} copied") } else { String::new() };
                theme::fold(ui, "li_colors", t!("Kleuren van het licht", "Colours of the lights"), &colors_sum, false, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(theme::small_label(t!("In dit licht", "In these lights")));
                        theme::info(
                            ui,
                            t!(
                                "De kleuren die de lichtlagen van deze pad laten zien. Kopieer ze om ze op een andere pad te zetten; het effect zelf gaat niet mee.",
                                "The colours shown by this pad's layers. Copy them to put them on another pad; the effect itself is not copied."
                            ),
                        );
                    });
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = Vec2::new(3.0, 3.0);
                        for c in &own {
                            if theme::swatch(ui, theme::led(*c), false, 20.0)
                                .on_hover_text(tf!("{} · klik = bij de gekopieerde kleuren", "{} · click = add to the copied colours", c.to_hex()))
                                .clicked()
                                && !self.editor.colors_clip.contains(c)
                            {
                                self.editor.colors_clip.push(*c);
                            }
                        }
                        if own.is_empty() {
                            ui.label(theme::small_label(t!("nog geen licht", "no lights yet")));
                        } else if ui
                            .small_button(theme::icon_text(icon::COPY, t!("Kopiëren", "Copy")))
                            .on_hover_text(t!("Deze kleuren kopiëren (zonder effect)", "Copy these colours (without the effect)"))
                            .clicked()
                        {
                            self.editor.colors_clip = own.clone();
                        }
                    });
                    ui.add_space(6.0);
                    ui.label(theme::small_label(t!("Gekopieerd · klik = aanpassen, sleep = naar een pad", "Copied · click = change, drag = onto a pad")));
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
                                if ui.button(theme::icon_text(icon::DELETE, t!("Weghalen", "Remove"))).clicked() {
                                    remove = Some(i);
                                    ui.close();
                                }
                            });
                        }
                        if self.editor.colors_clip.len() < crate::lights::drawing::MAX_COLORS
                            && theme::icon_button_sized(ui, icon::ADD, t!("Eigen kleur toevoegen", "Add your own colour"), 22.0, false).clicked()
                        {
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
                            if theme::pill(ui, &lights::names::shown(name), self.editor.colors_clip.as_slice() == set).on_hover_text(t!("Deze kleurset gebruiken", "Use this colour set")).clicked() {
                                self.editor.colors_clip = set.to_vec();
                            }
                        }
                    });
                    ui.add_space(6.0);
                    let ok = !self.editor.colors_clip.is_empty() && !m.groups[primary].lights.is_empty();
                    ui.add_enabled_ui(ok, |ui| {
                        let label =
                            if groups.len() > 1 { tf!("Op de {} gekozen pads zetten", "Put on the {} selected pads", groups.len()) } else { t!("Op deze pad zetten", "Put on this pad").to_string() };
                        if ui
                            .button(theme::icon_text(icon::PASTE, &label))
                            .on_hover_text(t!("Alle lichtlagen krijgen deze kleuren; vorm, timing en beweging blijven", "Every layer gets these colours; shape, timing and movement stay"))
                            .clicked()
                        {
                            for &g in &groups {
                                recolor_layers(&mut m.groups[g].lights, &self.editor.colors_clip);
                            }
                            edit = true;
                            preview = true;
                        }
                    });
                });
                ui.add_space(8.0);

                // ---- Kopiëren ----
                theme::fold(ui, "li_copy", t!("Ook gebruiken op", "Also use on"), "", false, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(theme::small_label(t!("Wat kopiëren", "What to copy")));
                        theme::info(ui, t!("Effect = alleen het lichteffect\nKleur + effect = de hele stijl", "Effect = only the light effect\nColour + effect = the whole style"));
                    });
                    let id = ui.scope_id().with("copy_with_color");
                    let mut with_color = ui.data(|d| d.get_temp::<bool>(id).unwrap_or(false));
                    if let Some(i) = theme::segmented(ui, &["Effect", t!("Kleur + effect", "Colour + effect")], with_color as usize, &[]) {
                        with_color = i == 1;
                    }
                    ui.data_mut(|d| d.insert_temp(id, with_color));
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = Vec2::new(6.0, 6.0);
                        let page = self.editor.page;
                        let label = grp.label;
                        let mut targets: Option<Vec<usize>> = None;
                        if theme::pill(ui, t!("Pagina", "Page"), false).clicked() {
                            targets = Some(m.groups_on_page(page).map(|(g, _)| g).collect());
                        }
                        if theme::pill(ui, &section_name, false).on_hover_text(t!("Alle pads van dit deel", "All pads in this part")).clicked() {
                            targets = Some(m.groups.iter().enumerate().filter(|(_, g)| g.label == label).map(|(i, _)| i).collect());
                        }
                        if theme::pill(ui, t!("Alle pads", "All pads"), false).clicked() {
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
            } else {
                // ---- Per druk ----
                if groups.len() == 1 && press_picker(ui, m, primary, self.editor.press, &mut press_act) {
                    ui.add_space(12.0);
                }

                // ---- Lagen ----
                ui.scope(|ui| {
                    ui.horizontal(|ui| {
                        ui.label(theme::strong(t!("Lagen", "Layers")).size(13.0));
                        theme::info(
                            ui,
                            t!(
                                "Elke laag is een lichteffect. Sleep een laag om de volgorde te veranderen\nCtrl of Shift + klik = meer lagen kiezen\nRechtsklik = menu",
                                "Each layer is one light effect. Drag a layer to change the order\nCtrl or Shift + click = select more layers\nRight-click = menu"
                            ),
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            let add = theme::icon_button_sized(ui, icon::ADD, t!("Laag toevoegen: zoek een effect, preset of tekening", "Add a layer: find an effect, preset or drawing"), 28.0, false);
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
                    ui.spacing_mut().item_spacing.y = 0.0;
                    self.editor.layer = self.editor.layer.min(n_layers.saturating_sub(1));
                    let mut layer_sel = clean_sel(&self.editor.layer_sel, n_layers);
                    if !layer_sel.contains(&self.editor.layer) {
                        layer_sel = vec![self.editor.layer];
                    }
                    let mods = ui.input(|i| i.modifiers);
                    let mut remove: Option<usize> = None;
                    let mut insert = None;
                    let mut menu_act: Option<LayerAct> = None;
                    if n_layers == 0 {
                        // Leeg vak: zeg wat erin hoort en vang een gesleepte preset op.
                        ui.add_space(8.0);
                        let (r, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 84.0), Sense::hover());
                        ui.painter().rect(r, CornerRadius::same(theme::PILL + 2), theme::RAISED(), Stroke::new(1.0, theme::BORDER()), egui::StrokeKind::Inside);
                        let text = t!("Nog geen licht op deze pad.\nKlik links op een preset, of sleep er een hierheen.", "No lights on this pad yet.\nClick a preset on the left, or drag one here.");
                        let galley = ui.painter().layout(text.to_owned(), FontId::proportional(12.5), theme::MUTED(), r.width() - 28.0);
                        let at = r.center() - galley.size() / 2.0;
                        ui.painter().galley(at, galley, theme::MUTED());
                        if let Some(drop) = layer_drop_target(ui, &resp, r.bottom() - 6.0) {
                            insert = Some((0, drop));
                        }
                    }
                    let (top, top_resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), if dragging { 12.0 } else { 6.0 }), Sense::hover());
                    if let Some(drop) = layer_drop_target(ui, &top_resp, top.center().y) {
                        insert = Some((0, drop));
                    }
                    for (i, fx) in m.groups[primary].lights.iter().enumerate() {
                        let sel = layer_sel.contains(&i);
                        let name = presets::matching(fx).map(|p| lights::names::preset(p).into_owned()).unwrap_or_else(|| layer_name(fx));
                        let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 46.0), Sense::click_and_drag());
                        resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, sel, &name));
                        // Slepen = verplaatsen (met de andere gekozen lagen als deze erbij hoort).
                        resp.dnd_set_drag_payload(LayerDrag(i));
                        if resp.dragged()
                            && let Some(pos) = ui.ctx().pointer_interact_pos()
                        {
                            let n = if sel { layer_sel.len() } else { 1 };
                            let label = if n > 1 { tf!("{n} lagen", "{n} layers") } else { name.clone() };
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
                        let main = i == self.editor.layer;
                        let fill = if main {
                            theme::ACCENT_DIM()
                        } else if sel || resp.hovered() {
                            theme::HOVER()
                        } else {
                            theme::RAISED()
                        };
                        let line = if main { Stroke::new(1.5, theme::ACCENT()) } else { Stroke::new(1.0, if sel { theme::ACCENT() } else { theme::BORDER() }) };
                        p.rect(rect, CornerRadius::same(theme::PILL + 2), fill, line, egui::StrokeKind::Inside);
                        // Klein levend voorbeeld van de laag.
                        let art = Rect::from_min_size(rect.min + Vec2::splat(7.0), Vec2::splat(32.0));
                        paint_preview_full(p, art, (std::slice::from_ref(fx), LayerOrder::Together), (lights::pos(grp.pad), fx.spill), now, i as u64);
                        let room = rect.width() - 50.0 - if resp.hovered() { 34.0 } else { 12.0 };
                        let (font, small) = (FontId::new(12.5, theme::semibold()), FontId::proportional(11.0));
                        let x = rect.left() + 50.0;
                        p.text(Pos2::new(x, rect.center().y - 8.0), Align2::LEFT_CENTER, super::library::fit(ui, &name, &font, room), font, theme::TEXT());
                        p.text(Pos2::new(x, rect.center().y + 9.0), Align2::LEFT_CENTER, super::library::fit(ui, &layer_details(fx), &small, room), small, theme::MUTED());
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
                        let (gap, gap_resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), if dragging { 12.0 } else { 6.0 }), Sense::hover());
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
                if m.groups[primary].lights.len() > 1 {
                    ui.add_space(4.0);
                    let current = usize::from(!m.groups[primary].light_order.is_together());
                    let tips = [
                        t!("Alle lichtlagen starten samen, met hun eigen wachttijd", "All layers start together, each with its own delay"),
                        t!(
                            "Speelt van boven naar beneden. Alleen de laatste laag kan blijven (tot de volgende druk of zolang je vasthoudt).",
                            "Plays from top to bottom. Only the last layer can stay on (until the next press or while you hold the pad)."
                        ),
                    ];
                    if let Some(i) = theme::segmented(ui, &[t!("Tegelijk", "Together"), t!("Na elkaar", "One by one")], current, &tips) {
                        for &g in &groups {
                            m.groups[g].light_order = [LayerOrder::Together, LayerOrder::Sequential][i];
                        }
                        edit = true;
                        preview = true;
                    }
                }

                // ---- Laag bewerken ----
                let layer = self.editor.layer;
                if let Some(before) = m.groups[primary].lights.get(layer).copied() {
                    let mut fx = before;
                    let mut replace_layer = None;
                    let extra = self.editor.layer_sel.iter().filter(|&&k| k != layer).count();
                    // Bekijken, verrassen en bewaren.
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 4.0;
                        if theme::primary_button(ui, icon::PLAY, t!("Voorbeeld", "Preview")).clicked() {
                            preview = true;
                        }
                        let mut layers = m.groups[primary].lights.clone();
                        if layers.len() > 1 && theme::icon_button(ui, icon::TARGET, t!("Alleen deze laag bekijken", "Preview this layer only")).clicked() {
                            preview_solo = true;
                        }
                        if theme::icon_button(ui, icon::DICE, t!("Verras me: een willekeurige preset uit de hele lijst", "Surprise me: a random preset from the whole list")).clicked() {
                            let list = presets::patterns();
                            let pick = &list[self.editor.rng.below(list.len())];
                            // Wanneer de laag begint en waar hij vastzit, blijft zoals het was.
                            fx = LightFx { delay: fx.delay, latch: fx.latch, held: fx.held, anchor: fx.anchor, spill: fx.spill, ..pick.apply(m.groups[primary].color) };
                            preview = true;
                        }
                        layers[layer] = fx;
                        let order = m.groups[primary].light_order;
                        let saved = self.cfg.is_light_favorite(&layers, order);
                        let tip = if saved { t!("Uit favorieten", "Remove from favourites") } else { t!("Dit licht bewaren bij favorieten", "Save these lights to favourites") };
                        if theme::icon_button_sized(ui, if saved { icon::HEART_FILL } else { icon::HEART }, tip, 32.0, saved).clicked() {
                            let label = if layers.len() > 1 {
                                tf!("{} · {} lagen", "{} · {} layers", lights::names::shape(&layers[0]), layers.len())
                            } else {
                                format!("{} · {}×", lights::names::shape(&fx), fmt_num(fx.speed))
                            };
                            favorite = Some((label, layers, order));
                        }
                    });
                    ui.add_space(12.0);
                    theme::hairline(ui);
                    ui.add_space(10.0);
                    let title = if extra > 0 { tf!("Laag {} en {extra} andere", "Layer {} and {extra} more", layer + 1) } else { tf!("Laag {}", "Layer {}", layer + 1) };
                    ui.scope(|ui| {
                        ui.spacing_mut().item_spacing.y = 8.0;
                        // Vorm.
                        ui.horizontal(|ui| {
                            ui.label(theme::strong(&title).size(13.0));
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                let tip = t!("Deze laag vervangen door een effect, preset of tekening", "Replace this layer with an effect, preset or drawing");
                                let find = theme::icon_button_sized(ui, icon::SEARCH, tip, 28.0, false);
                                if let Some(choice) = fx_search::fx_search_popup(&find, &sources, || project_light_lists(&mut self.editor.project_lights)) {
                                    replace_layer = Some(choice);
                                }
                            });
                        });
                        prop(ui, t!("Vorm", "Shape"), |ui| {
                            egui::ComboBox::from_id_salt("fx_shape").icon(theme::caret).width(ui.available_width()).height(420.0).selected_text(lights::names::shape(&fx)).show_ui(ui, |ui| {
                                for group in ShapeGroup::ALL {
                                    ui.label(theme::overline(group.name()));
                                    for sh in Shape::ALL.iter().filter(|s| s.group() == group) {
                                        ui.selectable_value(&mut fx.shape, *sh, lights::names::shown(sh.name()));
                                    }
                                }
                                ui.label(theme::overline(t!("Randknoppen", "Edge buttons")));
                                ui.selectable_value(&mut fx.shape, Shape::Edge, lights::names::shown(Shape::Edge.name()))
                                    .on_hover_text(t!("Licht op de pijlknoppen boven en rechts, gestart door deze pad", "Lights on the arrow buttons at the top and right, started by this pad"));
                            });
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
                                ui.label(theme::overline(t!("Waar begint het licht?", "Where do the lights start?")));
                                if let Some(i) = theme::segmented(
                                    ui,
                                    &[t!("Vanaf de pad", "From the pad"), t!("Altijd op dezelfde plek", "Always in the same place")],
                                    usize::from(!dr.follow_pad),
                                    &[
                                        t!("Net als de presets: de tekening begint op de pad die je indrukt", "Like the presets: the drawing starts on the pad you press"),
                                        t!("De tekening staat altijd waar ze getekend is, welke pad je ook indrukt", "The drawing always stays where it was drawn, whichever pad you press"),
                                    ],
                                ) {
                                    drawing_place = Some((fx.drawing, i == 0));
                                }
                                ui.horizontal_wrapped(|ui| {
                                    ui.label(theme::small_label(t!("Geldt voor deze tekening op alle pads.", "Applies to this drawing on every pad.")));
                                    if ui
                                        .small_button(theme::icon_text(icon::EDIT, t!("Bewerken", "Edit")))
                                        .on_hover_text(t!(
                                            "De tekening openen in de teken-editor (startpunt, beeldjes, kleuren)",
                                            "Open the drawing in the drawing editor (start point, frames, colours)"
                                        ))
                                        .clicked()
                                    {
                                        open_drawer = true;
                                    }
                                });
                                ui.add_space(4.0);
                            }
                            ui.label(theme::overline(t!("Kleuren van de tekening", "Colours of the drawing")));
                            let mode = if fx.drawing_recolor {
                                2
                            } else if fx.drawing_grid_color.is_some() || fx.drawing_edge_color.is_some() {
                                1
                            } else {
                                0
                            };
                            if let Some(m) = theme::segmented(
                                ui,
                                &[t!("Origineel", "Original"), t!("Eigen kleur", "Own colour"), t!("Kleurenpalet", "Colour palette")],
                                mode,
                                &[
                                    t!("De kleuren zoals getekend (of uit het project)", "The colours as drawn (or from the project)"),
                                    t!(
                                        "Eén eigen kleur voor het speelveld en/of de rand; de getekende helderheid blijft",
                                        "One colour of your own for the grid and/or the edge; the drawn brightness stays"
                                    ),
                                    t!(
                                        "Verloop, regenboog of een kleurenlijst over de tekening; vormen en helderheid blijven",
                                        "A gradient, rainbow or colour list over the drawing; shapes and brightness stay"
                                    ),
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
                                    if let Some(color) = ui
                                        .push_id("drawing_grid_color", |ui| drawing_layer_color(ui, t!("Eigen kleur speelveld", "Own colour for the grid"), &mut fx.drawing_grid_color, &recent))
                                        .inner
                                    {
                                        remember_color = Some(color);
                                    }
                                    if let Some(color) = ui
                                        .push_id("drawing_edge_color", |ui| {
                                            drawing_layer_color(ui, t!("Eigen kleur randknoppen en logo", "Own colour for edge and logo"), &mut fx.drawing_edge_color, &recent)
                                        })
                                        .inner
                                    {
                                        remember_color = Some(color);
                                    }
                                }
                                return;
                            }
                        }
                        // Kleur.
                        let old_palette = fx.palette;
                        prop(ui, t!("Kleur", "Colour"), |ui| {
                            egui::ComboBox::from_id_salt("fx_palette").icon(theme::caret).width(ui.available_width()).selected_text(fx.palette.name()).show_ui(ui, |ui| {
                                for p in Palette::ALL {
                                    ui.selectable_value(&mut fx.palette, p, p.name()).on_hover_text(p.help());
                                }
                            });
                        });
                        // Naar een lijst met meer kleuren: begin met de twee kleuren die er al waren.
                        if fx.palette != old_palette && fx.palette.uses_stops() && fx.stops.n < 2 {
                            fx.stops = crate::lights::fx::Stops::from_slice(&[fx.color, fx.color2]);
                        }
                        if !matches!(fx.palette, Palette::Random) && !fx.palette.uses_stops() {
                            let label = match fx.palette {
                                Palette::Gradient => t!("Van", "From"),
                                Palette::Rainbow | Palette::RainbowFlow | Palette::Cycle => t!("Startkleur", "Start colour"),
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
                            ui.label(theme::small_label(t!("Naar", "To")));
                            if color_row(ui, &mut fx.color2, &recent) {
                                remember_color = Some(fx.color2);
                            }
                            // Meer dan twee kleuren: door naar het verloop met een kleurenlijst.
                            if theme::button(ui, icon::ADD, t!("Meer kleuren in het verloop", "More colours in the gradient")).clicked() {
                                let third = Rgb::hsv(crate::lights::fx::hue_of(fx.color2) + 0.15, 1.0, 1.0);
                                fx.stops = crate::lights::fx::Stops::from_slice(&[fx.color, fx.color2, third]);
                                fx.palette = Palette::Multi;
                            }
                        }
                        if fx.palette.uses_stops() {
                            // De kleurenlijst hier zelf bewerken: kleur aanklikken, toevoegen, volgorde, weghalen.
                            let mut list = fx.color_list();
                            // De lijst is lang: standaard dicht, met de kleuren zelf als samenvatting.
                            let n = crate::i18n::count(usize::from(list.n), t!("kleur", "colour"), t!("kleuren", "colours"));
                            super::designer::gradient_bar(ui, &list, fx.hard);
                            theme::fold(ui, "li_stops", t!("Kleurenlijst", "Colour list"), &n, false, |ui| {
                                super::designer::color_list_rows(ui, &mut list, &mut fx.hard, &recent);
                            });
                            fx.stops = list;
                            if matches!(fx.palette, Palette::MultiFlow | Palette::MultiFade) {
                                prop(ui, t!("Stroomt", "Flow"), |ui| {
                                    ui.add(egui::Slider::new(&mut fx.color_speed, 0.05..=8.0).logarithmic(true).custom_formatter(|v, _| format!("{v:.2}×")))
                                        .on_hover_text(t!("Hoe snel de kleuren stromen of overlopen", "How fast the colours flow or blend"));
                                });
                            }
                        }
                        // Richting.
                        if fx.shape.uses_direction() || fx.drawing_recolor {
                            let label = tf!("Richting · {}", "Direction · {}", lights::names::direction(fx.direction));
                            ui.label(theme::small_label(label));
                            ui.horizontal_wrapped(|ui| {
                                ui.spacing_mut().item_spacing = Vec2::splat(4.0);
                                use Direction::*;
                                for d in [Auto, Up, Down, Left, Right, UpLeft, UpRight, DownLeft, DownRight, Horizontal, Vertical, Outward] {
                                    if theme::icon_button_sized(ui, d.arrow(), &lights::names::direction(d), 28.0, fx.direction == d).clicked() {
                                        fx.direction = d;
                                    }
                                }
                            });
                        }
                    });
                    ui.add_space(8.0);
                    let stay = if fx.latched() {
                        tf!("tot de volgende pad · groep {}", "until the next pad · group {}", fx.latch)
                    } else if fx.held {
                        t!("zolang je vasthoudt", "while you hold").into()
                    } else if fx.length > 0.0 {
                        format!("{} s", fmt_num(fx.length))
                    } else {
                        t!("één keer", "once").into()
                    };
                    theme::fold(ui, "li_stay", t!("Blijven", "Stays on"), &stay, false, |ui| {
                        if stay_picker(ui, &mut fx, lights::pos(grp.pad)) {
                            preview = true;
                        }
                    });
                    ui.add_space(8.0);
                    let timing = format!("{}× · {:.0} %{}", fmt_num(fx.speed), fx.brightness * 100.0, if fx.neon { " · neon" } else { "" });
                    theme::fold(ui, "li_timing", t!("Snelheid en helderheid", "Speed and brightness"), &timing, false, |ui| {
                        ui.spacing_mut().item_spacing.y = 8.0;
                        prop(ui, t!("Snelheid", "Speed"), |ui| {
                            ui.add(egui::Slider::new(&mut fx.speed, 0.25..=4.0).logarithmic(true).custom_formatter(|v, _| format!("{v:.2}×")));
                        });
                        prop(ui, t!("Grootte", "Size"), |ui| {
                            ui.add(egui::Slider::new(&mut fx.size, 0.5..=4.0).custom_formatter(|v, _| format!("{v:.1}")));
                        });
                        prop(ui, t!("Helderheid", "Brightness"), |ui| {
                            ui.add(egui::Slider::new(&mut fx.brightness, 0.1..=1.0).custom_formatter(|v, _| format!("{:.0}%", v * 100.0)));
                        });
                        let tip = t!("Felle, verzadigde kleur met een witte kern en een bredere gloed", "Bright, saturated colour with a white core and a wider glow");
                        if super::designer::switch(ui, "Neon", tip, &mut fx.neon) {
                            preview = true;
                        }
                    });
                    ui.add_space(8.0);
                    let mut from = fx.anchor_pos().map_or(t!("ingedrukte pad", "pressed pad").to_string(), |(c, r)| format!("pad {}", pad_view::pad_name(Pad::grid(c as u8, r as u8))));
                    if fx.spill {
                        from.push_str(t!(" · met de rand", " · with the edge"));
                    }
                    theme::fold(ui, "li_place", t!("Plek", "Position"), &from, false, |ui| {
                        if anchor_picker(ui, &mut fx, grp.pad.grid_pos()) {
                            preview = true;
                        }
                        ui.add_space(4.0);
                        let tip = t!(
                            "Het effect loopt door over de knoppen boven, rechts en het logo, alsof de rand bij de pads hoort. Een regenboog van linksonder naar rechtsboven gaat zo verder op de rand.",
                            "The effect continues over the buttons at the top, on the right and the logo, as if the edge belongs to the pads. A rainbow from bottom left to top right carries on over the edge."
                        );
                        if super::designer::switch(ui, t!("Ook op de randknoppen", "Also on the edge buttons"), tip, &mut fx.spill) {
                            preview = true;
                        }
                    });
                    ui.add_space(8.0);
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
                    theme::fold(ui, "li_preset", t!("Zelf maken en bewaren", "Make and save your own"), "", false, |ui| {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 6.0;
                            let te = egui::TextEdit::singleline(&mut self.editor.new_preset_name).hint_text(t!("Naam van de preset", "Preset name")).desired_width(ui.available_width() - 38.0);
                            ui.add(te);
                            let ok = !self.editor.new_preset_name.trim().is_empty();
                            ui.add_enabled_ui(ok, |ui| {
                                if theme::icon_button(ui, icon::SAVE, t!("Dit effect bewaren bij Van mij", "Save this effect under Mine")).clicked() {
                                    save_preset = Some(UserPreset { name: self.editor.new_preset_name.trim().to_string(), fx });
                                }
                            });
                        });
                        ui.add_space(4.0);
                        make_buttons(ui, &mut open_designer, &mut open_drawer);
                    });
                } else {
                    ui.add_space(4.0);
                    make_buttons(ui, &mut open_designer, &mut open_drawer);
                }
            }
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
            self.toast_good(tf!("Preset '{name}' bewaard", "Preset '{name}' saved"));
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

    /// Nog geen pad gekozen (of een lege pad): wat je hier kunt doen, en de kleuren van het hele liedje.
    fn inspector_empty(&mut self, ui: &mut egui::Ui) {
        let (mut act, mut layout) = (None, false);
        ui.spacing_mut().item_spacing.y = 4.0;
        if self.editor.sel_pads.is_empty() {
            ui.label(theme::strong(t!("Kies een pad", "Pick a pad")).size(15.0));
            ui.add(egui::Label::new(theme::dim(t!("Klik een pad aan om zijn kleur en licht te maken.", "Click a pad to set its colour and lights."))).wrap());
        } else {
            ui.label(theme::strong(t!("Lege pad", "Empty pad")).size(15.0));
            ui.add(egui::Label::new(theme::dim(t!("Zet er bij Indeling eerst een stukje van het liedje op.", "First put a slice of the song on it in Layout."))).wrap());
            ui.add_space(8.0);
            layout = theme::button(ui, icon::GRID, t!("Naar Indeling", "Go to Layout")).clicked();
        }
        ui.add_space(16.0);
        theme::hairline(ui);
        ui.add_space(12.0);
        ui.label(theme::strong(t!("Hele liedje", "Whole song")).size(13.0));
        ui.add_space(4.0);
        ui.scope(|ui| act = song_colors(ui));
        self.apply_song_colors(act);
        if layout {
            self.set_studio_tab(StudioTab::Arrange);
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
        d.name = if mine { name.to_string() } else { tf!("{name} (eigen)", "{name} (mine)") };
        self.designer = Some(d);
        egui::Popup::close_all(&self.ctx);
    }

    /// Een preset uit elkaar halen in de teken-editor: alle lagen samen omgezet naar beeldjes
    /// (50 ms per beeldje), elke pad en elk beeldje apart aan te passen. Een tekening of
    /// projectlicht opent als kopie.
    fn edit_preset_in_drawer(&mut self, name: &str, layers: &[LightFx]) {
        let groups = self.selected_groups();
        let origin = groups.first().and_then(|&g| self.game.song.as_ref().map(|s| lights::pos(s.map.groups[g].pad))).unwrap_or((3.0, 4.0));
        let mut d = crate::lights::drawing::Drawing::new(tf!("{name} (bewerkt)", "{name} (edited)"));
        if let [one] = layers
            && one.shape == Shape::Drawing
            && let Some(src) = lights::drawing::get(one.drawing)
        {
            let id = d.id;
            d = (*src).clone();
            d.id = id;
            d.name = tf!("{name} (bewerkt)", "{name} (edited)");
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
            self.toast_good(t!("Lichtvariant bewaard bij Favorieten", "Lights saved to Favourites"));
        } else {
            self.toast_info(t!("Lichtvariant uit Favorieten verwijderd", "Lights removed from Favourites"));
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
        if let Some(i) = theme::split_tabs(ui, &["Presets", t!("Van mij", "Mine")], usize::from(self.cfg.own_lights)) {
            self.cfg.own_lights = i == 1;
        }
        let own = self.cfg.own_lights;
        ui.add_space(8.0);
        let recent = self.cfg.recent_colors.clone();
        let mut cfg_changed = false;
        let mut filter = self.editor.filter;
        let (mut open_designer, mut open_drawer) = (false, false);
        if own {
            theme::search_field(ui, &mut self.editor.preset_search, t!("Zoek in mijn lichten", "Search my lights"));
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                let w = (ui.available_width() - 6.0) / 2.0;
                open_drawer = theme::wide_button(ui, icon::EDIT, t!("Tekenen", "Draw"), w)
                    .on_hover_text(t!(
                        "Zelf een licht tekenen, beeldje voor beeldje. Staat er een tekening op de gekozen laag, dan gaat die open",
                        "Draw your own lights, frame by frame. If the selected layer has a drawing, that one opens"
                    ))
                    .clicked();
                open_designer = theme::wide_button(ui, icon::PALETTE, t!("Ontwerpen", "Design"), w)
                    .on_hover_text(t!("Een eigen preset maken met vorm, kleuren, timing en meer", "Make your own preset with shape, colours, timing and more"))
                    .clicked();
            });
        } else {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                let w = ui.available_width() - theme::CONTROL_H - 6.0;
                ui.allocate_ui_with_layout(Vec2::new(w, theme::CONTROL_H), egui::Layout::left_to_right(egui::Align::Center), |ui| {
                    theme::search_field(ui, &mut self.editor.preset_search, t!("Zoek een licht", "Search lights"))
                });
                // Kleur en snelheid van de voorbeelden: één knop, want je stelt het zelden in.
                let b = theme::icon_button_sized(ui, icon::SLIDERS, t!("Kleur en snelheid", "Colour and speed"), theme::CONTROL_H, self.cfg.preset_paints_pad);
                egui::Popup::menu(&b).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
                    ui.set_min_width(230.0);
                    ui.horizontal(|ui| {
                        cfg_changed |= theme::toggle(ui, &mut self.cfg.preset_paints_pad).changed();
                        ui.label(t!("Eigen effectkleur", "Own effect colour")).on_hover_text(t!(
                            "Aan: het effect houdt de kleur die je kiest, en de pad krijgt die kleur ook (ook als de pad grijs is).\nUit: het effect neemt de kleur van de pad over.",
                            "On: the effect keeps the colour you choose, and the pad gets that colour too (even if the pad is grey).\nOff: the effect takes the pad's colour."
                        ));
                    });
                    ui.add_space(6.0);
                    ui.label(theme::small_label(t!("Snelheid van de voorbeelden", "Speed of the previews")));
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
                theme::dropdown(ui, "preset_filter", &filter.name(), ui.available_width() - theme::CONTROL_H - 6.0, |ui| {
                    egui::ScrollArea::vertical().max_height(420.0).show(ui, |ui| {
                        ui.selectable_value(&mut filter, PresetFilter::All, PresetFilter::All.name());
                        for c in Category::PATTERNS {
                            ui.selectable_value(&mut filter, PresetFilter::Cat(c), c.label());
                        }
                        ui.separator();
                        for f in [PresetFilter::Edge, PresetFilter::Projects] {
                            ui.selectable_value(&mut filter, f, f.name());
                        }
                        ui.separator();
                        ui.label(theme::overline(t!("Klassiek", "Classic")));
                        for c in Category::CLASSIC {
                            ui.selectable_value(&mut filter, PresetFilter::Cat(c), c.label());
                        }
                    });
                });
                if theme::icon_button_sized(
                    ui,
                    icon::DICE,
                    t!("Andere volgorde: laat steeds andere presets bovenaan zien", "Different order: shows other presets at the top each time"),
                    theme::CONTROL_H,
                    false,
                )
                .clicked()
                {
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
                .filter(|d| q.is_empty() || d.name.to_lowercase().contains(&q) || "tekening".contains(&q) || "drawing".contains(&q))
                .map(|d| Item::Own(Card { drawing: Some(d.id), ..Card::new(&d.name, vec![LightFx::drawn(d.id)]) }))
                .collect();
            if !list.is_empty() || q.is_empty() {
                sections.push((t!("Tekeningen", "Drawings").into(), list, q.is_empty()));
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
                sections.push((t!("Favorieten", "Favourites").into(), list, false));
            }
        }
        let mut loading_projects = false;
        if filter == PresetFilter::Projects && !own {
            match project_light_names(&mut self.editor.project_lights) {
                Some(list) => {
                    let list = list.into_iter().filter(|(name, _)| q.is_empty() || name.to_lowercase().contains(&q)).map(|(name, id)| Item::Own(Card::new(&name, vec![LightFx::drawn(id)]))).collect();
                    sections.push((t!("Uit projecten", "From projects").into(), list, false));
                }
                None => {
                    loading_projects = true;
                    ui.ctx().request_repaint_after(std::time::Duration::from_millis(200));
                }
            }
        }
        if !own && matches!(filter, PresetFilter::All | PresetFilter::Cat(_)) {
            let fits = |p: &&'static presets::Preset| !matches!(filter, PresetFilter::Cat(only) if only != p.category) && p.matches_shown(&q);
            // Alle patronen door elkaar: zo staat er naast elk kaartje iets heel anders.
            let (patterns, order) = (presets::patterns(), &self.editor.shuffled);
            let list: Vec<Item> = if order.len() == patterns.len() {
                order.iter().map(|i| &patterns[usize::from(*i)]).filter(fits).map(Item::Built).collect()
            } else {
                patterns.iter().filter(fits).map(Item::Built).collect()
            };
            if !list.is_empty() {
                let title = if let PresetFilter::Cat(c) = filter { c.label() } else { "Presets".into() };
                sections.push((title.into(), list, false));
            }
            for c in Category::CLASSIC {
                let list: Vec<Item> = presets::all()[patterns.len()..].iter().filter(|p| p.category == c).filter(fits).map(Item::Built).collect();
                if !list.is_empty() {
                    sections.push((tf!("Klassiek · {}", "Classic · {}", c.label()), list, false));
                }
            }
        }
        // Eén soort: de kop is al de keuzelijst.
        let headers = own || sections.len() > 1;
        let empty = sections.iter().all(|(_, list, new)| list.is_empty() && !new);
        if empty {
            ui.add_space(20.0);
            ui.label(theme::dim(match filter {
                PresetFilter::Projects if loading_projects => t!("Lichten uit je geïmporteerde projecten worden gelezen…", "Reading the lights from your imported projects…"),
                PresetFilter::Projects if q.is_empty() => t!("Nog geen lichten: importeer eerst een project bij Projecten.", "No lights yet: import a project under Projects first."),
                _ => t!("Niets gevonden", "Nothing found"),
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
        let row_h = card_w + CARD_TEXT + 8.0;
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
                                ui.label(theme::small_label(if *n < 1000 { n.to_string() } else { format!("{}{}{:03}", n / 1000, t!(".", ","), n % 1000) }));
                            });
                        });
                    }
                    Row::Cards(items) => {
                        ui.spacing_mut().item_spacing.x = 8.0;
                        for item in items {
                            let Some(c) = item else {
                                // Nieuwe tekening voor de gekozen pad.
                                let r = card_frame(ui, t!("Nieuwe tekening", "New drawing"), false, card_w, Sense::click(), |p, inner| {
                                    p.rect_stroke(inner.shrink(4.0), CornerRadius::same(8), Stroke::new(1.0, theme::BORDER_STRONG()), egui::StrokeKind::Inside);
                                    p.text(inner.center(), Align2::CENTER_CENTER, icon::ADD, FontId::proportional(22.0), theme::ACCENT());
                                });
                                if r.on_hover_text(t!(
                                    "Zelf een licht tekenen, beeldje voor beeldje; daarna met Op pad zetten op de gekozen pad",
                                    "Draw your own lights, frame by frame; then use Put on pad to put it on the selected pad"
                                ))
                                .clicked()
                                {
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
                                let (cell, _) = ui.allocate_exact_size(Vec2::new(card_w, card_w + CARD_TEXT), Sense::hover());
                                let art = Rect::from_min_size(cell.min + Vec2::splat(6.0), Vec2::splat(card_w - 12.0));
                                paint_preview_full(ui.painter(), art, (layers, order), (origin, spill), now, 1);
                                let field = Rect::from_min_max(Pos2::new(cell.left(), cell.bottom() - CARD_TEXT + 4.0), cell.max);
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
                                let settings = layers
                                    .iter()
                                    .map(|fx| tf!("{} · {}× · {} s wachttijd", "{} · {}× · {} s delay", fx.color.to_hex(), fmt_num(fx.speed), fmt_num(fx.delay)))
                                    .collect::<Vec<_>>()
                                    .join("\n");
                                r.on_hover_text(tf!("{settings}\nSleep tussen lichtlagen om de favoriet toe te voegen.", "{settings}\nDrag it between layers to add the favourite."))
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
                                    && ui.button(theme::icon_text(icon::EDIT, t!("Naam wijzigen", "Rename"))).clicked()
                                {
                                    self.editor.light_naming = Some((w, name.clone(), true));
                                    ui.close();
                                }
                                let drawn = layers.iter().all(|f| f.shape == Shape::Drawing);
                                if !drawn
                                    && let Some(first) = layers.first()
                                    && ui
                                        .button(theme::icon_text(icon::PALETTE, t!("Bewerken in de licht-ontwerper", "Edit in the light designer")))
                                        .on_hover_text(if layers.len() > 1 {
                                            t!("Alle instellingen van de eerste laag; bewaren als eigen preset", "All settings of the first layer; save as your own preset")
                                        } else {
                                            t!("Alle instellingen van dit effect; bewaren als eigen preset", "All settings of this effect; save as your own preset")
                                        })
                                        .clicked()
                                {
                                    edit_designer = Some((name.clone(), *first, mine));
                                    ui.close();
                                }
                                let label =
                                    if drawn { t!("Bewerken in de teken-editor", "Edit in the drawing editor") } else { t!("Uit elkaar halen in de teken-editor", "Take apart in the drawing editor") };
                                if ui
                                    .button(theme::icon_text(icon::GRID, label))
                                    .on_hover_text(t!("Elk beeldje en elke pad apart aanpassen; bewaren als eigen tekening", "Change every frame and every pad separately; save as your own drawing"))
                                    .clicked()
                                {
                                    edit_drawer = Some((name.clone(), layers.clone()));
                                    ui.close();
                                }
                                let colors = layers_colors(layers);
                                if !colors.is_empty()
                                    && ui
                                        .button(theme::icon_text(icon::COPY, t!("Kleuren kopiëren", "Copy colours")))
                                        .on_hover_text(t!(
                                            "Alleen de kleuren, niet het effect: zet ze daarna bij Kleuren op een pad",
                                            "Only the colours, not the effect: then put them on a pad under Colours"
                                        ))
                                        .clicked()
                                {
                                    copy_colors = Some(colors);
                                    ui.close();
                                }
                                ui.separator();
                                if light_favorite_button(ui, self.cfg.is_light_favorite(layers, order)) {
                                    favorite = Some((name.clone(), layers.clone(), order));
                                    ui.close();
                                }
                                if mine && ui.button(theme::icon_text(icon::DELETE, t!("Preset verwijderen", "Delete preset"))).clicked() {
                                    delete = Some(name.clone());
                                    ui.close();
                                }
                                if let Some(id) = c.drawing
                                    && ui
                                        .button(theme::icon_text(icon::DELETE, t!("Tekening verwijderen", "Delete drawing")))
                                        .on_hover_text(t!("Terug te zetten in de teken-editor bij Onlangs verwijderd", "Can be restored in the drawing editor under Recently deleted"))
                                        .clicked()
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
            self.toast_info(tf!(
                "{} gekopieerd · zet ze bij Kleuren op een pad",
                "{} copied · put them on a pad under Colours",
                crate::i18n::count(colors.len(), t!("kleur", "colour"), t!("kleuren", "colours"))
            ));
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
                self.toast_info(t!("Kies eerst een pad op de grid", "Pick a pad on the grid first"));
                return;
            }
            let layer = self.editor.layer;
            if groups.len() > 1 {
                self.toast_info(tf!("Preset op {} gekozen pads gezet · Ctrl+Z zet het terug", "Preset put on {} selected pads · Ctrl+Z undoes it", groups.len()));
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
                self.toast_info(tf!("Combinatie van {} lagen gezet vanaf laag {}", "Combination of {} layers added from layer {}", preset.layers.len(), layer + 1));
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
        ui.add_space(12.0);
        self.timeline(ui, now, &mut edit);
        ui.add_space(16.0);
        // Onder de tijdlijn: links de Launchpad, rechts alles over het gekozen stukje.
        let area = ui.available_rect_before_wrap();
        ui.allocate_rect(area, Sense::hover());
        let side_w = (area.width() * 0.38).clamp(280.0, 400.0);
        let (stage, side) = area.split_left_right_at_x(area.right() - side_w);
        let stage = stage.with_max_x(stage.right() - 16.0);
        // Boven de Launchpad de volgende stap, eronder de knoppen.
        const HINT: f32 = 36.0;
        const BELOW: f32 = 44.0;
        let size = (stage.height() - HINT - BELOW).min(stage.width()).clamp(160.0, 620.0);
        let mut center = ui.new_child(egui::UiBuilder::new().max_rect(Rect::from_min_size(stage.min, stage.size())).layout(egui::Layout::top_down(egui::Align::Center)).id_salt("arrange_stage"));
        self.arrange_pads(&mut center, size, &mut edit);
        self.side_panel(ui, side, "arrange_side", |app, ui| {
            app.slice_panel(ui, &mut edit);
            ui.add_space(8.0);
            app.section_colors(ui, &mut edit);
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
        let full = ui.available_width();
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            let size = |d: Difficulty| match d {
                Difficulty::Easy => t!("1 maat per pad", "1 bar per pad"),
                Difficulty::Normal => t!("Halve maat per pad", "Half a bar per pad"),
                Difficulty::Hard => t!("1 tel per pad", "1 beat per pad"),
                Difficulty::Expert => t!("Per tel en accent", "Per beat and accent"),
            };
            let mut pick = self.game.difficulty;
            theme::dropdown(ui, "slice_size", size(pick), 180.0, |ui| {
                for d in Difficulty::ALL {
                    ui.selectable_value(&mut pick, d, size(d));
                }
            });
            if pick != self.game.difficulty {
                self.set_difficulty(pick);
                let sub = self.editor.sub;
                self.editor = EditorState { sub, ..Default::default() };
            }
            let mut tempo: Option<TempoEdit> = None;
            ui.menu_button(theme::icon_text(icon::METRONOME, "Tempo"), |ui| {
                ui.set_min_width(240.0);
                ui.label(theme::overline("Tempo"));
                if ui.button("× 2").on_hover_text(t!("Te traag herkend", "Detected too slow")).clicked() {
                    tempo = Some(TempoEdit::Double);
                }
                if ui.button("÷ 2").on_hover_text(t!("Te snel herkend", "Detected too fast")).clicked() {
                    tempo = Some(TempoEdit::Halve);
                }
                ui.add_space(6.0);
                ui.label(theme::overline(t!("Maatstreep", "Bar line")));
                if ui.button(t!("Een tel eerder", "One beat earlier")).clicked() {
                    tempo = Some(TempoEdit::ShiftDownbeat(-1));
                }
                if ui.button(t!("Een tel later", "One beat later")).clicked() {
                    tempo = Some(TempoEdit::ShiftDownbeat(1));
                }
                ui.add_space(6.0);
                ui.label(theme::overline(t!("Alle tellen", "All beats")));
                if ui.button(t!("10 ms eerder", "10 ms earlier")).clicked() {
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
                let tip = t!("Terug naar de PadPlay-cover (je eigen covers blijven bewaard)", "Back to the PadPlay cover (your own covers are kept)");
                if theme::button(ui, icon::SYNC, t!("Automatisch", "Automatic")).on_hover_text(tip).clicked() {
                    self.activate_version(None);
                    self.game.reset();
                }
                // Zoom van de tijdlijn hieronder.
                let dur = self.game.song.as_ref().map_or(1.0, |s| s.analysis.duration.max(0.1));
                let min_zoom = (full / dur as f32).min(790.0);
                theme::info(
                    ui,
                    t!(
                        "Wiel = scrollen · Ctrl+wiel = zoomen\nSleep een knippunt (Alt = vrij)\nRechtsklik = knippen of samenvoegen",
                        "Wheel = scroll · Ctrl+wheel = zoom\nDrag a cut point (Alt = free)\nRight-click = cut or join"
                    ),
                );
                if self.editor.zoom > 0.0 && ui.available_width() > 170.0 {
                    ui.spacing_mut().slider_width = 100.0;
                    ui.add(egui::Slider::new(&mut self.editor.zoom, min_zoom..=800.0).logarithmic(true).show_value(false)).on_hover_text(t!("Inzoomen op de tijdlijn", "Zoom in on the timeline"));
                    ui.label(theme::small_label("Zoom"));
                }
            });
        });
    }

    fn timeline(&mut self, ui: &mut egui::Ui, now: f64, edit: &mut Edit) {
        let width = ui.available_width();
        let height = 152.0;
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
        p.rect(rect, CornerRadius::same(theme::CARD_RADIUS), theme::PANEL(), Stroke::new(1.0, theme::BORDER()), egui::StrokeKind::Inside);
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
            p.text(Pos2::new(r.left() + 4.0, r.top() + 6.0), Align2::LEFT_CENTER, lights::names::section(&sec.name), FontId::proportional(11.0), theme::MUTED());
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
            p.rect_filled(r, 5.0, if sel || !placed { c } else { c.gamma_multiply(0.45) });
            if sel {
                p.rect_stroke(r, 4.0, Stroke::new(1.5, theme::TEXT()), egui::StrokeKind::Outside);
                p.rect_filled(Rect::from_x_y_ranges(x0..=x1, wave.y_range()), 0.0, theme::line(0.05));
            }
            if r.width() > 26.0 {
                // Op een gekozen stukje staat de volle kleur, anders een zachte tint van het thema.
                let ink = if sel { Color32::BLACK } else { theme::TEXT() };
                let (mut label, col) = if !placed {
                    ("+".to_string(), theme::MUTED())
                } else if m.pages > 1 {
                    (format!("{}·{}", g.page + 1, pad_view::pad_name(g.pad)), ink)
                } else {
                    (pad_view::pad_name(g.pad), ink)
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
            ui.label(theme::small_label(tf!("Stukje {} · {}", "Slice {} · {}", i + 1, fmt_time(ct))));
            if ui.button(theme::icon_text(icon::CUT, t!("Hier knippen", "Cut here"))).clicked() {
                if song.map.split_slice(i, ct) {
                    structure = true;
                }
                ui.close();
            }
            if ui.button(theme::icon_text(icon::LINK, t!("Samenvoegen met volgende", "Join with the next one"))).clicked() {
                if song.map.merge_with_next(i) {
                    structure = true;
                }
                ui.close();
            }
            if ui.button(theme::icon_text(icon::ADD, t!("Eigen pad geven", "Give its own pad"))).clicked() {
                if song.map.detach_slice(i).is_some() {
                    structure = true;
                }
                ui.close();
            }
            if ui.button(theme::icon_text(icon::PLAY, t!("Afspelen", "Play"))).clicked() {
                play = Some((song.map.slices[i].start, song.map.slices[i].end));
                ui.close();
            }
        });
        if structure {
            self.editor.selected_slice = None;
            *edit = Edit::Structure;
        }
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
        // De volgende stap, in één regel boven de Launchpad.
        let open = m.unplaced_count();
        let chosen = self.editor.selected_slice.filter(|&i| i < m.slices.len());
        let busy = self.editor.chord_add || self.editor.link_mode;
        let (step, active) = match chosen {
            Some(_) if self.editor.chord_add => (t!("Klik op pads om ze bij dit stukje te zetten", "Click pads to add them to this slice").to_owned(), true),
            Some(_) if self.editor.link_mode => (t!("Klik op een pad om het stukje eraan te koppelen", "Click a pad to link the slice to it").to_owned(), true),
            Some(i) if !m.groups[m.slices[i].group].placed() => (tf!("Klik op een lege pad om stukje {} erop te zetten", "Click an empty pad to put slice {} on it", i + 1), true),
            _ if busy => (t!("Kies eerst een stukje in de tijdlijn", "First pick a slice in the timeline").to_owned(), true),
            _ if open > 0 => (tf!("{open} van {} stukjes staan nog niet op een pad", "{open} of {} slices are not on a pad yet", m.groups.len()), false),
            _ => (t!("Kies een stukje in de tijdlijn, of sleep een pad om hem te verplaatsen", "Pick a slice in the timeline, or drag a pad to move it").to_owned(), false),
        };
        let mut play: Option<(f64, f64)> = None;
        ui.allocate_ui_with_layout(Vec2::new(size, 28.0), egui::Layout::left_to_right(egui::Align::Center), |ui| {
            ui.set_width(size);
            let next = open > 0 && !active;
            let font = FontId::proportional(12.5);
            let room = ui.available_width() - if next { 170.0 } else { 0.0 };
            ui.label(RichText::new(super::library::fit(ui, &step, &font, room)).font(font).color(if active { theme::ACCENT() } else { theme::MUTED() })).on_hover_text(&step);
            if next {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if theme::button(ui, icon::NEXT, t!("Volgende plaatsen", "Place the next one"))
                        .on_hover_text(t!(
                            "Kies het eerste stukje dat nog nergens staat. Losse stukjes spelen vanzelf.",
                            "Pick the first slice without a pad. Slices without a pad play by themselves."
                        ))
                        .clicked()
                        && let Some(j) = m.slices.iter().position(|s| !m.groups[s.group].placed())
                    {
                        self.editor.selected_slice = Some(j);
                        self.editor.selected_group = Some(m.slices[j].group);
                        play = Some((m.slices[j].start, m.slices[j].end));
                    }
                });
            }
        });
        ui.add_space(4.0);
        let text_fn = |p: Pad| -> Option<String> { counts.iter().find(|(pp, _)| *pp == p).map(|(_, c)| format!("×{c}")) };
        let opts = PadOptions { selected: &sel_pad, pad_text: Some(&text_fn), ..Default::default() };
        let r = pad_view::launchpad(ui, &frame, size, &mut self.editor.arrange_pad_state, &opts);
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
        ui.add_space(8.0);
        ui.allocate_ui_with_layout(Vec2::new(size, 32.0), egui::Layout::left_to_right(egui::Align::Center), |ui| {
            ui.set_width(size);
            ui.spacing_mut().item_spacing.x = 6.0;
            let tip = t!("Koppelen: kies een stukje in de tijdlijn en klik dan op een pad (lege pad = nieuwe pad)", "Link: pick a slice in the timeline, then click a pad (empty pad = new pad)");
            let link = self.editor.link_mode;
            if theme::icon_button_sized(ui, icon::LINK, tip, 32.0, link).clicked() {
                self.editor.link_mode = !link;
                self.editor.chord_add = false;
            }
            if let Some(g) = self.editor.selected_group.filter(|&g| m.groups.get(g).is_some_and(|g| g.placed() && g.page == page))
                && theme::icon_button(ui, icon::CLOSE, t!("Pad leegmaken: het stukje speelt dan vanzelf", "Clear the pad: the slice then plays by itself")).clicked()
            {
                m.unplace_group(g);
                *edit = Edit::Structure;
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                theme::info(
                    ui,
                    t!(
                        "Sleep een pad om te verplaatsen · klik = luisteren · rechterkolom = pagina's\nGrijze stukjes staan nog op geen pad: kies er een in de tijdlijn en klik op een lege pad",
                        "Drag a pad to move it · click = listen · right column = pages\nGrey slices are not on a pad yet: pick one in the timeline and click an empty pad"
                    ),
                );
                if m.pages < map::MAX_PAGES && theme::button(ui, icon::ADD, t!("Pagina", "Page")).on_hover_text(t!("Extra pagina met lege pads", "Extra page with empty pads")).clicked() {
                    m.pages += 1;
                    self.editor.page = m.pages - 1;
                    *edit = Edit::Save;
                }
                if m.pages > 1 {
                    let (page, pages) = (page + 1, m.pages);
                    ui.label(theme::small_label(tf!("Pagina {page} van {pages}", "Page {page} of {pages}")));
                }
            });
        });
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
        ui.scope(|ui| {
            let Some(i) = self.editor.selected_slice.filter(|i| *i < m.slices.len()) else {
                ui.label(theme::strong(t!("Kies een stukje", "Pick a slice")).size(15.0));
                ui.add(
                    egui::Label::new(theme::dim(t!(
                        "Klik in de tijdlijn op een stukje om het te horen. Daarna zet je het op een pad, knip je het of voeg je het samen.",
                        "Click a slice in the timeline to hear it. Then put it on a pad, cut it or join it."
                    )))
                    .wrap(),
                );
                ui.add_space(12.0);
                return;
            };
            let sl = m.slices[i].clone();
            let g = &m.groups[sl.group];
            let place = if g.placed() {
                if m.pages > 1 { tf!("pad {} op pagina {}", "pad {} on page {}", pad_view::pad_name(g.pad), g.page + 1) } else { format!("pad {}", pad_view::pad_name(g.pad)) }
            } else {
                t!("nog op geen pad", "not on a pad yet").into()
            };
            let color = if g.placed() { theme::led(g.color) } else { theme::BORDER_STRONG() };
            ui.horizontal(|ui| {
                let (r, _) = ui.allocate_exact_size(Vec2::splat(36.0), Sense::hover());
                ui.painter().rect_filled(r, CornerRadius::same(theme::PILL), color);
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 1.0;
                    ui.label(theme::strong(tf!("Stukje {} van {}", "Slice {} of {}", i + 1, m.slices.len())).size(15.0));
                    ui.label(theme::small_label(format!("{} – {} · {place}", fmt_time(sl.start), fmt_time(sl.end))));
                });
            });
            ui.add_space(12.0);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = Vec2::splat(6.0);
                if theme::primary_button(ui, icon::PLAY, t!("Afspelen", "Play")).clicked() {
                    play = Some((sl.start, sl.end));
                }
                let mut step = None;
                ui.add_enabled_ui(i > 0, |ui| {
                    if theme::icon_button(ui, icon::PREV, t!("Vorige stukje", "Previous slice")).clicked() {
                        step = i.checked_sub(1);
                    }
                });
                ui.add_enabled_ui(i + 1 < m.slices.len(), |ui| {
                    if theme::icon_button(ui, icon::NEXT, t!("Volgende stukje", "Next slice")).clicked() {
                        step = Some(i + 1);
                    }
                });
                if let Some(s) = step.and_then(|k| m.slices.get(k)) {
                    self.editor.selected_slice = step;
                    self.editor.selected_group = Some(s.group);
                    play = Some((s.start, s.end));
                }
                let tip = t!("Alleen dit stukje een ander licht geven, ook als er meer op deze pad staan", "Give only this slice different lights, even if there are more on this pad");
                if m.groups[sl.group].placed() && theme::button(ui, icon::PALETTE, t!("Licht", "Lights")).on_hover_text(tip).clicked() {
                    let g = &m.groups[sl.group];
                    to_light = Some((g.page, g.pad));
                }
            });
            ui.add_space(14.0);
            // Pads die samen met de hoofdpad gedrukt worden (een akkoord).
            ui.horizontal_wrapped(|ui| {
                ui.label(theme::strong(t!("Samen gedrukt", "Pressed together")).size(13.0));
                theme::info(
                    ui,
                    t!(
                        "Pads die je tegelijk met de hoofdpad drukt: samen één stukje, elk met zijn eigen licht. Bij 'Klinkt' kies je of het geluid meteen komt of pas als je ze allemaal drukt.\nZet 'Pad erbij' aan en klik op pads om ze toe te voegen; klik nog eens om er een weer af te halen.",
                        "Pads you press together with the main pad: one slice, each pad with its own lights. Under 'Sounds' you choose whether the sound starts right away or only when you press them all.\nTurn on 'Add pad' and click pads to add them; click again to remove one."
                    ),
                );
            });
            let mut chord_edit: Option<(usize, bool)> = None;
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = Vec2::new(6.0, 6.0);
                let name = |g: &map::Group| if g.placed() { if m.pages > 1 { format!("{}·{}", g.page + 1, pad_view::pad_name(g.pad)) } else { pad_view::pad_name(g.pad) } } else { t!("geen pad", "no pad").into() };
                for (k, gi) in sl.groups().enumerate() {
                    let Some(grp) = m.groups.get(gi) else { continue };
                    egui::Frame::new().fill(theme::RAISED()).corner_radius(CornerRadius::same(6)).inner_margin(egui::Margin::symmetric(8, 3)).show(ui, |ui| {
                        ui.horizontal(|ui| {
                            let (r, _) = ui.allocate_exact_size(Vec2::splat(10.0), Sense::hover());
                            ui.painter().rect_filled(r, 2.0, theme::led(grp.color));
                            ui.label(RichText::new(name(grp)).size(12.0).color(theme::TEXT()));
                            if k == 0 {
                                if !sl.with.is_empty() {
                                    ui.label(theme::small_label(t!("hoofdpad", "main pad")));
                                }
                            } else {
                                if theme::icon_button_sized(ui, icon::STAR, t!("Hoofdpad maken", "Make main pad"), 20.0, false).clicked() {
                                    chord_edit = Some((gi, true));
                                }
                                if theme::icon_button_sized(ui, icon::CLOSE, t!("Van dit stukje afhalen", "Remove from this slice"), 20.0, false).clicked() {
                                    chord_edit = Some((gi, false));
                                }
                            }
                        });
                    });
                }
                let on = self.editor.chord_add;
                if theme::pill(ui, if on { t!("Klaar", "Done") } else { t!("+ Pad erbij", "+ Add pad") }, on).on_hover_text(t!("Klik daarna op pads in de Launchpad hiernaast", "Then click pads on the Launchpad on the left")).clicked() {
                    self.editor.chord_add = !on;
                    if !on {
                        self.editor.link_mode = false;
                    }
                }
            });
            // Hoe samen gedrukte pads klinken (voor de hele cover).
            if !sl.with.is_empty() {
                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    ui.label(theme::overline(t!("Klinkt", "Sounds")));
                    let cur = if m.chord_play == map::ChordPlay::All { 1 } else { 0 };
                    let tips = [
                        t!("Het geluid komt meteen bij de eerste pad; de andere pads geven alleen hun licht. Er valt nooit iets stil.", "The sound starts with the first pad; the other pads only show their lights. Nothing ever goes silent."),
                        t!("Het geluid komt pas als je alle pads van dit stukje gedrukt hebt (binnen 0,3 s). Eén pad alleen doet niets.", "The sound only starts once you have pressed every pad of this slice (within 0.3 s). One pad alone does nothing."),
                    ];
                    if let Some(k) = theme::segmented(ui, &[t!("Meteen", "Right away"), t!("Als alle pads gedrukt zijn", "When all pads are pressed")], cur, &tips) {
                        m.chord_play = if k == 1 { map::ChordPlay::All } else { map::ChordPlay::First };
                        *edit = Edit::Save;
                    }
                    theme::info(ui, t!("Geldt voor alle stukjes met meer pads in deze cover.", "Applies to every slice with more than one pad in this cover."));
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
            ui.add_space(10.0);
            theme::fold(ui, "la_cut", t!("Knippen en samenvoegen", "Cut and join"), "", true, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = Vec2::splat(6.0);
                    if theme::button(ui, icon::CUT, t!("In tweeën", "In two")).on_hover_text(t!("Precies in het midden knippen", "Cut exactly in the middle")).clicked()
                        && m.split_slice(i, (sl.start + sl.end) / 2.0)
                    {
                        *edit = Edit::Structure;
                    }
                    if theme::button(ui, icon::LINK, t!("Samenvoegen", "Join")).on_hover_text(t!("Met het volgende stukje", "With the next slice")).clicked() && m.merge_with_next(i) {
                        *edit = Edit::Structure;
                    }
                    if theme::button(ui, icon::ADD, t!("Eigen pad", "Own pad")).on_hover_text(t!("Dit stukje los van zijn herhalingen op een eigen pad", "Put this slice on its own pad, apart from its repeats")).clicked()
                        && let Some(g) = m.detach_slice(i)
                    {
                        self.editor.selected_group = Some(g);
                        *edit = Edit::Structure;
                    }
                });
            });
            // Snelle stukjes: hetzelfde stukje in tikken op dezelfde pad.
            theme::fold(ui, "la_taps", t!("Tikken op deze pad", "Taps on this pad"), "", false, |ui| ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = Vec2::splat(6.0);
                let beats: Vec<f64> = song.analysis.beats.iter().copied().filter(|&b| b > sl.start && b < sl.end).collect();
                let period = song.analysis.beat_period();
                let mut cuts: Option<Vec<f64>> = None;
                for (label, tip, per_beat) in [(t!("Per tel", "Every beat"), t!("Een tik op elke tel", "One tap on every beat"), 1usize), (t!("½ tel", "½ beat"), t!("Twee tikken per tel", "Two taps per beat"), 2), (t!("¼ tel", "¼ beat"), t!("Vier tikken per tel (heel snel)", "Four taps per beat (very fast)"), 4)] {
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
                    if theme::pill(ui, &format!("{n}×"), false).on_hover_text(tf!("In {n} gelijke tikken", "In {n} equal taps")).clicked() {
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
            }));
            // Volgende stukjes op dezelfde pad: vaker drukken en het liedje gaat verder.
            if m.groups[sl.group].placed() {
                let tip = t!(
                    "De volgende stukjes van het liedje komen ook op deze pad.\nDruk er een paar keer op en het liedje gaat gewoon verder,\nzonder hetzelfde stukje te herhalen.",
                    "The next slices of the song go on this pad too.\nPress it a few times and the song simply carries on,\nwithout repeating the same slice."
                );
                theme::fold(ui, "la_continue", t!("Doorgaan op deze pad", "Continue on this pad"), "", false, |ui| ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = Vec2::splat(6.0);
                    theme::info(ui, tip);
                    for (n, label) in [(Some(1), "+1"), (Some(2), "+2"), (Some(4), "+4"), (None, t!("Tot eind van het deel", "To the end of the part"))] {
                        if theme::pill(ui, label, false).clicked() {
                            let (moved, g) = m.continue_on_pad(sl.group, n);
                            if moved > 0 {
                                self.editor.selected_group = Some(g);
                                *edit = Edit::Structure;
                            }
                        }
                    }
                }));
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
        theme::fold(ui, "la_colors", t!("Kleuren per deel", "Colours per part"), "", true, |ui| {
            let mut names: Vec<(usize, String)> = Vec::new();
            for s in &song.analysis.sections {
                if !names.iter().any(|(l, _)| *l == s.label) {
                    names.push((s.label, lights::names::section(&s.name).into_owned()));
                }
            }
            ui.spacing_mut().item_spacing.y = 4.0;
            for (label, name) in names {
                let cur = song.map.label_colors.get(label).copied().unwrap_or_default();
                theme::row(ui, &name, |ui| {
                    if let Some(c) = custom_color_button(ui, cur, true) {
                        song.map.set_label_color(label, c);
                        *edit = Edit::Save;
                    }
                });
            }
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
