//! Samples: stukjes uit liedjes op de pads. Een bord is een set van hooguit 64 pads; het bewaart
//! alleen waar elk stukje vandaan komt, het geluid zelf wordt er bij het openen uit geknipt.

use crate::analysis::Analysis;
use crate::analysis::stems::{DrumHit, DrumKind, best_hits};
use crate::audio::SongBuffer;
use crate::audio::warp::{self, ClipRender, WarpPiece};
use crate::device::{Pad, Rgb};
use crate::mix::{Grid, Source, SourceCache, new_id, now_secs};
use crate::song::parts::{Info, Part, WAVE_RATE};
use crate::util;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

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
            PadMode::Once => "Eén keer",
            PadMode::Hold => "Vasthouden",
            PadMode::Loop => "Herhalen",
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
}

/// Langste stukje op een pad (seconden).
pub const MAX_SECS: f64 = 60.0;

impl Board {
    pub fn fresh(name: impl Into<String>) -> Self {
        Self { id: new_id(), name: name.into(), modified: now_secs(), ..Default::default() }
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

    /// Eerste vrije pad, linksonder beginnend.
    pub fn free(&self) -> Option<Pad> {
        (0..8).flat_map(|y| (0..8).map(move |x| from_bottom(x, y))).find(|p| self.at(*p).is_none())
    }
}

/// Het geluid van een pad.
pub fn render_pad(p: &SamplePad, cache: &SourceCache, rate: u32) -> anyhow::Result<SongBuffer> {
    let src = cache.get(&p.source, rate)?;
    let len = (p.end - p.start).clamp(0.01, MAX_SECS);
    let mut out = if p.pitch.abs() > 0.005 {
        let clip = ClipRender { pieces: vec![WarpPiece { at: 0.0, src: p.start, rate: 1.0 }], length: len, keep_pitch: true, fade_in: 0.0, fade_out: 0.0 };
        // Een losse klap klinkt beter als hij gewoon sneller of langzamer speelt, net als op een echte sampler.
        if len < 0.6 {
            let speed = 2f64.powf(f64::from(p.pitch) / 12.0);
            warp::render(&src, rate, &ClipRender { pieces: vec![WarpPiece { at: 0.0, src: p.start, rate: speed }], length: len / speed, keep_pitch: false, ..clip }, 1.0)
        } else {
            warp::stretch(&src, rate, &clip, p.pitch)
        }
    } else {
        let (a, b) = ((p.start.max(0.0) * f64::from(rate)) as usize * 2, ((p.start.max(0.0) + len) * f64::from(rate)) as usize * 2);
        src.get(a.min(src.len())..b.min(src.len())).unwrap_or_default().to_vec()
    };
    if p.reverse {
        out.as_chunks_mut::<2>().0.reverse();
    }
    // Randen glad, tegen tikken.
    let frames = out.len() / 2;
    let edge = (rate as usize / 500).min(frames / 2);
    for i in 0..edge {
        let g = i as f32 / edge as f32;
        for c in 0..2 {
            out[i * 2 + c] *= g;
            out[(frames - 1 - i) * 2 + c] *= g;
        }
    }
    Ok(SongBuffer::new(out))
}

// ---------- vanzelf vullen ----------

pub fn part_color(p: Part) -> Rgb {
    match p {
        Part::Drums => Rgb::new(255, 90, 50),
        Part::Bass => Rgb::new(150, 80, 255),
        Part::Vocals => Rgb::new(40, 200, 255),
        Part::Rest => Rgb::new(50, 210, 120),
    }
}

/// Een bord vol uit een gesplitst liedje: linksonder losse drums, rechtsonder drumloops en baslijnen,
/// linksboven zanglijnen en rechtsboven stukjes melodie. Alles valt op de maat.
pub fn auto_pads(key: &str, path: &std::path::Path, info: &Info, analysis: &Analysis) -> Vec<SamplePad> {
    let mut pads = Vec::new();
    let pad = |x: usize, y: usize, name: String, part: Part, (start, end): (f64, f64), mode: PadMode, choke: u8| SamplePad {
        pad: from_bottom(x as u8, y as u8),
        name,
        color: part_color(part),
        source: Source::song(key, path, &[part]),
        start: start.max(0.0),
        end,
        gain: 1.0,
        pitch: 0.0,
        mode,
        choke,
        reverse: false,
    };
    // Losse drums: per soort een rij, de mooiste eerst.
    for (y, kind) in [DrumKind::Kick, DrumKind::Snare, DrumKind::HiHat, DrumKind::Perc].into_iter().enumerate() {
        for (x, h) in best_hits(&info.hits, kind, 4).into_iter().enumerate() {
            let range = hit_range(&info.hits, &h, info.duration);
            let mut p = pad(x, y, format!("{} {}", if kind == DrumKind::Perc { "Perc" } else { kind.name() }, x + 1), Part::Drums, range, PadMode::Once, u8::from(kind == DrumKind::HiHat));
            p.color = crate::song::kit::kind_color(kind);
            pads.push(p);
        }
    }
    let Some(grid) = Grid::of(analysis) else { return pads };
    let wave = |p: Part| info.waves.get(Part::ALL.iter().position(|x| *x == p).unwrap_or(0)).map_or(&[][..], |v| &v[..]);
    let bars = ((grid.beat(info.duration) / 4.0).floor().max(0.0)) as usize;
    let time = |b: usize| grid.time(b as f64 * 4.0);
    for (part, y, len, name) in [(Part::Drums, 0, 1, "Beat"), (Part::Drums, 1, 2, "Beat"), (Part::Bass, 2, 1, "Bas"), (Part::Bass, 3, 2, "Bas")] {
        for (x, b) in best_bars(wave(part), bars, len, 4, &time).into_iter().enumerate() {
            pads.push(pad(4 + x, y, format!("{name} {}", (len - 1) * 4 + x + 1), part, (time(b), time(b + len)), PadMode::Loop, if part == Part::Drums { 2 } else { 3 }));
        }
    }
    // Zang: hele zinnen, van stilte tot stilte.
    for (i, range) in phrases(wave(Part::Vocals), 16).into_iter().enumerate() {
        pads.push(pad(i % 4, 4 + i / 4, format!("Zang {}", i + 1), Part::Vocals, range, PadMode::Hold, 4));
    }
    for (i, b) in best_bars(wave(Part::Rest), bars, 1, 16, &time).into_iter().enumerate() {
        pads.push(pad(4 + i % 4, 4 + i / 4, format!("Mel {}", i + 1), Part::Rest, (time(b), time(b + 1)), PadMode::Hold, 5));
    }
    pads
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

/// Van net voor de klap tot aan de volgende (of tot hij uitgeklonken is).
pub fn hit_range(hits: &[DrumHit], h: &DrumHit, duration: f64) -> (f64, f64) {
    let start = (h.time - 0.004).max(0.0);
    let next = hits.iter().map(|o| o.time).find(|t| *t > h.time + 0.06).unwrap_or(duration);
    (start, (h.time + h.kind.length()).min(next - 0.008).max(start + 0.05).min(duration.max(start + 0.05)))
}

fn peak(wave: &[f32], from: f64, to: f64) -> f32 {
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
    let mut b: Board = util::load_json(&file(id))?;
    b.id = id.to_string();
    b.pads.retain(|p| p.pad.is_grid() && p.start.is_finite() && p.end.is_finite() && p.start >= 0.0 && p.end > p.start && p.gain.is_finite() && p.pitch.is_finite());
    for p in &mut b.pads {
        p.gain = p.gain.clamp(0.0, 2.0);
        p.pitch = p.pitch.clamp(-24.0, 24.0);
    }
    Some(b)
}

/// Alle borden, nieuwste eerst.
pub fn list() -> Vec<Board> {
    let Ok(rd) = std::fs::read_dir(dir()) else { return Vec::new() };
    let mut v: Vec<Board> = rd.flatten().filter(|e| e.path().extension().is_some_and(|x| x == "json")).filter_map(|e| load(e.path().file_stem()?.to_str()?)).collect();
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
    fn a_split_song_fills_the_board() {
        let kinds = [DrumKind::Kick, DrumKind::HiHat, DrumKind::Snare, DrumKind::HiHat];
        let hits: Vec<DrumHit> = (0..120).map(|i| DrumHit { time: 1.0 + i as f64 * 0.25, kind: kinds[i % 4], strength: 0.8, centroid: 0.0 }).collect();
        let loud: Vec<f32> = (0..(40.0 * WAVE_RATE) as usize).map(|i| if (i / 37) % 2 == 1 { 0.7 } else { 0.0 }).collect();
        let info = Info { duration: 40.0, hits, waves: vec![loud; 4], ..Default::default() };
        let a = Analysis { beats: (0..80).map(|i| i as f64 * 0.5).collect(), bpm: 120.0, duration: 40.0, ..Default::default() };
        let pads = auto_pads("k", std::path::Path::new("a.mp3"), &info, &a);
        let places: std::collections::HashSet<Pad> = pads.iter().map(|p| p.pad).collect();
        assert_eq!(places.len(), pads.len(), "elke pad één keer");
        assert!(pads.len() >= 50, "{}", pads.len());
        assert!(pads.iter().all(|p| p.end > p.start && p.start >= 0.0 && p.end <= 40.1));
        let beat = pads.iter().find(|p| p.pad == from_bottom(4, 0)).unwrap();
        assert!((beat.end - beat.start - 2.0).abs() < 0.02 && beat.mode == PadMode::Loop, "een maat van 120 BPM");
    }

    #[test]
    fn a_pad_is_cut_pitched_and_reversed() {
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("a.wav");
        let rate = 44_100;
        let tone: Vec<f32> = (0..rate * 2).flat_map(|i| [(i as f32 * 0.06).sin() * 0.5 * (i as f32 / 88_200.0); 2]).collect();
        crate::audio::engine::write_wav(&f, rate as u32, &tone).unwrap();
        let cache = SourceCache::default();
        let base = SamplePad {
            pad: Pad::grid(0, 0),
            name: "a".into(),
            color: Rgb::WHITE,
            source: Source::File { path: f },
            start: 0.5,
            end: 1.5,
            gain: 1.0,
            pitch: 0.0,
            mode: PadMode::Once,
            choke: 0,
            reverse: false,
        };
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
}
