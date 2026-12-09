//! Arrangement-audioclips uit een Live Set plannen: welk stuk van het bronbestand op welk moment
//! klinkt, met Warp (warpmarkers en de tempokaart), cliplus, startpositie, fades en crossfades.
//!
//! Het resultaat is een gewone klank met één vaste snelheid (zoals vroeger, voor clips die
//! precies op hun eigen tempo staan) of een [`ClipRender`] die bij het laden vooraf gerenderd
//! wordt (`audio::warp`). Alleen opgeslagen gegevens uit de Set worden gelezen.
//!
//! Eenheden in de Set: met Warp aan zijn `LoopStart`, `LoopEnd`, `StartRelative` en de
//! `BeatTime` van warpmarkers in tellen van de clip; met Warp uit in seconden van het bestand.
//! `CurrentStart`/`CurrentEnd` en `Time` zijn tellen van het arrangement.

use super::tempo::TempoMap;
use super::xml::Node;
use crate::audio::warp::{ClipRender, MAX_PIECES, MAX_SECONDS, WarpPiece};

/// Korte fade tegen tikken als Ableton een standaardfade op de clipranden zet (aangenomen 4 ms).
pub const DECLICK: f64 = 0.004;
/// Stap waarin een tempo-overgang (lineair in tellen) in rechte stukken wordt verdeeld.
const RAMP_STEP: f64 = 0.125;

/// Uitbreiding aan de randen voor een crossfade (seconden) en de fades die daarbij horen.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Edges {
    pub lead: f64,
    pub tail: f64,
    pub fade_in: Option<f64>,
    pub fade_out: Option<f64>,
}

/// Hoe de clip klinkt.
#[derive(Clone, Debug, PartialEq)]
pub enum ClipSound {
    /// Eén stuk met vaste snelheid: bron vanaf `start` s, `consumed` s lang, `transpose` halve tonen
    /// (de speler verschuift de klank, dus de snelheid verandert mee).
    Plain { start: f64, consumed: f64, transpose: f64 },
    /// Vooraf renderen; `transpose` verschuift het resultaat daarna nog (Warp met behoud van
    /// toonhoogte en een transpositie in de clip).
    Render { clip: ClipRender, transpose: f64 },
}

#[derive(Clone, Debug, PartialEq)]
pub struct Planned {
    pub sound: ClipSound,
    /// Tel van het arrangement waarop de klank begint (eerder dan de clip bij een crossfade).
    pub beat: f64,
    pub notes: Notes,
}

/// Wat er aan deze clip nagebootst of benaderd is (voor het rapport).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Notes {
    /// Warp-modus waarin getijdrekt is (toonhoogte behouden, andere snelheid of transpositie).
    pub stretched: Option<i64>,
    /// Re-Pitch of zonder Warp met een snelheid die binnen de clip wisselt.
    pub varying_rate: bool,
    pub looped: bool,
    pub faded: bool,
    /// Fade met een kromming (Skew/Slope); lineair gespeeld.
    pub curved: bool,
    pub crossfaded: bool,
    pub declicked: bool,
}

pub fn warp_mode_name(mode: i64) -> &'static str {
    match mode {
        0 => "Beats",
        1 => "Tones",
        2 => "Texture",
        3 => "Re-Pitch",
        4 => "Complex",
        5 => "REX",
        6 => "Complex Pro",
        _ => "onbekende modus",
    }
}

/// Positie en lengte van de clip in tellen van het arrangement.
pub fn span(clip: Node<'_>) -> Option<(f64, f64)> {
    let beat = clip.attr("Time")?.trim().parse::<f64>().ok()?;
    let len = clip.val_f64("CurrentEnd")? - clip.val_f64("CurrentStart")?;
    ((-1_000_000.0..=1_000_000.0).contains(&beat) && (0.0..=1_000_000.0).contains(&len) && len > 0.0).then_some((beat, len))
}

