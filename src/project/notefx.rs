//! Velocity en Note Length in lichtketens. De importer leest de instellingen statisch en volgt
//! per fysieke druk welke noten er met welke aanslag en timing uit de keten komen. Noten die
//! zo de Launchpad bereiken, worden lichtclips: noot = lampje, aanslag = paletkleur.

use super::model::{LightClip, LightEvent};

/// Meer noten per fysieke knop volgt de importer niet (akkoorden in geneste racks).
pub(super) const MAX_NOTES_PER_KEY: usize = 64;

const TICKS_PER_BEAT: u16 = 960;

/// Een moment ten opzichte van de fysieke druk of het loslaten, in tellen.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Moment {
    Press(f64),
    Release(f64),
}

impl Moment {
    pub fn after(self, beats: f64) -> Self {
        match self {
            Self::Press(t) => Self::Press(t + beats),
            Self::Release(t) => Self::Release(t + beats),
        }
    }
}

/// Een uitgaande noot van een keten bij één druk.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Timed {
    pub pitch: u8,
    /// Aanslag van de noot-aan (1..=127).
    pub velocity: u8,
    pub start: Moment,
    pub end: Moment,
    /// Door Velocity of Note Length gevormd: zulke noten zijn bedoeld als licht.
    pub shaped: bool,
}

impl Timed {
    /// De noot van de fysieke knop zelf: aan bij indrukken, uit bij loslaten. Een Launchpad
    /// zonder aanslaggevoeligheid (zoals de Mini MK3) stuurt altijd 127.
    pub fn held(pitch: u8) -> Self {
        Self { pitch, velocity: 127, start: Moment::Press(0.0), end: Moment::Release(0.0), shaped: false }
    }

    /// Begint precies bij het indrukken.
    pub fn at_press(&self) -> bool {
        self.start == Moment::Press(0.0)
    }
}

/// Ableton's Velocity-effect voor de noot-aan. `None` uit [`Velocity::apply`] betekent dat de
/// noot verdwijnt (Gate-stand buiten bereik, of aanslag 0 = noot-uit).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Velocity {
    /// 0 = Clip, 1 = Gate, 2 = Fixed.
    pub mode: u8,
    /// Operation 0 (Velocity) of 2 (Both) verandert de noot-aan; 1 alleen de loslaataanslag.
    pub notes: bool,
    pub lowest: f64,
    pub range: f64,
    pub out_low: f64,
    pub out_high: f64,
}

impl Velocity {
    pub fn apply(&self, velocity: u8) -> Option<u8> {
        if !self.notes {
            return Some(velocity);
        }
        let out = if self.mode == 2 {
            // Fixed: "Out Hi" geldt voor alle noten (Ableton-handleiding, Velocity).
            self.out_high
        } else {
            let v = f64::from(velocity);
            let high = self.lowest + self.range;
            if self.mode == 1 && !(self.lowest..=high).contains(&v) {
                return None;
            }
            let t = if self.range > 0.0 { (v.clamp(self.lowest, high) - self.lowest) / self.range } else { 1.0 };
            self.out_low + t * (self.out_high - self.out_low)
        };
        let out = out.round().clamp(0.0, 127.0) as u8;
        (out > 0).then_some(out)
    }
}

/// Ableton's Note Length: een nieuwe noot bij noot-aan, of bij noot-uit van de binnenkomende noot.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Length {
    pub on_release: bool,
    /// Lengte van de uitgaande noot in tellen (Gate al toegepast).
    pub beats: f64,
}

impl Length {
    pub fn apply(&self, n: Timed) -> Timed {
        let start = if self.on_release { n.end } else { n.start };
        Timed { start, end: start.after(self.beats), shaped: true, ..n }
    }
}

/// Gesynchroniseerde lengte van Note Length in tellen. Bewezen is alleen dat index 5 een
/// zestiende is (Live 12-preset "16th Notes"); de rest neemt aan dat elke stap halveert
/// (standaard 4 = 1/8, 1 = een maat). Nog niet in Ableton gemeten.
pub(super) fn synced_beats(index: f64) -> f64 {
    let index = index.round().clamp(0.0, 12.0);
    0.25 * 2f64.powf(5.0 - index)
}

/// Lichtclips voor de noten die bij één fysieke knop de Launchpad bereiken.
#[derive(Debug, Default, PartialEq)]
pub(super) struct Clips {
    /// Start bij indrukken; alle noten eindigen op een vaste tijd.
    pub press: Option<LightClip>,
    /// Start bij indrukken; de lampjes gaan uit bij loslaten.
    pub held: Option<LightClip>,
    /// Start bij loslaten.
    pub release: Option<LightClip>,
}

fn ticks(beats: f64) -> u32 {
    (beats.max(0.0) * f64::from(TICKS_PER_BEAT)).round().min(f64::from(u32::MAX)) as u32
}

fn clip(name: String, mut events: Vec<LightEvent>) -> Option<LightClip> {
    if events.is_empty() {
        return None;
    }
    // Op dezelfde tik eerst uit, dan aan: een volgende stap neemt het lampje over.
    events.sort_by_key(|e| (e.tick, e.color != 0));
    Some(LightClip { name, ticks_per_beat: TICKS_PER_BEAT, events, ..LightClip::default() })
}

