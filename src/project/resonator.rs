//! Resonator (Kaskobi): gegenereerde lichtpatronen rond de ingedrukte pad.
//!
//! PadPlay voert de Max-patches niet uit; alles komt statisch uit de patch-JSON en de opgeslagen
//! instellingen.
//!
//! - **v3.0 en v3.0.1** zijn dezelfde patch met andere parameternamen (zie [`Names`]). Eén model
//!   ([`SyncedGradient`]) bootst beide na: richtingen, ruit, vierkant en cirkel, naar buiten of
//!   naar binnen, met het opgeslagen palet en de opgeslagen tijden.
//! - Voor v3.0 bestaan opnames uit Ableton (`ableton-main-out.mid` en
//!   `ableton-right-corner.mid`, xenogenesis, 96 ticks per tel, 145 BPM). Het model met de
//!   opgeslagen instellingen van die exemplaren geeft dezelfde kleuren, starttijden en herhaling
//!   (NoteOnLoop). Alleen het laatste "uit" komt in Ableton ongeveer 22 ms later dan de patch
//!   voorspelt; dat is voor v3.0 als gemeten vertraging overgenomen ([`V30_OFF_LAG_US`]).
//! - v1.0 ([`Ripple`]) en v2.0 ([`Sweep`]) hebben een eigen patch.

use super::executor::PaletteSequence;
use super::kaskobi;
use super::layout::{note_to_pad, pad_to_note};
use super::model::{LightClip, LightEvent, ReleaseLed};
use super::xml::Node;
use crate::device::Pad;
use serde_json::Value;

/// Ticks per tel van de gegenereerde lichtclips (twee keer de 96 van de metingen, zodat een
/// gemeten stap van 13,5 tick exact past).
pub const TPB: u16 = 192;

/// Vingerafdruk (FNV-1a) van de standaard-kleur- en vormtabellen van Resonator v3.0,
/// zoals ze in alle zeven exemplaren in xenogenesis en alle 45 in Bilewater staan.
const DEFAULT_TABLES: u64 = 0x9c20_3afb_9665_624e;

/// Gemeten in de v3.0-opnames: het laatste "uit" van een kleurronde komt 3–6 tick (96 per tel,
/// 145 BPM), gemiddeld ongeveer 5 tick = 21,5 ms, later dan het eind van de ronde. Een herstart
/// van de ronde (NoteOnLoop) heeft die vertraging niet. De patch verklaart het niet.
const V30_OFF_LAG_US: u32 = 21_500;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Resonator {
    V30(SyncedGradient),
    V301(SyncedGradient),
    V1(Ripple),
    V2(Sweep),
}

/// Resonator v1.0 (ook "Resonator+v1.0"): een golf van noten met aanslag 127. Statisch uit de
/// patch gelezen, niet uitgevoerd:
///
/// - `notein` → `stripnote` → `table` (noot → Programmer-code rij·10+kolom) → `split 11 88`.
/// - De pad zelf gaat direct naar `makenote` (aanslag 127, lengte = `live.dial` in ms).
/// - Per richting een keten `pipe` (vertraging = `live.dial[1]` in ms) → `if`-grens → stap ±1,
///   ±10, ±9 of ±11; elke stap gaat naar `makenote` en terug in de `pipe`. De eerste uitvoer van
///   een keten is de pad zelf, daarna één stap per vertraging tot de rand.
/// - Vierkant (`pictctrl[12]`): de horizontale en verticale ketens starten bij elke stap twee
///   diagonalen, dus elke pad op Chebyshev-afstand k licht op na k vertragingen.
/// - Ruit (`pictctrl[15]`): de horizontale ketens starten bij elke stap een keten omhoog en
///   omlaag, dus Manhattan-afstand.
/// - "Include edge buttons" (`live.text`) verschuift de grenzen van kolom/rij 1–8 naar 0–9.
/// - `makenote` → `table[2]` (code → noot) → `midiout`. De hoeken geven noot 0 en vallen weg.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Ripple {
    /// Bits in de volgorde van [`RIPPLE_LINES`].
    lines: u8,
    square: bool,
    diamond: bool,
    edges: bool,
    delay_us: u32,
    length_us: u32,
}

/// Losse richtingen van v1.0: opgeslagen naam en stap (dx, dy).
const RIPPLE_LINES: [(&str, i16, i16); 8] =
    [("pictctrl[8]", -1, 0), ("pictctrl[9]", 1, 0), ("pictctrl[10]", 0, -1), ("pictctrl[11]", 0, 1), ("pictctrl[3]", -1, 1), ("pictctrl[4]", 1, -1), ("pictctrl[5]", 1, 1), ("pictctrl[6]", -1, -1)];

/// Programmer-code (rij·10+kolom) van een noot zoals `table` in v1.0, of 0.
pub(super) fn ripple_code(note: u8) -> u8 {
    match note_to_pad(note) {
        Some(p) if note != 26 => p.y * 10 + p.x,
        _ => 0,
    }
}

/// Noot voor een Programmer-code zoals `table[2]` in v1.0 (de hoeken vallen weg).
pub(super) fn ripple_note(code: i16) -> Option<u8> {
    let (x, y) = (code.rem_euclid(10) as u8, (code / 10) as u8);
    if !(0..100).contains(&code) || (x == 0 || x == 9) && (y == 0 || y == 9) {
        return None;
    }
    pad_to_note(Pad::new(x, y))
}

impl Ripple {
    fn from_device(blob: &Value, device: Node<'_>) -> Option<Self> {
        let saved = |name: &str| kaskobi::blob_num(blob, name);
        let switch = |n: Option<f64>| match n? {
            0.0 => Some(false),
            1.0 => Some(true),
            _ => None,
        };
        // Alleen de standaardtabellen: een andere indeling wordt niet geraden.
        let table = |name: &str| blob.get(name)?.as_array()?.iter().map(|v| v.as_f64()).collect::<Option<Vec<f64>>>();
        let input: Vec<f64> = (0..128u8).map(|n| f64::from(ripple_code(n))).collect();
        let output: Vec<f64> = (0..128i16).map(|c| f64::from(ripple_note(c).unwrap_or(0))).collect();
        if table("table")? != input || table("table[2]")? != output {
            return None;
        }
        let mut lines = 0;
        for (i, (name, _, _)) in RIPPLE_LINES.iter().enumerate() {
            if switch(saved(name))? {
                lines |= 1 << i;
            }
        }
        let ms = |name: &str, max: f64| saved(name).filter(|v| (10.0..=max).contains(v)).map(|v| (v * 1000.0).round() as u32);
        Some(Self {
            lines,
            square: switch(saved("pictctrl[12]"))?,
            diamond: switch(saved("pictctrl[15]"))?,
            edges: switch(kaskobi::param(device, "live.text"))?,
            delay_us: ms("live.dial[1]", 500.0)?,
            length_us: ms("live.dial", 2000.0)?,
        })
    }

    /// Mag een keten met stap (dx, dy) van `code` verder? De `if`-grenzen van de patch
    /// (`t 1 8 30 90`, met randknoppen `t 0 9 20 100`) werken op code + 10.
    fn allows(self, code: i16, (dx, dy): (i16, i16)) -> bool {
        let (low, high, bottom, top) = if self.edges { (0, 9, 20, 100) } else { (1, 8, 30, 90) };
        let v = code + 10;
        (dx >= 0 || v.rem_euclid(10) > low) && (dx <= 0 || v.rem_euclid(10) < high) && (dy >= 0 || v > bottom) && (dy <= 0 || v < top)
    }

    /// Eén keten: de eerste uitvoer is de startcode zelf (als de ingang hem doorlaat), daarna
    /// één stap per vertraging. `spawn`: ketens die bij elke uitvoer starten.
    fn walk(self, code: i16, step: (i16, i16), k: u32, spawn: &[(i16, i16)], out: &mut Vec<(u32, i16)>) {
        let d = step.1 * 10 + step.0;
        if !self.allows(code - d, step) {
            return;
        }
        let (mut code, mut k) = (code, k);
        loop {
            out.push((k, code));
            for &s in spawn {
                self.walk(code, s, k, &[], out);
            }
            if !self.allows(code, step) {
                break;
            }
            code += d;
            k += 1;
        }
    }

    /// (stap, noot) van alle noten die een druk op `note` uitstuurt, zonder dubbele.
    pub fn notes(self, note: u8) -> Vec<(u32, u8)> {
        let origin = i16::from(ripple_code(note));
        if !(11..=88).contains(&origin) {
            return Vec::new();
        }
        let mut out = vec![(0, origin)];
        for (i, &(_, dx, dy)) in RIPPLE_LINES.iter().enumerate() {
            if self.lines & (1 << i) != 0 {
                self.walk(origin, (dx, dy), 0, &[], &mut out);
            }
        }
        if self.square {
            self.walk(origin, (1, 0), 0, &[(1, 1), (1, -1)], &mut out);
            self.walk(origin, (-1, 0), 0, &[(-1, -1), (-1, 1)], &mut out);
            self.walk(origin, (0, -1), 0, &[(-1, -1), (1, -1)], &mut out);
            self.walk(origin, (0, 1), 0, &[(1, 1), (-1, 1)], &mut out);
        }
        if self.diamond {
            self.walk(origin, (-1, 0), 0, &[(0, 1), (0, -1)], &mut out);
            self.walk(origin, (1, 0), 0, &[(0, 1), (0, -1)], &mut out);
        }
        let mut notes: Vec<(u32, u8)> = out.into_iter().filter_map(|(k, code)| Some((k, ripple_note(code)?))).collect();
        notes.sort_unstable();
        notes.dedup();
        notes
    }

    /// De lichtclip van één druk. Zonder `iris` geeft elke noot kleur 127 tot zijn `makenote`-
    /// einde; een nieuwe noot op dezelfde pad zet hem opnieuw aan, het eerste einde zet hem uit.
    /// Met een Iris erna start elke noot diens kleurreeks; aangehouden reeksen stoppen bij het
    /// einde van de noot, eenmalige lopen af tot de volgende noot op die pad.
    pub(super) fn clip(self, note: u8, bpm: f64, iris: Option<&PaletteSequence>) -> Option<LightClip> {
        let delay = f64::from(self.delay_us) / 1000.0;
        let length = f64::from(self.length_us) / 1000.0;
        let marks = self.notes(note).into_iter().flat_map(|(k, n)| {
            let at = f64::from(k) * delay;
            [(n, at, 127), (n, at + length, 0)]
        });
        render(format!("Resonator v1.0 {note}"), marks, bpm, iris)
    }
}

/// Lichtclip uit de noten die een Resonator uitstuurt: (noot, ms, aanslag; 0 = noot-uit).
///
/// Zonder `iris` is de aanslag de kleur, zoals op de Launchpad. Met een Iris erna start elke
/// noot-aan diens kleurreeks; een aangehouden reeks stopt bij een noot-uit, een eenmalige loopt
/// af tot de volgende noot-aan op die pad. Gelijktijdig gaat een noot-uit vóór een noot-aan.
pub(super) fn render(name: String, marks: impl IntoIterator<Item = (u8, f64, u8)>, bpm: f64, iris: Option<&PaletteSequence>) -> Option<LightClip> {
    const TPB: u16 = 960;
    if !(bpm.is_finite() && bpm > 0.0) {
        return None;
    }
    let tick = |ms: f64| (ms * bpm / 60_000.0 * f64::from(TPB)).round() as u32;
    let mut per_note: std::collections::BTreeMap<u8, Vec<(f64, u8)>> = Default::default();
    for (n, at, velocity) in marks {
        per_note.entry(n).or_default().push((at, velocity));
    }
    let mut events = Vec::new();
    for (n, mut marks) in per_note {
        marks.sort_by(|a, b| a.0.total_cmp(&b.0).then((a.1 != 0).cmp(&(b.1 != 0))));
        marks.dedup();
        let mut push = |ms: f64, color: u8| events.push(LightEvent { tick: tick(ms), note: n, color, ..Default::default() });
        match iris {
            None => {
                for &(at, velocity) in &marks {
                    push(at, velocity);
                }
            }
            Some(seq) => {
                let step = (seq.interval.seconds(bpm) * 1000.0).max(1.0);
                let len = seq.colors.len();
                for (i, &(at, velocity)) in marks.iter().enumerate() {
                    if velocity == 0 {
                        if seq.repeat_while_held {
                            push(at, 0);
                        }
                        continue;
                    }
                    // Tot de volgende gebeurtenis die deze reeks onderbreekt.
                    let until = marks[i + 1..].iter().find(|&&(_, next)| next != 0 || seq.repeat_while_held).map_or(f64::INFINITY, |m| m.0);
                    for j in 0..4096 {
                        let t = at + j as f64 * step;
                        if t >= until {
                            break;
                        }
                        if j >= len && !seq.repeat_while_held {
                            push(t, 0);
                            break;
                        }
                        push(t, seq.colors[j % len]);
                    }
                }
            }
        }
    }
    events.sort_by_key(|e| e.tick);
    (!events.is_empty()).then(|| LightClip { name, ticks_per_beat: TPB, events, ..LightClip::default() })
}

