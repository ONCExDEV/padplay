//! Het spel: vier speelwijzen bovenop dezelfde liedjes-indeling.
//!
//! * **Speel het liedje** – elke druk speelt het volgende stukje; de Launchpad wijst de volgende pad aan.
//! * **Ritme** – het liedje speelt door, raak de oplichtende pads op de maat.
//! * **Volg de stip** – zelfde volgorde als "speel het liedje", maar de aanwijzingen staan alleen
//!   op het scherm; de Launchpad toont de lichtshow.
//! * **Jam** – elke pad speelt zijn eigen stukje, met drumkit en een looper met vier sporen.
//!
//! Heeft het liedje een drumkit, dan staan de drums in een vaste zone (bv. 4×4 linksonder) en
//! speel je melodie en drums tegelijk; de drumklappen lichten op tijd op.
//!
//! Alle functies krijgen de tijd (`now`, seconden) mee, zodat alles zonder geluidskaart te testen is.

pub mod buttons;
pub mod drumrun;
pub mod loader;
pub mod looper;
pub mod record;
pub mod scores;

use crate::analysis::Analysis;
use crate::audio::AudioEngine;
#[cfg(test)]
use crate::audio::SongBuffer;
use crate::audio::engine::{self as eng, GROUP_DRUM, OfflineEvent, PlayOpts, SLOT_DRUMS, SLOT_KIT, SLOT_MELODY, SLOT_SONG, SLOT_USER};
use crate::device::{Frame, Pad, PadEvent, Rgb};
use crate::lights::edge::{self, EdgeCtx};
use crate::lights::{self, LightEngine};
use crate::lights::{LightFx, Shape};
#[cfg(test)]
use crate::song::Track;
use crate::song::kit::{Kit, KitSource, Shown};
use crate::song::{Difficulty, SongMap};
use crate::util::{self, Rng};
use serde::{Deserialize, Serialize};

pub use buttons::{ButtonAction, ButtonMap};
use loader::Real;
pub use loader::{LoadedSong, load_song};
pub use looper::{LoopOutput, LoopState, Looper, Quantize, Trigger};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Mode {
    Song,
    Rhythm,
    Follow,
    /// Jam (heette eerder "Vrij spelen").
    Free,
}

impl Mode {
    pub const ALL: [Mode; 4] = [Mode::Song, Mode::Rhythm, Mode::Follow, Mode::Free];

    pub fn name(self) -> &'static str {
        match self {
            Mode::Song => t!("Meespelen", "Play along"),
            Mode::Rhythm => t!("Ritme", "Rhythm"),
            Mode::Follow => t!("Volgen", "Follow"),
            Mode::Free => t!("Vrij spelen", "Free play"),
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            Mode::Song => t!(
                "Elke druk speelt het volgende stukje. De Launchpad laat zien welke pad de volgende is (witte knipperpad).",
                "Every press plays the next slice. The Launchpad shows which pad is next (the white blinking one)."
            ),
            Mode::Rhythm => t!(
                "Het liedje speelt door. Druk op de pads die oplichten, precies op de maat. Bouw een combo op!",
                "The song keeps playing. Press the pads that light up, right on the beat. Build a combo!"
            ),
            Mode::Follow => t!(
                "Zelfde volgorde als Meespelen, maar je volgt de stip op het scherm. De Launchpad geeft een lichtshow.",
                "Same order as Play along, but you follow the dot on screen while the Launchpad gives a light show."
            ),
            Mode::Free => t!(
                "Speel je cover zoals jij wilt, zonder stip of volgorde. Elke pad speelt bij elke druk zijn volgende stukje, met je eigen lichten en randlicht. Ook loops opnemen kan.",
                "Play your cover your way, with no dot or order. Every press plays the next slice of that pad, with your own lights and edge lights. You can record loops too."
            ),
        }
    }

    pub fn color(self) -> Rgb {
        match self {
            Mode::Song => Rgb::CYAN,
            Mode::Rhythm => Rgb::PINK,
            Mode::Follow => Rgb::YELLOW,
            Mode::Free => Rgb::PURPLE,
        }
    }
}

/// Wat de Launchpad laat zien als er niets geladen is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub enum IdleStyle {
    #[default]
    Wave,
    Plasma,
    Stars,
    Breathe,
    Off,
}

impl IdleStyle {
    pub const ALL: [IdleStyle; 5] = [IdleStyle::Wave, IdleStyle::Plasma, IdleStyle::Stars, IdleStyle::Breathe, IdleStyle::Off];

    pub fn name(self) -> &'static str {
        match self {
            IdleStyle::Wave => t!("Kleurengolf", "Colour wave"),
            IdleStyle::Plasma => "Plasma",
            IdleStyle::Stars => t!("Sterren", "Stars"),
            IdleStyle::Breathe => t!("Ademen", "Breathing"),
            IdleStyle::Off => t!("Uit", "Off"),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Judgement {
    Perfect,
    Great,
    Good,
    Miss,
}

impl Judgement {
    pub const ALL: [Judgement; 4] = [Judgement::Perfect, Judgement::Great, Judgement::Good, Judgement::Miss];

    pub fn name(self) -> &'static str {
        match self {
            Judgement::Perfect => "PERFECT",
            Judgement::Great => t!("GOED", "GREAT"),
            Judgement::Good => "OK",
            Judgement::Miss => t!("MIS", "MISS"),
        }
    }

    pub fn color(self) -> Rgb {
        match self {
            Judgement::Perfect => Rgb::new(80, 255, 230),
            Judgement::Great => Rgb::GREEN,
            Judgement::Good => Rgb::YELLOW,
            Judgement::Miss => Rgb::RED,
        }
    }

    pub fn points(self) -> u64 {
        match self {
            Judgement::Perfect => 300,
            Judgement::Great => 200,
            Judgement::Good => 100,
            Judgement::Miss => 0,
        }
    }

    /// Beoordeel een tijdsverschil (s). `scale` maakt de vensters ruimer.
    pub fn from_offset(diff: f64, scale: f64) -> Judgement {
        let d = diff.abs();
        if d <= 0.045 * scale {
            Judgement::Perfect
        } else if d <= 0.090 * scale {
            Judgement::Great
        } else if d <= 0.150 * scale {
            Judgement::Good
        } else {
            Judgement::Miss
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Stats {
    pub score: u64,
    pub combo: u32,
    pub max_combo: u32,
    pub counts: [u32; 4],
    pub wrong: u32,
    /// Gemiddelde afwijking (s), negatief = te vroeg.
    pub offset_sum: f64,
    pub offset_n: u32,
}

impl Stats {
    pub fn add(&mut self, j: Judgement, offset: Option<f64>) {
        self.counts[j as usize] += 1;
        if j == Judgement::Miss {
            self.combo = 0;
        } else {
            self.combo += 1;
            self.max_combo = self.max_combo.max(self.combo);
            let mult = 1.0 + (self.combo.min(100) as f64) / 50.0;
            self.score += (j.points() as f64 * mult) as u64;
        }
        if let Some(o) = offset
            && j != Judgement::Miss
        {
            self.offset_sum += o;
            self.offset_n += 1;
        }
    }

    pub fn total(&self) -> u32 {
        self.counts.iter().sum()
    }

    /// 0..1
    pub fn accuracy(&self) -> f32 {
        let t = self.total();
        if t == 0 {
            return 1.0;
        }
        let pts: u64 = Judgement::ALL.iter().map(|j| j.points() * self.counts[*j as usize] as u64).sum();
        pts as f32 / (300 * t as u64) as f32
    }

    pub fn grade(&self) -> &'static str {
        let a = self.accuracy();
        if self.total() == 0 {
            "-"
        } else if a >= 0.95 && self.counts[Judgement::Miss as usize] == 0 {
            "S"
        } else if a >= 0.85 {
            "A"
        } else if a >= 0.70 {
            "B"
        } else if a >= 0.50 {
            "C"
        } else {
            "D"
        }
    }

    pub fn mean_offset_ms(&self) -> Option<f64> {
        (self.offset_n > 0).then_some(self.offset_sum / self.offset_n as f64 * 1000.0)
    }
}

/// Een doel in de ritme-modus.
#[derive(Clone, Debug, PartialEq)]
pub struct Target {
    pub time: f64,
    pub pad: Pad,
    pub color: Rgb,
    pub judged: Option<Judgement>,
}

/// Wat de app moet doen na een knop op de Launchpad.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    PrevSong,
    NextSong,
}

#[derive(Clone, Copy, Debug)]
struct Flash {
    pad: Pad,
    color: Rgb,
    start: f64,
    duration: f64,
}

/// Bovenrij-knoppen in de standaardindeling (gebruikt in de tests).
#[cfg(test)]
pub const TOP_PLAY: u8 = 1;
#[cfg(test)]
pub const TOP_PREV: u8 = 2;
#[cfg(test)]
pub const TOP_NEXT: u8 = 3;
/// Knoppen 4..8 kiezen de modus.
#[cfg(test)]
pub const TOP_MODE_FIRST: u8 = 4;

/// Welke pads hun padkleur laten zien op de Launchpad.
#[derive(Clone, Copy, PartialEq, Eq)]
enum PadColors {
    /// Alle pads (de indeling).
    All,
    /// Lege Launchpad: pads met een eigen kleur of eigen padkleur-gedrag.
    Own,
    /// Alleen pads die na een druk oplichten.
    PressOnly,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct GameSettings {
    /// Extra correctie voor vertraging (ms), positief = later beoordelen.
    pub offset_ms: f64,
    /// Ruimere tijdvensters (1.0 = normaal).
    pub leniency: f64,
    /// Seconden aftellen voor de ritme-modus.
    pub lead_in: f64,
    /// Fout drukken in "Speel het liedje" laat de pad rood oplichten.
    pub show_wrong: bool,
    /// Volgende-volgende pad zwak tonen.
    pub show_next_next: bool,
    /// Pagina automatisch wisselen.
    pub auto_page: bool,
    /// Aanwijzingen ook op de Launchpad zelf (anders alleen op het scherm).
    pub pad_hints: bool,
    /// Hoe de volgende pad op de Launchpad wordt aangewezen.
    pub hint_style: HintStyle,
    pub guide_colors: GuideColors,
    /// Pad vasthouden = het liedje speelt vanzelf door tot je loslaat.
    pub hold_to_play: bool,
    /// Nog een keer op de pad van het vorige stukje = dat stukje opnieuw (snel herhalen), geen fout.
    pub retrigger: bool,
    /// Alle pads met een stukje zwak laten branden op de Launchpad. Uit = een lege Launchpad:
    /// alleen pads met een eigen kleur, je lichteffecten en de aanwijzing voor de volgende pad.
    pub device_layout: bool,
    /// Bovenrij, rechterkolom en logo op de Launchpad laten branden tijdens het spelen
    /// (knopkleuren, VU-meter, randlicht). Uit = de rand blijft donker; de knoppen werken wel.
    pub edge_lights: bool,
}

impl Default for GameSettings {
    fn default() -> Self {
        Self {
            offset_ms: 0.0,
            leniency: 1.0,
            lead_in: 2.0,
            show_wrong: true,
            show_next_next: true,
            auto_page: true,
            pad_hints: true,
            hint_style: HintStyle::Fade,
            guide_colors: GuideColors::default(),
            hold_to_play: true,
            retrigger: true,
            device_layout: false,
            edge_lights: false,
        }
    }
}

/// Kleuren van de aanloop en het drukmoment, gedeeld door Spelen en Projecten.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct GuideColors {
    pub approach: Option<Rgb>,
    pub hit: Option<Rgb>,
    pub hit_ms: u32,
}

impl Default for GuideColors {
    fn default() -> Self {
        Self { approach: None, hit: None, hit_ms: 100 }
    }
}

impl GuideColors {
    pub fn color(self, dt: f64, approach: f64, base: Rgb, ready: Rgb) -> Rgb {
        let start = self.approach.unwrap_or(base);
        let end = self.hit.unwrap_or(if self.approach.is_some() { start } else { ready });
        if dt <= 0.0 {
            return end;
        }
        let level = fade_level(dt, approach);
        if self.hit.is_none() {
            return start.scale(level);
        }
        let window = f64::from(self.hit_ms.clamp(30, 500)) / 1000.0;
        let blend = (1.0 - dt / window).clamp(0.0, 1.0) as f32;
        start.lerp(end, blend).scale(level)
    }
}

/// Aanwijzing op de Launchpad.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub enum HintStyle {
    /// Van donker naar licht: op het felste moment drukken.
    #[default]
    Fade,
    /// Wit knipperen, sneller naarmate het moment nadert.
    Blink,
}

impl HintStyle {
    pub const ALL: [HintStyle; 2] = [HintStyle::Fade, HintStyle::Blink];

    pub fn name(self) -> &'static str {
        match self {
            HintStyle::Fade => t!("Donker → licht", "Dark → bright"),
            HintStyle::Blink => t!("Knipperen", "Blinking"),
        }
    }
}

/// Helderheid van een aanwijzing die van donker naar licht gaat.
/// `dt` = seconden tot het moment, `approach` = hoe lang van tevoren hij begint.
pub fn fade_level(dt: f64, approach: f64) -> f32 {
    if dt <= 0.0 {
        return 1.0;
    }
    let p = (1.0 - dt / approach.max(0.1)).clamp(0.0, 1.0) as f32;
    0.06 + 0.94 * p * p
}

/// Hoe lang een drumklap van tevoren oplicht.
const KIT_APPROACH: f64 = 0.7;
/// Zo ver vooruit krijgt de geluidskaart een drumklap die PadPlay speelt, zodat hij precies op tijd is.
pub const KIT_AHEAD: f64 = 0.04;
/// Zo lang (s) loopt een stukje door na zijn eind, zodat een iets te late druk geen stilte geeft.
const SEAM_OVERHANG: f64 = 0.15;
/// Zo ver (s) mag een druk naast het naadpunt liggen om de muziek gewoon door te laten lopen.
const SEAM_JOIN: f64 = 0.15;

pub struct Game {
    pub mode: Mode,
    pub difficulty: Difficulty,
    pub song: Option<LoadedSong>,
    pub audio: Option<AudioEngine>,
    pub settings: GameSettings,
    pub lights: LightEngine,
    pub buttons: ButtonMap,
    pub looper: Looper,
    pub idle: IdleStyle,
    /// Podium: alles donker tot je drukt en elke pad speelt zijn eigen stukje (zie `set_stage`).
    stage: bool,
    /// Getoonde pagina.
    pub page: u8,
    /// Volgende stukje (speel-/volgmodus).
    pub cursor: usize,
    pub running: bool,
    pub paused: bool,
    pub finished: bool,
    pub autoplay: bool,
    /// Oefenen: gekozen deel (None = hele liedje).
    pub section: Option<usize>,
    /// Oefenen: het gekozen deel steeds herhalen.
    pub loop_section: bool,
    pub stats: Stats,
    /// Drumklappen: (geraakt, gemist).
    pub drum_stats: (u32, u32),
    pub targets: Vec<Target>,
    pub last_judgement: Option<(Judgement, f64)>,
    pub actions: Vec<Action>,
    pub held: [bool; 100],
    /// Laatst gespeelde stukje en wanneer (speel-/volgmodus + Jam).
    pub last_slice: Option<(usize, f64)>,
    /// (klok, songtijd) ankerpunt.
    anchor: Option<(f64, f64)>,
    /// Tot waar het gespeelde stukje loopt (speelmodus).
    played_until: f64,
    /// Songtijd als er nog niets gespeeld is (na "begin bij deel").
    start_time: f64,
    audio_started: bool,
    pause_pos: f64,
    flashes: Vec<Flash>,
    next_target: usize,
    kit_next: usize,
    kit_judged: Vec<bool>,
    last_now: f64,
    /// Sessie-opname voor WAV-export: (starttijd, gebeurtenissen).
    session: Option<(f64, Vec<OfflineEvent>)>,
    /// Pad die het laatste stukje speelde en sinds wanneer hij ingedrukt is (vasthouden = doorspelen).
    hold: Option<(Pad, f64)>,
    /// Laatst gespeelde akkoord: (stukje, klok-tijd, groepen die al gedrukt zijn). De andere pads
    /// van dat akkoord mogen nog even na de eerste komen: die geven hun licht, geen fout.
    chord: Option<(usize, f64, Vec<usize>)>,
    /// Akkoord dat nog niet compleet is: (stukje, klok-tijd van de eerste pad, gedrukte groepen).
    /// Het geluid komt pas als alle pads van het stukje gedrukt zijn.
    gather: Option<(usize, f64, Vec<usize>)>,
    /// Jam: vastgehouden pad speelt door in het liedje: (pad, volgend stukje, wanneer).
    jam_hold: Option<(Pad, usize, f64)>,
    /// Jam: welk stukje elke pad (groep) bij de volgende druk speelt. Een pad met meer stukjes
    /// speelt ze zo na elkaar, los van de andere pads (zoals een Launchpad-cover).
    jam_next: std::collections::HashMap<usize, usize>,
    /// Wanneer elke randknop het laatst ingedrukt is (voor het randlicht "Bij indrukken").
    pub edge_presses: [f64; edge::EDGE_COUNT],
    /// Wanneer elke pad van de 8×8 het laatst ingedrukt is (rij × 8 + kolom), voor randlicht dat
    /// op een druk start.
    pub pad_presses: [f64; 64],
    /// Laatste stukje dat de nu klinkende doorlopende stem nog dekt (zie `auto_run_end`).
    covered_to: Option<usize>,
}

/// Zo lang moet je een pad vasthouden voordat het liedje vanzelf doorspeelt (een gewone tik is korter).
pub const HOLD_DELAY: f64 = 0.3;

/// Zo lang na de eerste pad van een akkoord mogen de andere pads nog komen (samen gedrukt).
const CHORD_LATE: f64 = 0.35;

/// Zo lang mag de laatste pad van een akkoord na de eerste komen als het pas klinkt als ze
/// allemaal gedrukt zijn (`ChordPlay::All`).
const GATHER_LATE: f64 = 0.3;

/// Kan pad `g` het stukje `i` dat net speelde herhalen? Bij 'alle pads samen' telt elke pad ervan
/// mee, anders alleen de hoofdpad.
fn repeats(map: &crate::song::SongMap, i: usize, g: usize) -> bool {
    map.slices.get(i).is_some_and(|s| if map.chord_play == crate::song::map::ChordPlay::All { s.has_group(g) } else { s.group == g })
}

/// Wat een druk op een pad van een akkoord doet (zie `chord_wait`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ChordStep {
    /// Dit stukje is geen akkoord: gewoon spelen.
    Single,
    /// Nog niet alle pads gedrukt: alleen een tikje licht, nog geen geluid.
    Waiting,
    /// Alle pads zijn gedrukt: nu stukje `.0` spelen.
    Complete(usize),
}

impl Game {
    pub fn new(audio: Option<AudioEngine>) -> Self {
        Self {
            mode: Mode::Song,
            difficulty: Difficulty::Normal,
            song: None,
            audio,
            settings: GameSettings::default(),
            lights: LightEngine::new(),
            buttons: ButtonMap::default(),
            looper: Looper::new(120.0),
            idle: IdleStyle::default(),
            stage: false,
            page: 0,
            cursor: 0,
            running: false,
            paused: false,
            finished: false,
            autoplay: false,
            stats: Stats::default(),
            drum_stats: (0, 0),
            targets: Vec::new(),
            last_judgement: None,
            actions: Vec::new(),
            held: [false; 100],
            last_slice: None,
            anchor: None,
            played_until: 0.0,
            start_time: 0.0,
            audio_started: false,
            pause_pos: 0.0,
            flashes: Vec::new(),
            next_target: 0,
            kit_next: 0,
            kit_judged: Vec::new(),
            last_now: 0.0,
            section: None,
            loop_section: false,
            session: None,
            hold: None,
            chord: None,
            gather: None,
            jam_hold: None,
            jam_next: std::collections::HashMap::new(),
            edge_presses: [f64::NEG_INFINITY; edge::EDGE_COUNT],
            pad_presses: [f64::NEG_INFINITY; 64],
            covered_to: None,
        }
    }

    // ---------- liedje en modus ----------

    pub fn set_song(&mut self, song: LoadedSong) {
        if let Some(a) = &self.audio {
            a.stop_all();
            a.set_song(song.buffer.clone());
            upload_extra(a, &song);
        }
        self.session = None;
        // Zelf getekende lichten van deze cover bekendmaken bij de lichtengine.
        crate::lights::drawing::register_all(&song.map.drawings);
        let q = self.looper.quantize;
        self.looper = Looper::new(song.analysis.bpm);
        self.looper.quantize = q;
        self.song = Some(song);
        self.section = None;
        self.loop_section = false;
        self.reset();
    }

    /// Vasthouden laat het liedje niet doorspelen (de lichten blijven wel zolang de pad in is).
    pub fn let_go(&mut self) {
        self.hold = None;
    }

    /// Melodie/drums/samples opnieuw naar de geluidskaart sturen (na het maken van een kit).
    pub fn refresh_buffers(&self) {
        if let (Some(a), Some(s)) = (&self.audio, &self.song) {
            upload_extra(a, s);
        }
    }

