//! Resonator v3.0 (Kaskobi): gegenereerde lichtpatronen rond de ingedrukte pad.
//!
//! PadPlay voert de Max-patch niet uit. Wat hier staat is afgeleid uit de opgeslagen instellingen
//! (welke richtingsknoppen aan staan) en uit een schermopname van het effect in xenogenesis:
//! - richtingen 8 en 9 aan: een lijn die vanaf de pad naar links en rechts wegloopt;
//! - richtingen 8, 9, 10 en 11 aan: een kruis waarvan de armen (rij en kolom, vanaf de rand)
//!   naar de pad toe lopen; de pad zelf licht als laatste op.
//!
//! Elke pad doorloopt kort een kleurverloop en gaat dan uit. Kleuren en snelheid zijn gemeten
//! in de opname en daarom benaderd; ze verschillen daar per helft van het raster (links koel en
//! iets trager, rechts warm en sneller) zonder dat de instellingen dat verklaren. Andere
//! combinaties van richtingen, afwijkende kleurtabellen en andere versies worden niet nagebootst.

use super::layout::{note_to_pad, pad_to_note};
use super::model::{LightClip, LightEvent};
use crate::device::Pad;
use serde_json::Value;

/// Ticks per tel van de gegenereerde lichtclips.
pub const TPB: u16 = 96;