/// Resonator v2.0 (ook "Resonator+v2.0"), statisch uit de patch gelezen. Alleen de stand die de
/// projecten gebruiken: menu "First", geen Inverse, "Time" (geen Hold), Gradients aan, losse
/// richtingen links/rechts/omhoog/omlaag.
///
/// - De pad zelf (via `live.menu` en `Inverse`) en per richting een keten in een subpatch
///   (`p Left`, `p Right`, `p Up`, `p Down`): de eerste uitvoer is de pad zelf, dan één stap per
///   `Step Delay` (`live.dial`), zolang de stap binnen `live.numbox` stappen van de start blijft
///   (`if $i1 > $i2 …` met start − stappen) en niet over de rand van de rij springt
///   (`% 10` → `sel 9`/`sel 0`; omhoog/omlaag `> 100`/`< 0`).
/// - Gradients: elke uitgestuurde noot start de kleurtabel (`live.numbox[26]` kleuren uit de
///   twaalf kleurvakken, in `funnel`-volgorde), om de `Time Between Colors` (`live.dial[2]`) een
///   stap, daarna kleur 0. Elke start loopt los van de andere (`pipe`), ook op dezelfde pad.
/// - "8 x 8" (`live.text` 0) laat alleen padnoten 36–99 door (`split 36 99`, `table[4]`);
///   "10 x 10" ook de randknoppen.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Sweep {
    /// Bits: links, rechts, omlaag, omhoog.
    directions: u8,
    steps: u8,
    full: bool,
    step_us: u32,
    color_us: u32,
    colors: [u8; 12],
    color_count: u8,
}

/// Kleurvakken van v2.0 in de volgorde van de `funnel` (opgeslagen naam per invoer 0–11).
const SWEEP_COLORS: [&str; 12] = [
    "live.numbox[9]",
    "live.numbox[11]",
    "live.numbox[12]",
    "live.numbox[13]",
    "live.numbox[10]",
    "live.numbox[16]",
    "live.numbox[15]",
    "live.numbox[14]",
    "live.numbox[25]",
    "live.numbox[24]",
    "live.numbox[23]",
    "live.numbox[22]",
];

/// Ingang van v2.0 (`table`): als v1.0, plus noot 18–25 → 1–8, 26 → 90 en 27 → 99.
fn sweep_code(note: u8) -> u8 {
    match note {
        18..=25 => note - 17,
        26 => 90,
        27 => 99,
        _ => ripple_code(note),
    }
}

/// Uitgang van v2.0 (`table[3]`): als v1.0, plus 90 → 26 en 99 → 27.
fn sweep_note(code: i16) -> u8 {
    match code {
        90 => 26,
        99 => 27,
        _ => ripple_note(code).unwrap_or(0),
    }
}

impl Sweep {
    fn from_device(blob: &Value, device: Node<'_>) -> Option<Self> {
        let param = |name: &str| kaskobi::param(device, name);
        let switch = |n: Option<f64>| match n? {
            0.0 => Some(false),
            1.0 => Some(true),
            _ => None,
        };
        // Menu "First", geen Inverse, "Time", Gradients aan.
        if param("live.menu") != Some(0.0) || switch(param("live.text[2]"))? || switch(param("live.text[1]"))? || !switch(param("live.text[4]"))? {
            return None;
        }
        let table = |name: &str| blob.get(name)?.as_array()?.iter().map(|v| v.as_f64()).collect::<Option<Vec<f64>>>();
        let input: Vec<f64> = (0..128u8).map(|n| f64::from(sweep_code(n))).collect();
        let output: Vec<f64> = (0..128i16).map(|c| f64::from(sweep_note(c))).collect();
        let pads: Vec<f64> = (0..128u8).map(|n| if (36..=99).contains(&n) { f64::from(n) } else { 0.0 }).collect();
        if table("table")? != input || table("table[3]")? != output || table("table[4]")? != pads {
            return None;
        }
        let saved = |name: &str| switch(kaskobi::blob_num(blob, name));
        // Diagonalen hebben een eigen opbouw in de patch; die is nog niet nagebootst.
        if ["pictctrl[3]", "pictctrl[4]", "pictctrl[5]", "pictctrl[6]"].iter().any(|name| saved(name) != Some(false)) {
            return None;
        }
        let mut directions = 0;
        for (i, name) in ["pictctrl[8]", "pictctrl[9]", "pictctrl[10]", "pictctrl[11]"].iter().enumerate() {
            if saved(name)? {
                directions |= 1 << i;
            }
        }
        let integer = |n: f64, low: f64, high: f64| (n.fract() == 0.0 && (low..=high).contains(&n)).then_some(n as u8);
        let ms = |name: &str| param(name).filter(|v| (10.0..=2000.0).contains(v)).map(|v| (v * 1000.0).round() as u32);
        let color_count = integer(param("live.numbox[26]")?, 1.0, 12.0)?;
        let mut colors = [0; 12];
        for (color, name) in colors.iter_mut().zip(SWEEP_COLORS).take(usize::from(color_count)) {
            *color = integer(param(name)?, 1.0, 127.0)?;
        }
        Some(Self { directions, steps: integer(param("live.numbox")?, 1.0, 10.0)?, full: switch(param("live.text"))?, step_us: ms("live.dial")?, color_us: ms("live.dial[2]")?, colors, color_count })
    }

    /// (stap, noot) van alle noten die een druk op `note` uitstuurt.
    pub fn notes(self, note: u8) -> Vec<(u32, u8)> {
        if !self.full && !(36..=99).contains(&note) {
            return Vec::new();
        }
        let origin = i16::from(sweep_code(note));
        let steps = i16::from(self.steps);
        let mut out = vec![(0, note)];
        // (stap per keer, mag de volgende code nog?)
        type Allowed = fn(i16, i16, i16) -> bool;
        let rules: [(i16, Allowed); 4] = [
            (-1, |next, origin, steps| next > origin - steps && next.rem_euclid(10) != 9),
            (1, |next, origin, steps| next < origin + steps && next.rem_euclid(10) != 0),
            (-10, |next, origin, steps| next > origin - steps * 10 && next >= 0),
            (10, |next, origin, steps| next < origin + steps * 10 && next <= 100),
        ];
        for (i, (d, allowed)) in rules.into_iter().enumerate() {
            if self.directions & (1 << i) == 0 {
                continue;
            }
            let (mut code, mut k) = (origin, 0);
            loop {
                out.push((k, sweep_note(code)));
                if !allowed(code + d, origin, steps) {
                    break;
                }
                code += d;
                k += 1;
            }
        }
        out.retain(|&(_, n)| n != 0 && (self.full || (36..=99).contains(&n)) && note_to_pad(n).is_some());
        out.sort_unstable();
        out.dedup();
        out
    }

    pub(super) fn clip(self, note: u8, bpm: f64, iris: Option<&PaletteSequence>) -> Option<LightClip> {
        let step = f64::from(self.step_us) / 1000.0;
        let gap = f64::from(self.color_us) / 1000.0;
        let colors = &self.colors[..usize::from(self.color_count)];
        let marks = self.notes(note).into_iter().flat_map(|(k, n)| {
            let at = f64::from(k) * step;
            colors.iter().enumerate().map(move |(i, &c)| (n, at + i as f64 * gap, c)).chain([(n, at + colors.len() as f64 * gap, 0)])
        });
        render(format!("Resonator v2.0 {note}"), marks, bpm, iris)
    }
}

/// v3.0- en v3.0.1-patronen op één Launchpad: richtingen, ruit, vierkant en cirkel, naar buiten
/// of naar binnen, met het opgeslagen palet en de opgeslagen tijden.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct SyncedGradient {
    directions: u8,
    diamond: bool,
    circle: bool,
    /// `Square` (`p Square`): ring k = alle pads op Chebyshev-afstand k.
    square: bool,
    /// `NoteOnStyle` "Inwards": de verste stap eerst, de pad zelf als laatste.
    inwards: bool,
    /// `NoteOffStyle`: richting van de uit-golf na een noot-uit (zelfde vormen en spreiding).
    off_inwards: bool,
    steps: u8,
    /// `AutoStep` (`p GetDistenceFromEdge`): het aantal stappen per pad tot de rand.
    auto_steps: bool,
    /// `LPEdges`: ook de randknoppen (anders alleen noten 36–99, `split 36 99`).
    edges: bool,
    /// `ColourMode` 0: de golfnoten gaan zonder `p Colour` naar `midiformat`; de aanslag is de kleur.
    pass_through: bool,
    /// `TriggerMode` 1 (`p PressBehaviour`): een noot-uit van de golf wordt een noot-aan met
    /// aanslag 127 en de makenote-duur.
    retrigger: bool,
    /// `InputMode` "Hold": de noot-uit komt bij loslaten (anders na de makenote-duur).
    hold: bool,
    /// `NoteOnLoop`: een ronde begint opnieuw zolang het lampje actief is (`ActiveButtons`).
    looped: bool,
    spread: Timing,
    color_step: Timing,
    /// Makenote-duur (`TimeMode1`), alleen gelezen als hij iets uitmaakt.
    length: Option<Timing>,
    colors: [u8; 16],
    color_count: u8,
    /// Vertraging van het laatste "uit" van een ronde (alleen v3.0, gemeten).
    off_lag: Timing,
    v30: bool,
}

