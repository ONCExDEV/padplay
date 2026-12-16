//! Instellingen die bewaard blijven tussen sessies (%APPDATA%\PadPlay\config.json).

use crate::device::{ManualPorts, Model};
use crate::game::record::RecQuantize;
use crate::game::{ButtonMap, GameSettings, IdleStyle, Mode, Quantize};
use crate::lights::fx::LightFx;
use crate::lights::presets::{LightFavorite, UserPreset};
use crate::lights::{LayerOrder, ShowSettings};
use crate::song::kit::Zone;
use crate::song::{Difficulty, LayoutStyle};
use crate::util;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// Sortering van de bibliotheek.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum LibrarySort {
    #[default]
    Title,
    Artist,
    Bpm,
    Duration,
    Added,
}

impl LibrarySort {
    pub const ALL: [LibrarySort; 5] = [LibrarySort::Title, LibrarySort::Artist, LibrarySort::Bpm, LibrarySort::Duration, LibrarySort::Added];

    pub fn name(self) -> &'static str {
        match self {
            LibrarySort::Title => "Titel",
            LibrarySort::Artist => "Artiest",
            LibrarySort::Bpm => "Tempo",
            LibrarySort::Duration => "Duur",
            LibrarySort::Added => "Nieuwste",
        }
    }
}

/// Welke liedjes de bibliotheek laat zien.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum LibraryFilter {
    #[default]
    All,
    Favorites,
    Recent,
    Edited,
    /// Liedjes zonder artiest (en dus meestal zonder echte naam).
    Unnamed,
}

impl LibraryFilter {
    pub const ALL: [LibraryFilter; 5] = [LibraryFilter::All, LibraryFilter::Favorites, LibraryFilter::Recent, LibraryFilter::Edited, LibraryFilter::Unnamed];

    pub fn name(self) -> &'static str {
        match self {
            LibraryFilter::All => "Alles",
            LibraryFilter::Favorites => "Favorieten",
            LibraryFilter::Recent => "Recent",
            LibraryFilter::Edited => "Bewerkt",
            LibraryFilter::Unnamed => "Zonder naam",
        }
    }
}

/// Thema van de app.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum ThemeMode {
    /// Volgt Windows (licht of donker).
    #[default]
    System,
    Light,
    Dark,
}

impl ThemeMode {
    pub const ALL: [ThemeMode; 3] = [ThemeMode::System, ThemeMode::Light, ThemeMode::Dark];

