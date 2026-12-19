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
    /// Geen vaste zone: elke drum staat op de pad die je zelf koos.
    Free,
}

impl Zone {
    pub const ALL: [Zone; 4] = [Zone::BottomLeft, Zone::BottomRight, Zone::LeftHalf, Zone::RightHalf];

    pub fn name(self) -> &'static str {
        match self {
            Zone::BottomLeft => "Linksonder (4×4)",
            Zone::BottomRight => "Rechtsonder (4×4)",
            Zone::LeftHalf => "Linkerhelft (4×8)",
            Zone::RightHalf => "Rechterhelft (4×8)",
            Zone::Free => "Zelf gekozen",
        }
    }

    /// (eerste kolom, eerste rij van boven, breedte, hoogte)
    fn rect(self) -> (u8, u8, u8, u8) {
        match self {
            Zone::BottomLeft => (0, 4, 4, 4),
            Zone::BottomRight => (4, 4, 4, 4),
            Zone::LeftHalf => (0, 0, 4, 8),
            Zone::RightHalf => (4, 0, 4, 8),
            Zone::Free => (0, 0, 0, 0),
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
    /// Zelf opgenomen of neergezet: wanneer je echt drukte. None = in het liedje gevonden.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub raw: Option<f64>,
}

impl KitHit {
    /// Hoe hard hij klinkt als PadPlay hem speelt.
    pub fn velocity(&self) -> f32 {
        if self.raw.is_some() { self.strength.clamp(0.2, 1.0) } else { 0.9 }
    }
}

/// Een drukpad van het liedje die plaats maakte voor een drum: gaat die drum weg, dan mag hij terug.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Moved {
    pub page: u8,
    pub from: Pad,
    pub to: (u8, Pad),
}

/// Zo ver (s) mag je naast een echte drumslag zitten om er bij het rechtzetten op te komen.
const SNAP: f64 = 0.12;
/// Twee slagen op dezelfde drum liggen minstens zo ver uit elkaar.
const HIT_GAP: f64 = 0.04;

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
    /// De drums waar geen pad voor is (bv. de hi-hat) blijven in het liedje klinken.
    pub rest: bool,
    /// Opgenomen slagen rechtzetten: op de echte drumslagen van het liedje.
    pub snap: bool,
    /// Pads van het liedje die plaats maakten.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub moved: Vec<Moved>,
}

impl Default for Kit {
    fn default() -> Self {
        Self { zone: Zone::BottomLeft, melody_only: true, pads: Vec::new(), hits: Vec::new(), guide_hits: true, auto_drums: false, rest: false, snap: true, moved: Vec::new() }
    }
}

impl Kit {
    pub fn pad_at(&self, pad: Pad) -> Option<usize> {
        self.pads.iter().position(|k| k.pad == pad)
    }

    /// Hoort deze pad bij de drums (en dus niet bij het liedje)?
    pub fn covers(&self, pad: Pad) -> bool {
        if self.zone == Zone::Free { self.pad_at(pad).is_some() } else { self.zone.contains(pad) }
    }

    /// Soorten drums die jij speelt.
    pub fn mine(&self) -> Vec<DrumKind> {
        DrumKind::ALL.into_iter().filter(|k| self.pads.iter().any(|p| p.kind == *k)).collect()
    }

    /// De soorten die uit het liedje weg moeten terwijl de andere drums blijven klinken. None = alle
    /// drums blijven weg.
    pub fn keeps_rest(&self) -> Option<Vec<DrumKind>> {
        (self.melody_only && self.rest).then(|| self.mine())
    }

    /// Een drum erbij op `pad`, met de klappen die in het liedje gevonden zijn. De klank komt uit
    /// het liedje als daar een goed voorbeeld van is.
    pub fn add_drum(&mut self, kind: DrumKind, pad: Pad, found: &[DrumHit], duration: f64) -> usize {
        let color = kind_color(kind);
        let nr = self.pads.iter().filter(|p| p.kind == kind).count();
        let name = if nr == 0 { kind.name().to_string() } else { format!("{} {}", kind.name(), nr + 1) };
        let best = crate::analysis::stems::best_hits(found, kind, nr + 1);
        let source = match best.get(nr).or(best.last()) {
            Some(h) => {
                let (start, end) = crate::samples::hit_range(found, h, duration);
                KitSource::Stem { start, end }
            }
            None => KitSource::synth(main_sound(kind)),
        };
        self.pads.push(KitPad { pad, name, kind, source, color, lights: kind_lights(kind, color), gain: 1.0 });
        let k = self.pads.len() - 1;
        if nr == 0 {
            self.back_to_found(k, found, (0.0, duration));
        }
        k
    }