/// Parameternamen van v3.0.1 en v3.0 (dezelfde patch). `blob` staat in de opgeslagen
/// toestand van het device, de rest in de Live-parameters.
struct Names {
    position: &'static str,
    colour_mode: &'static str,
    auto_step: &'static str,
    edges: &'static str,
    trigger: &'static str,
    square: &'static str,
    off_style: &'static str,
    on_style: &'static str,
    input_mode: &'static str,
    on_loop: &'static str,
    circle: &'static str,
    diamond: &'static str,
    /// In de volgorde van [`DIRECTIONS`].
    directions: [&'static str; 8],
    colour_steps: &'static str,
    steps: &'static str,
    /// (schakelaar, ms-vak, notenwaarde) van de drie timingblokken (bpatcher obj-41, obj-42, obj-109).
    spread: (&'static str, &'static str, &'static str),
    colour: (&'static str, &'static str, &'static str),
    length: (&'static str, &'static str, &'static str),
}

const V301_NAMES: Names = Names {
    position: "Launchpad Position",
    colour_mode: "ColourMode",
    auto_step: "AutoStep",
    edges: "LPEdges",
    trigger: "TriggerMode",
    square: "Square",
    off_style: "NoteOffStyle",
    on_style: "NoteOnStyle",
    input_mode: "InputMode",
    on_loop: "NoteOnLoop",
    circle: "Circle",
    diamond: "Diamond",
    directions: ["Left", "Right", "Up", "Down", "UpLeft", "UpRight", "DownLeft", "DownRight"],
    colour_steps: "ColourSteps",
    steps: "Steps",
    spread: ("live.text[40]", "TimeMode3ms", "TimeMode3sync"),
    colour: ("live.text[42]", "TimeMode2ms", "TimeMode2sync"),
    length: ("TimeMode1", "TimeMode1ms", "TimeMode1sync"),
};

/// v3.0: `parameter_longname` per object, uit de patch gelezen (bijv. `lppos` = `live.numbox[1]`,
/// `left` = `pictctrl[8]`, `NoteOnLoop`-knop obj-365 = `live.text[34]`).
const V30_NAMES: Names = Names {
    position: "live.numbox[1]",
    colour_mode: "live.text[33]",
    auto_step: "live.text[43]",
    edges: "live.text[41]",
    trigger: "live.text[60]",
    square: "pictctrl[12]",
    off_style: "live.text[62]",
    on_style: "live.text[61]",
    input_mode: "live.text[3]",
    on_loop: "live.text[34]",
    circle: "pictctrl[13]",
    diamond: "pictctrl[15]",
    directions: ["pictctrl[8]", "pictctrl[9]", "pictctrl[11]", "pictctrl[10]", "pictctrl[3]", "pictctrl[5]", "pictctrl[6]", "pictctrl[4]"],
    colour_steps: "live.numbox[40]",
    steps: "live.numbox",
    spread: ("live.text[40]", "live.numbox[42]", "live.numbox[41]"),
    colour: ("live.text[42]", "live.numbox[47]", "live.numbox[46]"),
    length: ("live.text[39]", "live.numbox[44]", "live.numbox[43]"),
};

/// Een tijd uit een timingblok van de patch: `Time` (ms-vak) of `Sync` (notenwaarde).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Timing {
    Micros(u32),
    Ticks(u32),
}

impl Timing {
    fn ticks(self, bpm: f64) -> f64 {
        match self {
            Self::Micros(us) => f64::from(us) / 1_000_000.0 * bpm / 60.0 * f64::from(TPB),
            Self::Ticks(t) => f64::from(t),
        }
    }
}

/// Opgeslagen waarde van een `live.numbox` met bereik 10–60000 ms en exponent 10. Live bewaart
/// de lineaire stand van de knop; de standaardwaarde 100 ms staat er als 31320,877.
fn exponential_ms(saved: f64) -> Option<f64> {
    (10.0..=60000.0).contains(&saved).then(|| 10.0 + 59990.0 * ((saved - 10.0) / 59990.0).powi(10))
}

const DIRECTIONS: [(&str, i16, i16); 8] = [("Left", -1, 0), ("Right", 1, 0), ("Up", 0, 1), ("Down", 0, -1), ("UpLeft", -1, 1), ("UpRight", 1, 1), ("DownLeft", -1, -1), ("DownRight", 1, -1)];

impl Resonator {
    pub fn from_device(name: &str, device: Node<'_>) -> Option<Self> {
        Self::read(name, device).ok()
    }

    /// Zoals [`Resonator::from_device`], met bij een weigering de reden in gewone taal.
    pub fn read(name: &str, device: Node<'_>) -> Result<Self, &'static str> {
        let b = kaskobi::blob(device);
        let plain = name.replace('+', " ");
        if plain.eq_ignore_ascii_case("Resonator v3.0.1") {
            return SyncedGradient::from_device(&b, device, &V301_NAMES).map(Self::V301);
        }
        if plain.eq_ignore_ascii_case("Resonator v1.0") {
            return Ripple::from_device(&b, device).map(Self::V1).ok_or("afwijkende tabellen of instellingen van Resonator v1.0");
        }
        if plain.eq_ignore_ascii_case("Resonator v2.0") {
            return Sweep::from_device(&b, device).map(Self::V2).ok_or("alleen menu First, geen Inverse, Time en Gradients met losse rechte richtingen worden nagebootst");
        }
        let lower = plain.to_ascii_lowercase();
        if lower.contains("resonator v3.0") && !lower.contains("v3.0.") {
            if b.as_object().is_none() {
                return Err("geen opgeslagen instellingen");
            }
            if tables_hash(&b) != DEFAULT_TABLES {
                return Err("afwijkende kleur- of vormtabellen");
            }
            return SyncedGradient::from_device(&b, device, &V30_NAMES).map(Self::V30);
        }
        Err("onbekende Resonator-versie")
    }

    /// Lichtclips bij het indrukken van één pad bij het projecttempo. `velocity`: de aanslag die
    /// de Resonator binnenkrijgt (alleen van belang als de golf de aanslag als kleur doorgeeft).
    pub fn make_clips(self, note: u8, velocity: u8, bpm: f64) -> Vec<LightClip> {
        match self {
            Self::V30(config) | Self::V301(config) => config.make_clips(note, velocity, bpm),
            Self::V1(_) | Self::V2(_) => self.note_clip(note, velocity, bpm, None).into_iter().collect(),
        }
    }

    /// Lichtclips bij het loslaten (de uit-golf van v3.0/v3.0.1 met `InputMode` Hold, als die
    /// iets aan de lampjes doet). Ze nemen hun lampjes over van de clip van de druk.
    pub fn release_clips(self, note: u8, bpm: f64) -> Vec<LightClip> {
        match self {
            Self::V30(config) | Self::V301(config) => config.release_clips(note, bpm),
            Self::V1(_) | Self::V2(_) => Vec::new(),
        }
    }

    /// Resonators die noten uitsturen: een Iris erna kleurt ze. `None` voor de andere.
    pub(super) fn note_clip(self, note: u8, velocity: u8, bpm: f64, iris: Option<&PaletteSequence>) -> Option<LightClip> {
        match self {
            Self::V1(ripple) => ripple.clip(note, bpm, iris),
            Self::V2(sweep) => sweep.clip(note, bpm, iris),
            Self::V30(config) | Self::V301(config) if config.sends_notes() => config.note_clip(note, velocity, bpm, iris),
            Self::V30(config) | Self::V301(config) if iris.is_some() && config.colour_notes() => config.colour_note_clip(note, bpm, iris),
            _ => None,
        }
    }

    /// Stuurt deze Resonator noten uit (die een Iris of Velocity erna nog kan omvormen)?
    pub fn sends_notes(self) -> bool {
        match self {
            Self::V1(_) | Self::V2(_) => true,
            Self::V30(config) | Self::V301(config) => config.sends_notes(),
        }
    }

    /// Kan een Iris direct erna de golf kleuren? Ook v3.0/v3.0.1 in de kleurstand (`ColourMode`
    /// 1, `Time`, zonder lus): `p Colour` stuurt zijn kleurstappen als noten (aanslag = kleur,
    /// 0 = uit) naar `midiformat`, en de Iris erna gebruikt daarvan alleen aan/uit.
    pub fn feeds_iris(self) -> bool {
        match self {
            Self::V1(_) | Self::V2(_) => true,
            Self::V30(config) | Self::V301(config) => config.sends_notes() || config.colour_notes(),
        }
    }
}

impl SyncedGradient {
    fn from_device(blob: &Value, device: Node<'_>, names: &Names) -> Result<Self, &'static str> {
        const UNKNOWN: &str = "onbekende of ongeldige instelling";
        let param = |name: &str| kaskobi::param(device, name);
        let saved = |name| kaskobi::blob_num(blob, name);
        let switch = |n: Option<f64>| match n {
            Some(0.0) => Ok(false),
            Some(1.0) => Ok(true),
            _ => Err(UNKNOWN),
        };
        // `p PositionCorrection` telt de positie in een 5×5-opstelling (13 = midden) op bij de
        // coördinaten en bij de grenzen van de generatoren; daarbuiten hangt het af van hoe Max'
        // `table` een index buiten bereik behandelt. Niet eenduidig.
        if saved(names.position) != Some(13.0) {
            return Err("Launchpad Position is niet 13 (midden): verschoven coördinaten in een opstelling met meer Launchpads worden niet nagebootst");
        }
        // `live.menu` Device: 0 = Launchpad; Extended, Piano en Raw MIDI gebruiken een andere
        // indeling (`---ResonatorMode`).
        if saved("Device") != Some(0.0) {
            return Err("Device is niet Launchpad (Launchpad Extended, Piano of Raw MIDI)");
        }
        // Menu's in de timingblokken.
        if ["umenu[2]", "umenu[3]", "umenu[4]"].iter().any(|k| saved(k).is_some_and(|v| v != 0.0)) {
            return Err("afwijkende menu-instelling in een timingblok");
        }
        // `SingleLED` en `pictctrl[16]` (v3.0: `pictctrl[17]`, `pictctrl[16]`) hebben in de patch
        // geen patchkabels: ze veranderen niets aan de uitvoer en worden niet gelezen.
        let pass_through = !switch(param(names.colour_mode))?;
        let retrigger = switch(param(names.trigger))?;
        let auto_steps = switch(param(names.auto_step))?;
        let edges = switch(param(names.edges))?;
        // Een noot-uit (aanslag 0) loopt als eigen golf door dezelfde generatoren, in de richting
        // van `NoteOffStyle`. In `p Colour` valt die golf weg; hij zet alleen per lampje
        // `ActiveButtons` op 0, en dat telt alleen voor de lus (`NoteOnLoop`).
        let off_inwards = switch(param(names.off_style))?;
        let inwards = switch(param(names.on_style))?;
        let hold = switch(param(names.input_mode))?;
        let looped = switch(param(names.on_loop))?;
        let circle = switch(saved(names.circle))?;
        let square = switch(saved(names.square))?;
        let diamond = switch(saved(names.diamond))?;
        let mut directions = 0;
        for (i, name) in names.directions.iter().enumerate() {
            if switch(saved(name))? {
                directions |= 1 << i;
            }
        }
        let integer = |n: Option<f64>, max: u8| n.filter(|n| n.fract() == 0.0 && (0.0..=f64::from(max)).contains(n)).map(|n| n as u8).ok_or(UNKNOWN);
        // Met AutoStep zet de patch het aantal stappen per pad; het vak telt dan niet.
        let steps = if auto_steps { 0 } else { integer(param(names.steps), 64)? };
        if steps == 0 && !auto_steps {
            return Err(UNKNOWN);
        }
        // De genummerde kleurvakken in de patch lopen van nu1 tot nu16 (in v3.0 en v3.0.1 dezelfde
        // namen). De tabel in de BlobSlot kan achterlopen op de actuele automatable parameters.
        let color_fields = [33, 21, 32, 31, 30, 20, 29, 28, 27, 19, 18, 17, 37, 36, 35, 34];
        let mut colors = [0; 16];
        let mut color_count = 0;
        if !pass_through {
            color_count = integer(param(names.colour_steps), 16)?;
            if color_count == 0 {
                return Err(UNKNOWN);
            }
            for (color, field) in colors.iter_mut().zip(color_fields).take(usize::from(color_count)) {
                *color = integer(kaskobi::param(device, &format!("live.numbox[{field}]")), 127)?;
            }
        }
        // Drie timingblokken in de patch (bpatcher obj-41, obj-42, obj-109): de schakelaar kiest
        // met 0 ("Time") het ms-vak en met 1 de notenwaarde `(60000/tempo)/(deling/4)`.
        let timing = |(toggle, ms, sync): (&str, &str, &str)| -> Result<Timing, &'static str> {
            match switch(param(toggle))? {
                false => Ok(Timing::Micros((param(ms).and_then(exponential_ms).ok_or(UNKNOWN)? * 1000.0).round() as u32)),
                true => {
                    let divisions = [128, 64, 48, 32, 24, 16, 12, 8, 4, 2, 1];
                    let index = usize::from(integer(param(sync), 10)?);
                    Ok(Timing::Ticks(4 * u32::from(TPB) / divisions[index]))
                }
            }
        };
        let spread = timing(names.spread)?;
        let color_step = if pass_through { Timing::Ticks(1) } else { timing(names.colour)? };
        // De makenote-duur: de noot-uit bij `Time`, en de duur van een omgezette noot-uit
        // (`TriggerMode`). Zonder lus, zonder omzetten en in de kleurstand maakt hij niets uit.
        let needs_length = (!hold && (looped || pass_through || retrigger)) || retrigger;
        let length = if needs_length { Some(timing(names.length)?) } else { None };
        let off_lag = Timing::Micros(if names.position == V30_NAMES.position { V30_OFF_LAG_US } else { 0 });
        Ok(Self {
            directions,
            diamond,
            circle,
            square,
            inwards,
            off_inwards,
            steps,
            auto_steps,
            edges,
            pass_through,
            retrigger,
            hold,
            looped,
            spread,
            color_step,
            length,
            colors,
            color_count,
            off_lag,
            v30: names.position == V30_NAMES.position,
        })
    }

    /// Stand van de lus voor het rapport: geen, met de makenote-tijd, of tijdens vasthouden.
    pub fn loop_label(self) -> &'static str {
        match (self.looped && !self.pass_through, self.hold) {
            (false, _) => "eenmalig",
            (true, false) => "herhalend, tijd",
            (true, true) => "herhalend",
        }
    }

    /// Vorm voor het rapport (de namen die PadPlay voor v3.0 al gebruikte).
    pub fn shape_label(self) -> &'static str {
        const LEFT_RIGHT: u8 = 0b11;
        const CROSS: u8 = 0b1111;
        let shapes = self.diamond || self.circle || self.square;
        match self.directions {
            _ if shapes => "vorm",
            0 => "puls",
            LEFT_RIGHT => "lijn",
            CROSS => "kruis",
            d if d.count_ones() == 1 => "één richting",
            _ => "richtingen",
        }
    }

    /// Bijzondere standen voor het rapport, in gewone taal.
    pub fn extras(self) -> Vec<&'static str> {
        let mut out = Vec::new();
        if self.pass_through {
            out.push("aanslag als kleur");
        }
        if self.retrigger {
            out.push("noot-uit start opnieuw");
        }
        if self.square {
            out.push("vierkant");
        }
        if self.auto_steps {
            out.push("stappen tot de rand");
        }
        if self.edges {
            out.push("randknoppen");
        }
        out
    }

    /// Stuurt de golf noten met de binnenkomende aanslag uit (`ColourMode` 0), zodat een Iris
    /// erna ze kleurt? Alleen bij `Time`: bij `Hold` hangt de uit-golf aan het loslaten.
    fn sends_notes(self) -> bool {
        self.pass_through && !self.hold
    }

    /// Kleurstand met `Time` en zonder lus: de kleurstappen per lampje als noten (zie `feeds_iris`).
    fn colour_notes(self) -> bool {
        !self.pass_through && !self.hold && !self.looped
    }

    /// De noten uit `p Colour` (aanslag = kleur, 0 = uit) als clip, gekleurd door een Iris erna.
    fn colour_note_clip(self, note: u8, bpm: f64, iris: Option<&PaletteSequence>) -> Option<LightClip> {
        let mut messages: Vec<(u8, u64, u8)> = Vec::new();
        for (target, on, off) in self.wave(note, bpm) {
            let timed = self.timed_messages(&on, &off, 127, bpm);
            let mut starts: Vec<u64> = timed.iter().filter(|m| m.1 != 0).map(|m| m.0).collect();
            starts.sort_unstable();
            starts.dedup();
            let deacts: Vec<u64> = timed.iter().filter(|m| m.1 == 0).map(|m| m.0).collect();
            self.rounds(&starts, Some(&deacts), u64::MAX, bpm, &mut |t, color| messages.push((target, t, color)));
        }
        messages.sort_by_key(|m| (m.1, m.2 != 0, m.0));
        self.note_render(format!("{} {note}", self.title()), messages, bpm, iris)
    }

    /// Aantal stappen voor een golf vanaf `origin`. Met AutoStep (`p GetDistanceFromEdge`): het
    /// grootste van x+1 (links), 10−x (rechts), 10−y (omhoog) en y+1 (omlaag), alleen voor de
    /// assen die `p AxisMeasurement` openzet (een richting erlangs, of cirkel, ruit of vierkant).
    fn steps_at(self, origin: Pad) -> u8 {
        if !self.auto_steps {
            return self.steps;
        }
        let on = |bits: &[usize]| bits.iter().any(|&i| self.directions & (1 << i) != 0) || self.diamond || self.circle || self.square;
        let (x, y) = (origin.x % 10, origin.y % 10);
        [(on(&[0, 4, 6]), x + 1), (on(&[1, 5, 7]), 10 - x), (on(&[2, 4, 5]), 10 - y), (on(&[3, 6, 7]), y + 1)].iter().filter(|(open, _)| *open).map(|&(_, d)| d).max().unwrap_or(0)
    }

    /// Stapnummers van de generatoren die dit lampje raken (de pad zelf is stap 0). Ringen van
    /// de cirkel overlappen (`(k-0,75)² < afstand² < (k+0,75)²`), dus een lampje kan vaker starten.
    /// Naar buiten geeft `p Single` de pad zelf altijd; naar binnen komt hij alleen uit de
    /// generatoren van een gekozen vorm (`p InvLeft` …), als laatste stap.
    fn distances(self, dx: i16, dy: i16, steps: u8, inwards: bool) -> Vec<i16> {
        let steps = i16::from(steps);
        let shapes = self.directions != 0 || self.diamond || self.circle || self.square;
        if (dx, dy) == (0, 0) {
            return if !inwards || (shapes && steps > 0) { vec![0] } else { Vec::new() };
        }
        let mut out = Vec::new();
        let radius = dx.abs().max(dy.abs());
        if DIRECTIONS.iter().enumerate().any(|(i, (_, x, y))| self.directions & (1 << i) != 0 && (x * radius, y * radius) == (dx, dy)) {
            out.push(radius);
        }
        if self.diamond {
            out.push(dx.abs() + dy.abs());
        }
        // `p Square`: |dx| = k en |dy| ≤ k, of |dy| = k en |dx| ≤ k (de hoeken twee keer, op
        // hetzelfde moment).
        if self.square {
            out.push(radius);
        }
        if self.circle {
            let r2 = f64::from(dx * dx + dy * dy);
            out.extend((1..steps).filter(|&k| (f64::from(k) - 0.75).powi(2) < r2 && r2 < (f64::from(k) + 0.75).powi(2)));
        }
        out.retain(|&d| d < steps);
        out
    }

    /// Per lampje van een golf vanaf `note`: (noot, vertragingen van de aan-golf, vertragingen van
    /// de uit-golf), in ticks van [`TPB`]. Zonder `LPEdges` alleen noten 36–99 (`split 36 99`),
    /// met `LPEdges` ook de randknoppen die de tabel van `p XYtonote` kent en PadPlay kan tonen.
    fn wave(self, note: u8, bpm: f64) -> Vec<(u8, Vec<u64>, Vec<u64>)> {
        // `p notetoXY` (`table[8]`) kent ook de randknoppen als startpunt.
        let Some(origin) = note_to_pad(note) else { return Vec::new() };
        if !(bpm.is_finite() && bpm > 0.0) {
            return Vec::new();
        }
        let steps = self.steps_at(origin);
        let spread = self.spread.ticks(bpm);
        let delay = |d: i16, inwards: bool| (f64::from(if inwards { i16::from(steps) - 1 - d } else { d }) * spread).round().clamp(0.0, 1e9) as u64;
        let targets: Vec<u8> = if self.edges { (0..=9u8).flat_map(|y| (0..=9u8).filter_map(move |x| pad_to_note(Pad::new(x, y)))).collect() } else { (36..=99).collect() };
        let mut leds = Vec::new();
        for target in targets {
            let pad = note_to_pad(target).unwrap();
            let (dx, dy) = (i16::from(pad.x) - i16::from(origin.x), i16::from(pad.y) - i16::from(origin.y));
            let mut on: Vec<u64> = self.distances(dx, dy, steps, self.inwards).iter().map(|&d| delay(d, self.inwards)).collect();
            if on.is_empty() {
                continue;
            }
            on.sort_unstable();
            on.dedup();
            let off = self.distances(dx, dy, steps, self.off_inwards).iter().map(|&d| delay(d, self.off_inwards)).collect();
            leds.push((target, on, off));
        }
        leds
    }

    /// Kleurrondes van één lampje volgens `p Colour`: elke start begint de reeks opnieuw. Aan het
    /// eind van een ronde begint hij opnieuw als `NoteOnLoop` aan staat en het lampje actief is
    /// (geen `deacts` tussen de start en het eind; `None` = altijd actief, zolang vastgehouden),
    /// anders gaat het lampje uit. Niets op of na `cut`.
    fn rounds(self, starts: &[u64], deacts: Option<&[u64]>, cut: u64, bpm: f64, put: &mut impl FnMut(u64, u8)) {
        /// Rondes per start: daarna gaat het lampje uit (een lus van 60 s met rondes van 10 ms
        /// zou anders tienduizenden gebeurtenissen geven).
        const MAX_ROUNDS: u32 = 256;
        let step = self.color_step.ticks(bpm).round().clamp(1.0, 1e9) as u64;
        let lag = self.off_lag.ticks(bpm).round().clamp(0.0, 1e9) as u64;
        let colors = &self.colors[..usize::from(self.color_count)];
        let pass = step * colors.len() as u64;
        for (j, &start) in starts.iter().enumerate() {
            let until = starts.get(j + 1).copied().unwrap_or(u64::MAX).min(cut);
            let (mut begin, mut rounds) = (start, 1);
            loop {
                for (i, &color) in colors.iter().enumerate() {
                    let t = begin + i as u64 * step;
                    if t < until {
                        put(t, color);
                    }
                }
                let end = begin + pass;
                if end >= until {
                    break;
                }
                let active = self.looped && deacts.is_none_or(|d| !d.iter().any(|t| (start..=end).contains(t)));
                if active && rounds < MAX_ROUNDS {
                    begin = end;
                    rounds += 1;
                } else {
                    if end + lag < until {
                        put(end + lag, 0);
                    }
                    break;
                }
            }
        }
    }

    /// Wat de golf per lampje uitstuurt (`p PressBehaviour`), in ticks na de druk: (activeringen,
    /// deactiveringen, aanslag per moment). `Time`: de noot-uit komt na de makenote-duur `D`.
    /// Een uit-golf die het lampje na `o` bereikt, geeft op `D+o` een noot-uit, of met
    /// `TriggerMode` een noot-aan 127 op `D+o` en een noot-uit op `2D+o`.
    fn timed_messages(self, on: &[u64], off: &[u64], velocity: u8, bpm: f64) -> Vec<(u64, u8)> {
        let d = self.length.map_or(0, |l| l.ticks(bpm).round().clamp(0.0, 1e9) as u64);
        let mut out: Vec<(u64, u8)> = on.iter().map(|&s| (s, velocity)).collect();
        for &o in off {
            if self.retrigger {
                out.extend([(d + o, 127), (2 * d + o, 0)]);
            } else {
                out.push((d + o, 0));
            }
        }
        out
    }

    /// Wat de uit-golf bij loslaten per lampje uitstuurt, in ticks na het loslaten.
    fn release_messages(self, off: &[u64], bpm: f64) -> Vec<(u64, u8)> {
        let d = self.length.map_or(0, |l| l.ticks(bpm).round().clamp(0.0, 1e9) as u64);
        off.iter().flat_map(|&o| if self.retrigger { vec![(o, 127), (o + d, 0)] } else { vec![(o, 0)] }).collect()
    }

    /// Lichtclip van noten (aanslag = kleur, of de kleurreeks van een Iris erna).
    fn note_render(self, name: String, messages: Vec<(u8, u64, u8)>, bpm: f64, iris: Option<&PaletteSequence>) -> Option<LightClip> {
        let ms = |t: u64| t as f64 * 60_000.0 / (bpm * f64::from(TPB));
        render(name, messages.into_iter().map(|(n, t, v)| (n, ms(t), v)), bpm, iris)
    }

    /// `ColourMode` 0 bij `Time`: de noten van de golf, voor een Iris erna of als eigen kleur.
    fn note_clip(self, note: u8, velocity: u8, bpm: f64, iris: Option<&PaletteSequence>) -> Option<LightClip> {
        let messages = self.wave(note, bpm).into_iter().flat_map(|(n, on, off)| self.timed_messages(&on, &off, velocity, bpm).into_iter().map(move |(t, v)| (n, t, v))).collect();
        self.note_render(format!("{} {note}", self.title()), messages, bpm, iris)
    }

    fn title(self) -> &'static str {
        if self.v30 { "Resonator v3.0" } else { "Resonator v3.0.1" }
    }