    pub fn name(self) -> &'static str {
        match self {
            ThemeMode::System => "Systeem",
            ThemeMode::Light => "Licht",
            ThemeMode::Dark => "Donker",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    /// Licht, donker of zoals Windows.
    pub theme: ThemeMode,
    pub mode: Mode,
    pub difficulty: Difficulty,
    pub game: GameSettings,
    pub show: ShowSettings,
    /// None = automatisch zoeken.
    pub manual_ports: Option<ManualPorts>,
    pub preferred_model: Option<Model>,
    /// None = standaard geluidsuitgang.
    pub audio_device: Option<String>,
    /// Volume van alles wat PadPlay laat horen (1 = normaal, tot `VOLUME_MAX`).
    pub volume: f32,
    /// Geluid tijdelijk uit; het volume blijft bewaard.
    pub muted: bool,
    /// Helderheid van de Launchpad (0..1, alleen X / Mini MK3).
    pub brightness: f32,
    /// Hoe fel de lichten op het Podium zijn, op het scherm en de Launchpad (1 = normaal).
    pub stage_brightness: f32,
    pub last_track: Option<PathBuf>,
    /// Liedjesnaam over de Launchpad laten lopen bij het laden.
    pub scroll_title: bool,
    /// Volgende liedje automatisch laden als een liedje klaar is.
    pub auto_next: bool,
    /// Toetsenbord als Launchpad (rijen 1-8 / QWERTY…).
    pub keyboard_pads: bool,
    /// Eigen lichteffecten die de gebruiker als preset bewaard heeft.
    pub user_presets: Vec<UserPreset>,
    /// Lichtvarianten met alle instellingen, onafhankelijk van de presets.
    pub light_favorites: Vec<LightFavorite>,
    /// Zelf getekende lichten (teken-editor).
    pub drawings: Vec<crate::lights::drawing::Drawing>,
    /// Onlangs verwijderde tekeningen (nieuwste eerst), om terug te zetten.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub drawings_trash: Vec<crate::lights::drawing::Drawing>,
    /// Kleuren die de gebruiker onlangs gekozen heeft (Studio).
    pub recent_colors: Vec<crate::device::Rgb>,
    /// Hoe nieuwe indelingen gemaakt worden.
    pub layout_style: LayoutStyle,
    /// Wat de knoppen boven en rechts doen.
    pub buttons: ButtonMap,
    /// Animatie op de Launchpad zonder liedje.
    pub idle: IdleStyle,
    pub favorites: Vec<PathBuf>,
    /// Laatst gespeelde liedjes, nieuwste eerst.
    pub recent: Vec<PathBuf>,
    pub library_sort: LibrarySort,
    pub library_filter: LibraryFilter,
    /// Hoesjes tonen in de bibliotheek.
    pub show_covers: bool,
    /// Looper: drukken op het raster leggen.
    pub loop_quantize: Quantize,
    /// Opnemen in de Studio: drukken op de tel leggen.
    pub rec_quantize: RecQuantize,
    /// Eén maat aftellen voor het opnemen.
    pub rec_count_in: bool,
    /// Linkermenu ingeklapt (alleen pictogrammen), voor meer ruimte.
    pub nav_compact: bool,
    /// Breedte van de instellingenkolom in Studio Licht (verschuifbaar, onthouden).
    pub studio_inspector_w: f32,
    /// Open/dicht van uitklapbare categorieën, per id (onthouden na herstarten).
    pub folds: std::collections::BTreeMap<String, bool>,
    /// Presets: de kleur van het effect komt ook op de pad (in plaats van andersom).
    pub preset_paints_pad: bool,
    /// De effectkleur voor presets als `preset_paints_pad` aan staat.
    pub preset_color: crate::device::Rgb,
    /// Snelheid van de voorbeelden in de presetlijst (1 = normaal).
    pub preset_preview_speed: f32,
    /// Eigen presets voor het randlicht (naam, look).
    pub edge_presets: Vec<(String, crate::lights::edge::EdgeLook)>,
    /// Opnemen: het liedje begint pas bij de eerste druk op een pad (geen aftellen).
    pub rec_start_on_pad: bool,
    /// Kleur en lichten van nieuwe pads bij het inspelen.
    pub rec_style: crate::song::map::RecordStyle,
    /// Waar een nieuwe drumkit komt.
    pub kit_zone: Zone,
    /// Projecten-tab: instellingen voor Leren en Automatisch.
    pub learn: crate::project::learn::LearnOptions,
    /// Verschuifbare en inklapbare zijpanelen per scherm (alleen wat de gebruiker wijzigde).
    pub panes: std::collections::BTreeMap<String, PaneState>,
    /// Gewenste audiobuffer in frames (`None` = standaard van het apparaat).
    pub audio_buffer: Option<u32>,
    /// Projecten-tab: favoriete projecten (project-id's).
    pub project_favorites: Vec<String>,
    /// Projecten-tab: alleen favorieten tonen.
    pub project_only_favorites: bool,
    /// Projecten-tab: laatst geopende projecten (nieuwste eerst, max. 6).
    pub recent_projects: Vec<String>,
    /// Bibliotheek als hoesjesraster (anders een lijst).
    pub library_grid: bool,
    /// Grootte van de hele interface (1 = normaal; kleiner voor laptops, groter voor grote schermen).
    pub ui_scale: f32,
    /// Browserkolom links ingeklapt.
    pub browser_hidden: bool,
    /// Breedte van de browserkolom (verschuifbaar, onthouden).
    pub browser_w: f32,
    /// Lichttijdlijn in de Studio ingeklapt.
    pub timeline_hidden: bool,
}

/// Stand van een zijpaneel: eigen breedte (`None` = standaardbreedte) en open of ingeklapt.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PaneState {
    pub width: Option<f32>,
    pub open: bool,
}

