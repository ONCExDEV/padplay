//! Een beat die je zelf maakt: per soort drum een rij vakjes van een zestiende, aan of uit. De vakjes die
//! in het liedje klinken spelen precies de klap die daar zat; een vakje dat je zelf aanzet speelt de
//! gewoonste klap van die soort. Het geluid loopt rond: wat aan het eind nog uitklinkt, klinkt door in
//! het begin, zodat de herhaling geen naad heeft.

use super::lay::Heard;
use super::rhythm::STEPS;
use crate::analysis::stems::{DrumHit, DrumKind};
use crate::audio::SongBuffer;
use crate::song::parts::Info;
use serde::{Deserialize, Serialize};

/// Meer maten dan dit is geen beat meer maar een heel stuk liedje.
pub const MAX_BARS: usize = 16;

/// Eén klap uit het liedje, op het spoor van zijn eigen soort.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Hit {
    /// Seconden in het liedje.
    pub start: f64,
    pub end: f64,
    /// Zoveel na het vakje (s), want echte drums vallen nooit precies op de streep.
    pub late: f64,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Step {
    pub on: bool,
    /// Wat hier in het liedje klinkt.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub hits: Vec<Hit>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Lane {
    /// De klap voor vakjes die je zelf aanzet; None = deze drum zit niet in het liedje.
    pub voice: Option<Hit>,
    pub steps: Vec<Step>,
}

/// Een rij per soort, in de volgorde van `DrumKind`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Beat {
    pub lanes: [Lane; 4],
}

impl Beat {
    /// De drums van dit stuk (`bars` hele maten) zoals ze in het liedje klinken.
    pub fn of(info: &Info, (start, end): (f64, f64), bars: usize) -> Self {
        let n = bars.clamp(1, MAX_BARS) * STEPS;
        let step = (end - start) / n as f64;
        let heard = Heard::of(info);
        let mut lanes: [Lane; 4] = std::array::from_fn(|k| {
            let mut steps = vec![Step::default(); n];
            let mut mine: Vec<DrumHit> = Vec::new();
            for h in info.hits.iter().filter(|h| h.kind.index() == k) {
                let at = ((h.time - start) / step).round();
                // Nauwelijks hoorbare tikjes zijn meestal restjes van een andere drum.
                if !(0.0..n as f64).contains(&at) || h.strength <= 0.1 {
                    continue;
                }
                let (a, b) = heard.range(h);
                let s = &mut steps[at as usize];
                s.on = true;
                s.hits.push(Hit { start: a, end: b, late: a - (start + at * step) });
                mine.push(*h);
            }
            // Liefst een klap uit dit stuk zelf, anders de gewoonste van het hele liedje.
            let kind = DrumKind::ALL[k];
            let voice = heard.usual(&mine).map(|h| heard.range(&h)).or_else(|| heard.main_voice(kind).map(|v| (v.start, v.end)));
            Lane { voice: voice.map(|(start, end)| Hit { start, end, late: 0.0 }), steps }
        });
        // Een nieuwe klap valt net zo ver naast de streep als de klappen die er al zijn.
        let middle = |mut v: Vec<f64>| {
            v.sort_by(f64::total_cmp);
            v.get(v.len() / 2).copied()
        };
        let lates = |l: &Lane| l.steps.iter().flat_map(|s| &s.hits).map(|h| h.late).collect::<Vec<_>>();
        let all = middle(lanes.iter().flat_map(lates).collect()).unwrap_or(0.0);
        for l in &mut lanes {
            let late = middle(lates(l)).unwrap_or(all);
            if let Some(v) = &mut l.voice {
                v.late = late;
            }
        }
        Self { lanes }
    }

    pub fn steps(&self) -> usize {
        self.lanes[0].steps.len()
    }

    pub fn bars(&self) -> usize {
        self.steps() / STEPS
    }

    pub fn on(&self, lane: usize, step: usize) -> bool {
        self.lanes[lane].steps.get(step).is_some_and(|s| s.on)
    }

    /// Een vakje aan- of uitzetten. Zit deze drum niet in het liedje, dan gebeurt er niets.
    pub fn set(&mut self, lane: usize, step: usize, on: bool) {
        let l = &mut self.lanes[lane];
        let can = l.voice.is_some();
        if let Some(s) = l.steps.get_mut(step).filter(|s| can || !s.hits.is_empty()) {
            s.on = on;
        }
    }

    pub fn clear(&mut self) {
        self.lanes.iter_mut().flat_map(|l| &mut l.steps).for_each(|s| s.on = false);
    }

    /// Weer precies wat er in het liedje klinkt.
    pub fn restore(&mut self) {
        self.lanes.iter_mut().flat_map(|l| &mut l.steps).for_each(|s| s.on = !s.hits.is_empty());
    }