    /// Clips bij het loslaten (`Hold`): alleen als de uit-golf iets zichtbaars doet, namelijk bij
    /// `ColourMode` 0 (de aanslag 0 zet het lampje uit) of `TriggerMode` 1 (een nieuwe ronde).
    fn release_clips(self, note: u8, bpm: f64) -> Vec<LightClip> {
        if !self.hold || !(self.pass_through || self.retrigger) {
            return Vec::new();
        }
        let wave = self.wave(note, bpm);
        let clip = if self.pass_through {
            let messages = wave.into_iter().flat_map(|(n, _, off)| self.release_messages(&off, bpm).into_iter().map(move |(t, v)| (n, t, v))).collect();
            self.note_render(format!("{} {note} los", self.title()), messages, bpm, None)
        } else {
            let mut events = Vec::new();
            for (n, _, off) in wave {
                let messages = self.release_messages(&off, bpm);
                let mut starts: Vec<u64> = messages.iter().filter(|m| m.1 != 0).map(|m| m.0).collect();
                starts.sort_unstable();
                starts.dedup();
                let deacts: Vec<u64> = messages.iter().filter(|m| m.1 == 0).map(|m| m.0).collect();
                self.rounds(&starts, Some(&deacts), u64::MAX, bpm, &mut |t, color| events.push(LightEvent { tick: tick(t), note: n, color, ..Default::default() }));
            }
            events.sort_by_key(|e| (e.tick, e.color != 0, e.note));
            (!events.is_empty()).then(|| LightClip { name: format!("{} {note} los", self.title()), ticks_per_beat: TPB, events, ..LightClip::default() })
        };
        clip.map(|c| LightClip { takes_over: true, ..c }).into_iter().collect()
    }

