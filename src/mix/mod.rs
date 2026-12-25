//! De Looper: sporen met stukjes geluid en noten, op een tijdlijn of als loops.
//!
//! Alles staat in tellen, niet in seconden: verander je het tempo, dan gaat alles mee. Een sessie
//! bewaart zichzelf als JSON in de map `looper`; het geluid zelf blijft waar het is (je muziek) of
//! staat als opname in `looper/opnames`.

pub mod live;
pub mod render;
pub mod source;

pub use source::{Grid, Source, SourceCache};

use crate::analysis::key::SongKey;
use crate::audio::fx::{MasterFx, TrackFx};
use crate::audio::instruments::{Sound, Synth};
use crate::device::Rgb;
use crate::util;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// Loops per spoor (even veel als er rijen op de Launchpad voor zijn).
pub const SLOTS: usize = 6;
/// Sporen in het loopscherm (kolommen op de Launchpad).
pub const COLUMNS: usize = 8;
pub const MAX_LANES: usize = crate::audio::rack::MAX_LANES;
/// Tellen per maat.
pub const BAR: f64 = 4.0;
pub const BPM_RANGE: std::ops::RangeInclusive<f64> = 40.0..=220.0;

/// Een noot in een loop, in tellen.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Note {
    pub at: f64,
    pub len: f64,
    pub key: u8,
    pub vel: u8,
    /// MIDI-kanaal waarop het keyboard speelde (voor terugspelen op het keyboard).
    #[serde(default)]
    pub ch: u8,
}

/// Welk tempo een stuk geluid van zichzelf heeft.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum Tempo {
    /// Niet rekken: klinkt altijd even snel.
    Free,
    /// Vast tempo; tel 0 ligt op `anchor` seconden.
    Fixed { bpm: f64, anchor: f64 },
    /// De tellen van het liedje zelf; `factor` 2 of 0,5 = dubbel of half tellen.
    Song { factor: f64 },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AudioClip {
    pub source: Source,
    pub tempo: Tempo,
    /// Alleen dit stuk (van, lengte) in tellen, steeds herhaald.
    #[serde(default)]
    pub cut: Option<(f64, f64)>,
}

/// Een klank van het keyboard zoals die bij het opnemen stond (bank MSB, bank LSB, programma).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Voice {
    pub ch: u8,
    pub msb: u8,
    pub lsb: u8,
    pub program: u8,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Pattern {
    /// Lengte van de herhaling in tellen.
    pub period: f64,
    pub notes: Vec<Note>,
    #[serde(default)]
    pub voices: Vec<Voice>,
}

impl Pattern {
    /// Noten naar het dichtstbijzijnde punt trekken. `grid` in tellen (0,25 = zestiende).
    pub fn quantize(&mut self, grid: f64) {
        for n in &mut self.notes {
            n.at = ((n.at / grid).round() * grid).rem_euclid(self.period.max(grid));
        }
        self.sort();
    }

    pub fn transpose(&mut self, semitones: i32) {
        for n in &mut self.notes {
            n.key = (i32::from(n.key) + semitones).clamp(0, 127) as u8;
        }
    }

    fn sort(&mut self) {
        self.notes.sort_by(|a, b| a.at.total_cmp(&b.at).then(a.key.cmp(&b.key)));
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Content {
    Audio(AudioClip),
    Notes(Pattern),
}

/// Een stukje op de tijdlijn of in een loopvakje. Tijden in tellen.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Clip {
    pub id: u32,
    pub name: String,
    pub start: f64,
    pub len: f64,
    /// Op welke tel van de inhoud het begint.
    #[serde(default)]
    pub offset: f64,
    #[serde(default = "one")]
    pub gain: f32,
    #[serde(default)]
    pub fade_in: f64,
    #[serde(default)]
    pub fade_out: f64,
    /// Halve tonen.
    #[serde(default)]
    pub pitch: f32,
    pub content: Content,
}

fn one() -> f32 {
    1.0
}

impl Clip {
    pub fn new(name: impl Into<String>, start: f64, len: f64, content: Content) -> Self {
        Self { id: 0, name: name.into(), start, len, offset: 0.0, gain: 1.0, fade_in: 0.0, fade_out: 0.0, pitch: 0.0, content }
    }

    pub fn end(&self) -> f64 {
        self.start + self.len
    }

    /// Lengte van de herhaling (0 = herhaalt niet).
    pub fn period(&self) -> f64 {
        match &self.content {
            Content::Audio(a) => a.cut.map_or(0.0, |c| c.1),
            Content::Notes(p) => p.period,
        }
    }

