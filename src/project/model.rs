//! Het eigen, bronformaat-onafhankelijke projectmodel.
//!
//! Een importer (Ableton/Kaskobi, later Apollo of losse MIDI) zet een bronproject om naar dit
//! model; de speler kent alleen dit model. Alles is serialiseerbaar, zodat een geïmporteerd
//! project zonder het origineel opnieuw geopend kan worden.

pub use crate::audio::mastering::{BusStage, EqBand, EqDevice, LimiterParams};
use serde::{Deserialize, Serialize};

/// Versie van het opgeslagen formaat (`project.json`).
pub const FORMAT_VERSION: u32 = 1;

/// Versie van de omzetting. Omhoog bij elke verbetering in het omzetten; een project dat met een
/// oudere versie is omgezet, wordt bij opnieuw importeren opnieuw omgezet.
pub const CONVERTER_VERSION: u32 = 25;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Project {
    pub format_version: u32,
    pub id: String,
    pub meta: Meta,
    /// Tempo van het project (BPM); lichten en vertragingen in tellen volgen dit tempo.
    pub bpm: f64,
    pub pages: Vec<Page>,
    /// Pagina waarmee het project start.
    pub start_page: usize,
    /// Knoppen die van pagina wisselen (interne noot → pagina).
    pub page_buttons: Vec<PageButton>,
    pub samples: Vec<Sample>,
    pub lights: Vec<LightClip>,
    pub bindings: Vec<Binding>,
    pub timelines: Vec<Timeline>,
    pub report: Report,
    /// Pads die in het origineel bestaan maar niets doen (uitgeschakeld, lege Simpler of leeg rack).
    /// Een druk erop is in het origineel ook stil; de diagnose telt dat niet als indelingsfout.
    #[serde(default)]
    pub empty_pads: Vec<PadRef>,
    /// Wat er na het optellen van alle klanken gebeurt (spoor-, groep- en masterversterking en
    /// Limiters, in die volgorde). Leeg = niets (oudere imports: versterking zit in de klanken).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub bus: Vec<BusStage>,
    /// Automatiseringslijnen waar `Action::Select` naar verwijst.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub automations: Vec<Automation>,
    /// Sporen met een eigen paginakeuze (zie `PageGroup`). Leeg = alle knoppen volgen `bindings`
    /// en één gedeelde pagina.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub page_groups: Vec<PageGroup>,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct PadRef {
    pub page: usize,
    pub note: u8,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Meta {
    pub title: String,
    pub author: String,
    /// Waar het project vandaan komt ("Ableton Live 11.3.43 · Kaskobi MIDI Manager v7.0").
    pub source: String,
    pub source_format: SourceFormat,
    /// Bestandsnaam van wat er geïmporteerd werd (zip/als/mid).
    pub source_file: String,
    /// Unix-tijd (seconden) van de import.
    pub imported_at: u64,
    /// Totale grootte van de gekopieerde bestanden (bytes).
    pub asset_bytes: u64,
    /// Met welke versie van de omzetting dit project gemaakt is (0 = vóór versie 2).
    #[serde(default)]
    pub converter: u32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum SourceFormat {
    #[default]
    AbletonLive,
    MidiFile,
    Apollo,
    UniPack,
}

impl SourceFormat {
    pub fn name(self) -> &'static str {
        match self {
            SourceFormat::AbletonLive => "Ableton Live Set",
            SourceFormat::MidiFile => "MIDI-bestand",
            SourceFormat::Apollo => "Apollo Studio-project",
            SourceFormat::UniPack => "UniPack (UniPad)",
        }
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Page {
    pub name: String,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct PageButton {
    pub note: u8,
    pub page: usize,
}

/// Eén klank: een stuk uit een audiobestand met de instellingen van de sampler.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Sample {
    /// Pad binnen de projectmap (`assets/…`).
    pub file: String,
    /// Begin en eind in frames van het bronbestand (op `source_rate`).
    pub start: u64,
    pub end: u64,
    pub source_rate: u32,
    /// Lineaire versterking (1.0 = 0 dB).
    pub gain: f32,
    /// -1 (links) .. 1 (rechts).
    pub pan: f32,
    /// Halve tonen omhoog/omlaag. Een verschuiving verandert ook de afspeelduur.
    pub transpose: f32,
    /// Hoeveel de aanslagsterkte het volume bepaalt (0 = niet, 1 = volledig).
    pub vel_to_vol: f32,
    pub fade_in_ms: f32,
    pub fade_out_ms: f32,
    /// Stopt bij loslaten ("gate") in plaats van uit te spelen ("trigger").
    pub gate: bool,
    /// Herhaalt tot hij gestopt wordt (UniPack `loop 0`; samen met `gate`).
    #[serde(default)]
    pub looped: bool,
    /// EQ Eight-devices in de keten van deze klank (vooraf toegepast bij het laden).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub eq: Vec<EqDevice>,
}

/// Een origineel lichtbestand (MIDI): noot = lampje, aanslag = paletkleur, noot-uit = uit.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct LightClip {
    pub name: String,
    pub ticks_per_beat: u16,
    pub events: Vec<LightEvent>,
    /// Stilte aan het begin overslaan (eerste gebeurtenis meteen).
    pub skip_silence: bool,
    /// Lichtlaag (Depths Selector): dit effect schrijft in een laag i.p.v. rechtstreeks.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub depth: Option<Depth>,
    /// Herhaal de clip zolang de startpad wordt vastgehouden.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repeat_ticks: Option<u32>,
    /// Een nieuwe clip stopt andere actieve lichtclips met hetzelfde groepsnummer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub choke_group: Option<u8>,
}

/// Een lichtlaag zoals Depths Selector/Mixer: per kanaal en noot zijn er zeven lagen (-3..=3);
/// het lampje toont de bovenste laag die aan staat. Uit in een hogere laag laat de lagere zien.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Depth {
    /// Depths-kanaal 1..=8.
    pub channel: u8,
    /// Laag -3..=3; 3 ligt bovenop.
    pub layer: i8,
}

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct LightEvent {
    pub tick: u32,
    pub note: u8,
    /// 0 = uit; anders het paletnummer.
    pub color: u8,
    /// Echte kleur (R, G, B in 0..=63, zoals Apollo). Gaat voor `color` als hij er is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rgb: Option<[u8; 3]>,
    /// Vast, knipperend of pulserend (Launchpad Programmer-modus: MIDI-kanaal 1, 2 of 3).
    #[serde(default, skip_serializing_if = "LightMode::is_static")]
    pub mode: LightMode,
}

/// Hoe een lampje een kleur toont. Zoals de Launchpad Mini MK3 in Programmer-modus:
/// - `Flash`: wisselt elke tel tussen de vorige (vaste of pulserende) kleur en deze kleur, elk
///   een halve tel;
/// - `Pulse`: deze kleur pulseert, twee tellen per golf.
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq, Hash)]
pub enum LightMode {
    #[default]
    Static,
    Flash,
    Pulse,
}

