//! Drums over een cover spelen: het gekozen deel loopt door (en begint steeds opnieuw), en elke klap
//! op een drumpad wordt onthouden. Alleen de tijd en de slagen; geluid en beeld doet de Studio.

/// Een klap op een drumpad: (songtijd, welke drum, hoe hard 0..1).
pub type Hit = (f64, usize, f32);

/// Zo kort voor het einde van een ronde is een klap al voor de eerste tel van de volgende bedoeld.
const EARLY: f64 = 0.08;

#[derive(Clone, Debug, Default)]
pub struct DrumRun {
    /// Het deel dat speelt (s).
    pub from: f64,
    pub to: f64,
    /// Waar de eerste ronde begon: wat daarvoor staat, is nu niet gespeeld.
    pub begun: f64,
    /// Steeds opnieuw beginnen (anders stopt het aan het eind).
    pub looped: bool,
    pub recording: bool,
    /// Klok waarop `from` in deze ronde klinkt.
    pub play_at: f64,
    pub started: bool,
    /// Wacht op de eerste klap: dan begint het liedje.
    pub wait_pad: bool,
    /// Hoeveelste ronde (vanaf 0).
    pub round: u32,
    /// Klappen van deze ronde.
    pub played: Vec<Hit>,
    next: Vec<Hit>,
    /// Drums uit eerdere rondes.
    earlier: Vec<usize>,
    /// Het geluid van de volgende ronde staat al klaar.
    pub queued: bool,
    /// Tot waar (songtijd) de drums die meeklinken al naar de geluidskaart zijn.
    pub ahead: f64,
    /// Alles wat er deze keer gespeeld is.
    pub total: usize,
}

impl DrumRun {
    /// `begin` = waar de eerste ronde begint (tussen `from` en `to`).
    pub fn new((from, to): (f64, f64), begin: f64, looped: bool, recording: bool, now: f64, count_in: f64) -> Self {
        let begin = if begin >= from && begin < to - 0.05 { begin } else { from };
        Self { from, to, begun: begin, looped, recording, play_at: now + count_in.max(0.0) - (begin - from), ahead: begin, ..Self::default() }
    }

    /// Opnemen dat pas begint bij de eerste klap.
    pub fn on_first_pad(part: (f64, f64), begin: f64, looped: bool) -> Self {
        Self { wait_pad: true, play_at: f64::INFINITY, ..Self::new(part, begin, looped, true, 0.0, 0.0) }
    }

    /// Songtijd in deze ronde (voor `from` tijdens het aftellen).
    pub fn time(&self, now: f64) -> f64 {
        self.from + (now - self.play_at)
    }

    /// Waar het liedje klinkt op het moment van een klap; None = nog niet begonnen.
    pub fn song_time(&self, now: f64) -> Option<f64> {
        if self.wait_pad { Some(self.begun) } else { Some(self.time(now)).filter(|t| *t >= self.first() - EARLY) }
    }

    /// Een klap. Geeft true als het liedje hiermee begint.
    pub fn press(&mut self, now: f64, pad: usize, strength: f32) -> bool {
        if !self.recording {
            return false;
        }
        let begins = self.wait_pad;
        if begins {
            (self.wait_pad, self.started, self.play_at) = (false, true, now - (self.begun - self.from));
        }
        // Vlak voor de start na het aftellen telt als de eerste tel.
        let t = self.time(now);
        if t < self.first() - EARLY {
            return false;
        }
        self.total += 1;
        if self.looped && t > self.to - EARLY {
            self.next.push((self.from, pad, strength));
        } else {
            self.played.push((t.clamp(self.first(), self.to), pad, strength));
        }
        begins
    }

    /// Heb je deze drum in deze ronde al gespeeld? Dan klinkt de oude opname ervan niet meer mee.
    pub fn plays(&self, pad: usize) -> bool {
        self.played.iter().any(|h| h.1 == pad)
    }

    /// Heb je deze drum in deze opname al gespeeld, ook in een eerdere ronde?
    pub fn pressed(&self, pad: usize) -> bool {
        self.played.iter().chain(&self.next).any(|h| h.1 == pad) || self.earlier.contains(&pad)
    }

