//! Lichtclips uit geïmporteerde projecten als tekeningen voor de Studio. Elke clip wordt een reeks
//! beeldjes op de oorspronkelijke plek (niet vanaf de pad), met de oorspronkelijke timing van het
//! project. Alleen voor gebruik binnen PadPlay; de projectbestanden zelf blijven waar ze zijn.
//!
//! Beperkingen (zichtbaar in de beschrijving van de tekening): knipperen en pulseren worden vaste
//! kleuren, Depths-lagen worden niet gemengd, en alleen de 8×8 pads worden overgenomen.

use super::model::{LightClip, Project};
use crate::device::Rgb;
use crate::device::palette::palette_rgb;
use crate::lights::drawing::{DrawFrame, Drawing, MAX_FRAME_MS, MAX_FRAMES, MIN_FRAME_MS};
use std::collections::HashSet;

/// Een lichtclip van een project, omgezet naar een tekening (naam: "project · clip").
#[derive(Clone, Debug)]
pub struct ProjectLight {
    pub drawing: Drawing,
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
    let mut events: Vec<_> = clip.events.iter().filter(|e| super::layout::note_to_pad(e.note).is_some_and(|p| p.is_grid())).collect();
    if events.is_empty() {
        return None;
    }
    events.sort_by_key(|e| e.tick);
    let first = if clip.skip_silence { events[0].tick } else { 0 };
    // Stand na elk tijdstip met gebeurtenissen: (moment in ms, 64 kleuren).
    let mut cells = vec![Rgb::BLACK; 64];
    let mut states: Vec<(f64, Vec<Rgb>)> = Vec::new();
    let mut i = 0;
    while i < events.len() {
        let tick = events[i].tick;
        while i < events.len() && events[i].tick == tick {
            let e = events[i];
            if let Some((c, r)) = super::layout::note_to_pad(e.note).and_then(|p| p.grid_pos()) {
                cells[r as usize * 8 + c as usize] = event_color(e);
            }
            i += 1;
        }
        states.push((tick.saturating_sub(first) as f64 * ms_per_tick, cells.clone()));
    }
    if states.iter().all(|(_, s)| s.iter().all(|c| c.is_off())) {
        return None;
    }
    // Beeldjes: elke stand duurt tot de volgende. Te korte standen schuiven op naar de volgende
    // (de laatste stand wint), en bij te veel beeldjes wordt gelijkmatig bemonsterd.
    let total = states.last().map(|s| s.0).unwrap_or(0.0);
    let min_step = (total / (MAX_FRAMES as f64 - 2.0)).max(MIN_FRAME_MS as f64);
    let mut frames: Vec<DrawFrame> = Vec::new();
    // Een clip die niet op 0 begint (zonder stilte overslaan): eerst een donker beeldje.
    if states[0].0 >= MIN_FRAME_MS as f64 {
        frames.push(DrawFrame { cells: vec![Rgb::BLACK; 64], ms: (states[0].0.round() as u32).clamp(MIN_FRAME_MS, MAX_FRAME_MS) });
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
        frames.push(DrawFrame { cells: states[j].1.clone(), ms });
        k = j + 1;
    }
    if frames.last().is_some_and(|f| !f.is_empty()) && frames.len() < MAX_FRAMES {
        frames.push(DrawFrame { cells: vec![Rgb::BLACK; 64], ms: MIN_FRAME_MS });
    }
    frames.truncate(MAX_FRAMES);
    Some(Drawing { id, name, frames, smooth: false, follow_pad: false, anchor: (3, 3), fit_space: false })
}

/// Alle lichtclips van een project als tekeningen, zonder dubbele (zelfde beeldjes).
pub fn from_project(p: &Project, seen: &mut HashSet<u64>) -> Vec<ProjectLight> {
    let mut out = Vec::new();
    for (i, clip) in p.lights.iter().enumerate() {
        let name = if clip.name.trim().is_empty() { format!("{} · licht {}", p.meta.title, i + 1) } else { format!("{} · {}", p.meta.title, clip.name.trim()) };
        let Some(d) = clip_to_drawing(clip, p.bpm, name, stable_id(&p.id, i)) else { continue };
        let key = frames_key(&d.frames);
        if seen.insert(key) {
            out.push(ProjectLight { drawing: d });
        }
    }
    out
}

fn frames_key(frames: &[DrawFrame]) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    for f in frames {
        f.ms.hash(&mut h);
        for c in &f.cells {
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
    for l in &out {
        crate::lights::drawing::register(&l.drawing);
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
        // Een gebeurtenis op een randknop alleen: niets op de pads.
        let edge = LightClip { ticks_per_beat: 96, events: vec![ev(0, 28, 5)], ..Default::default() };
        assert!(clip_to_drawing(&edge, 120.0, "y".into(), 8).is_none());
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
        println!("{} lichten uit {} projecten in {:.1} s", list.len(), projects.len(), t.elapsed().as_secs_f64());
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