impl LightMode {
    pub fn is_static(&self) -> bool {
        *self == LightMode::Static
    }

    /// Uit het MIDI-kanaal (0-gebaseerd) van een lichtnoot; `None` voor een kanaal zonder
    /// bekende betekenis op de Launchpad.
    pub fn from_channel(channel: u8) -> Option<Self> {
        match channel {
            0 => Some(LightMode::Static),
            1 => Some(LightMode::Flash),
            2 => Some(LightMode::Pulse),
            _ => None,
        }
    }
}

impl LightClip {
    /// Tik van de eerste gebeurtenis (voor "stilte overslaan").
    pub fn first_tick(&self) -> u32 {
        self.events.first().map(|e| e.tick).unwrap_or(0)
    }
}

/// Wat er gebeurt als een knop op een pagina ingedrukt of losgelaten wordt.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Binding {
    pub page: usize,
    /// Interne noot (zie `layout`).
    pub note: u8,
    /// Choke-groep binnen de pagina (0 = geen).
    pub choke: u8,
    pub press: Vec<Action>,
    pub release: Vec<Action>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub enum Action {
    PlaySample {
        sample: usize,
    },
    StartLight {
        clip: usize,
    },
    /// Een lichteffect van deze knop stoppen en zijn lampjes uit (UniPack: eindeloos licht stopt
    /// bij loslaten).
    StopLight {
        clip: usize,
    },
    SetPage {
        page: usize,
        delay: Delay,
    },
    /// Per druk de volgende variant, rondgaand: de eerste druk speelt `variants[0]`, de tweede
    /// `variants[1]`, enzovoort (Kaskobi's Multi Effect en MultiMIDI). Varianten bevatten zelf
    /// geen `Cycle`. De teller begint opnieuw bij het (her)starten van de speler.
    Cycle {
        variants: Vec<Vec<Action>>,
    },
    /// Variant volgens een automatiseringslijn (`Project.automations`): bij een druk telt de
    /// waarde van die lijn op dat moment van het arrangement (afgerond); `values[i]` hoort bij
    /// `variants[i]`. Een waarde zonder variant speelt `variants[0]`. Zoals een ketenkiezer van
    /// een Instrument Rack die in Ableton geautomatiseerd is (Carol of the BASS, pagina 6).
    /// Varianten bevatten geen `Cycle` of `Select`.
    Select {
        automation: usize,
        values: Vec<i64>,
        variants: Vec<Vec<Action>>,
    },
}

