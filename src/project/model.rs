//! Het eigen, bronformaat-onafhankelijke projectmodel.
//!
//! Een importer (Ableton/Kaskobi, later Apollo of losse MIDI) zet een bronproject om naar dit
//! model; de speler kent alleen dit model. Alles is serialiseerbaar, zodat een geïmporteerd
//! project zonder het origineel opnieuw geopend kan worden.

pub use crate::audio::mastering::{Branch, BusStage, CompressorParams, DelayParams, EqBand, EqDevice, LimiterParams, ReverbParams, SaturatorParams, SoundFx};
use serde::{Deserialize, Serialize};

/// Versie van het opgeslagen formaat (`project.json`).
pub const FORMAT_VERSION: u32 = 1;

/// Versie van de omzetting. Omhoog bij elke verbetering in het omzetten; een project dat met een
/// oudere versie is omgezet, wordt bij opnieuw importeren opnieuw omgezet.
pub const CONVERTER_VERSION: u32 = 49;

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
    /// Knopacties die op iedere pagina gelden, naast de gewone padbinding.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub controls: Vec<ProjectControl>,
    /// Lichtsporen voor een andere Launchpad (projecten voor meerdere Launchpads). Worden niet
    /// vanzelf gespeeld; in de speler te kiezen in plaats van de hoofdlichten
    /// (`Project::with_light_set`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub light_sets: Vec<LightSet>,
}

/// Lichten van één spoor dat in Ableton naar een andere Launchpad stuurt.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct LightSet {
    /// Naam van het spoor.
    pub name: String,
    /// MIDI-uitgang in Ableton (bijv. "Launchpad Pro 3").
    pub port: String,
    pub bindings: Vec<Binding>,
    /// Eigen paginakeuze in het arrangement; `None` = de gedeelde pagina.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub own_pages: Option<(usize, Vec<PageChange>)>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectControl {
    /// Knop die de actie start (genegeerd als `event` gezet is).
    pub note: u8,
    pub stop_lights: bool,
    pub reset_cycles: bool,
    #[serde(default)]
    pub stop_transport: bool,
    /// Afspelen starten (Ableton `start_playing`): in PadPlay het arrangement (Automatisch) vanaf
    /// het begin, als er nog niets loopt.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub start_transport: bool,
    /// Afspelen omschakelen: stoppen als het loopt, anders starten (de `table` 1/0 in de patch).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub toggle_transport: bool,
    /// Naar deze pagina (0-gebaseerd) springen ("Reset To Page").
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reset_page: Option<usize>,
    /// Geen knop maar een gebeurtenis start de actie.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub event: Option<ControlEvent>,
}

/// Gebeurtenissen die een Project Control-actie kunnen starten.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ControlEvent {
    PlaybackStart,
    PlaybackStop,
    /// Zowel bij starten als bij stoppen.
    PlaybackStartStop,
    PageChange,
}

impl ControlEvent {
    pub fn name(self) -> &'static str {
        match self {
            ControlEvent::PlaybackStart => "bij afspeelstart",
            ControlEvent::PlaybackStop => "bij afspeelstop",
            ControlEvent::PlaybackStartStop => "bij afspeelstart en -stop",
            ControlEvent::PageChange => "bij paginawissel",
        }
    }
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
    /// Oorspronkelijk importpad voor opnieuw omzetten. Oudere imports hebben alleen de naam.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_path: Option<std::path::PathBuf>,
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
    /// Waar een project mee gemaakt is, kort.
    pub fn name(self) -> &'static str {
        match self {
            SourceFormat::AbletonLive => "Ableton",
            SourceFormat::MidiFile => "MIDI",
            SourceFormat::Apollo => "Apollo",
            SourceFormat::UniPack => "UniPack",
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
    /// Reverb-devices in de keten van deze klank (na de EQ vooraf toegepast, met staart).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub reverb: Vec<ReverbParams>,
    /// Overige bewerkingen na EQ en galm, in volgorde (Delay, Saturator, volumeverloop, effecten
    /// van groepen en sends naar returnsporen als parallelle takken); vooraf toegepast, met staart.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fx: Vec<SoundFx>,
    /// Arrangement-audioclip met Warp, wisselende warpmarkers, tempowissels, een cliplus of fades:
    /// bij het laden vooraf gerenderd uit het bronbestand (`start`..`end` is dan alleen het
    /// gebruikte bereik). `transpose` verschuift het resultaat daarna nog.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub render: Option<crate::audio::warp::ClipRender>,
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
    /// Bij herhalen terug naar deze tick in plaats van naar het begin: wat ervoor ligt speelt één
    /// keer (een golf die zich eerst opbouwt), daarna herhaalt `loop_from .. loop_from + repeat_ticks`.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub loop_from: u32,
    /// Uit-golf bij loslaten (Resonator v3.0.1): elk genoemd lampje loopt door tot het eind van
    /// zijn ronde na zijn vertraging en gaat dan uit; andere lampjes van de clip meteen.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub release_wave: Vec<ReleaseLed>,
    /// Tellen van een origineel lichtbestand: volgt in Automatisch en Leren de tempowissels van
    /// het arrangement. Uit = vaste tijden op het projecttempo (bijv. milliseconden uit een
    /// Max-device, die in Ableton ook niet met het tempo meegaan).
    #[serde(default, skip_serializing_if = "is_false")]
    pub follows_tempo: bool,
    /// Neemt bij de start zijn lampjes over van andere lichtclips van dezelfde pad (de uit-golf
    /// van een Resonator bij loslaten): die clips laten deze lampjes los en zetten ze niet meer.
    #[serde(default, skip_serializing_if = "is_false")]
    pub takes_over: bool,
}