    /// De golf van één pad, volgens `p Colour` in de patch:
    /// - Elke start (stap van de aan-golf) begint de kleurreeks van dat lampje opnieuw.
    /// - Aan het eind van een ronde gaat het lampje uit, tenzij `NoteOnLoop` aan staat en het
    ///   lampje nog actief is (`ActiveButtons`): dan begint de ronde opnieuw.
    /// - Actief vanaf elke start, tot de uit-golf het lampje bereikt. Die golf begint bij de
    ///   noot-uit: na de makenote-tijd (`Time`) of bij loslaten (`Hold`).
    /// - Bij `Hold` wordt dat één clip die eerst de golf opbouwt en daarna herhaalt
    ///   (`loop_from`), met per lampje de uit-golf (`release_wave`) voor de speler.
    fn make_clips(self, note: u8, velocity: u8, bpm: f64) -> Vec<LightClip> {
        let leds = self.wave(note, bpm);
        if self.pass_through {
            // Zonder `p Colour`: de aanslag is de kleur, een noot-uit zet het lampje uit. Bij
            // `Hold` komt de uit-golf pas bij loslaten (zie `release_clips`).
            let messages = leds
                .into_iter()
                .flat_map(|(n, on, off)| {
                    let messages = if self.hold { on.iter().map(|&s| (s, velocity)).collect() } else { self.timed_messages(&on, &off, velocity, bpm) };
                    messages.into_iter().map(move |(t, v)| (n, t, v))
                })
                .collect();
            return self.note_render(format!("{} {note}", self.title()), messages, bpm, None).into_iter().collect();
        }
        let step = self.color_step.ticks(bpm).round().clamp(1.0, 1e9) as u64;
        let pass = step * u64::from(self.color_count);
        let colors = &self.colors[..usize::from(self.color_count)];
        // Bij `Hold` met lus begint de lus zodra elk lampje zijn laatste start heeft gehad.
        let held_loop = self.hold && self.looped;
        let loop_from = if held_loop { leds.iter().map(|(_, s, _)| s[s.len() - 1]).max().unwrap_or(0) } else { u64::MAX };
        let mut events = Vec::new();
        let mut wave = Vec::new();
        for (target, on, off) in &leds {
            let mut put = |t: u64, color: u8| events.push(LightEvent { tick: tick(t), note: *target, color, ..Default::default() });
            if self.hold {
                // Actief zolang de pad wordt vastgehouden; het loslaten regelt de speler.
                self.rounds(on, None, loop_from, bpm, &mut put);
            } else {
                // `p Colour` gebruikt van de aanslag alleen aan/uit.
                let messages = self.timed_messages(on, off, 127, bpm);
                let mut starts: Vec<u64> = messages.iter().filter(|m| m.1 != 0).map(|m| m.0).collect();
                starts.sort_unstable();
                starts.dedup();
                let deacts: Vec<u64> = messages.iter().filter(|m| m.1 == 0).map(|m| m.0).collect();
                self.rounds(&starts, Some(&deacts), u64::MAX, bpm, &mut put);
            }
            if held_loop {
                // De lus: dezelfde kleurreeks met de fase van de laatste start, binnen één periode.
                let phase = on[on.len() - 1];
                for (i, &color) in colors.iter().enumerate() {
                    let base = phase + i as u64 * step;
                    let t = loop_from + (base + pass - loop_from % pass) % pass;
                    put(t, color);
                }
                let delay = off.iter().copied().min().unwrap_or(0);
                wave.push(ReleaseLed { note: *target, phase: tick(phase), delay: tick(delay) });
            }
        }
        if events.is_empty() {
            return Vec::new();
        }
        events.sort_by_key(|e| (e.tick, e.color != 0, e.note));
        let looped = held_loop && pass > 0;
        vec![LightClip {
            name: format!("{} {note}", self.title()),
            ticks_per_beat: TPB,
            events,
            repeat_ticks: looped.then_some(tick(pass)),
            loop_from: if looped { tick(loop_from) } else { 0 },
            release_wave: wave,
            ..LightClip::default()
        }]
    }
}

/// Tick als `u32` (begrensd).
fn tick(t: u64) -> u32 {
    t.min(u64::from(u32::MAX)) as u32
}