impl Action {
    /// Deze actie en, bij `Cycle` of `Select`, alle acties in alle varianten.
    pub fn flat(&self) -> Vec<&Action> {
        match self {
            Action::Cycle { variants } | Action::Select { variants, .. } => variants.iter().flatten().collect(),
            a => vec![a],
        }
    }
}

/// Een automatiseringslijn uit het arrangement, als trappen: `initial` geldt tot het eerste punt,
/// daarna de waarde van het laatste punt op of vóór dat moment. Tellen zoals in de tijdlijnen.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Automation {
    pub name: String,
    pub initial: f64,
    /// (tel, waarde), oplopend in tijd.
    pub points: Vec<(f64, f64)>,
}

impl Automation {
    /// Waarde op tel `beat`. Bij twee punten op dezelfde tel (een sprong) telt de laatste.
    pub fn value_at(&self, beat: f64) -> f64 {
        let mut v = self.initial;
        for &(t, x) in &self.points {
            if t > beat {
                break;
            }
            v = x;
        }
        v
    }
}

impl Binding {
    /// Alle acties bij indrukken, varianten van `Cycle` inbegrepen.
    pub fn press_actions(&self) -> impl Iterator<Item = &Action> {
        self.press.iter().flat_map(Action::flat)
    }
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
pub enum Delay {
    None,
    Beats(f64),
    Ms(f64),
}

impl Delay {
    pub fn seconds(self, bpm: f64) -> f64 {
        match self {
            Delay::None => 0.0,
            Delay::Beats(b) => b * 60.0 / bpm.max(1.0),
            Delay::Ms(ms) => ms / 1000.0,
        }
    }
}

/// Een reeks knopdrukken in de tijd (voor Leren en Automatisch spelen).
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Timeline {
    pub name: String,
    pub kind: TimelineKind,
    pub origin: Origin,
    /// Pagina aan het begin (als de tijdlijn zelf niet met een paginaknop begint).
    pub start_page: usize,
    pub notes: Vec<TimelineNote>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub audio: Vec<TimelineAudio>,
    /// Paletkleur van de aanwijzingen zoals het project die instelt (bijv. Kaskobi "Set Notes").
    #[serde(default)]
    pub guide_color: Option<u8>,
    /// Paginawissels uit de arrangement-automatisering (de ketenkiezer), in tellen.
    #[serde(default)]
    pub page_changes: Vec<PageChange>,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
pub struct PageChange {
    pub beat: f64,
    pub page: usize,
}

/// Knoppen van een spoor met een eigen paginakeuze. In Ableton heeft elk spoor zijn eigen
/// ketenkiezer; in het arrangement volgt die zijn eigen automatisering, ook als die van de andere
/// sporen afwijkt. Bij vrij spelen wisselen paginaknoppen alle groepen tegelijk.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct PageGroup {
    /// Naam van het spoor (voor het rapport).
    pub name: String,
    pub bindings: Vec<Binding>,
    /// Pagina aan het begin van het arrangement.
    pub start_page: usize,
    /// Paginawissels in het arrangement, in tellen (zelfde tellen als de uitvoeringstijdlijn).
    pub page_changes: Vec<PageChange>,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub enum TimelineKind {
    /// Wat de speler moet drukken, inclusief paginaknoppen.
    Tutorial,
    /// Wat het project zelf afspeelt.
    Performance,
}

/// Waar een tijdlijn of lichtshow vandaan komt; altijd zichtbaar in de app.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub enum Origin {
    /// Precies zoals de maker het in het project zette.
    Original,
    /// Door PadPlay gemaakt.
    Generated,
}

impl Origin {
    pub fn label(self) -> &'static str {
        match self {
            Origin::Original => "Origineel",
            Origin::Generated => "Gegenereerd door PadPlay",
        }
    }
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
pub struct TimelineNote {
    /// In tellen vanaf het begin.
    pub beat: f64,
    pub len: f64,
    pub note: u8,
    pub velocity: u8,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
pub struct TimelineAudio {
    pub beat: f64,
    pub len: f64,
    pub sample: usize,
}

impl Timeline {
    pub fn length_beats(&self) -> f64 {
        self.notes.iter().map(|n| n.beat + n.len).chain(self.audio.iter().map(|a| a.beat + a.len)).fold(0.0, f64::max)
    }
}

// ---------------- compatibiliteit ----------------

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
pub enum Compat {
    #[default]
    FullySupported,
    Playable,
    PartiallySupported,
    MissingAssets,
    UnsupportedDevices,
    UnsupportedProject,
    InvalidProject,
}

impl Compat {
    pub fn label(self) -> &'static str {
        match self {
            Compat::FullySupported => "Volledig ondersteund",
            Compat::Playable => "Speelbaar",
            Compat::PartiallySupported => "Gedeeltelijk ondersteund",
            Compat::MissingAssets => "Bestanden ontbreken",
            Compat::UnsupportedDevices => "Niet-ondersteunde devices",
            Compat::UnsupportedProject => "Niet-ondersteund project",
            Compat::InvalidProject => "Ongeldig project",
        }
    }

