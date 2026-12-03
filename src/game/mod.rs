//! Het spel: vier speelwijzen bovenop dezelfde liedjes-indeling.
//!
//! * **Speel het liedje** – elke druk speelt het volgende stukje; de Launchpad wijst de volgende pad aan.
//! * **Ritme** – het liedje speelt door, raak de oplichtende pads op de maat.
//! * **Volg de stip** – zelfde volgorde als "speel het liedje", maar de aanwijzingen staan alleen
//!   op het scherm; de Launchpad toont de lichtshow.
//! * **Vrij spelen** – elke pad speelt zijn eigen stukje.
//!
//! Alle functies krijgen de tijd (`now`, seconden) mee, zodat alles zonder geluidskaart te testen is.

pub mod loader;
pub mod scores;

use crate::analysis::Analysis;
use crate::audio::AudioEngine;
#[cfg(test)]
use crate::audio::SongBuffer;
use crate::device::{Frame, Pad, PadEvent, Rgb};
use crate::lights::{self, LightEngine};
#[cfg(test)]
use crate::song::Track;
use crate::lights::{LightFx, Shape};
use crate::song::{Difficulty, SongMap};
use crate::util::{self, Rng};
use serde::{Deserialize, Serialize};

pub use loader::{LoadedSong, load_song};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Mode {
    Song,
    Rhythm,
    Follow,
    Free,
}

impl Mode {
    pub const ALL: [Mode; 4] = [Mode::Song, Mode::Rhythm, Mode::Follow, Mode::Free];

    pub fn name(self) -> &'static str {
        match self {
            Mode::Song => "Speel het liedje",
            Mode::Rhythm => "Ritme",
            Mode::Follow => "Volg de stip",
            Mode::Free => "Vrij spelen",
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            Mode::Song => "Elke druk speelt het volgende stukje. De Launchpad laat zien welke pad de volgende is (witte knipperpad).",
            Mode::Rhythm => "Het liedje speelt door. Druk op de pads die oplichten, precies op de maat. Bouw een combo op!",
            Mode::Follow => "Zelfde volgorde als 'Speel het liedje', maar je volgt de stip op het scherm. De Launchpad geeft een lichtshow.",
            Mode::Free => "Elke pad speelt zijn eigen stukje. Jam zoals je wilt. Rechterknoppen wisselen van pagina.",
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
            Judgement::Great => "GOED",
            Judgement::Good => "OK",
            Judgement::Miss => "MIS",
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
            && j != Judgement::Miss {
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
        (self.offset_n > 0).then(|| self.offset_sum / self.offset_n as f64 * 1000.0)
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

/// Bovenrij-knoppen.
pub const TOP_RESTART: u8 = 0;
pub const TOP_PLAY: u8 = 1;
pub const TOP_PREV: u8 = 2;
pub const TOP_NEXT: u8 = 3;
/// Knoppen 4..8 kiezen de modus.
pub const TOP_MODE_FIRST: u8 = 4;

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
}

impl Default for GameSettings {
    fn default() -> Self {
        Self { offset_ms: 0.0, leniency: 1.0, lead_in: 2.0, show_wrong: true, show_next_next: true, auto_page: true }
    }
}

pub struct Game {
    pub mode: Mode,
    pub difficulty: Difficulty,
    pub song: Option<LoadedSong>,
    pub audio: Option<AudioEngine>,
    pub settings: GameSettings,
    pub lights: LightEngine,
    /// Getoonde pagina.
    pub page: u8,
    /// Volgende stukje (speel-/volgmodus).
    pub cursor: usize,
    pub running: bool,
    pub paused: bool,
    pub finished: bool,
    pub autoplay: bool,
    pub stats: Stats,
    pub targets: Vec<Target>,
    pub last_judgement: Option<(Judgement, f64)>,
    pub actions: Vec<Action>,
    pub held: [bool; 100],
    /// Laatst gespeelde stukje en wanneer (speel-/volgmodus + vrij).
    pub last_slice: Option<(usize, f64)>,
    /// (klok, songtijd) ankerpunt.
    anchor: Option<(f64, f64)>,
    /// Tot waar het gespeelde stukje loopt (speelmodus).
    played_until: f64,
    audio_started: bool,
    pause_pos: f64,
    flashes: Vec<Flash>,
    next_target: usize,
    last_now: f64,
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
            page: 0,
            cursor: 0,
            running: false,
            paused: false,
            finished: false,
            autoplay: false,
            stats: Stats::default(),
            targets: Vec::new(),
            last_judgement: None,
            actions: Vec::new(),
            held: [false; 100],
            last_slice: None,
            anchor: None,
            played_until: 0.0,
            audio_started: false,
            pause_pos: 0.0,
            flashes: Vec::new(),
            next_target: 0,
            last_now: 0.0,
        }
    }

