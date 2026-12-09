//! Velocity en Note Length in lichtketens. De importer leest de instellingen statisch en volgt
//! per fysieke druk welke noten er met welke aanslag en timing uit de keten komen. Noten die
//! zo de Launchpad bereiken, worden lichtclips: noot = lampje, aanslag = paletkleur.

use super::model::{LightClip, LightEvent};

/// Meer noten per fysieke knop volgt de importer niet (akkoorden in geneste racks).
pub(super) const MAX_NOTES_PER_KEY: usize = 1024;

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
    /// Drive of Compand staat niet op 0. De handleiding zegt alleen dat Drive de waarden naar de
    /// uiteinden duwt en dat Compand ze binnen de grenzen van de kromme uitrekt of samenperst; de
    /// formule is niet gedocumenteerd. Aangenomen (zoals de kromme in het device getekend wordt):
    /// de uiteinden blijven vast. Alleen daar is de uitkomst dan bekend (zie [`Velocity::exact`]).
    pub curved: bool,
}

impl Velocity {
    /// Plaats van de aanslag op de kromme (0..=1), of `None` als Gate de noot weglaat.
    fn position(&self, velocity: u8) -> Option<f64> {
        let v = f64::from(velocity);
        let high = self.lowest + self.range;
        if self.mode == 1 && !(self.lowest..=high).contains(&v) {
            return None;
        }
        Some(if self.range > 0.0 { (v.clamp(self.lowest, high) - self.lowest) / self.range } else { 1.0 })
    }

    /// Is de uitkomst voor deze aanslag bekend? Met Drive of Compand alleen op de uiteinden van de
    /// kromme, of als de kromme er niet toe doet (Fixed, Out Low = Out Hi, noot valt weg).
    pub fn exact(&self, velocity: u8) -> bool {
        if !self.curved || !self.notes || self.mode == 2 || self.out_low == self.out_high {
            return true;
        }
        self.position(velocity).is_none_or(|t| t == 0.0 || t == 1.0)
    }