impl Default for PaneState {
    fn default() -> Self {
        Self { width: None, open: true }
    }
}

impl Default for Config {
    fn default() -> Self {
        Self {
            theme: ThemeMode::System,
            mode: Mode::Song,
            difficulty: Difficulty::Normal,
            game: GameSettings::default(),
            show: ShowSettings::default(),
            manual_ports: None,
            preferred_model: None,
            audio_device: None,
            volume: 0.9,
            muted: false,
            brightness: 1.0,
            stage_brightness: 1.0,
            last_track: None,
            scroll_title: false,
            auto_next: false,
            keyboard_pads: true,
            user_presets: Vec::new(),
            light_favorites: Vec::new(),
            drawings: Vec::new(),
            drawings_trash: Vec::new(),
            recent_colors: Vec::new(),
            layout_style: LayoutStyle::default(),
            buttons: ButtonMap::default(),
            idle: IdleStyle::default(),
            favorites: Vec::new(),
            recent: Vec::new(),
            library_sort: LibrarySort::default(),
            library_filter: LibraryFilter::default(),
            show_covers: true,
            loop_quantize: Quantize::default(),
            rec_quantize: RecQuantize::default(),
            rec_count_in: true,
            rec_start_on_pad: false,
            nav_compact: false,
            studio_inspector_w: 300.0,
            folds: Default::default(),
            preset_paints_pad: false,
            preset_color: crate::device::Rgb::CYAN,
            preset_preview_speed: 1.0,
            edge_presets: Vec::new(),
            rec_style: Default::default(),
            kit_zone: Zone::default(),
            learn: Default::default(),
            panes: Default::default(),
            audio_buffer: None,
            project_favorites: Vec::new(),
            project_only_favorites: false,
            recent_projects: Vec::new(),
            library_grid: true,
            ui_scale: 1.0,
            browser_hidden: false,
            browser_w: 232.0,
            timeline_hidden: false,
        }
    }
}

/// Harder dan normaal mag tot hier (pieken worden zacht afgevlakt).
pub const VOLUME_MAX: f32 = 1.5;

/// Zo zwak en zo fel kan het Podium.
pub const STAGE_BRIGHTNESS: std::ops::RangeInclusive<f32> = 0.05..=1.5;

impl Config {
    /// Wat er echt naar de geluidskaart gaat: het ingestelde volume, of stil.
    pub fn loudness(&self) -> f32 {
        if self.muted || !self.volume.is_finite() { 0.0 } else { self.volume.clamp(0.0, VOLUME_MAX) }
    }

    /// Volume een stapje harder of zachter (in stappen van hele procenten); dan gaat dempen eraf.
    pub fn nudge_volume(&mut self, by: f32) {
        self.volume = (((self.volume + by) * 100.0).round() / 100.0).clamp(0.0, VOLUME_MAX);
        self.muted = false;
    }

    /// Podiumlicht bijstellen, binnen de grenzen en op hele procenten.
    pub fn set_stage_brightness(&mut self, level: f32) {
        let level = if level.is_finite() { level } else { 1.0 };
        self.stage_brightness = ((level * 100.0).round() / 100.0).clamp(*STAGE_BRIGHTNESS.start(), *STAGE_BRIGHTNESS.end());
    }

    pub fn path() -> PathBuf {
        util::data_dir().join("config.json")
    }

    pub fn load() -> Self {
        util::load_json(&Self::path()).unwrap_or_default()
    }

    pub fn save(&self) {
        let _ = util::save_json(&Self::path(), self);
    }

    pub fn is_favorite(&self, p: &PathBuf) -> bool {
        self.favorites.contains(p)
    }

    pub fn is_light_favorite(&self, layers: &[LightFx], order: LayerOrder) -> bool {
        self.light_favorites.iter().any(|f| f.layers == layers && f.order == order)
    }