    /// Nieuwe geluidsuitgang (bv. na wisselen in instellingen).
    pub fn set_audio(&mut self, audio: Option<AudioEngine>) {
        if let Some(a) = &self.audio {
            a.stop_all();
        }
        self.audio = audio;
        // Buffer moet opnieuw op de juiste samplefrequentie; dat doet de app via herladen.
        if let (Some(a), Some(s)) = (&self.audio, &self.song)
            && s.rate == a.sample_rate
        {
            a.set_song(s.buffer.clone());
            upload_extra(a, s);
        }
        self.reset();
    }

    pub fn audio_rate(&self) -> u32 {
        self.audio.as_ref().map(|a| a.sample_rate).unwrap_or(44100)
    }

    pub fn set_mode(&mut self, mode: Mode) {
        if self.mode != mode {
            if self.mode == Mode::Free {
                self.looper.clear_all();
                self.looper.metronome = false;
            }
            self.mode = mode;
            self.reset();
        }
    }

    /// Podium aan of uit. Op het Podium is de Launchpad donker tot je drukt: geen knopkleuren,
    /// aanwijzingen of indeling, alleen de lichten van de cover. Elke pad speelt altijd zijn eigen
    /// stukje; er zijn geen fouten en geen score.
    pub fn set_stage(&mut self, on: bool) {
        if self.stage == on {
            return;
        }
        self.stage = on;
        if on {
            self.set_mode(Mode::Song);
            self.section = None;
            self.loop_section = false;
        }
        // Drukken van ervoor laten niets branden ("tot de volgende pad").
        self.pad_presses = [f64::NEG_INFINITY; 64];
        self.edge_presses = [f64::NEG_INFINITY; edge::EDGE_COUNT];
        self.reset();
    }

    pub fn on_stage(&self) -> bool {
        self.stage
    }

    pub fn set_map(&mut self, map: SongMap) {
        if let Some(s) = &mut self.song {
            self.difficulty = map.difficulty;
            crate::lights::drawing::register_all(&map.drawings);
            s.map = map;
        }
        self.reset();
    }

    /// Alles terug naar het begin (niet gestart).
    pub fn reset(&mut self) {
        self.jam_next.clear();
        self.stop_sound();
        self.running = false;
        self.paused = false;
        self.finished = false;
        self.cursor = 0;
        self.stats = Stats::default();
        self.drum_stats = (0, 0);
        self.anchor = None;
        self.played_until = 0.0;
        self.start_time = 0.0;
        self.audio_started = false;
        self.pause_pos = 0.0;
        self.last_judgement = None;
        self.last_slice = None;
        self.hold = None;
        self.jam_hold = None;
        self.flashes.clear();
        self.lights.clear();
        self.next_target = 0;
        self.kit_next = 0;
        self.kit_judged = vec![false; self.kit().map(|k| k.hits.len()).unwrap_or(0)];
        // Speelt deze cover alleen een deel van het liedje, dan begint hij daar.
        if self.mode != Mode::Rhythm
            && let Some((first, (from, _))) = self.song.as_ref().filter(|s| s.map.part.is_some()).map(|s| (s.map.played().start, s.map.span(s.map.played().start)))
        {
            self.cursor = first;
            self.start_time = from;
            self.played_until = from;
            self.rewind_kit(from);
        }
        self.page = self.next_page().unwrap_or(0);
        self.targets = match (&self.song, self.mode) {
            (Some(s), Mode::Rhythm) => make_targets(&s.analysis, &s.map, self.difficulty, &s.key),
            _ => Vec::new(),
        };
    }

    fn kit(&self) -> Option<&Kit> {
        self.song.as_ref().and_then(|s| s.map.kit.as_ref())
    }

    pub fn start(&mut self, now: f64) {
        if self.song.is_none() {
            return;
        }
        self.reset();
        self.running = true;
        if self.mode == Mode::Rhythm {
            self.anchor = Some((now, -self.settings.lead_in.max(0.0)));
        }
    }

    /// Begin bij een bepaald deel van het liedje (om te oefenen).
    pub fn start_from(&mut self, section: usize, now: f64) {
        self.start(now);
        self.section = Some(section);
        let Some(s) = &self.song else { return };
        let t0 = s.analysis.sections.get(section).and_then(|sec| s.analysis.bars.get(sec.start_bar)).copied().unwrap_or(0.0);
        match self.mode {
            Mode::Song | Mode::Follow => {
                if let Some(i) = s.map.first_slice_of_section(section) {
                    self.cursor = i;
                    self.start_time = s.map.slices[i].start;
                    self.played_until = self.start_time;
                }
                self.page = self.next_page().unwrap_or(0);
            }
            Mode::Rhythm => {
                self.targets.retain(|t| t.time >= t0);
                self.anchor = Some((now, t0 - self.settings.lead_in.max(0.0)));
            }
            Mode::Free => {}
        }
        let st = if self.mode == Mode::Rhythm { t0 } else { self.start_time };
        if let Some(kit) = self.kit() {
            let k = kit.hits.iter().position(|h| h.time >= st - 0.01).unwrap_or(kit.hits.len());
            for j in self.kit_judged.iter_mut().take(k) {
                *j = true;
            }
            self.kit_next = k;
        }
    }

    /// Het deel dat herhaald wordt (alleen als herhalen aan staat).
    pub fn looping_section(&self) -> Option<usize> {
        self.section.filter(|_| self.loop_section && self.mode != Mode::Free)
    }

    /// Begin en eind (s) van een deel.
    pub fn section_span(&self, section: usize) -> Option<(f64, f64)> {
        let a = &self.song.as_ref()?.analysis;
        let sec = a.sections.get(section)?;
        Some((a.bars.get(sec.start_bar).copied().unwrap_or(0.0), a.bar_end(sec.end_bar.saturating_sub(1))))
    }

    /// Drumklappen vanaf `t` weer laten meetellen (na terugspringen).
    fn rewind_kit(&mut self, t: f64) {
        let Some(kit) = self.kit() else { return };
        let k = kit.hits.iter().position(|h| h.time >= t - 0.01).unwrap_or(kit.hits.len());
        for (j, judged) in self.kit_judged.iter_mut().enumerate() {
            *judged = j < k;
        }
        self.kit_next = k;
    }

    pub fn toggle_pause(&mut self, now: f64) {
        if !self.running {
            self.start(now);
            return;
        }
        if self.mode != Mode::Rhythm {
            // In de andere modi bepaal jij het tempo: pauze = stoppen.
            self.stop_sound();
            self.anchor = None;
            self.paused = !self.paused;
            return;
        }
        if self.paused {
            let pos = self.pause_pos;
            self.anchor = Some((now, pos));
            self.audio_started = false;
            self.paused = false;
        } else {
            self.pause_pos = self.song_time(now);
            self.stop_sound();
            self.paused = true;
        }
    }

    pub fn stop(&mut self) {
        self.reset();
    }

    // ---------- tijd ----------

    /// Positie in het liedje (s) zoals je die nu hoort.
    pub fn song_time(&self, now: f64) -> f64 {
        let Some(song) = &self.song else { return 0.0 };
        match self.mode {
            Mode::Rhythm => {
                if self.paused {
                    return self.pause_pos;
                }
                if !self.running {
                    return 0.0;
                }
                let offset = self.settings.offset_ms / 1000.0;
                if self.audio_started
                    && let Some(a) = &self.audio
                    && let Some(p) = a.position()
                {
                    return p - a.output_latency() - offset;
                }
                match self.anchor {
                    Some((w, s)) => (s + now - w - offset).min(song.analysis.duration),
                    None => 0.0,
                }
            }
            _ => match self.anchor {
                Some((w, s)) => (s + now - w).min(self.played_until),
                None => self.last_slice.map(|(i, _)| song.map.span(i).1.min(self.played_until)).unwrap_or(self.start_time),
            },
        }
    }

    /// Wanneer (klok) het volgende stukje verwacht wordt, als er al een ritme is.
    pub fn expected_time(&self, slice: usize) -> Option<f64> {
        let song = self.song.as_ref()?;
        let (w, s) = self.anchor?;
        song.map.slices.get(slice)?;
        Some(w + (song.map.span(slice).0 - s))
    }

    fn next_page(&self) -> Option<u8> {
        let s = self.song.as_ref()?;
        let sl = s.map.slices.get(self.cursor)?;
        let g = &s.map.groups[sl.group];
        g.placed().then_some(g.page)
    }

    /// Staat het stukje dat nu aan de beurt is nog op geen enkele pad? Dan speelt het vanzelf.
    fn cursor_unplaced(&self) -> bool {
        self.song.as_ref().and_then(|s| s.map.slices.get(self.cursor).map(|sl| !s.map.groups[sl.group].placed())).unwrap_or(false)
    }

    /// De komende stukjes: (stukje, groep, tijd tot verwacht moment in s).
    pub fn upcoming(&self, n: usize, now: f64) -> Vec<(usize, usize, Option<f64>)> {
        let Some(s) = &self.song else { return Vec::new() };
        (self.cursor..(self.cursor + n).min(s.map.slices.len())).map(|i| (i, s.map.slices[i].group, self.expected_time(i).map(|e| e - now))).collect()
    }

    /// Komende drumklappen: (kitpad, tijd tot het moment in s).
    pub fn upcoming_kit(&self, now: f64) -> Vec<(Pad, Rgb, f64)> {
        let Some(kit) = self.kit() else { return Vec::new() };
        if !kit.guide_hits || self.mode == Mode::Rhythm || self.mode == Mode::Free {
            return Vec::new();
        }
        let t = self.song_time(now);
        let mut out = Vec::new();
        for (i, h) in kit.hits.iter().enumerate().skip(self.kit_next) {
            let dt = h.time - t;
            if dt > KIT_APPROACH {
                break;
            }
            if self.kit_judged.get(i).copied().unwrap_or(true) {
                continue;
            }
            if let Some(p) = kit.pads.get(h.pad) {
                out.push((p.pad, p.color, dt));
            }
        }
        out
    }

    // ---------- invoer ----------

    pub fn handle(&mut self, ev: PadEvent, now: f64) {
        self.show_drums(now);
        let idx = ev.pad.index();
        if idx < 100 {
            self.held[idx] = ev.pressed;
        }
        self.lights.set_held(ev.pad, ev.pressed);
        if !ev.pressed {
            // Loslaten stopt het doorspelen.
            if self.hold.is_some_and(|(p, _)| p == ev.pad) {
                self.hold = None;
            }
            if self.jam_hold.is_some_and(|(p, ..)| p == ev.pad) {
                self.jam_hold = None;
            }
            return;
        }
        self.last_now = self.last_now.max(now);
        if let Some(s) = edge::slot(ev.pad) {
            self.edge_presses[s] = now;
        }
        if let Some((c, r)) = ev.pad.grid_pos() {
            self.pad_presses[r as usize * 8 + c as usize] = now;
        }
        let jam = self.mode == Mode::Free;
        if let Some(i) = ev.pad.top_index() {
            let a = self.buttons.top(jam)[i as usize];
            self.edge_button(a, now);
            return;
        }
        if let Some(i) = ev.pad.right_index() {
            let a = self.buttons.right(jam)[i as usize];
            self.edge_button(a, now);
            return;
        }
        let Some(song) = &self.song else { return };
        if !ev.pad.is_grid() {
            return;
        }
        let vel = ev.velocity as f32 / 127.0;
        if self.mode != Mode::Rhythm {
            if let Some(k) = song.map.kit_pad_at(ev.pad) {
                self.press_kit(k, now, vel);
                return;
            }
            if song.map.in_kit_zone(ev.pad) {
                return;
            }
        }
        match self.mode {
            _ if self.stage => self.press_stage(ev.pad, now, vel),
            Mode::Song | Mode::Follow => self.press_song(ev.pad, now, vel),
            Mode::Rhythm => self.press_rhythm(ev.pad, now, vel),
            Mode::Free => self.press_free(ev.pad, now, vel),
        }
    }

    /// Toetsenbord-"tik": drukt de juiste pad (speel/volg) of het dichtstbijzijnde doel (ritme).
    /// Zo is alles ook zonder Launchpad te spelen.
    pub fn tap(&mut self, now: f64) {
        let Some(song) = &self.song else { return };
        let pad = match self.mode {
            Mode::Song | Mode::Follow => {
                let Some(sl) = song.map.slices.get(self.cursor) else { return };
                let g = &song.map.groups[sl.group];
                if !g.placed() {
                    return;
                }
                self.page = g.page;
                // Een akkoord: alle pads ervan tegelijk.
                let pads: Vec<Pad> = sl.groups().map(|h| song.map.groups[h].pad).collect();
                for &p in &pads {
                    self.handle(PadEvent { pad: p, pressed: true, velocity: 110 }, now);
                }
                for p in pads {
                    self.handle(PadEvent { pad: p, pressed: false, velocity: 0 }, now);
                }
                return;
            }
            Mode::Rhythm => {
                if !self.running {
                    self.start(now);
                    return;
                }
                let t = self.song_time(now);
                match self.targets.iter().filter(|tg| tg.judged.is_none() && (tg.time - t).abs() < 0.3).min_by(|a, b| (a.time - t).abs().total_cmp(&(b.time - t).abs())) {
                    Some(tg) => tg.pad,
                    None => return,
                }
            }
            Mode::Free => return,
        };
        self.handle(PadEvent { pad, pressed: true, velocity: 110 }, now);
        self.handle(PadEvent { pad, pressed: false, velocity: 0 }, now);
    }

    /// Een randknop op de Launchpad. Op het Podium werken alleen pagina's, opnieuw, pauze en stop:
    /// een tik op een (donkere) modus- of liedjesknop mag je optreden niet verstoren.
    fn edge_button(&mut self, a: ButtonAction, now: f64) {
        use ButtonAction as A;
        if self.stage && !matches!(a, A::Page(_) | A::PagePrev | A::PageNext | A::Restart | A::PlayPause | A::Stop) {
            return;
        }
        self.button(a, now);
    }

    /// Voer de actie van een knop boven/rechts uit.
    pub fn button(&mut self, a: ButtonAction, now: f64) {
        let jam = self.mode == Mode::Free;
        let pages = self.song.as_ref().map(|s| s.map.pages).unwrap_or(1);
        match a {
            ButtonAction::None => {}
            ButtonAction::Restart => {
                if jam {
                    self.looper.clear_all();
                    self.stop_sound();
                } else {
                    self.start(now);
                }
            }
            ButtonAction::PlayPause => {
                if jam {
                    self.looper.toggle_all();
                } else {
                    self.toggle_pause(now);
                }
            }
            ButtonAction::Stop => {
                if jam {
                    self.looper.clear_all();
                }
                self.stop();
            }
            ButtonAction::PrevSong => self.actions.push(Action::PrevSong),
            ButtonAction::NextSong => self.actions.push(Action::NextSong),
            ButtonAction::Mode(m) => self.set_mode(m),
            ButtonAction::NextMode => {
                let i = Mode::ALL.iter().position(|m| *m == self.mode).unwrap_or(0);
                self.set_mode(Mode::ALL[(i + 1) % Mode::ALL.len()]);
            }
            ButtonAction::Page(p) => {
                if p < pages {
                    self.page = p;
                }
            }
            ButtonAction::PagePrev => self.page = self.page.saturating_sub(1),
            ButtonAction::PageNext => self.page = (self.page + 1).min(pages.saturating_sub(1)),
            ButtonAction::Loop(i) => {
                if jam {
                    self.looper.press(i as usize, now);
                }
            }
            ButtonAction::LoopsMute => self.looper.toggle_all(),
            ButtonAction::LoopsClear => self.looper.clear_all(),
            ButtonAction::Metronome => self.looper.toggle_metronome(now),
            ButtonAction::Quantize => self.looper.quantize = self.looper.quantize.next(),
            ButtonAction::Demo => {
                if !jam {
                    self.autoplay = !self.autoplay;
                    if self.autoplay && !self.running {
                        self.start(now);
                    }
                }
            }
        }
    }

    /// Bron voor de melodie-stukjes: zonder drums als de kit dat vraagt en de scheiding klaar is.
    pub fn melody_slot(&self) -> u8 {
        match &self.song {
            Some(s) if s.backing().is_some() => SLOT_MELODY,
            _ => SLOT_SONG,
        }
    }

    fn play_slice(&mut self, i: usize, now: f64, choke: bool) {
        self.play_slices(i, i, now, choke, false);
    }

    /// Stukjes `i..=last` als één doorlopende stem (zonder naden tussen de stukjes).
    ///
    /// `seamless` (het liedje na elkaar spelen): het stukje loopt iets langer door dan zijn eind
    /// ([`SEAM_OVERHANG`]), en een volgende druk die net te vroeg of te laat komt laat de muziek
    /// gewoon doorlopen ([`SEAM_JOIN`]). Zo hoor je geen hakjes als je net naast de maat drukt.
    fn play_slices(&mut self, i: usize, last: usize, now: f64, choke: bool, seamless: bool) {
        let slot = self.melody_slot();
        let Some(s) = &self.song else { return };
        let (start, mut end) = (s.map.span(i).0, s.map.span(last.max(i)).1);
        if seamless {
            end = (end + SEAM_OVERHANG).min(s.analysis.duration);
        }
        let o = self.audio.as_ref().map(|a| {
            let (st, en) = a.frames(start, end);
            let join = if seamless { (SEAM_JOIN * f64::from(a.sample_rate)) as u32 } else { 0 };
            PlayOpts { slot, join, ..PlayOpts::song(st, en, choke) }
        });
        if let Some(o) = o {
            self.emit(o);
        }
        self.covered_to = (last > i).then_some(last);
        self.last_slice = Some((i, now));
    }

    /// Studio: stukje `i` spelen zoals bij Spelen (naadloos aansluiten, iets doorlopen, stukjes op
    /// geen pad die erna komen spelen mee). Geeft (begin, eind) in het liedje en het laatste stukje
    /// dat meespeelt.
    pub fn play_like_playing(&mut self, i: usize, now: f64) -> Option<(f64, f64, usize)> {
        let s = self.song.as_ref()?;
        s.map.slices.get(i)?;
        let last = self.auto_run_end(i);
        let (start, end) = (s.map.span(i).0, (s.map.span(last).1 + SEAM_OVERHANG).min(s.analysis.duration));
        self.play_slices(i, last, now, true, true);
        Some((start, end, last))
    }

    /// Laatste stukje van de aaneengesloten reeks vanaf `i` waarvan de volgende stukjes vanzelf spelen
    /// (op geen pad, zoals het einde na de laatste noot van een eigen opname). Die klinken dan als
    /// één stem: los gestart begon elk stukje een beeldje te laat opnieuw en haperde het liedje.
    fn auto_run_end(&self, i: usize) -> usize {
        let Some(s) = &self.song else { return i };
        let slices = &s.map.slices;
        let looping = self.looping_section();
        let stop = s.map.played().end;
        let mut j = i;
        while let (Some(cur), Some(next)) = (slices.get(j), slices.get(j + 1)) {
            let seamless = (next.start - cur.end).abs() < 0.02;
            let same_loop = looping.is_none_or(|sec| next.section == sec);
            if s.map.groups[next.group].placed() || !seamless || !same_loop || j + 1 == stop {
                break;
            }
            j += 1;
        }
        j
    }

    /// Een stem laten klinken (en bewaren als er een sessie opgenomen wordt).
    fn emit(&mut self, o: PlayOpts) {
        if let Some(a) = &self.audio {
            a.play_opts(o);
        }
        if let Some((t0, ev)) = &mut self.session {
            ev.push(OfflineEvent::Play(self.last_now - *t0, o));
        }
    }

    /// Al het geluid stoppen (en dat bewaren in de sessie).
    fn stop_sound(&mut self) {
        self.covered_to = None;
        if let Some(a) = &self.audio {
            a.stop_all();
        }
        if let Some((t0, ev)) = &mut self.session {
            ev.push(OfflineEvent::StopAll(self.last_now - *t0));
        }
    }

    /// Begin met het opnemen van alles wat je speelt (voor een WAV).
    pub fn start_session(&mut self, now: f64) {
        self.last_now = self.last_now.max(now);
        self.session = Some((now, Vec::new()));
    }

    pub fn session_running(&self) -> Option<f64> {
        self.session.as_ref().map(|s| s.0)
    }

    /// Stop de sessie; geeft de gebeurtenissen terug (leeg = niets gespeeld).
    pub fn stop_session(&mut self, now: f64) -> Vec<OfflineEvent> {
        self.last_now = self.last_now.max(now);
        match self.session.take() {
            Some((t0, mut ev)) => {
                ev.push(OfflineEvent::StopAll(now - t0));
                if ev.iter().any(|e| matches!(e, OfflineEvent::Play(..))) { ev } else { Vec::new() }
            }
            None => Vec::new(),
        }
    }

    /// Bronnen voor offline mengen: (slot, buffer).
    pub fn session_buffers(&self) -> Vec<(u8, crate::audio::SongBuffer)> {
        let Some(s) = &self.song else { return Vec::new() };
        let mut v = vec![(SLOT_SONG, s.buffer.clone())];
        if let Some(st) = &s.stems {
            v.push((SLOT_MELODY, s.backing().unwrap_or(&st.melody).clone()));
            v.push((SLOT_DRUMS, st.drums.clone()));
            v.extend(st.pieces.kit.iter().enumerate().map(|(i, b)| (SLOT_KIT + i as u8, b.clone())));
        }
        for (i, b) in s.samples.iter().enumerate() {
            if let Some(b) = b
                && i + (SLOT_USER as usize) < eng::MAX_SLOTS
            {
                v.push((SLOT_USER + i as u8, b.clone()));
            }
        }
        v
    }

