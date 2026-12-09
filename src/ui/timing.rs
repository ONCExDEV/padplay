//! Verwerkingstijd binnen PadPlay: hoe lang het duurt van het binnenkomen van een knopdruk (MIDI-
//! callback) tot PadPlay hem verwerkt heeft, en tot het bijbehorende lichtbeeld klaarstaat.
//! Dit is alleen de tijd in PadPlay zelf. Wat de USB-verbinding, de Launchpad en de geluidskaart
//! erbij optellen is hier niet in te zien.

use std::time::{Duration, Instant};

/// Lopend gemiddelde, maximum en laatste waarde van een meting.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Stat {
    pub count: u64,
    pub avg_ms: f64,
    pub max_ms: f64,
    pub last_ms: f64,
}

impl Stat {
    pub fn add(&mut self, d: Duration) {
        let ms = d.as_secs_f64() * 1000.0;
        self.count += 1;
        // Gemiddelde over (ongeveer) de laatste 200 metingen.
        self.avg_ms += (ms - self.avg_ms) / self.count.min(200) as f64;
        self.max_ms = self.max_ms.max(ms);
        self.last_ms = ms;
    }

    /// "gem. / max" in milliseconden, of `None` zonder metingen.
    pub fn summary(&self) -> Option<String> {
        (self.count > 0).then(|| format!("{:.2} / {:.2} ms", self.avg_ms, self.max_ms))
    }
}

/// De twee metingen van het hoofdscherm.
#[derive(Default)]
pub struct InternalTiming {
    /// Knopdruk binnen tot het spel hem verwerkt heeft (klank en licht zijn dan ingepland).
    pub handled: Stat,
    /// Knopdruk binnen tot het lichtbeeld voor de Launchpad klaarstaat.
    pub light: Stat,
    /// Drukmomenten van dit beeld, voor de lichtmeting.
    pending: Vec<Instant>,
}

impl InternalTiming {
    /// Een druk is verwerkt (aangeroepen direct na het verwerken).
    pub fn handled_press(&mut self, at: Instant) {
        self.handled.add(at.elapsed());
        self.pending.push(at);
    }

    /// Het lichtbeeld staat klaar voor de Launchpad: sluit de metingen van dit beeld af.
    pub fn light_ready(&mut self) {
        for at in self.pending.drain(..) {
            self.light.add(at.elapsed());
        }
    }

    pub fn reset(&mut self) {
        *self = Self::default();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stat_tracks_average_max_and_last() {
        let mut s = Stat::default();
        assert_eq!(s.summary(), None);
        s.add(Duration::from_millis(2));
        s.add(Duration::from_millis(4));
        assert_eq!(s.count, 2);
        assert!((s.avg_ms - 3.0).abs() < 1e-9);
        assert!((s.max_ms - 4.0).abs() < 1e-9);
        assert!((s.last_ms - 4.0).abs() < 1e-9);
        assert_eq!(s.summary().as_deref(), Some("3.00 / 4.00 ms"));
    }

    #[test]
    fn light_measurement_follows_handled_presses() {
        let mut t = InternalTiming::default();
        // Zonder druk geen lichtmeting.
        t.light_ready();
        assert_eq!(t.light.count, 0);
        let at = Instant::now();
        t.handled_press(at);
        t.handled_press(at);
        assert_eq!(t.handled.count, 2);
        t.light_ready();
        assert_eq!(t.light.count, 2);
        // De volgende keer zijn de drukmomenten al verwerkt.
        t.light_ready();
        assert_eq!(t.light.count, 2);
        t.reset();
        assert_eq!(t.handled.count, 0);
    }
}
