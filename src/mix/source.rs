//! Waar geluid vandaan komt: een liedje uit de bibliotheek, losse sporen ervan, of een opname.
//! Gedeeld door de Looper en Samples.

use crate::analysis;
use crate::audio::SongBuffer;
use crate::audio::resample::resample_stereo;
use crate::song::parts::{self, Part};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Source {
    Song {
        key: String,
        path: PathBuf,
        /// Welke sporen; leeg = het hele liedje.
        #[serde(default)]
        parts: Vec<Part>,
    },
    File {
        path: PathBuf,
    },
}

impl Source {
    /// Alle vier de sporen samen is gewoon het liedje.
    pub fn song(key: &str, path: &std::path::Path, parts: &[Part]) -> Self {
        let mut p = parts.to_vec();
        p.sort();
        p.dedup();
        if p == Part::ALL {
            p.clear();
        }
        Source::Song { key: key.to_string(), path: path.to_path_buf(), parts: p }
    }

    pub fn id(&self) -> String {
        match self {
            Source::Song { key, parts, .. } => format!("l{key}{}", parts.iter().map(|p| format!("{p:?}")).collect::<String>()),
            Source::File { path } => format!("b{}", path.display()),
        }
    }

    /// Andere sporen van hetzelfde liedje.
    pub fn set_parts(&mut self, to: &[Part]) {
        if let Source::Song { key, path, .. } = self {
            *self = Source::song(key, path, to);
        }
    }

    /// Van welk liedje (sleutel)?
    pub fn song_key(&self) -> Option<&str> {
        match self {
            Source::Song { key, .. } => Some(key),
            Source::File { .. } => None,
        }
    }

    /// Uit een verplaatst liedje.
    pub fn follow(&mut self, m: &crate::song::moved::Moved) -> bool {
        match self {
            Source::Song { key, path, .. } if *key == m.old_key => {
                (*key, *path) = (m.new_key.clone(), m.to.clone());
                true
            }
            Source::File { path } if *path == m.from => {
                *path = m.to.clone();
                true
            }
            _ => false,
        }
    }

    fn load(&self, rate: u32) -> anyhow::Result<SongBuffer> {
        match self {
            Source::Song { key, parts, .. } if !parts.is_empty() => {
                let mut b = parts::load_many(key, parts, rate)
                    .map_err(|_| anyhow::anyhow!(t!("de losse sporen van dit liedje zijn er niet meer; splits het opnieuw", "the separate parts of this song are gone; split it again")))?;
                if b.len() == 1 {
                    return Ok(b.remove(0));
                }
                let mut sum = b[0].to_vec();
                for other in &b[1..] {
                    for (s, x) in sum.iter_mut().zip(other.iter()) {
                        *s += x;
                    }
                }
                Ok(Arc::new(sum))
            }
            Source::Song { path, .. } | Source::File { path } => {
                let a = crate::audio::decode_file(path)?;
                Ok(Arc::new(if a.sample_rate == rate { a.samples } else { resample_stereo(&a.samples, a.sample_rate, rate) }))
            }
        }
    }
}

/// Ingelezen geluid, gedeeld tussen threads. Bewaart het laatst gebruikte en houdt zich aan een grens.
#[derive(Clone, Default)]
pub struct SourceCache {
    map: Arc<Mutex<Stored>>,
}

#[derive(Default)]
struct Stored {
    map: HashMap<String, (u64, SongBuffer)>,
    clock: u64,
}

/// Grens voor ingelezen liedjes in het geheugen (samples, ± 1 GB).
const MAX_STORED: usize = 250_000_000;

impl SourceCache {
    /// De sporen van dit liedje zijn opnieuw gemaakt: wat er nog van staat geldt niet meer.
    pub fn forget(&self, key: &str) {
        if let Ok(mut m) = self.map.lock() {
            m.map.retain(|k, _| !k.contains(&format!("l{key}")));
        }
    }

    pub fn get(&self, s: &Source, rate: u32) -> anyhow::Result<SongBuffer> {
        let key = format!("{rate}{}", s.id());
        if let Ok(mut m) = self.map.lock() {
            m.clock += 1;
            let now = m.clock;
            if let Some((used, b)) = m.map.get_mut(&key) {
                *used = now;
                return Ok(b.clone());
            }
        }
        let b = s.load(rate)?;
        if let Ok(mut m) = self.map.lock() {
            m.clock += 1;
            let now = m.clock;
            m.map.insert(key, (now, b.clone()));
            while m.map.len() > 1 && m.map.values().map(|x| x.1.len()).sum::<usize>() > MAX_STORED {
                let Some(oldest) = m.map.iter().min_by_key(|x| x.1.0).map(|x| x.0.clone()) else { break };
                m.map.remove(&oldest);
            }
        }
        Ok(b)
    }

    /// Geluid dat er al is (een verse opname) klaarzetten, zonder het van schijf te lezen.
    pub fn put(&self, s: &Source, rate: u32, buf: SongBuffer) {
        if let Ok(mut m) = self.map.lock() {
            m.clock += 1;
            let now = m.clock;
            m.map.insert(format!("{rate}{}", s.id()), (now, buf));
        }
    }

