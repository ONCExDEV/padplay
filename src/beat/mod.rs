//! Beat maken: een kleine, makkelijke "FL Studio" met 8 sporen × 16 stappen, 8 patronen die je
//! achter elkaar kunt zetten, drums en instrumenten (ingebouwd of uit een SoundFont).
//!
//! Alles krijgt de klok (`now`, s) mee, zodat de sequencer zonder geluidskaart te testen is.

pub mod pads;

use crate::audio::SongBuffer;
use crate::audio::drums::DrumSound;
use crate::audio::engine::{GROUP_BEAT, GROUP_BEAT_HATS, MixCore, PlayOpts};
use crate::audio::fx::{MasterFx, TrackFx};
use crate::audio::instruments::{NoteCache, SoundBank, Synth};
use crate::smf;
use crate::device::Rgb;
use crate::util;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

pub use crate::audio::instruments::Sound;

pub const STEPS: usize = 16;
pub const TRACKS: usize = 8;
pub const PATTERNS: usize = 8;

/// Kleuren van de sporen (rustig, goed te onderscheiden op de Launchpad).
pub const TRACK_COLORS: [Rgb; TRACKS] = [
    Rgb::new(255, 70, 60),
    Rgb::new(255, 160, 40),
    Rgb::new(255, 225, 60),
    Rgb::new(90, 220, 110),
    Rgb::new(40, 210, 200),
    Rgb::new(70, 140, 255),
    Rgb::new(160, 100, 255),
    Rgb::new(255, 90, 190),
];

pub fn pattern_name(i: usize) -> String {
    ((b'A' + (i % 26) as u8) as char).to_string()
}

/// Eén noot of klap in een patroon.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Hit {
    pub step: u8,
    pub note: u8,
    /// Lengte in stappen (1 = een zestiende).
    pub len: u8,
    #[serde(default)]
    pub accent: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Pattern {
    /// Per spoor de noten.
    pub lanes: Vec<Vec<Hit>>,
}

impl Default for Pattern {
    fn default() -> Self {
        Self { lanes: vec![Vec::new(); TRACKS] }
    }
}

impl Pattern {
    pub fn is_empty(&self) -> bool {
        self.lanes.iter().all(|l| l.is_empty())
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Track {
    pub name: String,
    pub sound: Sound,
    pub color: Rgb,
    pub volume: f32,
    pub mute: bool,
    pub solo: bool,
    /// Octaaf verschuiven voor het toetsenbord (−2..2).
    pub octave: i8,
    /// Drumstel uit een SoundFont: welke drum (General-MIDI-noot).
    pub drum_note: u8,
    /// Effecten van dit spoor (filter, drive, links/rechts, echo, galm).
    pub fx: TrackFx,
}

impl Default for Track {
    fn default() -> Self {
        Self { name: "Kick".into(), sound: Sound::drum(DrumSound::Kick), color: TRACK_COLORS[0], volume: 0.8, mute: false, solo: false, octave: 0, drum_note: 36, fx: TrackFx::default() }
    }
}

impl Track {
    pub fn new(sound: Sound, color: Rgb) -> Self {
        Self { name: sound.name(), sound, color, ..Default::default() }
    }

    /// Laagste noot van het toetsenbord (C + grondtoon van de toonladder).
    pub fn base_note(&self, root: u8) -> u8 {
        let base = self.sound.default_note() as i32 / 12 * 12 + root as i32 % 12 + self.octave as i32 * 12;
        base.clamp(12, 96) as u8
    }

    /// Noot voor een stap of drumpad: de drum bij een drumstel, anders de grondtoon.
    pub fn pad_note(&self, root: u8) -> u8 {
        match &self.sound {
            Sound::Drum { .. } => 60,
            s if s.is_drum() => self.drum_note,
            _ => self.base_note(root),
        }
    }
}

/// Drums in een General-MIDI-drumstel (SoundFont): (noot, naam).
pub const GM_DRUMS: [(u8, &str); 24] = [
    (36, "Kick"),
    (35, "Kick 2"),
    (38, "Snare"),
    (40, "Snare 2"),
    (37, "Rimshot"),
    (39, "Clap"),
    (42, "Hi-hat dicht"),
    (44, "Hi-hat pedaal"),
    (46, "Hi-hat open"),
    (41, "Tom laag"),
    (45, "Tom midden"),
    (48, "Tom hoog"),
    (49, "Crash"),
    (57, "Crash 2"),
    (51, "Ride"),
    (53, "Ride-bel"),
    (54, "Tamboerijn"),
    (56, "Koebel"),
    (60, "Bongo hoog"),
    (61, "Bongo laag"),
    (63, "Conga open"),
    (70, "Maracas"),
    (75, "Claves"),
    (76, "Houtblok"),
];

pub fn gm_drum_name(n: u8) -> String {
    GM_DRUMS.iter().find(|d| d.0 == n).map(|d| d.1.to_string()).unwrap_or_else(|| format!("Noot {n}"))
}

/// Toonladder voor het toetsenbord.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub enum Scale {
    #[default]
    Minor,
    Major,
    PentaMinor,
    PentaMajor,
    Blues,
    Chromatic,
}

impl Scale {
    pub const ALL: [Scale; 6] = [Scale::Minor, Scale::Major, Scale::PentaMinor, Scale::PentaMajor, Scale::Blues, Scale::Chromatic];

