//! Resonator (Kaskobi): gegenereerde lichtpatronen rond de ingedrukte pad.
//!
//! PadPlay voert de Max-patch niet uit. De vorm komt uit de opgeslagen instellingen (welke
//! richtingsknoppen aan staan); kleuren en tijden zijn gemeten in de MIDI-uitvoer van Ableton
//! (opnames `ableton-main-out.mid` en `ableton-right-corner.mid`, 96 ticks per tel, 145 BPM) en
//! in een schermopname. De regel die daaruit volgt:
//!
//! - **De kleurfamilie hangt af van de pad die het effect start**, niet van het exemplaar (alle
//!   exemplaren hebben dezelfde instellingen): een start in de linkerhelft (kolom 1–4) geeft cyaan,
//!   in de rechterhelft (kolom 5–8) geel. Alle pads van één effect krijgen de familie van de start,
//!   ook als ze in de andere helft liggen (lijn vanaf noot 67 tot in de rechterhelft: cyaan).
//! - **De vorm bepaalt de reeks**: lijn en losse puls lopen door een lange reeks van zeven kleuren,
//!   het kruis door een korte reeks van vier (licht → vol → donker van dezelfde tint).
//! - Vormen:
//!   - geen richting: alleen de pad zelf;
//!   - richtingen 8 en 9: lijn vanaf de pad naar links en rechts, één stap per kleurstap;
//!   - richtingen 8, 9, 10 en 11: kruis. Gemeten links: de armen lopen vanaf afstand 7 naar de pad
//!     toe, de pad als laatste. Gemeten rechts: de pad zelf, één kleurstap later de vier buren.
//!
//! Voor v3.0 blijven andere richtingscombinaties en afwijkende tabellen open. Het aparte
//! v3.0.1-profiel gebruikt de opgeslagen kleuren, richtingen en gesynchroniseerde snelheden.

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

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Shape {
    /// Geen richting: alleen de pad zelf.
    Single,
    /// Lijn vanaf de pad naar links en rechts.
    Lines,
    /// Eén horizontale pijl. Links = aflopende kolomnummers.
    Horizontal { left: bool },
    /// Kruis (rij en kolom van de pad).
    Cross,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Resonator {
    V30(Shape),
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

/// v3.0.1-patronen op één Launchpad: richtingen, ruit en cirkel, naar buiten of naar binnen,
/// met het opgeslagen palet en de opgeslagen tijden.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct SyncedGradient {
    directions: u8,
    diamond: bool,
    circle: bool,
    /// `NoteOnStyle` "Inwards": de verste stap eerst, de pad zelf als laatste.
    inwards: bool,
    /// `NoteOffStyle`: richting van de uit-golf na een noot-uit (zelfde vormen en spreiding).
    off_inwards: bool,
    steps: u8,
    spread: Timing,
    color_step: Timing,
    colors: [u8; 16],
    color_count: u8,
    repeat: Repeat,
}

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

/// `NoteOnLoop`: de kleurreeks van een lampje begint opnieuw zolang zijn eigen pad actief is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Repeat {
    Once,
    /// `InputMode` "Hold": actief zolang de pad wordt vastgehouden.
    WhileHeld,
    /// `InputMode` "Time": actief gedurende de makenote-tijd.
    For(Timing),
}

/// Opgeslagen waarde van een `live.numbox` met bereik 10–60000 ms en exponent 10. Live bewaart
/// de lineaire stand van de knop; de standaardwaarde 100 ms staat er als 31320,877.
fn exponential_ms(saved: f64) -> Option<f64> {
    (10.0..=60000.0).contains(&saved).then(|| 10.0 + 59990.0 * ((saved - 10.0) / 59990.0).powi(10))
}

const DIRECTIONS: [(&str, i16, i16); 8] = [("Left", -1, 0), ("Right", 1, 0), ("Up", 0, 1), ("Down", 0, -1), ("UpLeft", -1, 1), ("UpRight", 1, 1), ("DownLeft", -1, -1), ("DownRight", 1, -1)];

impl Resonator {
    pub fn from_device(name: &str, device: Node<'_>) -> Option<Self> {
        let b = kaskobi::blob(device);
        if name.eq_ignore_ascii_case("Resonator v3.0.1") {
            return SyncedGradient::from_device(&b, device).map(Self::V301);
        }
        let plain = name.replace('+', " ");
        if plain.eq_ignore_ascii_case("Resonator v1.0") {
            return Ripple::from_device(&b, device).map(Self::V1);
        }
        if plain.eq_ignore_ascii_case("Resonator v2.0") {
            return Sweep::from_device(&b, device).map(Self::V2);
        }
        shape(name, &b).ok().map(Self::V30)
    }

