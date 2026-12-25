//! Looper voor Jam: vier sporen die op de maat opnemen en daarna blijven herhalen,
//! met kwantiseren en een metronoom. Alles krijgt de klok (`now`, s) mee, zodat het testbaar is.

use serde::{Deserialize, Serialize};

pub const TRACKS: usize = 4;

/// Wat een druk afspeelt.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Trigger {
    /// Melodie-pad (groep in de indeling).
    Group(usize),
    /// Drumpad (index in de kit).
    Kit(usize),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LoopEvent {
    /// Seconden vanaf het begin van de loop.
    pub offset: f64,
    pub trigger: Trigger,
    pub vel: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LoopState {
    Empty,
    /// Wacht op de volgende maat om te beginnen met opnemen.
    Armed,
    Recording,
    Playing,
    Muted,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum Quantize {
    Off,
    Sixteenth,
    #[default]
    Eighth,
    Beat,
}

impl Quantize {
    pub const ALL: [Quantize; 4] = [Quantize::Off, Quantize::Sixteenth, Quantize::Eighth, Quantize::Beat];

    pub fn name(self) -> &'static str {
        match self {
            Quantize::Off => t!("Uit", "Off"),
            Quantize::Sixteenth => "1/16",
            Quantize::Eighth => "1/8",
            Quantize::Beat => "1/4",
        }
    }

    /// Rasterstap als deel van een tel.
    fn step(self) -> Option<f64> {
        match self {
            Quantize::Off => None,
            Quantize::Sixteenth => Some(0.25),
            Quantize::Eighth => Some(0.5),
            Quantize::Beat => Some(1.0),
        }
    }

    pub fn next(self) -> Quantize {
        let i = Quantize::ALL.iter().position(|q| *q == self).unwrap_or(0);
        Quantize::ALL[(i + 1) % Quantize::ALL.len()]
    }
}

#[derive(Clone, Debug)]
pub struct LoopTrack {
    pub state: LoopState,
    pub events: Vec<LoopEvent>,
    /// Klok-tijd waarop de loop (of de opname) begint.
    pub start: f64,
    /// Lengte van de loop (s); 0 zolang er opgenomen wordt.
    pub length: f64,
    pub bars: u32,
    last_pos: f64,
}

impl Default for LoopTrack {
    fn default() -> Self {
        Self { state: LoopState::Empty, events: Vec::new(), start: 0.0, length: 0.0, bars: 0, last_pos: 0.0 }
    }
}

impl LoopTrack {
    /// 0..1 binnen de loop (voor de interface).
    pub fn progress(&self, now: f64) -> f32 {
        match self.state {
            LoopState::Playing | LoopState::Muted if self.length > 0.0 => (((now - self.start).rem_euclid(self.length)) / self.length) as f32,
            _ => 0.0,
        }
    }
}

/// Wat de looper in een frame wil laten klinken.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum LoopOutput {
    Play { track: usize, trigger: Trigger, vel: f32 },
    Click { accent: bool },
}

pub struct Looper {
    pub tracks: [LoopTrack; TRACKS],
    pub bpm: f64,
    /// Klok-tijd van maat 0 (gezet bij de eerste opname of het aanzetten van de metronoom).
    pub origin: Option<f64>,
    pub metronome: bool,
    pub quantize: Quantize,
    last_beat: Option<i64>,
}

impl Looper {
    pub fn new(bpm: f64) -> Self {
        Self { tracks: Default::default(), bpm: bpm.clamp(40.0, 260.0), origin: None, metronome: false, quantize: Quantize::default(), last_beat: None }
    }

    pub fn beat_len(&self) -> f64 {
        60.0 / self.bpm
    }

    pub fn bar_len(&self) -> f64 {
        4.0 * self.beat_len()
    }

    pub fn set_tempo(&mut self, bpm: f64) {
        if self.tracks.iter().all(|t| t.state == LoopState::Empty) {
            self.bpm = bpm.clamp(40.0, 260.0);
        }
    }

    fn origin(&mut self, now: f64) -> f64 {
        *self.origin.get_or_insert(now)
    }