fn is_zero(v: &u32) -> bool {
    *v == 0
}

fn is_false(v: &bool) -> bool {
    !*v
}

/// Eén lampje in een uit-golf. Tijden in ticks van de clip, gerekend vanaf de start van de clip.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct ReleaseLed {
    pub note: u8,
    /// Begin van de laatste kleurronde vóór de lus; rondes eindigen op `phase + k × repeat_ticks`.
    pub phase: u32,
    /// Hoe lang na het loslaten de uit-golf dit lampje bereikt.
    pub delay: u32,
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
    /// Het tempo zetten (Kaskobi's Tempo Changer): na `delay_ms` loopt het tempo in `ramp_ms`
    /// lineair in de tijd van het huidige tempo naar `bpm`, in stappen van 50 ms (zoals de patch
    /// het tempo van Live zet). Alleen bij vrij spelen; in Automatisch en Leren volgt het tempo
    /// de tempokaart van het arrangement.
    SetTempo {
        bpm: f64,
        #[serde(default)]
        ramp_ms: f64,
        #[serde(default)]
        delay_ms: f64,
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
    /// Tempowissels en -overgangen uit het arrangement (mastertempo-automatisering, bijv. van
    /// een Tempo Changer). Leeg = vast projecttempo.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tempo: Vec<super::tempo::TempoPoint>,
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
            Origin::Original => t!("Origineel", "Original"),
            Origin::Generated => t!("Gegenereerd door PadPlay", "Generated by PadPlay"),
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
    /// De tempokaart om tellen van deze tijdlijn in seconden om te rekenen.
    pub fn tempo_map(&self, bpm: f64) -> super::tempo::TempoMap {
        super::tempo::TempoMap::new(&self.tempo, bpm)
    }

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
    /// Voor het diagnoserapport op de opdrachtregel; de app zelf toont `shown::status`.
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
    /// Voor het diagnoserapport op de opdrachtregel; de app zelf toont `shown::level`.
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
    /// Voor het diagnoserapport op de opdrachtregel; de app zelf toont `shown::support`.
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
    /// Waar het device staat (spoor › rack › keten), alleen bij wat niet (volledig) werkt.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub places: Vec<String>,
}

