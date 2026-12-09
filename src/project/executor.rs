//! Interne uitvoering van lichtprogramma's. De importer leest device-instellingen als data.

use super::model::{Delay, LightClip, LightEvent};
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

/// Een cursor in een lichtclip, met dezelfde klok voor eenmalige en aangehouden effecten.
pub(super) struct Cursor {
    start: Instant,
    origin: u32,
    next: usize,
}

impl Cursor {
    pub fn new(clip: &LightClip, start: Instant) -> Self {
        Self { start, origin: if clip.skip_silence { clip.first_tick() } else { 0 }, next: 0 }
    }

    fn duration(clip: &LightClip, ticks: u32, spb: f64) -> Duration {
        Duration::from_secs_f64(f64::from(ticks) / f64::from(clip.ticks_per_beat.max(1)) * spb)
    }

    /// Eerste gebeurtenis van een herhaling: bij `loop_from` de eerste vanaf dat punt.
    fn loop_index(clip: &LightClip) -> usize {
        if clip.loop_from == 0 { 0 } else { clip.events.iter().position(|e| e.tick >= clip.loop_from).unwrap_or(clip.events.len()) }
    }

    fn loop_tick(clip: &LightClip) -> u32 {
        clip.events.get(Self::loop_index(clip)).map_or(clip.first_tick(), |e| e.tick)
    }

    pub fn next_at(&self, clip: &LightClip, spb: f64) -> Option<Instant> {
        let ticks = match clip.events.get(self.next) {
            Some(event) => event.tick.saturating_sub(self.origin),
            None => clip.repeat_ticks?.saturating_add(Self::loop_tick(clip).saturating_sub(self.origin)),
        };
        Some(self.start + Self::duration(clip, ticks, spb))
    }

    pub fn take_due(&mut self, clip: &LightClip, now: Instant, spb: f64) -> Option<LightEvent> {
        if self.next >= clip.events.len() {
            let period = Self::duration(clip, clip.repeat_ticks?, spb);
            if period.is_zero() || now < self.start + period {
                return None;
            }
            // Bij een herhaalpunt telt de tijd vóór dat punt niet mee voor het aantal rondes.
            let lead = if clip.loop_from == 0 { Duration::ZERO } else { Self::duration(clip, Self::loop_tick(clip).saturating_sub(self.origin), spb) };
            let cycles = now.saturating_duration_since(self.start + lead).as_secs_f64() / period.as_secs_f64();
            // Na bijvoorbeeld slaapstand direct naar de huidige cyclus.
            self.start += period.mul_f64(cycles.floor().max(1.0));
            self.next = Self::loop_index(clip);
        }
        if self.next_at(clip, spb)? > now {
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