    pub fn toggle_light_favorite(&mut self, label: &str, layers: Vec<LightFx>, order: LayerOrder) -> bool {
        if let Some(i) = self.light_favorites.iter().position(|f| f.layers == layers && f.order == order) {
            self.light_favorites.remove(i);
            return false;
        }
        let name =
            std::iter::once(label.to_owned()).chain((2..).map(|i| format!("{label} ({i})"))).find(|name| self.light_favorites.iter().all(|f| f.name != *name)).unwrap_or_else(|| label.to_owned());
        self.light_favorites.insert(0, LightFavorite { name, layers, order });
        true
    }

    pub fn toggle_favorite(&mut self, p: &PathBuf) {
        if let Some(i) = self.favorites.iter().position(|f| f == p) {
            self.favorites.remove(i);
        } else {
            self.favorites.push(p.clone());
        }
    }

    /// Eigen breedte van een paneel (`None` = standaard).
    pub fn pane_width(&self, id: &str) -> Option<f32> {
        self.panes.get(id).and_then(|p| p.width).filter(|w| w.is_finite() && *w > 0.0)
    }

    /// Is het paneel open? Zonder bewaarde stand: open.
    pub fn pane_open(&self, id: &str) -> bool {
        self.panes.get(id).is_none_or(|p| p.open)
    }

    /// Breedte en open/dicht van een paneel bewaren. Alles op standaard wist de regel weer.
    pub fn set_pane(&mut self, id: &str, width: Option<f32>, open: bool) {
        if width.is_none() && open {
            self.panes.remove(id);
        } else {
            self.panes.insert(id.to_owned(), PaneState { width, open });
        }
    }

    pub fn is_project_favorite(&self, id: &str) -> bool {
        self.project_favorites.iter().any(|f| f == id)
    }

    pub fn toggle_project_favorite(&mut self, id: &str) {
        if let Some(i) = self.project_favorites.iter().position(|f| f == id) {
            self.project_favorites.remove(i);
        } else {
            self.project_favorites.push(id.to_owned());
        }
    }