    /// Kan de speler het project starten?
    pub fn can_play(self) -> bool {
        // Oudere imports gebruikten UnsupportedDevices zodra er één onbekend device was,
        // nadat al bevestigd was dat het project afspeelbare onderdelen bevatte.
        matches!(self, Compat::FullySupported | Compat::Playable | Compat::PartiallySupported | Compat::MissingAssets | Compat::UnsupportedDevices)
    }
}

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
pub enum Level {
    /// Werkt zoals in het origineel.
    #[default]
    Full,
    /// Werkt, met een benadering of zonder een onderdeel.
    Partial,
    /// Werkt niet.
    None,
    /// Zit niet in dit project.
    Absent,
}

impl Level {
    pub fn label(self) -> &'static str {
        match self {
            Level::Full => "Werkt",
            Level::Partial => "Deels",
            Level::None => "Werkt niet",
            Level::Absent => "Niet aanwezig",
        }
    }
}

/// Eén onderdeel van het project (audio, pagina's, lichten …) en hoe goed het werkt.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Area {
    pub name: String,
    pub level: Level,
    pub detail: String,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
pub enum Severity {
    Info,
    Warning,
    Error,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Issue {
    pub severity: Severity,
    pub text: String,
}

/// Hoe een device uit het bronproject behandeld wordt.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
pub enum Support {
    /// Eigen implementatie van het gedrag.
    Native,
    /// Benaderd; het resultaat kan afwijken.
    Approximated,
    /// Niet nodig om het project te spelen (routing, weergave, instellingen).
    NotNeeded,
    /// Herkend maar niet nagebootst.
    Unsupported,
    /// Onbekend device.
    Unknown,
}

impl Support {
    pub fn label(self) -> &'static str {
        match self {
            Support::Native => "Nagebootst",
            Support::Approximated => "Benaderd",
            Support::NotNeeded => "Niet nodig",
            Support::Unsupported => "Niet ondersteund",
            Support::Unknown => "Onbekend",
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct DeviceUse {
    pub name: String,
    pub support: Support,
    pub count: usize,
    pub note: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Report {
    pub status: Compat,
    pub areas: Vec<Area>,
    pub issues: Vec<Issue>,
    pub devices: Vec<DeviceUse>,
    /// Bestanden waarnaar het project verwijst maar die niet gevonden werden.
    pub missing_files: Vec<String>,
}

impl Report {
    pub fn issue(&mut self, severity: Severity, text: impl Into<String>) {
        let text = text.into();
        if !self.issues.iter().any(|i| i.text == text) {
            self.issues.push(Issue { severity, text });
        }
    }

    pub fn area(&mut self, name: &str, level: Level, detail: impl Into<String>) {
        self.areas.push(Area { name: name.into(), level, detail: detail.into() });
    }

    pub fn device(&mut self, name: &str, support: Support, note: &str) {
        if let Some(d) = self.devices.iter_mut().find(|d| d.name == name) {
            d.count += 1;
        } else {
            self.devices.push(DeviceUse { name: name.into(), support, count: 1, note: note.into() });
        }
    }

    pub fn area_level(&self, name: &str) -> Level {
        self.areas.iter().find(|a| a.name == name).map(|a| a.level).unwrap_or(Level::Absent)
    }

    /// De totaalstatus afleiden uit de onderdelen.
    pub fn finish(&mut self) {
        self.devices.sort_by(|a, b| a.support.cmp(&b.support).then(a.name.cmp(&b.name)));
        let audio = self.area_level(AREA_AUDIO);
        let lights = self.area_level(AREA_LIGHTS);
        let pads = self.area_level(AREA_PADS);
        let has_audio = matches!(audio, Level::Full | Level::Partial);
        let has_lights = matches!(lights, Level::Full | Level::Partial);
        let has_autoplay_audio = has_audio && self.area_level(AREA_AUTOPLAY) == Level::Full;
        self.status = if self.issues.iter().any(|i| i.severity == Severity::Error) && !has_audio {
            Compat::InvalidProject
        } else if !(has_audio || has_lights) || (matches!(pads, Level::None | Level::Absent) && !has_autoplay_audio) {
            Compat::UnsupportedProject
        } else if !self.missing_files.is_empty() {
            Compat::MissingAssets
        } else if self.devices.iter().any(|d| d.support == Support::Unknown) || self.areas.iter().any(|a| a.level == Level::None) {
            Compat::PartiallySupported
        } else if self.areas.iter().any(|a| a.level == Level::Partial) || self.devices.iter().any(|d| matches!(d.support, Support::Unsupported | Support::Approximated)) {
            Compat::Playable
        } else {
            Compat::FullySupported
        };
    }
}

pub const AREA_AUDIO: &str = "Audio";
pub const AREA_PADS: &str = "Padtoewijzing";
pub const AREA_PAGES: &str = "Pagina's";
pub const AREA_LIGHTS: &str = "RGB-lichteffecten";
pub const AREA_TUTORIAL: &str = "Tutorial";
pub const AREA_AUTOPLAY: &str = "Automatisch spelen";
pub const AREA_AUDIO_FX: &str = "Audio-effecten";
pub const AREA_AUTOMATION: &str = "Automatisering";

impl Project {
    /// Lichtclips waar geen knop meer naar verwijst weghalen (en de verwijzingen bijwerken).
    pub fn drop_unused_lights(&mut self) {
        fn visit(a: &mut Action, f: &mut impl FnMut(&mut usize)) {
            match a {
                Action::StartLight { clip } | Action::StopLight { clip } => f(clip),
                Action::Cycle { variants } | Action::Select { variants, .. } => variants.iter_mut().flatten().for_each(|a| visit(a, f)),
                _ => {}
            }
        }
        let mut used = vec![false; self.lights.len()];
        for b in self.bindings.iter_mut().chain(self.page_groups.iter_mut().flat_map(|g| g.bindings.iter_mut())) {
            for a in b.press.iter_mut().chain(b.release.iter_mut()) {
                visit(a, &mut |c| {
                    if let Some(u) = used.get_mut(*c) {
                        *u = true;
                    }
                });
            }
        }
        if used.iter().all(|u| *u) {
            return;
        }
        let mut new_index = vec![usize::MAX; self.lights.len()];
        let mut next = 0;
        for (i, u) in used.iter().enumerate() {
            if *u {
                new_index[i] = next;
                next += 1;
            }
        }
        let mut i = 0;
        self.lights.retain(|_| {
            i += 1;
            used[i - 1]
        });
        for b in self.bindings.iter_mut().chain(self.page_groups.iter_mut().flat_map(|g| g.bindings.iter_mut())) {
            for a in b.press.iter_mut().chain(b.release.iter_mut()) {
                visit(a, &mut |c| {
                    if let Some(&n) = new_index.get(*c) {
                        *c = n;
                    }
                });
            }
        }
    }

    /// Basiscontroles na het laden of importeren: verwijzingen moeten kloppen.
    pub fn validate(&self) -> Result<(), String> {
        if self.pages.is_empty() {
            return Err("project zonder pagina's".into());
        }
        if self.start_page >= self.pages.len() {
            return Err("startpagina bestaat niet".into());
        }
        if !(20.0..=400.0).contains(&self.bpm) {
            return Err(format!("ongeldig tempo {}", self.bpm));
        }
        if self.page_groups.len() > 32 {
            return Err("te veel paginagroepen".into());
        }
        for g in &self.page_groups {
            if g.start_page >= self.pages.len() || g.page_changes.iter().any(|c| c.page >= self.pages.len() || !c.beat.is_finite()) || g.page_changes.len() > 100_000 {
                return Err("paginagroep met een pagina die niet bestaat".into());
            }
        }
        for b in self.all_bindings() {
            if b.page >= self.pages.len() {
                return Err(format!("knop op pagina {} die niet bestaat", b.page + 1));
            }
            for a in b.press.iter().chain(&b.release) {
                if let Action::Cycle { variants } | Action::Select { variants, .. } = a {
                    if variants.is_empty() || variants.len() > 64 {
                        return Err("ongeldig aantal varianten".into());
                    }
                    if variants.iter().flatten().any(|v| matches!(v, Action::Cycle { .. } | Action::Select { .. })) {
                        return Err("geneste varianten".into());
                    }
                }
                if let Action::Select { automation, values, variants } = a {
                    if *automation >= self.automations.len() {
                        return Err("verwijzing naar een automatiseringslijn die niet bestaat".into());
                    }
                    if values.len() != variants.len() {
                        return Err("varianten en waarden passen niet bij elkaar".into());
                    }
                }
            }
            for a in b.press.iter().chain(&b.release).flat_map(Action::flat) {
                match *a {
                    Action::PlaySample { sample } if sample >= self.samples.len() => return Err("verwijzing naar een klank die niet bestaat".into()),
                    Action::StartLight { clip } | Action::StopLight { clip } if clip >= self.lights.len() => return Err("verwijzing naar een lichteffect dat niet bestaat".into()),
                    Action::SetPage { page, .. } if page >= self.pages.len() => return Err("verwijzing naar een pagina die niet bestaat".into()),
                    _ => {}
                }
            }
        }
        for a in &self.automations {
            if a.points.len() > 100_000 || !a.initial.is_finite() || a.points.iter().any(|(t, v)| !t.is_finite() || !v.is_finite()) {
                return Err("ongeldige automatiseringslijn".into());
            }
        }
        for clip in &self.lights {
            if let Some(period) = clip.repeat_ticks {
                let origin = if clip.skip_silence { clip.first_tick() } else { 0 };
                let span = clip.events.last().map_or(0, |event| event.tick.saturating_sub(origin));
                if clip.events.is_empty() || period < span || f64::from(period) / f64::from(clip.ticks_per_beat.max(1)) * 60.0 / self.bpm < 0.001 {
                    return Err("lichtlus met ongeldige lengte".into());
                }
            }
        }
        for s in &self.samples {
            if s.file.contains("..") || s.file.contains(':') || s.file.starts_with('/') || s.file.starts_with('\\') {
                return Err("ongeldig bestandspad in project".into());
            }
            if s.end <= s.start || s.source_rate == 0 {
                return Err("klank met ongeldige lengte".into());
            }
        }
        for t in &self.timelines {
            if t.audio.len() > 20_000
                || t.audio.iter().any(|a| {
                    !a.beat.is_finite() || !(0.0..=2_000_000.0).contains(&a.beat) || !a.len.is_finite() || !(0.0..=1_000_000.0).contains(&a.len) || a.len == 0.0 || a.sample >= self.samples.len()
                })
            {
                return Err("arrangement met ongeldige audioclip".into());
            }
        }
        for p in &self.page_buttons {
            if p.page >= self.pages.len() {
                return Err("paginaknop naar een pagina die niet bestaat".into());
            }
        }
        Ok(())
    }

    /// Alle knoppen: de gedeelde en die van de paginagroepen.
    pub fn all_bindings(&self) -> impl Iterator<Item = &Binding> {
        self.bindings.iter().chain(self.page_groups.iter().flat_map(|g| &g.bindings))
    }

    /// Doet (pagina, noot) iets, in de gedeelde knoppen of in een paginagroep?
    pub fn has_binding(&self, page: usize, note: u8) -> bool {
        self.all_bindings().any(|b| b.page == page && b.note == note)
    }

    /// De knop voor (pagina, noot) in groep `group` (0 = gedeeld, n = `page_groups[n - 1]`).
    pub fn group_binding(&self, group: usize, page: usize, note: u8) -> Option<&Binding> {
        let list = if group == 0 { &self.bindings } else { &self.page_groups.get(group - 1)?.bindings };
        list.iter().find(|b| b.page == page && b.note == note)
    }

    /// De gedeelde knop voor (pagina, noot), als die er is.
    #[cfg(test)]
    pub fn binding(&self, page: usize, note: u8) -> Option<&Binding> {
        self.bindings.iter().find(|b| b.page == page && b.note == note)
    }

    pub fn timeline(&self, kind: TimelineKind) -> Option<&Timeline> {
        self.timelines.iter().find(|t| t.kind == kind)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tiny() -> Project {
        Project {
            format_version: FORMAT_VERSION,
            id: "t".into(),
            bpm: 120.0,
            pages: vec![Page { name: "Page 1".into() }],
            samples: vec![Sample {
                file: "assets/a.wav".into(),
                start: 0,
                end: 10,
                source_rate: 44100,
                gain: 1.0,
                pan: 0.0,
                transpose: 0.0,
                vel_to_vol: 0.0,
                fade_in_ms: 0.0,
                fade_out_ms: 0.0,
                gate: false,
                looped: false,
                eq: Vec::new(),
            }],
            bindings: vec![Binding { page: 0, note: 36, choke: 0, press: vec![Action::PlaySample { sample: 0 }], release: vec![] }],
            ..Default::default()
        }
    }

    #[test]
    fn validation_catches_bad_references() {
        let mut p = tiny();
        assert!(p.validate().is_ok());
        p.bindings[0].press.push(Action::StartLight { clip: 3 });
        assert!(p.validate().is_err());
        // Varianten: verwijzingen worden ook daarbinnen gecontroleerd; nesten mag niet.
        let mut p = tiny();
        p.bindings[0].press = vec![Action::Cycle { variants: vec![vec![Action::PlaySample { sample: 0 }], vec![Action::PlaySample { sample: 7 }]] }];
        assert!(p.validate().is_err());
        p.bindings[0].press = vec![Action::Cycle { variants: vec![vec![Action::Cycle { variants: vec![] }]] }];
        assert!(p.validate().is_err());
        p.bindings[0].press = vec![Action::Cycle { variants: vec![] }];
        assert!(p.validate().is_err());
        p.bindings[0].press = vec![Action::Cycle { variants: vec![vec![Action::PlaySample { sample: 0 }], vec![]] }];
        assert!(p.validate().is_ok());
        let mut p = tiny();
        p.samples[0].file = "../../windows/x.wav".into();
        assert!(p.validate().is_err());
        let mut p = tiny();
        p.start_page = 4;
        assert!(p.validate().is_err());
    }

    #[test]
    fn delays_follow_tempo() {
        assert!((Delay::Beats(1.0).seconds(120.0) - 0.5).abs() < 1e-9);
        assert!((Delay::Ms(250.0).seconds(90.0) - 0.25).abs() < 1e-9);
    }

    #[test]
    fn status_reflects_areas() {
        let mut r = Report::default();
        r.area(AREA_AUDIO, Level::Full, "");
        r.area(AREA_PADS, Level::Full, "");
        r.finish();
        assert_eq!(r.status, Compat::FullySupported);
        r.area(AREA_LIGHTS, Level::Partial, "");
        r.finish();
        assert_eq!(r.status, Compat::Playable);
        r.device("Raar device", Support::Unknown, "");
        r.finish();
        assert_eq!(r.status, Compat::PartiallySupported);
        assert!(r.status.can_play());
        assert_eq!(r.devices[0].support, Support::Unknown);
        assert!(Compat::UnsupportedDevices.can_play());
        r.missing_files.push("x.wav".into());
        r.finish();
        assert_eq!(r.status, Compat::MissingAssets);
        let mut r = Report::default();
        r.area(AREA_AUDIO, Level::Absent, "");
        r.finish();
        assert_eq!(r.status, Compat::UnsupportedProject);
        // Alleen licht (Apollo): wel speelbaar.
        r.area(AREA_PADS, Level::Full, "");
        r.area(AREA_LIGHTS, Level::Full, "");
        r.finish();
        assert_eq!(r.status, Compat::FullySupported);
    }
}