/// Lengte van een crossfade naar deze clip vanaf de clip ervoor (seconden), als de clip er een
/// heeft (`Fades/CrossfadeInState` niet 0 en een Fade In). Aangenomen: de overgang ligt
/// symmetrisch rond de clipgrens en heeft de lengte van de Fade In (niet in Ableton nagemeten).
pub fn crossfade(clip: Node<'_>, beat: f64, len: f64, tempo: &TempoMap) -> Option<f64> {
    if clip.val_i64("Fades/CrossfadeInState").unwrap_or(0) == 0 {
        return None;
    }
    let fade = clip.val_f64("Fades/FadeInLength").filter(|f| *f > 0.0)?;
    let secs = if clip.val_bool("IsWarped") == Some(true) { tempo.seconds_at(beat + fade.min(len)) - tempo.seconds_at(beat) } else { fade };
    (secs.is_finite() && secs > 0.0).then_some(secs.min(60.0))
}

/// Warpmarkers als (seconde, tel), oplopend; minstens twee en in beide richtingen stijgend.
fn markers(clip: Node<'_>) -> Option<Vec<(f64, f64)>> {
    let mut m: Vec<(f64, f64)> = clip
        .child("WarpMarkers")?
        .children()
        .filter_map(|m| {
            let s = m.attr("SecTime")?.trim().parse::<f64>().ok()?;
            let b = m.attr("BeatTime")?.trim().parse::<f64>().ok()?;
            (s.is_finite() && b.is_finite()).then_some((s, b))
        })
        .collect();
    m.sort_by(|a, b| a.1.total_cmp(&b.1));
    m.dedup_by(|a, b| (a.1 - b.1).abs() < 1e-9 && (a.0 - b.0).abs() < 1e-9);
    (m.len() >= 2 && m.len() <= MAX_PIECES && m.windows(2).all(|w| w[1].0 > w[0].0 && w[1].1 > w[0].1)).then_some(m)
}

/// Seconde in het bestand op tel `c` van de clip: lineair tussen de markers, daarbuiten met de
/// verhouding van het eerste of laatste stuk.
fn warp_secs(m: &[(f64, f64)], c: f64) -> f64 {
    let i = m.partition_point(|p| p.1 <= c).clamp(1, m.len() - 1);
    let (a, b) = (m[i - 1], m[i]);
    a.0 + (c - a.1) * (b.0 - a.0) / (b.1 - a.1)
}

/// Rondes door de clip: (van, tot, cliptijd bij `van`), in voortgang `u` (tellen met Warp,
/// seconden zonder). Vóór 0 (een crossfade) speelt wat vóór de start ligt; met een lus gaat het
/// na `loop_end` verder bij `loop_start`.
fn passes(u_start: f64, u_end: f64, pos: f64, looping: Option<(f64, f64)>) -> Option<Vec<(f64, f64, f64)>> {
    let mut out = Vec::new();
    if u_start < 0.0 {
        out.push((u_start, u_end.min(0.0), pos + u_start));
    }
    let mut u = 0.0f64;
    match looping {
        None => {
            if u_end > 0.0 {
                out.push((0.0, u_end, pos));
            }
        }
        Some((ls, le)) => {
            let mut c = pos;
            while u < u_end {
                if c >= le - 1e-9 {
                    c = ls;
                }
                let u1 = (u + (le - c)).min(u_end);
                out.push((u, u1, c));
                if out.len() > MAX_PIECES {
                    return None;
                }
                u = u1;
                c = le;
            }
        }
    }
    Some(out)
}