    pub fn notes(&self) -> Option<&Pattern> {
        match &self.content {
            Content::Notes(p) => Some(p),
            Content::Audio(_) => None,
        }
    }

    /// Op `at` (tellen op de tijdlijn) in tweeën; geeft het tweede deel.
    fn split(&mut self, at: f64) -> Option<Clip> {
        if at <= self.start + 0.01 || at >= self.end() - 0.01 {
            return None;
        }
        let mut b = self.clone();
        let cut = at - self.start;
        b.start = at;
        b.len = self.len - cut;
        b.offset += cut;
        b.fade_in = 0.0;
        self.len = cut;
        self.fade_out = 0.0;
        self.fade_in = self.fade_in.min(cut);
        b.fade_out = b.fade_out.min(b.len);
        Some(b)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Lane {
    pub id: u32,
    pub name: String,
    pub color: Rgb,
    /// Waarmee gespeelde noten klinken.
    pub sound: Sound,
    #[serde(default = "one")]
    pub gain: f32,
    #[serde(default)]
    pub mute: bool,
    #[serde(default)]
    pub solo: bool,
    #[serde(default)]
    pub fx: TrackFx,
    #[serde(default)]
    pub clips: Vec<Clip>,
    #[serde(default)]
    pub slots: Vec<Option<Clip>>,
}

impl Lane {
    pub fn slot(&self, i: usize) -> Option<&Clip> {
        self.slots.get(i)?.as_ref()
    }

    /// Wat er onder de naam staat: het instrument, of "Geluid" als er alleen geluid op ligt.
    pub fn about(&self) -> String {
        let mut all = self.clips.iter().chain(self.slots.iter().flatten()).peekable();
        if all.peek().is_some() && all.all(|c| c.notes().is_none()) && self.sound != Sound::Input { t!("Geluid", "Audio").into() } else { self.sound.name() }
    }

    pub fn empty(&self) -> bool {
        self.clips.is_empty() && self.slots.iter().all(|s| s.is_none())
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Session {
    pub id: String,
    pub name: String,
    pub bpm: f64,
    /// Toonsoort waar nieuwe liedjes naartoe geschoven worden.
    pub key: Option<SongKey>,
    pub lanes: Vec<Lane>,
    pub next_id: u32,
    /// Dit stuk van de tijdlijn herhalen (tellen).
    pub region: Option<(f64, f64)>,
    pub echo: MasterFx,
    /// Wanneer voor het laatst aangepast (seconden sinds 1970).
    pub modified: u64,
}

impl Default for Session {
    fn default() -> Self {
        Self { id: String::new(), name: String::new(), bpm: 120.0, key: None, lanes: Vec::new(), next_id: 1, region: None, echo: MasterFx::default(), modified: 0 }
    }
}

/// Kleuren voor nieuwe sporen.
const COLORS: [Rgb; 8] =
    [Rgb::new(90, 130, 255), Rgb::new(255, 95, 60), Rgb::new(40, 205, 130), Rgb::new(255, 185, 30), Rgb::new(190, 95, 255), Rgb::new(30, 200, 235), Rgb::new(255, 90, 160), Rgb::new(170, 215, 50)];

impl Session {
    /// Nieuwe sessie met drie sporen om meteen te beginnen.
    pub fn fresh(name: impl Into<String>) -> Self {
        let mut s = Self { id: new_id(), name: name.into(), modified: now_secs(), ..Default::default() };
        s.add_lane("Drums", Sound::Drums);
        s.add_lane(t!("Bas", "Bass"), Sound::Synth(Synth::Bass));
        s.add_lane("Piano", Sound::Synth(Synth::Piano));
        s
    }

    /// Hetzelfde, los van het tijdstip van bewaren en interne nummering?
    pub fn same(&self, o: &Self) -> bool {
        self.id == o.id && self.name == o.name && self.bpm == o.bpm && self.key == o.key && self.region == o.region && self.echo == o.echo && self.lanes == o.lanes
    }

    fn id(&mut self) -> u32 {
        self.next_id += 1;
        self.next_id - 1
    }

    /// Spoor toevoegen; geeft de plek.
    pub fn add_lane(&mut self, name: impl Into<String>, sound: Sound) -> usize {
        let id = self.id();
        let color = COLORS.into_iter().min_by_key(|c| self.lanes.iter().filter(|l| l.color == *c).count()).unwrap_or(COLORS[0]);
        self.lanes.push(Lane { id, name: name.into(), color, sound, gain: 1.0, mute: false, solo: false, fx: TrackFx::default(), clips: Vec::new(), slots: Vec::new() });
        self.lanes.len() - 1
    }

    /// Is dit spoor te horen (dempen en solo)?
    pub fn audible(&self, lane: usize) -> bool {
        let Some(l) = self.lanes.get(lane) else { return false };
        !l.mute && (l.solo || !self.lanes.iter().any(|x| x.solo))
    }

    /// Clip op een spoor zetten. Wat eronder ligt maakt plaats, zoals in een videobewerker.
    pub fn place(&mut self, lane: usize, mut clip: Clip) -> u32 {
        clip.id = self.id();
        clip.start = clip.start.max(0.0);
        let id = clip.id;
        if lane < self.lanes.len() {
            self.make_room(lane, clip.start, clip.end(), &[]);
            self.lanes[lane].clips.push(clip);
            sort(&mut self.lanes[lane].clips);
        }
        id
    }

    /// Ruimte maken op een spoor: clips tussen `from` en `to` inkorten, splitsen of weghalen.
    pub fn make_room(&mut self, lane: usize, from: f64, to: f64, keep: &[u32]) {
        let Some(l) = self.lanes.get(lane) else { return };
        if !l.clips.iter().any(|c| !keep.contains(&c.id) && c.start < to - 1e-6 && c.end() > from + 1e-6) {
            return;
        }
        let old = std::mem::take(&mut self.lanes[lane].clips);
        let mut out = Vec::with_capacity(old.len() + 1);
        for mut c in old {
            if keep.contains(&c.id) || c.start >= to - 1e-6 || c.end() <= from + 1e-6 {
                out.push(c);
                continue;
            }
            let after = if c.end() > to { tail_from(&c, to) } else { None };
            if c.start < from {
                c.len = from - c.start;
                c.fade_out = 0.0;
                c.fade_in = c.fade_in.min(c.len);
                out.push(c);
            }
            if let Some(mut a) = after {
                a.id = self.id();
                out.push(a);
            }
        }
        sort(&mut out);
        self.lanes[lane].clips = out;
    }

    pub fn find(&self, id: u32) -> Option<(usize, &Clip)> {
        self.lanes.iter().enumerate().find_map(|(i, l)| l.clips.iter().find(|c| c.id == id).map(|c| (i, c)))
    }

    pub fn find_mut(&mut self, id: u32) -> Option<&mut Clip> {
        self.lanes.iter_mut().find_map(|l| l.clips.iter_mut().find(|c| c.id == id))
    }

    pub fn remove(&mut self, ids: &[u32]) {
        for l in &mut self.lanes {
            l.clips.retain(|c| !ids.contains(&c.id));
        }
    }

    /// Clips op `at` splitsen; geeft de nieuwe rechterdelen.
    pub fn split_at(&mut self, ids: &[u32], at: f64) -> Vec<u32> {
        let mut made = Vec::new();
        for l in 0..self.lanes.len() {
            let parts: Vec<Clip> = self.lanes[l].clips.iter_mut().filter(|c| ids.contains(&c.id)).filter_map(|c| c.split(at)).collect();
            for mut p in parts {
                p.id = self.id();
                made.push(p.id);
                self.lanes[l].clips.push(p);
            }
            sort(&mut self.lanes[l].clips);
        }
        made
    }

    /// Kopieën direct achter de gekozen clips; geeft de nieuwe.
    pub fn duplicate(&mut self, ids: &[u32]) -> Vec<u32> {
        let chosen: Vec<(usize, Clip)> = self.lanes.iter().enumerate().flat_map(|(i, l)| l.clips.iter().filter(|c| ids.contains(&c.id)).map(move |c| (i, c.clone()))).collect();
        let (from, to) = chosen.iter().fold((f64::MAX, 0.0f64), |(a, b), (_, c)| (a.min(c.start), b.max(c.end())));
        chosen
            .into_iter()
            .map(|(lane, mut c)| {
                c.start += to - from;
                self.place(lane, c)
            })
            .collect()
    }

    /// Clips schuiven in de tijd en eventueel naar een ander spoor. Wat eronder ligt maakt plaats.
    pub fn move_clips(&mut self, ids: &[u32], by: f64, lanes: i32) {
        let mut moving: Vec<(usize, Clip)> = Vec::new();
        for (i, l) in self.lanes.iter_mut().enumerate() {
            l.clips.retain(|c| {
                let m = ids.contains(&c.id);
                if m {
                    moving.push((i, c.clone()));
                }
                !m
            });
        }
        if moving.is_empty() {
            return;
        }
        let by = by.max(-moving.iter().map(|(_, c)| c.start).fold(f64::MAX, f64::min));
        let last = self.lanes.len() as i32 - 1;
        let (lo, hi) = moving.iter().fold((i32::MAX, 0), |(a, b), (i, _)| (a.min(*i as i32), b.max(*i as i32)));
        let lanes = lanes.clamp(-lo.min(last), (last - hi).max(0));
        for (i, mut c) in moving {
            c.start += by;
            let to = (i as i32 + lanes).clamp(0, last) as usize;
            self.make_room(to, c.start, c.end(), ids);
            self.lanes[to].clips.push(c);
            sort(&mut self.lanes[to].clips);
        }
    }

    /// Einde van de laatste clip (tellen).
    pub fn length(&self) -> f64 {
        self.lanes.iter().flat_map(|l| &l.clips).map(|c| c.end()).fold(0.0, f64::max)
    }

    pub fn has_loops(&self) -> bool {
        self.lanes.iter().any(|l| l.slots.iter().any(|s| s.is_some()))
    }

    pub fn set_slot(&mut self, lane: usize, slot: usize, mut clip: Option<Clip>) {
        if let Some(c) = &mut clip {
            c.id = self.id();
        }
        if let Some(l) = self.lanes.get_mut(lane) {
            if l.slots.len() < SLOTS {
                l.slots.resize(SLOTS, None);
            }
            if let Some(s) = l.slots.get_mut(slot) {
                *s = clip;
            }
        }
    }

    /// Elke bron in deze sessie.
    pub fn sources_mut(&mut self) -> impl Iterator<Item = &mut Source> {
        self.lanes.iter_mut().flat_map(|l| l.clips.iter_mut().chain(l.slots.iter_mut().flatten())).filter_map(|c| match &mut c.content {
            Content::Audio(a) => Some(&mut a.source),
            Content::Notes(_) => None,
        })
    }

    /// Een beschadigd of met de hand aangepast bestand bruikbaar maken.
    fn sanitize(&mut self) {
        if !self.bpm.is_finite() {
            self.bpm = 120.0;
        }
        self.bpm = self.bpm.clamp(*BPM_RANGE.start(), *BPM_RANGE.end());
        self.lanes.truncate(MAX_LANES);
        for l in &mut self.lanes {
            l.gain = if l.gain.is_finite() { l.gain.clamp(0.0, 2.0) } else { 1.0 };
            l.slots.truncate(SLOTS);
            let good = |c: &Clip| {
                let numbers = [c.start, c.len, c.offset, c.fade_in, c.fade_out, c.period(), f64::from(c.gain), f64::from(c.pitch)];
                numbers.iter().all(|x| x.is_finite() && x.abs() < 1e6) && c.len > 0.0 && c.start >= 0.0
            };
            l.clips.retain(good);
            for s in &mut l.slots {
                if s.as_ref().is_some_and(|c| !good(c)) {
                    *s = None;
                }
            }
            sort(&mut l.clips);
        }
        let top = self.lanes.iter().flat_map(|l| l.clips.iter().chain(l.slots.iter().flatten()).map(|c| c.id).chain([l.id])).max().unwrap_or(0);
        self.next_id = self.next_id.max(top + 1);
    }

    /// Een liedje (of sporen ervan) als clip, op tempo en in de toonsoort van de sessie.
    /// `fit` = toonhoogte aanpassen (niet bij drums).
    pub fn song_clip(&self, name: &str, source: Source, grid: Option<&Grid>, key: Option<SongKey>, duration: f64) -> Clip {
        let Some(grid) = grid else {
            return Clip::new(name, 0.0, (duration * self.bpm / 60.0).max(1.0), Content::Audio(AudioClip { source, tempo: Tempo::Free, cut: None }));
        };
        let factor = tempo_factor(grid.bpm, self.bpm);
        let g = grid.clone().scaled(factor);
        let drums = matches!(&source, Source::Song { parts, .. } if !parts.is_empty() && parts.iter().all(|p| p.is_drums()));
        let pitch = match (key, self.key) {
            (Some(a), Some(b)) if !drums => a.shift_to(b) as f32,
            _ => 0.0,
        };
        // Begint het liedje met een opmaat, dan hoort die bij de maat ervoor.
        let first = (g.beat(0.0) / BAR).floor() * BAR;
        let len = g.beat(duration) - first;
        let mut c = Clip::new(name, 0.0, len.max(1.0), Content::Audio(AudioClip { source, tempo: Tempo::Song { factor }, cut: None }));
        c.offset = first;
        c.pitch = pitch;
        c
    }
}

/// Het stuk van een clip vanaf `at`.
fn tail_from(c: &Clip, at: f64) -> Option<Clip> {
    let mut a = c.clone();
    if at <= a.start {
        return Some(a);
    }
    a.split(at)
}

fn sort(clips: &mut [Clip]) {
    clips.sort_by(|a, b| a.start.total_cmp(&b.start));
}

/// Dubbel, half of gewoon tellen: wat het dichtst bij het tempo van de sessie komt.
pub fn tempo_factor(song: f64, session: f64) -> f64 {
    [1.0, 0.5, 2.0].into_iter().min_by(|a, b| off(song * a, session).total_cmp(&off(song * b, session))).unwrap_or(1.0)
}

/// Hoe ver twee tempo's uit elkaar liggen (0 = gelijk).
fn off(a: f64, b: f64) -> f64 {
    (a / b.max(1.0)).ln().abs()
}

pub fn new_id() -> String {
    let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
    format!("{:x}", t)
}

pub fn now_secs() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

// ---------- op schijf ----------

pub fn dir() -> PathBuf {
    util::data_dir().join("looper")
}

pub fn takes_dir() -> PathBuf {
    dir().join("opnames")
}

fn file(id: &str) -> PathBuf {
    dir().join(format!("{id}.json"))
}

pub fn save(s: &Session) -> anyhow::Result<()> {
    std::fs::create_dir_all(dir())?;
    util::save_json(&file(&s.id), s)
}

pub fn load(id: &str) -> Option<Session> {
    let mut s: Session = util::load_kept(&file(id), "Looper")?;
    s.id = id.to_string();
    s.sanitize();
    Some(s)
}

/// Alle sessies, nieuwste eerst.
pub fn list() -> Vec<Session> {
    let Ok(rd) = std::fs::read_dir(dir()) else { return Vec::new() };
    let mut v: Vec<Session> = rd.flatten().filter(|e| e.path().extension().is_some_and(|x| x == "json")).filter_map(|e| load(e.path().file_stem()?.to_str()?)).collect();
    v.sort_by_key(|s| std::cmp::Reverse(s.modified));
    v
}

/// Verwijderen: gaat naar de prullenbak van de Looper, zodat het terug kan.
pub fn trash(id: &str) {
    let bin = dir().join("verwijderd");
    let _ = std::fs::create_dir_all(&bin);
    let _ = std::fs::rename(file(id), bin.join(format!("{id}.json")));
}

pub fn restore(id: &str) {
    let _ = std::fs::rename(dir().join("verwijderd").join(format!("{id}.json")), file(id));
}

/// Verplaatste liedjes: sessies blijven ze vinden.
pub fn follow_moved(moved: &[crate::song::moved::Moved]) {
    for mut s in list() {
        let mut changed = false;
        for src in s.sources_mut() {
            for m in moved {
                changed |= src.follow(m);
            }
        }
        if changed {
            let _ = save(&s);
        }
    }
}

// ---------- ongedaan maken ----------

/// Stappen terug en vooruit. Een stap is de hele sessie; die is klein (geluid zit er niet in).
#[derive(Default)]
pub struct History {
    back: Vec<Session>,
    forward: Vec<Session>,
}

impl History {
    /// `before` = de sessie vóór de aanpassing.
    pub fn push(&mut self, before: Session) {
        if self.back.last().is_some_and(|b| b.same(&before)) {
            return;
        }
        self.back.push(before);
        if self.back.len() > 200 {
            self.back.remove(0);
        }
        self.forward.clear();
    }

    pub fn undo(&mut self, now: &mut Session) -> bool {
        let Some(s) = self.back.pop() else { return false };
        self.forward.push(std::mem::replace(now, s));
        true
    }

    pub fn redo(&mut self, now: &mut Session) -> bool {
        let Some(s) = self.forward.pop() else { return false };
        self.back.push(std::mem::replace(now, s));
        true
    }

    pub fn can_undo(&self) -> bool {
        !self.back.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.forward.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn clip(start: f64, len: f64) -> Clip {
        Clip::new("x", start, len, Content::Notes(Pattern { period: 4.0, ..Default::default() }))
    }

    fn spans(s: &Session, lane: usize) -> Vec<(f64, f64, f64)> {
        s.lanes[lane].clips.iter().map(|c| (c.start, c.end(), c.offset)).collect()
    }

    #[test]
    fn placing_a_clip_makes_room() {
        let mut s = Session::fresh("t");
        s.place(0, clip(0.0, 16.0));
        s.place(0, clip(4.0, 4.0));
        assert_eq!(spans(&s, 0), [(0.0, 4.0, 0.0), (4.0, 8.0, 0.0), (8.0, 16.0, 8.0)], "het lange stuk gaat eromheen");
        s.place(0, clip(2.0, 20.0));
        assert_eq!(spans(&s, 0), [(0.0, 2.0, 0.0), (2.0, 22.0, 0.0)]);
        let ids: std::collections::HashSet<u32> = s.lanes[0].clips.iter().map(|c| c.id).collect();
        assert_eq!(ids.len(), 2);
    }

    #[test]
    fn split_duplicate_and_move() {
        let mut s = Session::fresh("t");
        let a = s.place(0, clip(4.0, 8.0));
        let b = s.split_at(&[a], 6.0)[0];
        assert_eq!(spans(&s, 0), [(4.0, 6.0, 0.0), (6.0, 12.0, 2.0)]);
        let c = s.duplicate(&[a, b]);
        assert_eq!(spans(&s, 0)[2..], [(12.0, 14.0, 0.0), (14.0, 20.0, 2.0)]);
        // Naar een ander spoor en niet vóór het begin.
        s.move_clips(&c, -100.0, 1);
        assert_eq!(spans(&s, 1), [(0.0, 2.0, 0.0), (2.0, 8.0, 2.0)]);
        s.move_clips(&c, 0.0, 99);
        assert_eq!(spans(&s, 2).len(), 2, "niet voorbij het laatste spoor");
        s.remove(&c);
        assert_eq!(s.length(), 12.0);
    }

    #[test]
    fn songs_land_on_tempo_and_in_key() {
        let mut s = Session::fresh("t");
        s.bpm = 90.0;
        s.key = Some(SongKey { tonic: 0, minor: false });
        let src = |parts: &[crate::song::parts::Part]| Source::song("k", std::path::Path::new("a.mp3"), parts);
        // 176 BPM hoort bij 90 als 88; de eerste hele maat begint na een opmaat van een tel.
        let g = Grid::fixed(176.0, 0.3409);
        let c = s.song_clip("a", src(&[]), Some(&g), Some(SongKey { tonic: 2, minor: false }), 60.0);
        assert!(matches!(&c.content, Content::Audio(a) if a.tempo == Tempo::Song { factor: 0.5 }));
        assert_eq!((c.offset, c.pitch), (-4.0, -2.0));
        let d = s.song_clip("a", src(&[crate::song::parts::Part::Drums]), Some(&g), Some(SongKey { tonic: 2, minor: false }), 60.0);
        assert_eq!(d.pitch, 0.0, "drums houden hun klank");
    }

    #[test]
    fn undo_goes_back_and_forward() {
        let mut s = Session::fresh("t");
        let mut h = History::default();
        let before = s.clone();
        s.bpm = 140.0;
        h.push(before);
        assert!(h.undo(&mut s) && s.bpm == 120.0);
        assert!(h.redo(&mut s) && s.bpm == 140.0 && !h.can_redo());
    }

    #[test]
    fn broken_files_do_not_hurt() {
        let mut s = Session::fresh("t");
        s.bpm = f64::NAN;
        s.lanes[0].clips = vec![clip(f64::INFINITY, 1.0), clip(1.0, -3.0), clip(2.0, 1.0)];
        s.lanes[0].clips[2].id = 500;
        s.sanitize();
        assert_eq!((s.bpm, s.lanes[0].clips.len(), s.next_id), (120.0, 1, 501));
        let text = serde_json::to_string(&s).unwrap();
        assert_eq!(serde_json::from_str::<Session>(&text).unwrap(), s);
    }

    #[test]
    fn quantize_wraps_the_last_note_to_the_start() {
        let n = |at| Note { at, len: 0.5, key: 60, vel: 100, ch: 0 };
        let mut p = Pattern { period: 4.0, notes: vec![n(0.97), n(3.95)], voices: vec![] };
        p.quantize(0.25);
        assert_eq!(p.notes.iter().map(|n| n.at).collect::<Vec<_>>(), [0.0, 1.0]);
    }
}
