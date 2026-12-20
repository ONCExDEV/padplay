//! Lichtclips uit geïmporteerde projecten als tekeningen voor de Studio. Elke clip wordt een reeks
//! beeldjes op de oorspronkelijke plek (niet vanaf de pad), met de oorspronkelijke timing van het
//! project. Alleen voor gebruik binnen PadPlay; de projectbestanden zelf blijven waar ze zijn.
//!
//! Beperkingen (zichtbaar in de beschrijving van de tekening): knipperen en pulseren worden vaste
//! kleuren en Depths-lagen worden niet gemengd. De 8×8 pads, de knoppen boven en rechts en het logo
//! worden overgenomen (de linkerkolom en onderrij bestaan niet op de Mini MK3).

use super::model::{LightClip, Project};
use crate::device::Rgb;
use crate::device::palette::palette_rgb;
use crate::lights::drawing::{DrawFrame, Drawing, MAX_FRAME_MS, MAX_FRAMES, MIN_FRAME_MS};
use crate::lights::edge::{self, EDGE_COUNT};
use std::collections::HashSet;

/// Een lichtclip van een project, omgezet naar een tekening (naam: "project · clip").
#[derive(Clone, Debug)]
pub struct ProjectLight {
    pub drawing: Drawing,
    /// Alleen het randlicht van deze clip (bovenrij, rechterkolom en logo) als eigen tekening,
    /// voor de randpresets. `None` als de clip de rand niet gebruikt of als dezelfde randanimatie
    /// al bij een andere clip staat.
    pub edge: Option<Drawing>,
    /// Komt de hele clip in de padpresets? Nee als dezelfde beeldjes al bij een andere clip staan
    /// (dan staat hij hier alleen voor zijn randlicht).
    pub listed: bool,
}

/// Kleur van een lichtgebeurtenis zoals de Launchpad hem toont.
fn event_color(e: &super::model::LightEvent) -> Rgb {
    match e.rgb {
        Some([r, g, b]) => {
            let s = |x: u8| ((x.min(63) as u32 * 255 + 31) / 63) as u8;
            Rgb::new(s(r), s(g), s(b))
        }
        None if e.color == 0 => Rgb::BLACK,
        None => palette_rgb(e.color),
    }
}

/// Vast nummer voor een clip, zodat dezelfde clip steeds dezelfde tekening is.
fn stable_id(project: &str, clip: usize) -> u32 {
    let mut h: u32 = 0x811C_9DC5;
    for b in project.bytes().chain(clip.to_le_bytes()) {
        h ^= b as u32;
        h = h.wrapping_mul(0x0100_0193);
    }
    // Hoogste bit aan: botst niet met de nummers van zelf getekende lichten (die zijn willekeurig,
    // maar zo is de kans nog kleiner) en nooit 0.
    h | 0x8000_0000
}