    /// Lichtclips voor één pad bij het projecttempo.
    pub fn make_clips(self, note: u8, bpm: f64) -> Vec<LightClip> {
        match self {
            Self::V30(shape) => clip(shape, note).into_iter().collect(),
            Self::V301(config) => config.make_clips(note, bpm),
            Self::V1(_) | Self::V2(_) => self.note_clip(note, bpm, None).into_iter().collect(),
        }
    }

    /// v1.0 en v2.0 sturen noten uit: een Iris erna kleurt ze. `None` voor de andere versies.
    pub(super) fn note_clip(self, note: u8, bpm: f64, iris: Option<&PaletteSequence>) -> Option<LightClip> {
        match self {
            Self::V1(ripple) => ripple.clip(note, bpm, iris),
            Self::V2(sweep) => sweep.clip(note, bpm, iris),
            _ => None,
        }
    }

    /// Stuurt deze Resonator noten uit (die een Iris of Velocity erna nog kan omvormen)?
    pub fn sends_notes(self) -> bool {
        matches!(self, Self::V1(_) | Self::V2(_))
    }
}

impl SyncedGradient {
    fn from_device(blob: &Value, device: Node<'_>) -> Option<Self> {
        let param = |name: &str| kaskobi::param(device, name);
        let saved = |name| kaskobi::blob_num(blob, name);
        if saved("Launchpad Position") != Some(13.0) || saved("Device") != Some(0.0) || param("ColourMode") != Some(1.0) {
            return None;
        }
        if ["AutoStep", "LPEdges", "TriggerMode"].iter().any(|name| param(name) != Some(0.0)) || ["Square", "SingleLED", "pictctrl[16]"].iter().any(|name| saved(name) != Some(0.0)) {
            return None;
        }
        let switch = |n: Option<f64>| match n? {
            0.0 => Some(false),
            1.0 => Some(true),
            _ => None,
        };
        // Een noot-uit (aanslag 0) loopt als eigen golf door dezelfde generatoren, in de richting
        // van `NoteOffStyle`. In `p Colour` valt die golf weg; hij zet alleen per lampje
        // `ActiveButtons` op 0, en dat telt alleen voor de lus (`NoteOnLoop`).
        let off_inwards = switch(param("NoteOffStyle"))?;
        let inwards = switch(param("NoteOnStyle"))?;
        let hold = switch(param("InputMode"))?;
        let looped = switch(param("NoteOnLoop"))?;
        let circle = switch(saved("Circle"))?;
        let mut directions = 0;
        for (i, (name, _, _)) in DIRECTIONS.iter().enumerate() {
            match saved(name)? {
                0.0 => {}
                1.0 => directions |= 1 << i,
                _ => return None,
            }
        }
        let diamond = switch(saved("Diamond"))?;
        let integer = |n: f64, max: u8| (n.fract() == 0.0 && (0.0..=f64::from(max)).contains(&n)).then_some(n as u8);
        // De genummerde kleurvakken in de patch lopen van nu1 tot nu16. De tabel in de
        // BlobSlot kan achterlopen op de actuele automatable parameters in de Live Set.
        let color_fields = [33, 21, 32, 31, 30, 20, 29, 28, 27, 19, 18, 17, 37, 36, 35, 34];
        let color_count = integer(param("ColourSteps")?, 16)?;
        let steps = integer(param("Steps")?, 64)?;
        if color_count == 0 || steps == 0 {
            return None;
        }
        let mut colors = [0; 16];
        for (color, field) in colors.iter_mut().zip(color_fields).take(usize::from(color_count)) {
            *color = integer(kaskobi::param(device, &format!("live.numbox[{field}]"))?, 127)?;
        }
        // Drie timingblokken in de patch (bpatcher obj-41, obj-42, obj-109): de schakelaar kiest
        // met 0 ("Time") het ms-vak en met 1 de notenwaarde `(60000/tempo)/(deling/4)`.
        let timing = |toggle: &str, ms: &str, sync: &str| match switch(param(toggle))? {
            false => Some(Timing::Micros((exponential_ms(param(ms)?)? * 1000.0).round() as u32)),
            true => {
                let divisions = [128, 64, 48, 32, 24, 16, 12, 8, 4, 2, 1];
                let index = usize::from(integer(param(sync)?, 10)?);
                Some(Timing::Ticks(4 * u32::from(TPB) / divisions[index]))
            }
        };
        let spread = timing("live.text[40]", "TimeMode3ms", "TimeMode3sync")?;
        let color_step = timing("live.text[42]", "TimeMode2ms", "TimeMode2sync")?;
        let repeat = match (looped, hold) {
            (false, _) => Repeat::Once,
            (true, true) => Repeat::WhileHeld,
            (true, false) => Repeat::For(timing("TimeMode1", "TimeMode1ms", "TimeMode1sync")?),
        };
        // Naar binnen zonder vorm: niet nagebootst.
        if inwards && directions == 0 && !diamond && !circle {
            return None;
        }
        Some(Self { directions, diamond, circle, inwards, off_inwards, steps, spread, color_step, colors, color_count, repeat })
    }

