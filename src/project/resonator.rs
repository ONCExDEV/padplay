//! Resonator v3.0 (Kaskobi): gegenereerde lichtpatronen rond de ingedrukte pad.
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
//! Andere combinaties van richtingen, afwijkende tabellen en andere versies worden niet nagebootst.

use super::layout::{note_to_pad, pad_to_note};
use super::model::{LightClip, LightEvent};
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
    /// Kruis (rij en kolom van de pad).
    Cross,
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
        Shape::Lines => {
            let step = look(shape, family).step;
            for x in 1..=8u8 {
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
            events.push(LightEvent { tick: start + i as u32 * look.step, note: n, color, rgb: None });
        }
        events.push(LightEvent { tick: start + look.off, note: n, color: 0, rgb: None });
    }
    events.sort_by_key(|e| (e.tick, e.color != 0, e.note));
    let name = match shape {
        Shape::Single => "puls",
        Shape::Lines => "lijn",
        Shape::Cross => "kruis",
    };
    Some(LightClip { name: format!("Resonator {name} {note}"), ticks_per_beat: TPB, events, skip_silence: false, depth: None })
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