/// Een lichtclip als tekening. `None` als er op de 8×8 pads niets oplicht.
pub fn clip_to_drawing(clip: &LightClip, bpm: f64, name: String, id: u32) -> Option<Drawing> {
    let tpb = clip.ticks_per_beat.max(1) as f64;
    let ms_per_tick = 60_000.0 / bpm.max(1.0) / tpb;
    let mut events: Vec<_> = clip.events.iter().filter(|e| super::layout::note_to_pad(e.note).is_some_and(|p| p.is_grid() || edge::slot(p).is_some())).collect();
    if events.is_empty() {
        return None;
    }
    events.sort_by_key(|e| e.tick);
    let first = if clip.skip_silence { events[0].tick } else { 0 };
    // Stand na elk tijdstip met gebeurtenissen: (moment in ms, 64 pads + 17 randknoppen).
    let mut cells = vec![Rgb::BLACK; 64 + EDGE_COUNT];
    let mut states: Vec<(f64, Vec<Rgb>)> = Vec::new();
    let mut i = 0;
    while i < events.len() {
        let tick = events[i].tick;
        while i < events.len() && events[i].tick == tick {
            let e = events[i];
            if let Some(p) = super::layout::note_to_pad(e.note) {
                if let Some((c, r)) = p.grid_pos() {
                    cells[r as usize * 8 + c as usize] = event_color(e);
                } else if let Some(s) = edge::slot(p) {
                    cells[64 + s] = event_color(e);
                }
            }
            i += 1;
        }
        states.push((tick.saturating_sub(first) as f64 * ms_per_tick, cells.clone()));
    }
    if states.iter().all(|(_, s)| s.iter().all(|c| c.is_off())) {
        return None;
    }
    // Een stand als beeldje: de randknoppen alleen bewaren als er eentje brandt.
    let frame = |cells: &[Rgb], ms: u32| {
        let edge = if cells[64..].iter().any(|c| !c.is_off()) { cells[64..].to_vec() } else { Vec::new() };
        DrawFrame { cells: cells[..64].to_vec(), ms, edge }
    };
    // Beeldjes: elke stand duurt tot de volgende. Te korte standen schuiven op naar de volgende
    // (de laatste stand wint), en bij te veel beeldjes wordt gelijkmatig bemonsterd.
    let total = states.last().map(|s| s.0).unwrap_or(0.0);
    let min_step = (total / (MAX_FRAMES as f64 - 2.0)).max(MIN_FRAME_MS as f64);
    let mut frames: Vec<DrawFrame> = Vec::new();
    // Een clip die niet op 0 begint (zonder stilte overslaan): eerst een donker beeldje.
    if states[0].0 >= MIN_FRAME_MS as f64 {
        frames.push(DrawFrame { ms: (states[0].0.round() as u32).clamp(MIN_FRAME_MS, MAX_FRAME_MS), ..Default::default() });
    }
    let mut k = 0;
    while k < states.len() {
        let start = states[k].0;
        // Spring door naar de laatste stand binnen `min_step`.
        let mut j = k;
        while j + 1 < states.len() && states[j + 1].0 - start < min_step {
            j += 1;
        }
        let end = states.get(j + 1).map(|s| s.0);
        let ms = match end {
            Some(e) => (e - start).round().clamp(MIN_FRAME_MS as f64, MAX_FRAME_MS as f64) as u32,
            // Laatste stand: kort als alles uit is, anders even laten staan.
            None if states[j].1.iter().all(|c| c.is_off()) => MIN_FRAME_MS,
            None => 400,
        };
        frames.push(frame(&states[j].1, ms));
        k = j + 1;
    }
    if frames.last().is_some_and(|f| !f.is_empty()) && frames.len() < MAX_FRAMES {
        frames.push(DrawFrame { ms: MIN_FRAME_MS, ..Default::default() });
    }
    frames.truncate(MAX_FRAMES);
    Some(Drawing { id, name, frames, smooth: false, follow_pad: false, anchor: (3, 3), fit_space: false })
}

/// Alle lichtclips van een project als tekeningen, zonder dubbele (zelfde beeldjes). Randlicht
/// wordt apart ontdubbeld: veel clips delen dezelfde randanimatie.
pub fn from_project(p: &Project, seen: &mut HashSet<u64>) -> Vec<ProjectLight> {
    let mut out = Vec::new();
    for (i, clip) in p.lights.iter().enumerate() {
        let name = if clip.name.trim().is_empty() { format!("{} · licht {}", p.meta.title, i + 1) } else { format!("{} · {}", p.meta.title, clip.name.trim()) };
        let Some(d) = clip_to_drawing(clip, p.bpm, name.clone(), stable_id(&p.id, i)) else { continue };
        let edge = d.edge_only(stable_id(&format!("{}#rand", p.id), i), format!("{name} · rand")).filter(|e| seen.insert(frames_key(&e.frames) ^ 0x5241_4E44));
        let listed = seen.insert(frames_key(&d.frames));
        if listed || edge.is_some() {
            out.push(ProjectLight { drawing: d, edge, listed });
        }
    }
    out
}