/// Zet uitgaande noten om in clips. `pad` zegt of een noot een lampje op deze Launchpad heeft.
pub(super) fn compile(name: &str, notes: &[Timed], pad: impl Fn(u8) -> bool) -> Clips {
    let (mut press, mut held, mut release) = (Vec::new(), Vec::new(), Vec::new());
    let event = |tick: f64, n: &Timed, color: u8| LightEvent { tick: ticks(tick), note: n.pitch, color, rgb: None, ..Default::default() };
    for n in notes.iter().filter(|n| pad(n.pitch)) {
        match (n.start, n.end) {
            (Moment::Press(s), Moment::Press(e)) if e > s => {
                press.push(event(s, n, n.velocity));
                press.push(event(e, n, 0));
            }
            (Moment::Press(s), Moment::Release(_)) => held.push(event(s, n, n.velocity)),
            (Moment::Release(s), Moment::Release(e)) if e > s => {
                release.push(event(s, n, n.velocity));
                release.push(event(e, n, 0));
            }
            _ => {}
        }
    }
    Clips { press: clip(format!("{name} (druk)"), press), held: clip(format!("{name} (vast)"), held), release: clip(format!("{name} (los)"), release) }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn clip_events(c: &Option<LightClip>) -> Vec<(u32, u8, u8)> {
        c.as_ref().map(|c| c.events.iter().map(|e| (e.tick, e.note, e.color)).collect()).unwrap_or_default()
    }

    #[test]
    fn velocity_modes() {
        let v = |mode, lowest, range, out_low, out_high| Velocity { mode, notes: true, lowest, range, out_low, out_high };
        // Fixed: Out Hi.
        assert_eq!(v(2, 1.0, 127.0, 1.0, 13.0).apply(127), Some(13));
        // Clip met Out Low = Out Hi: altijd die waarde.
        assert_eq!(v(0, 1.0, 127.0, 5.0, 5.0).apply(40), Some(5));
        // Bereik 1..3 op invoer 127 (Mini MK3): bijna bovenaan.
        assert_eq!(v(0, 1.0, 127.0, 1.0, 3.0).apply(127), Some(3));
        // Neutraal: Lowest 0, Range 127, uit 0..127.
        assert_eq!(v(0, 0.0, 127.0, 0.0, 127.0).apply(64), Some(64));
        // Uitkomst 0 is noot-uit: geen licht.
        assert_eq!(v(0, 1.0, 127.0, 1.0, 0.0).apply(127), None);
        // Gate laat noten buiten het bereik weg.
        assert_eq!(v(1, 1.0, 50.0, 1.0, 127.0).apply(127), None);
        // Alleen loslaataanslag: noot-aan blijft.
        assert_eq!(Velocity { notes: false, ..v(2, 0.0, 127.0, 0.0, 9.0) }.apply(127), Some(127));
    }

    #[test]
    fn synced_lengths() {
        assert_eq!(synced_beats(5.0), 0.25);
        assert_eq!(synced_beats(4.0), 0.5);
        assert_eq!(synced_beats(1.0), 4.0);
        assert_eq!(synced_beats(4.78), 0.25);
    }

    /// Note Length bij indrukken heeft een vaste lengte, ook als de knop eerder loskomt; bij
    /// noot-uit begint de noot pas bij loslaten.
    #[test]
    fn note_length_on_press_and_release() {
        let press = Length { on_release: false, beats: 0.5 }.apply(Timed::held(36));
        assert_eq!((press.start, press.end), (Moment::Press(0.0), Moment::Press(0.5)));
        let release = Length { on_release: true, beats: 0.5 }.apply(Timed::held(36));
        assert_eq!((release.start, release.end), (Moment::Release(0.0), Moment::Release(0.5)));
        // Op een noot met vaste lengte: noot-uit start na die lengte (kleurenreeks).
        let next = Length { on_release: true, beats: 0.5 }.apply(press);
        assert_eq!((next.start, next.end), (Moment::Press(0.5), Moment::Press(1.0)));
    }

    #[test]
    fn compile_splits_press_hold_and_release() {
        let a = Timed { velocity: 5, ..Length { on_release: false, beats: 0.5 }.apply(Timed::held(36)) };
        let b = Timed { velocity: 9, ..Length { on_release: true, beats: 0.5 }.apply(a) };
        let hold = Timed { pitch: 37, velocity: 3, shaped: true, ..Timed::held(37) };
        let late = Timed { velocity: 21, ..Length { on_release: true, beats: 0.25 }.apply(Timed::held(38)) };
        let clips = compile("x", &[b, a, hold, late], |_| true);
        // Overgang op tik 480: eerst uit, dan de volgende kleur.
        assert_eq!(clip_events(&clips.press), vec![(0, 36, 5), (480, 36, 0), (480, 36, 9), (960, 36, 0)]);
        assert_eq!(clip_events(&clips.held), vec![(0, 37, 3)]);
        assert_eq!(clip_events(&clips.release), vec![(0, 38, 21), (240, 38, 0)]);
        // Noten zonder lampje vallen weg.
        assert_eq!(compile("x", &[hold], |_| false), Clips::default());
    }
}
