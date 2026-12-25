//! Samples: stukjes uit liedjes op de pads. Een bord is een set van hooguit 64 pads; het bewaart
//! alleen waar elk stukje vandaan komt, het geluid zelf wordt er bij het openen uit geknipt.

pub mod apart;
pub mod beat;
pub mod lay;
pub mod rhythm;

pub use apart::is_beat;
pub use beat::Beat;
pub use lay::Cat;

use crate::analysis::stems::{DrumHit, DrumKind};
use crate::audio::SongBuffer;
use crate::audio::warp::{self, ClipRender, WarpPiece};
use crate::device::{Pad, Rgb};
use crate::mix::{Source, SourceCache, new_id, now_secs};
use crate::song::parts::{Info, Part, WAVE_RATE};
use crate::util;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// Hoe een pad speelt.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum PadMode {
    /// Eén tik speelt het hele stukje.
    Once,
    /// Klinkt zolang je vasthoudt.
    Hold,
    /// Blijft herhalen tot je weer drukt.
    Loop,
}

impl PadMode {
    pub const ALL: [PadMode; 3] = [PadMode::Once, PadMode::Hold, PadMode::Loop];

    pub fn name(self) -> &'static str {
        match self {
            PadMode::Once => t!("Eén keer", "Once"),
            PadMode::Hold => t!("Vasthouden", "Hold"),
            PadMode::Loop => t!("Herhalen", "Repeat"),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SamplePad {
    pub pad: Pad,
    pub name: String,
    pub color: Rgb,
    pub source: Source,
    /// Seconden in de bron.
    pub start: f64,
    pub end: f64,
    #[serde(default = "one")]
    pub gain: f32,
    /// Halve tonen.
    #[serde(default)]
    pub pitch: f32,
    pub mode: PadMode,
    /// Pads met hetzelfde nummer kappen elkaar af (0 = niet).
    #[serde(default)]
    pub choke: u8,
    #[serde(default)]
    pub reverse: bool,
    /// Soort klank: bepaalt de rij en de kleur, en waar je hem terugvindt.
    #[serde(default)]
    pub cat: Option<Cat>,
    /// Elk moment (seconden) waarop deze klank in het liedje klinkt. Leeg = alleen waar hij vandaan komt.
    #[serde(default)]
    pub times: Vec<f64>,
    /// Uit elkaar gehaald: de hele beat en zijn delen hebben hetzelfde nummer (0 = niet).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub set: u32,
    /// Een zelfgemaakte beat, met de klappen uit dit stuk van het liedje.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub beat: Option<Beat>,
}

fn is_zero(n: &u32) -> bool {
    *n == 0
}

impl SamplePad {
    /// Een pad zonder iets bijzonders, om vanuit te beginnen.
    pub fn blank() -> Self {
        Self {
            pad: Pad::grid(0, 0),
            name: String::new(),
            color: Rgb::new(90, 130, 255),
            source: Source::File { path: PathBuf::new() },
            start: 0.0,
            end: 1.0,
            gain: 1.0,
            pitch: 0.0,
            mode: PadMode::Once,
            choke: 0,
            reverse: false,
            cat: None,
            times: Vec::new(),
            set: 0,
            beat: None,
        }
    }

    /// Een losse drumklap uit een liedje (geen beat of deel daarvan): die klinkt even hard als de andere
    /// losse drums, hoe zacht hij ook in het liedje zat.
    pub fn loose_drum(&self) -> Option<DrumKind> {
        let whole = self.mode != PadMode::Once || self.beat.is_some() || self.is_part() || !matches!(self.source, Source::Song { .. });
        Cat::of(self).and_then(Cat::kind).filter(|_| !whole)
    }

    /// De naam zoals je hem ziet. Een naam die PadPlay zelf gaf ("Zang 3") staat in de taal van de app; wat
    /// je zelf typte blijft zoals het is.
    pub fn shown(&self) -> String {
        const GIVEN: [(&str, &str); 6] = [("Bas", "Bass"), ("Zang", "Vocal"), ("Melodie", "Melody"), ("Stuk", "Piece"), ("Mijn beat", "My beat"), ("Percussie", "Percussion")];
        if let Some((word, nr)) = self.name.rsplit_once(' ').filter(|(_, nr)| nr.parse::<u32>().is_ok())
            && let Some((nl, en)) = GIVEN.into_iter().find(|g| g.0 == word || g.1 == word)
        {
            return format!("{} {nr}", t!(nl, en));
        }
        if matches!(self.name.as_str(), "Hele beat" | "Whole beat") { t!("Hele beat", "Whole beat").into() } else { self.name.clone() }
    }

    /// De momenten waarop deze klank in het liedje klinkt.
    pub fn moments(&self) -> &[f64] {
        if self.times.is_empty() { std::slice::from_ref(&self.start) } else { &self.times }
    }

    /// Klinkt deze klank op songtijd `t`? Zo ja: hoeveel seconden al.
    pub fn heard(&self, t: f64) -> Option<f64> {
        // Een zelfgemaakte beat zit niet in het liedje.
        if self.beat.is_some() {
            return None;
        }
        let m = self.moments();
        let i = m.partition_point(|x| *x <= t).checked_sub(1)?;
        Some(t - m[i]).filter(|d| *d < self.end - self.start)
    }

    /// Over hoeveel seconden deze klank weer komt.
    pub fn coming(&self, t: f64) -> Option<f64> {
        if self.beat.is_some() {
            return None;
        }
        let m = self.moments();
        m.get(m.partition_point(|x| *x <= t)).map(|x| x - t)
    }
}

fn one() -> f32 {
    1.0
}

/// Pad geteld vanaf linksonder (0..8).
pub fn from_bottom(x: u8, y: u8) -> Pad {
    Pad::grid(x, 7 - y)
}

/// Nummer van een pad als noot in de Looper.
pub fn pad_note(p: Pad) -> u8 {
    p.x + p.y * 8
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Board {
    pub id: String,
    pub name: String,
    /// Het liedje dat open stond: (sleutel, pad, titel).
    pub song: Option<(String, PathBuf, String)>,
    pub pads: Vec<SamplePad>,
    pub modified: u64,
    /// Hoe de klanken gekozen zijn; oudere borden krijgen bij het openen de betere keuze.
    pub version: u32,
    /// Van dit liedje blijft het bord, ook al leg je er klanken van een ander liedje bij.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub of: Option<String>,
}

/// 1: een drumpad speelt de klap die het meest op alle andere van zijn groep lijkt.
const VERSION: u32 = 1;

/// Langste stukje op een pad (seconden).
pub const MAX_SECS: f64 = 60.0;

impl Board {
    /// Zo heet een nieuw bord tot het een liedje heeft, in elke taal.
    pub const NEW: (&str, &str) = ("Nieuw bord", "New board");

    pub fn fresh(name: impl Into<String>) -> Self {
        Self { id: new_id(), name: name.into(), modified: now_secs(), version: VERSION, ..Default::default() }
    }

    /// Van welk liedje dit bord is (sleutel en bestand): waar de meeste pads uit komen. Nog geen pads: het
    /// liedje dat open staat.
    pub fn home_song(&self) -> Option<(&str, &Path)> {
        let open = self.song.as_ref().map(|s| (s.0.as_str(), s.1.as_path()));
        let mut count: HashMap<&str, (usize, &Path)> = HashMap::new();
        for p in &self.pads {
            if let Source::Song { key, path, .. } = &p.source {
                count.entry(key).or_insert((0, path)).0 += 1;
            }
        }
        if let Some((key, (_, path))) = self.of.as_deref().and_then(|k| count.get_key_value(k)) {
            return Some((key, path));
        }
        count.into_iter().max_by_key(|(key, (n, _))| (*n, open.is_some_and(|o| o.0 == *key), *key)).map(|(key, (_, path))| (key, path)).or(open)
    }

    /// De sleutel van dat liedje.
    pub fn home(&self) -> Option<&str> {
        self.home_song().map(|h| h.0)
    }

    pub fn at(&self, pad: Pad) -> Option<usize> {
        self.pads.iter().position(|p| p.pad == pad)
    }

    /// Op een pad zetten (wat er stond gaat weg).
    pub fn put(&mut self, p: SamplePad) -> usize {
        self.pads.retain(|x| x.pad != p.pad);
        self.pads.push(p);
        self.pads.len() - 1
    }

    /// Nieuwe pads neerleggen in een vlak; wat daar stond gaat weg, de rest blijft. Een beat die je zelf
    /// maakte gooit PadPlay niet weg: die schuift op als zijn plek nodig is.
    pub fn lay(&mut self, area: lay::Area, pads: Vec<SamplePad>) {
        let own: Vec<SamplePad> = self.pads.iter().filter(|p| area.has(p.pad) && p.beat.is_some() && !p.is_part()).cloned().collect();
        self.pads.retain(|p| !area.has(p.pad));
        self.pads.extend(pads);
        for p in own {
            if let Some(pad) = Some(p.pad).filter(|q| self.at(*q).is_none()).or_else(|| self.free_for(Cat::Beat)) {
                self.put(SamplePad { pad, ..p });
            }
        }
    }

    /// Eerste vrije pad, linksonder beginnend.
    pub fn free(&self) -> Option<Pad> {
        (0..8).flat_map(|y| (0..8).map(move |x| from_bottom(x, y))).find(|p| self.at(*p).is_none())
    }

    /// Een vrije pad voor deze soort: naast wat er al van ligt, anders op een lege rij, anders waar het kan.
    pub fn free_for(&self, cat: Cat) -> Option<Pad> {
        let row = |y: u8| self.pads.iter().filter(move |p| p.pad.y == y);
        let open = |y: u8| (0..8).map(|x| from_bottom(x, y)).find(|p| self.at(*p).is_none());
        let line = |y: u8| from_bottom(0, y).y;
        let own = (0..8).filter(|y| row(line(*y)).any(|p| Cat::of(p) == Some(cat)) && row(line(*y)).all(|p| Cat::of(p) == Some(cat))).find_map(open);
        own.or_else(|| (0..8).find(|y| row(line(*y)).next().is_none()).and_then(open)).or_else(|| self.free())
    }
}

/// Zoveel harder moet een losse drumklap met deze piek om naast de andere pads goed te horen te zijn. Een
/// hi-hat klinkt scherp en hoeft dus minder hoog te komen dan een kick. Harder dan dit blijft zoals het is.
fn lift(kind: DrumKind, peak: f32) -> f32 {
    let goal = match kind {
        DrumKind::Kick => 0.63,
        DrumKind::Snare => 0.56,
        DrumKind::HiHat => 0.28,
        DrumKind::Perc => 0.45,
    };
    // Bijna stil: daar zit vooral ruis, die hoeft niet hard.
    if peak < 1e-3 { 1.0 } else { (goal / peak).clamp(1.0, 8.0) }
}

/// Het geluid van een pad.
pub fn render_pad(p: &SamplePad, cache: &SourceCache, rate: u32) -> anyhow::Result<SongBuffer> {
    render(p, cache, rate, true)
}

/// Hetzelfde, maar zo hard als in het liedje: voor tussen de andere klanken van dat liedje.
pub fn render_as_song(p: &SamplePad, cache: &SourceCache, rate: u32) -> anyhow::Result<SongBuffer> {
    render(p, cache, rate, false)
}

fn render(p: &SamplePad, cache: &SourceCache, rate: u32, lifted: bool) -> anyhow::Result<SongBuffer> {
    let len = (p.end - p.start).clamp(0.01, MAX_SECS);
    let (src, start) = match &p.beat {
        Some(b) => (SongBuffer::new(render_beat(b, p, len, cache, rate)?), 0.0),
        None => (cache.get(&p.source, rate)?, p.start.max(0.0)),
    };
    // Een zelfgemaakte beat loopt rond; daar zit geen rand aan.
    let round = p.beat.is_some() && p.pitch.abs() <= 0.005;
    let mut out = if p.pitch.abs() > 0.005 {
        let clip = ClipRender { pieces: vec![WarpPiece { at: 0.0, src: start, rate: 1.0 }], length: len, keep_pitch: true, fade_in: 0.0, fade_out: 0.0 };
        // Een losse klap klinkt beter als hij gewoon sneller of langzamer speelt, net als op een echte sampler.
        if len < 0.6 {
            let speed = 2f64.powf(f64::from(p.pitch) / 12.0);
            warp::render(&src, rate, &ClipRender { pieces: vec![WarpPiece { at: 0.0, src: start, rate: speed }], length: len / speed, keep_pitch: false, ..clip }, 1.0)
        } else {
            warp::stretch(&src, rate, &clip, p.pitch)
        }
    } else {
        // De lengte apart afronden: even lange stukken krijgen precies evenveel frames en blijven als lus gelijk.
        let a = (start * f64::from(rate)).round() as usize * 2;
        let b = a + (len * f64::from(rate)).round() as usize * 2;
        src.get(a.min(src.len())..b.min(src.len())).unwrap_or_default().to_vec()
    };
    if p.reverse {
        out.as_chunks_mut::<2>().0.reverse();
    }
    if let Some(kind) = p.loose_drum().filter(|_| lifted) {
        let up = lift(kind, out.iter().fold(0.0f32, |m, v| m.max(v.abs())));
        out.iter_mut().for_each(|v| *v *= up);
    }
    // Randen glad, tegen tikken.
    let frames = out.len() / 2;
    let edge = if round { 0 } else { (rate as usize / 500).min(frames / 2) };
    for i in 0..edge {
        let g = i as f32 / edge as f32;
        for c in 0..2 {
            out[i * 2 + c] *= g;
            out[(frames - 1 - i) * 2 + c] *= g;
        }
    }
    Ok(SongBuffer::new(out))
}

fn render_beat(b: &Beat, p: &SamplePad, secs: f64, cache: &SourceCache, rate: u32) -> anyhow::Result<Vec<f32>> {
    let track = |k: usize| {
        if !b.sounds(k) {
            return Ok(SongBuffer::default());
        }
        let mut s = p.source.clone();
        s.set_parts(&[Part::KIT[k]]);
        cache.get(&s, rate)
    };
    // Tegelijk inlezen: de eerste keer komen ze van schijf.
    let tracks: Vec<anyhow::Result<SongBuffer>> = std::thread::scope(|s| {
        let jobs: Vec<_> = (0..4).map(|k| s.spawn(move || track(k))).collect();
        jobs.into_iter().map(|j| j.join().unwrap_or_else(|_| Err(anyhow::anyhow!(t!("lezen mislukt", "reading failed"))))).collect()
    });
    let tracks: Vec<SongBuffer> = tracks.into_iter().collect::<anyhow::Result<_>>()?;
    let tracks: [SongBuffer; 4] = tracks.try_into().map_err(|_| anyhow::anyhow!(t!("lezen mislukt", "reading failed")))?;
    Ok(b.render(secs, rate, &tracks))
}

// ---------- vanzelf vullen ----------

pub fn part_color(p: Part) -> Rgb {
    match p {
        Part::Drums | Part::Kick | Part::Snare | Part::Hats | Part::Toms => Rgb::new(255, 90, 50),
        Part::Bass => Rgb::new(150, 80, 255),
        Part::Vocals => Rgb::new(40, 200, 255),
        Part::Rest => Rgb::new(50, 210, 120),
    }
}

/// De `n` sterkste hele maten die onderling verschillend klinken, op volgorde.
fn best_bars(wave: &[f32], bars: usize, len: usize, n: usize, time: &dyn Fn(usize) -> f64) -> Vec<usize> {
    let shape = |b: usize| -> Vec<f32> {
        let (t0, t1) = (time(b), time(b + len));
        (0..16).map(|k| peak(wave, t0 + (t1 - t0) * f64::from(k) / 16.0, t0 + (t1 - t0) * f64::from(k + 1) / 16.0)).collect()
    };
    let mut all: Vec<(usize, f32, Vec<f32>)> = (0..bars.saturating_sub(len - 1))
        .step_by(len)
        .map(|b| {
            let s = shape(b);
            (b, s.iter().sum::<f32>() / 16.0, s)
        })
        .filter(|x| x.1 > 0.04)
        .collect();
    all.sort_by(|a, b| b.1.total_cmp(&a.1));
    let mut chosen: Vec<usize> = Vec::new();
    // Eerst streng op verschil; zijn er dan te weinig, dan mag het meer op elkaar lijken.
    for strict in [0.10f32, 0.04, -1.0] {
        for i in 0..all.len() {
            let differs = |c: &usize| *c != i && all[*c].2.iter().zip(&all[i].2).map(|(x, y)| (x - y).abs()).sum::<f32>() / 16.0 > strict;
            if chosen.len() < n && chosen.iter().all(differs) {
                chosen.push(i);
            }
        }
    }
    let mut out: Vec<usize> = chosen.into_iter().map(|i| all[i].0).collect();
    out.sort_unstable();
    out
}

/// Uit één drumspoor geknipt: van net voor de klap tot aan de volgende, van welke soort ook.
pub fn hit_range(hits: &[DrumHit], h: &DrumHit, duration: f64) -> (f64, f64) {
    let start = (h.time - 0.004).max(0.0);
    let next = hits.iter().map(|o| o.time).find(|t| *t > h.time + 0.06).unwrap_or(duration);
    (start, (h.time + h.kind.length()).min(next - 0.008).max(start + 0.05).min(duration.max(start + 0.05)))
}

pub fn peak(wave: &[f32], from: f64, to: f64) -> f32 {
    let (a, b) = ((from.max(0.0) * WAVE_RATE) as usize, (to.max(0.0) * WAVE_RATE).ceil() as usize);
    wave.get(a.min(wave.len())..b.min(wave.len())).map_or(0.0, |w| w.iter().copied().fold(0.0, f32::max))
}

/// De `n` duidelijkste stukken met geluid tussen stiltes in (zinnen zang), op volgorde.
pub fn phrases(wave: &[f32], n: usize) -> Vec<(f64, f64)> {
    let top = wave.iter().copied().fold(0.0f32, f32::max);
    if top < 0.02 {
        return Vec::new();
    }
    let gate = (top * 0.12).max(0.012);
    let (gap, min) = ((0.28 * WAVE_RATE) as usize, (0.35 * WAVE_RATE) as usize);
    let longest = (8.0 * WAVE_RATE) as usize;
    let mut found: Vec<(usize, usize)> = Vec::new();
    let mut open: Option<(usize, usize)> = None;
    for (i, v) in wave.iter().enumerate() {
        if *v > gate {
            open = Some(open.map_or((i, i), |(a, _)| (a, i)));
        }
        if let Some((a, b)) = open
            && (i - b > gap || i - a >= longest || i + 1 == wave.len())
        {
            if b - a >= min {
                found.push((a, b));
            }
            open = None;
        }
    }
    let score = |(a, b): &(usize, usize)| wave[*a..=*b].iter().sum::<f32>();
    found.sort_by(|x, y| score(y).total_cmp(&score(x)));
    found.truncate(n);
    found.sort_unstable();
    let end = wave.len() as f64 / WAVE_RATE;
    found.into_iter().map(|(a, b)| ((a as f64 / WAVE_RATE - 0.03).max(0.0), (b as f64 / WAVE_RATE + 0.15).min(end))).collect()
}

// ---------- op schijf ----------

pub fn dir() -> PathBuf {
    util::data_dir().join("samples")
}

fn file(id: &str) -> PathBuf {
    dir().join(format!("{id}.json"))
}

pub fn save(b: &Board) -> anyhow::Result<()> {
    std::fs::create_dir_all(dir())?;
    util::save_json(&file(&b.id), b)
}

pub fn load(id: &str) -> Option<Board> {
    let mut b = read(id)?;
    if b.version < VERSION {
        b.version = VERSION;
        upgrade(&mut b);
    }
    Some(b)
}

fn read(id: &str) -> Option<Board> {
    let mut b: Board = util::load_kept(&file(id), "Samples")?;
    b.id = id.to_string();
    b.pads.retain(|p| p.pad.is_grid() && p.start.is_finite() && p.end.is_finite() && p.start >= 0.0 && p.end > p.start && p.gain.is_finite() && p.pitch.is_finite());
    for p in &mut b.pads {
        p.gain = p.gain.clamp(0.0, 2.0);
        p.pitch = p.pitch.clamp(-24.0, 24.0);
        // Borden van vroeger: de kleur van de soort zoals die nu overal is.
        if p.cat.is_none()
            && let Some(c) = Cat::of(p)
        {
            p.cat = Some(c);
            if c.kind().is_some_and(|k| p.color == crate::song::kit::kind_color(k)) {
                p.color = c.color();
            }
        }
        p.beat = p.beat.take().filter(Beat::valid);
        p.times.retain(|t| t.is_finite());
        p.times.sort_by(f64::total_cmp);
    }
    Some(b)
}

fn upgrade(b: &mut Board) {
    let mut infos: HashMap<String, Option<Info>> = HashMap::new();
    for p in &mut b.pads {
        let Source::Song { key, parts, .. } = &p.source else { continue };
        if parts.as_slice() != [Part::Drums] {
            continue;
        }
        if let Some(info) = infos.entry(key.clone()).or_insert_with(|| crate::song::parts::info(key)) {
            lay::retune(p, info);
        }
    }
}

/// Alle borden, nieuwste eerst.
pub fn list() -> Vec<Board> {
    let Ok(rd) = std::fs::read_dir(dir()) else { return Vec::new() };
    let mut v: Vec<Board> = rd.flatten().filter(|e| e.path().extension().is_some_and(|x| x == "json")).filter_map(|e| read(e.path().file_stem()?.to_str()?)).collect();
    v.sort_by_key(|b| std::cmp::Reverse(b.modified));
    v
}

pub fn trash(id: &str) {
    let bin = dir().join("verwijderd");
    let _ = std::fs::create_dir_all(&bin);
    let _ = std::fs::rename(file(id), bin.join(format!("{id}.json")));
}

pub fn restore(id: &str) {
    let _ = std::fs::rename(dir().join("verwijderd").join(format!("{id}.json")), file(id));
}

/// Verplaatste liedjes: borden blijven ze vinden.
pub fn follow_moved(moved: &[crate::song::moved::Moved]) {
    for mut b in list() {
        let mut changed = false;
        for m in moved {
            for p in &mut b.pads {
                changed |= p.source.follow(m);
            }
            if let Some((key, path, _)) = b.song.as_mut().filter(|s| s.0 == m.old_key) {
                (*key, *path) = (m.new_key.clone(), m.to.clone());
                changed = true;
            }
            if b.of.as_ref() == Some(&m.old_key) {
                b.of = Some(m.new_key.clone());
                changed = true;
            }
        }
        if changed {
            let _ = save(&b);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_board_belongs_to_the_song_most_of_its_pads_come_from() {
        let from = |x, key: &str| SamplePad { pad: from_bottom(x, 0), source: Source::Song { key: key.into(), path: PathBuf::new(), parts: Vec::new() }, ..SamplePad::blank() };
        let mut b = Board { song: Some(("b".into(), PathBuf::new(), "B".into())), ..Board::default() };
        assert_eq!(b.home(), Some("b"), "leeg: het liedje dat open staat");
        b.pads = vec![from(0, "a"), from(1, "a"), from(2, "b")];
        assert_eq!(b.home(), Some("a"));
        b.pads.push(from(3, "b"));
        assert_eq!(b.home(), Some("b"), "gelijk: het liedje dat open staat");
        // Meer klanken van een ander liedje erbij: het blijft het bord van het eerste liedje.
        b.of = Some("a".into());
        b.pads.push(from(4, "b"));
        assert_eq!(b.home(), Some("a"));
        b.pads.retain(|p| p.source.song_key() != Some("a"));
        assert_eq!(b.home(), Some("b"), "niets meer van het eerste liedje over");
        assert_eq!(Board::default().home(), None);
    }

    #[test]
    fn a_free_pad_lies_next_to_its_own_kind() {
        let on = |x, y, cat| SamplePad { pad: from_bottom(x, y), cat: Some(cat), ..SamplePad::blank() };
        let mut b = Board { pads: vec![on(0, 0, Cat::Kick), on(0, 1, Cat::Snare), on(1, 1, Cat::Snare)], ..Board::default() };
        assert_eq!(b.free_for(Cat::Snare), Some(from_bottom(2, 1)));
        assert_eq!(b.free_for(Cat::HiHat), Some(from_bottom(0, 2)), "nog geen hi-hat: een lege rij");
        // Alles bezet, op één pad na.
        b.pads = (0..64).filter(|i| *i != 9).map(|i| on(i % 8, i / 8, Cat::Kick)).collect();
        assert_eq!(b.free_for(Cat::HiHat), Some(from_bottom(1, 1)));
    }

    #[test]
    fn phrases_run_from_silence_to_silence() {
        let mut w = vec![0.0f32; 500];
        w[50..100].fill(0.5);
        w[105..130].fill(0.4); // korte adem: hoort bij dezelfde zin
        w[200..205].fill(0.6); // te kort
        w[300..380].fill(0.3);
        let p = phrases(&w, 8);
        assert_eq!(p.len(), 2, "{p:?}");
        assert!((p[0].0 - 0.97).abs() < 0.03 && (p[0].1 - 2.73).abs() < 0.05, "{p:?}");
        assert_eq!(phrases(&w, 1).len(), 1);
        assert!(phrases(&[0.0; 100], 4).is_empty());
    }

    #[test]
    fn a_pad_knows_when_it_sounds_in_the_song() {
        let p = SamplePad { start: 2.0, end: 2.5, times: vec![2.0, 4.0, 8.0], ..SamplePad::blank() };
        assert_eq!(p.heard(1.9), None);
        assert!((p.heard(4.2).unwrap() - 0.2).abs() < 1e-9);
        assert_eq!(p.heard(4.6), None);
        assert!((p.coming(4.0 + 1e-6).unwrap() - 4.0).abs() < 1e-3);
        assert_eq!(p.coming(9.0), None);
        let own = SamplePad { times: Vec::new(), ..p };
        assert!(own.heard(2.1).is_some() && own.heard(4.1).is_none(), "zonder lijst telt zijn eigen plek");
    }

    #[test]
    fn a_pad_is_cut_pitched_and_reversed() {
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("a.wav");
        let rate = 44_100;
        let tone: Vec<f32> = (0..rate * 2).flat_map(|i| [(i as f32 * 0.06).sin() * 0.5 * (i as f32 / 88_200.0); 2]).collect();
        crate::audio::engine::write_wav(&f, rate as u32, &tone).unwrap();
        let cache = SourceCache::default();
        let base = SamplePad { source: Source::File { path: f }, start: 0.5, end: 1.5, ..SamplePad::blank() };
        let loud = |b: &[f32], at: usize| b[at * 2..(at + 2000) * 2].iter().fold(0.0f32, |m, x| m.max(x.abs()));
        let a = render_pad(&base, &cache, rate as u32).unwrap();
        assert_eq!(a.len() / 2, rate as usize);
        assert!(loud(&a, 2000) < loud(&a, 40_000));
        let r = render_pad(&SamplePad { reverse: true, ..base.clone() }, &cache, rate as u32).unwrap();
        assert!(loud(&r, 2000) > loud(&r, 40_000));
        let up = render_pad(&SamplePad { pitch: 12.0, ..base.clone() }, &cache, rate as u32).unwrap();
        let cross = |b: &[f32]| b.as_chunks::<2>().0.windows(2).filter(|w| w[0][0] <= 0.0 && w[1][0] > 0.0).count() as f32;
        assert_eq!(up.len(), a.len(), "even lang");
        assert!((cross(&up) / cross(&a) - 2.0).abs() < 0.1, "een octaaf hoger");
    }

    #[test]
    fn only_loose_drums_from_a_song_are_brought_up() {
        let hat = SamplePad { source: Source::song("k", std::path::Path::new("a.mp3"), &[Part::Hats]), cat: Some(Cat::HiHat), ..SamplePad::blank() };
        assert_eq!(hat.loose_drum(), Some(DrumKind::HiHat));
        for p in [
            SamplePad { mode: PadMode::Loop, ..hat.clone() },
            SamplePad { set: 1, ..hat.clone() },
            SamplePad { beat: Some(Beat::default()), ..hat.clone() },
            SamplePad { cat: Some(Cat::Vocals), ..hat.clone() },
            SamplePad { source: Source::File { path: "hat.wav".into() }, ..hat.clone() },
        ] {
            assert_eq!(p.loose_drum(), None, "{p:?}");
        }
        let after = |k, peak: f32| peak * lift(k, peak);
        // Een hi-hat van -20 dB en een snare van -26 dB komen naast een kick te staan.
        assert!((after(DrumKind::HiHat, 0.1) - 0.28).abs() < 1e-6 && after(DrumKind::Snare, 0.05) >= 0.4 - 1e-6);
        assert_eq!((after(DrumKind::Kick, 0.9), after(DrumKind::Kick, 0.0005)), (0.9, 0.0005), "hard genoeg, of alleen ruis");
    }

    /// Handmatig: hoe hard de losse pads van de echte borden klinken (`PADPLAY_DATA_DIR` = kopie van de data).
    #[test]
    #[ignore]
    fn real_boards_have_loose_drums_you_can_hear() {
        let cache = SourceCache::default();
        let db = |b: &[f32]| 20.0 * b.iter().fold(0.0f32, |m, v| m.max(v.abs())).log10();
        for b in list() {
            for p in b.pads.iter().filter(|p| p.loose_drum().is_some()) {
                let (now, song) = (render_pad(p, &cache, 44_100).unwrap(), cache.get(&p.source, 44_100).unwrap());
                let at = |t: f64| (t * 44_100.0) as usize * 2;
                println!("{:<24} {:<10} {:>6.1} dB -> {:>6.1} dB", b.name, p.name, db(&song[at(p.start)..at(p.end).min(song.len())]), db(&now));
            }
        }
    }
}