    // ---------- liedje en modus ----------

    pub fn set_song(&mut self, song: LoadedSong) {
        if let Some(a) = &self.audio {
            a.stop_all();
            a.set_song(song.buffer.clone());
        }
        self.song = Some(song);
        self.reset();
    }

    /// Nieuwe geluidsuitgang (bv. na wisselen in instellingen).
    pub fn set_audio(&mut self, audio: Option<AudioEngine>) {
        if let Some(a) = &self.audio {
            a.stop_all();
        }
        self.audio = audio;
        // Buffer moet opnieuw op de juiste samplefrequentie; dat doet de app via herladen.
        if let (Some(a), Some(s)) = (&self.audio, &self.song)
            && s.rate == a.sample_rate {
                a.set_song(s.buffer.clone());
            }
        self.reset();
    }

    pub fn audio_rate(&self) -> u32 {
        self.audio.as_ref().map(|a| a.sample_rate).unwrap_or(44100)
    }

    pub fn set_mode(&mut self, mode: Mode) {
        if self.mode != mode {
            self.mode = mode;
            self.reset();
        }
    }

    pub fn set_map(&mut self, map: SongMap) {
        if let Some(s) = &mut self.song {
            self.difficulty = map.difficulty;
            s.map = map;
        }
        self.reset();
    }

    /// Alles terug naar het begin (niet gestart).
    pub fn reset(&mut self) {
        if let Some(a) = &self.audio {
            a.stop_all();
        }
        self.running = false;
        self.paused = false;
        self.finished = false;
        self.cursor = 0;
        self.stats = Stats::default();
        self.anchor = None;
        self.played_until = 0.0;
        self.audio_started = false;
        self.pause_pos = 0.0;
        self.last_judgement = None;
        self.last_slice = None;
        self.flashes.clear();
        self.lights.clear();
        self.next_target = 0;
        self.page = self.next_page().unwrap_or(0);
        self.targets = match (&self.song, self.mode) {
            (Some(s), Mode::Rhythm) => make_targets(&s.analysis, &s.map, self.difficulty, &s.key),
            _ => Vec::new(),
        };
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

    pub fn toggle_pause(&mut self, now: f64) {
        if !self.running {
            self.start(now);
            return;
        }
        if self.mode != Mode::Rhythm {
            // In de andere modi bepaal jij het tempo: pauze = stoppen.
            if let Some(a) = &self.audio {
                a.stop_all();
            }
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
            if let Some(a) = &self.audio {
                a.stop_all();
            }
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
                        && let Some(p) = a.position() {
                            return p - a.output_latency() - offset;
                        }
                match self.anchor {
                    Some((w, s)) => (s + now - w - offset).min(song.analysis.duration),
                    None => 0.0,
                }
            }
            _ => match self.anchor {
                Some((w, s)) => (s + now - w).min(self.played_until),
                None => self.last_slice.map(|(i, _)| song.map.slices[i].end.min(self.played_until)).unwrap_or(0.0),
            },
        }
    }

    /// Wanneer (klok) het volgende stukje verwacht wordt, als er al een ritme is.
    pub fn expected_time(&self, slice: usize) -> Option<f64> {
        let song = self.song.as_ref()?;
        let (w, s) = self.anchor?;
        let st = song.map.slices.get(slice)?.start;
        Some(w + (st - s))
    }

    fn next_page(&self) -> Option<u8> {
        let s = self.song.as_ref()?;
        let sl = s.map.slices.get(self.cursor)?;
        Some(s.map.groups[sl.group].page)
    }

    /// De komende stukjes: (stukje, groep, tijd tot verwacht moment in s).
    pub fn upcoming(&self, n: usize, now: f64) -> Vec<(usize, usize, Option<f64>)> {
        let Some(s) = &self.song else { return Vec::new() };
        (self.cursor..(self.cursor + n).min(s.map.slices.len()))
            .map(|i| (i, s.map.slices[i].group, self.expected_time(i).map(|e| e - now)))
            .collect()
    }

    // ---------- invoer ----------