/// Zoveel plekken per device bewaart het rapport.
const MAX_PLACES: usize = 12;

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
            self.devices.push(DeviceUse { name: name.into(), support, count: 1, note: note.into(), places: Vec::new() });
        }
    }

    /// Zoals [`Report::device`], met de plek in het project erbij.
    pub fn device_at(&mut self, name: &str, support: Support, note: &str, place: String) {
        self.device(name, support, note);
        if let Some(d) = self.devices.iter_mut().find(|d| d.name == name)
            && d.places.len() < MAX_PLACES
            && !place.is_empty()
            && !d.places.contains(&place)
        {
            d.places.push(place);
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
    /// Het project met de lichten van `light_sets[set]` in plaats van de hoofdlichten: de klanken,
    /// paginawissels en tijdlijnen blijven, alle lichtacties van de gewone knoppen vervallen en de
    /// knoppen van de lichtset komen erbij (met hun eigen paginakeuze als ze die hebben).
    /// `None` als de set niet bestaat.
    pub fn with_light_set(&self, set: usize) -> Option<Project> {
        let chosen = self.light_sets.get(set)?.clone();
        let mut p = self.clone();
        p.light_sets.clear();
        fn strip(actions: &mut Vec<Action>) {
            actions.retain_mut(|a| match a {
                Action::StartLight { .. } | Action::StopLight { .. } => false,
                Action::Cycle { variants } | Action::Select { variants, .. } => {
                    variants.iter_mut().for_each(strip);
                    variants.iter().any(|v| !v.is_empty())
                }
                _ => true,
            });
        }
        for b in p.bindings.iter_mut().chain(p.page_groups.iter_mut().flat_map(|g| g.bindings.iter_mut())) {
            strip(&mut b.press);
            strip(&mut b.release);
        }
        p.bindings.retain(|b| !b.press.is_empty() || !b.release.is_empty());
        for g in &mut p.page_groups {
            g.bindings.retain(|b| !b.press.is_empty() || !b.release.is_empty());
        }
        p.page_groups.retain(|g| !g.bindings.is_empty());
        match chosen.own_pages {
            Some((start_page, page_changes)) => p.page_groups.push(PageGroup { name: chosen.name, bindings: chosen.bindings, start_page, page_changes }),
            None => {
                for b in chosen.bindings {
                    match p.bindings.iter_mut().find(|x| x.page == b.page && x.note == b.note) {
                        Some(x) => {
                            x.press.extend(b.press);
                            x.release.extend(b.release);
                        }
                        None => p.bindings.push(b),
                    }
                }
            }
        }
        p.drop_unused_lights();
        Some(p)
    }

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
        for b in self.bindings.iter_mut().chain(self.page_groups.iter_mut().flat_map(|g| g.bindings.iter_mut())).chain(self.light_sets.iter_mut().flat_map(|s| s.bindings.iter_mut())) {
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
        for b in self.bindings.iter_mut().chain(self.page_groups.iter_mut().flat_map(|g| g.bindings.iter_mut())).chain(self.light_sets.iter_mut().flat_map(|s| s.bindings.iter_mut())) {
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
            return Err(t!("project zonder pagina's", "project without pages").into());
        }
        if self.start_page >= self.pages.len() {
            return Err(t!("startpagina bestaat niet", "the start page does not exist").into());
        }
        if !(20.0..=400.0).contains(&self.bpm) {
            return Err(tf!("ongeldig tempo {}", "invalid tempo {}", self.bpm));
        }
        if self.page_groups.len() > 32 {
            return Err(t!("te veel paginagroepen", "too many page groups").into());
        }
        for g in &self.page_groups {
            if g.start_page >= self.pages.len() || g.page_changes.iter().any(|c| c.page >= self.pages.len() || !c.beat.is_finite()) || g.page_changes.len() > 100_000 {
                return Err(t!("paginagroep met een pagina die niet bestaat", "page group with a page that does not exist").into());
            }
        }
        if self.light_sets.len() > 32 {
            return Err(t!("te veel lichtsets", "too many light sets").into());
        }
        for s in &self.light_sets {
            if let Some((start, changes)) = &s.own_pages
                && (*start >= self.pages.len() || changes.len() > 100_000 || changes.iter().any(|c| c.page >= self.pages.len() || !c.beat.is_finite()))
            {
                return Err(t!("lichtset met een pagina die niet bestaat", "light set with a page that does not exist").into());
            }
            if s.bindings.iter().flat_map(|b| b.press.iter().chain(&b.release)).flat_map(Action::flat).any(|a| !matches!(a, Action::StartLight { .. } | Action::StopLight { .. })) {
                return Err(t!("lichtset met iets anders dan licht", "light set with something other than lights").into());
            }
        }
        for b in self.all_bindings().chain(self.light_sets.iter().flat_map(|s| &s.bindings)) {
            if b.page >= self.pages.len() {
                return Err(tf!("knop op pagina {} die niet bestaat", "button on page {}, which does not exist", b.page + 1));
            }
            for a in b.press.iter().chain(&b.release) {
                if let Action::Cycle { variants } | Action::Select { variants, .. } = a {
                    if variants.is_empty() || variants.len() > 64 {
                        return Err(t!("ongeldig aantal varianten", "invalid number of variants").into());
                    }
                    if variants.iter().flatten().any(|v| matches!(v, Action::Cycle { .. } | Action::Select { .. })) {
                        return Err(t!("geneste varianten", "nested variants").into());
                    }
                }
                if let Action::Select { automation, values, variants } = a {
                    if *automation >= self.automations.len() {
                        return Err(t!("verwijzing naar een automatiseringslijn die niet bestaat", "reference to an automation line that does not exist").into());
                    }
                    if values.len() != variants.len() {
                        return Err(t!("varianten en waarden passen niet bij elkaar", "variants and values do not match").into());
                    }
                }
            }
            for a in b.press.iter().chain(&b.release).flat_map(Action::flat) {
                match *a {
                    Action::PlaySample { sample } if sample >= self.samples.len() => return Err(t!("verwijzing naar een klank die niet bestaat", "reference to a sound that does not exist").into()),
                    Action::StartLight { clip } | Action::StopLight { clip } if clip >= self.lights.len() => {
                        return Err(t!("verwijzing naar een lichteffect dat niet bestaat", "reference to a light effect that does not exist").into());
                    }
                    Action::SetPage { page, .. } if page >= self.pages.len() => return Err(t!("verwijzing naar een pagina die niet bestaat", "reference to a page that does not exist").into()),
                    _ => {}
                }
            }
        }
        for a in &self.automations {
            if a.points.len() > 100_000 || !a.initial.is_finite() || a.points.iter().any(|(t, v)| !t.is_finite() || !v.is_finite()) {
                return Err(t!("ongeldige automatiseringslijn", "invalid automation line").into());
            }
        }
        for clip in &self.lights {
            if let Some(period) = clip.repeat_ticks {
                let origin = if clip.skip_silence { clip.first_tick() } else { 0 };
                let span = clip.events.last().map_or(0, |event| event.tick.saturating_sub(origin));
                let lead = clip.loop_from.saturating_sub(origin);
                if clip.events.is_empty() || period.saturating_add(lead) < span || f64::from(period) / f64::from(clip.ticks_per_beat.max(1)) * 60.0 / self.bpm < 0.001 {
                    return Err(t!("lichtlus met ongeldige lengte", "light loop with an invalid length").into());
                }
                if clip.loop_from > 0 && (clip.skip_silence || clip.events.iter().all(|e| e.tick < clip.loop_from) || clip.events.windows(2).any(|w| w[1].tick < w[0].tick)) {
                    return Err(t!("lichtlus met ongeldig herhaalpunt", "light loop with an invalid repeat point").into());
                }
            } else if clip.loop_from > 0 || !clip.release_wave.is_empty() {
                return Err(t!("herhaalpunt of uit-golf zonder lus", "repeat point or off wave without a loop").into());
            }
            if clip.release_wave.len() > 128 {
                return Err(t!("te grote uit-golf", "off wave is too large").into());
            }
        }
        for s in &self.samples {
            if s.file.contains("..") || s.file.contains(':') || s.file.starts_with('/') || s.file.starts_with('\\') {
                return Err(t!("ongeldig bestandspad in project", "invalid file path in the project").into());
            }
            if s.end <= s.start || s.source_rate == 0 {
                return Err(t!("klank met ongeldige lengte", "sound with an invalid length").into());
            }
            if s.render.as_ref().is_some_and(|r| !r.is_valid()) {
                return Err(t!("arrangement-audioclip met ongeldige Warp-gegevens", "arrangement audio clip with invalid warp data").into());
            }
        }
        for t in &self.timelines {
            if t.audio.len() > 20_000
                || t.audio.iter().any(|a| {
                    !a.beat.is_finite() || !(0.0..=2_000_000.0).contains(&a.beat) || !a.len.is_finite() || !(0.0..=1_000_000.0).contains(&a.len) || a.len == 0.0 || a.sample >= self.samples.len()
                })
            {
                return Err(t!("arrangement met ongeldige audioclip", "arrangement with an invalid audio clip").into());
            }
        }
        for p in &self.page_buttons {
            if p.page >= self.pages.len() {
                return Err(t!("paginaknop naar een pagina die niet bestaat", "page button to a page that does not exist").into());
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

    /// Paginawissels uit de Set nakijken: per stuk tussen twee wissels de pagina waar de drukken
    /// van dat stuk een knop hebben. De tijden blijven zoals ze zijn; alleen een stuk waar een andere
    /// pagina minstens de helft minder drukken zonder knop geeft, krijgt die pagina (Bring Me Joy:
    /// tel 320–448 staat op "pagina 4", maar 26 van de 37 drukken bestaan daar niet en op pagina 3
    /// allemaal). Geeft de nieuwe wissels en het aantal aangepaste stukken, of `None`.
    pub fn correct_page_segments(&self, notes: &[TimelineNote], start: usize, changes: &[PageChange]) -> Option<(usize, Vec<PageChange>, usize)> {
        let pages = self.pages.len();
        if pages < 2 || start >= pages {
            return None;
        }
        let mut bounds: Vec<(f64, usize)> = vec![(f64::NEG_INFINITY, start)];
        bounds.extend(changes.iter().map(|c| (c.beat, c.page)));
        let mut fixed = 0usize;
        let mut pages_out: Vec<usize> = Vec::with_capacity(bounds.len());
        for (k, &(from, page)) in bounds.iter().enumerate() {
            let until = bounds.get(k + 1).map(|b| b.0).unwrap_or(f64::INFINITY);
            // Een druk die een spoor met een eigen paginaplanning op zijn pagina van dat moment
            // opvangt, heeft hoe dan ook een knop (zoals Automatisch het ook telt).
            let by_group = |n: &TimelineNote| {
                self.page_groups.iter().any(|g| {
                    let page = g.page_changes.iter().take_while(|c| c.beat <= n.beat + 1e-9).last().map(|c| c.page).unwrap_or(g.start_page);
                    g.bindings.iter().any(|b| b.note == n.note && b.page == page)
                })
            };
            let seg: Vec<u8> = notes.iter().filter(|n| n.beat >= from && n.beat < until && !self.page_buttons.iter().any(|b| b.note == n.note) && !by_group(n)).map(|n| n.note).collect();
            // Een druk zonder knop in de gedeelde knoppen. Een pad die in het origineel leeg is,
            // telt niet als fout: die is daar ook stil (Virtual Riot).
            let silent = |p: usize| seg.iter().filter(|&&n| self.group_binding(0, p, n).is_none() && !self.empty_pads.iter().any(|e| e.page == p && e.note == n)).count();
            let here = silent(page.min(pages - 1));
            let best = (0..pages).min_by_key(|&p| (silent(p), p != page, p)).unwrap_or(page);
            let better = silent(best);
            // Alleen bij een duidelijk verschil, en niet voor één losse druk.
            if best != page && here >= 2 && better * 2 <= here {
                pages_out.push(best);
                fixed += 1;
            } else {
                pages_out.push(page);
            }
        }
        if fixed == 0 {
            return None;
        }
        let new_start = pages_out[0];
        let mut out = Vec::new();
        let mut cur = new_start;
        for (k, &p) in pages_out.iter().enumerate().skip(1) {
            if p != cur {
                out.push(PageChange { beat: bounds[k].0, page: p });
                cur = p;
            }
        }
        Some((new_start, out, fixed))
    }

    /// Klinkt er iets als je (pagina, noot) indrukt?
    pub fn has_sound(&self, page: usize, note: u8) -> bool {
        self.all_bindings().any(|b| b.page == page && b.note == note && b.press_actions().any(|a| matches!(a, Action::PlaySample { .. })))
    }

    /// Paginawissels afleiden voor een opname die er zelf geen bevat (de paginaknoppen gingen
    /// buiten de opname om, bijvoorbeeld via een MIDI-mapping op de macro). De opname komt van
    /// het klankspoor, dus per druk een pagina waar die pad klinkt, met zo min mogelijk wissels.
    /// Alleen als dat stille drukken oplost; anders `None`. Begint op `start`.
    pub fn infer_page_changes(&self, notes: &[TimelineNote], start: usize) -> Option<(usize, Vec<PageChange>)> {
        const MISS: u32 = 10_000;
        const SWITCH: u32 = 10;
        // Wisselen tussen twee drukken op (bijna) dezelfde tel kan met de hand niet.
        const SWITCH_SAME_BEAT: u32 = 500;
        let pages = self.pages.len();
        if pages < 2 || start >= pages {
            return None;
        }
        let mut presses: Vec<(f64, u8)> = notes.iter().filter(|n| !self.page_buttons.iter().any(|b| b.note == n.note)).map(|n| (n.beat, n.note)).collect();
        presses.sort_by(|a, b| a.0.total_cmp(&b.0));
        if presses.is_empty() {
            return None;
        }
        let bound: Vec<Vec<bool>> = presses.iter().map(|&(_, n)| (0..pages).map(|p| self.has_sound(p, n)).collect()).collect();
        let misses_staying = bound.iter().filter(|b| !b[start]).count();
        if misses_staying == 0 {
            return None;
        }
        let miss = |i: usize, p: usize| if bound[i][p] { 0 } else { MISS };
        let mut cost: Vec<u32> = (0..pages).map(|p| miss(0, p) + if p == start { 0 } else { SWITCH }).collect();
        let mut from: Vec<Vec<usize>> = vec![(0..pages).collect()];
        for i in 1..presses.len() {
            let switch = if presses[i].0 - presses[i - 1].0 < 0.05 { SWITCH_SAME_BEAT } else { SWITCH };
            let mut next = vec![u32::MAX; pages];
            let mut back = vec![0usize; pages];
            for p in 0..pages {
                // Blijven gaat voor; daarna de laagste pagina.
                let (q, c) = (0..pages).map(|q| (q, cost[q].saturating_add(if q == p { 0 } else { switch }))).min_by_key(|&(q, c)| (c, q != p, q)).unwrap();
                next[p] = c.saturating_add(miss(i, p));
                back[p] = q;
            }
            cost = next;
            from.push(back);
        }
        let mut p = (0..pages).min_by_key(|&p| (cost[p], p)).unwrap();
        let mut path = vec![0usize; presses.len()];
        for i in (0..presses.len()).rev() {
            path[i] = p;
            p = from[i][p];
        }
        let misses = (0..presses.len()).filter(|&i| !bound[i][path[i]]).count();
        if misses >= misses_staying {
            return None;
        }
        let mut changes = Vec::new();
        let mut cur = start;
        for (i, &pg) in path.iter().enumerate() {
            if pg != cur {
                let beat = presses[i].0;
                let prev = if i > 0 { presses[i - 1].0 } else { beat - 1.0 };
                // Halverwege de vorige druk, maar hooguit een tel van tevoren.
                let at = ((prev + beat) / 2.0).max(beat - 1.0).max(0.0).min(beat);
                changes.push(PageChange { beat: at, page: pg });
                cur = pg;
            }
        }
        Some((start, changes))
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
                reverb: Vec::new(),
                fx: Vec::new(),
                render: None,
            }],
            bindings: vec![Binding { page: 0, note: 36, choke: 0, press: vec![Action::PlaySample { sample: 0 }], release: vec![] }],
            ..Default::default()
        }
    }

    /// Een lichtset (spoor voor een andere Launchpad) vervangt alleen de lichten: klanken blijven,
    /// hoofdlichten vervallen, ongebruikte clips worden opgeruimd.
    #[test]
    fn a_light_set_replaces_only_the_lights() {
        let mut p = tiny();
        p.lights = vec![LightClip::default(), LightClip::default(), LightClip::default()];
        p.bindings[0].press.push(Action::StartLight { clip: 0 });
        p.bindings.push(Binding {
            page: 0,
            note: 37,
            choke: 0,
            press: vec![Action::Cycle { variants: vec![vec![Action::StartLight { clip: 0 }], vec![Action::StartLight { clip: 1 }]] }],
            release: vec![],
        });
        let light = |note, clip| Binding { page: 0, note, choke: 0, press: vec![Action::StartLight { clip }], release: vec![] };
        p.light_sets = vec![LightSet { name: "Lights ML".into(), port: "Launchpad Pro 3".into(), bindings: vec![light(36, 2), light(40, 2)], own_pages: None }];
        assert!(p.validate().is_ok());
        let q = p.with_light_set(0).unwrap();
        assert!(q.light_sets.is_empty());
        assert_eq!(q.lights.len(), 1);
        assert_eq!(q.binding(0, 36).unwrap().press, [Action::PlaySample { sample: 0 }, Action::StartLight { clip: 0 }]);
        // Alleen licht: de knop valt weg.
        assert!(q.binding(0, 37).is_none());
        assert_eq!(q.binding(0, 40).unwrap().press, [Action::StartLight { clip: 0 }]);
        assert!(q.validate().is_ok());
        // Met een eigen paginakeuze wordt het een paginagroep.
        p.light_sets[0].own_pages = Some((0, vec![PageChange { beat: 4.0, page: 0 }]));
        let q = p.with_light_set(0).unwrap();
        assert_eq!(q.page_groups.len(), 1);
        assert!(p.with_light_set(1).is_none());
        // Een lichtset mag geen klank starten.
        p.light_sets[0].bindings[0].press.push(Action::PlaySample { sample: 0 });
        assert!(p.validate().is_err());
    }

    #[test]
    fn page_changes_are_inferred_only_when_presses_need_them() {
        let mut p = tiny();
        p.pages = vec![Page { name: "1".into() }, Page { name: "2".into() }, Page { name: "3".into() }];
        p.page_buttons = vec![PageButton { note: 100, page: 0 }, PageButton { note: 101, page: 1 }];
        let pad = |page: usize, note: u8| Binding { page, note, choke: 0, press: vec![Action::PlaySample { sample: 0 }], release: vec![] };
        // Noot 36 op pagina 1 en 3, 45 alleen op pagina 2, 51 alleen op pagina 3.
        p.bindings = vec![pad(0, 36), pad(1, 45), pad(2, 36), pad(2, 51)];
        let n = |beat: f64, note: u8| TimelineNote { beat, len: 0.25, note, velocity: 127 };
        // Alles op pagina 1: niets af te leiden.
        assert_eq!(p.infer_page_changes(&[n(0.0, 36), n(1.0, 36)], 0), None);
        let (start, changes) = p.infer_page_changes(&[n(0.0, 36), n(4.0, 45), n(5.0, 45), n(8.0, 36), n(9.0, 51)], 0).unwrap();
        assert_eq!(start, 0);
        // Naar 2 voor 45; daarna 36 en 51 samen op pagina 3 (één wissel in plaats van twee).
        assert_eq!(changes, vec![PageChange { beat: 3.0, page: 1 }, PageChange { beat: 7.0, page: 2 }]);
        // Een noot die nergens klinkt dwingt geen wissel af, ook niet naar een pad met alleen licht.
        p.bindings.push(Binding { page: 1, note: 77, choke: 0, press: vec![], release: vec![] });
        assert_eq!(p.infer_page_changes(&[n(0.0, 36), n(1.0, 77)], 0), None);
    }

    #[test]
    fn a_page_segment_that_leaves_presses_silent_follows_the_page_where_they_sound() {
        let mut p = tiny();
        p.pages = (0..4).map(|i| Page { name: format!("{}", i + 1) }).collect();
        let pad = |page: usize, note: u8| Binding { page, note, choke: 0, press: vec![Action::PlaySample { sample: 0 }], release: vec![] };
        p.bindings = vec![pad(0, 36), pad(3, 50), pad(3, 51), pad(2, 60), pad(2, 61), pad(3, 60)];
        let n = |beat: f64, note: u8| TimelineNote { beat, len: 0.25, note, velocity: 127 };
        let notes = [n(0.0, 36), n(10.0, 50), n(11.0, 51), n(20.0, 60), n(21.0, 61), n(22.0, 61), n(30.0, 50)];
        // Automatisering: 0 → 3 op tel 8, 3 → 3 (blijft) op 16, terug naar 3 op 28.
        let changes = [PageChange { beat: 8.0, page: 3 }, PageChange { beat: 16.0, page: 3 }, PageChange { beat: 28.0, page: 3 }];
        let (start, out, fixed) = p.correct_page_segments(&notes, 0, &changes).unwrap();
        assert_eq!((start, fixed), (0, 1));
        // Tel 16–28: 61 bestaat alleen op pagina 3 (index 2); de tijden blijven gelijk.
        assert_eq!(out, vec![PageChange { beat: 8.0, page: 3 }, PageChange { beat: 16.0, page: 2 }, PageChange { beat: 28.0, page: 3 }]);
        // Klopt alles al, dan verandert er niets.
        assert_eq!(p.correct_page_segments(&notes[..3], 0, &changes[..1]), None);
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