    /// Stand van de lus voor het rapport: geen, met de makenote-tijd, of tijdens vasthouden.
    pub fn loop_label(self) -> &'static str {
        match self.repeat {
            Repeat::Once => "eenmalig",
            Repeat::For(_) => "herhalend, tijd",
            Repeat::WhileHeld => "herhalend",
        }
    }

    /// Stapnummers van de generatoren die dit lampje raken (de pad zelf is stap 0). Ringen van
    /// de cirkel overlappen (`(k-0,75)² < afstand² < (k+0,75)²`), dus een lampje kan vaker starten.
    fn distances(self, dx: i16, dy: i16) -> Vec<i16> {
        if (dx, dy) == (0, 0) {
            return vec![0];
        }
        let mut out = Vec::new();
        let radius = dx.abs().max(dy.abs());
        if DIRECTIONS.iter().enumerate().any(|(i, (_, x, y))| self.directions & (1 << i) != 0 && (x * radius, y * radius) == (dx, dy)) {
            out.push(radius);
        }
        if self.diamond {
            out.push(dx.abs() + dy.abs());
        }
        if self.circle {
            let r2 = f64::from(dx * dx + dy * dy);
            out.extend((1..i16::from(self.steps)).filter(|&k| (f64::from(k) - 0.75).powi(2) < r2 && r2 < (f64::from(k) + 0.75).powi(2)));
        }
        out.retain(|&d| d < i16::from(self.steps));
        out
    }

    /// De golf van één pad, volgens `p Colour` in de patch:
    /// - Elke start (stap van de aan-golf) begint de kleurreeks van dat lampje opnieuw.
    /// - Aan het eind van een ronde gaat het lampje uit, tenzij `NoteOnLoop` aan staat en het
    ///   lampje nog actief is (`ActiveButtons`): dan begint de ronde opnieuw.
    /// - Actief vanaf elke start, tot de uit-golf het lampje bereikt. Die golf begint bij de
    ///   noot-uit: na de makenote-tijd (`Time`) of bij loslaten (`Hold`).
    /// - Bij `Hold` wordt dat één clip die eerst de golf opbouwt en daarna herhaalt
    ///   (`loop_from`), met per lampje de uit-golf (`release_wave`) voor de speler.
    fn make_clips(self, note: u8, bpm: f64) -> Vec<LightClip> {
        /// Rondes per start bij `Time`: daarna gaat het lampje uit (een lus van 60 s met
        /// rondes van 10 ms zou anders tienduizenden gebeurtenissen geven).
        const MAX_ROUNDS: u32 = 256;
        let Some(origin) = note_to_pad(note) else { return Vec::new() };
        if !(1..=8).contains(&origin.x) || !(1..=8).contains(&origin.y) || !(bpm.is_finite() && bpm > 0.0) {
            return Vec::new();
        }
        let spread = self.spread.ticks(bpm);
        let step = self.color_step.ticks(bpm).round().clamp(1.0, 1e9) as u64;
        let pass = step * u64::from(self.color_count);
        let colors = &self.colors[..usize::from(self.color_count)];
        let delay = |d: i16, inwards: bool| (f64::from(if inwards { i16::from(self.steps) - 1 - d } else { d }) * spread).round().clamp(0.0, 1e9) as u64;
        // Per lampje: de starts van de aan-golf en de vertragingen van de uit-golf.
        let mut leds: Vec<(u8, Vec<u64>, Vec<u64>)> = Vec::new();
        for target in 36..=99 {
            let pad = note_to_pad(target).unwrap();
            let distances = self.distances(i16::from(pad.x) - i16::from(origin.x), i16::from(pad.y) - i16::from(origin.y));
            if distances.is_empty() {
                continue;
            }
            let mut starts: Vec<u64> = distances.iter().map(|&d| delay(d, self.inwards)).collect();
            starts.sort_unstable();
            starts.dedup();
            let offs = distances.iter().map(|&d| delay(d, self.off_inwards)).collect();
            leds.push((target, starts, offs));
        }
        // Bij `Hold` begint de lus zodra elk lampje zijn laatste start heeft gehad.
        let loop_from = match self.repeat {
            Repeat::WhileHeld => leds.iter().map(|(_, s, _)| s[s.len() - 1]).max().unwrap_or(0),
            _ => u64::MAX,
        };
        let release = match self.repeat {
            Repeat::For(duration) => Some(duration.ticks(bpm).round().clamp(0.0, 1e9) as u64),
            _ => None,
        };
        let mut events = Vec::new();
        let mut wave = Vec::new();
        let tick = |t: u64| t.min(u64::from(u32::MAX)) as u32;
        for (target, starts, offs) in &leds {
            let mut put = |t: u64, color: u8| events.push(LightEvent { tick: tick(t), note: *target, color, ..Default::default() });
            for (j, &start) in starts.iter().enumerate() {
                let until = starts.get(j + 1).copied().unwrap_or(u64::MAX).min(loop_from);
                let mut begin = start;
                let mut rounds = 1;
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
                    // Nog actief: geen uit-golf tussen deze start en het eind van de ronde.
                    let active = match (self.repeat, release) {
                        (Repeat::Once, _) => false,
                        (Repeat::WhileHeld, _) => true,
                        (Repeat::For(_), Some(r)) => !offs.iter().any(|&o| (start..=end).contains(&(r + o))),
                        (Repeat::For(_), None) => false,
                    };
                    if active && rounds < MAX_ROUNDS {
                        begin = end;
                        rounds += 1;
                    } else {
                        put(end, 0);
                        break;
                    }
                }
            }
            if self.repeat == Repeat::WhileHeld {
                // De lus: dezelfde kleurreeks met de fase van de laatste start, binnen één periode.
                let phase = starts[starts.len() - 1];
                for (i, &color) in colors.iter().enumerate() {
                    let base = phase + i as u64 * step;
                    let t = loop_from + (base + pass - loop_from % pass) % pass;
                    put(t, color);
                }
                let delay = offs.iter().copied().min().unwrap_or(0);
                wave.push(ReleaseLed { note: *target, phase: tick(phase), delay: tick(delay) });
            }
        }
        events.sort_by_key(|e| (e.tick, e.color != 0, e.note));
        let looped = self.repeat == Repeat::WhileHeld && pass > 0;
        vec![LightClip {
            name: format!("Resonator v3.0.1 {note}"),
            ticks_per_beat: TPB,
            events,
            repeat_ticks: looped.then_some(tick(pass)),
            loop_from: if looped { tick(loop_from) } else { 0 },
            release_wave: wave,
            ..LightClip::default()
        }]
    }
}