    /// Begin van de volgende maat; een druk vlak na een maatstreep telt nog voor die maat.
    pub fn next_bar(&mut self, now: f64) -> f64 {
        let o = self.origin(now);
        let bars = (now - o) / self.bar_len();
        let k = bars.floor();
        if bars - k < 0.06 { o + k * self.bar_len() } else { o + (k + 1.0) * self.bar_len() }
    }

    /// Positie in de maat (0..1) en welke tel (0..3), voor de interface.
    pub fn bar_phase(&self, now: f64) -> Option<(f32, u32)> {
        let o = self.origin?;
        let beats = ((now - o) / self.beat_len()).max(0.0);
        Some(((beats / 4.0).fract() as f32, (beats.floor() as u32) % 4))
    }

    fn anything_playing(&self) -> bool {
        self.tracks.iter().any(|t| matches!(t.state, LoopState::Playing | LoopState::Muted | LoopState::Recording))
    }

    /// Knop van spoor `i`: opnemen → afspelen → dempen → weer aan.
    pub fn press(&mut self, i: usize, now: f64) {
        if i >= TRACKS {
            return;
        }
        let running = self.anything_playing();
        let next_bar = self.next_bar(now);
        let bar_len = self.bar_len();
        let t = &mut self.tracks[i];
        match t.state {
            LoopState::Empty => {
                t.events.clear();
                t.length = 0.0;
                if running {
                    t.state = LoopState::Armed;
                    t.start = next_bar;
                } else {
                    // Eerste loop: direct beginnen, de maat begint nu.
                    self.origin = Some(now);
                    self.last_beat = None;
                    t.state = LoopState::Recording;
                    t.start = now;
                }
            }
            LoopState::Armed => t.state = LoopState::Empty,
            LoopState::Recording => {
                let bars = ((now - t.start) / bar_len).round().max(1.0);
                t.bars = bars as u32;
                t.length = bars * bar_len;
                let len = t.length;
                for e in t.events.iter_mut() {
                    e.offset = e.offset.rem_euclid(len);
                }
                t.events.sort_by(|a, b| a.offset.total_cmp(&b.offset));
                t.last_pos = (now - t.start).rem_euclid(len);
                t.state = if t.events.is_empty() { LoopState::Empty } else { LoopState::Playing };
            }
            LoopState::Playing => t.state = LoopState::Muted,
            LoopState::Muted => t.state = LoopState::Playing,
        }
    }

    pub fn clear(&mut self, i: usize) {
        if let Some(t) = self.tracks.get_mut(i) {
            *t = LoopTrack::default();
        }
        if !self.anything_playing() && !self.metronome {
            self.origin = None;
        }
    }

    pub fn clear_all(&mut self) {
        for i in 0..TRACKS {
            self.clear(i);
        }
    }

    /// Alles dempen (of weer aan als alles al stil was).
    pub fn toggle_all(&mut self) {
        let any_playing = self.tracks.iter().any(|t| t.state == LoopState::Playing);
        for t in self.tracks.iter_mut() {
            match t.state {
                LoopState::Playing if any_playing => t.state = LoopState::Muted,
                LoopState::Muted if !any_playing => t.state = LoopState::Playing,
                _ => {}
            }
        }
    }

    pub fn toggle_metronome(&mut self, now: f64) {
        self.metronome = !self.metronome;
        if self.metronome {
            self.origin(now);
        }
    }

    /// Een druk opnemen in de sporen die nu opnemen.
    pub fn record(&mut self, trigger: Trigger, vel: f32, now: f64) {
        let step = self.quantize.step().map(|s| s * self.beat_len());
        for t in self.tracks.iter_mut().filter(|t| t.state == LoopState::Recording) {
            let mut off = now - t.start;
            if let Some(s) = step {
                off = (off / s).round() * s;
            }
            t.events.push(LoopEvent { offset: off.max(0.0), trigger, vel });
        }
    }

