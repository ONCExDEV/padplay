//! Drumkit: een vaste zone op de Launchpad (bv. 4×4 linksonder) met drumklanken uit het liedje
//! zelf of eigen samples, zoals profs dat doen in hun covers.

use crate::analysis::stems::{DrumHit, DrumKind};
use crate::device::{Pad, Rgb};
use crate::lights::{Direction, LightFx, Palette, Shape};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// Waar de drums op de grid staan.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub enum Zone {
    #[default]
    BottomLeft,
    BottomRight,
    LeftHalf,
    RightHalf,
}

impl Zone {
    pub const ALL: [Zone; 4] = [Zone::BottomLeft, Zone::BottomRight, Zone::LeftHalf, Zone::RightHalf];

    pub fn name(self) -> &'static str {
        match self {
            Zone::BottomLeft => "Linksonder (4×4)",
            Zone::BottomRight => "Rechtsonder (4×4)",
            Zone::LeftHalf => "Linkerhelft (4×8)",
            Zone::RightHalf => "Rechterhelft (4×8)",
        }
    }

    /// (eerste kolom, eerste rij van boven, breedte, hoogte)
    fn rect(self) -> (u8, u8, u8, u8) {
        match self {
            Zone::BottomLeft => (0, 4, 4, 4),
            Zone::BottomRight => (4, 4, 4, 4),
            Zone::LeftHalf => (0, 0, 4, 8),
            Zone::RightHalf => (4, 0, 4, 8),
        }
    }

    pub fn contains(self, pad: Pad) -> bool {
        let Some((c, r)) = pad.grid_pos() else { return false };
        let (x, y, w, h) = self.rect();
        c >= x && c < x + w && r >= y && r < y + h
    }

    /// Hoeveel klanken per soort er passen (één of twee rijen per soort).
    pub fn per_kind(self) -> usize {
        let (_, _, w, h) = self.rect();
        (w as usize) * (h as usize / 4)
    }

    /// Pads voor soort `kind`, variant `v`: kicks onderaan, daarboven snares, hi-hats, overig.
    pub fn pad_for(self, kind: DrumKind, v: usize) -> Option<Pad> {
        let (x, y, w, h) = self.rect();
        let rows_per_kind = (h / 4).max(1) as usize;
        if v >= w as usize * rows_per_kind {
            return None;
        }
        let row_from_bottom = kind.index() * rows_per_kind + v / w as usize;
        let row = y as usize + h as usize - 1 - row_from_bottom;
        Some(Pad::grid(x + (v % w as usize) as u8, row as u8))
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum KitSource {
    /// Stukje uit het drumdeel van het liedje (seconden).
    Stem { start: f64, end: f64 },
    /// Eigen geluidsbestand.
    File { path: PathBuf },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct KitPad {
    pub pad: Pad,
    pub name: String,
    pub kind: DrumKind,
    pub source: KitSource,
    pub color: Rgb,
    pub lights: Vec<LightFx>,
    /// 0..1.5
    pub gain: f32,
}

impl Default for KitPad {
    fn default() -> Self {
        Self {
            pad: Pad::grid(0, 7),
            name: String::new(),
            kind: DrumKind::Perc,
            source: KitSource::Stem { start: 0.0, end: 0.1 },
            color: Rgb::WHITE,
            lights: Vec::new(),
            gain: 1.0,
        }
    }
}

/// Een drumklap in het liedje die op een kitpad gespeeld wordt.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct KitHit {
    pub time: f64,
    /// Index in `Kit::pads`.
    pub pad: usize,
    pub strength: f32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Kit {
    pub zone: Zone,
    /// De stukjes van het liedje spelen zonder drums (melodie-deel), zodat jij de drums speelt.
    pub melody_only: bool,
    pub pads: Vec<KitPad>,
    pub hits: Vec<KitHit>,
    /// Drumklappen ook aanwijzen tijdens het spelen.
    pub guide_hits: bool,
    /// De computer speelt de drums mee (jij alleen de melodie).
    pub auto_drums: bool,
}

impl Default for Kit {
    fn default() -> Self {
        Self { zone: Zone::BottomLeft, melody_only: true, pads: Vec::new(), hits: Vec::new(), guide_hits: true, auto_drums: false }
    }
}

impl Kit {
    pub fn pad_at(&self, pad: Pad) -> Option<usize> {
        self.pads.iter().position(|k| k.pad == pad)
    }

    /// Choke-groep: hi-hats stoppen elkaar, andere drums klinken uit.
    pub fn choke_group(kind: DrumKind) -> Option<u8> {
        (kind == DrumKind::HiHat).then_some(crate::audio::engine::GROUP_DRUM_KIND + kind.index() as u8)
    }
}

/// Standaardkleur per soort drum.
pub fn kind_color(kind: DrumKind) -> Rgb {
    match kind {
        DrumKind::Kick => Rgb::new(255, 40, 40),
        DrumKind::Snare => Rgb::new(255, 170, 0),
        DrumKind::HiHat => Rgb::new(0, 200, 255),
        DrumKind::Perc => Rgb::new(170, 80, 255),
    }
}

/// Standaard lichteffect per soort drum.
pub fn kind_lights(kind: DrumKind, color: Rgb) -> Vec<LightFx> {
    match kind {
        DrumKind::Kick => vec![LightFx { size: 1.4, ..LightFx::new(Shape::Ripple, color) }],
        DrumKind::Snare => vec![LightFx::new(Shape::Plus, color)],
        DrumKind::HiHat => vec![LightFx { size: 0.6, speed: 1.8, ..LightFx::new(Shape::Glow, color) }],
        DrumKind::Perc => vec![LightFx { direction: Direction::Auto, palette: Palette::Gradient, color2: Rgb::WHITE, ..LightFx::new(Shape::Sparkle, color) }],
    }
}

/// Maak een kit uit herkende drumklappen: per soort een paar varianten (op klankkleur gesorteerd),
/// elk met een zo schoon mogelijk voorbeeld uit het liedje.
pub fn build_kit(hits: &[DrumHit], zone: Zone, duration: f64) -> Kit {
    let per_kind = zone.per_kind();
    let mut pads: Vec<KitPad> = Vec::new();
    let mut hit_pad: Vec<Option<usize>> = vec![None; hits.len()];
    for kind in DrumKind::ALL {
        let mut idx: Vec<usize> = (0..hits.len()).filter(|&i| hits[i].kind == kind && hits[i].strength > 0.12).collect();
        if idx.is_empty() {
            continue;
        }
        idx.sort_by(|&a, &b| hits[a].centroid.total_cmp(&hits[b].centroid));
        // Aantal varianten: genoeg voorbeelden per variant, max wat in de zone past.
        let variants = idx.len().div_ceil(10).clamp(1, per_kind);
        for v in 0..variants {
            let lo = v * idx.len() / variants;
            let hi = ((v + 1) * idx.len() / variants).max(lo + 1);
            let group = &idx[lo..hi.min(idx.len())];
            // Beste voorbeeld: hard, en met genoeg ruimte tot de volgende klap.
            let gap_after = |i: usize| -> f64 {
                let t = hits[i].time;
                hits.iter().map(|h| h.time).filter(|&x| x > t + 0.01).fold(duration, f64::min) - t
            };
            let best = group
                .iter()
                .copied()
                .max_by(|&a, &b| {
                    let score = |i: usize| hits[i].strength as f64 * gap_after(i).min(kind.length()) / kind.length();
                    score(a).total_cmp(&score(b))
                })
                .unwrap_or(group[0]);
            let start = (hits[best].time - 0.006).max(0.0);
            let len = (gap_after(best) - 0.012).clamp(0.06, kind.length());
            let Some(pad) = zone.pad_for(kind, v) else { continue };
            let color = kind_color(kind).lerp(Rgb::WHITE, v as f32 * 0.12);
            let name = if variants > 1 { format!("{} {}", kind.name(), v + 1) } else { kind.name().to_string() };
            let k = pads.len();
            pads.push(KitPad { pad, name, kind, source: KitSource::Stem { start, end: (start + len).min(duration) }, color, lights: kind_lights(kind, color), gain: 1.0 });
            for &i in group {
                hit_pad[i] = Some(k);
            }
        }
    }
    let hits = hits
        .iter()
        .zip(&hit_pad)
        .filter_map(|(h, p)| p.map(|pad| KitHit { time: h.time, pad, strength: h.strength }))
        .collect();
    Kit { zone, pads, hits, ..Default::default() }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hit(time: f64, kind: DrumKind, centroid: f32) -> DrumHit {
        DrumHit { time, kind, strength: 0.8, centroid }
    }

    #[test]
    fn zone_layout() {
        let z = Zone::BottomLeft;
        assert_eq!(z.pad_for(DrumKind::Kick, 0), Some(Pad::grid(0, 7)));
        assert_eq!(z.pad_for(DrumKind::Snare, 3), Some(Pad::grid(3, 6)));
        assert_eq!(z.pad_for(DrumKind::Perc, 0), Some(Pad::grid(0, 4)));
        assert_eq!(z.pad_for(DrumKind::Kick, 4), None);
        assert!(z.contains(Pad::grid(3, 4)) && !z.contains(Pad::grid(4, 4)) && !z.contains(Pad::grid(0, 3)));
        let h = Zone::RightHalf;
        assert_eq!(h.per_kind(), 8);
        assert_eq!(h.pad_for(DrumKind::Kick, 4), Some(Pad::grid(4, 6)));
        assert_eq!(h.pad_for(DrumKind::Perc, 7), Some(Pad::grid(7, 0)));
    }

    #[test]
    fn kit_from_hits() {
        let mut hits = Vec::new();
        for i in 0..40 {
            let t = i as f64 * 0.5;
            hits.push(hit(t, DrumKind::Kick, 120.0 + (i % 3) as f32 * 20.0));
            hits.push(hit(t + 0.25, DrumKind::HiHat, 8000.0));
            if i % 2 == 1 {
                hits.push(hit(t, DrumKind::Snare, 2500.0));
            }
        }
        hits.sort_by(|a, b| a.time.total_cmp(&b.time));
        let kit = build_kit(&hits, Zone::BottomLeft, 21.0);
        assert!(kit.pads.iter().any(|p| p.kind == DrumKind::Kick));
        assert!(kit.pads.iter().any(|p| p.kind == DrumKind::HiHat));
        assert!(kit.pads.len() <= 16);
        for p in &kit.pads {
            assert!(Zone::BottomLeft.contains(p.pad));
            let KitSource::Stem { start, end } = p.source else { panic!() };
            assert!(end > start && end - start <= p.kind.length() + 1e-9);
        }
        assert_eq!(kit.hits.len(), hits.len());
        // Geen twee pads op dezelfde plek.
        for (i, a) in kit.pads.iter().enumerate() {
            assert!(kit.pads[i + 1..].iter().all(|b| b.pad != a.pad));
        }
    }
}