/// Lees de vorm uit de opgeslagen toestand van een Resonator-device.
/// `Err` geeft in gewone taal aan waarom deze instantie niet nagebootst wordt.
pub fn shape(patch: &str, blob: &Value) -> Result<Shape, &'static str> {
    let p = patch.to_ascii_lowercase();
    if !p.contains("resonator v3.0") || p.contains("v3.0.") {
        return Err("alleen Resonator v3.0 wordt nagebootst");
    }
    let Some(obj) = blob.as_object() else { return Err("geen opgeslagen instellingen") };
    if tables_hash(blob) != DEFAULT_TABLES {
        return Err("afwijkende kleur- of vormtabellen");
    }
    let num = |k: &str| super::kaskobi::blob_num(blob, k);
    if num("live.numbox[1]") != Some(13.0) {
        return Err("afwijkende instelling (live.numbox[1])");
    }
    if ["umenu[2]", "umenu[3]", "umenu[4]"].iter().any(|k| num(k).is_some_and(|v| v != 0.0)) {
        return Err("afwijkende menu-instelling");
    }
    let mut on: Vec<u32> =
        obj.keys().filter_map(|k| k.strip_prefix("pictctrl[")?.strip_suffix(']')?.parse::<u32>().ok()).filter(|i| num(&format!("pictctrl[{i}]")).is_some_and(|v| v >= 0.5)).collect();
    on.sort_unstable();
    match on.as_slice() {
        [8] => Ok(Shape::Horizontal { left: true }),
        [9] => Ok(Shape::Horizontal { left: false }),
        [8, 9] => Ok(Shape::Lines),
        [8, 9, 10, 11] => Ok(Shape::Cross),
        [] => Ok(Shape::Single),
        _ => Err("deze combinatie van richtingen is nog niet nagebootst"),
    }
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