    /// De eigen klank van een kitpad, los van het liedje.
    pub fn play_kit_sound(&mut self, k: usize, vel: f32) {
        if let Some(o) = self.kit_sound(k, vel) {
            self.emit(o);
        }
    }

    /// Je slaat drumpad `k` op songtijd `t` (None = het liedje speelt niet): is daar een klap van die soort,
    /// dan klinkt precies die klap. `mine` = jij speelt de drums en PadPlay niet.
    pub fn play_kit_press(&mut self, k: usize, vel: f32, t: Option<f64>, mine: bool) {
        let real = t.and_then(|t| Some(self.song.as_ref()?.real_hit(k, t))).unwrap_or(Real::Own);
        let o = match real {
            Real::Piece(_) if mine && self.song.as_ref().is_some_and(|s| s.cut(k).is_some()) => self.kit_sound(k, vel),
            Real::Piece(i) if mine => self.piece_sound(k, i, vel).map(|o| PlayOpts { choke: Some(o.group), ..o }),
            Real::Piece(_) | Real::InSong => None,
            Real::Own if !mine && t.is_some_and(|t| self.kit_plays(k, t)) => None,
            Real::Own => self.kit_sound(k, vel),
        };
        if let Some(o) = o {
            self.emit(o);
        }
    }

    /// Speelt PadPlay rond songtijd `t` zelf al een slag op drumpad `k`, terwijl die drum helemaal uit het liedje is?
    fn kit_plays(&self, k: usize, t: f64) -> bool {
        let kit = self.song.as_ref().and_then(|s| s.map.kit.as_ref()).filter(|k| k.whole);
        kit.is_some_and(|kit| kit.hits.iter().any(|h| h.pad == k && (h.time - t).abs() < crate::song::kit::SNAP))
    }

    /// Een slag van de cover (op songtijd `time`) die over `wait` seconden klinkt, gelijk met het liedje.
    pub fn play_kit_hit_in(&mut self, k: usize, time: f64, vel: f32, wait: f64) {
        let Some((o, shift)) = self.kit_hit(k, time, vel) else { return };
        // Iets eerder klaarzetten; het laatste stukje wacht hij op het liedje zelf.
        let wait = wait + shift - eng::SYNC_EARLY;
        if let Some(a) = &self.audio {
            a.at(std::time::Instant::now() + std::time::Duration::from_secs_f64(wait.clamp(0.0, 1.0)), eng::OWNER_KIT, eng::Due::Play(o, None));
        }
        if let Some((t0, ev)) = &mut self.session {
            ev.push(OfflineEvent::Play((self.last_now + wait - *t0).max(0.0), o));
        }
    }

    /// Geluid van een slag van de cover, en hoeveel seconden na `time` het begint.
    fn kit_hit(&self, k: usize, time: f64, vel: f32) -> Option<(PlayOpts, f64)> {
        let s = self.song.as_ref()?;
        let rate = f64::from(s.rate);
        let cut = s.cut(k).map(|c| c.lead);
        let (o, shift) = match s.real_hit(k, time) {
            Real::Piece(_) | Real::Own if cut.is_some() => (self.kit_sound(k, vel)?, cut.unwrap_or(0.0)),
            Real::Piece(i) => {
                let o = self.piece_sound(k, i, vel)?;
                (o, o.start as f64 / rate - s.stems.as_ref()?.hits[i].time)
            }
            Real::InSong => return None,
            Real::Own => (self.kit_sound(k, vel)?, 0.0),
        };
        Some((PlayOpts { sync: Some(((time + shift).max(0.0) * rate).round() as usize), ..o }, shift))
    }

    /// Klap `i` van het liedje zelf, op pad `k`.
    fn piece_sound(&self, k: usize, i: usize, vel: f32) -> Option<PlayOpts> {
        let s = self.song.as_ref()?;
        let (kp, st) = (s.map.kit.as_ref()?.pads.get(k)?, s.stems.as_ref()?);
        let ((start, end), kind) = (st.pieces.cut(i), kp.kind.index() as u8);
        // Gewoon aangeslagen klinkt hij zo hard als in het liedje.
        let gain = kp.gain * (0.65 + 0.35 * vel / 0.9).min(1.0);
        Some(PlayOpts { gain, ..PlayOpts::one_shot(SLOT_KIT + kind, start, end, eng::GROUP_DRUM_KIND + kind) })
    }

    /// Waar het liedje nu is, als het klinkt; anders None.
    fn heard_time(&self, now: f64) -> Option<f64> {
        let (w, s) = self.anchor.filter(|_| !self.paused && self.mode != Mode::Free)?;
        let t = if self.mode == Mode::Rhythm { self.song_time(now) } else { s + now - w };
        let end = if self.mode == Mode::Rhythm { f64::INFINITY } else { self.played_until + SEAM_OVERHANG };
        (t >= 0.0 && t <= end).then_some(t)
    }

    fn kit_sound(&self, k: usize, vel: f32) -> Option<PlayOpts> {
        let s = self.song.as_ref()?;
        let kp = s.map.kit.as_ref()?.pads.get(k)?;
        let own = s.cut(k).filter(|_| k + (SLOT_USER as usize) < eng::MAX_SLOTS);
        let mut o = match &kp.source {
            KitSource::Stem { .. } if own.is_some() => PlayOpts::one_shot(SLOT_USER + k as u8, 0, usize::MAX, GROUP_DRUM),
            KitSource::Stem { start, end } => {
                let at = |t: f64| (t.max(0.0) * f64::from(s.rate)) as usize;
                let (st, en) = (at(*start), at(*end));
                // Het liefst van zijn eigen spoor: dan klinkt er niets anders doorheen.
                let slot = match &s.stems {
                    Some(t) if t.has_own(kp.kind, *start, *end) => SLOT_KIT + kp.kind.index() as u8,
                    Some(_) => SLOT_DRUMS,
                    None => SLOT_SONG,
                };
                PlayOpts::one_shot(slot, st, en, GROUP_DRUM)
            }
            KitSource::File { .. } | KitSource::Synth { .. } => {
                if s.samples.get(k).is_none_or(|b| b.is_none()) || k + SLOT_USER as usize >= eng::MAX_SLOTS {
                    return None;
                }
                PlayOpts::one_shot(SLOT_USER + k as u8, 0, usize::MAX, GROUP_DRUM)
            }
        };
        o.gain = match own {
            // Net zo hard als de klap van het liedje waar hij voor in de plaats komt.
            Some(c) => kp.gain * c.made.gain * (0.65 + 0.35 * vel / 0.9).min(1.0),
            None => kp.gain * (0.65 + 0.35 * vel),
        };
        if let Some(g) = kp.choke_group() {
            o.choke = Some(g);
            o.group = g;
        }
        Some(o)
    }

    /// Het liedje van `from` tot `to` zoals deze cover klinkt: met jouw drums als die erin zitten.
    pub fn cover_sound(&self, from: f64, to: f64) -> Option<Vec<f32>> {
        let s = self.song.as_ref()?;
        s.backing()?;
        let kit = s.map.kit.as_ref()?;
        let at = |t: f64| (t.max(0.0) * f64::from(s.rate)) as usize;
        let mut ev = vec![OfflineEvent::Play(0.0, PlayOpts { slot: SLOT_MELODY, ..PlayOpts::song(at(from), at(to), true) })];
        ev.extend(kit.hits.iter().filter(|h| h.time >= from && h.time < to).filter_map(|h| {
            let (o, shift) = self.kit_hit(h.pad, h.time, h.velocity())?;
            Some(OfflineEvent::Play((h.time + shift - from - eng::SYNC_EARLY).max(0.0), o))
        }));
        // Een slag zonder geluid op het eind: zo loopt het mengen tot daar door.
        ev.push(OfflineEvent::StopAll(to - from));
        let mut out = crate::audio::engine::render_offline(s.rate, &self.session_buffers(), &ev, 0.0);
        out.resize((((to - from) * f64::from(s.rate)).ceil() as usize) * 2, 0.0);
        Some(out)
    }

    /// Het licht van groep `g` bij stukje `i` (een druk kan een eigen licht hebben).
    fn effect_for_group(&mut self, g: usize, i: usize, now: f64, vel: f32) {
        let Some(s) = &self.song else { return };
        let grp = &s.map.groups[g];
        let (layers, order) = s.map.press_lights(i, g);
        if (self.lights.settings.press_effects || self.stage) && grp.page == self.page {
            self.lights.trigger_ordered(layers, grp.pad, now, 0.5 + 0.5 * vel, order);
        }
    }

    fn effect_for_kit(&mut self, k: usize, now: f64, vel: f32) {
        let Some(kp) = self.kit().and_then(|kit| kit.pads.get(k)).cloned() else { return };
        if self.lights.settings.press_effects || self.stage {
            self.lights.start_drum(&kp.lights, kp.pad, now, 0.5 + 0.5 * vel, kp.order);
        }
        self.flash(kp.pad, kp.color.lerp(Rgb::WHITE, 0.6), now, 0.15);
    }

    /// Heeft deze pad een eigen licht (effect, of een padkleur na een druk)?
    fn has_own_light(&self, pad: Pad) -> bool {
        let Some(s) = &self.song else { return false };
        if let Some(k) = s.map.kit_pad_at(pad) {
            return s.map.kit.as_ref().and_then(|kit| kit.pads.get(k)).is_some_and(|p| !p.lights.is_empty());
        }
        s.map.group_at(self.page, pad).is_some_and(|g| {
            let lit = match self.last_slice {
                Some((i, _)) => !s.map.press_lights(i, g).0.is_empty(),
                None => !s.map.groups[g].lights.is_empty(),
            };
            lit || s.map.groups[g].glow.show == crate::song::map::PadShow::Press
        })
    }

    fn flash(&mut self, pad: Pad, color: Rgb, now: f64, duration: f64) {
        // Podium: alleen het eigen licht van de pad, geen witte flits eroverheen.
        if self.stage && self.has_own_light(pad) {
            return;
        }
        self.flashes.retain(|f| f.pad != pad);
        self.flashes.push(Flash { pad, color, start: now, duration });
    }

    fn drum_starts(&self, now: f64) -> bool {
        // Loopt het laatste stukje nog (of net niet meer), dan hoort de klap daarbij.
        let busy = self.anchor.is_some_and(|(w, s)| now < w + (self.played_until - s) + 0.3);
        self.stage && !self.running && self.cursor_unplaced() && !busy
    }

    /// Podium: staat het begin van de cover op geen pad, dan begint het liedje bij je eerste drumklap.
    fn drum_starts_song(&mut self, now: f64) {
        if !self.drum_starts(now) {
            return;
        }
        let Some(from) = self.song.as_ref().map(|s| s.map.span(self.cursor).0) else { return };
        self.anchor = None;
        self.rewind_kit(from);
        self.running = true;
        self.advance_song(now, 0.8, false, None);
    }

    fn press_kit(&mut self, k: usize, now: f64, vel: f32) {
        // Begint het liedje met deze klap, dan hoort hij bij het begin.
        let t = if self.drum_starts(now) { self.song.as_ref().map(|s| s.map.span(self.cursor).0) } else { self.heard_time(now) };
        let auto = self.autoplay || self.kit().is_some_and(|kit| kit.auto_drums);
        self.play_kit_press(k, vel, t, !auto);
        self.effect_for_kit(k, now, vel);
        self.drum_starts_song(now);
        match self.mode {
            Mode::Free => self.looper.record(Trigger::Kit(k), vel, now),
            Mode::Song | Mode::Follow if self.running => {
                // Raak je een drumklap op tijd? Dan telt hij als geraakt.
                let t = self.song_time(now);
                let window = 0.15 * self.settings.leniency * 1.4;
                let Some(kit) = self.kit() else { return };
                let best = kit
                    .hits
                    .iter()
                    .enumerate()
                    .skip(self.kit_next.saturating_sub(8))
                    .filter(|(i, h)| h.pad == k && !self.kit_judged.get(*i).copied().unwrap_or(true) && (h.time - t).abs() <= window)
                    .min_by(|a, b| (a.1.time - t).abs().total_cmp(&(b.1.time - t).abs()))
                    .map(|(i, _)| i);
                if let Some(i) = best {
                    self.kit_judged[i] = true;
                    self.drum_stats.0 += 1;
                    let pad = self.kit().and_then(|kit| kit.pads.get(k)).map(|p| p.pad);
                    if let Some(pad) = pad {
                        self.flash(pad, Judgement::Perfect.color(), now, 0.2);
                    }
                }
            }
            _ => {}
        }
    }

    fn press_song(&mut self, pad: Pad, now: f64, vel: f32) {
        if self.finished {
            return;
        }
        if !self.running {
            let (cursor, st) = (self.cursor, self.start_time);
            self.start(now);
            // "Begin bij deel" blijft gelden als je zelf begint te spelen.
            self.cursor = cursor;
            self.start_time = st;
            self.played_until = st;
        }
        if self.paused {
            self.paused = false;
        }
        let Some(song) = &self.song else { return };
        let Some(slice) = song.map.slices.get(self.cursor) else { return };
        let target_group = slice.group;
        if !song.map.groups[target_group].placed() {
            // Dit stukje staat op geen pad: het speelt vanzelf, drukken telt niet als fout.
            return;
        }
        let pressed_group = song.map.group_at(self.page, pad);
        // Een pad van het akkoord dat net speelde (samen gedrukt, iets later dan de eerste):
        // alleen zijn licht, het stukje klinkt al.
        let hit = pressed_group.filter(|&g| slice.has_group(g));
        if let Some(pg) = pressed_group
            && self.press_mate(pg, now, vel)
        {
            self.hold = Some((pad, now));
            return;
        }
        let Some(song) = &self.song else { return };
        if hit.is_none() {
            // Nog een keer de pad van het vorige stukje: dat stukje opnieuw (snel herhalen), geen fout.
            let prev = self.cursor.checked_sub(1).filter(|p| song.map.played().contains(p));
            if self.settings.retrigger
                && let (Some(pg), Some(prev)) = (pressed_group, prev)
                && repeats(&song.map, prev, pg)
            {
                self.repeat(prev, pg, now, vel);
                self.hold = Some((pad, now));
                return;
            }
            self.stats.wrong += 1;
            self.stats.combo = 0;
            if self.settings.show_wrong {
                self.flash(pad, Rgb::RED, now, 0.25);
            }
            return;
        }
        let who = match hit.map(|g| self.chord_wait(g, self.cursor, now)) {
            Some(ChordStep::Waiting) => return,
            // Alle pads van het akkoord gedrukt: ze lichten allemaal op.
            Some(ChordStep::Complete(_)) => None,
            _ => hit,
        };
        self.advance_song(now, vel, true, who);
        self.hold = Some((pad, now));
    }

    /// Groep `g` speelt stukje `i`. Is dat een akkoord en wil de cover dat het pas klinkt als alle
    /// pads gedrukt zijn, dan wacht het tot ze allemaal binnen `GATHER_LATE` gedrukt zijn. Een pad
    /// van een akkoord dat al aan het verzamelen is, telt mee voor dat akkoord (ook als `i` een ander stukje is).
    fn chord_wait(&mut self, g: usize, i: usize, now: f64) -> ChordStep {
        let Some(song) = &self.song else { return ChordStep::Single };
        if song.map.chord_play == crate::song::map::ChordPlay::First {
            return ChordStep::Single;
        }
        let slices = &song.map.slices;
        let open = self.gather.take().filter(|(gi, at, done)| now - at < GATHER_LATE && !done.contains(&g) && slices.get(*gi).is_some_and(|s| s.has_group(g)));
        let (target, mut done, at) = match open {
            Some((gi, at, done)) => (gi, done, at),
            None => (i, Vec::new(), now),
        };
        let Some(slice) = slices.get(target) else { return ChordStep::Single };
        if slice.with.is_empty() {
            return ChordStep::Single;
        }
        done.push(g);
        if slice.groups().all(|h| done.contains(&h)) {
            return ChordStep::Complete(target);
        }
        let grp = &song.map.groups[g];
        let (pad, color, on_page) = (grp.pad, grp.color, grp.page == self.page);
        self.gather = Some((target, at, done));
        if on_page {
            self.flash(pad, color.scale(0.6), now, 0.25);
        }
        ChordStep::Waiting
    }

    /// Hoort groep `pg` bij het akkoord dat net klonk? Dan alleen zijn licht (en `true`).
    fn press_mate(&mut self, pg: usize, now: f64, vel: f32) -> bool {
        let Some(song) = &self.song else { return false };
        let Some((ci, at, done)) = &mut self.chord else { return false };
        if now - *at >= CHORD_LATE || done.contains(&pg) || !song.map.slices.get(*ci).is_some_and(|sl| sl.has_group(pg)) {
            return false;
        }
        done.push(pg);
        let i = *ci;
        let (gpad, color) = (song.map.groups[pg].pad, song.map.groups[pg].color);
        self.effect_for_group(pg, i, now, vel);
        self.flash(gpad, color.lerp(Rgb::WHITE, 0.5), now, 0.18);
        true
    }

    /// Podium: een pad speelt altijd een eigen stukje. Dat is het stukje dat nu aan de beurt is als
    /// het op deze pad staat, anders het stukje van deze pad dat er het dichtst bij ligt. Daarna
    /// gaat het liedje vanaf daar verder (stukjes zonder pad en pagina's volgen vanzelf).
    fn press_stage(&mut self, pad: Pad, now: f64, vel: f32) {
        let Some(song) = &self.song else { return };
        let Some(g) = song.map.group_at(self.page, pad) else { return };
        let slices = &song.map.slices;
        let cur = self.cursor;
        let range = song.map.played();
        let here = slices.get(cur).is_some_and(|s| s.has_group(g));
        let prev = cur.checked_sub(1).filter(|&p| range.contains(&p) && repeats(&song.map, p, g));
        // Gelijke afstand: liever vooruit dan terug.
        let near = slices.iter().enumerate().take(range.end).skip(range.start).filter(|(_, s)| s.has_group(g)).map(|(i, _)| i).min_by_key(|&i| (i.abs_diff(cur), i < cur));
        self.paused = false;
        if self.press_mate(g, now, vel) {
            return;
        }
        if !here && let Some(p) = prev {
            self.running = true;
            self.repeat(p, g, now, vel);
            return;
        }
        let Some(i) = near else { return };
        let (i, who) = match self.chord_wait(g, i, now) {
            ChordStep::Waiting => return,
            ChordStep::Complete(t) => (t, None),
            ChordStep::Single => (i, Some(g)),
        };
        // Vooraan begonnen of teruggesprongen: de drums beginnen daar ook weer.
        if (!self.running || i < cur)
            && let Some(from) = self.song.as_ref().map(|s| s.map.span(i).0)
        {
            self.rewind_kit(from);
        }
        self.running = true;
        self.cursor = i;
        self.advance_song(now, vel, false, who);
    }

    /// Pad `g` herhaalt stukje `i`. Klinkt dat stukje alleen als alle pads samen gedrukt worden, dan
    /// geldt dat ook bij het herhalen.
    fn repeat(&mut self, i: usize, g: usize, now: f64, vel: f32) {
        match self.chord_wait(g, i, now) {
            ChordStep::Waiting => {}
            ChordStep::Single => self.retrigger(i, now, vel),
            ChordStep::Complete(t) => {
                self.retrigger(t, now, vel);
                if let Some(main) = self.song.as_ref().map(|s| s.map.slices[t].group) {
                    self.light_chord(t, main, now, vel);
                }
            }
        }
    }

    /// Stukje `i` nog een keer spelen vanaf het begin (stotteren / snel herhalen).
    /// Het volgende stukje wordt dan verwacht als dit stukje opnieuw klaar is.
    fn retrigger(&mut self, i: usize, now: f64, vel: f32) {
        let Some(song) = &self.song else { return };
        let Some(slice) = song.map.slices.get(i).cloned() else { return };
        let g = slice.group;
        let (pad, color) = (song.map.groups[g].pad, song.map.groups[g].color);
        let (from, to) = song.map.span(i);
        self.play_slice(i, now, true);
        self.anchor = Some((now, from));
        self.played_until = to;
        self.rewind_kit(from);
        self.effect_for_group(g, i, now, vel);
        self.flash(pad, color.lerp(Rgb::WHITE, 0.5), now, 0.12);
    }

    /// Wordt de pad van het laatste stukje lang genoeg vastgehouden om vanzelf door te spelen?
    pub fn holding(&self, now: f64) -> bool {
        self.settings.hold_to_play && !self.stage && self.hold.is_some_and(|(p, t)| self.held.get(p.index()).copied().unwrap_or(false) && now - t >= HOLD_DELAY)
    }