    pub fn push_recent(&mut self, p: &PathBuf) {
        self.recent.retain(|r| r != p);
        self.recent.insert(0, p.clone());
        self.recent.truncate(50);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stage_brightness_stays_visible_and_old_settings_are_normal() {
        let mut c: Config = serde_json::from_str(r#"{"brightness":0.8}"#).unwrap();
        assert_eq!(c.stage_brightness, 1.0);
        for (set, got) in [(0.6, 0.6), (-1.0, 0.05), (9.0, 1.5), (f32::NAN, 1.0)] {
            c.set_stage_brightness(set);
            assert_eq!(c.stage_brightness, got);
        }
    }

    #[test]
    fn volume_and_mute() {
        let old: Config = serde_json::from_str(r#"{"volume":0.8}"#).unwrap();
        assert!(!old.muted && old.loudness() == 0.8, "oude instellingen blijven hoorbaar");
        let mut c = Config { volume: 1.48, muted: true, ..Default::default() };
        assert_eq!(c.loudness(), 0.0);
        c.nudge_volume(0.05);
        assert_eq!((c.volume, c.loudness()), (VOLUME_MAX, VOLUME_MAX), "harder zetten heft dempen op, tot het maximum");
        c.volume = 0.02;
        c.nudge_volume(-0.05);
        assert_eq!(c.volume, 0.0);
    }

    #[test]
    fn roundtrip_and_defaults_for_missing_fields() {
        let c = Config { volume: 0.5, mode: Mode::Rhythm, ..Default::default() };
        let s = serde_json::to_string(&c).unwrap();
        let back: Config = serde_json::from_str(&s).unwrap();
        assert_eq!(back, c);
        // Oud bestand met maar één veld werkt nog.
        let partial: Config = serde_json::from_str(r#"{"volume":0.3}"#).unwrap();
        assert_eq!(partial.volume, 0.3);
        assert_eq!(partial.difficulty, Difficulty::Normal);
        assert_eq!(partial.buttons, ButtonMap::standard());
    }

    #[test]
    fn old_config_gets_new_defaults() {
        let c: Config = serde_json::from_str(r#"{"volume":0.3,"nav_compact":true}"#).unwrap();
        assert!(c.panes.is_empty());
        assert_eq!(c.audio_buffer, None);
        assert!(c.project_favorites.is_empty());
        assert!(!c.project_only_favorites);
        assert!(c.pane_open("play_side"));
        assert_eq!(c.pane_width("play_side"), None);
        // Een paneel met alleen een breedte (zonder "open") blijft open.
        let c: Config = serde_json::from_str(r#"{"panes":{"x":{"width":333.0}}}"#).unwrap();
        assert_eq!(c.pane_width("x"), Some(333.0));
        assert!(c.pane_open("x"));
    }

    #[test]
    fn pane_state_roundtrip_and_reset() {
        let mut c = Config::default();
        c.set_pane("play_side", Some(410.0), true);
        c.set_pane("settings_nav", None, false);
        let back: Config = serde_json::from_slice(&serde_json::to_vec(&c).unwrap()).unwrap();
        assert_eq!(back.pane_width("play_side"), Some(410.0));
        assert!(back.pane_open("play_side"));
        assert!(!back.pane_open("settings_nav"));
        // Terug naar de standaard haalt de regel weg.
        c.set_pane("play_side", None, true);
        assert!(!c.panes.contains_key("play_side"));
        // Een onzinnige breedte telt als standaard.
        c.set_pane("bad", Some(f32::NAN), true);
        assert_eq!(c.pane_width("bad"), None);
    }

    #[test]
    fn project_favorites_toggle() {
        let mut c = Config::default();
        c.toggle_project_favorite("a");
        c.toggle_project_favorite("b");
        assert!(c.is_project_favorite("a"));
        c.toggle_project_favorite("a");
        assert!(!c.is_project_favorite("a"));
        assert!(c.is_project_favorite("b"));
    }

    #[test]
    fn favorites_and_recent() {
        let mut c = Config::default();
        let a = PathBuf::from("a.mp3");
        let b = PathBuf::from("b.mp3");
        c.toggle_favorite(&a);
        assert!(c.is_favorite(&a));
        c.toggle_favorite(&a);
        assert!(!c.is_favorite(&a));
        c.push_recent(&a);
        c.push_recent(&b);
        c.push_recent(&a);
        assert_eq!(c.recent, vec![a, b]);
    }

    #[test]
    fn light_favorites_store_exact_settings_independently() {
        use crate::device::Rgb;
        use crate::lights::fx::Shape;
        let mut c = Config::default();
        let sweep = LightFx { delay: 0.123, fade_out: 0.35, length: 1.25, ..LightFx::new(Shape::CenterSweep, Rgb::RED) };
        let pulse = LightFx { pulse_rate: 2.0, ..LightFx::new(Shape::Pulse, Rgb::GREEN) };
        let original = vec![sweep, pulse];
        let faster = vec![LightFx { speed: 1.001, ..sweep }, pulse];
        assert!(c.toggle_light_favorite("Sweep", original.clone(), LayerOrder::Together));
        assert!(c.toggle_light_favorite("Sweep", faster.clone(), LayerOrder::Together));
        assert!(c.toggle_light_favorite("Sweep", original.clone(), LayerOrder::Sequential));
        assert_ne!(c.light_favorites[0].name, c.light_favorites[1].name);
        let mut reopened: Config = serde_json::from_slice(&serde_json::to_vec(&c).unwrap()).unwrap();
        assert_eq!(reopened.light_favorites, c.light_favorites);
        assert!(!reopened.toggle_light_favorite("Sweep", faster, LayerOrder::Together));
        assert!(reopened.is_light_favorite(&original, LayerOrder::Together));
        assert!(reopened.is_light_favorite(&original, LayerOrder::Sequential));
    }
}