/// FNV-1a over alle `table…`-sleutels (gesorteerd) en hun waarden.
pub fn tables_hash(blob: &Value) -> u64 {
    let Some(obj) = blob.as_object() else { return 0 };
    let mut keys: Vec<&String> = obj.keys().filter(|k| k.starts_with("table")).collect();
    keys.sort();
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    let mut eat = |bytes: &[u8]| {
        for &b in bytes {
            h ^= b as u64;
            h = h.wrapping_mul(0x0000_0100_0000_01b3);
        }
    };
    for k in keys {
        eat(k.as_bytes());
        eat(b"=");
        eat(serde_json::to_string(&obj[k]).unwrap_or_default().as_bytes());
        eat(b";");
    }
    h
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn blob(toggles: &[u32]) -> Value {
        let mut v = json!({
            "Device": [0], "live.numbox[1]": [13], "umenu[2]": [0], "umenu[3]": [0], "umenu[4]": [0],
        });
        for i in [3, 4, 5, 6, 8, 9, 10, 11, 12, 13, 15, 16, 17] {
            v[format!("pictctrl[{i}]")] = json!([if toggles.contains(&i) { 1 } else { 0 }]);
        }
        v
    }

    /// Start (eerste lichtgebeurtenis) per pad.
    fn starts(c: &LightClip) -> std::collections::BTreeMap<(u8, u8), u32> {
        let mut m = std::collections::BTreeMap::new();
        for e in &c.events {
            let p = note_to_pad(e.note).unwrap();
            m.entry((p.x, p.y)).or_insert(e.tick);
        }
        m
    }

    /// Uitkomst van alle Resonators in een uitgepakte Live Set (`PADPLAY_XML`).
    #[test]
    #[ignore]
    fn print_table_hashes() {
        let Ok(path) = std::env::var("PADPLAY_XML") else { return };
        let bytes = std::fs::read(path).unwrap();
        let doc = crate::project::xml::Doc::parse(&bytes, &crate::project::limits::Limits::default()).unwrap();
        for d in doc.root().descendants("MxDeviceMidiEffect") {
            let name = crate::project::ableton::device_name(d);
            let b = crate::project::kaskobi::blob(d);
            println!("{name}: {:#018x} {:?}", tables_hash(&b), Resonator::read(&name, d));
        }
    }

    /// Een Max-device zoals in een Live Set: Live-parameters en de opgeslagen toestand.
    fn device_xml(params: &[(&str, f64)], blob: &Value) -> String {
        let p: String = params.iter().map(|(n, v)| format!(r#"<MxDFloatParameter><Name Value="{n}"/><Timeable><Manual Value="{v}"/></Timeable></MxDFloatParameter>"#)).collect();
        let hex: String = serde_json::to_string(blob).unwrap().bytes().map(|b| format!("{b:02x}")).collect();
        format!(r#"<MxDeviceMidiEffect><ParameterList>{p}</ParameterList><MxDBlob><Blob>{hex}</Blob></MxDBlob></MxDeviceMidiEffect>"#)
    }

    fn read_device(names: &Names, params: &[(&str, f64)], blob: &Value) -> Result<SyncedGradient, &'static str> {
        let xml = device_xml(params, blob);
        let doc = crate::project::xml::Doc::parse(xml.as_bytes(), &crate::project::limits::Limits::default()).unwrap();
        SyncedGradient::from_device(blob, doc.root(), names)
    }

    /// Instellingen van een v3.0.1-exemplaar zoals in Bilewater (ms-tijden, één richting).
    fn v301_params() -> Vec<(&'static str, f64)> {
        vec![
            ("ColourMode", 1.0),
            ("AutoStep", 0.0),
            ("LPEdges", 0.0),
            ("TriggerMode", 0.0),
            ("NoteOffStyle", 0.0),
            ("NoteOnStyle", 0.0),
            ("InputMode", 0.0),
            ("NoteOnLoop", 0.0),
            ("ColourSteps", 2.0),
            ("Steps", 3.0),
            ("live.text[40]", 0.0),
            ("TimeMode3ms", 31320.877),
            ("live.text[42]", 0.0),
            ("TimeMode2ms", 31320.877),
            ("TimeMode1", 0.0),
            ("TimeMode1ms", 31320.877),
            ("live.numbox[33]", 5.0),
            ("live.numbox[21]", 9.0),
        ]
    }

    fn v301_blob() -> Value {
        json!({"Launchpad Position": [13], "Device": [0], "Left": [1], "Right": [0], "Up": [0], "Down": [0], "UpLeft": [0], "UpRight": [0],
               "DownLeft": [0], "DownRight": [0], "Square": [0], "Circle": [0], "SingleLED": [0], "pictctrl[16]": [0], "Diamond": [0]})
    }

    #[test]
    fn v301_settings_are_read_and_unclear_ones_refused_with_a_reason() {
        let params = v301_params();
        let g = read_device(&V301_NAMES, &params, &v301_blob()).unwrap();
        assert_eq!((g.directions, g.steps, g.color_count, g.length), (1, 3, 2, None));
        // SingleLED en pictctrl[16] hebben geen patchkabels: elke waarde is goed.
        let mut b = v301_blob();
        b["SingleLED"] = json!([1]);
        b["pictctrl[16]"] = json!([1]);
        assert_eq!(read_device(&V301_NAMES, &params, &b), Ok(g));
        // Vierkant, randknoppen, automatische stappen, aanslag als kleur en omzetten.
        b["Square"] = json!([1]);
        let mut p = params.clone();
        for (name, value) in [("LPEdges", 1.0), ("AutoStep", 1.0), ("ColourMode", 0.0), ("TriggerMode", 1.0), ("Steps", 99.0)] {
            p.retain(|(n, _)| *n != name);
            p.push((name, value));
        }
        let all = read_device(&V301_NAMES, &p, &b).unwrap();
        assert!(all.square && all.edges && all.auto_steps && all.pass_through && all.retrigger);
        assert_eq!(all.length, Some(Timing::Micros(100_000)), "TriggerMode heeft de makenote-duur nodig");
        assert_eq!(all.extras(), ["aanslag als kleur", "noot-uit start opnieuw", "vierkant", "stappen tot de rand", "randknoppen"]);
        // Niet eenduidig: een andere Launchpad Position of een ander Device.
        let mut far = v301_blob();
        far["Launchpad Position"] = json!([7]);
        assert!(read_device(&V301_NAMES, &params, &far).unwrap_err().contains("Launchpad Position"));
        let mut piano = v301_blob();
        piano["Device"] = json!([2]);
        assert!(read_device(&V301_NAMES, &params, &piano).unwrap_err().contains("Device"));
    }

    /// v3.0 heeft dezelfde patch met andere parameternamen (xenogenesis, kruis naar binnen).
    #[test]
    fn v30_names_read_the_same_settings() {
        let params = [
            ("live.text[33]", 1.0),
            ("live.text[43]", 0.0),
            ("live.text[41]", 0.0),
            ("live.text[60]", 0.0),
            ("live.text[62]", 1.0),
            ("live.text[61]", 1.0),
            ("live.text[3]", 0.0),
            ("live.text[34]", 0.0),
            ("live.numbox[40]", 4.0),
            ("live.numbox", 8.0),
            ("live.text[40]", 0.0),
            ("live.numbox[42]", 28959.0645),
            ("live.text[42]", 0.0),
            ("live.numbox[47]", 30848.5156),
            ("live.text[39]", 0.0),
            ("live.numbox[44]", 31320.877),
            ("live.numbox[33]", 3.0),
            ("live.numbox[21]", 36.0),
            ("live.numbox[32]", 37.0),
            ("live.numbox[31]", 39.0),
        ];
        let mut b = blob(&[8, 9, 10, 11]);
        let g = read_device(&V30_NAMES, &params, &b).unwrap();
        assert_eq!((g.directions, g.steps, g.inwards, g.off_inwards, g.looped, g.v30), (0b1111, 8, true, true, false, true));
        assert_eq!(&g.colors[..4], [3, 36, 37, 39]);
        assert_eq!(g.shape_label(), "kruis");
        // Zonder de standaardtabellen weigert de versie zelf (zie `Resonator::read`).
        let doc_xml = device_xml(&params, &b);
        let doc = crate::project::xml::Doc::parse(doc_xml.as_bytes(), &crate::project::limits::Limits::default()).unwrap();
        assert_eq!(Resonator::read("Resonator v3.0", doc.root()), Err("afwijkende kleur- of vormtabellen"));
        b["live.numbox[1]"] = json!([12]);
        assert!(read_device(&V30_NAMES, &params, &b).is_err());
        assert_eq!(tables_hash(&blob(&[8, 9])), tables_hash(&blob(&[8, 9, 10, 11])));
    }

    /// (tick in 96 per tel, kleur) van één noot, zoals in de Ableton-opnames.
    fn seq96(c: &LightClip, note: u8) -> Vec<(f64, u8)> {
        c.events.iter().filter(|e| e.note == note).map(|e| (e.tick as f64 * 96.0 / c.ticks_per_beat as f64, e.color)).collect()
    }

    /// Een v3.0-exemplaar uit xenogenesis met de opgeslagen instellingen (ms omgerekend).
    /// `shape`: (richtingen, stappen, naar binnen); `times`: spreiding, kleurstap en makenote in µs.
    fn xeno((directions, steps, inwards): (u8, u8, bool), (spread_us, colour_us, length_us): (u32, u32, u32), looped: bool, palette: &[u8]) -> SyncedGradient {
        let mut colors = [0; 16];
        colors[..palette.len()].copy_from_slice(palette);
        SyncedGradient {
            directions,
            steps,
            inwards,
            off_inwards: inwards,
            looped,
            spread: Timing::Micros(spread_us),
            color_step: Timing::Micros(colour_us),
            length: Some(Timing::Micros(length_us)),
            colors,
            color_count: palette.len() as u8,
            off_lag: Timing::Micros(V30_OFF_LAG_US),
            v30: true,
            ..gradient()
        }
    }

    fn close(a: f64, b: f64, tolerance: f64) -> bool {
        (a - b).abs() <= tolerance
    }

    /// De opgeslagen instellingen van xenogenesis geven met dit model de opnames uit Ableton
    /// (`ableton-main-out.mid`, `ableton-right-corner.mid`, 96 per tel, 145 BPM): dezelfde
    /// kleuren, starttijden op ±1 tick en het laatste uit op ±1 tick (met de gemeten vertraging).
    #[test]
    fn v30_model_matches_the_ableton_recordings() {
        const YELLOW: [u8; 7] = [3, 113, 13, 9, 5, 57, 51];
        // Losse puls rechtsboven (noot 99): NoteOnLoop aan, maar de uit-golf (100 ms) komt vóór
        // het eind van de ronde; om de 8 tick, uit op 60–62.
        let c = &xeno((0, 10, false), (27_500, 34_900, 100_000), true, &YELLOW).make_clips(99, 127, 145.0)[0];
        let s = seq96(c, 99);
        assert_eq!(s.iter().map(|p| p.1).collect::<Vec<_>>(), [&YELLOW[..], &[0]].concat());
        assert!(s.iter().take(7).enumerate().all(|(i, (t, _))| close(*t, i as f64 * 8.1, 1.0)), "{s:?}");
        assert!((60.0..=62.5).contains(&s[7].0), "{s:?}");
        // Kruis met twee stappen vanaf 99: de pad 3,113,13,15 om de 9 tick, uit op 41,5; de buren
        // 98 en 95 een stap (9 tick) later, verder niets.
        let c = &xeno((0b1111, 2, false), (39_500, 39_500, 100_000), false, &[3, 113, 13, 15]).make_clips(99, 127, 145.0)[0];
        let s = seq96(c, 99);
        for ((t, color), (want_t, want_color)) in s.iter().zip([(0.0, 3), (9.0, 113), (18.0, 13), (27.0, 15), (41.5, 0)]) {
            assert!(close(*t, want_t, 1.0) && *color == want_color, "{s:?}");
        }
        let lit = starts(c);
        assert_eq!(lit.len(), 3);
        assert!(close(f64::from(lit[&(7, 8)]) / 2.0, 9.0, 1.0) && close(f64::from(lit[&(8, 7)]) / 2.0, 9.0, 1.0));
        // Kruis naar binnen vanaf 36: 71 en 64 op 0, 36 als laatste op 83; per pad 3,36,37,39 om
        // de 20 tick, uit op 86.
        let c = &xeno((0b1111, 8, true), (51_100, 87_300, 100_000), false, &[3, 36, 37, 39]).make_clips(36, 127, 145.0)[0];
        let lit = starts(c);
        assert_eq!(lit.len(), 15);
        assert_eq!((lit[&(8, 1)], lit[&(1, 8)]), (0, 0));
        assert!(close(f64::from(lit[&(1, 1)]) / 2.0, 83.0, 1.0));
        // 87,3 ms = 20,26 tick; PadPlay rondt de kleurstap af op 1/192 tel (20,5), dus de derde
        // kleur ligt 1,5 tick naast de opname.
        let s = seq96(c, 71);
        for ((t, color), (want_t, want_color)) in s.iter().zip([(0.0, 3), (20.0, 36), (40.0, 37), (60.0, 39), (86.0, 0)]) {
            assert!(close(*t, want_t, 2.0) && *color == want_color, "{s:?}");
        }
        // Lijn vanaf 67 met NoteOnLoop en 485 ms: noot 99 (vier stappen) start op 54 en draait
        // twee rondes, want de uit-golf bereikt hem pas na het eind van de eerste. Gemeten: start
        // 356 − 302 = 54, herstart 450 − 302 = 148, uit 550 − 302 = 248.
        let cyan = [3, 36, 37, 41, 81, 57, 7];
        let c = &xeno((0b11, 10, false), (58_300, 58_300, 485_200), true, &cyan).make_clips(67, 127, 145.0)[0];
        let s = seq96(c, 99);
        assert_eq!(s.iter().map(|p| p.1).collect::<Vec<_>>(), [&cyan[..], &cyan[..], &[0]].concat());
        assert!(close(s[0].0, 54.0, 1.0) && close(s[7].0, 148.0, 1.0) && close(s[14].0, 248.0, 1.0), "{s:?}");
    }

    fn gradient() -> SyncedGradient {
        let mut colors = [0; 16];
        colors[..2].copy_from_slice(&[5, 9]);
        SyncedGradient {
            directions: 0,
            diamond: false,
            circle: false,
            square: false,
            inwards: false,
            off_inwards: false,
            steps: 3,
            auto_steps: false,
            edges: false,
            pass_through: false,
            retrigger: false,
            hold: false,
            looped: false,
            spread: Timing::Ticks(10),
            color_step: Timing::Ticks(4),
            length: None,
            colors,
            color_count: 2,
            off_lag: Timing::Micros(0),
            v30: false,
        }
    }

    /// Per lampje (tick, kleur).
    fn seq(c: &LightClip, note: u8) -> Vec<(u32, u8)> {
        c.events.iter().filter(|e| e.note == note).map(|e| (e.tick, e.color)).collect()
    }

    #[test]
    fn saved_ms_knob_is_linear_and_converts_at_the_project_tempo() {
        // Standaardwaarde van de patch: 100 ms, opgeslagen als 31320,877.
        assert!((exponential_ms(31320.877).unwrap() - 100.0).abs() < 0.1);
        assert_eq!(exponential_ms(10.0), Some(10.0));
        assert_eq!(exponential_ms(60000.0), Some(60000.0));
        assert_eq!(exponential_ms(5.0), None);
        // 100 ms bij 120 BPM = 0,2 tel = 38,4 tick.
        assert!((Timing::Micros(100_000).ticks(120.0) - 38.4).abs() < 1e-9);
        assert_eq!(Timing::Ticks(12).ticks(90.0), 12.0);
    }

    fn n(x: u8, y: u8) -> u8 {
        pad_to_note(Pad::new(x, y)).unwrap()
    }

    #[test]
    fn inwards_runs_from_the_last_step_to_the_pad() {
        // Start op (4,4); ruit met 3 stappen.
        let out = SyncedGradient { diamond: true, ..gradient() }.make_clips(n(4, 4), 127, 120.0);
        assert_eq!(out.len(), 1);
        assert_eq!(seq(&out[0], n(4, 4)), vec![(0, 5), (4, 9), (8, 0)]);
        assert_eq!(seq(&out[0], n(3, 4))[0], (10, 5));
        let inw = SyncedGradient { diamond: true, inwards: true, ..gradient() }.make_clips(n(4, 4), 127, 120.0);
        assert_eq!(seq(&inw[0], n(4, 4)), vec![(20, 5), (24, 9), (28, 0)], "de pad zelf als laatste");
        assert_eq!(seq(&inw[0], n(3, 4))[0], (10, 5));
        // Twee stappen ver (recht en diagonaal in de ruit): als eerste.
        assert_eq!(seq(&inw[0], n(2, 4))[0], (0, 5));
        assert_eq!(seq(&inw[0], n(5, 5))[0], (0, 5));
        assert!(seq(&inw[0], n(1, 4)).is_empty());
        // Naar binnen zonder vorm: `p Single` geeft de pad alleen naar buiten; er gebeurt niets.
        assert!(SyncedGradient { inwards: true, ..gradient() }.make_clips(n(4, 4), 127, 120.0).is_empty());
        assert_eq!(SyncedGradient { ..gradient() }.make_clips(n(4, 4), 127, 120.0)[0].events.len(), 3, "naar buiten: de puls");
    }

    #[test]
    fn circle_rings_overlap_and_restart_the_colours() {
        // Diagonale buur (r² = 2) zit in ring 1 én ring 2: twee starts, de tweede begint opnieuw.
        let g = SyncedGradient { circle: true, color_step: Timing::Ticks(8), ..gradient() };
        assert_eq!(g.distances(1, 1, 3, false), vec![1, 2]);
        assert_eq!(g.distances(1, 0, 3, false), vec![1]);
        assert_eq!(g.distances(2, 0, 3, false), vec![2]);
        let c = &g.make_clips(n(4, 4), 127, 120.0)[0];
        assert_eq!(seq(c, n(5, 5)), vec![(10, 5), (18, 9), (20, 5), (28, 9), (36, 0)]);
    }

    #[test]
    fn square_rings_are_chebyshev_distances() {
        // `p Square`: ring k = |dx| = k of |dy| = k, de andere ≤ k. Diagonaal dus op afstand 1.
        let g = SyncedGradient { square: true, ..gradient() };
        assert_eq!(g.distances(1, 1, 3, false), vec![1]);
        assert_eq!(g.distances(2, -1, 3, false), vec![2]);
        assert!(g.distances(3, 0, 3, false).is_empty());
        let c = &g.make_clips(n(4, 4), 127, 120.0)[0];
        let lit = starts(c);
        assert_eq!(lit.len(), 25, "vierkant van 5×5");
        assert_eq!((lit[&(5, 5)], lit[&(6, 2)], lit[&(4, 4)]), (10, 20, 0));
        // Samen met de ruit: twee generatoren met dezelfde stap, één start.
        let both = SyncedGradient { square: true, diamond: true, ..gradient() };
        assert_eq!(both.distances(1, 0, 3, false), vec![1, 1]);
        assert_eq!(seq(&both.make_clips(n(4, 4), 127, 120.0)[0], n(5, 4)), vec![(10, 5), (14, 9), (18, 0)]);
    }

    #[test]
    fn auto_steps_reach_the_edge_on_the_open_axes() {
        // `p GetDistanceFromEdge`: links x+1, rechts 10−x, omhoog 10−y, omlaag y+1.
        let right = SyncedGradient { directions: 0b10, auto_steps: true, steps: 0, ..gradient() };
        assert_eq!(right.steps_at(Pad::new(4, 4)), 6);
        let left = SyncedGradient { directions: 0b01, ..right };
        assert_eq!(left.steps_at(Pad::new(4, 4)), 5);
        // Een gesloten as telt niet mee (omlaag zou 5 geven, omhoog 6).
        let down = SyncedGradient { directions: 0b1000, ..right };
        assert_eq!(down.steps_at(Pad::new(2, 4)), 5);
        // Ruit opent alle assen.
        assert_eq!(SyncedGradient { directions: 0, diamond: true, ..right }.steps_at(Pad::new(2, 3)), 8);
        // Zonder vorm: alleen de pad zelf (0 stappen, `p Single` geeft de pad toch).
        let none = SyncedGradient { directions: 0, ..right };
        assert_eq!(none.steps_at(Pad::new(4, 4)), 0);
        assert_eq!(starts(&none.make_clips(n(4, 4), 127, 120.0)[0]).len(), 1);
        // Rechts vanaf (4,4): 4 … 8 op het veld (stap 0–4); stap 5 is de rechterrand, zonder
        // `LPEdges` weg (`split 36 99`).
        let lit = starts(&right.make_clips(n(4, 4), 127, 120.0)[0]);
        assert_eq!(lit.keys().copied().collect::<Vec<_>>(), vec![(4, 4), (5, 4), (6, 4), (7, 4), (8, 4)]);
        let edges = starts(&SyncedGradient { edges: true, ..right }.make_clips(n(4, 4), 127, 120.0)[0]);
        assert_eq!(edges.get(&(9, 4)), Some(&50), "met LPEdges ook de rechterrandknop");
    }

    #[test]
    fn an_iris_colors_the_wave_of_a_v3_in_colour_mode() {
        // `ColourMode` 1, Time, geen lus: de kleurstappen gaan als noten naar de Iris erna.
        let g = SyncedGradient { directions: 0b10, ..gradient() };
        let r = Resonator::V30(g);
        assert!(!r.sends_notes(), "geen doorgeefstand");
        assert!(r.feeds_iris(), "maar wel noten voor een Iris");
        let iris = PaletteSequence { colors: vec![21, 45], interval: super::super::model::Delay::Ms(1000.0), repeat_while_held: false };
        let clip = r.note_clip(n(4, 4), 127, 120.0, Some(&iris)).expect("Iris kleurt de golf");
        let colors: std::collections::BTreeSet<u8> = clip.events.iter().map(|e| e.color).filter(|&c| c != 0).collect();
        assert!(colors.contains(&21), "kleur van de Iris: {colors:?}");
        assert!(!colors.contains(&5) && !colors.contains(&9), "niet de eigen kleuren van de Resonator: {colors:?}");
        // Dezelfde lampjes als de golf zelf.
        let wave: std::collections::BTreeSet<u8> = r.make_clips(n(4, 4), 127, 120.0)[0].events.iter().map(|e| e.note).collect();
        let lit: std::collections::BTreeSet<u8> = clip.events.iter().map(|e| e.note).collect();
        assert_eq!(wave, lit);
        // Met lus of Hold: geen noten voor een Iris.
        assert!(!Resonator::V30(SyncedGradient { looped: true, ..g }).feeds_iris());
        assert!(!Resonator::V30(SyncedGradient { hold: true, ..g }).feeds_iris());
    }

    #[test]
    fn edges_start_and_light_the_border_buttons() {
        let pad = n(4, 4);
        let g = SyncedGradient { directions: 0b1111, steps: 10, ..gradient() };
        // Zonder LPEdges komt een randknop niet bij de golf (`split 36 99`) …
        assert!(starts(&g.make_clips(pad, 127, 120.0)[0]).keys().all(|&(x, y)| (1..=8).contains(&x) && (1..=8).contains(&y)));
        // … met LPEdges wel, en een randknop kan zelf starten.
        let e = SyncedGradient { edges: true, ..g };
        let lit = starts(&e.make_clips(pad, 127, 120.0)[0]);
        for edge in [(0, 4), (9, 4), (4, 0), (4, 9)] {
            assert!(lit.contains_key(&edge), "{edge:?}");
        }
        let from_top = starts(&e.make_clips(n(3, 9), 127, 120.0)[0]);
        assert_eq!((from_top[&(3, 9)], from_top[&(3, 8)]), (0, 10));
        // Een noot zonder plek op de Launchpad doet niets.
        assert!(e.make_clips(12, 127, 120.0).is_empty());
    }

    #[test]
    fn colour_mode_zero_passes_the_velocity_as_colour() {
        // `ColourMode` 0, Time 20 tick: per lampje aan met de aanslag, uit na de makenote-duur
        // plus de vertraging van de uit-golf (zelfde richting: zelfde vertraging).
        let g = SyncedGradient { directions: 0b10, pass_through: true, color_count: 0, length: Some(Timing::Ticks(20)), ..gradient() };
        assert!(g.sends_notes());
        let c = &g.make_clips(n(4, 4), 45, 120.0)[0];
        let at = |t: u32| (u64::from(t) * 960 / u64::from(TPB)) as u32;
        assert_eq!(c.ticks_per_beat, 960);
        assert_eq!(seq(c, n(4, 4)), vec![(0, 45), (at(20), 0)]);
        assert_eq!(seq(c, n(5, 4)), vec![(at(10), 45), (at(30), 0)]);
        // TriggerMode: het uit van de golf wordt aan met 127, de makenote-duur later uit.
        let r = SyncedGradient { retrigger: true, ..g };
        assert_eq!(seq(&r.make_clips(n(4, 4), 45, 120.0)[0], n(4, 4)), vec![(0, 45), (at(20), 127), (at(40), 0)]);
        // Hold: aan bij de druk, uit met de uit-golf na het loslaten (een eigen clip).
        let held = SyncedGradient { hold: true, ..g };
        assert!(!held.sends_notes());
        assert_eq!(seq(&held.make_clips(n(4, 4), 45, 120.0)[0], n(5, 4)), vec![(at(10), 45)]);
        let release = held.release_clips(n(4, 4), 120.0);
        assert_eq!(release.len(), 1);
        assert!(release[0].takes_over);
        assert_eq!(seq(&release[0], n(5, 4)), vec![(at(10), 0)]);
    }

    #[test]
    fn trigger_mode_restarts_the_colours_when_the_off_wave_arrives() {
        let pad = n(4, 4);
        // Time 20 tick, kleurstand: ronde 0–8 (uit op 8); op 20 + 0 opnieuw met 127; uit op 40
        // komt na het eind van die ronde (28) en doet dus niets meer.
        let g = SyncedGradient { retrigger: true, length: Some(Timing::Ticks(20)), ..gradient() };
        assert_eq!(seq(&g.make_clips(pad, 127, 120.0)[0], pad), vec![(0, 5), (4, 9), (8, 0), (20, 5), (24, 9), (28, 0)]);
        // Met lus: de tweede start blijft herhalen tot het uit op 2·20 = 40.
        let looped = SyncedGradient { looped: true, ..g };
        assert_eq!(seq(&looped.make_clips(pad, 127, 120.0)[0], pad).last(), Some(&(44, 0)));
        // Hold: het loslaten geeft een nieuwe ronde met de uit-golf (eigen clip die de lampjes
        // overneemt).
        let held = SyncedGradient { hold: true, ..g };
        assert!(held.release_clips(pad, 120.0)[0].takes_over);
        assert_eq!(seq(&held.release_clips(pad, 120.0)[0], pad), vec![(0, 5), (4, 9), (8, 0)]);
        // Zonder TriggerMode en in de kleurstand doet het loslaten niets aan de lampjes.
        assert!(SyncedGradient { retrigger: false, ..held }.release_clips(pad, 120.0).is_empty());
    }

    #[test]
    fn note_on_loop_repeats_every_led_until_the_off_wave() {
        let pad = n(4, 4);
        let hold = |g: SyncedGradient| SyncedGradient { hold: true, looped: true, ..g };
        let timed = |g: SyncedGradient, d: u32| SyncedGradient { looped: true, length: Some(Timing::Ticks(d)), ..g };
        // Hold: één clip; de golf bouwt zich op tot tick 20 (laatste start), daarna herhaalt elk
        // lampje met zijn eigen fase.
        let held = hold(SyncedGradient { diamond: true, ..gradient() }).make_clips(pad, 127, 120.0);
        assert_eq!(held.len(), 1);
        let c = &held[0];
        assert_eq!((c.repeat_ticks, c.loop_from), (Some(8), 20));
        assert_eq!(seq(c, pad), vec![(0, 5), (4, 9), (8, 5), (12, 9), (16, 5), (20, 9), (24, 5)]);
        assert_eq!(seq(c, n(3, 4)), vec![(10, 5), (14, 9), (18, 5), (22, 9), (26, 5)], "ook de rest van de golf herhaalt");
        assert!(c.events.iter().all(|e| e.color != 0), "geen uit zolang de pad wordt vastgehouden");
        let led = |note| c.release_wave.iter().find(|l| l.note == note).copied().unwrap();
        assert_eq!(led(pad), ReleaseLed { note: pad, phase: 0, delay: 0 });
        assert_eq!(led(n(3, 4)), ReleaseLed { note: n(3, 4), phase: 10, delay: 10 });
        // Uit-golf naar binnen: de verste stap eerst.
        let inward_off = hold(SyncedGradient { diamond: true, off_inwards: true, ..gradient() }).make_clips(pad, 127, 120.0);
        assert_eq!(inward_off[0].release_wave.iter().find(|l| l.note == pad).unwrap().delay, 20);
        // Time (20 tick): de pad is actief tot de uit-golf op 20 → rondes op 0, 8 en 16.
        let t = timed(gradient(), 20).make_clips(pad, 127, 120.0);
        assert_eq!(t.len(), 1);
        assert_eq!(seq(&t[0], pad), vec![(0, 5), (4, 9), (8, 5), (12, 9), (16, 5), (20, 9), (24, 0)]);
        assert_eq!(t[0].repeat_ticks, None);
        // Met ruit: de uit-golf bereikt (3,4) pas op 30, dus ook dat lampje herhaalt (start 10).
        let t = timed(SyncedGradient { diamond: true, ..gradient() }, 20).make_clips(pad, 127, 120.0);
        assert_eq!(seq(&t[0], n(3, 4)), vec![(10, 5), (14, 9), (18, 5), (22, 9), (26, 5), (30, 9), (34, 0)]);
        // Uit-golf naar binnen bereikt de pad pas op 20 + 20: twee rondes meer.
        let late = timed(SyncedGradient { diamond: true, off_inwards: true, ..gradient() }, 20).make_clips(pad, 127, 120.0);
        assert_eq!(seq(&late[0], pad).last(), Some(&(40, 0)));
        // Zonder vorm bereikt een uit-golf naar binnen de pad nooit (`p Single` alleen naar
        // buiten): de lus loopt door tot de grens van PadPlay (256 rondes).
        let endless = timed(SyncedGradient { off_inwards: true, ..gradient() }, 20).make_clips(pad, 127, 120.0);
        assert_eq!(seq(&endless[0], pad).last(), Some(&(256 * 8, 0)));
        // Korter dan één ronde: eenmalig.
        let short = timed(gradient(), 5).make_clips(pad, 127, 120.0);
        assert_eq!(seq(&short[0], pad), vec![(0, 5), (4, 9), (8, 0)]);
        // Zonder lus: een ronde die voor de volgende start eindigt, gaat eerst uit.
        let g = SyncedGradient { circle: true, steps: 4, spread: Timing::Ticks(20), ..gradient() };
        assert_eq!(g.distances(1, 1, 4, false), vec![1, 2]);
        assert_eq!(seq(&g.make_clips(pad, 127, 120.0)[0], n(5, 5)), vec![(20, 5), (24, 9), (28, 0), (40, 5), (44, 9), (48, 0)]);
        // v3.0: het laatste uit komt de gemeten vertraging later, een herstart niet.
        let lag = SyncedGradient { off_lag: Timing::Ticks(3), ..timed(gradient(), 20) };
        assert_eq!(seq(&lag.make_clips(pad, 127, 120.0)[0], pad), vec![(0, 5), (4, 9), (8, 5), (12, 9), (16, 5), (20, 9), (27, 0)]);
    }

    fn ripple(lines: &[usize]) -> Ripple {
        Ripple { lines: lines.iter().fold(0, |m, &i| m | 1 << i), square: false, diamond: false, edges: false, delay_us: 50_000, length_us: 100_000 }
    }

    /// Stap per pad (x, y) van de golf vanaf (x, y).
    fn wave(r: Ripple, x: u8, y: u8) -> std::collections::BTreeMap<(u8, u8), Vec<u32>> {
        let mut m: std::collections::BTreeMap<(u8, u8), Vec<u32>> = Default::default();
        for (k, note) in r.notes(n(x, y)) {
            let p = note_to_pad(note).unwrap();
            m.entry((p.x, p.y)).or_default().push(k);
        }
        m
    }

    #[test]
    fn ripple_tables_match_the_patch() {
        // Uit de opgeslagen `table`/`table[2]` van Resonator v1.0.
        assert_eq!(ripple_code(28), 91);
        assert_eq!(ripple_code(36), 11);
        assert_eq!(ripple_code(68), 15);
        assert_eq!(ripple_code(100), 89);
        assert_eq!(ripple_code(108), 80);
        assert_eq!(ripple_code(116), 1);
        assert_eq!(ripple_code(26), 0);
        assert_eq!(ripple_code(12), 0);
        assert_eq!(ripple_note(19), Some(107));
        assert_eq!(ripple_note(98), Some(35));
        assert_eq!(ripple_note(10), Some(115));
        for corner in [0, 9, 90, 99] {
            assert_eq!(ripple_note(corner), None);
        }
    }

    #[test]
    fn ripple_line_runs_to_the_edge() {
        // Omhoog (pictctrl[11]) vanaf (4,4): de pad op stap 0, dan één rij per vertraging tot rij 8.
        let up = ripple(&[3]);
        let w = wave(up, 4, 4);
        assert_eq!(w.len(), 5);
        assert_eq!(w[&(4, 4)], vec![0]);
        assert_eq!(w[&(4, 8)], vec![4]);
        // Met randknoppen tot de bovenste rij (noot 28–35).
        let w = wave(Ripple { edges: true, ..up }, 4, 4);
        assert_eq!(w[&(4, 9)], vec![5]);
        // Naar rechts met randknoppen: de rechterkolom (noot 100–107).
        let w = wave(Ripple { edges: true, ..ripple(&[1]) }, 8, 1);
        assert_eq!(w[&(9, 1)], vec![1]);
        // Linksonder (pictctrl[6]) vanaf de hoek: alleen de pad zelf.
        assert_eq!(wave(ripple(&[7]), 1, 1).len(), 1);
    }

    #[test]
    fn ripple_square_and_diamond_reach_every_pad_by_distance() {
        let square = wave(Ripple { square: true, ..ripple(&[]) }, 3, 5);
        assert_eq!(square.len(), 64);
        for (&(x, y), ks) in &square {
            assert_eq!(ks, &vec![u32::from(x.abs_diff(3).max(y.abs_diff(5)))], "({x},{y})");
        }
        let diamond = wave(Ripple { diamond: true, ..ripple(&[]) }, 3, 5);
        assert_eq!(diamond.len(), 64);
        for (&(x, y), ks) in &diamond {
            assert_eq!(ks, &vec![u32::from(x.abs_diff(3) + y.abs_diff(5))], "({x},{y})");
        }
    }

    #[test]
    fn ripple_clip_without_iris_is_velocity_127_for_the_note_length() {
        // 60 BPM: 1 ms = 0,96 tick bij 960 per tel. Omhoog vanaf (4,7): (4,7) op 0, (4,8) op 50 ms.
        let c = ripple(&[3]).clip(n(4, 7), 60.0, None).unwrap();
        assert_eq!(seq(&c, n(4, 7)), vec![(0, 127), (96, 0)]);
        assert_eq!(seq(&c, n(4, 8)), vec![(48, 127), (144, 0)]);
        // Langer dan de vertraging: het eerste einde zet de pad uit, ook als hij opnieuw startte.
        let long = Ripple { length_us: 200_000, delay_us: 100_000, ..ripple(&[0, 1]) };
        let c = long.clip(n(2, 1), 60.0, None).unwrap();
        // (1,1) via links op stap 1; (2,1) alleen op stap 0 (beide ketens geven hem op stap 0).
        assert_eq!(seq(&c, n(2, 1)), vec![(0, 127), (192, 0)]);
        assert_eq!(seq(&c, n(1, 1)), vec![(96, 127), (288, 0)]);
    }

    #[test]
    fn ripple_with_iris_plays_its_sequence_per_note() {
        use super::super::model::Delay;
        let r = ripple(&[3]);
        let once = PaletteSequence { colors: vec![5, 9, 13], interval: Delay::Ms(20.0), repeat_while_held: false };
        let c = r.clip(n(4, 7), 60.0, Some(&once)).unwrap();
        // 20 ms = 19,2 tick: 5, 9, 13, uit.
        assert_eq!(seq(&c, n(4, 7)), vec![(0, 5), (19, 9), (38, 13), (58, 0)]);
        let held = PaletteSequence { colors: vec![5, 9], interval: Delay::Ms(30.0), repeat_while_held: true };
        let c = r.clip(n(4, 7), 60.0, Some(&held)).unwrap();
        // Herhaalt tot het einde van de noot (100 ms = 96 tick).
        assert_eq!(seq(&c, n(4, 7)), vec![(0, 5), (29, 9), (58, 5), (86, 9), (96, 0)]);
    }

    fn sweep(directions: u8, steps: u8) -> Sweep {
        let mut colors = [0; 12];
        colors[..3].copy_from_slice(&[3, 4, 5]);
        Sweep { directions, steps, full: false, step_us: 50_000, color_us: 100_000, colors, color_count: 3 }
    }

    fn sweep_wave(s: Sweep, x: u8, y: u8) -> std::collections::BTreeMap<(u8, u8), Vec<u32>> {
        let mut m: std::collections::BTreeMap<(u8, u8), Vec<u32>> = Default::default();
        for (k, note) in s.notes(n(x, y)) {
            let p = note_to_pad(note).unwrap();
            m.entry((p.x, p.y)).or_default().push(k);
        }
        m
    }

    #[test]
    fn sweep_tables_match_the_patch() {
        // `table` en `table[3]` uit Resonator v2.0 (Among Us Theme).
        assert_eq!(sweep_code(18), 1);
        assert_eq!(sweep_code(26), 90);
        assert_eq!(sweep_code(27), 99);
        assert_eq!(sweep_code(116), 1);
        assert_eq!(sweep_code(36), 11);
        assert_eq!(sweep_note(90), 26);
        assert_eq!(sweep_note(99), 27);
        assert_eq!(sweep_note(19), 107);
        assert_eq!(sweep_note(0), 0);
        assert_eq!(sweep_note(9), 0);
    }

    #[test]
    fn sweep_lines_take_the_saved_number_of_steps() {
        // Alle vier richtingen, 10 stappen, vanaf (4,4) op 8×8: tot de rand van het veld.
        let w = sweep_wave(sweep(0b1111, 10), 4, 4);
        assert_eq!(w.len(), 1 + 3 + 4 + 3 + 4);
        assert_eq!(w[&(4, 4)], vec![0]);
        assert_eq!(w[&(1, 4)], vec![3]);
        assert_eq!(w[&(8, 4)], vec![4]);
        assert_eq!(w[&(4, 1)], vec![3]);
        assert_eq!(w[&(4, 8)], vec![4]);
        // Drie stappen naar rechts: de pad en twee buren.
        let w = sweep_wave(sweep(0b0010, 3), 4, 4);
        assert_eq!(w.keys().copied().collect::<Vec<_>>(), vec![(4, 4), (5, 4), (6, 4)]);
        // Eén stap: alleen de pad.
        assert_eq!(sweep_wave(sweep(0b1000, 1), 4, 4).len(), 1);
        // 10×10: omhoog tot in de bovenste rij (noot 28–35), links tot de linkerkolom.
        let full = Sweep { full: true, ..sweep(0b1001, 10) };
        let w = sweep_wave(full, 4, 8);
        assert_eq!(w[&(4, 9)], vec![1]);
        assert_eq!(w[&(0, 8)], vec![4]);
        // 8×8: een noot buiten het veld start niets.
        assert!(sweep(0b1111, 10).notes(28).is_empty());
    }

    #[test]
    fn sweep_runs_the_gradient_on_every_note() {
        // 60 BPM: 0,96 tick per ms. Kleuren 3, 4, 5 om de 100 ms, dan uit.
        let c = sweep(0b1000, 2).clip(n(4, 7), 60.0, None).unwrap();
        assert_eq!(seq(&c, n(4, 7)), vec![(0, 3), (96, 4), (192, 5), (288, 0)]);
        // De buur boven een stap (50 ms) later.
        assert_eq!(seq(&c, n(4, 8)), vec![(48, 3), (144, 4), (240, 5), (336, 0)]);
    }

    #[test]
    fn every_pad_ends_dark_and_events_are_ordered() {
        let base = gradient();
        let shapes = [
            base,
            SyncedGradient { directions: 0b11, steps: 10, ..base },
            SyncedGradient { directions: 0b1111, steps: 10, inwards: true, ..base },
            SyncedGradient { square: true, circle: true, auto_steps: true, edges: true, ..base },
            SyncedGradient { diamond: true, retrigger: true, looped: true, length: Some(Timing::Ticks(30)), ..base },
        ];
        for g in shapes {
            for note in [28, 36, 50, 60, 67, 68, 83, 94, 99, 100, 116] {
                let Some(c) = g.make_clips(note, 127, 120.0).pop() else { continue };
                let mut last = std::collections::BTreeMap::new();
                for e in &c.events {
                    assert!(e.color <= 127);
                    last.insert(e.note, e.color);
                }
                assert!(last.values().all(|&v| v == 0), "{g:?} {note}");
                assert!(c.events.windows(2).all(|w| w[0].tick <= w[1].tick));
            }
        }
        // Zonder LPEdges start een randknop wel (`p notetoXY` kent hem), maar licht alleen het veld:
        // een puls op de randknop zelf blijft dus donker.
        assert!(base.make_clips(100, 127, 120.0).is_empty());
    }
}
