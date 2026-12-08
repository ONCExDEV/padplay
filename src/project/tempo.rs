//! Tempokaart van een tijdlijn: tempowissels en -overgangen uit het arrangement (bijv. de
//! mastertempo-automatisering die een Tempo Changer-device in Ableton schrijft).
//!
//! Tussen twee punten loopt het tempo lineair in tellen (zoals Ableton een automatiseringslijn
//! tussen breekpunten interpoleert); twee punten op dezelfde tel zijn een sprong. Voor het eerste
//! punt geldt het eerste tempo, na het laatste het laatste.

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
pub struct TempoPoint {
    pub beat: f64,
    pub bpm: f64,
}

const MIN_BPM: f64 = 1.0;
const MAX_BPM: f64 = 999.0;

#[derive(Clone, Debug, PartialEq)]
pub struct TempoMap {
    points: Vec<TempoPoint>,
    /// Seconden vanaf het eerste punt tot elk punt.
    at: Vec<f64>,
    /// Seconden vanaf het eerste punt tot tel 0.
    zero: f64,
}

/// Seconden voor `x` tellen vanaf een stuk dat van `a` naar `c` bpm loopt over `len` tellen.
fn segment_secs(a: f64, c: f64, len: f64, x: f64) -> f64 {
    let k = if len > 0.0 { (c - a) / len } else { 0.0 };
    if k.abs() < 1e-9 { 60.0 * x / a } else { 60.0 / k * ((a + k * x) / a).ln() }
}

/// Tellen na `t` seconden in hetzelfde stuk (de inverse van `segment_secs`).
fn segment_beats(a: f64, c: f64, len: f64, t: f64) -> f64 {
    let k = if len > 0.0 { (c - a) / len } else { 0.0 };
    if k.abs() < 1e-9 { t * a / 60.0 } else { a * ((t * k / 60.0).exp() - 1.0) / k }
}

impl TempoMap {
    pub fn constant(bpm: f64) -> Self {
        Self::new(&[], bpm)
    }

    /// Kaart uit punten (in willekeurige volgorde); zonder punten een vast tempo `fallback`.
    pub fn new(points: &[TempoPoint], fallback: f64) -> Self {
        let mut points: Vec<TempoPoint> = points.iter().filter(|p| p.beat.is_finite() && p.bpm.is_finite()).map(|p| TempoPoint { beat: p.beat, bpm: p.bpm.clamp(MIN_BPM, MAX_BPM) }).collect();
        // Stabiel sorteren: bij een sprong blijft de volgorde (eerst oud, dan nieuw) behouden.
        points.sort_by(|a, b| a.beat.total_cmp(&b.beat));
        if points.is_empty() {
            points.push(TempoPoint { beat: 0.0, bpm: fallback.clamp(MIN_BPM, MAX_BPM) });
        }
        let mut at = Vec::with_capacity(points.len());
        let mut t = 0.0;
        at.push(0.0);
        for w in points.windows(2) {
            let len = w[1].beat - w[0].beat;
            t += segment_secs(w[0].bpm, w[1].bpm, len, len);
            at.push(t);
        }
        let mut map = TempoMap { points, at, zero: 0.0 };
        map.zero = map.abs_secs(0.0);
        map
    }

    /// Verandert het tempo ergens?
    pub fn varies(&self) -> bool {
        let first = self.points[0].bpm;
        self.points.iter().any(|p| (p.bpm - first).abs() > 1e-6)
    }

    pub fn points(&self) -> &[TempoPoint] {
        &self.points
    }

    fn abs_secs(&self, beat: f64) -> f64 {
        let p = &self.points;
        if beat <= p[0].beat {
            return (beat - p[0].beat) * 60.0 / p[0].bpm;
        }
        // Laatste punt met tel <= `beat` (bij een sprong het nieuwe tempo).
        let i = p.partition_point(|q| q.beat <= beat) - 1;
        match p.get(i + 1) {
            Some(next) => self.at[i] + segment_secs(p[i].bpm, next.bpm, next.beat - p[i].beat, beat - p[i].beat),
            None => self.at[i] + (beat - p[i].beat) * 60.0 / p[i].bpm,
        }
    }