    /// Speel het volgende stukje (goed gedrukt of automatisch). `judge` = timing beoordelen.
    /// `who` = de groep die gedrukt is (bij een akkoord één van de pads); None = vanzelf, dan
    /// lichten alle pads van het stukje op.
    fn advance_song(&mut self, now: f64, vel: f32, judge: bool, who: Option<usize>) {
        let Some(song) = &self.song else { return };
        let i = self.cursor;
        let Some(mut slice) = song.map.slices.get(i).cloned() else { return };
        (slice.start, slice.end) = song.map.span(i);
        let placed = song.map.groups[slice.group].placed();
        let scale = 1.4 * self.settings.leniency;
        // Beoordeel de timing als er al een ritme loopt (niet voor stukjes die vanzelf spelen).
        if judge
            && placed
            && let Some(exp) = self.expected_time(i)
        {
            let diff = now - exp;
            let gap = slice.duration().max(0.4);
            if diff > gap + 0.6 {
                // Lange pauze: opnieuw beginnen met de maat, niet straffen.
            } else {
                let j = Judgement::from_offset(diff, scale);
                self.stats.add(j, Some(diff));
                self.last_judgement = Some((j, now));
            }
        }
        let lit: Vec<usize> = match who {
            Some(g) => vec![g],
            None => slice.groups().collect(),
        };
        let std::ops::Range { start: first_played, end: total } = song.map.played();
        // Een stukje dat vanzelf speelt en al in de doorlopende stem van een eerder stukje zit,
        // niet opnieuw starten; de klok volgt wel het geplande moment.
        let covered = !placed && self.covered_to.is_some_and(|c| c >= i);
        if covered {
            let exp = self.expected_time(i).unwrap_or(now);
            self.anchor = Some((exp, slice.start));
        } else {
            let last = self.auto_run_end(i);
            self.play_slices(i, last, now, true, true);
            self.anchor = Some((now, slice.start));
        }
        self.played_until = slice.end;
        if placed {
            for &g in &lit {
                let Some(grp) = self.song.as_ref().map(|s| &s.map.groups[g]) else { break };
                let (pad, color) = (grp.pad, grp.color);
                self.effect_for_group(g, i, now, vel);
                self.flash(pad, color.lerp(Rgb::WHITE, 0.5), now, 0.18);
            }
        }
        self.chord = (!slice.with.is_empty()).then_some((i, now, lit));
        self.cursor += 1;
        // Oefenen: aan het eind van het gekozen deel terug naar het begin ervan, op de maat.
        if let Some(sec) = self.looping_section()
            && slice.section == sec
            && self.song.as_ref().is_some_and(|s| s.map.slices.get(self.cursor).is_none_or(|n| n.section != sec))
            && let Some(first) = self.song.as_ref().and_then(|s| s.map.first_slice_of_section(sec))
        {
            let first_start = self.song.as_ref().map(|s| s.map.slices[first].start).unwrap_or(0.0);
            self.cursor = first;
            // Het eerste stukje wordt verwacht als het huidige klaar is.
            self.anchor = Some((now + slice.duration(), first_start));
            self.rewind_kit(first_start);
            if self.settings.auto_page
                && let Some(p) = self.next_page()
            {
                self.page = p;
            }
            return;
        }
        if self.cursor >= total && self.stage {
            // Podium: geen eindscherm; het liedje staat klaar om weer vooraan te beginnen.
            self.cursor = first_played;
            self.running = false;
            self.page = self.next_page().unwrap_or(0);
        } else if self.cursor >= total {
            self.finished = true;
            self.running = false;
        } else if self.settings.auto_page
            && let Some(p) = self.next_page()
        {
            self.page = p;
        }
    }

    fn press_free(&mut self, pad: Pad, now: f64, vel: f32) {
        let Some(song) = &self.song else { return };
        let Some(g) = song.map.group_at(self.page, pad) else { return };
        // Het volgende stukje van deze pad (na het laatste weer het eerste).
        let mine: Vec<usize> = song.map.slices.iter().enumerate().filter(|(i, sl)| song.map.played().contains(i) && sl.has_group(g)).map(|(i, _)| i).collect();
        if mine.is_empty() {
            return;
        }
        let k = self.jam_next.get(&g).copied().unwrap_or(0) % mine.len();
        let i = match self.chord_wait(g, mine[k], now) {
            ChordStep::Waiting => return,
            ChordStep::Single => {
                self.jam_next.insert(g, (k + 1) % mine.len());
                mine[k]
            }
            ChordStep::Complete(t) => {
                // Elke pad van het akkoord gaat bij zijn volgende druk verder na dit stukje.
                let Some(song) = &self.song else { return };
                let sl = &song.map.slices;
                let all: Vec<usize> = sl[t].groups().collect();
                for &h in &all {
                    let theirs: Vec<usize> = sl.iter().enumerate().filter(|(_, s)| s.has_group(h)).map(|(j, _)| j).collect();
                    if let Some(p) = theirs.iter().position(|&j| j == t) {
                        self.jam_next.insert(h, (p + 1) % theirs.len());
                    }
                }
                self.play_group_slice(g, t, now, vel, true);
                self.light_chord(t, g, now, vel);
                self.chord = Some((t, now, all));
                self.looper.record(Trigger::Group(g), vel, now);
                return;
            }
        };
        let Some(song) = &self.song else { return };
        // Samen gedrukt met een pad van hetzelfde akkoord dat net klonk: alleen het licht, niet
        // nog een keer hetzelfde geluid erbovenop.
        if let Some((ci, at, done)) = &mut self.chord
            && *ci == i
            && now - *at < CHORD_LATE
            && !done.contains(&g)
        {
            done.push(g);
            let (gpad, color, on_page) = (song.map.groups[g].pad, song.map.groups[g].color, song.map.groups[g].page == self.page);
            self.effect_for_group(g, i, now, vel);
            if on_page {
                self.flash(gpad, color.lerp(Rgb::WHITE, 0.6), now, 0.2);
            }
            return;
        }
        let chord = !song.map.slices[i].with.is_empty();
        let next = Some((i + 1, song.map.slices[i].duration()));
        self.play_group_slice(g, i, now, vel, true);
        self.chord = chord.then(|| (i, now, vec![g]));
        self.looper.record(Trigger::Group(g), vel, now);
        // Blijf je de pad vasthouden, dan speelt het liedje na dit stukje gewoon door.
        self.jam_hold = next.map(|(i, d)| (pad, i, now + d.max(HOLD_DELAY)));
    }

    /// Alle pads van akkoord `i` behalve `skip` lichten op (die van `skip` deed het al).
    fn light_chord(&mut self, i: usize, skip: usize, now: f64, vel: f32) {
        let Some(song) = &self.song else { return };
        let others: Vec<(usize, Pad, Rgb, bool)> =
            song.map.slices[i].groups().filter(|&h| h != skip).map(|h| (h, song.map.groups[h].pad, song.map.groups[h].color, song.map.groups[h].page == self.page)).collect();
        for (h, pad, color, on_page) in others {
            self.effect_for_group(h, i, now, vel);
            if on_page {
                self.flash(pad, color.lerp(Rgb::WHITE, 0.6), now, 0.2);
            }
        }
    }

    /// Jam: vastgehouden pad → de volgende stukjes van het liedje sluiten naadloos aan.
    fn update_jam_hold(&mut self, now: f64) {
        let Some((pad, i, at)) = self.jam_hold else { return };
        if !self.settings.hold_to_play || !self.held.get(pad.index()).copied().unwrap_or(false) {
            self.jam_hold = None;
            return;
        }
        if now < at {
            return;
        }
        let Some(song) = &self.song else { return };
        let Some(sl) = song.map.slices.get(i).cloned() else {
            self.jam_hold = None;
            return;
        };
        let grp = &song.map.groups[sl.group];
        let (gpad, color, on_page) = (grp.pad, grp.color, grp.placed() && grp.page == self.page);
        self.play_slice(i, now, true);
        self.played_until = sl.end;
        self.anchor = Some((now, sl.start));
        if on_page {
            self.flash(gpad, color.lerp(Rgb::WHITE, 0.4), now, 0.15);
        }
        // Volgende vanaf het geplande moment (niet vanaf nu), zodat er niets verschuift;
        // na een hapering (venster versleept) gewoon vanaf nu verder.
        let base = if now - at > 0.1 { now } else { at };
        self.jam_hold = Some((pad, i + 1, base + sl.duration()));
    }

    /// Het stukje van een pad spelen (Jam en looper).
    fn play_group(&mut self, g: usize, now: f64, vel: f32, flash: bool) {
        let Some(i) = self.song.as_ref().and_then(|s| s.map.representative_slice(g)) else { return };
        self.play_group_slice(g, i, now, vel, flash);
    }

    fn play_group_slice(&mut self, g: usize, i: usize, now: f64, vel: f32, flash: bool) {
        let Some(song) = &self.song else { return };
        let (start, end) = (song.map.slices[i].start, song.map.slices[i].end);
        let (pad, color) = (song.map.groups[g].pad, song.map.groups[g].color);
        let on_page = song.map.groups[g].page == self.page;
        self.play_slice(i, now, true);
        self.played_until = end;
        self.anchor = Some((now, start));
        self.effect_for_group(g, i, now, vel);
        if flash && on_page {
            self.flash(pad, color.lerp(Rgb::WHITE, 0.6), now, 0.2);
        }
    }

    fn press_rhythm(&mut self, pad: Pad, now: f64, vel: f32) {
        if !self.running || self.paused {
            if !self.running && !self.finished {
                self.start(now);
            }
            return;
        }
        let t = self.song_time(now);
        let window = 0.150 * self.settings.leniency * 1.4;
        let best = self
            .targets
            .iter()
            .enumerate()
            .filter(|(_, tg)| tg.judged.is_none() && tg.pad == pad && (tg.time - t).abs() <= window)
            .min_by(|a, b| (a.1.time - t).abs().total_cmp(&(b.1.time - t).abs()))
            .map(|(i, _)| i);
        match best {
            Some(i) => {
                let diff = t - self.targets[i].time;
                let j = Judgement::from_offset(diff, self.settings.leniency);
                // Binnen het ruime venster maar buiten "OK" telt nog als OK (niet frustrerend).
                let j = if j == Judgement::Miss { Judgement::Good } else { j };
                self.targets[i].judged = Some(j);
                self.stats.add(j, Some(diff));
                self.last_judgement = Some((j, now));
                let color = self.targets[i].color;
                if self.lights.settings.press_effects {
                    let eff = match j {
                        Judgement::Perfect => Shape::Burst,
                        Judgement::Great => Shape::Ripple,
                        _ => Shape::Glow,
                    };
                    self.lights.trigger(&LightFx::new(eff, color), pad, now, 0.6 + 0.4 * vel);
                    // Een reeks goed: grotere lichten. Elke 8 raak armen naar de pad, elke 16 ook
                    // een sweep over de hele grid.
                    let combo = self.stats.combo;
                    if combo > 0 && combo.is_multiple_of(8) {
                        let arms = LightFx { palette: crate::lights::Palette::Gradient, color: Rgb::WHITE, color2: color, size: 2.0, ..LightFx::new(Shape::ArmsIn, color) };
                        self.lights.trigger(&arms, pad, now, 1.0);
                    }
                    if combo > 0 && combo.is_multiple_of(16) {
                        let sweep = LightFx { size: 2.0, ..LightFx::new(Shape::Sweep, color.lerp(Rgb::WHITE, 0.3)) };
                        self.lights.trigger(&sweep, pad, now + 0.3, 0.9);
                    }
                    // In een loopje (volgende doel vlak erna) wijst een komeet naar de volgende pad.
                    let beat = self.song.as_ref().map(|s| s.analysis.beat_period()).unwrap_or(0.5);
                    let tt = self.targets[i].time;
                    if let Some(next) = self.targets.iter().skip(i + 1).find(|n| n.judged.is_none())
                        && next.time - tt <= beat * 0.55
                        && let (Some((c0, r0)), Some((c1, r1))) = (pad.grid_pos(), next.pad.grid_pos())
                    {
                        let dir = match (c1 as i32 - c0 as i32, r1 as i32 - r0 as i32) {
                            (x, _) if x > 0 => crate::lights::Direction::Right,
                            (x, _) if x < 0 => crate::lights::Direction::Left,
                            (_, y) if y > 0 => crate::lights::Direction::Down,
                            _ => crate::lights::Direction::Up,
                        };
                        self.lights.trigger(&LightFx { direction: dir, ..LightFx::new(Shape::Comet, color) }, pad, now, 0.8);
                    }
                }
                self.flash(pad, j.color(), now, 0.22);
            }
            None => {
                self.flash(pad, Rgb::new(60, 60, 60), now, 0.12);
            }
        }
    }

    // ---------- elke frame ----------

    pub fn update(&mut self, now: f64) {
        let dt_ok = now >= self.last_now;
        self.last_now = now;
        if !dt_ok || self.song.is_none() {
            return;
        }
        match self.mode {
            Mode::Rhythm => self.update_rhythm(now),
            Mode::Song | Mode::Follow => {
                // Vasthouden: het liedje speelt vanzelf door (zonder punten) tot je loslaat.
                let holding = self.holding(now);
                if (self.autoplay && !self.stage || holding || self.cursor_unplaced()) && self.running && !self.paused && !self.finished {
                    let due = match self.expected_time(self.cursor) {
                        Some(e) => now >= e,
                        None => true,
                    };
                    if due {
                        self.advance_song(now, 0.8, !holding, None);
                    }
                }
                self.update_kit(now);
            }
            Mode::Free => {
                self.update_jam_hold(now);
                for o in self.looper.update(now) {
                    match o {
                        LoopOutput::Play { trigger, vel, .. } => match trigger {
                            Trigger::Group(g) => self.play_group(g, now, vel, true),
                            Trigger::Kit(k) => {
                                self.play_kit_sound(k, vel);
                                self.effect_for_kit(k, now, vel);
                            }
                        },
                        LoopOutput::Click { accent } => {
                            if let Some(a) = &self.audio {
                                a.click(accent);
                            }
                        }
                    }
                }
            }
        }
    }

    /// De drumset van dit moment onder je vingers leggen.
    pub fn show_drums(&mut self, now: f64) {
        let t = self.song_time(now);
        if let Some(kit) = self.song.as_mut().and_then(|s| s.map.kit.as_mut()) {
            kit.shown = Shown(kit.set_ahead(t));
        }
    }

    /// Drumklappen: automatisch meespelen (demo / "computer speelt drums") of als gemist tellen.
    fn update_kit(&mut self, now: f64) {
        // Op het Podium is het laatste stukje al "klaar" bij de druk: de drums spelen het nog uit.
        if !self.running && !self.autoplay && !self.finished && !(self.stage && self.last_slice.is_some()) {
            return;
        }
        self.show_drums(now);
        let t = self.song_time(now);
        let until = self.played_until;
        let Some(kit) = self.song.as_ref().and_then(|s| s.map.kit.as_ref()) else { return };
        let auto = kit.melody_only && (self.autoplay || kit.auto_drums);
        let window = 0.15 * self.settings.leniency * 1.4;
        let mut play: Vec<(usize, f64, f32, f64)> = Vec::new();
        let mut missed = 0;
        let mut k = self.kit_next;
        while let Some(h) = kit.hits.get(k) {
            if self.kit_judged.get(k).copied().unwrap_or(true) {
                k += 1;
                continue;
            }
            if auto {
                // Klappen net voor het volgende stukje wachten op je druk.
                if h.time <= t || (h.time <= t + KIT_AHEAD && h.time < until - 0.03) {
                    // Alleen klappen die net aan de beurt zijn (niet na een sprong vooruit).
                    if t - h.time < 0.25 {
                        play.push((h.pad, h.time, h.velocity(), h.time - t));
                    }
                    self.kit_judged[k] = true;
                    k += 1;
                    continue;
                }
                break;
            }
            if t > h.time + window {
                missed += 1;
                self.kit_judged[k] = true;
                k += 1;
                continue;
            }
            break;
        }
        self.kit_next = k;
        self.drum_stats.1 += missed;
        for (p, time, vel, wait) in play {
            self.play_kit_hit_in(p, time, vel, wait);
            self.effect_for_kit(p, now, 0.7);
        }
    }

    fn update_rhythm(&mut self, now: f64) {
        if !self.running || self.paused {
            return;
        }
        let duration = self.song.as_ref().map(|s| s.analysis.duration).unwrap_or(0.0);
        // Geluid starten zodra het aftellen voorbij is.
        if !self.audio_started {
            let t = match self.anchor {
                Some((w, s)) => s + now - w,
                None => 0.0,
            };
            if t >= 0.0 {
                let o = self.audio.as_ref().map(|a| {
                    let (st, en) = a.frames(t, duration);
                    PlayOpts::song(st, en, true)
                });
                if let Some(o) = o {
                    self.emit(o);
                }
                self.anchor = Some((now, t));
                self.audio_started = true;
            }
        }
        let t = self.song_time(now);
        let miss_after = 0.150 * self.settings.leniency * 1.4;
        for i in self.next_target..self.targets.len() {
            let tg = &self.targets[i];
            if tg.time > t + 0.001 && !self.autoplay {
                break;
            }
            if tg.judged.is_some() {
                continue;
            }
            if self.autoplay && t >= tg.time {
                let pad = tg.pad;
                let color = tg.color;
                self.targets[i].judged = Some(Judgement::Perfect);
                self.stats.add(Judgement::Perfect, Some(0.0));
                self.last_judgement = Some((Judgement::Perfect, now));
                self.lights.trigger(&LightFx::new(Shape::Ripple, color), pad, now, 0.8);
                self.flash(pad, Judgement::Perfect.color(), now, 0.2);
            } else if t > tg.time + miss_after {
                let pad = tg.pad;
                self.targets[i].judged = Some(Judgement::Miss);
                self.stats.add(Judgement::Miss, None);
                self.last_judgement = Some((Judgement::Miss, now));
                self.flash(pad, Rgb::RED, now, 0.25);
            } else if tg.time > t {
                break;
            }
        }
        while self.next_target < self.targets.len() && self.targets[self.next_target].judged.is_some() {
            self.next_target += 1;
        }
        // Oefenen: aan het eind van het deel opnieuw vanaf het begin ervan (score blijft staan).
        if let Some(sec) = self.looping_section()
            && self.audio_started
            && let Some((_, end)) = self.section_span(sec)
            && t >= end
        {
            let (stats, drums) = (self.stats.clone(), self.drum_stats);
            self.start_from(sec, now);
            if let Some((start, _)) = self.section_span(sec) {
                self.anchor = Some((now, start));
            }
            self.stats = stats;
            self.drum_stats = drums;
            return;
        }
        if t >= duration - 0.05 && self.audio_started {
            self.finished = true;
            self.running = false;
            self.stop_sound();
        }
    }

    /// Hoe lang een doel van tevoren zichtbaar is.
    pub fn approach_time(&self) -> f64 {
        match self.difficulty {
            Difficulty::Easy => 1.6,
            Difficulty::Normal => 1.25,
            Difficulty::Hard => 1.0,
            Difficulty::Expert => 0.8,
        }
    }

    // ---------- tekenen ----------