    pub fn apply(&self, velocity: u8) -> Option<u8> {
        if !self.notes {
            return Some(velocity);
        }
        let out = if self.mode == 2 {
            // Fixed: "Out Hi" geldt voor alle noten (Ableton-handleiding, Velocity).
            self.out_high
        } else {
            let t = self.position(velocity)?;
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ArpStyle {
    Up,
    Down,
    Diverge,
}

/// Ableton's Arpeggiator: Up, Down of Diverge, vrije
/// snelheid in ms, geen Retrigger, Hold of aanslagverloop, en een eindig aantal Repeats.
///
/// Uit de Ableton-handleiding: Gate is de nootlengte als percentage van de Rate (boven 100%
/// overlappen de noten); het patroon speelt eerst op de oorspronkelijke toonhoogte en daarna
/// `steps` keer telkens `distance` halve tonen hoger (Steps 2 = drie niveaus). Aanname, niet
/// gemeten: één Repeat is één doorgang door alle transpositieniveaus (lichtprojecten zetten
/// Repeats 1 met Steps 3 voor een lijn van vier pads), en elke binnenkomende noot (of groep
/// noten met dezelfde start en hetzelfde einde) speelt een eigen patroon.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Arpeggiator {
    pub style: ArpStyle,
    /// Tijd tussen twee noten in tellen.
    pub rate: f64,
    /// Nootlengte als fractie van `rate`.
    pub gate: f64,
    pub repeats: u32,
    pub steps: u8,
    pub distance: i16,
}

impl Arpeggiator {
    /// De noten die het patroon van deze noten (één knop) uitstuurt. `None` als een noot pas na
    /// loslaten begint: dat volgt de importer niet.
    pub fn apply(&self, notes: &[Timed]) -> Option<Vec<Timed>> {
        let mut groups: Vec<(Moment, Moment, Vec<Timed>)> = Vec::new();
        for n in notes {
            match groups.iter_mut().find(|g| g.0 == n.start && g.1 == n.end) {
                Some(g) => g.2.push(*n),
                None => groups.push((n.start, n.end, vec![*n])),
            }
        }
        let mut out = Vec::new();
        for (start, end, mut chord) in groups {
            let Moment::Press(s) = start else { return None };
            // Een noot die tot het loslaten duurt: aangenomen dat de knop lang genoeg vast blijft.
            let until = match end {
                Moment::Press(e) => e,
                Moment::Release(_) => f64::INFINITY,
            };
            chord.sort_by_key(|n| n.pitch);
            if self.style == ArpStyle::Down {
                chord.reverse();
            }
            let levels = u32::from(self.steps) + 1;
            let total = (self.repeats.saturating_mul(levels).saturating_mul(chord.len() as u32)).min(4096);
            for i in 0..total {
                let at = s + f64::from(i) * self.rate;
                if at >= until {
                    break;
                }
                let mut index = i as usize % chord.len();
                if self.style == ArpStyle::Diverge {
                    // Het Live 11-diagram begint bij de bovenste middelste noot,
                    // wisselt omlaag en omhoog en werkt naar buiten.
                    let middle = chord.len() / 2;
                    index = if index.is_multiple_of(2) { middle + index / 2 } else { middle - 1 - index / 2 };
                }
                let n = chord[index];
                let level = (i / chord.len() as u32) % levels;
                let pitch = i32::from(n.pitch) + i32::from(self.distance) * level as i32;
                if (0..=127).contains(&pitch) {
                    out.push(Timed { pitch: pitch as u8, start: Moment::Press(at), end: Moment::Press(at + self.rate * self.gate), shaped: true, ..n });
                }
            }
        }
        Some(out)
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
    // Ableton-MIDI-effecten (Note Length, Arpeggiator) rekenen in tellen: volgt het tempo.
    Some(LightClip { name, ticks_per_beat: TICKS_PER_BEAT, events, follows_tempo: true, ..LightClip::default() })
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

/// De noten van een lichtclip (uit een lichtbestand): een kleur aan is een noot-aan met die kleur
/// als aanslag, uit (of een nieuwe kleur op dezelfde noot) is de noot-uit. Een noot die tot het
/// eind blijft branden heeft een oneindig einde. Tijden in tellen vanaf de start van de clip.
pub(super) fn clip_notes(clip: &LightClip) -> Option<Vec<Timed>> {
    let tpb = f64::from(clip.ticks_per_beat.max(1));
    let mut events = clip.events.clone();
    events.sort_by_key(|e| e.tick);
    let mut open: [Option<(f64, u8)>; 128] = [None; 128];
    let mut out = Vec::new();
    for e in &events {
        let at = f64::from(e.tick) / tpb;
        let k = usize::from(e.note & 127);
        if let Some((start, velocity)) = open[k].take() {
            out.push(Timed { pitch: e.note & 127, velocity, start: Moment::Press(start), end: Moment::Press(at), shaped: true });
        }
        if e.color != 0 {
            open[k] = Some((at, e.color.min(127)));
        }
        if out.len() > MAX_NOTES_PER_KEY * 64 {
            return None;
        }
    }
    for (k, o) in open.iter().enumerate() {
        if let Some((start, velocity)) = *o {
            out.push(Timed { pitch: k as u8, velocity, start: Moment::Press(start), end: Moment::Press(f64::INFINITY), shaped: true });
        }
    }
    Some(out)
}

/// Noten terug naar een lichtclip met de instellingen van `source` (herhalen, overslaan van
/// stilte). Noten die pas na loslaten zouden beginnen kan een lichtbestand niet: `None`.
pub(super) fn notes_clip(source: &LightClip, notes: &[Timed]) -> Option<LightClip> {
    let tpb = f64::from(source.ticks_per_beat.max(1));
    let tick = |beats: f64| (beats.max(0.0) * tpb).round().min(f64::from(u32::MAX)) as u32;
    let mut events = Vec::new();
    for n in notes {
        let (Moment::Press(s), Moment::Press(e)) = (n.start, n.end) else { return None };
        if !s.is_finite() {
            continue;
        }
        if e.is_finite() && tick(e) <= tick(s) {
            continue;
        }
        events.push(LightEvent { tick: tick(s), note: n.pitch, color: n.velocity, ..Default::default() });
        if e.is_finite() {
            events.push(LightEvent { tick: tick(e), note: n.pitch, color: 0, ..Default::default() });
        }
    }
    // Op dezelfde tik eerst uit, dan aan: een volgende noot neemt het lampje over.
    events.sort_by_key(|e| (e.tick, e.color != 0));
    Some(LightClip { name: format!("{} (rack)", source.name), events, ..source.clone() })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn light_clips_become_notes_and_back() {
        let ev = |tick, note, color| LightEvent { tick, note, color, ..Default::default() };
        let clip = LightClip { name: "a".into(), ticks_per_beat: 96, events: vec![ev(0, 36, 5), ev(48, 36, 9), ev(96, 36, 0), ev(0, 37, 3)], ..Default::default() };
        let notes = clip_notes(&clip).unwrap();
        // Kleur 5 tot de nieuwe kleur, kleur 9 tot uit, en 37 blijft branden.
        assert!(notes.contains(&Timed { pitch: 36, velocity: 5, start: Moment::Press(0.0), end: Moment::Press(0.5), shaped: true }));
        assert!(notes.contains(&Timed { pitch: 36, velocity: 9, start: Moment::Press(0.5), end: Moment::Press(1.0), shaped: true }));
        assert!(notes.iter().any(|n| n.pitch == 37 && n.end == Moment::Press(f64::INFINITY)));
        // Note Length 0,25 tel vanaf de noot-aan.
        let short: Vec<Timed> = notes.iter().map(|n| Length { on_release: false, beats: 0.25 }.apply(*n)).collect();
        let back = notes_clip(&clip, &short).unwrap();
        let evs: Vec<(u32, u8, u8)> = back.events.iter().map(|e| (e.tick, e.note, e.color)).collect();
        assert!(evs.contains(&(24, 36, 0)) && evs.contains(&(48, 36, 9)) && evs.contains(&(72, 36, 0)));
        assert!(evs.contains(&(24, 37, 0)), "ook de blijvende noot krijgt de lengte");
        // Zonder bewerking: dezelfde lichtjes.
        let same = notes_clip(&clip, &notes).unwrap();
        assert!(same.events.iter().any(|e| (e.tick, e.note, e.color) == (0, 37, 3)));
        assert!(!same.events.iter().any(|e| e.note == 37 && e.color == 0), "blijft branden");
    }

    fn clip_events(c: &Option<LightClip>) -> Vec<(u32, u8, u8)> {
        c.as_ref().map(|c| c.events.iter().map(|e| (e.tick, e.note, e.color)).collect()).unwrap_or_default()
    }

    #[test]
    fn velocity_modes() {
        let v = |mode, lowest, range, out_low, out_high| Velocity { mode, notes: true, lowest, range, out_low, out_high, curved: false };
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
    fn velocity_drive_and_compand_only_at_the_ends_of_the_curve() {
        let v = |lowest, range, out_low, out_high| Velocity { mode: 0, notes: true, lowest, range, out_low, out_high, curved: true };
        // Invoer 127 bovenaan het bereik (Mini MK3): de kromme doet er niet toe.
        assert!(v(0.0, 127.0, 1.0, 13.0).exact(127));
        assert_eq!(v(0.0, 127.0, 1.0, 13.0).apply(127), Some(13));
        // Onder het bereik geknipt: onderkant van de kromme.
        assert!(v(64.0, 63.0, 1.0, 13.0).exact(10));
        // Ertussen: de kromme is niet bekend.
        assert!(!v(0.0, 127.0, 1.0, 13.0).exact(64));
        // Lowest 1 + Range 127 laat 127 net onder de bovenkant: ook niet bekend.
        assert!(!v(1.0, 127.0, 1.0, 3.0).exact(127));
        // Out Low = Out Hi of Fixed: de kromme doet er niet toe.
        assert!(v(1.0, 127.0, 9.0, 9.0).exact(64));
        assert!(Velocity { mode: 2, ..v(0.0, 127.0, 1.0, 13.0) }.exact(64));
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

    fn arp(repeats: u32, steps: u8, distance: i16) -> Arpeggiator {
        Arpeggiator { style: ArpStyle::Up, rate: 0.25, gate: 2.0, repeats, steps, distance }
    }

    fn starts(notes: &[Timed]) -> Vec<(u8, f64)> {
        notes
            .iter()
            .map(|n| match n.start {
                Moment::Press(t) => (n.pitch, t),
                Moment::Release(t) => (n.pitch, -t),
            })
            .collect()
    }

    #[test]
    fn arpeggiator_transposes_one_note_into_a_line() {
        // Steps 3, Distance +1, Repeats 1 (Virtual Riot): vier noten naast elkaar, om de Rate.
        let out = arp(1, 3, 1).apply(&[Timed::held(36)]).unwrap();
        assert_eq!(starts(&out), vec![(36, 0.0), (37, 0.25), (38, 0.5), (39, 0.75)]);
        // Gate 200%: elke noot duurt twee keer de Rate en is licht (gevormd).
        assert!(out.iter().all(|n| n.shaped && n.end == n.start.after(0.5)));
        // Twee Repeats: de hele transpositiereeks nog eens.
        let out = arp(2, 1, -4).apply(&[Timed::held(60)]).unwrap();
        assert_eq!(out.iter().map(|n| n.pitch).collect::<Vec<_>>(), vec![60, 56, 60, 56]);
    }

    #[test]
    fn arpeggiator_stops_at_the_end_of_the_input_note() {
        let input = Length { on_release: false, beats: 0.6 }.apply(Timed::held(40));
        let out = arp(10, 7, 4).apply(&[input]).unwrap();
        assert_eq!(starts(&out), vec![(40, 0.0), (44, 0.25), (48, 0.5)]);
    }

    #[test]
    fn arpeggiator_plays_a_chord_up_or_down() {
        let chord = [Timed::held(43), Timed::held(36), Timed::held(40)];
        let up = arp(1, 0, 0).apply(&chord).unwrap();
        assert_eq!(up.iter().map(|n| n.pitch).collect::<Vec<_>>(), vec![36, 40, 43]);
        let down = Arpeggiator { style: ArpStyle::Down, ..arp(1, 0, 0) }.apply(&chord).unwrap();
        assert_eq!(down.iter().map(|n| n.pitch).collect::<Vec<_>>(), vec![43, 40, 36]);
        // Een noot die pas bij loslaten begint, volgt de importer niet.
        let late = Length { on_release: true, beats: 0.5 }.apply(Timed::held(36));
        assert_eq!(arp(1, 0, 0).apply(&[late]), None);
    }

    #[test]
    fn arpeggiator_diverge_shapes_a_single_note() {
        let arp = Arpeggiator { style: ArpStyle::Diverge, rate: 0.04, gate: 0.5, ..arp(1, 0, 0) };
        let result = arp.apply(&[Timed::held(60)]).unwrap();
        assert_eq!(starts(&result), vec![(60, 0.0)]);
        assert_eq!(result[0].end, Moment::Press(0.02));
        let four = [Timed::held(71), Timed::held(60), Timed::held(67), Timed::held(64)];
        assert_eq!(arp.apply(&four).unwrap().iter().map(|n| n.pitch).collect::<Vec<_>>(), [67, 64, 71, 60]);
        let five = [four.as_slice(), &[Timed::held(73)]].concat();
        assert_eq!(arp.apply(&five).unwrap().iter().map(|n| n.pitch).collect::<Vec<_>>(), [67, 64, 71, 60, 73]);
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