    /// Een drum weg, met zijn klappen.
    pub fn remove_drum(&mut self, k: usize) {
        if k >= self.pads.len() {
            return;
        }
        self.pads.remove(k);
        self.hits.retain(|h| h.pad != k);
        for h in self.hits.iter_mut().filter(|h| h.pad > k) {
            h.pad -= 1;
        }
    }

    /// Drum `k` in dit stuk weer zoals hij in het liedje gevonden is.
    pub fn back_to_found(&mut self, k: usize, found: &[DrumHit], (from, to): (f64, f64)) {
        let Some(kind) = self.pads.get(k).map(|p| p.kind) else { return };
        let inside = |t: f64| t >= from - 0.01 && t < to;
        self.hits.retain(|h| h.pad != k || !inside(h.time));
        self.hits.extend(found.iter().filter(|h| h.kind == kind && h.strength > 0.12 && inside(h.time)).map(|h| KitHit { time: h.time, pad: k, strength: h.strength, raw: None }));
        self.sort_hits();
    }

    fn sort_hits(&mut self) {
        self.hits.sort_by(|a, b| a.time.total_cmp(&b.time));
    }

    /// Nieuw gespeelde slagen (songtijd, pad, hoe hard) in het stuk `from..to`. Per drum: wat er in
    /// het liedje gevonden was maakt in het hele stuk plaats, en je eigen eerdere slagen alleen waar
    /// je er nu overheen speelde.
    pub fn record(&mut self, played: &[(f64, usize, f32)], (from, to): (f64, f64)) -> usize {
        let mut added = 0;
        for k in 0..self.pads.len() {
            let mut mine: Vec<(f64, f32)> = played.iter().filter(|p| p.1 == k).map(|p| (p.0, p.2)).collect();
            mine.sort_by(|a, b| a.0.total_cmp(&b.0));
            mine.dedup_by(|b, a| b.0 - a.0 < HIT_GAP);
            let (Some(first), Some(last)) = (mine.first().map(|m| m.0), mine.last().map(|m| m.0)) else { continue };
            self.hits.retain(|h| {
                h.pad != k
                    || match h.raw {
                        None => h.time < from - 0.01 || h.time >= to,
                        Some(raw) => raw < first - SNAP || raw > last + SNAP,
                    }
            });
            added += mine.len();
            self.hits.extend(mine.iter().map(|&(t, strength)| KitHit { time: t, pad: k, strength, raw: Some(t) }));
        }
        self.sort_hits();
        added
    }

    /// Eigen slagen op hun plek leggen: rechtgezet op de echte drumslag die het dichtstbij is (elke
    /// slag hoort bij hooguit één), anders op een kwart tel. Met `snap` uit precies waar je drukte.
    pub fn settle(&mut self, found: &[DrumHit], a: &crate::analysis::Analysis) {
        for k in 0..self.pads.len() {
            let kind = self.pads[k].kind;
            let mine: Vec<(usize, f64)> = self.hits.iter().enumerate().filter(|(_, h)| h.pad == k).filter_map(|(i, h)| Some((i, h.raw?))).collect();
            let mut place: Vec<Option<f64>> = vec![None; mine.len()];
            if self.snap {
                let real: Vec<f64> = found.iter().filter(|h| h.kind == kind).map(|h| h.time).collect();
                let mut pairs: Vec<(f64, usize, usize)> = Vec::new();
                for (m, &(_, raw)) in mine.iter().enumerate() {
                    let lo = real.partition_point(|t| *t < raw - SNAP);
                    pairs.extend(real.iter().enumerate().skip(lo).take_while(|(_, t)| **t <= raw + SNAP).map(|(r, t)| ((t - raw).abs(), m, r)));
                }
                pairs.sort_by(|x, y| x.0.total_cmp(&y.0));
                let mut used = vec![false; real.len()];
                for (_, m, r) in pairs {
                    if place[m].is_none() && !used[r] {
                        place[m] = Some(real[r]);
                        used[r] = true;
                    }
                }
                for m in 0..mine.len() {
                    if place[m].is_none() {
                        let t = quarter(a, mine[m].1);
                        // Daar staat al een slag: dan blijft hij waar je drukte.
                        if !place.iter().flatten().any(|p| (p - t).abs() < HIT_GAP) {
                            place[m] = Some(t);
                        }
                    }
                }
            }
            for (m, (i, raw)) in mine.into_iter().enumerate() {
                self.hits[i].time = place[m].unwrap_or(raw);
            }
        }
        self.sort_hits();
    }