    /// Bereken wat de Launchpad toont en wat het scherm toont.
    /// `level` = luidheid van het geluid (0..1).
    pub fn render(&mut self, now: f64, level: f32) -> (Frame, Frame) {
        if self.stage {
            let f = self.render_stage(now, level);
            return (f.clone(), f);
        }
        let mut device = Frame::default();
        let mut screen = Frame::default();
        let t = self.song_time(now);
        let Some(song) = &self.song else {
            idle_animation(&mut device, now, self.idle);
            screen = device.clone();
            self.draw_controls(&mut device, now);
            self.draw_controls(&mut screen, now);
            return (device, screen);
        };
        let section_color = section_color(&song.analysis, &song.map, t);
        let beat_phase = beat_phase(&song.analysis, t);
        let hints = self.settings.pad_hints;
        // Lege Launchpad: geen zwakke indeling, alleen wat er echt toe doet.
        let clean = !self.settings.device_layout;
        // Met aanwijzingen op een lege Launchpad: alleen de volgende pad (geen lichtshow of VU-meter).
        let guide_only = hints && clean;
        let vu = self.lights.settings.vu_meter && matches!(self.mode, Mode::Rhythm | Mode::Follow);
        match self.mode {
            Mode::Song => {
                self.lights.settings.background = false;
                // Scherm: altijd met indeling en aanwijzingen. Launchpad: aanwijzingen als dat aan staat.
                self.draw_guidance(&mut screen, now, true, true, false);
                self.draw_kit(&mut screen, now, 0.16, true);
                self.lights.render(&mut screen, now, None);
                self.draw_guidance(&mut device, now, hints, !clean, true);
                self.draw_kit(&mut device, now, if clean { 0.0 } else { 0.16 }, hints);
                self.lights.render(&mut device, now, None);
                self.draw_flashes(&mut screen, now);
                self.draw_flashes(&mut device, now);
            }
            Mode::Follow => {
                // Scherm: aanwijzingen. Launchpad: de volgende pad (aanwijzingen aan) of een lichtshow.
                if guide_only {
                    self.lights.settings.background = false;
                    self.draw_guidance(&mut device, now, true, false, true);
                    self.draw_kit(&mut device, now, 0.0, true);
                    self.lights.render(&mut device, now, None);
                } else {
                    let playing = self.last_slice.is_some_and(|(_, w)| now - w < 2.0) || self.autoplay && self.running;
                    if playing && let Some(s) = &self.song {
                        self.lights.auto_show(&s.analysis, &s.map.label_colors, t, now);
                    }
                    self.lights.settings.background = true;
                    let bg = if playing { Some((section_color, level)) } else { None };
                    self.lights.render(&mut device, now, bg);
                    if hints {
                        self.draw_guidance(&mut device, now, true, false, true);
                    }
                }
                self.draw_flashes(&mut device, now);
                self.draw_guidance(&mut screen, now, true, true, false);
                self.draw_kit(&mut screen, now, 0.16, true);
                self.draw_flashes(&mut screen, now);
            }
            Mode::Rhythm => {
                if self.running
                    && !self.paused
                    && t >= 0.0
                    && let Some(s) = &self.song
                {
                    self.lights.auto_show(&s.analysis, &s.map.label_colors, t, now);
                }
                // Lichtshow zachter zodat de doelen opvallen.
                let k = self.lights.settings.intensity;
                self.lights.settings.intensity = k * 0.35;
                self.lights.settings.background = true;
                let bg = if self.running { Some((section_color, level)) } else { None };
                let mut show = Frame::default();
                self.lights.render(&mut show, now, bg);
                self.lights.settings.intensity = k;
                // Ritme-modus: geen gedimde achtergrond-effecten bovenop de doelen.
                for p in Pad::all_grid() {
                    screen.set(p, show.get(p).scale(0.5));
                }
                // Lege Launchpad met aanwijzingen: alleen de doelen die steeds feller worden.
                if !guide_only {
                    device = screen.clone();
                }
                self.draw_targets(&mut screen, t);
                if hints {
                    self.draw_targets(&mut device, t);
                }
                self.draw_flashes(&mut screen, now);
                self.draw_flashes(&mut device, now);
            }
            Mode::Free => {
                // Scherm: de hele indeling. Launchpad: alleen pads met een eigen kleur (en de drums).
                self.draw_layout(&mut screen, 0.22);
                self.draw_pad_colors(&mut device, now, 0.22, if clean { PadColors::Own } else { PadColors::All });
                self.draw_kit(&mut screen, now, 0.3, false);
                self.draw_kit(&mut device, now, 0.3, false);
                self.lights.settings.background = false;
                self.lights.render(&mut screen, now, None);
                self.lights.render(&mut device, now, None);
                self.draw_flashes(&mut screen, now);
                self.draw_flashes(&mut device, now);
            }
        }
        // Randlicht uit = alleen de versiering van de rand (logo, VU-meter, randeffecten) uit op de
        // Launchpad. De bedieningsknoppen (pagina's, modi, afspelen) houden hun kleur: anders zie je
        // niet waar je kunt wisselen. Het scherm toont altijd alles.
        let edge = self.settings.edge_lights;
        if self.lights.settings.logo_pulse {
            if edge {
                lights::draw_logo(&mut device, section_color, beat_phase);
            }
            lights::draw_logo(&mut screen, section_color, beat_phase);
        }
        if !edge {
            clear_edge(&mut device);
        }
        self.draw_controls(&mut device, now);
        self.draw_controls(&mut screen, now);
        if vu {
            if !guide_only && edge {
                lights::draw_vu(&mut device, level);
            }
            if self.mode == Mode::Rhythm {
                lights::draw_vu(&mut screen, level);
            }
        }
        // Tekeningen met eigen randlicht (lichtclips uit projecten): randknoppen en logo doen mee.
        // Randlagen van pads doen dat ook. Bij "doorlopen over de rand" ook gewone effecten.
        let spill = self.song.as_ref().is_some_and(|s| s.map.edge.spill);
        // Wat je zelf voor de rand gemaakt hebt (randlagen van pads, doorlopende effecten en het
        // eigen randlicht uit de Studio) brandt altijd, ook op de Launchpad: "Randlicht op de
        // Launchpad" gaat alleen over de automatische versiering (logo, VU-meter).
        let pad_edges = self.lights.edge_light(now, spill);
        lights::LightEngine::add_edge_light(&mut device, &pad_edges);
        lights::LightEngine::add_edge_light(&mut screen, &pad_edges);
        // Eigen randlicht uit de Studio: over de knoppenkleuren heen, maar licht van een pad gaat voor.
        if let Some(song) = &self.song
            && !song.map.edge.is_empty()
        {
            let ctx = self.edge_ctx(now, level);
            song.map.edge.draw_under(&mut device, &ctx, &pad_edges);
            song.map.edge.draw_under(&mut screen, &ctx, &pad_edges);
        }
        (device, screen)
    }

    /// Het beeld op het Podium: zwart, met alleen de lichten die bij je drukken horen.
    fn render_stage(&mut self, now: f64, level: f32) -> Frame {
        let mut f = Frame::default();
        if self.song.is_none() {
            return f;
        }
        self.lights.settings.background = false;
        // Op volle sterkte, los van de instelling voor Spelen.
        self.lights.settings.intensity = 1.0;
        self.draw_pad_colors(&mut f, now, 0.0, PadColors::PressOnly);
        self.lights.render(&mut f, now, None);
        self.draw_flashes(&mut f, now);
        clear_edge(&mut f);
        let spill = self.song.as_ref().is_some_and(|s| s.map.edge.spill);
        let pad_edges = self.lights.edge_light(now, spill);
        lights::LightEngine::add_edge_light(&mut f, &pad_edges);
        // Eigen randlicht van de cover pas als je speelt: ervoor is echt alles uit.
        if self.running
            && let Some(song) = &self.song
            && !song.map.edge.is_empty()
        {
            let ctx = self.edge_ctx(now, level);
            song.map.edge.draw_under(&mut f, &ctx, &pad_edges);
        }
        f
    }

    /// Alles wat het randlicht nodig heeft: tel, luidheid, kleur van het deel, laatste drukken.
    pub fn edge_ctx(&self, now: f64, level: f32) -> EdgeCtx {
        let mut c = EdgeCtx::free(now);
        c.level = level;
        c.presses = self.edge_presses;
        c.pad_presses = self.pad_presses;
        if let Some(song) = &self.song {
            let a = &song.analysis;
            let t = self.song_time(now);
            c.section = section_color(a, &song.map, t);
            c.beat = if self.running && !self.paused && !a.beats.is_empty() && t >= 0.0 { a.beat_at(t) as f64 + beat_phase(a, t) as f64 } else { now / a.beat_period().max(0.1) };
        }
        c
    }

    fn draw_layout(&self, f: &mut Frame, dim: f32) {
        let Some(s) = &self.song else { return };
        for (_, g) in s.map.groups_on_page(self.page) {
            f.set(g.pad, g.color.scale(dim));
        }
    }

    /// Drumzone: pads zwak in hun kleur, komende klappen steeds feller.
    fn draw_kit(&self, f: &mut Frame, now: f64, dim: f32, guide: bool) {
        let Some(kit) = self.kit() else { return };
        for (_, p) in kit.shown_pads() {
            f.set(p.pad, p.color.scale(dim));
        }
        if !guide {
            return;
        }
        for (pad, color, dt) in self.upcoming_kit(now) {
            let p = (1.0 - dt / KIT_APPROACH).clamp(0.0, 1.0) as f32;
            let mut c = color.scale(dim + (1.0 - dim) * p * p);
            if dt.abs() < 0.07 {
                c = c.lerp(Rgb::WHITE, 0.55);
            }
            if c.max_channel() > f.get(pad).max_channel() {
                f.set(pad, c);
            }
        }
    }

    /// De padkleuren op de Launchpad, zoals per pad ingesteld (altijd, na een druk, of niet; vast,
    /// pulserend, knipperend of regenboog). `which` kiest welke pads meedoen.
    fn draw_pad_colors(&self, f: &mut Frame, now: f64, dim: f32, which: PadColors) {
        use crate::song::map::{PLAIN, PadShow};
        let Some(s) = &self.song else { return };
        for (_, g) in s.map.groups_on_page(self.page) {
            let take = match which {
                PadColors::All => true,
                // Lege Launchpad: pads met een eigen kleur, of met eigen padkleur-gedrag.
                PadColors::Own => g.color != PLAIN || g.glow.show != PadShow::Always,
                PadColors::PressOnly => g.glow.show == PadShow::Press,
            };
            if !take {
                continue;
            }
            let (pressed, next) = self.press_window(g.pad);
            if let Some(c) = g.glow.color(g.color, dim, now, pressed, next) {
                f.set(g.pad, c);
            }
        }
    }

    /// Laatste druk op `pad` en de eerste druk op een andere pad daarna (voor "tot de volgende pad").
    fn press_window(&self, pad: Pad) -> (Option<f64>, Option<f64>) {
        let Some((c, r)) = pad.grid_pos() else { return (None, None) };
        let i = r as usize * 8 + c as usize;
        let p = self.pad_presses[i];
        if !p.is_finite() {
            return (None, None);
        }
        let next = self.pad_presses.iter().enumerate().filter(|&(k, &t)| k != i && t > p).map(|(_, &t)| t).fold(None, |a: Option<f64>, t| Some(a.map_or(t, |a| a.min(t))));
        (Some(p), next)
    }

    /// Aanwijzingen voor "Speel het liedje" / "Volg de stip". Met `layout` branden alle pads met
    /// een stukje zwak; zonder blijft alles donker behalve de pad die eraan komt.
    /// `device`: voor de Launchpad zelf (daar geldt per pad hoe de padkleur brandt).
    fn draw_guidance(&self, f: &mut Frame, now: f64, hints: bool, layout: bool, device: bool) {
        let Some(s) = &self.song else { return };
        let fade = self.settings.hint_style == HintStyle::Fade;
        let dim = if fade && hints { 0.08 } else { 0.14 };
        match (layout, device) {
            (true, false) => self.draw_layout(f, dim),
            (true, true) => self.draw_pad_colors(f, now, dim, PadColors::All),
            // Lege Launchpad: alleen pads die na een druk oplichten.
            (false, true) => self.draw_pad_colors(f, now, dim, PadColors::PressOnly),
            (false, false) => {}
        }
        if self.finished || !hints {
            return;
        }
        let Some(next) = s.map.slices.get(self.cursor) else { return };
        let g = &s.map.groups[next.group];
        // Op een lege Launchpad alleen de pad die eraan komt (niet die daarna).
        if self.settings.show_next_next
            && layout
            && let Some(nn) = s.map.slices.get(self.cursor + 1)
        {
            let g2 = &s.map.groups[nn.group];
            if g2.page == self.page && g2.pad != g.pad {
                f.set(g2.pad, g2.color.scale(if fade { 0.2 } else { 0.55 }));
            }
        }
        // Bij een akkoord lichten alle pads op die samen gedrukt moeten worden.
        for gi in next.groups() {
            let g = &s.map.groups[gi];
            if g.page != self.page || !g.placed() {
                continue;
            }
            let c = if fade {
                // Van donker naar licht; op het felste moment drukken.
                match self.expected_time(self.cursor) {
                    Some(exp) => {
                        let dt = exp - now;
                        self.settings.guide_colors.color(dt, self.approach_time(), g.color, g.color.lerp(Rgb::WHITE, 0.6))
                    }
                    // Nog geen tempo (eerste druk): rustig ademen.
                    None => {
                        let v = 0.45 + 0.55 * (0.5 + 0.5 * ((now * 3.0) as f32).sin());
                        self.settings.guide_colors.approach.unwrap_or_else(|| g.color.lerp(Rgb::WHITE, 0.3)).scale(v)
                    }
                }
            } else if self.settings.guide_colors.approach.is_some() || self.settings.guide_colors.hit.is_some() {
                let dt = self.expected_time(self.cursor).map_or(self.approach_time() * 0.25, |exp| exp - now);
                self.settings.guide_colors.color(dt, self.approach_time(), g.color, g.color.lerp(Rgb::WHITE, 0.6))
            } else {
                // Knippert wit, sneller en feller naarmate het moment nadert.
                let v = match self.expected_time(self.cursor) {
                    Some(exp) => {
                        let dt = (exp - now) as f32;
                        let closeness = 1.0 - (dt / 1.0).clamp(0.0, 1.0);
                        let pulse = 0.5 + 0.5 * ((now * 8.0) as f32).sin();
                        if dt <= 0.0 { 0.75 + 0.25 * pulse } else { 0.35 + 0.65 * closeness * (0.6 + 0.4 * pulse) }
                    }
                    None => 0.55 + 0.45 * ((now * 5.0) as f32).sin().abs(),
                };
                Rgb::WHITE.lerp(g.color, 0.15).scale(v)
            };
            f.set(g.pad, c);
        }
    }

    fn draw_targets(&self, f: &mut Frame, t: f64) {
        let ap = self.approach_time();
        for tg in self.targets.iter().skip(self.next_target.saturating_sub(4)) {
            if tg.time - t > ap {
                break;
            }
            if tg.judged.is_some() {
                continue;
            }
            let dt = tg.time - t;
            let c = self.settings.guide_colors.color(dt, ap, tg.color, tg.color.lerp(Rgb::WHITE, 0.6));
            f.set(tg.pad, c);
        }
    }

    fn draw_flashes(&mut self, f: &mut Frame, now: f64) {
        self.flashes.retain(|fl| now - fl.start < fl.duration);
        for fl in &self.flashes {
            let k = 1.0 - ((now - fl.start) / fl.duration) as f32;
            let base = f.get(fl.pad);
            f.set(fl.pad, base.lerp(fl.color, k.clamp(0.0, 1.0)));
        }
    }

    /// Kleur van het lampje bij een knop, afhankelijk van wat hij doet en de toestand.
    pub fn button_color(&self, a: ButtonAction, now: f64) -> Rgb {
        let pulse = 0.4 + 0.6 * ((now * 3.0) as f32).sin().abs();
        let blink = ((now * 6.0) as f32).sin() > 0.0;
        let pages = self.song.as_ref().map(|s| s.map.pages).unwrap_or(1);
        let base = a.color();
        match a {
            ButtonAction::None => Rgb::BLACK,
            ButtonAction::PlayPause => {
                if self.song.is_none() {
                    base.scale(0.15)
                } else if self.mode == Mode::Free {
                    let any = self.looper.tracks.iter().any(|t| t.state == LoopState::Playing);
                    if any { base.scale(0.8) } else { base.scale(0.25) }
                } else if self.running && !self.paused {
                    base.scale(0.8)
                } else {
                    base.scale(0.25 + 0.5 * pulse)
                }
            }
            ButtonAction::Mode(m) => {
                if m == self.mode {
                    base
                } else {
                    base.scale(0.12)
                }
            }
            ButtonAction::Page(p) => {
                if p >= pages || pages <= 1 {
                    Rgb::BLACK
                } else if p == self.page {
                    Rgb::WHITE.scale(0.8)
                } else if Some(p) == self.next_page() && matches!(self.mode, Mode::Song | Mode::Follow) {
                    Rgb::YELLOW.scale(0.5 + 0.5 * ((now * 6.0) as f32).sin().abs())
                } else {
                    Rgb::new(40, 40, 60)
                }
            }
            ButtonAction::PagePrev => {
                if self.page > 0 {
                    base.scale(0.5)
                } else {
                    base.scale(0.08)
                }
            }
            ButtonAction::PageNext => {
                if self.page + 1 < pages {
                    base.scale(0.5)
                } else {
                    base.scale(0.08)
                }
            }
            ButtonAction::Loop(i) => match self.looper.tracks.get(i as usize).map(|t| t.state) {
                Some(LoopState::Empty) | None => Rgb::new(255, 255, 255).scale(0.08),
                Some(LoopState::Armed) => {
                    if blink {
                        Rgb::ORANGE
                    } else {
                        Rgb::ORANGE.scale(0.2)
                    }
                }
                Some(LoopState::Recording) => Rgb::RED.scale(0.5 + 0.5 * pulse),
                Some(LoopState::Playing) => Rgb::GREEN,
                Some(LoopState::Muted) => Rgb::GREEN.scale(0.15),
            },
            ButtonAction::Metronome => {
                if self.looper.metronome {
                    let ph = self.looper.bar_phase(now).map(|(p, _)| (p * 4.0).fract()).unwrap_or(0.5);
                    base.scale(0.3 + 0.7 * (1.0 - ph).powi(2))
                } else {
                    base.scale(0.1)
                }
            }
            ButtonAction::Quantize => match self.looper.quantize {
                Quantize::Off => base.scale(0.1),
                Quantize::Sixteenth => base,
                Quantize::Eighth => base.scale(0.6),
                Quantize::Beat => base.scale(0.35),
            },
            ButtonAction::Demo => {
                if self.autoplay {
                    base
                } else {
                    base.scale(0.12)
                }
            }
            _ => base.scale(0.4),
        }
    }

    fn draw_controls(&self, f: &mut Frame, now: f64) {
        let jam = self.mode == Mode::Free;
        let top = *self.buttons.top(jam);
        let right = *self.buttons.right(jam);
        for (i, a) in top.iter().enumerate() {
            f.set(Pad::top(i as u8), self.button_color(*a, now));
        }
        for (i, a) in right.iter().enumerate() {
            f.set(Pad::right(i as u8), self.button_color(*a, now));
        }
    }
}

/// Bovenrij, rechterkolom en logo uit.
fn clear_edge(f: &mut Frame) {
    for i in 0..8u8 {
        f.set(Pad::top(i), Rgb::BLACK);
        f.set(Pad::right(i), Rgb::BLACK);
    }
    f.set(Pad::new(9, 9), Rgb::BLACK);
}

/// Melodie, drums en eigen samples naar de geluidskaart sturen.
fn upload_extra(a: &AudioEngine, s: &LoadedSong) {
    a.set_buffer(SLOT_MELODY, s.backing().or(s.stems.as_ref().map(|x| &x.melody)).cloned());
    a.set_buffer(SLOT_DRUMS, s.stems.as_ref().map(|x| x.drums.clone()));
    for i in 0..4 {
        a.set_buffer(SLOT_KIT + i as u8, s.stems.as_ref().map(|x| x.pieces.kit[i].clone()));
    }
    let n = (eng::MAX_SLOTS - SLOT_USER as usize).min(s.samples.len().max(32));
    for i in 0..n {
        a.set_buffer(SLOT_USER + i as u8, s.samples.get(i).cloned().flatten());
    }
}

fn section_color(a: &Analysis, m: &SongMap, t: f64) -> Rgb {
    let bar = a.bar_at(t.max(0.0));
    let label = a.section_at_bar(bar).and_then(|s| a.sections.get(s)).map(|s| s.label).unwrap_or(0);
    m.label_colors.get(label).copied().unwrap_or(Rgb::CYAN)
}

fn beat_phase(a: &Analysis, t: f64) -> f32 {
    if t < 0.0 || a.beats.is_empty() {
        return 1.0;
    }
    let b = a.beat_at(t);
    let start = a.beats[b];
    let len = a.beats.get(b + 1).map(|n| n - start).unwrap_or(a.beat_period());
    ((t - start) / len.max(0.01)).clamp(0.0, 1.0) as f32
}

/// Rustanimatie als er nog geen liedje geladen is.
pub fn idle_animation(f: &mut Frame, now: f64, style: IdleStyle) {
    for p in Pad::all_grid() {
        let (c, r) = p.grid_pos().unwrap();
        let (x, y) = (c as f64, r as f64);
        let col = match style {
            IdleStyle::Wave => {
                let h = ((x + y) / 16.0 + now * 0.08).fract() as f32;
                let wave = (((x - 3.5).hypot(y - 3.5) - now * 2.0).sin() * 0.5 + 0.5) as f32;
                Rgb::hsv(h, 0.85, 0.12 + 0.3 * wave)
            }
            IdleStyle::Plasma => {
                let v = (x * 0.7 + now * 1.3).sin() + (y * 0.6 - now).sin() + ((x + y) * 0.4 + now * 0.7).sin();
                Rgb::hsv((v / 6.0 + now * 0.05).rem_euclid(1.0) as f32, 0.9, 0.35)
            }
            IdleStyle::Stars => {
                let seed = util::fnv1a(&[c, r]);
                let ph = (seed % 1000) as f64 / 1000.0;
                let sp = 0.3 + (seed % 7) as f64 * 0.1;
                let tw = ((now * sp + ph) * std::f64::consts::TAU).sin().max(0.0).powi(6) as f32;
                Rgb::new(180, 200, 255).scale(0.03 + 0.5 * tw)
            }
            IdleStyle::Breathe => {
                let b = (0.5 + 0.5 * (now * 1.2).sin()) as f32;
                let d = ((x - 3.5).hypot(y - 3.5) / 5.0) as f32;
                Rgb::new(52, 211, 153).scale((0.05 + 0.3 * b) * (1.0 - 0.5 * d))
            }
            IdleStyle::Off => Rgb::BLACK,
        };
        f.set(p, col);
    }
}

/// Een pad die niet in de drumzone ligt en niet gelijk is aan `prev`.
fn distinct_pad(m: &SongMap, pad: Pad, prev: Option<Pad>, rng: &mut Rng) -> Pad {
    if Some(pad) != prev {
        return pad;
    }
    let (c, r) = pad.grid_pos().unwrap_or((0, 0));
    for cand in [Pad::grid(7 - c, r), Pad::grid(c, 7 - r), Pad::grid(7 - c, 7 - r)] {
        if Some(cand) != prev && !m.in_kit_zone(cand) {
            return cand;
        }
    }
    loop {
        let cand = Pad::grid(rng.below(8) as u8, rng.below(8) as u8);
        if Some(cand) != prev && !m.in_kit_zone(cand) {
            return cand;
        }
    }
}

/// Ritmes binnen één maat, in tellen (0..4). Van rustig naar druk; de keuze per maat volgt de
/// aanslagen in de muziek (zie `make_targets`).
const BAR_PATTERNS: &[&[f64]] = &[
    &[0.0],
    &[0.0, 2.0],
    &[0.0, 1.0, 2.0, 3.0],
    &[0.0, 1.5, 2.0, 3.0],
    &[0.0, 1.0, 2.0, 2.5, 3.0],
    &[0.0, 0.5, 1.0, 2.0, 3.0],
    &[0.0, 1.0, 2.0, 3.0, 3.5],
    &[0.0, 0.75, 1.5, 2.0, 3.0],
    &[0.0, 2.0, 2.5, 3.0, 3.5],
    &[0.0, 1.0, 1.5, 2.0, 3.0, 3.5],
    &[0.0, 0.5, 1.0, 1.5, 2.0, 2.5, 3.0, 3.5],
];