    /// Seconden vanaf tel 0 tot `beat` (negatief ervoor).
    pub fn seconds_at(&self, beat: f64) -> f64 {
        self.abs_secs(beat) - self.zero
    }

    /// Tel na `secs` seconden vanaf tel 0 (negatief ervoor).
    pub fn beat_at(&self, secs: f64) -> f64 {
        let t = secs + self.zero;
        let p = &self.points;
        if t <= 0.0 {
            return p[0].beat + t * p[0].bpm / 60.0;
        }
        let i = self.at.partition_point(|&a| a <= t) - 1;
        match p.get(i + 1) {
            Some(next) => p[i].beat + segment_beats(p[i].bpm, next.bpm, next.beat - p[i].beat, t - self.at[i]),
            None => p[i].beat + (t - self.at[i]) * p[i].bpm / 60.0,
        }
    }

    /// Tempo op `beat` (na een sprong het nieuwe tempo).
    pub fn bpm_at(&self, beat: f64) -> f64 {
        let p = &self.points;
        if beat <= p[0].beat {
            return p[0].bpm;
        }
        let i = p.partition_point(|q| q.beat <= beat) - 1;
        match p.get(i + 1) {
            Some(next) if next.beat > p[i].beat => p[i].bpm + (next.bpm - p[i].bpm) * (beat - p[i].beat) / (next.beat - p[i].beat),
            _ => p[i].bpm,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-6
    }

    #[test]
    fn a_constant_map_is_plain_arithmetic() {
        let m = TempoMap::constant(120.0);
        assert!(!m.varies());
        assert!(close(m.seconds_at(4.0), 2.0));
        assert!(close(m.seconds_at(-2.0), -1.0));
        assert!(close(m.beat_at(3.0), 6.0));
        assert!(close(m.beat_at(-0.5), -1.0));
    }

    #[test]
    fn a_jump_changes_the_tempo_on_its_beat() {
        // Zoals Save Yourself: 160 tot tel 228, daarna 155.
        let m = TempoMap::new(&[TempoPoint { beat: -100.0, bpm: 160.0 }, TempoPoint { beat: 228.0, bpm: 160.0 }, TempoPoint { beat: 228.0, bpm: 155.0 }], 160.0);
        assert!(m.varies());
        assert!(close(m.seconds_at(228.0), 228.0 * 60.0 / 160.0));
        assert!(close(m.seconds_at(238.0), 228.0 * 60.0 / 160.0 + 10.0 * 60.0 / 155.0));
        assert!(close(m.bpm_at(227.9), 160.0));
        assert!(close(m.bpm_at(228.0), 155.0));
        assert!(close(m.beat_at(m.seconds_at(250.0)), 250.0));
    }

    #[test]
    fn a_linear_ramp_follows_the_integral() {
        // 100 -> 200 bpm over 4 tellen: t = 60/k * ln(c/a) met k = 25.
        let m = TempoMap::new(&[TempoPoint { beat: 0.0, bpm: 100.0 }, TempoPoint { beat: 4.0, bpm: 200.0 }], 120.0);
        let expected = 60.0 / 25.0 * 2f64.ln();
        assert!(close(m.seconds_at(4.0), expected));
        assert!(close(m.bpm_at(2.0), 150.0));
        // Na de ramp: vast 200.
        assert!(close(m.seconds_at(6.0), expected + 0.6));
        for beat in [0.5, 1.0, 2.5, 3.99, 5.0, 10.0, -3.0] {
            assert!(close(m.beat_at(m.seconds_at(beat)), beat), "beat {beat}");
        }
    }

    #[test]
    fn unsorted_points_and_bad_values_are_cleaned_up() {
        let m = TempoMap::new(&[TempoPoint { beat: 8.0, bpm: 90.0 }, TempoPoint { beat: 0.0, bpm: 90.0 }, TempoPoint { beat: f64::NAN, bpm: 1.0 }, TempoPoint { beat: 4.0, bpm: 0.0 }], 120.0);
        assert_eq!(m.points().len(), 3);
        assert!(m.points().iter().all(|p| p.bpm >= 1.0));
        assert!(m.seconds_at(8.0).is_finite());
    }
}