/// Kleurfamilie, gekozen door de kolom van de pad die het effect start.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Family {
    /// Start in kolom 1–4.
    Cyan,
    /// Start in kolom 5–8.
    Yellow,
}

impl Family {
    pub fn of(origin: Pad) -> Family {
        if origin.x <= 4 { Family::Cyan } else { Family::Yellow }
    }
}

/// Kleurverloop van één pad, in ticks van [`TPB`] (dus twee keer de gemeten waarde).
#[derive(Debug, PartialEq, Eq)]
pub struct Look {
    /// Paletkleuren, elk `step` ticks lang.
    pub colors: &'static [u8],
    pub step: u32,
    /// Moment van de Note Off na de start.
    pub off: u32,
}

/// Lange reeks (lijn en losse puls). Geel: `3,113,13,9,5,57,51` om de 8 tick, uit op 60–62
/// (zeven keer gemeten, noten 96–99). Cyaan: `3,36,37,41,81,57,7` om de 13–14 tick, laatste kleur
/// ongeveer 19 tick (lijn vanaf noot 67, twee keer gemeten).
const LONG_YELLOW: Look = Look { colors: &[3, 113, 13, 9, 5, 57, 51], step: 16, off: 122 };
const LONG_CYAN: Look = Look { colors: &[3, 36, 37, 41, 81, 57, 7], step: 27, off: 200 };
/// Korte reeks (kruis). Geel: `3,113,13,15` om de 9 tick, uit op 41–42 (noten 94, 95, 99).
/// Cyaan: `3,36,37,39` om de 20 tick, uit op 85–88 (kruis vanaf noot 36).
const SHORT_YELLOW: Look = Look { colors: &[3, 113, 13, 15], step: 18, off: 83 };
const SHORT_CYAN: Look = Look { colors: &[3, 36, 37, 39], step: 40, off: 172 };

/// Het kleurverloop voor een vorm en kleurfamilie.
pub fn look(shape: Shape, family: Family) -> &'static Look {
    match (shape, family) {
        (Shape::Cross, Family::Cyan) => &SHORT_CYAN,
        (Shape::Cross, Family::Yellow) => &SHORT_YELLOW,
        (_, Family::Cyan) => &LONG_CYAN,
        (_, Family::Yellow) => &LONG_YELLOW,
    }
}

/// Stap per afstand bij het naar binnen lopende kruis (gemeten 11,9 tick).
const CROSS_INWARD_STEP: u32 = 24;

/// Welke pads oplichten en wanneer (ticks na de druk).
fn hits(shape: Shape, origin: Pad, family: Family) -> Vec<(Pad, u32)> {
    let mut out = Vec::new();
    match shape {
        Shape::Single => out.push((origin, 0)),
        Shape::Lines | Shape::Horizontal { .. } => {
            let step = look(shape, family).step;
            let range = match shape {
                Shape::Horizontal { left: true } => 1..=origin.x,
                Shape::Horizontal { left: false } => origin.x..=8,
                _ => 1..=8,
            };
            for x in range {
                out.push((Pad::new(x, origin.y), x.abs_diff(origin.x) as u32 * step));
            }
        }
        Shape::Cross if family == Family::Cyan => {
            let at = |d: u8| (7 - d as u32) * CROSS_INWARD_STEP;
            for x in 1..=8u8 {
                out.push((Pad::new(x, origin.y), at(x.abs_diff(origin.x))));
            }
            for y in (1..=8u8).filter(|&y| y != origin.y) {
                out.push((Pad::new(origin.x, y), at(y.abs_diff(origin.y))));
            }
        }
        Shape::Cross => {
            let step = look(shape, family).step;
            out.push((origin, 0));
            for (dx, dy) in [(-1i8, 0i8), (1, 0), (0, -1), (0, 1)] {
                let (x, y) = (origin.x as i8 + dx, origin.y as i8 + dy);
                if (1..=8).contains(&x) && (1..=8).contains(&y) {
                    out.push((Pad::new(x as u8, y as u8), step));
                }
            }
        }
    }
    out
}