/// Een maatpatroon bij deze moeilijkheid: niet te druk en geen te snelle tussenstappen.
fn pattern_allowed(p: &[f64], d: Difficulty) -> bool {
    let min_step = p.windows(2).map(|w| w[1] - w[0]).fold(4.0, f64::min);
    match d {
        Difficulty::Easy => p.len() <= 2,
        Difficulty::Normal => p.len() <= 5 && min_step >= 0.5,
        Difficulty::Hard => p.len() <= 6 && min_step >= 0.5,
        Difficulty::Expert => true,
    }
}

/// Doelen voor de ritme-modus. Per maat een ritme dat bij de muziek past: het patroon dat het best
/// op de aanslagen (onsets) van die maat valt, rustiger in stille stukken en drukker bij veel
/// energie. Dezelfde soort sectie (zoals elk refrein) krijgt dezelfde keuzes, het eind van een
/// sectie vaak een loopje. De pad is die van het stukje dat op dat moment klinkt (zo leer je de
/// indeling); snelle reeksen lopen over naburige pads.
pub fn make_targets(a: &Analysis, m: &SongMap, d: Difficulty, key: &str) -> Vec<Target> {
    let mut times: Vec<(f64, f32)> = Vec::new();
    let first_ok = 0.6;
    let allowed: Vec<usize> = (0..BAR_PATTERNS.len()).filter(|&i| pattern_allowed(BAR_PATTERNS[i], d)).collect();
    let mut last_pick: [Option<usize>; 2] = [None, None];
    for (i, &b) in a.bars.iter().enumerate() {
        let end = a.bar_end(i);
        let beat = ((end - b) / 4.0).max(0.05);
        let section = a.section_at_bar(i);
        let sec = section.and_then(|s| a.sections.get(s));
        let energy = sec.map(|s| s.energy).unwrap_or_else(|| a.energy_at(b));
        // Plek in de sectie en of dit de laatste maat ervan is (dan mag er een loopje komen).
        let (in_sec, last_bar) = sec.map(|s| (i.saturating_sub(s.start_bar), i + 1 >= s.end_bar)).unwrap_or((i, false));
        let onsets: Vec<(f64, f32)> = a.onsets.iter().copied().filter(|&(t, _)| t >= b - 0.05 * beat && t < end - 0.05 * beat).collect();
        if energy < 0.06 && onsets.iter().all(|o| o.1 < 0.3) {
            // Stil: hier niets te tikken.
            continue;
        }
        // Zelfde sectiesoort en plek = zelfde toeval, zodat herhalingen herkenbaar blijven.
        let label = sec.map(|s| s.label).unwrap_or(99);
        let mut rng = Rng::new(util::fnv1a(key.as_bytes()) ^ (label as u64) << 32 ^ (in_sec as u64) << 8 ^ d as u64);
        let density_cost = 0.22 * (1.2 - energy.clamp(0.0, 1.0)) as f64;
        let mut best = (f64::MIN, allowed[0]);
        for &pi in &allowed {
            let p = BAR_PATTERNS[pi];
            // Hoeveel aanslag er onder elke tik van het patroon ligt.
            let hit: f64 = p
                .iter()
                .map(|&x| {
                    let t = b + x * beat;
                    onsets.iter().filter(|o| (o.0 - t).abs() <= 0.16 * beat).map(|o| o.1 as f64).fold(0.0, f64::max)
                })
                .sum();
            let mut score = hit - density_cost * p.len() as f64 + 0.12 * rng.float() as f64;
            if last_bar && energy > 0.45 && p.iter().any(|&x| x >= 3.5) {
                score += 0.35;
            }
            // Niet drie keer achter elkaar precies hetzelfde (tenzij het echt veel beter past).
            if last_pick.iter().all(|l| *l == Some(pi)) {
                score -= 0.3;
            }
            if score > best.0 {
                best = (score, pi);
            }
        }
        last_pick = [last_pick[1], Some(best.1)];
        for &x in BAR_PATTERNS[best.1] {
            let t = b + x * beat;
            if t >= first_ok {
                let strength = if x == 0.0 { 1.0 } else { 0.6 };
                times.push((t, strength));
            }
        }
    }
    if times.is_empty() {
        // Geen maten gevonden: dan gewoon op de tellen.
        times = a.beats.iter().copied().filter(|&t| t >= first_ok).map(|t| (t, 0.5)).collect();
    }
    times.sort_by(|x, y| x.0.total_cmp(&y.0));
    let min_gap = match d {
        Difficulty::Easy => 0.5,
        Difficulty::Normal => 0.25,
        Difficulty::Hard => 0.2,
        Difficulty::Expert => 0.15,
    };
    let mut filtered: Vec<(f64, f32)> = Vec::new();
    for (t, s) in times {
        if t >= a.duration - 0.1 {
            continue;
        }
        if let Some(last) = filtered.last()
            && t - last.0 < min_gap
        {
            continue;
        }
        filtered.push((t, s));
    }
    let mut rng = Rng::new(util::fnv1a(key.as_bytes()) ^ d as u64);
    let mut prev: Option<Pad> = None;
    let mut prev_t = f64::NEG_INFINITY;
    // Richting van een snelle reeks (loopje): wordt per reeks gekozen.
    let mut run_dir: (i32, i32) = (1, 0);
    let beat = a.beat_period().max(0.05);
    let mut out: Vec<Target> = Vec::with_capacity(filtered.len());
    for (t, _s) in filtered {
        // Binnen een halve tel na de vorige: een loopje over de naburige pad in dezelfde richting.
        // Alleen waar het stukje op een pad staat (stukjes zonder pad spelen vanzelf).
        let placed_here = m.slice_at_time(t + 0.01).is_none_or(|i| m.groups[m.slices[i].group].placed());
        if placed_here
            && t - prev_t <= beat * 0.55
            && let (Some(p), Some(last)) = (prev, out.last())
            && let Some((c, r)) = p.grid_pos()
        {
            if out.len() < 2 || t - out[out.len() - 2].time > beat * 0.55 {
                run_dir = [(1, 0), (-1, 0), (0, 1), (0, -1)][rng.below(4)];
            }
            let step = |dir: (i32, i32)| {
                let (x, y) = (c as i32 + dir.0, r as i32 + dir.1);
                ((0..8).contains(&x) && (0..8).contains(&y)).then(|| Pad::grid(x as u8, y as u8)).filter(|p| !m.in_kit_zone(*p))
            };
            let next = step(run_dir).or_else(|| {
                run_dir = (-run_dir.0, -run_dir.1);
                step(run_dir)
            });
            if let Some(pad) = next {
                let color = last.color;
                prev = Some(pad);
                prev_t = t;
                out.push(Target { time: t, pad, color, judged: None });
                continue;
            }
        }
        let (pad, color) = match m.slice_at_time(t + 0.01) {
            Some(i) => {
                let g = &m.groups[m.slices[i].group];
                if !g.placed() {
                    // Stukje staat (nog) op geen pad: hier valt niets te tikken.
                    continue;
                }
                (g.pad, g.color)
            }
            None => (Pad::grid(rng.below(8) as u8, rng.below(8) as u8), Rgb::CYAN),
        };
        let pad = distinct_pad(m, pad, prev, &mut rng);
        prev = Some(pad);
        prev_t = t;
        out.push(Target { time: t, pad, color, judged: None });
    }
    out
}