/// Vingerafdruk (FNV-1a) van de standaard-kleur- en vormtabellen van Resonator v3.0,
/// zoals ze in alle zeven exemplaren in xenogenesis en alle 45 in Bilewater staan.
const DEFAULT_TABLES: u64 = 0x9c20_3afb_9665_624e;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Shape {
    /// Lijn vanaf de pad naar links en rechts.
    Lines,
    /// Kruis dat vanaf de rand naar de pad toe loopt.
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
        [] => Err("geen richting ingeschakeld"),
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

/// Kleurverloop van één pad: (paletkleur, duur in ticks).
///
/// Paletkleuren gekozen bij de tinten die in de opname gemeten zijn (camera-RGB):
/// wit 3; lichtcyaan (150,255,255) → 119; cyaan (0,230,255) → 37; blauw (40,140,255) → 40;
/// lila (220,150,255) → 115; magenta (230,30,120) → 95; geel (255,240,60) → 12;
/// oranje (255,150,40) → 96; roodroze (255,60,130) → 56; rozelila (240,130,230) → 52;
/// violet (150,90,255) → 116. Voor lichtcyaan is 119 gekozen in plaats van de wiskundig
/// dichtstbijzijnde 114, omdat die groenig is.
type Envelope = &'static [(u8, u32)];

/// Lijn in de linkerhelft: wit, lichtcyaan, cyaan, lila, magenta.
const COOL_LINE: Envelope = &[(3, 16), (119, 12), (37, 24), (115, 24), (95, 16)];
/// Lijn in de rechterhelft: wit, geel, oranje, roodroze, rozelila, violet.
const WARM_LINE: Envelope = &[(3, 16), (12, 16), (96, 8), (56, 8), (52, 8), (116, 16)];
/// Kruis: wit, lichtcyaan, cyaan, blauw.
const CROSS: Envelope = &[(3, 24), (119, 24), (37, 32), (40, 8)];

/// De lichtclip die hoort bij een druk op `note` (alleen pads van het 8×8-veld).
pub fn clip(shape: Shape, note: u8) -> Option<LightClip> {
    let origin = note_to_pad(note).filter(|p| (1..=8).contains(&p.x) && (1..=8).contains(&p.y))?;
    let left = origin.x <= 4;
    // (pad, starttick)
    let mut hits: Vec<(Pad, u32)> = Vec::new();
    let (env, name) = match shape {
        Shape::Lines => {
            let step = if left { 12 } else { 8 };
            for x in 1..=8u8 {
                hits.push((Pad::new(x, origin.y), x.abs_diff(origin.x) as u32 * step));
            }
            (if left { COOL_LINE } else { WARM_LINE }, "lijn")
        }
        Shape::Cross => {
            let step = 12;
            for x in 1..=8u8 {
                hits.push((Pad::new(x, origin.y), (7 - x.abs_diff(origin.x) as u32) * step));
            }
            for y in (1..=8u8).filter(|&y| y != origin.y) {
                hits.push((Pad::new(origin.x, y), (7 - y.abs_diff(origin.y) as u32) * step));
            }
            (CROSS, "kruis")
        }
    };
    let mut events = Vec::new();
    for (pad, start) in hits {
        let Some(n) = pad_to_note(pad) else { continue };
        let mut t = start;
        for &(color, len) in env {
            events.push(LightEvent { tick: t, note: n, color });
            t += len;
        }
        events.push(LightEvent { tick: t, note: n, color: 0 });
    }
    events.sort_by_key(|e| (e.tick, e.color != 0, e.note));
    Some(LightClip { name: format!("Resonator {name} {}", note), ticks_per_beat: TPB, events, skip_silence: false })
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

    #[test]
    fn line_runs_outward_from_the_pad() {
        // Noot 52 = x1,y5 (linkerhelft): koel, 12 ticks per pad.
        let c = clip(Shape::Lines, 52).unwrap();
        let s = starts(&c);
        assert_eq!(s.len(), 8);
        assert!(s.keys().all(|&(_, y)| y == 5));
        assert_eq!(s[&(1, 5)], 0);
        assert_eq!(s[&(2, 5)], 12);
        assert_eq!(s[&(8, 5)], 84);
        // Noot 74 = x7,y2 (rechterhelft): warm en sneller, naar beide kanten.
        let c = clip(Shape::Lines, 74).unwrap();
        let s = starts(&c);
        assert_eq!(s[&(7, 2)], 0);
        assert_eq!(s[&(8, 2)], 8);
        assert_eq!(s[&(6, 2)], 8);
        assert_eq!(s[&(1, 2)], 48);
        assert_eq!(c.ticks_per_beat, TPB);
    }

    #[test]
    fn cross_converges_on_the_pad() {
        // Noot 50 = x3,y4: de armen lopen vanaf afstand 7 naar binnen, de pad als laatste.
        let c = clip(Shape::Cross, 50).unwrap();
        let s = starts(&c);
        assert_eq!(s.len(), 15);
        assert_eq!(s[&(3, 4)], 84);
        assert_eq!(s[&(8, 4)], 24); // afstand 5
        assert_eq!(s[&(3, 8)], 36); // afstand 4
        assert_eq!(s[&(3, 1)], 48); // afstand 3
        assert_eq!(s.values().max(), Some(&84));
        assert!(s.iter().all(|(&(x, y), _)| x == 3 || y == 4));
    }

    #[test]
    fn every_pad_ends_dark_and_colors_are_valid() {
        for (shape, note) in [(Shape::Lines, 60), (Shape::Lines, 83), (Shape::Cross, 50), (Shape::Cross, 99)] {
            let c = clip(shape, note).unwrap();
            let mut last = std::collections::BTreeMap::new();
            for e in &c.events {
                assert!(e.color <= 127);
                last.insert(e.note, e.color);
            }
            assert!(last.values().all(|&v| v == 0), "{shape:?} {note}");
            assert!(c.events.windows(2).all(|w| w[0].tick <= w[1].tick));
        }
        // Elke pad begint wit (paletkleur 3); links koel, rechts warm.
        let first = |c: &LightClip, n: u8| c.events.iter().filter(|e| e.note == n).map(|e| e.color).collect::<Vec<_>>();
        assert_eq!(first(&clip(Shape::Lines, 52).unwrap(), 52), vec![3, 119, 37, 115, 95, 0]);
        assert_eq!(first(&clip(Shape::Lines, 75).unwrap(), 75), vec![3, 12, 96, 56, 52, 116, 0]);
        assert_eq!(first(&clip(Shape::Cross, 50).unwrap(), 50), vec![3, 119, 37, 40, 0]);
        // Buiten het 8×8-veld: geen patroon.
        assert!(clip(Shape::Lines, 100).is_none());
    }
}