    pub fn name(self) -> &'static str {
        match self {
            Scale::Minor => "Mineur",
            Scale::Major => "Majeur",
            Scale::PentaMinor => "Pentatonisch mineur",
            Scale::PentaMajor => "Pentatonisch majeur",
            Scale::Blues => "Blues",
            Scale::Chromatic => "Alle tonen",
        }
    }

    pub fn intervals(self) -> &'static [u8] {
        match self {
            Scale::Minor => &[0, 2, 3, 5, 7, 8, 10],
            Scale::Major => &[0, 2, 4, 5, 7, 9, 11],
            Scale::PentaMinor => &[0, 3, 5, 7, 10],
            Scale::PentaMajor => &[0, 2, 4, 7, 9],
            Scale::Blues => &[0, 3, 5, 6, 7, 10],
            Scale::Chromatic => &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11],
        }
    }

    /// Hoeveel toonladdertonen een rij hoger ligt (ongeveer een kwart, zoals op de Launchpad).
    pub fn row_step(self) -> usize {
        match self {
            Scale::Chromatic => 5,
            Scale::PentaMinor | Scale::PentaMajor => 2,
            _ => 3,
        }
    }

    /// Noot op toonladderpositie `degree` vanaf `base`.
    pub fn note(self, base: u8, degree: usize) -> u8 {
        let iv = self.intervals();
        let oct = degree / iv.len();
        (base as usize + oct * 12 + iv[degree % iv.len()] as usize).min(127) as u8
    }

    pub fn contains(self, root: u8, note: u8) -> bool {
        self.intervals().contains(&(((note as i32 - root as i32).rem_euclid(12)) as u8))
    }
}

pub const NOTE_NAMES: [&str; 12] = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];