/// Maak een geladen liedje zonder bestand (voor tests).
#[cfg(test)]
pub fn synthetic_song(bpm: f64, bars: usize, rate: u32, difficulty: Difficulty) -> LoadedSong {
    let audio = crate::analysis::tests::synth_song(bpm, bars, rate);
    let analysis = crate::analysis::analyze(&audio);
    let map = crate::song::map::generate(&analysis, difficulty);
    let duration = analysis.duration;
    LoadedSong {
        track: Track { path: "demo".into(), title: "Demo".into(), artist: String::new(), duration, size: 0, mtime: 0, bpm: Some(bpm as f32), art: None },
        key: format!("demo-{bpm}"),
        analysis,
        map,
        buffer: SongBuffer::new(audio.samples),
        rate,
        stems: None,
        samples: Vec::new(),
        cuts: Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::song::kit::{KitHit, KitPad, Zone};

    fn game(mode: Mode, d: Difficulty) -> Game {
        let mut g = Game::new(None);
        g.difficulty = d;
        g.set_song(synthetic_song(120.0, 16, 22050, d));
        g.set_mode(mode);
        g.reset();
        g
    }

    fn press(g: &mut Game, pad: Pad, now: f64) {
        g.handle(PadEvent { pad, pressed: true, velocity: 127 }, now);
        g.handle(PadEvent { pad, pressed: false, velocity: 0 }, now + 0.01);
    }

    fn next_pad(g: &Game) -> Pad {
        let s = g.song.as_ref().unwrap();
        s.map.groups[s.map.slices[g.cursor].group].pad
    }

    #[test]
    fn song_mode_follows_order_and_judges_timing() {
        let mut g = game(Mode::Song, Difficulty::Normal);
        let slices = g.song.as_ref().unwrap().map.slices.clone();
        let t0 = 10.0;
        // Perfect op tijd spelen.
        for (i, sl) in slices.iter().enumerate().take(12) {
            let now = t0 + (sl.start - slices[0].start);
            assert_eq!(g.cursor, i);
            let pad = next_pad(&g);
            g.page = g.song.as_ref().unwrap().map.groups[sl.group].page;
            press(&mut g, pad, now);
            g.update(now + 0.02);
        }
        assert_eq!(g.cursor, 12);
        assert_eq!(g.stats.counts[Judgement::Perfect as usize], 11, "{:?}", g.stats);
        assert_eq!(g.stats.combo, 11);
        // Verkeerde pad (niet die van het vorige stukje, dat is snel herhalen): telt als fout, cursor blijft.
        let prev_pad = {
            let s = g.song.as_ref().unwrap();
            s.map.groups[s.map.slices[g.cursor - 1].group].pad
        };
        let wrong = Pad::all_grid().find(|p| *p != next_pad(&g) && *p != prev_pad).unwrap();
        let now = t0 + slices[12].start;
        press(&mut g, wrong, now);
        assert_eq!(g.cursor, 12);
        assert_eq!(g.stats.wrong, 1);
        assert_eq!(g.stats.combo, 0);
        // Te laat (0,3 s) = mis maar gaat wel door.
        let pad = next_pad(&g);
        press(&mut g, pad, now + 0.3);
        assert_eq!(g.cursor, 13);
        assert_eq!(g.stats.counts[Judgement::Miss as usize], 1);
        // De pagina volgt het volgende stukje.
        let s = g.song.as_ref().unwrap();
        assert_eq!(g.page, s.map.groups[s.map.slices[13].group].page);
    }

    /// Eerste stukje waarvan het volgende op een andere pad staat.
    fn first_pad_change(g: &Game) -> usize {
        let m = &g.song.as_ref().unwrap().map;
        (0..m.slices.len() - 1).find(|&i| m.slices[i].group != m.slices[i + 1].group).unwrap()
    }

    fn play_to(g: &mut Game, upto: usize, t0: f64) -> f64 {
        let slices = g.song.as_ref().unwrap().map.slices.clone();
        let mut now = t0;
        for sl in slices.iter().take(upto + 1) {
            now = t0 + (sl.start - slices[0].start);
            g.page = g.song.as_ref().unwrap().map.groups[sl.group].page;
            let pad = next_pad(g);
            press(g, pad, now);
        }
        now
    }

    #[test]
    fn the_tail_after_the_last_pad_plays_as_one_voice() {
        // Een eigen opname: na de laatste druk staan de stukjes op geen pad en speelt het liedje
        // vanzelf door. Dat moet één doorlopende stem zijn, niet een herstart per stukje.
        let mut g = game(Mode::Song, Difficulty::Normal);
        {
            let m = &mut g.song.as_mut().unwrap().map;
            for i in 6..m.slices.len() {
                m.groups.push(crate::song::map::Group {
                    page: crate::song::map::UNPLACED,
                    pad: Pad::grid(0, 0),
                    color: crate::song::map::PLAIN,
                    lights: Vec::new(),
                    light_order: Default::default(),
                    label: 0,
                    glow: Default::default(),
                });
                m.slices[i].group = m.groups.len() - 1;
            }
        }
        let slices = g.song.as_ref().unwrap().map.slices.clone();
        assert!(slices.windows(2).all(|w| (w[1].start - w[0].end).abs() < 0.02), "aaneengesloten stukjes verwacht");
        let t0 = 10.0;
        let mut now = play_to(&mut g, 5, t0);
        let end = t0 + (slices.last().unwrap().end - slices[0].start) + 1.0;
        while now < end && !g.finished {
            now += 1.0 / 60.0;
            g.update(now);
        }
        assert!(g.finished, "het liedje speelt vanzelf uit");
        // Het laatst gestarte stukje is de laatste druk: daarna is geen stem meer opnieuw begonnen.
        assert_eq!(g.last_slice.map(|(i, _)| i), Some(5), "het einde zit in de stem van de laatste druk");
    }

    #[test]
    fn holding_a_pad_keeps_the_song_playing_until_release() {
        let mut g = game(Mode::Song, Difficulty::Normal);
        let slices = g.song.as_ref().unwrap().map.slices.clone();
        let pad = next_pad(&g);
        // Indrukken en vasthouden (geen loslaat-bericht).
        g.handle(PadEvent { pad, pressed: true, velocity: 127 }, 10.0);
        assert_eq!(g.cursor, 1);
        let mut now = 10.0;
        while now < 10.0 + (slices[4].start - slices[0].start) + 0.01 {
            now += 0.01;
            g.update(now);
        }
        assert!(g.cursor >= 5, "vasthouden speelt door: cursor {}", g.cursor);
        // Doorspelen levert geen punten en geen fouten op.
        assert_eq!(g.stats.counts.iter().sum::<u32>(), 0);
        // Loslaten: het liedje wacht weer op jou.
        g.handle(PadEvent { pad, pressed: false, velocity: 0 }, now);
        let c = g.cursor;
        for _ in 0..300 {
            now += 0.01;
            g.update(now);
        }
        assert_eq!(g.cursor, c);
        // Een gewone korte tik speelt niet door.
        let mut g = game(Mode::Song, Difficulty::Normal);
        let first = next_pad(&g);
        press(&mut g, first, 10.0);
        for k in 0..300 {
            g.update(10.0 + k as f64 * 0.01);
        }
        assert_eq!(g.cursor, 1);
    }

    #[test]
    fn tapping_the_previous_pad_again_repeats_it() {
        let mut g = game(Mode::Song, Difficulty::Normal);
        let i = first_pad_change(&g);
        let now = play_to(&mut g, i, 10.0);
        assert_eq!(g.cursor, i + 1);
        let prev = {
            let s = g.song.as_ref().unwrap();
            s.map.groups[s.map.slices[i].group].pad
        };
        for k in 1..=4 {
            press(&mut g, prev, now + 0.05 * k as f64);
        }
        assert_eq!(g.cursor, i + 1, "snel herhalen gaat niet verder");
        assert_eq!(g.stats.wrong, 0);
        assert_eq!(g.last_slice.map(|x| x.0), Some(i));
        // Uitgezet: dan is het gewoon een foute pad.
        g.settings.retrigger = false;
        press(&mut g, prev, now + 0.5);
        assert_eq!(g.stats.wrong, 1);
    }

    #[test]
    fn pads_pressed_together_play_one_piece_without_a_mistake() {
        let mut g = game(Mode::Song, Difficulty::Normal);
        // Stukje 0 krijgt twee extra pads die er samen mee gedrukt worden.
        let (main, mates) = {
            let m = &mut g.song.as_mut().unwrap().map;
            let main = m.slices[0].group;
            let free: Vec<Pad> = (0..8).flat_map(|y| (0..8).map(move |x| Pad::grid(x, y))).filter(|p| m.group_at(0, *p).is_none()).take(2).collect();
            let mut mates = Vec::new();
            for p in free {
                m.groups.push(crate::song::map::Group {
                    page: 0,
                    pad: p,
                    color: Rgb::RED,
                    lights: Vec::new(),
                    light_order: crate::lights::LayerOrder::default(),
                    label: 0,
                    glow: crate::song::map::PadGlow::default(),
                });
                m.slices[0].with.push(m.groups.len() - 1);
                mates.push(p);
            }
            (m.groups[main].pad, mates)
        };
        g.reset();
        g.page = 0;
        // Standaard klinkt het meteen bij de eerste pad; de andere geven alleen licht.
        press(&mut g, mates[1], 10.0);
        assert_eq!((g.cursor, g.last_slice.map(|x| x.0)), (1, Some(0)));
        press(&mut g, main, 10.05);
        press(&mut g, mates[0], 10.1);
        assert_eq!((g.cursor, g.stats.wrong), (1, 0), "de rest van het akkoord gaat niet verder en is geen fout");
        // Ingesteld op 'als alle pads gedrukt zijn': het geluid komt pas bij de laatste.
        g.song.as_mut().unwrap().map.chord_play = crate::song::map::ChordPlay::All;
        g.reset();
        g.page = 0;
        press(&mut g, mates[1], 10.0);
        press(&mut g, main, 10.05);
        assert_eq!((g.cursor, g.last_slice), (0, None), "nog niet alle pads: nog geen geluid");
        press(&mut g, mates[0], 10.1);
        assert_eq!(g.cursor, 1, "samen gedrukt gaat maar één stukje verder");
        assert_eq!(g.stats.wrong, 0);
        assert_eq!(g.last_slice.map(|x| x.0), Some(0));
        // Te lang wachten op de andere pads: dan telt het niet, opnieuw samen drukken wel.
        let mut g2 = game(Mode::Song, Difficulty::Normal);
        g2.song = g.song.clone();
        g2.reset();
        g2.page = 0;
        press(&mut g2, main, 20.0);
        press(&mut g2, mates[0], 21.0);
        press(&mut g2, mates[1], 21.05);
        assert_eq!(g2.cursor, 0, "pads te ver uit elkaar zijn geen akkoord");
        press(&mut g2, main, 21.1);
        assert_eq!((g2.cursor, g2.stats.wrong), (1, 0));
        // Net te laat (meer dan 0,3 s na de eerste) is ook niet samen.
        let mut late = game(Mode::Song, Difficulty::Normal);
        late.song = g.song.clone();
        late.reset();
        late.page = 0;
        for (p, t) in [(main, 20.0), (mates[0], 20.1), (mates[1], 20.35)] {
            press(&mut late, p, t);
        }
        assert_eq!((late.cursor, late.last_slice), (0, None));
        // Snel herhalen: ook dan klinkt één pad alleen niet, samen wel.
        for stage in [false, true] {
            let mut again = game(if stage { Mode::Free } else { Mode::Song }, Difficulty::Normal);
            again.song = g.song.clone();
            again.reset();
            again.page = 0;
            again.set_stage(stage);
            for (p, t) in [(main, 20.0), (mates[0], 20.1), (mates[1], 20.2)] {
                press(&mut again, p, t);
            }
            assert_eq!((again.cursor, again.anchor.map(|a| a.0)), (1, Some(20.2)), "podium {stage}");
            press(&mut again, main, 20.6);
            assert_eq!(again.anchor.map(|a| a.0), Some(20.2), "één pad alleen herhaalt niets (podium {stage})");
            press(&mut again, mates[0], 20.65);
            press(&mut again, mates[1], 20.7);
            assert_eq!((again.cursor, again.anchor.map(|a| a.0), again.stats.wrong), (1, Some(20.7), 0), "podium {stage}");
        }
        // Spatie (tik) drukt alle pads van het akkoord.
        let mut g3 = game(Mode::Song, Difficulty::Normal);
        g3.song = g.song.clone();
        g3.reset();
        g3.page = 0;
        g3.tap(30.0);
        assert_eq!(g3.cursor, 1);
        // Podium en Vrij spelen: ook pas geluid als ze allebei gedrukt zijn.
        for stage in [true, false] {
            let mut j = game(Mode::Free, Difficulty::Normal);
            j.song = g.song.clone();
            j.reset();
            j.page = 0;
            if stage {
                j.set_stage(true);
            }
            press(&mut j, main, 40.0);
            press(&mut j, mates[0], 40.03);
            assert_eq!(j.last_slice, None, "stage {stage}");
            press(&mut j, mates[1], 40.06);
            assert_eq!(j.last_slice.map(|x| x.0), Some(0), "stage {stage}");
        }
    }

    #[test]
    fn each_press_shows_its_own_light_in_every_mode() {
        use crate::lights::{LightFx, Shape};
        for mode in [Mode::Song, Mode::Free] {
            let mut g = game(mode, Difficulty::Normal);
            let m = &mut g.song.as_mut().unwrap().map;
            // Drie stukjes achter elkaar op dezelfde pad; alleen druk 2 is rood, de rest groen.
            let grp = m.slices[0].group;
            m.slices.truncate(3);
            for s in m.slices.iter_mut() {
                s.group = grp;
            }
            m.remove_unused_groups();
            let green = LightFx::new(Shape::Glow, Rgb::new(0, 255, 0));
            m.groups[0].lights = vec![green];
            assert!(m.focus_press(1, 0));
            m.groups[0].lights = vec![LightFx::new(Shape::Glow, Rgb::RED)];
            m.unfocus_press();
            let pad = m.groups[0].pad;
            g.lights.settings.background = false;
            if mode == Mode::Song {
                g.start(0.0);
            }
            let mut seen = Vec::new();
            for k in 0..3 {
                let t = 10.0 + k as f64 * 5.0;
                press(&mut g, pad, t);
                g.lights.clear();
                let i = g.last_slice.unwrap().0;
                assert_eq!(i, k, "{mode:?}");
                g.effect_for_group(0, i, t, 1.0);
                let mut f = Frame::default();
                g.lights.render(&mut f, t + 0.1, None);
                let c = f.get(pad);
                seen.push(c.r > c.g);
            }
            assert_eq!(seen, [false, true, false], "{mode:?}");
        }
    }

    #[test]
    fn stage_is_dark_until_you_press_and_every_pad_sounds() {
        let mut g = game(Mode::Rhythm, Difficulty::Normal);
        // Een druk van ervoor en een eigen randlicht mogen vooraf niets laten branden.
        g.pad_presses[0] = 1.0;
        g.settings.edge_lights = true;
        g.settings.device_layout = true;
        let look = crate::lights::edge::EdgeLook { stops: crate::lights::fx::Stops::from_slice(&[Rgb::new(255, 0, 255)]), ..Default::default() };
        g.song.as_mut().unwrap().map.edge.set(Pad::right(5), Some(look));
        g.set_stage(true);
        let dark = |g: &mut Game, t: f64| {
            let (dev, scr) = g.render(t, 0.9);
            (0..100).filter_map(Pad::from_index).all(|p| dev.get(p).is_off() && scr.get(p).is_off())
        };
        g.update(2.0);
        assert!(dark(&mut g, 2.0), "alles uit voor de eerste druk");
        // Een pad die niet aan de beurt is: geen fout, gewoon zijn eigen stukje.
        let (first, far, far_pad) = {
            let m = &g.song.as_ref().unwrap().map;
            let first = m.slices[0].group;
            let i = (1..m.slices.len()).find(|&i| m.slices[i].group != first && m.groups[m.slices[i].group].page == g.page).unwrap();
            (first, i, m.groups[m.slices[i].group].pad)
        };
        press(&mut g, far_pad, 3.0);
        assert_eq!(g.stats.wrong, 0);
        assert_eq!(g.last_slice.map(|x| x.0), Some(far));
        assert_eq!(g.cursor, far + 1, "het liedje gaat vanaf daar verder");
        assert!(!dark(&mut g, 3.05), "na een druk brandt er licht");
        assert!(!g.render(3.05, 0.5).0.get(Pad::right(5)).is_off(), "eigen randlicht doet mee zodra je speelt");
        // Modusknoppen doen niets.
        press(&mut g, Pad::top(7), 3.1);
        assert_eq!(g.mode, Mode::Song);
        // Aan het eind geen eindscherm: het liedje staat weer vooraan klaar.
        g.cursor = g.song.as_ref().unwrap().map.slices.len() - 1;
        let last = {
            let m = &g.song.as_ref().unwrap().map;
            let grp = &m.groups[m.slices[g.cursor].group];
            (grp.page, grp.pad)
        };
        g.page = last.0;
        press(&mut g, last.1, 20.0);
        assert!(!g.finished && g.cursor == 0);
        g.page = g.song.as_ref().unwrap().map.groups[first].page;
        let p = g.song.as_ref().unwrap().map.groups[first].pad;
        press(&mut g, p, 22.0);
        assert_eq!(g.last_slice.map(|x| x.0), Some(0));
    }

    #[test]
    fn jam_hold_continues_into_the_next_pieces() {
        let mut g = game(Mode::Free, Difficulty::Normal);
        let (pad, i, d) = {
            let m = &g.song.as_ref().unwrap().map;
            let grp = m.groups.iter().position(|gr| gr.page == 0).unwrap();
            let i = m.representative_slice(grp).unwrap();
            (m.groups[grp].pad, i, m.slices[i].duration())
        };
        g.page = 0;
        g.handle(PadEvent { pad, pressed: true, velocity: 127 }, 10.0);
        assert_eq!(g.last_slice.map(|x| x.0), Some(i));
        let mut now = 10.0;
        while now < 10.0 + d.max(HOLD_DELAY) + 0.02 {
            now += 0.01;
            g.update(now);
        }
        assert_eq!(g.last_slice.map(|x| x.0), Some(i + 1), "na het stukje komt het volgende");
        g.handle(PadEvent { pad, pressed: false, velocity: 0 }, now);
        for _ in 0..500 {
            now += 0.01;
            g.update(now);
        }
        assert_eq!(g.last_slice.map(|x| x.0), Some(i + 1), "loslaten stopt");
    }

    #[test]
    fn blank_profile_plays_unplaced_pieces_by_itself() {
        let mut g = game(Mode::Song, Difficulty::Normal);
        let blank = SongMap::blank(&g.song.as_ref().unwrap().analysis, Difficulty::Normal);
        g.set_map(blank);
        // Alleen het stukje (de groep) van stukje 1 komt op een pad.
        let target = {
            let s = g.song.as_mut().unwrap();
            let grp = s.map.slices[1].group;
            assert_ne!(grp, s.map.slices[0].group, "stukje 0 en 1 horen bij verschillende groepen");
            s.map.place_group(grp, 0, Pad::grid(3, 3));
            Pad::grid(3, 3)
        };
        g.reset();
        // Een pad drukken zolang er een ongeplaatst stukje aan de beurt is: geen fout.
        press(&mut g, Pad::grid(0, 0), 10.0);
        assert_eq!(g.stats.wrong, 0);
        assert!(g.running);
        // Het eerste stukje speelt vanzelf.
        g.update(10.01);
        assert_eq!(g.cursor, 1);
        // Stukje 1 staat op een pad: wachten helpt niet, drukken wel.
        let s1 = g.song.as_ref().unwrap().map.slices[1].clone();
        g.update(10.01 + s1.start + 5.0);
        assert_eq!(g.cursor, 1);
        assert_eq!(g.page, 0);
        press(&mut g, target, 10.01 + s1.start + 5.0);
        assert_eq!(g.cursor, 2);
        // Ritme: geen doelen op stukjes zonder pad.
        let s = g.song.as_ref().unwrap();
        let targets = make_targets(&s.analysis, &s.map, Difficulty::Normal, &s.key);
        assert!(!targets.is_empty());
        for t in &targets {
            let i = s.map.slice_at_time(t.time + 0.01).unwrap();
            assert!(s.map.groups[s.map.slices[i].group].placed(), "doel op {:.2}s hoort bij een geplaatst stukje", t.time);
        }
    }

    #[test]
    fn autoplay_finishes_song() {
        let mut g = game(Mode::Song, Difficulty::Easy);
        g.autoplay = true;
        g.start(0.0);
        let mut now = 0.0;
        while !g.finished && now < 100.0 {
            g.update(now);
            let _ = g.render(now, 0.3);
            now += 1.0 / 60.0;
        }
        assert!(g.finished);
        let n = g.song.as_ref().unwrap().map.slices.len();
        assert_eq!(g.cursor, n);
        assert_eq!(g.stats.counts[Judgement::Miss as usize], 0);
        assert!((now - g.song.as_ref().unwrap().analysis.duration).abs() < 2.5, "duurde {now}s");
    }

    #[test]
    fn rhythm_mode_hits_and_misses() {
        let mut g = game(Mode::Rhythm, Difficulty::Normal);
        g.settings.lead_in = 1.0;
        assert!(g.targets.len() > 20, "{} doelen", g.targets.len());
        // Doelen staan op tellen en liggen niet te dicht op elkaar.
        for w in g.targets.windows(2) {
            assert!(w[1].time - w[0].time >= 0.24);
            assert_ne!(w[0].pad, w[1].pad);
        }
        g.start(0.0);
        let targets = g.targets.clone();
        let mut now = 0.0;
        let mut k = 0;
        while now < 12.0 {
            g.update(now);
            let t = g.song_time(now);
            // Raak de even doelen precies, laat oneven doelen schieten.
            while k < targets.len() && targets[k].time <= t {
                if k % 2 == 0 {
                    press(&mut g, targets[k].pad, now);
                }
                k += 1;
            }
            let _ = g.render(now, 0.5);
            now += 1.0 / 120.0;
        }
        let hits = g.stats.counts[0] + g.stats.counts[1];
        let misses = g.stats.counts[Judgement::Miss as usize];
        assert!(hits >= 8, "{:?}", g.stats);
        assert!(misses >= 8, "{:?}", g.stats);
        assert!((hits as i32 - misses as i32).abs() <= 2, "{:?}", g.stats);
    }

    #[test]
    fn rhythm_targets_follow_the_onsets_of_the_music() {
        let mut s = synthetic_song(120.0, 16, 22050, Difficulty::Normal);
        // Een syncope in elke maat: aanslagen op tel 1, 2½, 3 en 4 (0, 1.5, 2, 3).
        let a = &mut s.analysis;
        let bars = a.bars.clone();
        a.onsets.clear();
        for (i, &b) in bars.iter().enumerate() {
            let beat = (a.bar_end(i) - b) / 4.0;
            for x in [0.0, 1.5, 2.0, 3.0] {
                a.onsets.push((b + x * beat, 1.0));
            }
        }
        let targets = make_targets(&s.analysis, &s.map, Difficulty::Normal, &s.key);
        let a = &s.analysis;
        let mut syncopes = 0;
        let mut on_beat_2 = 0;
        for (i, &b) in a.bars.iter().enumerate().skip(1) {
            let beat = (a.bar_end(i) - b) / 4.0;
            let has = |x: f64| targets.iter().any(|t| (t.time - (b + x * beat)).abs() < 0.02);
            syncopes += has(1.5) as usize;
            on_beat_2 += has(1.0) as usize;
        }
        assert!(syncopes >= (a.bars.len() - 1) * 3 / 4, "het ritme volgt de syncope: {syncopes} van {}", a.bars.len() - 1);
        assert!(on_beat_2 * 4 <= a.bars.len(), "geen vaste tel 2 waar niets klinkt: {on_beat_2}");
        // Zelfde liedje = zelfde doelen (herkenbaar bij opnieuw spelen).
        assert_eq!(targets.len(), make_targets(&s.analysis, &s.map, Difficulty::Normal, &s.key).len());
    }

    #[test]
    fn rhythm_targets_use_the_layout() {
        let g = game(Mode::Rhythm, Difficulty::Normal);
        let s = g.song.as_ref().unwrap();
        let on_layout = g.targets.iter().filter(|t| s.map.slice_at_time(t.time + 0.01).is_some_and(|i| s.map.groups[s.map.slices[i].group].pad == t.pad)).count();
        assert!(on_layout * 2 >= g.targets.len(), "{on_layout}/{}", g.targets.len());
    }

    #[test]
    fn rhythm_lead_in_and_pause() {
        let mut g = game(Mode::Rhythm, Difficulty::Easy);
        g.settings.lead_in = 2.0;
        g.start(5.0);
        g.update(5.0);
        assert!(g.song_time(5.5) < -1.0);
        g.update(7.1);
        let t = g.song_time(7.5);
        // 7,5 s − 5 s start − 2 s aftellen = 0,5 s in het liedje.
        assert!((t - 0.5).abs() < 0.05, "{t}");
        g.toggle_pause(7.5);
        assert!(g.paused);
        let p = g.song_time(20.0);
        assert!((p - 0.5).abs() < 0.05);
        g.toggle_pause(20.0);
        g.update(20.0);
        assert!((g.song_time(21.0) - 1.5).abs() < 0.05);
    }

    #[test]
    fn top_row_controls() {
        let mut g = game(Mode::Song, Difficulty::Normal);
        press(&mut g, Pad::top(TOP_MODE_FIRST + 1), 0.0);
        assert_eq!(g.mode, Mode::Rhythm);
        press(&mut g, Pad::top(TOP_MODE_FIRST + 3), 0.0);
        assert_eq!(g.mode, Mode::Free);
        press(&mut g, Pad::top(TOP_NEXT), 0.0);
        press(&mut g, Pad::top(TOP_PREV), 0.0);
        assert_eq!(g.actions, vec![Action::NextSong, Action::PrevSong]);
        press(&mut g, Pad::top(TOP_MODE_FIRST), 0.0);
        assert_eq!(g.mode, Mode::Song);
        press(&mut g, Pad::top(TOP_PLAY), 1.0);
        assert!(g.running);
    }

    #[test]
    fn jam_plays_the_next_piece_of_a_pad_on_each_press() {
        let mut g = game(Mode::Free, Difficulty::Normal);
        // Twee stukjes op dezelfde pad.
        let (pad, first, second) = {
            let m = &mut g.song.as_mut().unwrap().map;
            let target = m.slices[1].group;
            let g0 = m.slices[0].group;
            m.slices[0].group = target;
            if !m.slices.iter().any(|s| s.group == g0) {
                m.groups[g0].page = crate::song::map::UNPLACED;
            }
            (m.groups[target].pad, m.slices[0].start, m.slices[1].start)
        };
        press(&mut g, pad, 1.0);
        assert!((g.anchor.unwrap().1 - first).abs() < 1e-9, "eerste druk: eerste stukje");
        press(&mut g, pad, 2.0);
        assert!((g.anchor.unwrap().1 - second).abs() < 1e-9, "tweede druk: het volgende stukje");
        press(&mut g, pad, 3.0);
        assert!((g.anchor.unwrap().1 - first).abs() < 1e-9, "daarna weer vooraan");
    }

    /// Handmatig: klinkt een cover met eigen drums, met elke slag op tijd, als het liedje zelf?
    /// `PADPLAY_DATA_DIR` = map met gesplitst liedje, `PADPLAY_KEY` = zijn sleutel, `PADPLAY_OUT` = map voor de wav's.
    #[test]
    #[ignore]
    fn a_real_cover_with_your_own_drums_sounds_like_the_song() {
        use crate::analysis::stems::DrumKind;
        use crate::song::kit::Kit;
        use crate::song::map::LayoutStyle;
        let (Ok(key), Ok(out)) = (std::env::var("PADPLAY_KEY"), std::env::var("PADPLAY_OUT")) else { return };
        let track = crate::song::library::Library::load().tracks.into_iter().find(|t| util::file_key(&t.path) == key).unwrap();
        let mut s = loader::load_song(&track, 44_100, Difficulty::Hard, LayoutStyle::default()).unwrap();
        assert_eq!(s.key, key);
        let st = loader::compute_stems(&key, &s.buffer, s.rate);
        let own = s.map.kit.take().filter(|k| !k.pads.is_empty());
        let kit = own.unwrap_or_else(|| {
            let mut kit = Kit { zone: Zone::Free, rest: true, whole: true, melody_only: true, ..Kit::default() };
            for (x, kind) in [DrumKind::Kick, DrumKind::Snare, DrumKind::HiHat].into_iter().enumerate() {
                let v = st.heard(s.analysis.duration).main_voice(kind);
                kit.add_drum(kind, Pad::grid(x as u8, 7), v.as_ref(), &st.hits);
            }
            kit
        });
        let (from, to) = kit.pads.iter().filter_map(|p| p.span).fold((60.0, 90.0), |a, b| if a == (60.0, 90.0) { b } else { (a.0.min(b.0), a.1.max(b.1)) });
        println!("{:?} in {from:.1}..{to:.1}, {} slagen", kit.pads.iter().map(|p| (&p.name, p.gain, p.span)).collect::<Vec<_>>(), kit.hits.len());
        s.map.kit = Some(kit);
        s.stems = Some(st);
        s.prepare_drums();
        let gone = s.stems.as_ref().unwrap().with_rest.as_ref().map_or(0, |r| r.0.hits.len());
        let (rate, song, back, hits) = (s.rate, s.buffer.clone(), s.backing().unwrap().clone(), s.map.kit.as_ref().unwrap().hits.clone());
        let mut kinds = [0; 3];
        for h in hits.iter().filter(|h| (from..to).contains(&h.time)) {
            kinds[match s.real_hit(h.pad, h.time) {
                Real::Piece(_) => 0,
                Real::InSong => 1,
                Real::Own => 2,
            }] += 1;
        }
        println!("{gone} klappen uit het liedje; in dit stuk echte klap, al in het liedje, eigen klank: {kinds:?}");
        let mut g = Game::new(None);
        g.song = Some(s);
        let cover = g.cover_sound(from, to).unwrap();
        let at = |t: f64| (t * f64::from(rate)) as usize * 2;
        let (song, back) = (&song[at(from)..at(to)], &back[at(from)..at(to)]);
        let db = |x: &mut dyn Iterator<Item = f32>| {
            let (mut n, mut e) = (0usize, 0.0f64);
            x.for_each(|v| (n, e) = (n + 1, e + f64::from(v * v)));
            10.0 * (e / n as f64).log10()
        };
        let level = db(&mut song.iter().copied());
        for (name, x) in [("cover", &cover[..]), ("zonder-jouw-drums", back)] {
            let diff = db(&mut x.iter().zip(song).skip(2000).map(|(a, b)| a - b));
            println!("{name}: {:+.2} dB hard, verschil met het liedje {:.1} dB", db(&mut x.iter().copied()) - level, diff - level);
        }
        for (name, x) in [("liedje", song), ("cover", &cover[..]), ("zonder-jouw-drums", back)] {
            crate::audio::engine::write_wav(&std::path::Path::new(&out).join(format!("{key}-{name}.wav")), rate, x).unwrap();
        }
    }

    /// Handmatig: een echte cover uit de datamap (PADPLAY_MAP=pad naar map-json) in Meespelen;
    /// elke pad met randlicht indrukken en tellen hoeveel randknoppen er op de Launchpad branden.
    #[test]
    #[ignore]
    fn real_cover_edge_lights_while_playing() {
        let Ok(path) = std::env::var("PADPLAY_MAP") else { return };
        let text = std::fs::read_to_string(path).unwrap();
        let v: serde_json::Value = serde_json::from_str(&text).unwrap();
        let v = v.get("map").cloned().unwrap_or(v);
        let map: crate::song::map::SongMap = serde_json::from_value(v).unwrap();
        let mut g = game(Mode::Song, Difficulty::Normal);
        g.song.as_mut().unwrap().map = map.clone();
        crate::lights::drawing::register_all(&map.drawings);
        let mut t = 100.0;
        for (gi, grp) in map.groups.iter().enumerate() {
            if grp.page != 0 || grp.lights.is_empty() {
                continue;
            }
            g.lights = crate::lights::LightEngine::default();
            g.effect_for_group(gi, usize::MAX, t, 1.0);
            let mut best = 0;
            for k in 0..30 {
                let at = t + k as f64 * 0.05;
                let (dev, scr) = g.render(at, 0.5);
                let fx = std::mem::take(&mut g.lights);
                let (base, _) = g.render(at, 0.5);
                g.lights = fx;
                let lit = |f: &Frame| (0..8u8).filter(|&i| f.get(Pad::top(i)) != base.get(Pad::top(i)) || f.get(Pad::right(i)) != base.get(Pad::right(i))).count();
                best = best.max(lit(&dev) * 100 + lit(&scr));
            }
            let edgey = grp.lights.iter().any(|l| l.shape == crate::lights::fx::Shape::Edge || l.spill);
            println!("groep {gi} pad {:?} lagen {} randvorm {edgey}: rand op Launchpad {} / scherm {}", grp.pad, grp.lights.len(), best / 100, best % 100);
            t += 10.0;
        }
    }

    #[test]
    fn own_edge_light_shows_on_the_launchpad_while_playing() {
        let mut g = game(Mode::Song, Difficulty::Normal);
        assert!(!g.settings.edge_lights, "automatische versiering standaard uit");
        let look = crate::lights::edge::EdgeLook { stops: crate::lights::fx::Stops::from_slice(&[Rgb::new(255, 0, 255)]), ..Default::default() };
        g.song.as_mut().unwrap().map.edge.set(Pad::right(5), Some(look));
        let (dev, _) = g.render(1.0, 0.5);
        let c = dev.get(Pad::right(5));
        assert!(c.r > 150 && c.b > 150 && c.g < 60, "eigen randlicht op de Launchpad: {c:?}");
    }

    #[test]
    fn a_pad_color_that_shows_after_a_press_lights_up_on_an_empty_launchpad() {
        use crate::song::map::{PadGlow, PadShow};
        let mut g = game(Mode::Free, Difficulty::Normal);
        assert!(!g.settings.device_layout, "lege Launchpad");
        let (pad, gi) = {
            let m = &mut g.song.as_mut().unwrap().map;
            let gi = m.groups.iter().position(|x| x.placed() && x.page == 0).unwrap();
            m.groups[gi].color = Rgb::new(0, 0, 255);
            m.groups[gi].lights.clear();
            m.groups[gi].glow = PadGlow { show: PadShow::Press, stay: 1.0, fade: 0.0, ..PadGlow::default() };
            (m.groups[gi].pad, gi)
        };
        let (dev, _) = g.render(0.5, 0.0);
        assert!(dev.get(pad).is_off(), "voor de druk donker, ook al heeft hij een eigen kleur");
        press(&mut g, pad, 1.0);
        g.lights = Default::default();
        let (dev, _) = g.render(1.5, 0.0);
        assert!(dev.get(pad).b > 200, "na de druk fel in de padkleur: {:?}", dev.get(pad));
        let (dev, _) = g.render(2.2, 0.0);
        assert!(dev.get(pad).is_off(), "na 1 seconde weer uit");
        // Nooit: ook geen eigen kleur meer op de lege Launchpad.
        g.song.as_mut().unwrap().map.groups[gi].glow.show = PadShow::Off;
        let (dev, _) = g.render(1.5, 0.0);
        assert!(dev.get(pad).is_off());
    }

    #[test]
    fn jam_looper_via_right_column() {
        let mut g = game(Mode::Free, Difficulty::Normal);
        let pad = g.song.as_ref().unwrap().map.groups[0].pad;
        // Standaard: rechterkolom 1 = loop 1.
        press(&mut g, Pad::right(0), 1.0);
        assert_eq!(g.looper.tracks[0].state, LoopState::Recording);
        press(&mut g, pad, 1.0);
        press(&mut g, Pad::right(0), 3.0);
        assert_eq!(g.looper.tracks[0].state, LoopState::Playing);
        g.last_slice = None;
        let mut t = 3.0;
        while t < 5.2 {
            g.update(t);
            t += 1.0 / 60.0;
        }
        assert!(g.last_slice.is_some(), "loop speelt het stukje opnieuw");
        // Randlicht uit (standaard): de bedieningsknoppen houden hun kleur op de Launchpad (loop 1
        // groen), maar de VU-meter en het logo blijven uit.
        g.lights.settings.logo_pulse = true;
        let (dev, screen) = g.render(t, 0.9);
        let c = dev.get(Pad::right(0));
        assert!(c.g > c.r && c.g > 100, "{c:?}");
        assert_eq!(dev.get(Pad::new(9, 9)), Rgb::BLACK, "logo uit");
        let c = screen.get(Pad::right(0));
        assert!(c.g > c.r && c.g > 100, "{c:?}");
        // Randlicht aan: ook op de Launchpad groen.
        g.settings.edge_lights = true;
        let (dev, _) = g.render(t, 0.0);
        let c = dev.get(Pad::right(0));
        assert!(c.g > c.r && c.g > 100, "{c:?}");
    }

    /// Alleen een deel van het liedje: het begint en eindigt daar, ook op het Podium.
    #[test]
    fn only_the_chosen_part_plays() {
        let mut g = game(Mode::Song, Difficulty::Normal);
        let (from, to) = {
            let m = &mut g.song.as_mut().unwrap().map;
            let part = (m.slices[4].start, m.slices[8].end);
            m.part = Some(part);
            part
        };
        g.set_stage(true);
        assert_eq!((g.cursor, g.song_time(0.0)), (4, from));
        let mut now = 10.0;
        for round in 0..2 {
            for i in 4..=8 {
                assert_eq!(g.cursor, i, "ronde {round}");
                let pad = next_pad(&g);
                press(&mut g, pad, now);
                g.update(now);
                let (a, b) = g.song.as_ref().unwrap().map.span(i);
                assert!((g.song_time(now) - a).abs() < 1e-9);
                now += b - a;
            }
            assert!((g.song_time(now) - to).abs() < 1e-6);
            assert_eq!((g.cursor, g.running), (4, false));
            now += 3.0;
        }
        // Een pad die buiten het deel nog een stukje heeft, speelt toch een stukje in het deel.
        g.reset();
        for p in Pad::all_grid() {
            g.reset();
            press(&mut g, p, now);
            assert!(g.last_slice.is_none_or(|(i, _)| (4..=8).contains(&i)));
            now += 1.0;
        }
    }

    /// Alleen drums, verder geen pads: de eerste klap start het deel, en na afloop kan het opnieuw.
    #[test]
    fn a_drum_starts_a_cover_without_other_pads() {
        let mut g = game(Mode::Song, Difficulty::Normal);
        let drum = Pad::grid(7, 7);
        let (from, to) = {
            let m = &mut g.song.as_mut().unwrap().map;
            for x in &mut m.groups {
                x.page = crate::song::map::UNPLACED;
            }
            m.kit = Some(Kit { zone: Zone::Free, pads: vec![KitPad { pad: drum, ..Default::default() }], ..Default::default() });
            let part = (m.slices[3].start, m.slices[6].end);
            m.part = Some(part);
            part
        };
        g.set_stage(true);
        g.update(1.0);
        assert!(!g.running, "wacht op de eerste klap");
        for start in [2.0, 2.0 + (to - from) + 1.0] {
            press(&mut g, drum, start);
            assert!((g.song_time(start) - from).abs() < 1e-9);
            let mut now = start;
            while now < start + (to - from) - 0.05 {
                now += 0.01;
                g.update(now);
                if ((now - start) * 100.0) as i64 % 40 == 0 {
                    press(&mut g, drum, now);
                }
                assert!((g.song_time(now) - (from + now - start)).abs() < 0.06, "{now}");
            }
            g.update(start + (to - from) + 0.5);
            assert!(!g.running);
        }
    }

    /// Op het Podium: een klap die in het liedje zit klinkt als die klap zelf, een klap die het liedje al
    /// speelt klinkt niet dubbel, en ertussen klinkt de eigen klank van de pad.
    #[test]
    fn your_press_plays_the_real_hit_of_the_song() {
        use crate::analysis::stems::DrumKind;
        let mut g = game(Mode::Song, Difficulty::Normal);
        let (t, drum) = {
            let s = g.song.as_mut().unwrap();
            let st = loader::compute_stems("geen-echt-liedje", &s.buffer, s.rate);
            let drum = s.map.drum_spots(1)[0];
            // Twee kicks in hetzelfde stukje van het liedje: de eerste speel jij, de tweede niet.
            let kicks: Vec<f64> = st.hits.iter().filter(|h| h.kind == DrumKind::Kick && h.strength > 0.3).map(|h| h.time).collect();
            let sl = s.map.slices.iter().map(|x| (x.start, x.end));
            let t = kicks.windows(2).find(|w| w[1] - w[0] > 0.4 && sl.clone().any(|(a, b)| a <= w[0] && w[1] + 0.05 < b)).map(|w| (w[0], w[1]));
            let t = t.unwrap_or((kicks[4], kicks[5]));
            let pad = KitPad { pad: drum, kind: DrumKind::Kick, source: KitSource::Stem { start: 1.0, end: 1.2 }, ..Default::default() };
            s.map.kit = Some(Kit {
                zone: Zone::Free,
                pads: vec![pad],
                hits: vec![KitHit { time: t.0, pad: 0, strength: 1.0, raw: Some(t.0), free: false }],
                rest: true,
                melody_only: true,
                ..Default::default()
            });
            s.stems = Some(st);
            s.prepare_drums();
            (t, 0)
        };
        g.session = Some((0.0, Vec::new()));
        let mut sound = |at: Option<f64>, mine: bool| {
            g.play_kit_press(drum, 0.9, at, mine);
            g.session.as_mut().unwrap().1.pop().map(|e| match e {
                OfflineEvent::Play(_, o) => (o.slot, o.start, o.gain),
                OfflineEvent::StopAll(_) => unreachable!(),
            })
        };
        let own = sound(None, true).unwrap();
        let real = sound(Some(t.0 + 0.03), true).unwrap();
        assert_eq!((real.0, real.2), (SLOT_KIT, 1.0));
        assert!((real.1 as f64 / 22_050.0 - t.0).abs() < 0.013, "precies deze klap, van het begin af");
        assert_ne!(real.1, own.1);
        assert_eq!(sound(Some(t.0), false), None, "PadPlay speelt hem al");
        assert_eq!(sound(Some(t.1 + 0.02), true), None, "het liedje speelt hem al");
        assert_eq!(sound(Some((t.0 + t.1) / 2.0), true), Some(own));

        // De hele kick eruit: elke druk klinkt hetzelfde, ook waar het liedje hem anders zelf speelde.
        let s = g.song.as_mut().unwrap();
        s.map.kit.as_mut().unwrap().whole = true;
        s.prepare_drums();
        let whole = &s.stems.as_ref().unwrap().with_rest.as_ref().unwrap().0;
        assert!(whole.hits.is_empty() && whole.all_of(DrumKind::Kick, 0.0) && !whole.all_of(DrumKind::Snare, 0.0));
        let mut sound = |at: Option<f64>, mine: bool| {
            g.play_kit_press(drum, 0.9, at, mine);
            g.session.as_mut().unwrap().1.pop().map(|e| if let OfflineEvent::Play(_, o) = e { (o.slot, o.start, o.gain) } else { unreachable!() })
        };
        assert_eq!((sound(Some(t.0), true), sound(Some(t.1 + 0.02), true)), (Some(own), Some(own)));
        assert_eq!((sound(Some(t.0), false), sound(Some(t.1 + 0.02), false)), (None, Some(own)), "PadPlay speelt de eerste zelf al");
        g.song.as_mut().unwrap().map.kit.as_mut().unwrap().whole = false;
        g.song.as_mut().unwrap().prepare_drums();

        // Bij Samples bijgeknipt: overal waar jij of PadPlay hem speelt klinkt dat, en nooit dubbel.
        let made = crate::samples::SamplePad { start: 1.05, end: 1.1, times: vec![1.0], gain: 0.5, ..crate::samples::SamplePad::blank() };
        let s = g.song.as_mut().unwrap();
        s.cuts = vec![crate::song::cuts::Cut { name: s.map.kit.as_ref().unwrap().pads[0].name.clone(), ..crate::song::cuts::Cut::new(&made, DrumKind::Kick, None) }];
        s.samples = vec![Some(crate::audio::SongBuffer::new(vec![0.1; 200]))];
        let (o, shift) = g.kit_hit(drum, t.0, 0.9).unwrap();
        assert_eq!((o.slot, o.start, o.gain, shift), (SLOT_USER, 0, 0.5, 0.0));
        let mut sound = |at: Option<f64>, mine: bool| {
            g.play_kit_press(drum, 0.9, at, mine);
            g.session.as_mut().unwrap().1.pop().map(|e| if let OfflineEvent::Play(_, o) = e { o.slot } else { unreachable!() })
        };
        assert_eq!((sound(None, true), sound(Some(t.0), true)), (Some(SLOT_USER), Some(SLOT_USER)));
        assert_eq!((sound(Some(t.0), false), sound(Some(t.1 + 0.02), true)), (None, None));
    }

    /// PadPlay speelt de drums op het Podium elke ronde mee, ook in het laatste stukje.
    #[test]
    fn own_drums_play_along_every_round() {
        let mut g = game(Mode::Song, Difficulty::Normal);
        let want = {
            let s = g.song.as_mut().unwrap();
            let kit = Kit {
                zone: Zone::Free,
                pads: vec![KitPad { pad: s.map.drum_spots(1)[0], ..Default::default() }],
                hits: (0..200).map(|i| KitHit { time: 0.1 + i as f64 * 0.5, pad: 0, strength: 0.8, raw: Some(0.0), free: false }).collect(),
                auto_drums: true,
                ..Default::default()
            };
            let (a, b) = (s.map.slices[2].start, s.map.slices[4].end);
            let n = kit.hits.iter().filter(|h| h.time >= a && h.time < b).count();
            s.map.kit = Some(kit);
            s.map.part = Some((a, b));
            n
        };
        g.set_stage(true);
        let mut now = 5.0;
        for _ in 0..2 {
            g.start_session(now);
            for i in 2..=4 {
                let pad = next_pad(&g);
                press(&mut g, pad, now);
                let len = g.song.as_ref().map(|s| s.map.slices[i].duration()).unwrap();
                let end = now + len;
                while now < end - 0.004 {
                    g.update(now);
                    now += 0.008;
                }
                now = end;
                g.update(now);
            }
            let before = g.kit_judged.iter().filter(|j| **j).count();
            assert!(before >= want, "{before} van {want}");
            now += 2.0;
        }
    }

    /// Op dezelfde pad ligt verderop in het liedje een andere drum; opnieuw beginnen legt de eerste terug.
    #[test]
    fn the_stage_switches_drum_sets_along_with_the_song() {
        use crate::song::kit::DrumSet;
        let mut g = game(Mode::Song, Difficulty::Normal);
        let (drum, turn) = {
            let s = g.song.as_mut().unwrap();
            let (pad, turn, end) = (s.map.drum_spots(1)[0], s.map.slices[2].start, s.analysis.duration);
            let set = |name: &str, from, to| DrumSet { name: name.into(), from, to };
            let hit = |time, pad| KitHit { time, pad, strength: 0.8, raw: Some(0.0), free: false };
            s.map.kit = Some(Kit {
                zone: Zone::Free,
                pads: vec![KitPad { pad, span: Some((0.0, turn)), ..Default::default() }, KitPad { pad, span: Some((turn, end)), set: 1, ..Default::default() }],
                hits: vec![hit(s.map.slices[1].start + 0.1, 0), hit(turn + 0.3, 1)],
                sets: vec![set("Drumset 1", 0.0, turn), set("Drumset 2", turn, end)],
                ..Default::default()
            });
            s.map.make_room(pad, None);
            (pad, turn)
        };
        g.set_stage(true);
        let mut now = 5.0;
        for round in 1..=2 {
            g.start(now);
            let mut struck = [false; 2];
            for i in 0..=3 {
                let pad = next_pad(&g);
                press(&mut g, pad, now);
                let end = now + g.song.as_ref().map(|s| s.map.slices[i].duration()).unwrap();
                while now < end - 0.004 {
                    g.update(now);
                    let t = g.song_time(now);
                    let k = g.song.as_ref().unwrap().map.kit_pad_at(drum).unwrap();
                    assert!(k == usize::from(t >= turn) || (t - turn).abs() < 0.13, "ronde {round}: drum {k} op {t}");
                    let due = g.kit().unwrap().hits[k].time;
                    if !struck[k] && t >= due {
                        press(&mut g, drum, now);
                        struck[k] = true;
                    }
                    now += 0.008;
                }
                now = end;
                g.update(now);
            }
            assert_eq!((struck, g.drum_stats), ([true; 2], (2, 0)), "ronde {round}");
            now += 2.0;
        }
    }

    #[test]
    fn kit_pads_play_and_guide() {
        let mut g = game(Mode::Song, Difficulty::Normal);
        {
            let s = g.song.as_mut().unwrap();
            let kit = Kit {
                zone: Zone::BottomLeft,
                pads: vec![KitPad { pad: Pad::grid(0, 7), ..Default::default() }],
                hits: (0..20).map(|i| KitHit { time: 0.5 + i as f64 * 0.5, pad: 0, strength: 0.8, raw: None, free: false }).collect(),
                ..Default::default()
            };
            s.map = crate::song::map::generate_with(&s.analysis, Difficulty::Normal, crate::song::LayoutStyle::Patterns, Some(kit));
        }
        g.reset();
        // Spelen tot vlak voor de tweede klap; die licht dan op.
        let slices = g.song.as_ref().unwrap().map.slices.clone();
        let mut now = 0.0;
        for sl in slices.iter().take(3) {
            now = 10.0 + sl.start;
            let pad = next_pad(&g);
            press(&mut g, pad, now);
            g.update(now);
        }
        let up = g.upcoming_kit(now);
        assert!(!up.is_empty(), "komende drumklap zichtbaar");
        // Op tijd de drumpad raken telt als geraakt.
        let t = g.song_time(now);
        let next_hit = g.kit().unwrap().hits.iter().find(|h| h.time >= t).unwrap().time;
        press(&mut g, Pad::grid(0, 7), now + (next_hit - t));
        assert_eq!(g.drum_stats.0, 1);
        // Een lege plek in de drumzone is geen fout.
        let wrong_before = g.stats.wrong;
        press(&mut g, Pad::grid(3, 4), now);
        assert_eq!(g.stats.wrong, wrong_before);
    }

    #[test]
    fn start_from_section() {
        let mut g = game(Mode::Song, Difficulty::Normal);
        let s = g.song.as_ref().unwrap();
        let sec = s.analysis.sections.len() - 1;
        let first = s.map.first_slice_of_section(sec).unwrap();
        g.start_from(sec, 0.0);
        assert_eq!(g.cursor, first);
        let pad = next_pad(&g);
        g.page = g.next_page().unwrap();
        press(&mut g, pad, 1.0);
        assert_eq!(g.cursor, first + 1);
    }

    #[test]
    fn free_mode_and_follow_render() {
        let mut g = game(Mode::Free, Difficulty::Normal);
        let s = g.song.as_ref().unwrap();
        let pad = s.map.groups[0].pad;
        press(&mut g, pad, 1.0);
        assert!(g.last_slice.is_some());
        let (dev, _) = g.render(1.05, 0.5);
        assert!(!dev.get(pad).is_off());
        // Volgmodus: scherm toont de volgende pad, Launchpad niet per se.
        g.set_mode(Mode::Follow);
        let next = next_pad(&g);
        let (_, screen) = g.render(2.0, 0.0);
        assert!(screen.get(next).max_channel() > 100, "volgende pad moet fel zijn op het scherm");
        // Bovenrij is altijd verlicht.
        assert!(!screen.get(Pad::top(TOP_PLAY)).is_off());
    }

    #[test]
    fn launchpad_hints_fade_and_switch_off() {
        assert!(fade_level(2.0, 1.0) < 0.1, "ver weg = donker");
        assert!(fade_level(0.5, 1.0) > fade_level(0.9, 1.0), "steeds lichter");
        assert_eq!(fade_level(0.0, 1.0), 1.0, "op het moment = felst");
        let mut g = game(Mode::Song, Difficulty::Normal);
        // Twee drukken op tempo, zodat er een verwacht moment is.
        let slices = g.song.as_ref().unwrap().map.slices.clone();
        for sl in slices.iter().take(2) {
            let pad = next_pad(&g);
            press(&mut g, pad, 10.0 + sl.start);
        }
        let next = next_pad(&g);
        let exp = g.expected_time(g.cursor).unwrap();
        let far = g.render(exp - 0.9, 0.0).0.get(next).max_channel();
        let near = g.render(exp - 0.05, 0.0).0.get(next).max_channel();
        assert!(near > far, "van donker naar licht: {far} -> {near}");
        assert!(near > 200);
        // Hulp op de Launchpad uit: alleen het scherm wijst aan.
        g.settings.pad_hints = false;
        let (dev, screen) = g.render(exp - 0.05, 0.0);
        assert!(dev.get(next).max_channel() < 80, "Launchpad wijst niets aan");
        assert!(screen.get(next).max_channel() > 200, "scherm wel");
    }

    #[test]
    fn empty_launchpad_shows_only_the_coming_pad() {
        let mut g = game(Mode::Song, Difficulty::Normal);
        g.settings.show_next_next = false;
        let slices = g.song.as_ref().unwrap().map.slices.clone();
        for sl in slices.iter().take(2) {
            let pad = next_pad(&g);
            press(&mut g, pad, 10.0 + sl.start);
        }
        let next = next_pad(&g);
        let exp = g.expected_time(g.cursor).unwrap();
        let lit = |f: &Frame| Pad::all_grid().filter(|p| *p != next && !f.get(*p).is_off()).count();
        for mode in [Mode::Song, Mode::Follow] {
            g.mode = mode;
            // Ver weg: zwak; vlak ervoor: fel. De rest van de Launchpad blijft leeg.
            let far = g.render(exp - 1.0, 0.0).0.get(next).max_channel();
            let (dev, screen) = g.render(exp - 0.03, 0.0);
            assert!(dev.get(next).max_channel() > 200 && far < 120, "{mode:?}: {far} -> {}", dev.get(next).max_channel());
            assert!(lit(&screen) > 6, "{mode:?}: het scherm toont de hele indeling");
            assert!(lit(&dev) * 3 < lit(&screen), "{mode:?}: Launchpad leeg ({} van {})", lit(&dev), lit(&screen));
            // Met "indeling op de Launchpad" branden de andere pads weer zwak.
            g.settings.device_layout = true;
            assert!(lit(&g.render(exp - 0.03, 0.0).0) > lit(&dev));
            g.settings.device_layout = false;
        }
    }

    #[test]
    fn practice_loop_repeats_section() {
        let mut g = game(Mode::Song, Difficulty::Normal);
        let n_sections = g.song.as_ref().unwrap().analysis.sections.len();
        assert!(n_sections >= 2, "testliedje heeft meerdere delen");
        let sec = 1;
        g.start_from(sec, 0.0);
        g.loop_section = true;
        let first = g.song.as_ref().unwrap().map.first_slice_of_section(sec).unwrap();
        assert_eq!(g.cursor, first);
        let in_sec = g.song.as_ref().unwrap().map.slices.iter().filter(|s| s.section == sec).count();
        // Het hele deel spelen, en daarna nog één keer: we zijn weer aan het begin van het deel.
        let mut now = 1.0;
        for _ in 0..in_sec {
            let pad = next_pad(&g);
            press(&mut g, pad, now);
            now += 1.0;
        }
        assert_eq!(g.cursor, first, "terug naar het begin van het deel");
        assert!(!g.finished);
        // Herhalen uit: gewoon doorgaan na het deel.
        g.loop_section = false;
        for _ in 0..in_sec {
            let pad = next_pad(&g);
            press(&mut g, pad, now);
            now += 1.0;
        }
        let s = g.song.as_ref().unwrap();
        assert!(g.finished || s.map.slices[g.cursor].section != sec, "na het deel verder");
    }
}
