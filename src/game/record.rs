//! Opnemen in de Studio: het liedje speelt door en elke druk op een pad wordt een knipmoment.

use crate::analysis::Analysis;
use crate::device::Pad;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum RecQuantize {
    Off,
    #[default]
    Half,
    Beat,
}

impl RecQuantize {
    pub const ALL: [RecQuantize; 3] = [RecQuantize::Off, RecQuantize::Half, RecQuantize::Beat];

    pub fn name(self) -> &'static str {
        match self {
            RecQuantize::Off => "Uit",
            RecQuantize::Half => "½ tel",
            RecQuantize::Beat => "Tel",
        }
    }
}

/// Leg een tijd op het dichtstbijzijnde (halve) tel-raster van het liedje.
pub fn quantize_time(a: &Analysis, t: f64, q: RecQuantize) -> f64 {
    if q == RecQuantize::Off || a.beats.is_empty() {
        return t;
    }
    let b = a.beat_at(t);
    let mut grid: Vec<f64> = Vec::with_capacity(6);
    for k in b.saturating_sub(1)..(b + 2).min(a.beats.len()) {
        let bt = a.beats[k];
        grid.push(bt);
        if q == RecQuantize::Half {
            let next = a.beats.get(k + 1).copied().unwrap_or(bt + a.beat_period());
            grid.push((bt + next) / 2.0);
        }
    }
    grid.into_iter().min_by(|x, y| (x - t).abs().total_cmp(&(y - t).abs())).unwrap_or(t)
}

/// Lopende opname.
#[derive(Clone, Debug, Default)]
pub struct Recording {
    /// Songtijd waar de opname begon.
    pub from: f64,
    /// Klok-tijd waarop het liedje begint te spelen (na het aftellen).
    pub play_at: f64,
    pub started: bool,
    /// (songtijd, pagina, pad)
    pub presses: Vec<(f64, u8, Pad)>,
    /// Songtijd waar gestopt is.
    pub end: Option<f64>,
}

impl Recording {
    pub fn new(from: f64, now: f64, count_in: f64) -> Self {
        Self { from, play_at: now + count_in.max(0.0), started: false, presses: Vec::new(), end: None }
    }

    pub fn press(&mut self, a: &Analysis, t: f64, page: u8, pad: Pad, q: RecQuantize) {
        if self.end.is_some() || t < self.from - 0.05 {
            return;
        }
        let tq = quantize_time(a, t, q).max(self.from);
        // Zelfde moment (na kwantiseren): de laatste druk wint.
        if let Some(last) = self.presses.last_mut()
            && (last.0 - tq).abs() < 0.03
        {
            *last = (tq, page, pad);
            return;
        }
        self.presses.push((tq, page, pad));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quantizes_to_beats() {
        let a = crate::analysis::analyze(&crate::analysis::tests::synth_song(120.0, 8, 22050));
        // 120 BPM: tellen om de 0,5 s.
        let t = 2.13;
        assert!((quantize_time(&a, t, RecQuantize::Beat) - 2.0).abs() < 0.04);
        assert!((quantize_time(&a, 2.2, RecQuantize::Half) - 2.25).abs() < 0.04);
        assert_eq!(quantize_time(&a, t, RecQuantize::Off), t);
        let mut r = Recording::new(1.0, 0.0, 0.0);
        r.press(&a, 2.02, 0, Pad::grid(0, 0), RecQuantize::Beat);
        r.press(&a, 1.99, 0, Pad::grid(1, 0), RecQuantize::Beat);
        assert_eq!(r.presses.len(), 1, "zelfde tel: laatste druk wint");
        assert_eq!(r.presses[0].2, Pad::grid(1, 0));
    }
}