    pub fn handle(&mut self, ev: PadEvent, now: f64) {
        let idx = ev.pad.index();
        if idx < 100 {
            self.held[idx] = ev.pressed;
        }
        if !ev.pressed {
            return;
        }
        if let Some(i) = ev.pad.top_index() {
            self.top_button(i, now);
            return;
        }
        if let Some(i) = ev.pad.right_index() {
            self.right_button(i);
            return;
        }
        if !ev.pad.is_grid() || self.song.is_none() {
            return;
        }
        let vel = ev.velocity as f32 / 127.0;
        match self.mode {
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
                self.page = g.page;
                g.pad
            }
            Mode::Rhythm => {
                if !self.running {
                    self.start(now);
                    return;
                }
                let t = self.song_time(now);
                match self
                    .targets
                    .iter()
                    .filter(|tg| tg.judged.is_none() && (tg.time - t).abs() < 0.3)
                    .min_by(|a, b| (a.time - t).abs().total_cmp(&(b.time - t).abs()))
                {
                    Some(tg) => tg.pad,
                    None => return,
                }
            }
            Mode::Free => return,
        };
        self.handle(PadEvent { pad, pressed: true, velocity: 110 }, now);
        self.handle(PadEvent { pad, pressed: false, velocity: 0 }, now);
    }

    fn top_button(&mut self, i: u8, now: f64) {
        match i {
            TOP_RESTART => self.start(now),
            TOP_PLAY => self.toggle_pause(now),
            TOP_PREV => self.actions.push(Action::PrevSong),
            TOP_NEXT => self.actions.push(Action::NextSong),
            m if m >= TOP_MODE_FIRST => {
                let mode = Mode::ALL[(m - TOP_MODE_FIRST) as usize % 4];
                self.set_mode(mode);
            }
            _ => {}
        }
    }

    fn right_button(&mut self, i: u8) {
        if let Some(s) = &self.song
            && i < s.map.pages {
                self.page = i;
            }
    }

    fn play_slice(&mut self, i: usize, now: f64, choke: bool) {
        let Some(s) = &self.song else { return };
        let sl = &s.map.slices[i];
        if let Some(a) = &self.audio {
            a.play_seconds(sl.start, sl.end, choke);
        }
        self.last_slice = Some((i, now));
    }

    fn effect_for_group(&mut self, g: usize, now: f64, vel: f32) {
        let Some(s) = &self.song else { return };
        let grp = &s.map.groups[g];
        if self.lights.settings.press_effects && grp.page == self.page {
            let (layers, pad) = (grp.lights.clone(), grp.pad);
            self.lights.trigger_layers(&layers, pad, now, 0.5 + 0.5 * vel);
        }
    }

    fn flash(&mut self, pad: Pad, color: Rgb, now: f64, duration: f64) {
        self.flashes.retain(|f| f.pad != pad);
        self.flashes.push(Flash { pad, color, start: now, duration });
    }

    fn press_song(&mut self, pad: Pad, now: f64, vel: f32) {
        if self.finished {
            return;
        }
        if !self.running {
            self.start(now);
        }
        if self.paused {
            self.paused = false;
        }
        let Some(song) = &self.song else { return };
        let Some(slice) = song.map.slices.get(self.cursor) else { return };
        let target_group = slice.group;
        let pressed_group = song.map.group_at(self.page, pad);
        if pressed_group != Some(target_group) {
            self.stats.wrong += 1;
            self.stats.combo = 0;
            if self.settings.show_wrong {
                self.flash(pad, Rgb::RED, now, 0.25);
            }
            return;
        }
        self.advance_song(now, vel);
    }

    /// Speel het volgende stukje (goed gedrukt of automatisch).
    fn advance_song(&mut self, now: f64, vel: f32) {
        let Some(song) = &self.song else { return };
        let i = self.cursor;
        let Some(slice) = song.map.slices.get(i).cloned() else { return };
        let scale = 1.4 * self.settings.leniency;
        // Beoordeel de timing als er al een ritme loopt.
        if let Some(exp) = self.expected_time(i) {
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
        let g = slice.group;
        let pad = song.map.groups[g].pad;
        let color = song.map.groups[g].color;
        let total = song.map.slices.len();
        self.play_slice(i, now, true);
        self.anchor = Some((now, slice.start));
        self.played_until = slice.end;
        self.effect_for_group(g, now, vel);
        self.flash(pad, color.lerp(Rgb::WHITE, 0.5), now, 0.18);
        self.cursor += 1;
        if self.cursor >= total {
            self.finished = true;
            self.running = false;
        } else if self.settings.auto_page
            && let Some(p) = self.next_page() {
                self.page = p;
            }
    }

    fn press_free(&mut self, pad: Pad, now: f64, vel: f32) {
        let Some(song) = &self.song else { return };
        let Some(g) = song.map.group_at(self.page, pad) else { return };
        let Some(i) = song.map.representative_slice(g) else { return };
        let (start, end) = (song.map.slices[i].start, song.map.slices[i].end);
        let color = song.map.groups[g].color;
        self.play_slice(i, now, true);
        self.played_until = end;
        self.anchor = Some((now, start));
        self.effect_for_group(g, now, vel);
        self.flash(pad, color.lerp(Rgb::WHITE, 0.6), now, 0.2);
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
                if self.autoplay && self.running && !self.paused && !self.finished {
                    let due = match self.expected_time(self.cursor) {
                        Some(e) => now >= e,
                        None => true,
                    };
                    if due {
                        self.advance_song(now, 0.8);
                    }
                }
            }
            Mode::Free => {}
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
                if let Some(a) = &self.audio {
                    a.play_seconds(t, duration, true);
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
        if t >= duration - 0.05 && self.audio_started {
            self.finished = true;
            self.running = false;
            if let Some(a) = &self.audio {
                a.stop_all();
            }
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
        let mut device = Frame::default();
        let mut screen = Frame::default();
        let t = self.song_time(now);
        let Some(song) = &self.song else {
            idle_animation(&mut device, now);
            screen = device.clone();
            self.draw_controls(&mut device, now);
            self.draw_controls(&mut screen, now);
            return (device, screen);
        };
        let section_color = section_color(&song.analysis, &song.map, t);
        let beat_phase = beat_phase(&song.analysis, t);
        match self.mode {
            Mode::Song => {
                self.draw_guidance(&mut device, now);
                self.lights.settings.background = false;
                self.lights.render(&mut device, now, None);
                self.draw_flashes(&mut device, now);
                screen = device.clone();
                self.draw_pages(&mut device, now);
            }
            Mode::Follow => {
                // Launchpad: lichtshow. Scherm: aanwijzingen.
                let playing = self.last_slice.is_some_and(|(_, w)| now - w < 2.0) || self.autoplay && self.running;
                if playing
                    && let Some(s) = &self.song {
                        self.lights.auto_show(&s.analysis, &s.map.label_colors, t, now);
                    }
                self.lights.settings.background = true;
                let bg = if playing { Some((section_color, level)) } else { None };
                self.lights.render(&mut device, now, bg);
                self.draw_flashes(&mut device, now);
                self.draw_guidance(&mut screen, now);
                self.draw_flashes(&mut screen, now);
                if self.lights.settings.vu_meter {
                    lights::draw_vu(&mut device, level);
                }
            }
            Mode::Rhythm => {
                if self.running && !self.paused && t >= 0.0
                    && let Some(s) = &self.song {
                        self.lights.auto_show(&s.analysis, &s.map.label_colors, t, now);
                    }
                // Lichtshow zachter zodat de doelen opvallen.
                let k = self.lights.settings.intensity;
                self.lights.settings.intensity = k * 0.35;
                self.lights.settings.background = true;
                let bg = if self.running { Some((section_color, level)) } else { None };
                self.lights.render(&mut device, now, bg);
                self.lights.settings.intensity = k;
                // Ritme-modus: geen gedimde achtergrond-effecten bovenop de doelen.
                let mut dim = Frame::default();
                for p in Pad::all_grid() {
                    dim.set(p, device.get(p).scale(0.5));
                }
                device = dim;
                self.draw_targets(&mut device, t);
                self.draw_flashes(&mut device, now);
                if self.lights.settings.vu_meter {
                    lights::draw_vu(&mut device, level);
                }
                screen = device.clone();
            }
            Mode::Free => {
                self.draw_layout(&mut device, 0.22);
                self.lights.settings.background = false;
                self.lights.render(&mut device, now, None);
                self.draw_flashes(&mut device, now);
                self.draw_pages(&mut device, now);
                screen = device.clone();
            }
        }
        if self.lights.settings.logo_pulse {
            lights::draw_logo(&mut device, section_color, beat_phase);
            lights::draw_logo(&mut screen, section_color, beat_phase);
        }
        self.draw_controls(&mut device, now);
        self.draw_controls(&mut screen, now);
        (device, screen)
    }

    fn draw_layout(&self, f: &mut Frame, dim: f32) {
        let Some(s) = &self.song else { return };
        for (_, g) in s.map.groups_on_page(self.page) {
            f.set(g.pad, g.color.scale(dim));
        }
    }

    fn draw_guidance(&self, f: &mut Frame, now: f64) {
        let Some(s) = &self.song else { return };
        self.draw_layout(f, 0.14);
        if self.finished {
            return;
        }
        let Some(next) = s.map.slices.get(self.cursor) else { return };
        let g = &s.map.groups[next.group];
        if self.settings.show_next_next
            && let Some(nn) = s.map.slices.get(self.cursor + 1) {
                let g2 = &s.map.groups[nn.group];
                if g2.page == self.page && g2.pad != g.pad {
                    f.set(g2.pad, g2.color.scale(0.55));
                }
            }
        if g.page != self.page {
            return;
        }
        // Volgende pad: knippert wit, sneller en feller naarmate het moment nadert.
        let v = match self.expected_time(self.cursor) {
            Some(exp) => {
                let dt = (exp - now) as f32;
                let closeness = 1.0 - (dt / 1.0).clamp(0.0, 1.0);
                let pulse = 0.5 + 0.5 * ((now * 8.0) as f32).sin();
                if dt <= 0.0 { 0.75 + 0.25 * pulse } else { 0.35 + 0.65 * closeness * (0.6 + 0.4 * pulse) }
            }
            None => 0.55 + 0.45 * ((now * 5.0) as f32).sin().abs(),
        };
        f.set(g.pad, Rgb::WHITE.lerp(g.color, 0.15).scale(v));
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
            let c = if dt < -0.0 {
                // Nu! (net voorbij): fel wit-gekleurd.
                tg.color.lerp(Rgb::WHITE, 0.6)
            } else {
                let p = (1.0 - dt / ap).clamp(0.0, 1.0) as f32;
                let base = tg.color.scale(0.12 + 0.88 * p * p);
                if dt < 0.08 { base.lerp(Rgb::WHITE, 0.55) } else { base }
            };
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

    fn draw_pages(&self, f: &mut Frame, now: f64) {
        let Some(s) = &self.song else { return };
        if s.map.pages <= 1 {
            return;
        }
        let next = self.next_page();
        for p in 0..s.map.pages.min(8) {
            let c = if p == self.page {
                Rgb::WHITE.scale(0.8)
            } else if Some(p) == next && matches!(self.mode, Mode::Song | Mode::Follow) {
                Rgb::YELLOW.scale(0.5 + 0.5 * ((now * 6.0) as f32).sin().abs())
            } else {
                Rgb::new(40, 40, 60)
            };
            f.set(Pad::right(p), c);
        }
    }

    fn draw_controls(&self, f: &mut Frame, now: f64) {
        let pulse = 0.4 + 0.6 * ((now * 3.0) as f32).sin().abs();
        f.set(Pad::top(TOP_RESTART), Rgb::ORANGE.scale(0.35));
        let play = if self.running && !self.paused { Rgb::GREEN.scale(0.8) } else { Rgb::GREEN.scale(0.25 + 0.5 * pulse) };
        f.set(Pad::top(TOP_PLAY), if self.song.is_some() { play } else { Rgb::GREEN.scale(0.15) });
        f.set(Pad::top(TOP_PREV), Rgb::BLUE.scale(0.45));
        f.set(Pad::top(TOP_NEXT), Rgb::BLUE.scale(0.45));
        for (k, m) in Mode::ALL.iter().enumerate() {
            let c = if *m == self.mode { m.color() } else { m.color().scale(0.12) };
            f.set(Pad::top(TOP_MODE_FIRST + k as u8), c);
        }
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

/// Rustige regenboog-animatie als er nog geen liedje geladen is.
pub fn idle_animation(f: &mut Frame, now: f64) {
    for p in Pad::all_grid() {
        let (c, r) = p.grid_pos().unwrap();
        let h = ((c as f64 + r as f64) / 16.0 + now * 0.08).fract() as f32;
        let wave = (((c as f64 - 3.5).hypot(r as f64 - 3.5) - now * 2.0).sin() * 0.5 + 0.5) as f32;
        f.set(p, Rgb::hsv(h, 0.85, 0.12 + 0.3 * wave));
    }
}

/// Doelen voor de ritme-modus: op de tellen (makkelijk: maten) op verspreide pads.
pub fn make_targets(a: &Analysis, m: &SongMap, d: Difficulty, key: &str) -> Vec<Target> {
    let mut times: Vec<(f64, f32)> = Vec::new();
    let first_ok = 0.6;
    match d {
        Difficulty::Easy => {
            for (i, &b) in a.bars.iter().enumerate() {
                if b >= first_ok {
                    times.push((b, 1.0));
                }
                // Halverwege de maat ook (tel 3) bij hoge energie.
                let e = a.section_at_bar(i).and_then(|s| a.sections.get(s)).map(|s| s.energy).unwrap_or(0.5);
                if e > 0.75 {
                    let mid = (b + a.bar_end(i)) / 2.0;
                    if mid >= first_ok && mid < a.duration - 0.2 {
                        times.push((mid, 0.6));
                    }
                }
            }
        }
        Difficulty::Normal => {
            for (i, &b) in a.beats.iter().enumerate() {
                let e = a.energy_at(b);
                let s = a.beat_strength.get(i).copied().unwrap_or(0.5);
                // Stille tellen overslaan.
                if b >= first_ok && (e > 0.08 || s > 0.3) {
                    times.push((b, s));
                }
            }
        }
        Difficulty::Hard | Difficulty::Expert => {
            for (i, &b) in a.beats.iter().enumerate() {
                if b >= first_ok && a.energy_at(b) > 0.05 {
                    times.push((b, a.beat_strength.get(i).copied().unwrap_or(0.5)));
                }
            }
            let thr = if d == Difficulty::Hard { 0.55 } else { 0.3 };
            let half = a.beat_period() / 2.0;
            for &(t, s) in &a.onsets {
                if s < thr || t < first_ok {
                    continue;
                }
                // Op een halve tel uitlijnen.
                let b = a.beat_at(t);
                let base = a.beats.get(b).copied().unwrap_or(t);
                let q = base + ((t - base) / half).round() * half;
                times.push((q, s));
            }
        }
    }
    times.sort_by(|x, y| x.0.total_cmp(&y.0));
    let min_gap = match d {
        Difficulty::Easy => 0.5,
        Difficulty::Normal => 0.25,
        Difficulty::Hard => 0.18,
        Difficulty::Expert => 0.12,
    };
    let mut filtered: Vec<(f64, f32)> = Vec::new();
    for (t, s) in times {
        if t >= a.duration - 0.1 {
            continue;
        }
        if let Some(last) = filtered.last()
            && t - last.0 < min_gap {
                continue;
            }
        filtered.push((t, s));
    }
    // Pads kiezen: verspreid, niet dezelfde als de laatste paar, deterministisch per liedje.
    let mut rng = Rng::new(util::fnv1a(key.as_bytes()) ^ d as u64);
    let mut recent: Vec<Pad> = Vec::new();
    let mut out = Vec::with_capacity(filtered.len());
    for (t, _s) in filtered {
        let mut best = Pad::grid(rng.below(8) as u8, rng.below(8) as u8);
        for _ in 0..12 {
            let cand = Pad::grid(rng.below(8) as u8, rng.below(8) as u8);
            let ok = !recent.contains(&cand) && recent.last().is_none_or(|l| l.distance(cand) >= 2.0 && l.distance(cand) <= 5.5);
            if ok {
                best = cand;
                break;
            }
        }
        recent.push(best);
        if recent.len() > 4 {
            recent.remove(0);
        }
        let bar = a.bar_at(t);
        let label = a.section_at_bar(bar).and_then(|s| a.sections.get(s)).map(|s| s.label).unwrap_or(0);
        let color = m.label_colors.get(label).copied().unwrap_or(Rgb::CYAN);
        out.push(Target { time: t, pad: best, color, judged: None });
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
        track: Track {
            path: "demo".into(),
            title: "Demo".into(),
            artist: String::new(),
            duration,
            size: 0,
            mtime: 0,
            bpm: Some(bpm as f32),
        },
        key: format!("demo-{bpm}"),
        analysis,
        map,
        buffer: SongBuffer::new(audio.samples),
        rate,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
            press(&mut g, pad, now);
            g.update(now + 0.02);
        }
        assert_eq!(g.cursor, 12);
        assert_eq!(g.stats.counts[Judgement::Perfect as usize], 11, "{:?}", g.stats);
        assert_eq!(g.stats.combo, 11);
        // Verkeerde pad: telt als fout, cursor blijft.
        let wrong = Pad::all_grid().find(|p| *p != next_pad(&g)).unwrap();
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
        press(&mut g, Pad::top(TOP_PLAY), 1.0);
        assert!(g.running);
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
}