    /// Elke frame: opnames starten, loops afspelen, metronoom tikken.
    pub fn update(&mut self, now: f64) -> Vec<LoopOutput> {
        let mut out = Vec::new();
        for (i, t) in self.tracks.iter_mut().enumerate() {
            if t.state == LoopState::Armed && now >= t.start {
                t.state = LoopState::Recording;
            }
            if !matches!(t.state, LoopState::Playing | LoopState::Muted) || t.length <= 0.0 || now < t.start {
                continue;
            }
            let pos = (now - t.start).rem_euclid(t.length);
            let wrapped = pos < t.last_pos;
            if t.state == LoopState::Playing {
                for e in &t.events {
                    let due = if wrapped { e.offset > t.last_pos || e.offset <= pos } else { e.offset > t.last_pos && e.offset <= pos };
                    if due {
                        out.push(LoopOutput::Play { track: i, trigger: e.trigger, vel: e.vel });
                    }
                }
            }
            t.last_pos = pos;
        }
        if let Some(o) = self.origin {
            let beat = ((now - o) / self.beat_len()).floor() as i64;
            if self.last_beat != Some(beat) {
                if self.metronome && beat >= 0 {
                    out.push(LoopOutput::Click { accent: beat.rem_euclid(4) == 0 });
                }
                self.last_beat = Some(beat);
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plays(out: &[LoopOutput]) -> Vec<Trigger> {
        out.iter()
            .filter_map(|o| match o {
                LoopOutput::Play { trigger, .. } => Some(*trigger),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn record_and_loop() {
        let mut l = Looper::new(120.0); // maat = 2 s
        l.quantize = Quantize::Off;
        l.press(0, 10.0);
        assert_eq!(l.tracks[0].state, LoopState::Recording);
        l.record(Trigger::Group(3), 1.0, 10.0);
        l.record(Trigger::Kit(1), 1.0, 11.0);
        // Stoppen vlak voor het einde van maat 1: wordt 1 maat.
        l.press(0, 11.9);
        assert_eq!(l.tracks[0].state, LoopState::Playing);
        assert!((l.tracks[0].length - 2.0).abs() < 1e-9);
        // Volgende ronde: beide gebeurtenissen klinken weer.
        let mut fired = Vec::new();
        let mut t = 11.9;
        while t < 13.5 {
            t += 1.0 / 60.0;
            fired.extend(plays(&l.update(t)));
        }
        assert_eq!(fired, vec![Trigger::Group(3), Trigger::Kit(1)]);
        // Dempen: niets meer.
        l.press(0, 14.0);
        let mut muted = Vec::new();
        while t < 17.0 {
            t += 1.0 / 60.0;
            muted.extend(plays(&l.update(t)));
        }
        assert!(muted.is_empty());
    }

    #[test]
    fn second_track_waits_for_the_bar_and_quantizes() {
        let mut l = Looper::new(120.0);
        l.press(0, 0.0);
        l.record(Trigger::Group(0), 1.0, 0.0);
        l.press(0, 2.0);
        // Spoor 2 halverwege een maat: wacht tot de volgende maat (4,0 s).
        l.press(1, 2.7);
        assert_eq!(l.tracks[1].state, LoopState::Armed);
        assert!((l.tracks[1].start - 4.0).abs() < 1e-9);
        l.update(4.01);
        assert_eq!(l.tracks[1].state, LoopState::Recording);
        // Kwantiseren op achtsten (0,25 s): 4,61 → 0,5 s na de start.
        l.record(Trigger::Kit(2), 1.0, 4.61);
        assert!((l.tracks[1].events[0].offset - 0.5).abs() < 1e-9);
    }

    #[test]
    fn metronome_ticks_on_beats() {
        let mut l = Looper::new(120.0);
        l.toggle_metronome(0.0);
        let mut clicks = Vec::new();
        let mut t = 0.0;
        while t < 4.0 {
            for o in l.update(t) {
                if let LoopOutput::Click { accent } = o {
                    clicks.push(accent);
                }
            }
            t += 0.01;
        }
        assert_eq!(clicks.len(), 8);
        assert_eq!(clicks.iter().filter(|a| **a).count(), 2);
    }
}
