//! Interne uitvoering van lichtprogramma's. De importer leest device-instellingen als data.

use super::model::{Delay, LightClip, LightEvent};
use super::tempo::TempoMap;
use std::time::{Duration, Instant};

/// Een reeks paletstappen op de binnenkomende noot.
pub(super) struct PaletteSequence {
    pub colors: Vec<u8>,
    pub interval: Delay,
    pub repeat_while_held: bool,
}

impl PaletteSequence {
    pub fn compile(&self, name: String, note: u8, bpm: f64) -> LightClip {
        const TPB: u16 = 960;
        let step = (self.interval.seconds(bpm) * bpm / 60.0 * f64::from(TPB)).round().max(1.0) as u32;
        let period = step.saturating_mul(self.colors.len() as u32);
        let events =
            self.colors.iter().copied().chain([0]).enumerate().map(|(index, color)| LightEvent { tick: (index as u32).saturating_mul(step), note, color, rgb: None, ..Default::default() }).collect();
        LightClip { name, ticks_per_beat: TPB, events, repeat_ticks: self.repeat_while_held.then_some(period), ..LightClip::default() }
    }
}

/// Hoe tellen van een lichtclip in tijd worden omgezet: een vast tempo vanaf `origin`, of de
/// tempokaart van de lopende tijdlijn (tel 0 = `origin`, het begin van de tijdlijn).
#[derive(Clone, Copy)]
pub(super) struct Clock<'a> {
    pub origin: Instant,
    pub spb: f64,
    pub tempo: Option<&'a TempoMap>,
}

impl Clock<'_> {
    fn offset(&self, secs: f64) -> Instant {
        if secs >= 0.0 { self.origin + Duration::from_secs_f64(secs.min(1e9)) } else { self.origin.checked_sub(Duration::from_secs_f64((-secs).min(1e9))).unwrap_or(self.origin) }
    }

    /// Tijdstip van tel `beat`.
    pub fn time(&self, beat: f64) -> Instant {
        match self.tempo {
            Some(map) => self.offset(map.seconds_at(beat)),
            None => self.offset(beat * self.spb),
        }
    }

    /// Tel op tijdstip `at`.
    pub fn beat(&self, at: Instant) -> f64 {
        let secs = if at >= self.origin { at.duration_since(self.origin).as_secs_f64() } else { -self.origin.duration_since(at).as_secs_f64() };
        match self.tempo {
            Some(map) => map.beat_at(secs),
            None => secs / self.spb.max(1e-9),
        }
    }
}

/// Een cursor in een lichtclip, met dezelfde klok voor eenmalige en aangehouden effecten.
pub(super) struct Cursor {
    /// Tel (op de klok) waarop tick `origin` van de clip valt; schuift op bij elke herhaling.
    start: f64,
    origin: u32,
    next: usize,
}

impl Cursor {
    pub fn new(clip: &LightClip, start: f64) -> Self {
        Self { start, origin: if clip.skip_silence { clip.first_tick() } else { 0 }, next: 0 }
    }

    fn beats(clip: &LightClip, ticks: u32) -> f64 {
        f64::from(ticks) / f64::from(clip.ticks_per_beat.max(1))
    }

    /// Eerste gebeurtenis van een herhaling: bij `loop_from` de eerste vanaf dat punt.
    fn loop_index(clip: &LightClip) -> usize {
        if clip.loop_from == 0 { 0 } else { clip.events.iter().position(|e| e.tick >= clip.loop_from).unwrap_or(clip.events.len()) }
    }

    fn loop_tick(clip: &LightClip) -> u32 {
        clip.events.get(Self::loop_index(clip)).map_or(clip.first_tick(), |e| e.tick)
    }

    pub fn next_at(&self, clip: &LightClip, clock: &Clock) -> Option<Instant> {
        let ticks = match clip.events.get(self.next) {
            Some(event) => event.tick.saturating_sub(self.origin),
            None => clip.repeat_ticks?.saturating_add(Self::loop_tick(clip).saturating_sub(self.origin)),
        };
        Some(clock.time(self.start + Self::beats(clip, ticks)))
    }

    pub fn take_due(&mut self, clip: &LightClip, now: Instant, clock: &Clock) -> Option<LightEvent> {
        if self.next >= clip.events.len() {
            let period = Self::beats(clip, clip.repeat_ticks?);
            let now_beat = clock.beat(now);
            if period <= 0.0 || now_beat < self.start + period {
                return None;
            }
            // Bij een herhaalpunt telt de tijd vóór dat punt niet mee voor het aantal rondes.
            let lead = if clip.loop_from == 0 { 0.0 } else { Self::beats(clip, Self::loop_tick(clip).saturating_sub(self.origin)) };
            let cycles = (now_beat - self.start - lead) / period;
            // Na bijvoorbeeld slaapstand direct naar de huidige cyclus.
            self.start += period * cycles.floor().max(1.0);
            self.next = Self::loop_index(clip);
        }
        if self.next_at(clip, clock)? > now {
            return None;
        }
        let event = *clip.events.get(self.next)?;
        self.next += 1;
        Some(event)
    }

    pub fn finished(&self, clip: &LightClip) -> bool {
        clip.repeat_ticks.is_none() && self.next >= clip.events.len()
    }
}