pub fn note_name(n: u8) -> String {
    format!("{}{}", NOTE_NAMES[n as usize % 12], n as i32 / 12 - 1)
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct BeatProject {
    pub name: String,
    pub bpm: f32,
    /// 0..0,5: hoeveel de even zestienden later komen.
    pub swing: f32,
    pub tracks: Vec<Track>,
    pub patterns: Vec<Pattern>,
    /// Patroon dat je bewerkt (en dat speelt als "achter elkaar" uit staat).
    pub current: usize,
    /// Patronen achter elkaar (song-modus).
    pub chain: Vec<usize>,
    pub chain_on: bool,
    pub scale: Scale,
    /// Grondtoon 0..11 (0 = C).
    pub root: u8,
    pub metronome: bool,
    /// Gedeelde echo en galm.
    pub fx: MasterFx,
}

impl Default for BeatProject {
    fn default() -> Self {
        Self::new("Mijn beat")
    }
}

impl BeatProject {
    pub fn new(name: &str) -> Self {
        let sounds = [
            Sound::drum(DrumSound::Kick),
            Sound::drum(DrumSound::Snare),
            Sound::drum(DrumSound::Clap),
            Sound::drum(DrumSound::HatClosed),
            Sound::drum(DrumSound::HatOpen),
            Sound::Synth(Synth::Bass),
            Sound::Synth(Synth::EPiano),
            Sound::Synth(Synth::Lead),
        ];
        Self {
            name: name.to_string(),
            bpm: 95.0,
            swing: 0.0,
            tracks: sounds.into_iter().enumerate().map(|(i, s)| Track::new(s, TRACK_COLORS[i])).collect(),
            patterns: vec![Pattern::default(); PATTERNS],
            current: 0,
            chain: Vec::new(),
            chain_on: false,
            scale: Scale::Minor,
            root: 0,
            metronome: false,
            fx: MasterFx::default(),
        }
    }

    /// Na het laden: altijd 8 sporen en 8 patronen, ook in oude of kapotte bestanden.
    pub fn normalize(&mut self) {
        while self.tracks.len() < TRACKS {
            let i = self.tracks.len();
            self.tracks.push(Track::new(Sound::drum(DrumSound::Rim), TRACK_COLORS[i]));
        }
        self.tracks.truncate(TRACKS);
        self.patterns.resize(PATTERNS, Pattern::default());
        for p in &mut self.patterns {
            p.lanes.resize(TRACKS, Vec::new());
            for lane in &mut p.lanes {
                lane.retain(|h| (h.step as usize) < STEPS);
                for h in lane.iter_mut() {
                    h.len = h.len.clamp(1, STEPS as u8);
                }
            }
        }
        self.current = self.current.min(PATTERNS - 1);
        self.chain.retain(|p| *p < PATTERNS);
        self.bpm = self.bpm.clamp(40.0, 240.0);
        self.swing = self.swing.clamp(0.0, 0.5);
        self.root %= 12;
    }

    pub fn step_len(&self) -> f64 {
        60.0 / self.bpm.clamp(40.0, 240.0) as f64 / 4.0
    }

    /// Klinkt dit spoor (dempen en solo meegerekend)?
    pub fn audible(&self, t: usize) -> bool {
        let any_solo = self.tracks.iter().any(|x| x.solo);
        self.tracks.get(t).is_some_and(|x| if any_solo { x.solo } else { !x.mute })
    }

    pub fn lane(&self, p: usize, t: usize) -> &[Hit] {
        self.patterns.get(p).and_then(|pt| pt.lanes.get(t)).map(|v| v.as_slice()).unwrap_or(&[])
    }

    fn lane_mut(&mut self, p: usize, t: usize) -> Option<&mut Vec<Hit>> {
        self.patterns.get_mut(p).and_then(|pt| pt.lanes.get_mut(t))
    }

    pub fn has_step(&self, p: usize, t: usize, step: usize) -> bool {
        self.lane(p, t).iter().any(|h| h.step as usize == step)
    }

    pub fn accent_at(&self, p: usize, t: usize, step: usize) -> bool {
        self.lane(p, t).iter().any(|h| h.step as usize == step && h.accent)
    }

    /// Stap aan/uit (drums: de klank; instrumenten: de grondtoon). Geeft true als hij nu aan staat.
    pub fn toggle_step(&mut self, p: usize, t: usize, step: usize) -> bool {
        let note = self.tracks.get(t).map(|tr| tr.pad_note(self.root)).unwrap_or(60);
        let Some(lane) = self.lane_mut(p, t) else { return false };
        if lane.iter().any(|h| h.step as usize == step) {
            lane.retain(|h| h.step as usize != step);
            false
        } else if step < STEPS {
            lane.push(Hit { step: step as u8, note, len: 1, accent: false });
            true
        } else {
            false
        }
    }

    /// Accent (harder) op een stap aan/uit.
    pub fn toggle_accent(&mut self, p: usize, t: usize, step: usize) {
        if let Some(lane) = self.lane_mut(p, t) {
            let on = lane.iter().any(|h| h.step as usize == step && h.accent);
            for h in lane.iter_mut().filter(|h| h.step as usize == step) {
                h.accent = !on;
            }
        }
    }

    /// Pianorol: noot op een stap aan/uit (meerdere noten tegelijk mag: akkoorden).
    pub fn toggle_note(&mut self, p: usize, t: usize, step: usize, note: u8, len: u8) -> bool {
        let Some(lane) = self.lane_mut(p, t) else { return false };
        if let Some(i) = lane.iter().position(|h| h.step as usize == step && h.note == note) {
            lane.remove(i);
            false
        } else if step < STEPS {
            lane.push(Hit { step: step as u8, note, len: len.clamp(1, STEPS as u8), accent: false });
            true
        } else {
            false
        }
    }

    /// Een noot (bv. live ingespeeld) zetten of bijwerken.
    pub fn put_hit(&mut self, p: usize, t: usize, hit: Hit) {
        let drum = self.tracks.get(t).is_some_and(|tr| !tr.sound.pitched());
        if let Some(lane) = self.lane_mut(p, t) {
            lane.retain(|h| !(h.step == hit.step && (drum || h.note == hit.note)));
            lane.push(hit);
        }
    }

    pub fn set_len(&mut self, p: usize, t: usize, step: u8, note: u8, len: u8) {
        if let Some(lane) = self.lane_mut(p, t) {
            for h in lane.iter_mut().filter(|h| h.step == step && h.note == note) {
                h.len = len.clamp(1, STEPS as u8);
            }
        }
    }

    pub fn clear_pattern(&mut self, p: usize) {
        if let Some(pt) = self.patterns.get_mut(p) {
            *pt = Pattern::default();
        }
    }

    pub fn clear_track(&mut self, p: usize, t: usize) {
        if let Some(l) = self.lane_mut(p, t) {
            l.clear();
        }
    }

    pub fn copy_pattern(&mut self, from: usize, to: usize) {
        if from < PATTERNS && to < PATTERNS && from != to {
            self.patterns[to] = self.patterns[from].clone();
        }
    }

    /// Alle stappen een paar plekken opschuiven (rond).
    pub fn shift_track(&mut self, p: usize, t: usize, by: i32) {
        if let Some(l) = self.lane_mut(p, t) {
            for h in l.iter_mut() {
                h.step = (h.step as i32 + by).rem_euclid(STEPS as i32) as u8;
            }
        }
    }

    /// Een spoor dat nog niets doet: vier op de vloer, om meteen iets te horen.
    pub fn example(&mut self, p: usize) {
        self.clear_pattern(p);
        let root = self.root;
        let roots: Vec<u8> = self.tracks.iter().map(|t| t.base_note(root)).collect();
        let sc = self.scale;
        let put = |s: &mut Self, t: usize, steps: &[usize], note: u8, len: u8| {
            for &st in steps {
                s.put_hit(p, t, Hit { step: st as u8, note, len, accent: st == 0 });
            }
        };
        put(self, 0, &[0, 7, 8, 10], 60, 1);
        put(self, 1, &[4, 12], 60, 1);
        put(self, 2, &[12], 60, 1);
        put(self, 3, &[0, 2, 4, 6, 8, 10, 12], 60, 1);
        put(self, 4, &[14], 60, 2);
        put(self, 5, &[0, 3, 8, 11], roots[5], 2);
        put(self, 5, &[14], sc.note(roots[5], 4), 1);
        // Akkoord (1-3-5) op de eerste tel en halverwege.
        for deg in [0usize, 2, 4] {
            let n = sc.note(roots[6], deg);
            put(self, 6, &[0], n, 6);
            let n2 = sc.note(roots[6], deg + 3);
            put(self, 6, &[8], n2, 6);
        }
    }

    // ---------- bewaren ----------

    pub fn dir() -> PathBuf {
        util::sub_dir("beats")
    }

    pub fn path(id: &str) -> PathBuf {
        Self::dir().join(format!("{id}.json"))
    }

    pub fn save(&self, id: &str) {
        let _ = util::save_json(&Self::path(id), self);
    }

    pub fn load(id: &str) -> Option<Self> {
        let mut p: Self = util::load_json(&Self::path(id))?;
        p.normalize();
        Some(p)
    }

    /// Alle bewaarde beats: (id, naam), nieuwste eerst.
    pub fn list() -> Vec<(String, String)> {
        let mut v: Vec<(String, String, std::time::SystemTime)> = std::fs::read_dir(Self::dir())
            .into_iter()
            .flatten()
            .flatten()
            .filter(|e| e.path().extension().is_some_and(|x| x == "json"))
            .filter_map(|e| {
                let id = e.path().file_stem()?.to_string_lossy().to_string();
                let name = util::load_json::<Self>(&e.path()).map(|p| p.name).unwrap_or_else(|| id.clone());
                let t = e.metadata().and_then(|m| m.modified()).unwrap_or(std::time::UNIX_EPOCH);
                Some((id, name, t))
            })
            .collect();
        v.sort_by_key(|x| std::cmp::Reverse(x.2));
        v.into_iter().map(|(a, b, _)| (a, b)).collect()
    }

    pub fn new_id() -> String {
        let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis()).unwrap_or(0);
        format!("beat-{t}")
    }

    pub fn delete(id: &str) {
        let _ = std::fs::remove_file(Self::path(id));
    }

    /// Alles wat er te berekenen valt: (klank, noot, lengte) per noot in alle patronen.
    pub fn render_jobs(&self) -> Vec<(Sound, u8, f32)> {
        let sl = self.step_len() as f32;
        let mut out: Vec<(Sound, u8, f32)> = Vec::new();
        for p in &self.patterns {
            for (t, lane) in p.lanes.iter().enumerate() {
                let Some(tr) = self.tracks.get(t) else { continue };
                for h in lane {
                    let job = (tr.sound.clone(), h.note, gate(h, sl));
                    if !out.contains(&job) {
                        out.push(job);
                    }
                }
            }
        }
        out
    }
}