/// Hoeveel er te zien is in een licht: hoeveel pads meedoen, hoeveel kleuren en hoeveel beeldjes.
fn liveliness(d: &Drawing) -> u32 {
    let mut pads = [false; 64];
    let mut colors = HashSet::new();
    for f in &d.frames {
        for (pad, c) in pads.iter_mut().zip(&f.cells) {
            if !c.is_off() {
                *pad = true;
                colors.insert((c.r, c.g, c.b));
            }
        }
    }
    let changes = d.frames.windows(2).filter(|w| w[0].cells != w[1].cells).count() as u32;
    pads.iter().filter(|p| **p).count() as u32 + colors.len().min(16) as u32 * 4 + changes.min(32) * 2
}

fn frames_key(frames: &[DrawFrame]) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    for f in frames {
        f.ms.hash(&mut h);
        for c in f.cells.iter().chain(&f.edge) {
            (c.r, c.g, c.b).hash(&mut h);
        }
    }
    h.finish()
}

/// Lichtclips van alle geïmporteerde projecten in de projectbibliotheek. Leest de projecten
/// statisch van schijf (kan even duren: in een achtergrondtaak aanroepen) en maakt de tekeningen
/// bekend bij de lichtengine.
pub fn collect_library() -> Vec<ProjectLight> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for s in super::store::list() {
        let Ok(p) = super::store::load(&s.id) else { continue };
        out.extend(from_project(&p, &mut seen));
    }
    // De levendigste lichten bovenaan, de bijna-stilstaande onderaan.
    out.sort_by_cached_key(|l| std::cmp::Reverse(liveliness(&l.drawing)));
    for l in &out {
        crate::lights::drawing::register_library(&l.drawing);
        if let Some(e) = &l.edge {
            crate::lights::drawing::register_library(e);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::project::model::LightEvent;

    fn ev(tick: u32, note: u8, color: u8) -> LightEvent {
        LightEvent { tick, note, color, ..Default::default() }
    }

    #[test]
    fn a_clip_becomes_frames_with_its_own_timing() {
        // 120 BPM, 96 tikken per tel: 1 tik = 5,2 ms; 96 tikken = 500 ms.
        let note = super::super::layout::pad_to_note(crate::device::Pad::grid(2, 3)).unwrap();
        let clip = LightClip { name: "a".into(), ticks_per_beat: 96, events: vec![ev(0, note, 5), ev(96, note, 0)], skip_silence: false, ..Default::default() };
        let d = clip_to_drawing(&clip, 120.0, "x".into(), 7).unwrap();
        assert!(!d.follow_pad, "op de oorspronkelijke plek");
        assert_eq!(d.frames[0].get(2, 3), palette_rgb(5));
        assert_eq!(d.frames[0].ms, 500);
        assert!(d.frames[1].is_empty(), "daarna uit");
        // Alleen een randknop: geen pad brandt, maar de knop en zijn kleur komen wel mee.
        let top = super::super::layout::pad_to_note(crate::device::Pad::top(2)).unwrap();
        let edge = LightClip { ticks_per_beat: 96, events: vec![ev(0, top, 5), ev(96, top, 0)], ..Default::default() };
        let d = clip_to_drawing(&edge, 120.0, "y".into(), 8).expect("randlicht wordt een tekening");
        assert!(d.has_edge());
        assert!(d.frames[0].cells.iter().all(|c| c.is_off()));
        assert_eq!(d.frames[0].edge_get(2), palette_rgb(5));
        // Op de plek van die knop (rij -1, kolom 2) geeft de tekening de kleur.
        assert_eq!(d.color(2.0, -1.0, 0.1, (0.0, 0.0)), palette_rgb(5));
        // Een noot die nergens op de Launchpad zit: niets.
        let none = LightClip { ticks_per_beat: 96, events: vec![ev(0, 0, 5)], ..Default::default() };
        assert!(clip_to_drawing(&none, 120.0, "z".into(), 9).is_none());
    }

    #[test]
    fn edge_light_of_project_clips_becomes_separate_edge_presets() {
        use crate::project::model::Project;
        let pad = super::super::layout::pad_to_note(crate::device::Pad::grid(1, 1)).unwrap();
        let top = super::super::layout::pad_to_note(crate::device::Pad::top(3)).unwrap();
        let mut p = Project { bpm: 120.0, ..Default::default() };
        p.id = "proj".into();
        p.meta.title = "Song".into();
        // Clip a: pad + rand; clip b: andere pad, zelfde rand; clip c: alleen een pad.
        p.lights.push(LightClip { name: "a".into(), ticks_per_beat: 96, events: vec![ev(0, pad, 5), ev(0, top, 9), ev(96, pad, 0), ev(96, top, 0)], ..Default::default() });
        let other = super::super::layout::pad_to_note(crate::device::Pad::grid(6, 6)).unwrap();
        p.lights.push(LightClip { name: "b".into(), ticks_per_beat: 96, events: vec![ev(0, other, 5), ev(0, top, 9), ev(96, other, 0), ev(96, top, 0)], ..Default::default() });
        p.lights.push(LightClip { name: "c".into(), ticks_per_beat: 96, events: vec![ev(0, pad, 7), ev(96, pad, 0)], ..Default::default() });
        let list = from_project(&p, &mut HashSet::new());
        assert_eq!(list.len(), 3);
        assert!(list.iter().all(|l| l.listed));
        let edges: Vec<&Drawing> = list.iter().filter_map(|l| l.edge.as_ref()).collect();
        assert_eq!(edges.len(), 1, "dezelfde rand maar één keer");
        let e = edges[0];
        assert_eq!(e.name, "Song · a · rand");
        assert!(e.frames.iter().all(|f| f.cells.iter().all(|c| c.is_off())));
        assert_eq!(e.frames[0].edge_get(3), palette_rgb(9));
        assert_ne!(e.id, list[0].drawing.id);
        // Nog een keer hetzelfde project: niets nieuws in de padlijst.
        let mut seen = HashSet::new();
        let _ = from_project(&p, &mut seen);
        assert!(from_project(&p, &mut seen).is_empty());
    }

    #[test]
    fn long_clips_are_resampled_to_the_frame_limit() {
        let note = super::super::layout::pad_to_note(crate::device::Pad::grid(0, 0)).unwrap();
        let events: Vec<_> = (0..2000).map(|i| ev(i * 10, note, if i % 2 == 0 { 5 } else { 0 })).collect();
        let clip = LightClip { ticks_per_beat: 96, events, ..Default::default() };
        let d = clip_to_drawing(&clip, 120.0, "lang".into(), 9).unwrap();
        assert!(d.frames.len() <= MAX_FRAMES);
        assert!(d.frames.iter().all(|f| f.ms >= MIN_FRAME_MS));
    }

    /// Handmatig: hoeveel lichten de echte projectbibliotheek oplevert (alleen lezen).
    #[test]
    #[ignore]
    fn count_real_library() {
        let t = std::time::Instant::now();
        let list = collect_library();
        let projects: std::collections::BTreeSet<String> = list.iter().map(|l| l.drawing.name.split(" · ").next().unwrap_or("").to_string()).collect();
        println!("{} lichten uit {} projecten in {:.1} s", list.iter().filter(|l| l.listed).count(), projects.len(), t.elapsed().as_secs_f64());
        println!("{} aparte randanimaties", list.iter().filter(|l| l.edge.is_some()).count());
        let frames: usize = list.iter().map(|l| l.drawing.frames.len()).sum();
        println!("gemiddeld {:.1} beeldjes", frames as f64 / list.len().max(1) as f64);
    }

    #[test]
    fn ids_are_stable_and_never_zero() {
        assert_eq!(stable_id("ab", 3), stable_id("ab", 3));
        assert_ne!(stable_id("ab", 3), stable_id("ab", 4));
        assert_ne!(stable_id("", 0), 0);
    }
}