/// De lichtclip die hoort bij een druk op `note` (alleen pads van het 8×8-veld).
pub fn clip(shape: Shape, note: u8) -> Option<LightClip> {
    let origin = note_to_pad(note).filter(|p| (1..=8).contains(&p.x) && (1..=8).contains(&p.y))?;
    let family = Family::of(origin);
    let look = look(shape, family);
    let mut events = Vec::new();
    for (pad, start) in hits(shape, origin, family) {
        let Some(n) = pad_to_note(pad) else { continue };
        for (i, &color) in look.colors.iter().enumerate() {
            events.push(LightEvent { tick: start + i as u32 * look.step, note: n, color, rgb: None, ..Default::default() });
        }
        events.push(LightEvent { tick: start + look.off, note: n, color: 0, rgb: None, ..Default::default() });
    }
    events.sort_by_key(|e| (e.tick, e.color != 0, e.note));
    let name = match shape {
        Shape::Single => "puls",
        Shape::Lines => "lijn",
        Shape::Horizontal { left: true } => "naar links",
        Shape::Horizontal { left: false } => "naar rechts",
        Shape::Cross => "kruis",
    };
    Some(LightClip { name: format!("Resonator {name} {note}"), ticks_per_beat: TPB, events, ..LightClip::default() })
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

    /// Vingerafdrukken van alle Resonators in een uitgepakte Live Set (`PADPLAY_XML`).
    #[test]
    #[ignore]
    fn print_table_hashes() {
        let Ok(path) = std::env::var("PADPLAY_XML") else { return };
        let bytes = std::fs::read(path).unwrap();
        let doc = crate::project::xml::Doc::parse(&bytes, &crate::project::limits::Limits::default()).unwrap();
        for d in doc.root().descendants("MxDeviceMidiEffect") {
            let name = crate::project::ableton::device_name(d);
            let b = crate::project::kaskobi::blob(d);
            println!("{name}: {:#018x} {:?}", tables_hash(&b), shape(&name, &b));
        }
    }

    #[test]
    fn shape_from_toggles() {
        // Zonder standaardtabellen: nooit nabootsen.
        assert!(shape("Resonator v3.0", &blob(&[8, 9])).is_err());
        assert_eq!(tables_hash(&blob(&[8, 9])), tables_hash(&blob(&[8, 9, 10, 11])));
    }

    #[test]
    fn one_horizontal_direction_is_the_matching_half_of_the_line() {
        let note = pad_to_note(Pad::new(4, 4)).unwrap();
        let full = starts(&clip(Shape::Lines, note).unwrap());
        for left in [true, false] {
            let half = starts(&clip(Shape::Horizontal { left }, note).unwrap());
            let expected = full.iter().filter(|((x, _), _)| if left { *x <= 4 } else { *x >= 4 }).map(|(&pad, &at)| (pad, at)).collect();
            assert_eq!(half, expected);
        }
    }

    #[test]
    fn version_and_combinations() {
        assert!(shape("Resonator v3.0.1", &blob(&[8, 9])).is_err());
        assert!(shape("Iets", &blob(&[8, 9])).is_err());
        assert!(shape("Resonator v3.0", &Value::Null).is_err());
    }

    /// (tick in 96 per tel, kleur) van één noot, zoals in de Ableton-opnames.
    fn seq96(c: &LightClip, note: u8) -> Vec<(f64, u8)> {
        c.events.iter().filter(|e| e.note == note).map(|e| (e.tick as f64 * 96.0 / c.ticks_per_beat as f64, e.color)).collect()
    }

    /// Kleuren van één noot (zonder tijden).
    fn colors(c: &LightClip, note: u8) -> Vec<u8> {
        c.events.iter().filter(|e| e.note == note).map(|e| e.color).collect()
    }

    #[test]
    fn no_directions_is_a_single_pulse() {
        assert_eq!(shape("Resonator v3.0", &blob(&[])), Err("afwijkende kleur- of vormtabellen"));
        let c = clip(Shape::Single, 99).unwrap();
        assert_eq!(starts(&c).len(), 1);
    }

    /// Regressie: rechtsboven (noot 99) is in Ableton een gele puls, geen wit-blauw.
    /// Gemeten in `ableton-right-corner.mid` (tick 6836 en 6921) en `ableton-main-out.mid`.
    #[test]
    fn top_right_pad_matches_ableton_trace() {
        // Losse puls (geen richting): 3,113,13,9,5,57,51 om de 8 tick, uit op 60–62.
        let c = clip(Shape::Single, 99).unwrap();
        let s = seq96(&c, 99);
        let want = [3, 113, 13, 9, 5, 57, 51];
        assert_eq!(s.iter().map(|p| p.1).collect::<Vec<_>>(), [&want[..], &[0]].concat());
        for (i, (t, _)) in s.iter().take(7).enumerate() {
            assert_eq!(*t, i as f64 * 8.0);
        }
        assert!((60.0..=62.0).contains(&s[7].0));

        // Kruis (richtingen 8–11): 99 zelf 3,113,13,15 om de 9 tick, uit op 41–42;
        // de buren 98 (links) en 95 (onder) een stap later, verder niets.
        let c = clip(Shape::Cross, 99).unwrap();
        let s = seq96(&c, 99);
        assert_eq!(s, vec![(0.0, 3), (9.0, 113), (18.0, 13), (27.0, 15), (41.5, 0)]);
        let lit = starts(&c);
        assert_eq!(lit.len(), 3);
        assert_eq!(lit[&(8, 8)], 0);
        assert_eq!(lit[&(7, 8)] as f64 * 96.0 / TPB as f64, 9.0);
        assert_eq!(lit[&(8, 7)] as f64 * 96.0 / TPB as f64, 9.0);
        // Geen enkele cyaan- of blauwwaarde meer op die pad.
        assert!(c.events.iter().all(|e| ![36, 37, 39, 40, 41, 119].contains(&e.color)));
    }

    #[test]
    fn family_follows_the_starting_pad() {
        // Lijn vanaf noot 67 (x4,y8): cyaan op de hele rij, ook in de rechterhelft (noot 99).
        let c = clip(Shape::Lines, 67).unwrap();
        assert_eq!(colors(&c, 99), vec![3, 36, 37, 41, 81, 57, 7, 0]);
        let s = seq96(&c, 99);
        assert_eq!(s[0].0, 4.0 * 13.5);
        // Lijn vanaf noot 75 (x8,y2): geel, ook op x1 (noot 40).
        let c = clip(Shape::Lines, 75).unwrap();
        assert_eq!(colors(&c, 40), vec![3, 113, 13, 9, 5, 57, 51, 0]);
        // Grens: kolom 4 cyaan, kolom 5 geel.
        assert_eq!(Family::of(Pad::new(4, 1)), Family::Cyan);
        assert_eq!(Family::of(Pad::new(5, 1)), Family::Yellow);
    }

    #[test]
    fn cyan_cross_converges_on_the_pad() {
        // Noot 36 (x1,y1) in `ableton-main-out.mid`: 71 en 64 op tick 0, dan elke ~12 tick een
        // stap naar binnen, 36 als laatste op tick 83; per pad 3,36,37,39 om de 20 tick.
        let c = clip(Shape::Cross, 36).unwrap();
        let s = starts(&c);
        assert_eq!(s.len(), 15);
        assert_eq!(s[&(8, 1)], 0);
        assert_eq!(s[&(1, 8)], 0);
        assert_eq!(s[&(1, 1)] as f64 * 96.0 / TPB as f64, 84.0);
        assert_eq!(seq96(&c, 36).iter().map(|p| p.1).collect::<Vec<_>>(), vec![3, 36, 37, 39, 0]);
        assert_eq!(seq96(&c, 71), vec![(0.0, 3), (20.0, 36), (40.0, 37), (60.0, 39), (86.0, 0)]);
    }

    fn gradient() -> SyncedGradient {
        let mut colors = [0; 16];
        colors[..2].copy_from_slice(&[5, 9]);
        SyncedGradient {
            directions: 0,
            diamond: false,
            circle: false,
            inwards: false,
            off_inwards: false,
            steps: 3,
            spread: Timing::Ticks(10),
            color_step: Timing::Ticks(4),
            colors,
            color_count: 2,
            repeat: Repeat::Once,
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
        let out = SyncedGradient { diamond: true, ..gradient() }.make_clips(n(4, 4), 120.0);
        assert_eq!(out.len(), 1);
        assert_eq!(seq(&out[0], n(4, 4)), vec![(0, 5), (4, 9), (8, 0)]);
        assert_eq!(seq(&out[0], n(3, 4))[0], (10, 5));
        let inw = SyncedGradient { diamond: true, inwards: true, ..gradient() }.make_clips(n(4, 4), 120.0);
        assert_eq!(seq(&inw[0], n(4, 4)), vec![(20, 5), (24, 9), (28, 0)], "de pad zelf als laatste");
        assert_eq!(seq(&inw[0], n(3, 4))[0], (10, 5));
        // Twee stappen ver (recht en diagonaal in de ruit): als eerste.
        assert_eq!(seq(&inw[0], n(2, 4))[0], (0, 5));
        assert_eq!(seq(&inw[0], n(5, 5))[0], (0, 5));
        assert!(seq(&inw[0], n(1, 4)).is_empty());
    }

    #[test]
    fn circle_rings_overlap_and_restart_the_colours() {
        // Diagonale buur (r² = 2) zit in ring 1 én ring 2: twee starts, de tweede begint opnieuw.
        let g = SyncedGradient { circle: true, color_step: Timing::Ticks(8), ..gradient() };
        assert_eq!(g.distances(1, 1), vec![1, 2]);
        assert_eq!(g.distances(1, 0), vec![1]);
        assert_eq!(g.distances(2, 0), vec![2]);
        let c = &g.make_clips(n(4, 4), 120.0)[0];
        assert_eq!(seq(c, n(5, 5)), vec![(10, 5), (18, 9), (20, 5), (28, 9), (36, 0)]);
    }

    #[test]
    fn note_on_loop_repeats_every_led_until_the_off_wave() {
        let pad = n(4, 4);
        // Hold: één clip; de golf bouwt zich op tot tick 20 (laatste start), daarna herhaalt elk
        // lampje met zijn eigen fase.
        let held = SyncedGradient { diamond: true, repeat: Repeat::WhileHeld, ..gradient() }.make_clips(pad, 120.0);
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
        let inward_off = SyncedGradient { diamond: true, off_inwards: true, repeat: Repeat::WhileHeld, ..gradient() }.make_clips(pad, 120.0);
        assert_eq!(inward_off[0].release_wave.iter().find(|l| l.note == pad).unwrap().delay, 20);
        // Time (20 tick): de pad is actief tot de uit-golf op 20 → rondes op 0, 8 en 16.
        let timed = SyncedGradient { repeat: Repeat::For(Timing::Ticks(20)), ..gradient() }.make_clips(pad, 120.0);
        assert_eq!(timed.len(), 1);
        assert_eq!(seq(&timed[0], pad), vec![(0, 5), (4, 9), (8, 5), (12, 9), (16, 5), (20, 9), (24, 0)]);
        assert_eq!(timed[0].repeat_ticks, None);
        // Met ruit: de uit-golf bereikt (3,4) pas op 30, dus ook dat lampje herhaalt (start 10).
        let timed = SyncedGradient { diamond: true, repeat: Repeat::For(Timing::Ticks(20)), ..gradient() }.make_clips(pad, 120.0);
        assert_eq!(seq(&timed[0], n(3, 4)), vec![(10, 5), (14, 9), (18, 5), (22, 9), (26, 5), (30, 9), (34, 0)]);
        // Uit-golf naar binnen bereikt de pad pas op 20 + 20: twee rondes meer.
        let late = SyncedGradient { off_inwards: true, repeat: Repeat::For(Timing::Ticks(20)), ..gradient() }.make_clips(pad, 120.0);
        assert_eq!(seq(&late[0], pad).last(), Some(&(40, 0)));
        // Korter dan één ronde: eenmalig.
        let short = SyncedGradient { repeat: Repeat::For(Timing::Ticks(5)), ..gradient() }.make_clips(pad, 120.0);
        assert_eq!(seq(&short[0], pad), vec![(0, 5), (4, 9), (8, 0)]);
        // Zonder lus: een ronde die voor de volgende start eindigt, gaat eerst uit.
        let g = SyncedGradient { circle: true, steps: 4, spread: Timing::Ticks(20), ..gradient() };
        assert_eq!(g.distances(1, 1), vec![1, 2]);
        assert_eq!(seq(&g.make_clips(pad, 120.0)[0], n(5, 5)), vec![(20, 5), (24, 9), (28, 0), (40, 5), (44, 9), (48, 0)]);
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
        for shape in [Shape::Single, Shape::Lines, Shape::Cross] {
            for note in [36, 50, 60, 67, 68, 83, 94, 99] {
                let c = clip(shape, note).unwrap();
                let mut last = std::collections::BTreeMap::new();
                for e in &c.events {
                    assert!(e.color <= 127);
                    last.insert(e.note, e.color);
                }
                assert!(last.values().all(|&v| v == 0), "{shape:?} {note}");
                assert!(c.events.windows(2).all(|w| w[0].tick <= w[1].tick));
            }
        }
        assert!(clip(Shape::Lines, 100).is_none());
    }
}