    pub fn clear(&self) {
        if let Ok(mut m) = self.map.lock() {
            m.map.clear();
        }
    }
}

/// De tellen van een liedje: tel 0 is de eerste tel van de eerste hele maat.
#[derive(Clone, Debug, PartialEq)]
pub struct Grid {
    pub bpm: f64,
    times: Vec<f64>,
}

impl Grid {
    pub fn fixed(bpm: f64, anchor: f64) -> Self {
        Self { bpm, times: vec![anchor, anchor + 60.0 / bpm.max(1.0)] }
    }

    /// Het tempo van de meeste muziek ligt vast; dan is een rechte lijn door de tellen strakker dan
    /// elke tel apart. Zweeft het tempo (live gespeeld), dan blijven de echte tellen.
    pub fn of(a: &analysis::Analysis) -> Option<Self> {
        let first = a.downbeat_phase % 4;
        let t = a.beats.get(first..)?;
        if t.len() < 8 {
            return (a.bpm > 20.0).then(|| Self::fixed(a.bpm, t.first().copied().unwrap_or(0.0)));
        }
        let n = t.len() as f64;
        let (mx, my) = ((n - 1.0) / 2.0, t.iter().sum::<f64>() / n);
        let (mut num, mut den) = (0.0, 0.0);
        for (i, y) in t.iter().enumerate() {
            let x = i as f64 - mx;
            num += x * (y - my);
            den += x * x;
        }
        let step = num / den;
        let anchor = my - step * mx;
        let off = t.iter().enumerate().map(|(i, y)| (y - (anchor + step * i as f64)).abs()).fold(0.0, f64::max);
        if off < 0.045 {
            return Some(Self::fixed(60.0 / step, anchor));
        }
        Some(Self { bpm: 60.0 / step, times: t.to_vec() })
    }

    pub fn of_song(key: &str) -> Option<Self> {
        Self::of(&analysis::load_cached(key)?)
    }

    /// Dubbel of half tempo tellen.
    pub fn scaled(mut self, f: f64) -> Self {
        if (f - 1.0).abs() > 1e-9 {
            let n = ((self.times.len() - 1) as f64 * f).max(1.0) as usize;
            self.times = (0..=n).map(|i| self.time(i as f64 / f)).collect();
            self.bpm *= f;
        }
        self
    }

    /// Vast tempo (geen eigen tellen)?
    pub fn steady(&self) -> bool {
        self.times.len() == 2
    }

    /// Seconde in de bron op deze tel (ook ervoor en erna).
    pub fn time(&self, beat: f64) -> f64 {
        let last = self.times.len() - 2;
        let i = (beat.floor().max(0.0) as usize).min(last);
        let (a, b) = (self.times[i], self.times[i + 1]);
        a + (beat - i as f64) * (b - a)
    }

    /// Tel op deze seconde.
    pub fn beat(&self, t: f64) -> f64 {
        let i = self.times.partition_point(|x| *x <= t).saturating_sub(1).min(self.times.len() - 2);
        let (a, b) = (self.times[i], self.times[i + 1]);
        i as f64 + (t - a) / (b - a).max(1e-6)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steady_songs_get_a_straight_grid() {
        // 120 BPM met een beetje ruis op elke tel, eerste maat begint op de derde tel.
        let a = analysis::Analysis {
            beats: (0..200).map(|i| 0.3 + i as f64 * 0.5 + if i % 2 == 0 { 0.008 } else { -0.008 }).collect(),
            downbeat_phase: 2,
            bpm: 120.0,
            duration: 101.0,
            ..Default::default()
        };
        let g = Grid::of(&a).unwrap();
        assert!(g.steady() && (g.bpm - 120.0).abs() < 0.01);
        assert!((g.time(0.0) - 1.3).abs() < 0.01 && (g.time(-2.0) - 0.3).abs() < 0.01);
        assert!((g.beat(g.time(37.5)) - 37.5).abs() < 1e-6);
        let half = g.clone().scaled(0.5);
        assert!((half.time(10.0) - g.time(20.0)).abs() < 1e-6 && (half.bpm - 60.0).abs() < 0.01);
    }

    #[test]
    fn played_songs_keep_their_own_beats() {
        let a = analysis::Analysis { beats: (0..100).map(|i| i as f64 * 0.5 + (i as f64 * 0.1).sin() * 0.4).collect(), bpm: 120.0, duration: 50.0, ..Default::default() };
        let g = Grid::of(&a).unwrap();
        assert!(!g.steady());
        assert!((g.time(31.0) - a.beats[31]).abs() < 1e-9 && (g.beat(a.beats[31]) - 31.0).abs() < 1e-9);
    }

    #[test]
    fn all_parts_together_are_the_song() {
        let p = std::path::Path::new("a.mp3");
        assert_eq!(Source::song("k", p, &Part::ALL), Source::song("k", p, &[]));
        assert_ne!(Source::song("k", p, &[Part::Drums]).id(), Source::song("k", p, &[Part::Bass]).id());
    }
}
