//! Drumkit: een vaste zone op de Launchpad (bv. 4×4 linksonder) met drumklanken uit het liedje
//! zelf of eigen samples, zoals profs dat doen in hun covers.

use crate::analysis::stems::{DrumHit, DrumKind};
pub use crate::audio::drums::DrumSound;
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

    /// Aantal pads in de zone.
    #[cfg(test)]
    pub fn size(self) -> usize {
        let (_, _, w, h) = self.rect();
        w as usize * h as usize
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum KitSource {
    /// Stukje uit het drumdeel van het liedje (seconden).
    Stem { start: f64, end: f64 },
    /// Eigen geluidsbestand.
    File { path: PathBuf },
    /// Ingebouwde klank: `tune` in halve tonen, `decay` 1 = normaal.
    Synth {
        sound: DrumSound,
        #[serde(default)]
        tune: f32,
        #[serde(default = "one")]
        decay: f32,
    },
}

fn one() -> f32 {
    1.0
}

impl KitSource {
    pub fn synth(sound: DrumSound) -> Self {
        KitSource::Synth { sound, tune: 0.0, decay: 1.0 }
    }

    /// Speelt de app dit geluid uit een eigen buffer (en niet uit het liedje)?
    pub fn own_buffer(&self) -> bool {
        !matches!(self, KitSource::Stem { .. })
    }
}

/// Standaardindeling van de ingebouwde klanken, rij voor rij van onder naar boven
/// (zoals de pads van een drumcomputer: kick, snare en hi-hats onder je vingers).
const LAYOUT: [[(DrumSound, f32); 4]; 8] = {
    use DrumSound::*;
    [
        [(Kick, 0.0), (Snare, 0.0), (HatClosed, 0.0), (HatOpen, 0.0)],
        [(Kick808, 0.0), (Clap, 0.0), (HatPedal, 0.0), (Shaker, 0.0)],
        [(TomLow, 0.0), (TomMid, 0.0), (TomHigh, 0.0), (Rim, 0.0)],
        [(Crash, 0.0), (Ride, 0.0), (Cowbell, 0.0), (Snap, 0.0)],
        [(KickHard, 0.0), (SnareTight, 0.0), (Tambourine, 0.0), (Clave, 0.0)],
        [(Conga, -5.0), (Conga, 0.0), (Conga, 7.0), (Zap, 0.0)],
        [(Kick808, -5.0), (Clap, -3.0), (HatClosed, 3.0), (Crash, -3.0)],
        [(TomLow, -5.0), (Snare, -4.0), (Ride, 2.0), (Cowbell, -5.0)],
    ]
};

/// Welke klank uit de standaardindeling de klappen van een soort uit het liedje speelt.
pub fn main_sound(kind: DrumKind) -> DrumSound {
    match kind {
        DrumKind::Kick => DrumSound::Kick,
        DrumKind::Snare => DrumSound::Snare,
        DrumKind::HiHat => DrumSound::HatClosed,
        DrumKind::Perc => DrumSound::Rim,
    }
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
        Self { pad: Pad::grid(0, 7), name: String::new(), kind: DrumKind::Perc, source: KitSource::Stem { start: 0.0, end: 0.1 }, color: Rgb::WHITE, lights: Vec::new(), gain: 1.0 }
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

    /// Moet het liedje gescheiden worden (melodie zonder drums, of een pad uit het drumdeel)?
    pub fn needs_stems(&self) -> bool {
        self.melody_only || self.pads.iter().any(|p| !p.source.own_buffer())
    }
}

impl KitPad {
    /// Choke-groep: hi-hats stoppen elkaar (een dichte hi-hat kapt de open af), andere drums klinken uit.
    pub fn choke_group(&self) -> Option<u8> {
        let hat = match &self.source {
            KitSource::Synth { sound, .. } => sound.chokes_hats(),
            _ => self.kind == DrumKind::HiHat,
        };
        hat.then_some(crate::audio::engine::GROUP_DRUM_KIND + DrumKind::HiHat.index() as u8)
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

/// Naam van een ingebouwde klank, met de stemming erbij als die afwijkt.
pub fn synth_name(sound: DrumSound, tune: f32) -> String {
    if tune.abs() < 0.05 { sound.name().to_string() } else { format!("{} {:+.0}", sound.name(), tune) }
}

/// Maak een kit die de hele zone vult met ingebouwde klanken (altijd schoon, geen download nodig).
/// Herkende klappen uit het liedje (`hits`, mag leeg zijn) worden alleen gebruikt om aan te wijzen
/// wanneer je welke pad speelt.
pub fn build_kit(hits: &[DrumHit], zone: Zone) -> Kit {
    let (x, y, w, h) = zone.rect();
    let mut pads: Vec<KitPad> = Vec::new();
    for (r, row) in LAYOUT.iter().enumerate().take(h as usize) {
        for (c, &(sound, tune)) in row.iter().enumerate().take(w as usize) {
            let pad = Pad::grid(x + c as u8, y + h - 1 - r as u8);
            let kind = sound.kind();
            let color = kind_color(kind).lerp(Rgb::WHITE, (r % 4) as f32 * 0.1);
            pads.push(KitPad { pad, name: synth_name(sound, tune), kind, source: KitSource::Synth { sound, tune, decay: 1.0 }, color, lights: kind_lights(kind, color), gain: 1.0 });
        }
    }
    let hits = guide_hits(hits, &pads);
    Kit { zone, pads, hits, ..Default::default() }
}

/// Klappen uit het liedje koppelen aan de pads die ze het best spelen: eerst de hoofdklank van die
/// soort (kick, snare, dichte hi-hat), anders de eerste pad van die soort. Losse "percussie" uit de
/// herkenning is vaak ruis (stemmen, gitaar) en wijzen we niet aan.
pub fn guide_hits(hits: &[DrumHit], pads: &[KitPad]) -> Vec<KitHit> {
    let pad_for = |kind: DrumKind| -> Option<usize> {
        pads.iter().position(|p| matches!(p.source, KitSource::Synth { sound, tune, .. } if sound == main_sound(kind) && tune.abs() < 0.05)).or_else(|| pads.iter().position(|p| p.kind == kind))
    };
    let lookup: Vec<Option<usize>> = DrumKind::ALL.iter().map(|&k| pad_for(k)).collect();
    hits.iter().filter(|h| h.strength > 0.12 && h.kind != DrumKind::Perc).filter_map(|h| Some(KitHit { time: h.time, pad: lookup[h.kind.index()]?, strength: h.strength })).collect()
}

/// Alle pads van de kit een klap uit het liedje zelf geven. Pads van dezelfde soort krijgen elk een
/// andere klap. Komt een soort niet voor, dan houdt die pad zijn klank. Geeft hoeveel er lukten.
pub fn sounds_from_song(kit: &mut Kit, hits: &[DrumHit], duration: f64) -> usize {
    let mut n = 0;
    for kind in DrumKind::ALL {
        let best = crate::analysis::stems::best_hits(hits, kind, 8);
        if best.is_empty() {
            continue;
        }
        for (i, p) in kit.pads.iter_mut().filter(|p| p.kind == kind).enumerate() {
            let (start, end) = crate::samples::hit_range(hits, &best[i % best.len()], duration);
            p.source = KitSource::Stem { start, end };
            n += 1;
        }
    }
    n
}

/// Terug naar de ingebouwde klanken.
pub fn built_in_sounds(kit: &mut Kit) {
    let fresh = build_kit(&[], kit.zone);
    for (i, p) in kit.pads.iter_mut().enumerate() {
        if matches!(p.source, KitSource::Stem { .. }) {
            p.source = fresh.pads.get(i).filter(|f| f.kind == p.kind).map_or_else(|| KitSource::synth(main_sound(p.kind)), |f| f.source.clone());
        }
    }
}

/// Het schoonste voorbeeld van een soort klap in het (gescheiden) drumdeel: hard, en met zoveel
/// mogelijk ruimte tot de volgende klap. Geeft (begin, eind) in seconden.
pub fn song_sample(hits: &[DrumHit], kind: DrumKind, duration: f64) -> Option<(f64, f64)> {
    let gap_after = |t: f64| -> f64 { hits.iter().map(|h| h.time).filter(|&x| x > t + 0.01).fold(duration, f64::min) - t };
    let score = |h: &DrumHit| h.strength as f64 * gap_after(h.time).min(kind.length()) / kind.length();
    let best = hits.iter().filter(|h| h.kind == kind && h.strength > 0.12).max_by(|a, b| score(a).total_cmp(&score(b)))?;
    let start = (best.time - 0.006).max(0.0);
    let len = (gap_after(best.time) - 0.012).clamp(0.06, kind.length());
    Some((start, (start + len).min(duration)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hit(time: f64, kind: DrumKind, centroid: f32) -> DrumHit {
        DrumHit { time, kind, strength: 0.8, centroid }
    }

    #[test]
    fn a_kit_can_take_its_sounds_from_the_song_and_go_back() {
        let hits: Vec<DrumHit> = (0..16).map(|i| hit(f64::from(i) * 0.5, if i % 2 == 0 { DrumKind::Kick } else { DrumKind::Snare }, 100.0)).collect();
        let mut kit = build_kit(&[], Zone::default());
        let before = kit.clone();
        let want = kit.pads.iter().filter(|p| matches!(p.kind, DrumKind::Kick | DrumKind::Snare)).count();
        assert!(want >= 2);
        assert_eq!(sounds_from_song(&mut kit, &hits, 8.0), want);
        for p in &kit.pads {
            match p.source {
                KitSource::Stem { start, end } => assert!(end > start && end <= 8.0),
                _ => assert!(!matches!(p.kind, DrumKind::Kick | DrumKind::Snare)),
            }
        }
        built_in_sounds(&mut kit);
        assert_eq!(kit.pads, before.pads);
    }

    #[test]
    fn zone_layout() {
        let z = Zone::BottomLeft;
        assert!(z.contains(Pad::grid(3, 4)) && !z.contains(Pad::grid(4, 4)) && !z.contains(Pad::grid(0, 3)));
        assert_eq!(z.size(), 16);
        assert_eq!(Zone::RightHalf.size(), 32);
        // Kick linksonder, snare ernaast, net als op een drumcomputer.
        let kit = build_kit(&[], z);
        assert_eq!(kit.pads[kit.pad_at(Pad::grid(0, 7)).unwrap()].name, "Kick");
        assert_eq!(kit.pads[kit.pad_at(Pad::grid(1, 7)).unwrap()].kind, DrumKind::Snare);
        let half = build_kit(&[], Zone::RightHalf);
        assert_eq!(half.pads.len(), 32);
        assert!(half.pads.iter().all(|p| Zone::RightHalf.contains(p.pad)));
    }

    #[test]
    fn kit_fills_zone_and_points_out_song_hits() {
        let mut hits = Vec::new();
        for i in 0..40 {
            let t = i as f64 * 0.5;
            hits.push(hit(t, DrumKind::Kick, 120.0 + (i % 3) as f32 * 20.0));
            hits.push(hit(t + 0.25, DrumKind::HiHat, 8000.0));
            hits.push(hit(t + 0.1, DrumKind::Perc, 900.0));
            if i % 2 == 1 {
                hits.push(hit(t, DrumKind::Snare, 2500.0));
            }
        }
        hits.sort_by(|a, b| a.time.total_cmp(&b.time));
        let kit = build_kit(&hits, Zone::BottomLeft);
        assert_eq!(kit.pads.len(), 16);
        for p in &kit.pads {
            assert!(Zone::BottomLeft.contains(p.pad));
            assert!(p.source.own_buffer());
        }
        // Geen twee pads op dezelfde plek.
        for (i, a) in kit.pads.iter().enumerate() {
            assert!(kit.pads[i + 1..].iter().all(|b| b.pad != a.pad));
        }
        // Kick, snare en hi-hat worden aangewezen op hun hoofdpad; losse "percussie" niet.
        assert_eq!(kit.hits.len(), 40 + 40 + 20);
        let names: std::collections::HashSet<&str> = kit.hits.iter().map(|h| kit.pads[h.pad].name.as_str()).collect();
        assert_eq!(names, ["Kick", "Snare", "Hi-hat dicht"].into_iter().collect());
        // Het beste voorbeeld uit het liedje is kort genoeg voor zijn soort.
        let (a, b) = song_sample(&hits, DrumKind::Kick, 21.0).unwrap();
        assert!(b > a && b - a <= DrumKind::Kick.length() + 1e-9);
    }

    #[test]
    fn open_hat_is_cut_by_closed_hat_only() {
        let kit = build_kit(&[], Zone::BottomLeft);
        let by = |n: &str| kit.pads.iter().find(|p| p.name == n).unwrap().choke_group();
        assert!(by("Hi-hat open").is_some());
        assert_eq!(by("Hi-hat open"), by("Hi-hat dicht"));
        assert_eq!(by("Shaker"), None);
        assert_eq!(by("Kick"), None);
    }
}