/// Hoe lang een noot klinkt (s).
pub fn gate(h: &Hit, step_len: f32) -> f32 {
    (h.len.max(1) as f32 * step_len * 0.92).max(0.03)
}

/// Mixerkanaal van spoor `t` (kanaal 0 is zonder effecten).
pub fn bus(t: usize) -> u8 {
    t as u8 + 1
}

/// Afspeelopties voor een noot van spoor `t`.
pub fn play_opts(proj: &BeatProject, t: usize, accent: bool) -> PlayOpts {
    let tr = &proj.tracks[t];
    let gain = tr.volume * if accent { 1.0 } else { 0.78 };
    let mut o = PlayOpts { gain, bus: bus(t), ..PlayOpts::one_shot(255, 0, usize::MAX, GROUP_BEAT + t as u8) };
    if tr.sound.chokes_hats() {
        o.choke = Some(GROUP_BEAT_HATS);
        o.group = GROUP_BEAT_HATS;
    }
    o
}

// ---------------------------------------------------------------------------------------------
// Sequencer
// ---------------------------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SeqOut {
    Note { time: f64, track: usize, hit: Hit, pattern: usize },
    Click { time: f64, accent: bool },
}

pub struct Sequencer {
    pub playing: bool,
    /// (stap, kloktijd): stap `anchor.0` begint op `anchor.1`.
    anchor: (u64, f64),
    /// Volgende stap die nog gepland moet worden.
    next: u64,
    step_len: f64,
    /// Welk patroon in welke maat speelt (onthouden, zodat het scherm klopt).
    bars: Vec<(u64, usize)>,
}

impl Default for Sequencer {
    fn default() -> Self {
        Self { playing: false, anchor: (0, 0.0), next: 0, step_len: 0.15, bars: Vec::new() }
    }
}

/// Zo ver vooruit wordt er gepland (s). Ruim genoeg voor een haperend scherm, kort genoeg om
/// wijzigingen meteen te horen.
pub const LOOKAHEAD: f64 = 0.12;