    /// Op een plek in de tijdlijn klikken: staat er een slag van drum `k` (binnen `near`), dan gaat
    /// hij weg; anders komt er een bij. Geeft of er nu een slag staat.
    pub fn toggle_hit(&mut self, k: usize, t: f64, near: f64, found: &[DrumHit], a: &crate::analysis::Analysis) -> bool {
        let at = self.hits.iter().enumerate().filter(|(_, h)| h.pad == k && (h.time - t).abs() <= near).min_by(|x, y| (x.1.time - t).abs().total_cmp(&(y.1.time - t).abs())).map(|(i, _)| i);
        if let Some(i) = at {
            self.hits.remove(i);
            return false;
        }
        let t = if self.snap { quarter(a, t) } else { t };
        if k < self.pads.len() && !self.hits.iter().any(|h| h.pad == k && (h.time - t).abs() < HIT_GAP) {
            self.hits.push(KitHit { time: t, pad: k, strength: 0.9, raw: Some(t) });
            self.settle(found, a);
        }
        true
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

/// Dichtstbijzijnde kwart tel (zestiende noot).
pub fn quarter(a: &crate::analysis::Analysis, t: f64) -> f64 {
    let b = a.beat_at(t);
    let (Some(&start), period) = (a.beats.get(b), a.beat_period()) else { return t };
    let len = a.beats.get(b + 1).map_or(period, |n| n - start).max(0.05);
    (start + ((t - start) / len * 4.0).round() * len / 4.0).max(0.0)
}

/// Klappen uit het liedje koppelen aan de pads die ze het best spelen: eerst de hoofdklank van die
/// soort (kick, snare, dichte hi-hat), anders de eerste pad van die soort. Losse "percussie" uit de
/// herkenning is vaak ruis (stemmen, gitaar) en wijzen we niet aan.
pub fn guide_hits(hits: &[DrumHit], pads: &[KitPad]) -> Vec<KitHit> {
    let pad_for = |kind: DrumKind| -> Option<usize> {
        pads.iter().position(|p| matches!(p.source, KitSource::Synth { sound, tune, .. } if sound == main_sound(kind) && tune.abs() < 0.05)).or_else(|| pads.iter().position(|p| p.kind == kind))
    };
    let lookup: Vec<Option<usize>> = DrumKind::ALL.iter().map(|&k| pad_for(k)).collect();
    hits.iter().filter(|h| h.strength > 0.12 && h.kind != DrumKind::Perc).filter_map(|h| Some(KitHit { time: h.time, pad: lookup[h.kind.index()]?, strength: h.strength, raw: None })).collect()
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

    fn beat() -> (Vec<DrumHit>, crate::analysis::Analysis) {
        // Kick op elke tel, hi-hat op elke halve tel (120 BPM).
        let mut hits: Vec<DrumHit> = (0..16).flat_map(|i| [hit(f64::from(i) * 0.5, DrumKind::Kick, 100.0), hit(f64::from(i) * 0.25, DrumKind::HiHat, 9000.0)]).collect();
        hits.sort_by(|a, b| a.time.total_cmp(&b.time));
        let a = crate::analysis::Analysis { bpm: 120.0, duration: 8.0, beats: (0..16).map(|i| f64::from(i) * 0.5).collect(), ..Default::default() };
        (hits, a)
    }

    #[test]
    fn own_drums_replace_only_what_you_played_and_land_on_the_real_hits() {
        let (found, a) = beat();
        let mut kit = Kit { zone: Zone::Free, ..Default::default() };
        let kick = kit.add_drum(DrumKind::Kick, Pad::grid(6, 7), &found, 8.0);
        let hat = kit.add_drum(DrumKind::HiHat, Pad::grid(7, 7), &found, 8.0);
        assert!(kit.covers(Pad::grid(6, 7)) && !kit.covers(Pad::grid(5, 7)));
        assert_eq!(kit.mine(), [DrumKind::Kick, DrumKind::HiHat]);
        let count = |kit: &Kit, k| kit.hits.iter().filter(|h| h.pad == k).count();
        assert_eq!((count(&kit, kick), count(&kit, hat)), (16, 16));
        // Iets te vroeg en te laat gespeeld in 2..4 s, met één extra slag tussendoor.
        assert_eq!(kit.record(&[(2.03, kick, 1.0), (2.46, kick, 0.8), (2.77, kick, 0.5), (3.08, kick, 1.0)], (2.0, 4.0)), 4);
        kit.settle(&found, &a);
        let mine: Vec<f64> = kit.hits.iter().filter(|h| h.pad == kick && h.raw.is_some()).map(|h| h.time).collect();
        assert_eq!(mine, [2.0, 2.5, 2.75, 3.0]);
        // Buiten het stuk en bij de andere drum verandert er niets; binnen het stuk is het jouw ritme.
        assert_eq!((count(&kit, kick), count(&kit, hat)), (12 + 4, 16));
        // Rechtzetten uit: precies zoals je drukte, en weer aan.
        kit.snap = false;
        kit.settle(&found, &a);
        assert!(kit.hits.iter().any(|h| h.time == 2.46));
        kit.snap = true;
        kit.settle(&found, &a);
        assert!(!kit.hits.iter().any(|h| h.time == 2.46));
        // Nog een keer, alleen het begin: de laatste slagen blijven.
        kit.record(&[(2.01, kick, 1.0)], (2.0, 4.0));
        kit.settle(&found, &a);
        assert_eq!(kit.hits.iter().filter(|h| h.raw.is_some()).map(|h| h.time).collect::<Vec<_>>(), [2.0, 2.5, 2.75, 3.0]);
        // Terug naar het liedje.
        kit.back_to_found(kick, &found, (2.0, 4.0));
        assert_eq!((count(&kit, kick), kit.hits.iter().filter(|h| h.raw.is_some()).count()), (16, 0));
    }

    #[test]
    fn two_presses_never_land_on_the_same_hit() {
        let (found, a) = beat();
        let mut kit = Kit { zone: Zone::Free, ..Default::default() };
        let kick = kit.add_drum(DrumKind::Kick, Pad::grid(6, 7), &found, 8.0);
        kit.record(&[(0.95, kick, 1.0), (1.04, kick, 1.0)], (0.0, 8.0));
        kit.settle(&found, &a);
        let t: Vec<f64> = kit.hits.iter().map(|h| h.time).collect();
        assert_eq!(t.len(), 2);
        assert!(t[1] - t[0] >= HIT_GAP, "{t:?}");
    }

    #[test]
    fn a_click_puts_a_hit_down_or_takes_it_away() {
        let (found, a) = beat();
        let mut kit = Kit { zone: Zone::Free, ..Default::default() };
        let kick = kit.add_drum(DrumKind::Kick, Pad::grid(6, 7), &found, 8.0);
        assert!(!kit.toggle_hit(kick, 1.01, 0.05, &found, &a));
        assert_eq!(kit.hits.len(), 15);
        assert!(kit.toggle_hit(kick, 1.24, 0.05, &found, &a));
        assert!(kit.hits.iter().any(|h| h.time == 1.25 && h.raw.is_some()));
        kit.remove_drum(kick);
        assert!(kit.hits.is_empty() && kit.pads.is_empty());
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