    pub fn as_in_song(&self) -> bool {
        self.lanes.iter().flat_map(|l| &l.steps).all(|s| s.on != s.hits.is_empty())
    }

    pub fn sounds(&self, lane: usize) -> bool {
        self.lanes[lane].steps.iter().any(|s| s.on)
    }

    /// Alleen deze soort, voor een beat die uit elkaar gehaald is.
    pub fn only(&self, lane: usize) -> Self {
        let mut b = self.clone();
        for (_, l) in b.lanes.iter_mut().enumerate().filter(|(k, _)| *k != lane) {
            l.steps.iter_mut().for_each(|s| s.on = false);
        }
        b
    }

    /// Van schijf: klopt alles?
    pub fn valid(&self) -> bool {
        let n = self.steps();
        let fine = |h: &Hit| h.start.is_finite() && h.end.is_finite() && h.late.is_finite() && h.start >= 0.0 && h.end > h.start && h.end - h.start < 10.0 && h.late.abs() < 10.0;
        n > 0 && n.is_multiple_of(STEPS) && n <= MAX_BARS * STEPS && self.lanes.iter().all(|l| l.steps.len() == n && l.voice.iter().chain(l.steps.iter().flat_map(|s| &s.hits)).all(fine))
    }

    /// Het geluid van één rondje van `secs` seconden (stereo). `tracks` = het spoor van elke soort.
    pub fn render(&self, secs: f64, rate: u32, tracks: &[SongBuffer; 4]) -> Vec<f32> {
        let sr = f64::from(rate);
        let n = ((secs * sr).round() as usize).max(1);
        let mut out = vec![0.0f32; n * 2];
        let step = secs / self.steps().max(1) as f64;
        for (l, track) in self.lanes.iter().zip(tracks) {
            let mut hits: Vec<(i64, Hit)> = Vec::new();
            for (i, s) in l.steps.iter().enumerate().filter(|(_, s)| s.on) {
                let own = if s.hits.is_empty() { l.voice.as_slice() } else { &s.hits };
                hits.extend(own.iter().map(|h| (((i as f64 * step + h.late) * sr).round() as i64, *h)));
            }
            hits.sort_by_key(|h| h.0);
            for (i, (at, h)) in hits.iter().enumerate() {
                // De volgende klap van dezelfde drum kapt deze af, ook over de naad heen.
                let next = hits.get(i + 1).map_or_else(|| hits[0].0 + n as i64, |x| x.0);
                let from = (h.start * sr).round() as usize;
                let len = (((h.end - h.start) * sr).round() as usize).min((next - at).max(0) as usize).min((track.len() / 2).saturating_sub(from));
                let (rise, fall) = ((rate as usize / 1000).clamp(1, len.max(1)), (rate as usize / 100).clamp(1, (len / 4).max(1)));
                for k in 0..len {
                    let g = (k as f32 / rise as f32).min((len - k) as f32 / fall as f32).min(1.0);
                    let to = (at + k as i64).rem_euclid(n as i64) as usize * 2;
                    out[to] += track[(from + k) * 2] * g;
                    out[to + 1] += track[(from + k) * 2 + 1] * g;
                }
            }
        }
        out
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::samples::lay::LEAD;
    use crate::samples::rhythm::tests::house;
    use crate::song::parts::WAVE_RATE;
    use std::sync::Arc;

    const RATE: u32 = 8000;

    /// Een housebeat op 120 BPM, elke soort op zijn eigen spoor; klappen vallen 10 ms na de streep.
    pub fn song() -> (Info, [SongBuffer; 4]) {
        let hits = house(0.01, 8);
        let secs = 16.0;
        let mut waves = vec![vec![0.5f32; (secs * WAVE_RATE) as usize]; 4];
        let tracks: [SongBuffer; 4] = std::array::from_fn(|k| {
            let mut t = vec![0.0f32; (secs * f64::from(RATE)) as usize * 2];
            let mut w = vec![0.0f32; (secs * WAVE_RATE) as usize];
            for h in hits.iter().filter(|h| h.kind.index() == k) {
                let at = (h.time * f64::from(RATE)) as usize;
                for i in 0..1200usize {
                    let v = 0.6 * (1.0 - i as f32 / 1200.0) * ((i * (k + 1)) as f32 * 0.4).cos();
                    for c in 0..2 {
                        if let Some(x) = t.get_mut((at + i) * 2 + c) {
                            *x += v;
                        }
                    }
                    if let Some(x) = w.get_mut(((at + i) as f64 / f64::from(RATE) * WAVE_RATE) as usize) {
                        *x = x.max(v.abs());
                    }
                }
            }
            waves.push(w);
            Arc::new(t)
        });
        (Info { duration: secs, hits, waves, ..Default::default() }, tracks)
    }

    fn rms(v: impl Iterator<Item = f32>) -> f32 {
        let (n, s) = v.fold((0, 0.0), |(n, s), x| (n + 1, s + x * x));
        (s / n.max(1) as f32).sqrt()
    }

    #[test]
    fn the_boxes_show_the_beat_of_the_song() {
        let (info, _) = song();
        let b = Beat::of(&info, (4.0, 6.0), 1);
        let row = |k: usize| (0..16).filter(|s| b.on(k, *s)).collect::<Vec<_>>();
        assert_eq!((b.steps(), b.bars()), (16, 1));
        assert_eq!((row(0), row(1), row(2), row(3)), (vec![0, 4, 8, 12], vec![4, 12], vec![2, 6, 10, 14], vec![]));
        assert!(b.as_in_song() && b.valid());
        assert!(b.lanes[3].voice.is_none(), "geen percussie in dit liedje");
        // Nieuwe klappen vallen net zo ver na de streep als de oude.
        assert!((b.lanes[0].voice.unwrap().late - (0.01 - LEAD)).abs() < 1e-6);
        let two = Beat::of(&info, (4.0, 8.0), 2);
        assert_eq!((two.bars(), (0..32).filter(|s| two.on(1, *s)).collect::<Vec<_>>()), (2, vec![4, 12, 20, 28]));
    }

    #[test]
    fn untouched_it_sounds_like_the_song() {
        let (info, tracks) = song();
        let b = Beat::of(&info, (4.0, 6.0), 1);
        let out = b.render(2.0, RATE, &tracks);
        assert_eq!(out.len(), 32_000);
        let song: Vec<f32> = (64_000..96_000).map(|i| tracks.iter().map(|t| t[i]).sum()).collect();
        let off = rms(out.iter().zip(&song).map(|(a, b)| a - b));
        assert!(off < 0.03 * rms(song.iter().copied()), "verschil {off}");
        // De soorten los opgeteld zijn samen weer de hele beat.
        let parts: Vec<Vec<f32>> = (0..4).map(|k| b.only(k).render(2.0, RATE, &tracks)).collect();
        assert!((0..out.len()).all(|i| (parts.iter().map(|p| p[i]).sum::<f32>() - out[i]).abs() < 1e-5));
    }

    #[test]
    fn a_box_changes_only_its_own_moment() {
        let (info, tracks) = song();
        let b = Beat::of(&info, (4.0, 6.0), 1);
        let whole = b.render(2.0, RATE, &tracks);
        let mut c = b.clone();
        c.set(0, 4, false);
        c.set(0, 6, true);
        let out = c.render(2.0, RATE, &tracks);
        let changed = |step: usize| (step * 2000 + 40..(step + 1) * 2000).any(|i| (whole[i] - out[i]).abs() > 1e-4);
        assert_eq!((0..16).filter(|s| changed(*s)).collect::<Vec<_>>(), [4, 5, 6, 7], "klap 4 weg (met zijn staart), klap 6 erbij");
        assert!(!c.as_in_song());
        c.restore();
        assert_eq!(c, b);
        c.clear();
        assert!(c.render(2.0, RATE, &tracks).iter().all(|x| *x == 0.0));
        // Percussie zit er niet in: daar kan niets aan.
        c.set(3, 0, true);
        assert!(!c.on(3, 0));
    }

    #[test]
    fn the_end_rings_on_into_the_beginning() {
        let (info, tracks) = song();
        let mut b = Beat::of(&info, (4.0, 6.0), 1);
        b.clear();
        b.set(0, 15, true);
        let out = b.render(2.0, RATE, &tracks);
        let part = |a: usize, b: usize| rms(out[a * 2..b * 2].iter().copied());
        assert!(part(15_100, 16_000) > 0.05 && part(0, 100) > 0.01, "de staart loopt door over de naad");
        assert!((out[0] - out[31_998]).abs() < 0.2, "zonder sprong");
        assert!(part(2000, 14_000) < 1e-6);
    }

    #[test]
    fn broken_files_are_refused() {
        let (info, _) = song();
        let good = Beat::of(&info, (4.0, 6.0), 1);
        assert_eq!(serde_json::from_str::<Beat>(&serde_json::to_string(&good).unwrap()).unwrap(), good);
        let mut b = good.clone();
        b.lanes[2].steps.pop();
        assert!(!b.valid());
        let mut b = good.clone();
        b.lanes[0].voice.as_mut().unwrap().end = f64::NAN;
        assert!(!b.valid() && !Beat::default().valid());
    }
}