impl Sequencer {
    pub fn start(&mut self, proj: &BeatProject, now: f64) {
        self.playing = true;
        self.step_len = proj.step_len();
        self.anchor = (0, now + 0.03);
        self.next = 0;
        self.bars.clear();
    }

    pub fn stop(&mut self) {
        self.playing = false;
        self.bars.clear();
    }

    pub fn step_time(&self, abs: u64) -> f64 {
        self.anchor.1 + (abs as f64 - self.anchor.0 as f64) * self.step_len
    }

    fn pattern_for_bar(&mut self, proj: &BeatProject, bar: u64) -> usize {
        if let Some((_, p)) = self.bars.iter().find(|(b, _)| *b == bar) {
            return *p;
        }
        let p = if proj.chain_on && !proj.chain.is_empty() { proj.chain[(bar % proj.chain.len() as u64) as usize] } else { proj.current };
        self.bars.push((bar, p));
        if self.bars.len() > 8 {
            self.bars.remove(0);
        }
        p
    }

    /// Plan alles tot `now + lookahead`.
    pub fn tick(&mut self, proj: &BeatProject, now: f64, lookahead: f64) -> Vec<SeqOut> {
        let mut out = Vec::new();
        if !self.playing {
            return out;
        }
        // Ander tempo: vanaf de volgende stap in het nieuwe tempo verder.
        let len = proj.step_len();
        if (len - self.step_len).abs() > 1e-9 {
            self.anchor = (self.next, self.step_time(self.next));
            self.step_len = len;
        }
        // Na een hapering (venster versleept): niet alles inhalen, gewoon vanaf nu verder.
        if self.step_time(self.next) < now - 0.25 {
            let behind = ((now - self.step_time(self.next)) / self.step_len).ceil() as u64;
            self.next += behind;
        }
        let swing = proj.swing.clamp(0.0, 0.5) as f64;
        while self.step_time(self.next) < now + lookahead {
            let abs = self.next;
            let bar = abs / STEPS as u64;
            let step = (abs % STEPS as u64) as usize;
            let p = self.pattern_for_bar(proj, bar);
            let base = self.step_time(abs);
            let time = if step % 2 == 1 { base + swing * self.step_len } else { base };
            for t in 0..proj.tracks.len() {
                if !proj.audible(t) {
                    continue;
                }
                for h in proj.lane(p, t).iter().filter(|h| h.step as usize == step) {
                    out.push(SeqOut::Note { time, track: t, hit: *h, pattern: p });
                }
            }
            if proj.metronome && step.is_multiple_of(4) {
                out.push(SeqOut::Click { time: base, accent: step == 0 });
            }
            self.next += 1;
        }
        out
    }

    /// Welke stap (patroon, stap) er nu klinkt.
    pub fn position(&self, now: f64) -> Option<(usize, usize)> {
        if !self.playing || now < self.anchor.1 - 0.001 {
            return None;
        }
        let abs = self.anchor.0 + ((now - self.anchor.1) / self.step_len).floor().max(0.0) as u64;
        let bar = abs / STEPS as u64;
        let p = self.bars.iter().find(|(b, _)| *b == bar).map(|x| x.1)?;
        Some((p, (abs % STEPS as u64) as usize))
    }

    /// Dichtstbijzijnde stap bij `now` (live inspelen): (patroon, stap).
    pub fn quantize(&mut self, proj: &BeatProject, now: f64) -> Option<(usize, usize)> {
        if !self.playing {
            return None;
        }
        let rel = ((now - self.anchor.1) / self.step_len).round();
        let abs = (self.anchor.0 as f64 + rel).max(0.0) as u64;
        let bar = abs / STEPS as u64;
        let p = self.pattern_for_bar(proj, bar);
        Some((p, (abs % STEPS as u64) as usize))
    }

    pub fn current_step_len(&self) -> f64 {
        self.step_len
    }
}

/// Effecten van alle sporen naar de mixer (dempen telt niet: dat doet de sequencer).
pub fn apply_fx(proj: &BeatProject, mut set: impl FnMut(u8, TrackFx)) {
    for (t, tr) in proj.tracks.iter().enumerate() {
        set(bus(t), tr.fx);
    }
}

/// General-MIDI-drum voor een ingebouwde drumklank.
fn gm_drum(s: DrumSound) -> u8 {
    match s {
        DrumSound::Kick | DrumSound::KickHard => 36,
        DrumSound::Kick808 => 35,
        DrumSound::Snare => 38,
        DrumSound::SnareTight => 40,
        DrumSound::Clap | DrumSound::Snap => 39,
        DrumSound::Rim => 37,
        DrumSound::HatClosed => 42,
        DrumSound::HatPedal => 44,
        DrumSound::HatOpen => 46,
        DrumSound::Shaker => 70,
        DrumSound::Tambourine => 54,
        DrumSound::TomLow => 41,
        DrumSound::TomMid => 45,
        DrumSound::TomHigh => 48,
        DrumSound::Conga => 63,
        DrumSound::Clave => 75,
        DrumSound::Cowbell => 56,
        DrumSound::Crash => 49,
        DrumSound::Ride => 51,
        DrumSound::Zap => 81,
    }
}

