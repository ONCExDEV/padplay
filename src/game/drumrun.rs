//! Drums van een cover beluisteren: het gekozen deel loopt door en begint steeds opnieuw. Alleen de
//! tijd; geluid en beeld doet de Studio. Opnemen gebeurt bij Opnemen (zie `record`).

/// Een klap op een drumpad: (songtijd, welke drum, hoe hard 0..1).
pub type Hit = (f64, usize, f32);

#[derive(Clone, Debug, Default)]
pub struct DrumRun {
    /// Het deel dat speelt (s).
    pub from: f64,
    pub to: f64,
    /// Waar de eerste ronde begon.
    pub begun: f64,
    /// Steeds opnieuw beginnen (anders stopt het aan het eind).
    pub looped: bool,
    /// Klok waarop `from` in deze ronde klinkt.
    pub play_at: f64,
    pub started: bool,
    /// Het geluid van de volgende ronde staat al klaar.
    pub queued: bool,
    /// Tot waar (songtijd) de drums die meeklinken al naar de geluidskaart zijn.
    pub ahead: f64,
}

impl DrumRun {
    /// `begin` = waar de eerste ronde begint (tussen `from` en `to`).
    pub fn new((from, to): (f64, f64), begin: f64, looped: bool, now: f64) -> Self {
        let begin = if begin >= from && begin < to - 0.05 { begin } else { from };
        Self { from, to, begun: begin, looped, play_at: now - (begin - from), ahead: begin, ..Self::default() }
    }

    /// Songtijd in deze ronde.
    pub fn time(&self, now: f64) -> f64 {
        self.from + (now - self.play_at)
    }

    /// Is de ronde voorbij? Herhaalt het deel, dan begint meteen de volgende.
    pub fn wrap(&mut self, now: f64) -> bool {
        if !self.started || self.time(now) < self.to {
            return false;
        }
        if self.looped {
            // Na een hapering (venster versleept) niet alle gemiste rondes inhalen.
            let len = (self.to - self.from).max(0.1);
            self.play_at += len * ((now - self.play_at) / len).floor().max(1.0);
            self.queued = false;
            self.ahead = self.from;
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_part_repeats_without_catching_up() {
        let mut r = DrumRun::new((10.0, 14.0), 12.0, true, 100.0);
        r.started = true;
        assert!((r.time(100.0) - 12.0).abs() < 1e-9 && !r.wrap(101.9));
        assert!(r.wrap(102.0));
        assert!((r.time(102.0) - 10.0).abs() < 1e-9 && r.ahead == 10.0);
        // Lang stilgestaan: gewoon verder in de ronde die nu loopt.
        assert!(r.wrap(114.5));
        assert!((r.time(114.5) - 10.5).abs() < 1e-9);
    }

    #[test]
    fn a_whole_song_stops_at_the_end() {
        let mut r = DrumRun::new((0.0, 9.0), 20.0, false, 50.0);
        r.started = true;
        assert_eq!(r.begun, 0.0, "buiten het deel = van voren af aan");
        assert!(r.wrap(59.0) && r.time(59.0) >= r.to);
    }
}