    /// Is de ronde voorbij? Dan de klappen ervan, en begint (als het deel herhaalt) de volgende.
    pub fn wrap(&mut self, now: f64) -> Option<Vec<Hit>> {
        if !self.started || self.time(now) < self.to {
            return None;
        }
        let done = std::mem::replace(&mut self.played, std::mem::take(&mut self.next));
        self.earlier.extend(done.iter().map(|h| h.1));
        self.earlier.sort_unstable();
        self.earlier.dedup();
        if self.looped {
            // Na een hapering (venster versleept) niet alle gemiste rondes inhalen.
            let len = (self.to - self.from).max(0.1);
            self.play_at += len * ((now - self.play_at) / len).floor().max(1.0);
            self.round += 1;
            self.queued = false;
            self.ahead = self.from;
        }
        Some(done)
    }

    /// Van waar deze ronde gespeeld is.
    pub fn first(&self) -> f64 {
        if self.round == 0 { self.begun } else { self.from }
    }

    /// De laatste klap van deze ronde weer weg.
    pub fn undo(&mut self) -> Option<Hit> {
        let h = self.next.pop().or_else(|| self.played.pop())?;
        self.total = self.total.saturating_sub(1);
        Some(h)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rounds_repeat_and_keep_their_own_hits() {
        let mut r = DrumRun::new((10.0, 14.0), 0.0, true, true, 100.0, 2.0);
        // Tijdens het aftellen telt een klap niet, vlak voor de eerste tel wel.
        assert!(!r.press(100.5, 0, 1.0) && r.played.is_empty() && r.song_time(100.5).is_none());
        r.started = true;
        r.press(101.95, 0, 1.0);
        r.press(103.0, 1, 0.5);
        assert_eq!(r.played, [(10.0, 0, 1.0), (11.0, 1, 0.5)]);
        assert!(r.plays(1) && !r.plays(2));
        assert!(r.wrap(105.9).is_none());
        // Net te vroeg voor de volgende ronde.
        r.press(105.95, 0, 0.9);
        assert_eq!(r.wrap(106.01).unwrap().len(), 2);
        assert_eq!((r.round, r.played.as_slice()), (1, &[(10.0, 0, 0.9)][..]));
        assert!((r.time(107.0) - 11.0).abs() < 1e-9 && r.song_time(107.0) == Some(r.time(107.0)));
        assert!(r.pressed(0) && r.pressed(1) && !r.plays(1) && !r.pressed(2));
        assert_eq!(r.undo(), Some((10.0, 0, 0.9)));
        assert_eq!(r.undo(), None);
        // Lang stilgestaan: gewoon verder in de ronde die nu loopt.
        r.wrap(118.5);
        assert!((r.time(118.5) - 10.5).abs() < 1e-9);
    }

    #[test]
    fn the_first_press_starts_the_song_and_counts() {
        let mut r = DrumRun::on_first_pad((5.0, 9.0), 0.0, false);
        assert!(r.wrap(1000.0).is_none() && r.song_time(1000.0) == Some(5.0));
        assert!(r.press(50.0, 2, 1.0));
        assert_eq!(r.played, [(5.0, 2, 1.0)]);
        assert!(!r.press(51.0, 2, 1.0));
        assert_eq!(r.played[1].0, 6.0);
        assert_eq!(r.wrap(54.0).unwrap().len(), 2);
        // Verderop beginnen.
        let mut r = DrumRun::on_first_pad((5.0, 9.0), 7.0, false);
        assert!(r.press(50.0, 2, 1.0));
        assert_eq!((r.played[0].0, r.first()), (7.0, 7.0));
        // Tijdens het aftellen daarvoor telt een klap niet.
        let mut r = DrumRun::new((5.0, 9.0), 7.0, false, true, 0.0, 2.0);
        r.press(1.0, 0, 1.0);
        r.press(1.95, 0, 1.0);
        assert_eq!(r.played, [(7.0, 0, 1.0)]);
    }

    #[test]
    fn playing_can_begin_halfway_the_part() {
        let mut r = DrumRun::new((10.0, 14.0), 12.0, true, false, 100.0, 0.0);
        r.started = true;
        assert_eq!(r.first(), 12.0);
        assert!((r.time(100.0) - 12.0).abs() < 1e-9);
        r.press(100.5, 0, 1.0);
        assert!(r.played.is_empty());
        r.wrap(102.0);
        assert_eq!(r.first(), 10.0);
        assert!((r.time(102.0) - 10.0).abs() < 1e-9);
    }
}