/// De beat als MIDI-bestand: één spoor per instrument, drums op kanaal 10.
/// `loops` keer het patroon (of de hele rij patronen), zoals bij WAV.
pub fn to_midi(proj: &BeatProject, loops: usize) -> Vec<u8> {
    let bars = if proj.chain_on && !proj.chain.is_empty() { proj.chain.len() } else { 1 } * loops.max(1);
    let step = smf::PPQ as u32 / 4;
    let swing = (proj.swing.clamp(0.0, 0.5) * step as f32) as u32;
    let mut tracks = Vec::new();
    for (t, tr) in proj.tracks.iter().enumerate() {
        if !proj.audible(t) {
            continue;
        }
        let drum = tr.sound.is_drum();
        let ch: u8 = if drum { 9 } else { t as u8 };
        let mut st = smf::SmfTrack::new(&tr.name);
        if !drum {
            let (bank, program) = match &tr.sound {
                Sound::Font { bank, patch, .. } => (*bank as u8, *patch),
                Sound::Synth(s) => (0, s.gm_program()),
                Sound::Drum { .. } => (0, 0),
            };
            st.push(0, vec![0xB0 | ch, 0, bank.min(127)]);
            st.push(0, vec![0xC0 | ch, program & 0x7F]);
        }
        st.push(0, vec![0xB0 | ch, 7, (tr.volume.clamp(0.0, 1.0) * 127.0) as u8]);
        st.push(0, vec![0xB0 | ch, 10, ((tr.fx.pan.clamp(-1.0, 1.0) + 1.0) * 63.5).min(127.0) as u8]);
        if tr.fx.reverb > 0.0 {
            st.push(0, vec![0xB0 | ch, 91, (tr.fx.reverb.clamp(0.0, 1.0) * 127.0) as u8]);
        }
        let mut any = false;
        for bar in 0..bars {
            let p = if proj.chain_on && !proj.chain.is_empty() { proj.chain[bar % proj.chain.len()] } else { proj.current };
            for h in proj.lane(p, t) {
                let abs = (bar * STEPS + h.step as usize) as u32;
                let tick = abs * step + if h.step % 2 == 1 { swing } else { 0 };
                let note = match &tr.sound {
                    Sound::Drum { sound, .. } => gm_drum(*sound),
                    _ => h.note,
                };
                let len = if drum { step / 2 } else { (h.len.max(1) as u32 * step).saturating_sub(step / 8).max(1) };
                let vel = if h.accent { 118 } else { 92 };
                st.push(tick, vec![0x90 | ch, note & 0x7F, vel]);
                st.push(tick + len, vec![0x80 | ch, note & 0x7F, 0]);
                any = true;
            }
        }
        if any {
            tracks.push(st);
        }
    }
    smf::write(&tracks, proj.bpm, &proj.name)
}