/// Plant één clip op tel `beat` met lengte `len` (tellen van het arrangement, de tempokaart in
/// dezelfde tellen).
pub fn plan(clip: Node<'_>, beat: f64, len: f64, tempo: &TempoMap, edges: Edges) -> Option<Planned> {
    let warped = clip.val_bool("IsWarped") == Some(true);
    let mode = clip.val_i64("WarpMode").unwrap_or(0);
    let pitch = clip.val_f64("PitchCoarse").unwrap_or(0.0) + clip.val_f64("PitchFine").unwrap_or(0.0) / 100.0;
    if !(-49.0..=49.0).contains(&pitch) {
        return None;
    }
    let loop_start = clip.val_f64("Loop/LoopStart")?;
    let loop_end = clip.val_f64("Loop/LoopEnd").unwrap_or(loop_start);
    let pos = loop_start + clip.val_f64("Loop/StartRelative").unwrap_or(0.0);
    let looping = (clip.val_bool("Loop/LoopOn") == Some(true) && loop_end - loop_start > 1e-6).then_some((loop_start, loop_end));
    let (lead, tail) = (edges.lead.max(0.0), edges.tail.max(0.0));
    let t0 = tempo.seconds_at(beat);
    let t_end = tempo.seconds_at(beat + len);
    let length = t_end - t0;
    let total = lead + length + tail;
    if !(length > 0.0 && total.is_finite() && total <= MAX_SECONDS) {
        return None;
    }
    // Re-Pitch: de toonhoogte volgt de snelheid, de clip-transpositie staat in Ableton uit.
    let keep_pitch = warped && mode != 3;
    let mut pieces: Vec<WarpPiece> = Vec::new();
    // Een stuk dat naadloos met dezelfde snelheid doorloopt, voegt niets toe.
    fn push(pieces: &mut Vec<WarpPiece>, at: f64, src: f64, rate: f64) {
        if let Some(last) = pieces.last()
            && (last.rate - rate).abs() < 1e-9
            && (last.src + (at - last.at) * last.rate - src).abs() < 1e-9
        {
            return;
        }
        pieces.push(WarpPiece { at, src, rate });
    }
    if warped {
        let m = markers(clip)?;
        let u_start = tempo.beat_at(t0 - lead) - beat;
        let u_end = tempo.beat_at(t_end + tail) - beat;
        // Tempowissels en overgangen binnen de clip, als tellen van het arrangement.
        let (xa, xb) = (beat + u_start, beat + u_end);
        let mut breaks = Vec::new();
        for w in tempo.points().windows(2) {
            if w[1].beat < xa || w[0].beat > xb {
                continue;
            }
            breaks.extend([w[0].beat, w[1].beat]);
            if (w[1].bpm - w[0].bpm).abs() > 1e-9 && w[1].beat > w[0].beat {
                let mut x = w[0].beat.max(xa);
                while x < w[1].beat.min(xb) {
                    breaks.push(x);
                    x += RAMP_STEP;
                    if breaks.len() > MAX_PIECES {
                        return None;
                    }
                }
            }
        }
        let out_t = |u: f64| tempo.seconds_at(beat + u) - t0 + lead;
        for (u0, u1, c0) in passes(u_start, u_end, pos, looping)? {
            let mut us = vec![u0, u1];
            us.extend(m.iter().map(|&(_, mb)| u0 + (mb - c0)).filter(|u| *u > u0 && *u < u1));
            us.extend(breaks.iter().map(|x| x - beat).filter(|u| *u > u0 && *u < u1));
            us.sort_by(f64::total_cmp);
            us.dedup_by(|a, b| (*a - *b).abs() < 1e-9);
            for w in us.windows(2) {
                let (ta, tb) = (out_t(w[0]), out_t(w[1]));
                if tb - ta < 1e-9 {
                    continue;
                }
                let (sa, sb) = (warp_secs(&m, c0 + (w[0] - u0)), warp_secs(&m, c0 + (w[1] - u0)));
                push(&mut pieces, ta, sa, (sb - sa) / (tb - ta));
            }
            if pieces.len() > MAX_PIECES {
                return None;
            }
        }
    } else {
        // Zonder Warp loopt de clip in seconden van het bestand, sneller of trager door de
        // transpositie (de toonhoogte gaat mee).
        let speed = 2f64.powf(pitch / 12.0);
        for (u0, u1, c0) in passes(-lead * speed, (length + tail) * speed, pos, looping)? {
            if u1 - u0 > 1e-12 {
                push(&mut pieces, lead + u0 / speed, c0, speed);
            }
        }
    }
    let first = pieces.first_mut()?;
    first.at = 0.0;
    if pieces.iter().any(|p| !(p.rate > 0.0 && p.rate <= 64.0 && p.src.is_finite())) {
        return None;
    }

    // Fades: eigen lengte (tellen met Warp, seconden zonder), een crossfade gaat voor.
    let mut notes = Notes { looped: looping.is_some(), ..Notes::default() };
    let own_in = clip.val_f64("Fades/FadeInLength").filter(|f| *f > 0.0).unwrap_or(0.0);
    let own_out = clip.val_f64("Fades/FadeOutLength").filter(|f| *f > 0.0).unwrap_or(0.0);
    let to_secs_in = |l: f64| if warped { tempo.seconds_at(beat + l.min(len)) - t0 } else { l.min(length) };
    let to_secs_out = |l: f64| if warped { t_end - tempo.seconds_at(beat + len - l.min(len)) } else { l.min(length) };
    let mut fade_in = edges.fade_in.unwrap_or_else(|| to_secs_in(own_in));
    let mut fade_out = edges.fade_out.unwrap_or_else(|| to_secs_out(own_out));
    notes.crossfaded = edges.fade_in.is_some() || edges.fade_out.is_some();
    notes.faded = fade_in > 0.0 || fade_out > 0.0;
    let curve = |which: &str| ["Skew", "Slope"].iter().any(|k| clip.val_f64(&format!("Fades/Fade{which}Curve{k}")).is_some_and(|v| v.abs() > 1e-6));
    notes.curved = (own_in > 0.0 && curve("In")) || (own_out > 0.0 && curve("Out"));
    // Standaardfades op de clipranden (of de oude clipfade): een korte fade tegen tikken.
    let legacy = clip.val_bool("Fade") == Some(true);
    if (legacy || clip.val_bool("Fades/IsDefaultFadeIn") == Some(true)) && fade_in < DECLICK && edges.fade_in.is_none() {
        fade_in = DECLICK;
        notes.declicked = true;
    }
    if (legacy || clip.val_bool("Fades/IsDefaultFadeOut") == Some(true)) && fade_out < DECLICK && edges.fade_out.is_none() {
        fade_out = DECLICK;
        notes.declicked = true;
    }
    let (fade_in, fade_out) = (fade_in.clamp(0.0, total), fade_out.clamp(0.0, total));

    let plain = pieces.len() == 1 && lead == 0.0 && tail == 0.0 && fade_in == 0.0 && fade_out == 0.0 && pieces[0].src >= -1e-4;
    let p = pieces[0];
    let sound = if plain && !keep_pitch && (12.0 * p.rate.log2()).abs() <= 49.0 {
        // Zonder Warp of Re-Pitch met één snelheid: transponeren (zoals vroeger).
        Some(ClipSound::Plain { start: p.src.max(0.0), consumed: length * p.rate, transpose: if warped { 12.0 * p.rate.log2() } else { pitch } })
    } else if plain && keep_pitch && pitch == 0.0 && ((p.rate - 1.0) * length).abs() < 0.005 {
        // Zoals vroeger: een warpclip die (binnen 5 ms over de hele clip) op zijn eigen tempo staat.
        Some(ClipSound::Plain { start: p.src.max(0.0), consumed: length, transpose: 0.0 })
    } else {
        None
    };
    // Met behoud van toonhoogte maar zonder echte snelheidsverandering of transpositie: gewoon
    // afspelen (een afwijking onder 0,0001 is minder dan 0,2 cent).
    let keep_pitch = keep_pitch && (pitch != 0.0 || pieces.iter().any(|p| (p.rate - 1.0).abs() >= 1e-4));
    let sound = match sound {
        Some(s) => s,
        None => {
            notes.stretched = keep_pitch.then_some(mode);
            notes.varying_rate = !keep_pitch && pieces.windows(2).any(|w| (w[1].rate - w[0].rate).abs() > 1e-9);
            let render = ClipRender { pieces, length: total, keep_pitch, fade_in, fade_out };
            if !render.is_valid() {
                return None;
            }
            ClipSound::Render { clip: render, transpose: if keep_pitch { pitch } else { 0.0 } }
        }
    };
    let start_beat = if lead > 0.0 { tempo.beat_at(t0 - lead) } else { beat };
    Some(Planned { sound, beat: start_beat, notes })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::project::limits::Limits;
    use crate::project::tempo::TempoPoint;
    use crate::project::xml::Doc;

    fn clip(inner: &str) -> Doc {
        let xml = format!(r#"<AudioClip Time="0"><CurrentStart Value="0"/><CurrentEnd Value="4"/>{inner}</AudioClip>"#);
        Doc::parse(xml.as_bytes(), &Limits::default()).unwrap()
    }

    const ALIGNED_120: &str = r#"<IsWarped Value="true"/><WarpMarkers><WarpMarker SecTime="0" BeatTime="0"/><WarpMarker SecTime="0.5" BeatTime="1"/></WarpMarkers>"#;

    fn render(p: &Planned) -> (&ClipRender, f64) {
        match &p.sound {
            ClipSound::Render { clip, transpose } => (clip, *transpose),
            s => panic!("geen render: {s:?}"),
        }
    }

    #[test]
    fn a_warped_clip_at_its_own_tempo_stays_a_plain_sound() {
        let doc = clip(&format!(r#"<Loop><LoopStart Value="2"/><LoopEnd Value="6"/><StartRelative Value="0"/><LoopOn Value="false"/></Loop>{ALIGNED_120}"#));
        let p = plan(doc.root(), 0.0, 4.0, &TempoMap::constant(120.0), Edges::default()).unwrap();
        assert_eq!(p.sound, ClipSound::Plain { start: 1.0, consumed: 2.0, transpose: 0.0 });
        assert_eq!(p.notes, Notes::default());
    }

    /// Opgenomen op 120, gespeeld op 90: met Beats/Complex blijft de toon en rekt de tijd; met
    /// Re-Pitch zakt de toon.
    #[test]
    fn another_tempo_stretches_or_repitches() {
        let tempo = TempoMap::constant(90.0);
        let loop_ = r#"<Loop><LoopStart Value="0"/><StartRelative Value="0"/></Loop>"#;
        let doc = clip(&format!(r#"{loop_}<WarpMode Value="4"/>{ALIGNED_120}"#));
        let p = plan(doc.root(), 0.0, 4.0, &tempo, Edges::default()).unwrap();
        let (r, transpose) = render(&p);
        assert!(r.keep_pitch && transpose == 0.0);
        assert!((r.length - 4.0 * 60.0 / 90.0).abs() < 1e-9);
        assert_eq!(r.pieces.len(), 1);
        assert!((r.pieces[0].rate - 0.75).abs() < 1e-9);
        assert_eq!(p.notes.stretched, Some(4));
        let doc = clip(&format!(r#"{loop_}<WarpMode Value="3"/><PitchCoarse Value="5"/>{ALIGNED_120}"#));
        let p = plan(doc.root(), 0.0, 4.0, &tempo, Edges::default()).unwrap();
        // Eén vaste snelheid: een gewone klank, een kwart lager (0,75×).
        match p.sound {
            ClipSound::Plain { start, consumed, transpose } => {
                assert_eq!(start, 0.0);
                assert!((consumed - 2.0).abs() < 1e-9);
                assert!((transpose - 12.0 * 0.75f64.log2()).abs() < 1e-9);
            }
            s => panic!("{s:?}"),
        }
        // Transpositie in Complex: tijd blijft, toon verschuift.
        let doc = clip(&format!(r#"{loop_}<WarpMode Value="4"/><PitchCoarse Value="-3"/>{ALIGNED_120}"#));
        let p = plan(doc.root(), 0.0, 4.0, &TempoMap::constant(120.0), Edges::default()).unwrap();
        let (r, transpose) = render(&p);
        assert!(r.keep_pitch && transpose == -3.0 && (r.pieces[0].rate - 1.0).abs() < 1e-9);
    }

    /// Markers met wisselende verhouding: stuk voor stuk een eigen snelheid.
    #[test]
    fn markers_with_changing_ratios_become_pieces() {
        let doc = clip(
            r#"<Loop><LoopStart Value="0"/><StartRelative Value="0"/></Loop><IsWarped Value="true"/><WarpMode Value="0"/>
            <WarpMarkers><WarpMarker SecTime="0" BeatTime="0"/><WarpMarker SecTime="1" BeatTime="2"/><WarpMarker SecTime="1.5" BeatTime="3"/><WarpMarker SecTime="2.5" BeatTime="4"/></WarpMarkers>"#,
        );
        let p = plan(doc.root(), 0.0, 4.0, &TempoMap::constant(120.0), Edges::default()).unwrap();
        let (r, _) = render(&p);
        let rates: Vec<f64> = r.pieces.iter().map(|p| (p.rate * 1e6).round() / 1e6).collect();
        assert_eq!(rates, [1.0, 2.0]);
        assert_eq!(r.pieces[1].at, 1.5);
        assert_eq!(r.pieces[1].src, 1.5);
        assert!(r.keep_pitch);
        assert_eq!(p.notes.stretched, Some(0));
    }

    /// Een tempowissel in het arrangement midden in een warpclip: de clip volgt.
    #[test]
    fn a_warped_clip_follows_the_tempo_map() {
        let tempo = TempoMap::new(&[TempoPoint { beat: 0.0, bpm: 120.0 }, TempoPoint { beat: 2.0, bpm: 120.0 }, TempoPoint { beat: 2.0, bpm: 60.0 }], 120.0);
        let doc = clip(&format!(r#"<Loop><LoopStart Value="0"/><StartRelative Value="0"/></Loop><WarpMode Value="3"/>{ALIGNED_120}"#));
        let p = plan(doc.root(), 0.0, 4.0, &tempo, Edges::default()).unwrap();
        let (r, transpose) = render(&p);
        assert!(!r.keep_pitch && transpose == 0.0);
        // 2 tellen op 120 (1 s) en 2 tellen op 60 (2 s); de bron is 2 s (op 120 opgenomen).
        assert!((r.length - 3.0).abs() < 1e-9);
        assert_eq!(r.pieces.len(), 2);
        assert!((r.pieces[0].rate - 1.0).abs() < 1e-9 && (r.pieces[1].rate - 0.5).abs() < 1e-9);
        assert!((r.pieces[1].at - 1.0).abs() < 1e-9 && (r.pieces[1].src - 1.0).abs() < 1e-9);
        assert!(p.notes.varying_rate);
        // Een overgang (lineair in tellen) wordt in kleine stukken gevolgd, en de bron loopt mee.
        let ramp = TempoMap::new(&[TempoPoint { beat: 0.0, bpm: 120.0 }, TempoPoint { beat: 4.0, bpm: 60.0 }], 120.0);
        let p = plan(doc.root(), 0.0, 4.0, &ramp, Edges::default()).unwrap();
        let (r, _) = render(&p);
        assert!(r.pieces.len() >= 30);
        assert!((r.length - ramp.seconds_at(4.0)).abs() < 1e-9);
        let (lo, hi) = r.source_range();
        assert!(lo.abs() < 1e-9 && (hi - 2.0).abs() < 1e-9, "{lo} {hi}");
    }

    /// Lus aan: vanaf startpositie tot het lus-einde, daarna steeds van lus-begin tot lus-einde.
    #[test]
    fn a_loop_repeats_from_the_start_offset() {
        // Tellen 1..3 als lus, start op tel 2 (StartRelative 1); clip 4 tellen op 120 = 2 s.
        let doc = clip(&format!(r#"<Loop><LoopStart Value="1"/><LoopEnd Value="3"/><StartRelative Value="1"/><LoopOn Value="true"/></Loop>{ALIGNED_120}"#));
        let p = plan(doc.root(), 0.0, 4.0, &TempoMap::constant(120.0), Edges::default()).unwrap();
        assert!(p.notes.looped);
        let (r, _) = render(&p);
        let pieces: Vec<(f64, f64)> = r.pieces.iter().map(|p| (p.at, p.src)).collect();
        assert_eq!(pieces, [(0.0, 1.0), (0.5, 0.5), (1.5, 0.5)]);
        assert!(!r.keep_pitch);
        // Zonder Warp: lus in seconden.
        let doc = clip(r#"<Loop><LoopStart Value="0.25"/><LoopEnd Value="1"/><StartRelative Value="0"/><LoopOn Value="true"/></Loop>"#);
        let p = plan(doc.root(), 0.0, 4.0, &TempoMap::constant(120.0), Edges::default()).unwrap();
        let (r, _) = render(&p);
        let pieces: Vec<(f64, f64)> = r.pieces.iter().map(|p| (p.at, p.src)).collect();
        assert_eq!(pieces, [(0.0, 0.25), (0.75, 0.25), (1.5, 0.25)]);
        assert_eq!(r.length, 2.0);
    }

    #[test]
    fn fades_crossfades_and_declick() {
        let fades = |inner: &str| format!(r#"<Loop><LoopStart Value="0"/><StartRelative Value="0"/></Loop>{ALIGNED_120}<Fades>{inner}</Fades>"#);
        // Fade In 1 tel en Fade Out een halve tel (Warp aan: tellen, op 120 = 0,5 s en 0,25 s).
        let doc = clip(&fades(r#"<FadeInLength Value="1"/><FadeOutLength Value="0.5"/><FadeInCurveSlope Value="0.5"/>"#));
        let p = plan(doc.root(), 0.0, 4.0, &TempoMap::constant(120.0), Edges::default()).unwrap();
        let (r, _) = render(&p);
        assert!((r.fade_in - 0.5).abs() < 1e-9 && (r.fade_out - 0.25).abs() < 1e-9);
        assert!(p.notes.faded && p.notes.curved && !p.notes.declicked);
        // Standaardfades op de randen: 4 ms.
        let doc = clip(&fades(r#"<FadeInLength Value="0"/><IsDefaultFadeIn Value="true"/><IsDefaultFadeOut Value="true"/>"#));
        let p = plan(doc.root(), 0.0, 4.0, &TempoMap::constant(120.0), Edges::default()).unwrap();
        let (r, _) = render(&p);
        assert!(r.fade_in == DECLICK && r.fade_out == DECLICK && p.notes.declicked);
        // Crossfade: de klank begint een halve overgang eerder, met de fade over de hele overgang.
        let doc = clip(&fades(r#"<FadeInLength Value="0.5"/><CrossfadeInState Value="1"/>"#));
        let tempo = TempoMap::constant(120.0);
        let xf = crossfade(doc.root(), 8.0, 4.0, &tempo).unwrap();
        assert!((xf - 0.25).abs() < 1e-9);
        let edges = Edges { lead: xf / 2.0, fade_in: Some(xf), ..Edges::default() };
        let p = plan(doc.root(), 8.0, 4.0, &tempo, edges).unwrap();
        assert!((p.beat - 7.75).abs() < 1e-9);
        let (r, _) = render(&p);
        assert!((r.length - 2.125).abs() < 1e-9 && (r.fade_in - 0.25).abs() < 1e-9);
        // De bron vóór de clipstart (hier vóór het bestand) klinkt als stilte.
        assert!((r.pieces[0].src + 0.125).abs() < 1e-9);
        assert!(p.notes.crossfaded);
        // Zonder crossfadevlag geen crossfade.
        let doc = clip(&fades(r#"<FadeInLength Value="0.5"/><CrossfadeInState Value="0"/>"#));
        assert!(crossfade(doc.root(), 8.0, 4.0, &tempo).is_none());
    }

    #[test]
    fn broken_markers_and_extreme_transpositions_are_refused() {
        let loop_ = r#"<Loop><LoopStart Value="0"/><StartRelative Value="0"/></Loop>"#;
        let backwards = r#"<IsWarped Value="true"/><WarpMarkers><WarpMarker SecTime="1" BeatTime="0"/><WarpMarker SecTime="0.5" BeatTime="1"/></WarpMarkers>"#;
        let one = r#"<IsWarped Value="true"/><WarpMarkers><WarpMarker SecTime="0" BeatTime="0"/></WarpMarkers>"#;
        for inner in [backwards, one] {
            let doc = clip(&format!("{loop_}{inner}"));
            assert!(plan(doc.root(), 0.0, 4.0, &TempoMap::constant(120.0), Edges::default()).is_none(), "{inner}");
        }
        let doc = clip(&format!(r#"{loop_}<PitchCoarse Value="60"/>"#));
        assert!(plan(doc.root(), 0.0, 4.0, &TempoMap::constant(120.0), Edges::default()).is_none());
    }
}