/// De beat offline mengen (WAV): `loops` keer het patroon (of de hele rij patronen).
pub fn render_mix(proj: &BeatProject, cache: &NoteCache, bank: Option<&SoundBank>, rate: u32, loops: usize) -> Vec<f32> {
    let bars = if proj.chain_on && !proj.chain.is_empty() { proj.chain.len() } else { 1 } * loops.max(1);
    let total_steps = (bars * STEPS) as u64;
    let mut seq = Sequencer::default();
    let mut p = proj.clone();
    p.metronome = false;
    seq.start(&p, 0.0);
    seq.anchor = (0, 0.0);
    let end = seq.step_time(total_steps);
    let mut events: Vec<(usize, PlayOpts, SongBuffer)> = Vec::new();
    let sl = p.step_len() as f32;
    for o in seq.tick(&p, 0.0, end - 1e-6) {
        if let SeqOut::Note { time, track, hit, .. } = o
            && let Some(buf) = cache.get(&p.tracks[track].sound, bank, rate, hit.note, gate(&hit, sl))
        {
            events.push(((time * rate as f64).round() as usize, play_opts(&p, track, hit.accent), buf));
        }
    }
    events.sort_by_key(|e| e.0);
    let mut core = MixCore::new(rate);
    core.volume = 1.0;
    apply_fx(&p, |bus, fx| core.set_fx(bus, fx));
    core.set_master(p.fx.params(p.bpm));
    let tail = if p.tracks.iter().any(|t| t.fx.delay > 0.0 || t.fx.reverb > 0.0) { 4 } else { 2 };
    let frames = (end * rate as f64) as usize + rate as usize * tail;
    let mut out = Vec::with_capacity(frames * 2);
    let mut k = 0;
    for f in 0..frames {
        while k < events.len() && events[k].0 <= f {
            let (_, o, b) = events[k].clone();
            core.play_buffer(b, o);
            k += 1;
        }
        let (l, r) = core.next_frame();
        out.push(l);
        out.push(r);
    }
    // Stilte aan het eind weghalen (maar wel de hele laatste maat houden).
    let min = (end * rate as f64) as usize * 2;
    while out.len() > min + 2 && out[out.len() - 1].abs() < 1e-4 && out[out.len() - 2].abs() < 1e-4 {
        out.pop();
        out.pop();
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn notes(out: &[SeqOut]) -> Vec<(f64, usize, u8)> {
        out.iter()
            .filter_map(|o| match o {
                SeqOut::Note { time, track, hit, .. } => Some((*time, *track, hit.step)),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn steps_play_on_time_and_loop() {
        let mut p = BeatProject::new("t");
        p.bpm = 120.0; // stap = 0,125 s, maat = 2 s
        p.toggle_step(0, 0, 0);
        p.toggle_step(0, 0, 4);
        p.toggle_step(0, 1, 8);
        let mut s = Sequencer::default();
        s.start(&p, 10.0);
        let mut all = Vec::new();
        let mut t = 10.0;
        while t < 13.8 {
            all.extend(notes(&s.tick(&p, t, LOOKAHEAD)));
            t += 1.0 / 60.0;
        }
        // Twee rondes: elke noot twee keer, precies op het raster.
        assert_eq!(all.len(), 6, "{all:?}");
        let start = 10.03;
        assert!((all[0].0 - start).abs() < 1e-9);
        assert!((all[1].0 - (start + 0.5)).abs() < 1e-9);
        assert!((all[2].0 - (start + 1.0)).abs() < 1e-9 && all[2].1 == 1);
        assert!((all[3].0 - (start + 2.0)).abs() < 1e-9);
        assert_eq!(s.position(start + 0.51), Some((0, 4)));
    }

    #[test]
    fn swing_mute_and_solo() {
        let mut p = BeatProject::new("t");
        p.bpm = 120.0;
        p.swing = 0.5;
        p.toggle_step(0, 0, 1);
        p.toggle_step(0, 1, 2);
        let mut s = Sequencer::default();
        s.start(&p, 0.0);
        let n = notes(&s.tick(&p, 0.0, 0.5));
        // Stap 1 schuift een halve stap op, stap 2 niet.
        assert!((n[0].0 - (0.03 + 0.125 + 0.0625)).abs() < 1e-9, "{n:?}");
        assert!((n[1].0 - (0.03 + 0.25)).abs() < 1e-9);
        p.tracks[1].solo = true;
        assert!(!p.audible(0) && p.audible(1));
        p.tracks[1].solo = false;
        p.tracks[0].mute = true;
        assert!(!p.audible(0) && p.audible(2));
    }

    #[test]
    fn chain_plays_patterns_in_order_and_switches_on_the_bar() {
        let mut p = BeatProject::new("t");
        p.bpm = 120.0;
        p.toggle_step(0, 0, 0);
        p.toggle_step(1, 1, 0);
        p.chain = vec![0, 1, 1];
        p.chain_on = true;
        let mut s = Sequencer::default();
        s.start(&p, 0.0);
        let mut tracks = Vec::new();
        let mut t = 0.0;
        while t < 7.5 {
            tracks.extend(notes(&s.tick(&p, t, LOOKAHEAD)).into_iter().map(|n| n.1));
            t += 0.02;
        }
        assert_eq!(tracks, vec![0, 1, 1, 0]);
        // Zonder rij: een ander patroon kiezen gaat pas in bij de volgende maat.
        p.chain_on = false;
        let mut s = Sequencer::default();
        s.start(&p, 0.0);
        s.tick(&p, 0.0, LOOKAHEAD);
        p.current = 1;
        let mut first = Vec::new();
        let mut t = 0.0;
        while t < 2.5 {
            first.extend(notes(&s.tick(&p, t, LOOKAHEAD)));
            t += 0.02;
        }
        assert_eq!(first.iter().map(|n| n.1).collect::<Vec<_>>(), vec![1]);
        assert!(first[0].0 > 2.0);
    }

    #[test]
    fn tempo_change_continues_without_a_jump() {
        let mut p = BeatProject::new("t");
        p.bpm = 120.0;
        for st in 0..STEPS {
            p.toggle_step(0, 0, st);
        }
        let mut s = Sequencer::default();
        s.start(&p, 0.0);
        let mut times = Vec::new();
        let mut t = 0.0;
        while t < 1.0 {
            times.extend(notes(&s.tick(&p, t, LOOKAHEAD)).into_iter().map(|n| n.0));
            t += 0.01;
        }
        p.bpm = 60.0;
        while t < 2.0 {
            times.extend(notes(&s.tick(&p, t, LOOKAHEAD)).into_iter().map(|n| n.0));
            t += 0.01;
        }
        for w in times.windows(2) {
            let d = w[1] - w[0];
            assert!(d > 0.12 && d < 0.26, "{d}");
        }
        assert!(times.windows(2).any(|w| (w[1] - w[0] - 0.25).abs() < 1e-6));
    }

    #[test]
    fn recording_lands_on_the_nearest_step() {
        let mut p = BeatProject::new("t");
        p.bpm = 120.0;
        let mut s = Sequencer::default();
        s.start(&p, 0.0);
        s.tick(&p, 0.0, LOOKAHEAD);
        assert_eq!(s.quantize(&p, 0.03 + 0.125 * 5.0 + 0.04), Some((0, 5)));
        assert_eq!(s.quantize(&p, 0.03 + 0.125 * 15.6), Some((0, 0)));
        p.put_hit(0, 0, Hit { step: 5, note: 60, len: 1, accent: false });
        p.put_hit(0, 0, Hit { step: 5, note: 61, len: 1, accent: false });
        // Drumspoor: één klap per stap.
        assert_eq!(p.lane(0, 0).len(), 1);
        // Instrument: akkoorden mogen.
        p.put_hit(0, 6, Hit { step: 0, note: 60, len: 2, accent: false });
        p.put_hit(0, 6, Hit { step: 0, note: 63, len: 2, accent: false });
        assert_eq!(p.lane(0, 6).len(), 2);
    }

    #[test]
    fn project_roundtrip_and_repair() {
        let mut p = BeatProject::new("Test");
        p.example(0);
        assert!(!p.patterns[0].is_empty());
        let s = serde_json::to_string(&p).unwrap();
        let mut back: BeatProject = serde_json::from_str(&s).unwrap();
        back.normalize();
        assert_eq!(back, p);
        let mut broken: BeatProject = serde_json::from_str(r#"{"name":"x","bpm":900,"tracks":[],"patterns":[]}"#).unwrap();
        broken.normalize();
        assert_eq!(broken.tracks.len(), TRACKS);
        assert_eq!(broken.patterns.len(), PATTERNS);
        assert_eq!(broken.bpm, 240.0);
    }

    #[test]
    fn scales_and_keyboard_notes() {
        assert_eq!(Scale::Minor.note(48, 0), 48);
        assert_eq!(Scale::Minor.note(48, 2), 51);
        assert_eq!(Scale::Minor.note(48, 7), 60);
        assert!(Scale::Major.contains(2, 62 + 4));
        assert!(!Scale::Major.contains(0, 61));
        assert_eq!(note_name(60), "C4");
        let t = Track::new(Sound::Synth(Synth::Bass), TRACK_COLORS[0]);
        assert_eq!(t.base_note(2), 38);
    }

    #[test]
    fn mixdown_has_sound_where_the_steps_are() {
        let mut p = BeatProject::new("t");
        p.bpm = 120.0;
        p.toggle_step(0, 0, 0);
        p.toggle_step(0, 5, 8);
        let rate = 8000;
        let mix = render_mix(&p, &NoteCache::default(), None, rate, 2);
        assert!(mix.len() >= 4 * rate as usize * 2, "{}", mix.len());
        let loud = |a: f64, b: f64| mix[(a * rate as f64) as usize * 2..(b * rate as f64) as usize * 2].iter().fold(0.0f32, |m, v| m.max(v.abs()));
        assert!(loud(0.0, 0.1) > 0.1);
        assert!(loud(1.0, 1.2) > 0.05);
        assert!(loud(2.0, 2.1) > 0.1);
    }

    #[test]
    fn reverb_on_a_track_makes_a_tail() {
        let mut p = BeatProject::new("t");
        p.bpm = 120.0;
        p.toggle_step(0, 0, 0);
        let rate = 8000;
        let dry = render_mix(&p, &NoteCache::default(), None, rate, 1);
        p.tracks[0].fx.reverb = 0.9;
        let wet = render_mix(&p, &NoteCache::default(), None, rate, 1);
        let tail = |m: &[f32]| m[(1.5 * rate as f64) as usize * 2..(1.95 * rate as f64) as usize * 2].iter().map(|x| x * x).sum::<f32>();
        assert!(tail(&wet) > tail(&dry) * 2.0 + 1e-6, "{} vs {}", tail(&wet), tail(&dry));
    }

    #[test]
    fn midi_export_has_drums_on_channel_10_and_instruments_with_programs() {
        let mut p = BeatProject::new("Mijn beat");
        p.bpm = 100.0;
        p.toggle_step(0, 0, 0); // kick
        p.toggle_step(0, 0, 4);
        p.toggle_note(0, 6, 8, 64, 4); // e-piano
        let bytes = to_midi(&p, 2);
        assert_eq!(&bytes[0..4], b"MThd");
        // Tempospoor + kick + e-piano.
        assert_eq!(u16::from_be_bytes([bytes[10], bytes[11]]), 3);
        let count = |pat: &[u8]| bytes.windows(pat.len()).filter(|w| *w == pat).count();
        assert_eq!(count(&[0x99, 36, 92]) + count(&[0x99, 36, 118]), 4, "2 kicks × 2 keer");
        assert_eq!(count(&[0xC6, 4]), 1, "e-piano = GM 5");
        assert_eq!(count(&[0x96, 64, 92]), 2);
    }
}
