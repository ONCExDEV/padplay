//! Drumkit: een vaste zone op de Launchpad (bv. 4×4 linksonder) met drumklanken uit het liedje
//! zelf of eigen samples, zoals profs dat doen in hun covers.

use crate::analysis::pieces::{CLEAR, Gone, nearest};
use crate::analysis::stems::{DrumHit, DrumKind};
pub use crate::audio::drums::DrumSound;
use crate::device::{Pad, Rgb};
use crate::lights::{Direction, LayerOrder, LightFx, Palette, Shape};
use crate::samples::lay::Voice;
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
            Zone::BottomLeft => t!("Linksonder (4×4)", "Bottom left (4×4)"),
            Zone::BottomRight => t!("Rechtsonder (4×4)", "Bottom right (4×4)"),
            Zone::LeftHalf => t!("Linkerhelft (4×8)", "Left half (4×8)"),
            Zone::RightHalf => t!("Rechterhelft (4×8)", "Right half (4×8)"),
            Zone::Free => t!("Zelf gekozen", "Your own pads"),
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
    #[serde(skip_serializing_if = "LayerOrder::is_together")]
    pub order: LayerOrder,
    /// 0..1.5
    pub gain: f32,
    /// Hoe helder zijn klank is (log Hz). Zijn er meer pads van deze soort, dan krijgt elke pad de
    /// klappen van het liedje die hier het dichtst bij liggen.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tone: Option<f32>,
    /// Van waar tot waar (s) jij hem speelt; daarbuiten doet het liedje het zelf. None = overal.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub span: Option<(f64, f64)>,
    /// Bij welke drumset hij hoort (index in `Kit::sets`).
    #[serde(skip_serializing_if = "is_zero")]
    pub set: usize,
}

fn is_zero(n: &usize) -> bool {
    *n == 0
}

/// Een stuk van het liedje met zijn eigen drumpads. Sets sluiten op elkaar aan; op dezelfde pad kan
/// in elke set een andere drum liggen.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DrumSet {
    pub name: String,
    pub from: f64,
    pub to: f64,
}

/// Zoveel drums passen er in een cover: elk geluid heeft zijn eigen plek in de speler.
pub const MAX_DRUMS: usize = 48;
/// Een drumset is minstens zo lang (s).
pub const MIN_SET: f64 = 0.5;

/// Welke set nu onder je vingers ligt. Hoort bij het moment en niet bij de cover: het telt niet mee
/// als verandering.
#[derive(Clone, Copy, Debug, Default)]
pub struct Shown(pub usize);

impl PartialEq for Shown {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

/// Een klap mag net voor de maatstreep vallen en toch bij die maat horen.
const LEAN: f64 = 0.03;

fn within(span: Option<(f64, f64)>, t: f64) -> bool {
    span.is_none_or(|(a, b)| t >= a - LEAN && t < b - LEAN)
}

/// Een drumpad zoals het liedje hem moet missen: welke klappen jij speelt en waar.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Mine {
    pub kind: DrumKind,
    pub span: Option<(f64, f64)>,
    pub tone: Option<f32>,
}

impl Mine {
    pub fn has(&self, h: &DrumHit) -> bool {
        h.kind == self.kind && within(self.span, h.time)
    }
}

/// Bij welke pad elke klap van deze soort hoort: (tijd, pad), op volgorde. Alleen pads die daar
/// meedoen; doet er geen een mee, dan de pad die er het meest op lijkt.
fn owners(mine: &[Mine], kind: DrumKind, found: &[DrumHit]) -> Vec<(f64, usize)> {
    let pads: Vec<usize> = (0..mine.len()).filter(|k| mine[*k].kind == kind).collect();
    let far = |k: usize, tone: f32| mine[k].tone.map_or(99.0, |t| (t - tone).abs());
    let mut last = vec![f64::NEG_INFINITY; mine.len()];
    let mut out = Vec::new();
    for h in found.iter().filter(|h| h.kind == kind && h.strength > CLEAR) {
        let tone = h.centroid.max(1.0).ln();
        let here: Vec<usize> = pads.iter().copied().filter(|k| within(mine[*k].span, h.time)).collect();
        let from = if here.is_empty() { &pads } else { &here };
        let Some(near) = from.iter().map(|k| far(*k, tone)).min_by(f32::total_cmp) else { break };
        // Twee keer dezelfde klank: om en om, zodat je met twee vingers kunt spelen.
        let same = from.iter().copied().filter(|k| far(*k, tone) - near < 1e-4);
        let Some(k) = (if near < 90.0 { same.min_by(|a, b| last[*a].total_cmp(&last[*b])) } else { from.first().copied() }) else { break };
        last[k] = h.time;
        out.push((h.time, k));
    }
    out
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
            order: LayerOrder::default(),
            gain: 1.0,
            tone: None,
            span: None,
            set: 0,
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
    /// Zelf opgenomen of neergezet: wanneer je echt drukte. None = in het liedje gevonden.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub raw: Option<f64>,
    /// Zelf gespeeld en precies zo laten staan, dus niet gelijk gezet met het liedje.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub free: bool,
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
pub const SNAP: f64 = 0.12;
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
    /// Wat jij speelt gaat als geheel uit het liedje, en je pad klinkt altijd hetzelfde. Uit: alleen de
    /// klappen die je speelt gaan eruit, en je pad speelt precies die klap.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub whole: bool,
    /// Opgenomen slagen rechtzetten: op de echte drumslagen van het liedje.
    pub snap: bool,
    /// Pads van het liedje die plaats maakten.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub moved: Vec<Moved>,
    /// Slagen buiten het stuk waar hun drum meedoet: ze doen niets, tot je dat stuk langer maakt.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub parked: Vec<KitHit>,
    /// Meer drumsets na elkaar. Leeg = één set voor het hele liedje.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub sets: Vec<DrumSet>,
    #[serde(skip)]
    pub shown: Shown,
}

impl Default for Kit {
    fn default() -> Self {
        Self {
            zone: Zone::BottomLeft,
            melody_only: true,
            pads: Vec::new(),
            hits: Vec::new(),
            guide_hits: true,
            auto_drums: false,
            rest: false,
            whole: false,
            snap: true,
            moved: Vec::new(),
            parked: Vec::new(),
            sets: Vec::new(),
            shown: Shown(0),
        }
    }
}

impl Kit {
    /// De drum op deze pad in de set die nu onder je vingers ligt.
    pub fn pad_at(&self, pad: Pad) -> Option<usize> {
        self.pad_in(self.shown.0, pad)
    }

    pub fn pad_in(&self, set: usize, pad: Pad) -> Option<usize> {
        self.pads.iter().position(|k| k.pad == pad && k.set == set)
    }

    /// De drums van de set die nu onder je vingers ligt, met hun index.
    pub fn shown_pads(&self) -> impl Iterator<Item = (usize, &KitPad)> {
        self.pads.iter().enumerate().filter(|(_, p)| p.set == self.shown.0)
    }

    /// Van waar tot waar deze set loopt (None = er is maar één set).
    pub fn set_range(&self, set: usize) -> Option<(f64, f64)> {
        self.sets.get(set).map(|s| (s.from, s.to))
    }

    /// Welke set op dit moment van het liedje hoort.
    pub fn set_at(&self, t: f64) -> usize {
        // Een druk mag net voor de wissel vallen.
        self.sets.partition_point(|s| s.from <= t + SNAP).saturating_sub(1)
    }

    /// Welke set je op dit moment ziet: is alles van een set gespeeld, dan ligt de volgende al klaar.
    pub fn set_ahead(&self, t: f64) -> usize {
        let mut i = self.set_at(t);
        while i + 1 < self.sets.len() && !self.pads.iter().any(|p| p.set == i && p.span.is_none_or(|(_, b)| b + SNAP > t)) {
            i += 1;
        }
        i
    }

    /// Vanaf `t` een nieuwe, lege set (de set die daar speelde stopt dan). Geeft zijn index.
    pub fn split_set(&mut self, t: f64, duration: f64, found: &[DrumHit]) -> Option<usize> {
        if self.sets.is_empty() {
            self.sets.push(DrumSet { name: "Drumset 1".into(), from: 0.0, to: duration });
        }
        let i = self.sets.partition_point(|s| s.from <= t).saturating_sub(1);
        let (from, to) = self.set_range(i)?;
        if t < from + MIN_SET || t > to - MIN_SET {
            if self.sets.len() == 1 {
                self.sets.clear();
            }
            return None;
        }
        let name = (1..).map(|n| format!("Drumset {n}")).find(|n| self.sets.iter().all(|s| s.name != *n)).unwrap_or_default();
        self.sets[i].to = t;
        self.sets.insert(i + 1, DrumSet { name, from: t, to });
        for p in self.pads.iter_mut().filter(|p| p.set > i) {
            p.set += 1;
        }
        self.arrange(found);
        Some(i + 1)
    }

    /// De wissel naar set `i` op een ander moment. Drums die tot de wissel liepen gaan mee, als er in
    /// dat stuk iets te spelen is; anders speelt het liedje ze daar zelf.
    pub fn move_set(&mut self, i: usize, t: f64, found: &[DrumHit]) {
        if i == 0 || i >= self.sets.len() {
            return;
        }
        let old = self.sets[i].from;
        let t = t.clamp(self.sets[i - 1].from + MIN_SET, self.sets[i].to - MIN_SET);
        (self.sets[i - 1].to, self.sets[i].from) = (t, t);
        self.unpark();
        let between = |x: f64| x >= old.min(t) && x < old.max(t);
        let known = |kind: DrumKind| {
            let song = found.iter().filter(|h| h.kind == kind && h.strength > CLEAR && between(h.time)).count();
            2 * self.hits.iter().filter(|h| self.pads[h.pad].kind == kind && between(h.time)).count() >= song
        };
        let follow = DrumKind::ALL.map(|k| (k, known(k)));
        for p in self.pads.iter_mut().filter(|p| follow.contains(&(p.kind, true))) {
            if let Some((a, b)) = &mut p.span {
                if p.set == i && (*a - old).abs() < 1e-6 {
                    *a = t;
                }
                if p.set + 1 == i && (*b - old).abs() < 1e-6 {
                    *b = t;
                }
            }
        }
        self.arrange(found);
    }

    /// Een set weg, met zijn drums en je slagen erop. Zijn stuk gaat naar de set ervoor.
    pub fn remove_set(&mut self, i: usize, found: &[DrumHit]) {
        if i >= self.sets.len() {
            return;
        }
        self.unpark();
        let keep: Vec<bool> = self.pads.iter().map(|p| p.set != i).collect();
        let index = |k: usize| keep[..k].iter().filter(|x| **x).count();
        // De klappen van het liedje blijven bekend bij een andere drum van dezelfde soort.
        let heir: Vec<Option<usize>> = self.pads.iter().map(|p| (0..keep.len()).find(|o| keep[*o] && self.pads[*o].kind == p.kind)).collect();
        self.hits.retain_mut(|h| {
            let to = if keep[h.pad] { Some(h.pad) } else { heir[h.pad].filter(|_| h.raw.is_none()) };
            h.pad = to.map_or(0, index);
            to.is_some()
        });
        self.pads.retain(|p| p.set != i);
        for p in self.pads.iter_mut().filter(|p| p.set > i) {
            p.set -= 1;
        }
        let gone = self.sets.remove(i);
        match i.checked_sub(1) {
            Some(b) => self.sets[b].to = gone.to,
            None => {
                if let Some(s) = self.sets.first_mut() {
                    s.from = gone.from;
                }
            }
        }
        if self.sets.len() == 1 {
            self.sets.clear();
        }
        self.shown = Shown(self.shown.0.min(self.sets.len().saturating_sub(1)));
        self.arrange(found);
    }

    /// Elke drum blijft binnen het stuk van zijn set.
    fn fence(&mut self) {
        for p in &mut self.pads {
            let Some(s) = self.sets.get(p.set) else { continue };
            let (a, b) = p.span.unwrap_or((s.from, s.to));
            let (a, b) = (a.max(s.from), b.min(s.to));
            p.span = Some(if b - a < 0.1 { (s.from, s.to) } else { (a, b) });
        }
    }

    fn mine(&self) -> Vec<Mine> {
        self.pads.iter().map(|p| Mine { kind: p.kind, span: p.span, tone: p.tone }).collect()
    }

    /// Hoort deze pad bij de drums (en dus niet bij het liedje)?
    pub fn covers(&self, pad: Pad) -> bool {
        if self.zone == Zone::Free { self.pads.iter().any(|p| p.pad == pad) } else { self.zone.contains(pad) }
    }

    /// Welke gevonden klappen uit het liedje weg moeten omdat jij ze speelt; alle andere blijven klinken.
    /// None = alle drums blijven weg.
    pub fn gone(&self, found: &[DrumHit]) -> Option<Vec<usize>> {
        if !(self.melody_only && self.rest) {
            return None;
        }
        let mut out: Vec<usize> = self.hits.iter().filter_map(|h| nearest(found, self.pads.get(h.pad)?.kind, h.time, SNAP, |_| true)).collect();
        out.sort_unstable();
        out.dedup();
        Some(out)
    }

    /// Wat er uit het liedje gaat. None = alle drums blijven weg.
    pub fn out(&self, found: &[DrumHit]) -> Option<Gone> {
        if !self.whole {
            return self.gone(found).map(|hits| Gone { hits, whole: Vec::new() });
        }
        if !(self.melody_only && self.rest) {
            return None;
        }
        let mut whole: Vec<(DrumKind, f64, f64)> = Vec::new();
        for kind in DrumKind::ALL {
            let mut mine: Vec<(f64, f64)> = self.pads.iter().filter(|p| p.kind == kind).map(|p| p.span.unwrap_or((0.0, f64::INFINITY))).collect();
            mine.sort_by(|a, b| a.0.total_cmp(&b.0));
            for (a, b) in mine {
                match whole.last_mut().filter(|w| w.0 == kind && a <= w.2) {
                    Some(w) => w.2 = w.2.max(b),
                    None => whole.push((kind, a, b)),
                }
            }
        }
        Some(Gone { hits: Vec::new(), whole })
    }

    /// Een drum erbij op `pad`, met de klappen van het liedje die erbij horen. Zonder klank uit het
    /// liedje krijgt hij de ingebouwde. Staat er al een drum op die pad, dan neemt de nieuwe zijn plek.
    pub fn add_drum(&mut self, kind: DrumKind, pad: Pad, voice: Option<&Voice>, found: &[DrumHit]) -> usize {
        let source = voice.map_or_else(|| KitSource::synth(main_sound(kind)), |v| KitSource::Stem { start: v.start, end: v.end });
        let color = voice.map_or(kind_color(kind), |v| v.color);
        let name = voice.map_or_else(|| kind.name().to_string(), |v| v.name.clone());
        let new = KitPad { pad, name, kind, source, color, lights: kind_lights(kind, color), tone: voice.map(|v| v.tone), set: self.shown.0, ..KitPad::default() };
        let old = self.pad_at(pad);
        if let Some(k) = old.filter(|k| self.pads[*k].kind == kind) {
            // Dezelfde soort, andere klank: wat je al speelde blijft.
            self.pads[k] = KitPad { span: self.pads[k].span, gain: self.pads[k].gain, ..new };
            self.arrange(found);
            return k;
        }
        if let Some(k) = old {
            self.remove_drum(k, found);
        }
        self.unpark();
        let before: Vec<Mine> = self.mine();
        self.pads.push(new);
        self.fence();
        let k = self.pads.len() - 1;
        // Waar nog niemand deze soort speelde, horen de klappen van het liedje bij de nieuwe drum.
        let taken: Vec<f64> = self.hits.iter().filter(|h| self.pads[h.pad].kind == kind).map(|h| h.time).collect();
        let free = |t: f64| taken.get(taken.partition_point(|x| *x < t - HIT_GAP)).is_none_or(|x| *x > t + HIT_GAP);
        let fresh = found.iter().filter(|h| h.kind == kind && h.strength > CLEAR && !before.iter().any(|m| m.has(h)) && free(h.time));
        self.hits.extend(fresh.map(|h| KitHit { time: h.time, pad: k, strength: h.strength, raw: None, free: false }));
        self.arrange(found);
        k
    }

    /// Een drum weg. Zijn klappen uit het liedje gaan naar een andere pad van dezelfde soort, als die
    /// er is; wat je er zelf op speelde gaat weg.
    pub fn remove_drum(&mut self, k: usize, found: &[DrumHit]) {
        let Some(kind) = self.pads.get(k).map(|p| p.kind) else { return };
        self.unpark();
        let heir = (0..self.pads.len()).find(|i| *i != k && self.pads[*i].kind == kind);
        self.hits.retain_mut(|h| {
            if h.pad == k {
                let Some(to) = heir.filter(|_| h.raw.is_none()) else { return false };
                h.pad = to;
            }
            if h.pad > k {
                h.pad -= 1;
            }
            true
        });
        self.pads.remove(k);
        self.arrange(found);
    }

    /// Alles op zijn plek na een verandering: de klappen van het liedje verdeeld over de pads die ze
    /// spelen, en wat buiten het stuk van een drum valt aan de kant.
    pub fn arrange(&mut self, found: &[DrumHit]) {
        self.unpark();
        self.fence();
        // Een vaste zone heeft zijn eigen verdeling (zie `guide_hits`).
        if self.zone == Zone::Free {
            let mine = self.mine();
            for kind in DrumKind::ALL {
                let own = owners(&mine, kind, found);
                for h in self.hits.iter_mut().filter(|h| h.raw.is_none()) {
                    let i = own.partition_point(|o| o.0 < h.time - 1e-3);
                    if let Some(o) = own.get(i).filter(|o| (o.0 - h.time).abs() <= 1e-3 && self.pads[h.pad].kind == kind) {
                        h.pad = o.1;
                    }
                }
            }
        }
        self.park();
    }

    fn unpark(&mut self) {
        self.hits.append(&mut self.parked);
        self.sort_hits();
    }

    fn park(&mut self) {
        let (hits, parked) = std::mem::take(&mut self.hits).into_iter().partition(|h: &KitHit| self.pads.get(h.pad).is_some_and(|p| within(p.span, h.time)));
        (self.hits, self.parked) = (hits, parked);
        self.sort_hits();
    }

    /// Drum `k` alleen in dit stuk zelf spelen (None = het hele liedje).
    pub fn set_span(&mut self, k: usize, span: Option<(f64, f64)>, found: &[DrumHit]) {
        if let Some(p) = self.pads.get_mut(k) {
            p.span = span;
            self.arrange(found);
        }
    }

    /// Doet een drum ergens nog niet mee waar je hem wel speelt, dan wordt zijn stuk langer.
    fn reach(&mut self, k: usize, t: f64) {
        if let Some((a, b)) = self.pads.get_mut(k).and_then(|p| p.span.as_mut())
            && !within(Some((*a, *b)), t)
        {
            (*a, *b) = (a.min(t), b.max(t + SNAP + LEAN));
            self.fence();
            self.unpark();
            self.park();
        }
    }

    /// Je speelde `span` in één keer door. Begon je later of hield je eerder op, dan doet die drum
    /// ook alleen daar mee, op hele maten; de rest speelt het liedje weer zelf. Geeft welke drums.
    pub fn fit_spans(&mut self, played: &[(f64, usize, f32)], (from, to): (f64, f64), a: &crate::analysis::Analysis) -> Vec<usize> {
        let long = a.beat_period() * 8.0;
        let mut fitted = Vec::new();
        for k in 0..self.pads.len() {
            // Pads van dezelfde soort horen bij elkaar: stopt de ene kick eerder dan de andere, dan
            // speelt het liedje daar anders geen van beide. Ook wat je er eerder op speelde telt mee.
            let same = |i: usize| self.pads.get(i).is_some_and(|p| p.kind == self.pads[k].kind && p.set == self.pads[k].set);
            let mine = || played.iter().filter(|p| same(p.1)).map(|p| p.0).chain(self.hits.iter().filter(|h| same(h.pad)).filter_map(|h| h.raw));
            if !played.iter().any(|p| same(p.1)) {
                continue;
            }
            let (first, last) = mine().fold((f64::INFINITY, 0.0f64), |(x, y), t| (x.min(t), y.max(t)));
            let old = self.pads[k].span.unwrap_or((0.0, a.duration));
            let mut span = old;
            if first - from.max(old.0) > long {
                span.0 = a.bars.iter().copied().rfind(|b| *b <= first + SNAP).unwrap_or(0.0).max(old.0);
            }
            if to.min(old.1) - last > long {
                span.1 = a.bars.iter().copied().find(|b| *b > last + SNAP).unwrap_or(a.duration).min(old.1);
            }
            if span != old {
                self.pads[k].span = Some(span);
                fitted.push(k);
            }
        }
        if !fitted.is_empty() {
            self.unpark();
            self.park();
        }
        fitted
    }

    /// Drum `k` in dit stuk weer zoals hij in het liedje gevonden is.
    pub fn back_to_found(&mut self, k: usize, found: &[DrumHit], (from, to): (f64, f64)) {
        let Some(kind) = self.pads.get(k).map(|p| p.kind) else { return };
        let inside = |t: f64| t >= from - 0.01 && t < to;
        self.unpark();
        self.hits.retain(|h| h.pad != k || !inside(h.time));
        // Wat een andere pad van deze soort daar al speelt, blijft van die pad.
        let taken: Vec<f64> = self.hits.iter().filter(|h| self.pads[h.pad].kind == kind).map(|h| h.time).collect();
        let free = |t: f64| !taken.iter().skip(taken.partition_point(|x| *x < t - HIT_GAP)).take(1).any(|x| *x < t + HIT_GAP);
        let own = owners(&self.mine(), kind, found);
        let strength = |t: f64| found.iter().find(|h| h.kind == kind && h.time == t).map_or(0.8, |h| h.strength);
        self.hits.extend(own.iter().filter(|o| o.1 == k && inside(o.0) && free(o.0)).map(|o| KitHit { time: o.0, pad: k, strength: strength(o.0), raw: None, free: false }));
        self.park();
    }

    /// Is de cover gemaakt met een vroegere herkenning, dan volgt hij wat er nu gevonden is. Dat is te zien
    /// aan aangewezen klappen die er niet meer zijn.
    pub fn follow(&mut self, voices: &[Voice], main: &dyn Fn(DrumKind) -> Option<Voice>, found: &[DrumHit], a: &crate::analysis::Analysis) -> bool {
        let known = |h: &KitHit| found[found.partition_point(|f| f.time < h.time - 1e-4)..].iter().take_while(|f| f.time < h.time + 1e-4).any(|f| f.kind == self.pads[h.pad].kind);
        if found.is_empty() || self.hits.iter().chain(&self.parked).filter(|h| h.raw.is_none() && h.pad < self.pads.len()).all(known) {
            return false;
        }
        if self.zone == Zone::Free {
            self.resplit(voices, main, found, a);
        } else {
            self.hits = guide_hits(found, &self.pads);
        }
        true
    }

    /// Het liedje is opnieuw gesplitst: klanken en klappen volgen wat er nu gevonden is. Soorten waar
    /// je zelf op speelde houden je slagen.
    pub fn resplit(&mut self, voices: &[Voice], main: &dyn Fn(DrumKind) -> Option<Voice>, found: &[DrumHit], a: &crate::analysis::Analysis) {
        self.unpark();
        for kind in DrumKind::ALL {
            let pads: Vec<usize> = (0..self.pads.len()).filter(|k| self.pads[*k].kind == kind).collect();
            let Some(&first) = pads.first() else { continue };
            for &k in &pads {
                let p = &mut self.pads[k];
                let KitSource::Stem { start, end } = &mut p.source else { continue };
                let near = p.tone.filter(|_| pads.len() > 1 || p.name != kind.name());
                let v = match near {
                    Some(t) => voices.iter().filter(|v| v.kind == kind).min_by(|x, y| (x.tone - t).abs().total_cmp(&(y.tone - t).abs())).cloned(),
                    None => main(kind),
                };
                if let Some(v) = v {
                    (*start, *end, p.tone) = (v.start, v.end, Some(v.tone));
                }
            }
            if !self.hits.iter().any(|h| pads.contains(&h.pad) && h.raw.is_some()) {
                self.hits.retain(|h| !pads.contains(&h.pad));
                self.hits.extend(found.iter().filter(|h| h.kind == kind && h.strength > CLEAR).map(|h| KitHit { time: h.time, pad: first, strength: h.strength, raw: None, free: false }));
            }
        }
        self.arrange(found);
        self.settle(found, a);
    }

    fn sort_hits(&mut self) {
        self.hits.sort_by(|a, b| a.time.total_cmp(&b.time));
    }

    /// Nieuw gespeelde slagen (songtijd, pad, hoe hard) in het stuk `from..to`. Per drum: wat er in
    /// het liedje gevonden was maakt in het hele stuk plaats, en je eigen eerdere slagen alleen waar
    /// je er nu overheen speelde.
    pub fn record(&mut self, played: &[(f64, usize, f32)], (from, to): (f64, f64)) -> usize {
        let mut added = 0;
        for &(t, k, _) in played {
            self.reach(k, t);
        }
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
            self.hits.extend(mine.iter().map(|&(t, strength)| KitHit { time: t, pad: k, strength, raw: Some(t), free: false }));
        }
        self.sort_hits();
        added
    }

    /// Een hele opname in de cover: wat je in `span` speelde, gelijk gezet met het liedje (`even`) of precies
    /// zoals je drukte. Wat je eerder opnam houdt zijn eigen keuze. Geeft hoeveel slagen erbij kwamen.
    pub fn lay_take(&mut self, played: &[(f64, usize, f32)], span: (f64, f64), even: bool, found: &[DrumHit], a: &crate::analysis::Analysis) -> usize {
        if played.is_empty() {
            return 0;
        }
        self.each_its_own();
        if self.zone == Zone::Free {
            self.fit_spans(played, span, a);
        }
        let n = self.record(played, span);
        for h in &mut self.hits {
            if h.raw.is_some_and(|raw| played.iter().any(|p| p.1 == h.pad && p.0 == raw)) {
                h.free = !even;
            }
        }
        self.settle(found, a);
        n
    }

    /// Vroeger gold gelijk zetten voor alle slagen samen; nu onthoudt elke slag het zelf.
    fn each_its_own(&mut self) {
        if !std::mem::replace(&mut self.snap, true) {
            self.hits.iter_mut().chain(&mut self.parked).filter(|h| h.raw.is_some()).for_each(|h| h.free = true);
        }
    }

    /// Staan al je eigen slagen gelijk met het liedje? None = je hebt er geen.
    pub fn even(&self) -> Option<bool> {
        let mut own = self.hits.iter().chain(&self.parked).filter(|h| h.raw.is_some()).peekable();
        own.peek()?;
        Some(self.snap && own.all(|h| !h.free))
    }

    /// Al je eigen slagen gelijk zetten met het liedje, of precies zoals je ze speelde.
    pub fn set_even(&mut self, on: bool, found: &[DrumHit], a: &crate::analysis::Analysis) {
        self.snap = true;
        self.hits.iter_mut().chain(&mut self.parked).filter(|h| h.raw.is_some()).for_each(|h| h.free = !on);
        self.settle(found, a);
    }

    /// Welke drum er bij een opgenomen slag hoort: die op dezelfde pad, of anders een van dezelfde soort.
    pub fn drum_for(&self, t: f64, pad: Pad, kind: DrumKind) -> Option<usize> {
        let set = self.set_at(t);
        let fits = |k: &usize| self.pads[*k].kind == kind;
        self.pad_in(set, pad).filter(fits).or_else(|| (0..self.pads.len()).filter(|k| self.pads[*k].set == set).find(fits)).or_else(|| (0..self.pads.len()).find(fits))
    }

    /// Eigen slagen op hun plek leggen: gelijk gezet met de echte drumslag die het dichtstbij is (elke
    /// slag hoort bij hooguit één), anders op een kwart tel. Vrije slagen blijven precies waar je drukte.
    pub fn settle(&mut self, found: &[DrumHit], a: &crate::analysis::Analysis) {
        self.unpark();
        for k in 0..self.pads.len() {
            let kind = self.pads[k].kind;
            let mine: Vec<(usize, f64)> = self.hits.iter().enumerate().filter(|(_, h)| h.pad == k).filter_map(|(i, h)| Some((i, h.raw?))).collect();
            let mut place: Vec<Option<f64>> = vec![None; mine.len()];
            if self.snap {
                let real: Vec<f64> = found.iter().filter(|h| h.kind == kind).map(|h| h.time).collect();
                let mut pairs: Vec<(f64, usize, usize)> = Vec::new();
                for (m, &(_, raw)) in mine.iter().enumerate().filter(|(_, (i, _))| !self.hits[*i].free) {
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
                    if place[m].is_none() && !self.hits[mine[m].0].free {
                        let t = quarter(a, mine[m].1);
                        // Daar staat al een slag: dan blijft hij waar je drukte.
                        if !place.iter().flatten().any(|p| (p - t).abs() < HIT_GAP) {
                            place[m] = Some(t);
                        }
                    }
                }
            }
            for (m, (i, raw)) in mine.into_iter().enumerate() {
                let t = place[m].unwrap_or(raw);
                // Net vóór het begin van zijn stuk gelegd: dan begint dat stuk eerder, anders was de slag stil weg.
                if within(self.pads[k].span, raw)
                    && !within(self.pads[k].span, t)
                    && let Some((from, to)) = self.pads[k].span.as_mut()
                {
                    (*from, *to) = (from.min(t), to.max(t + SNAP + LEAN));
                    self.fence();
                }
                self.hits[i].time = if within(self.pads[k].span, t) || !within(self.pads[k].span, raw) { t } else { raw };
            }
        }
        // Speel jij een klap van het liedje op de ene kick, dan hoeft de andere kick hem niet meer.
        if self.zone == Zone::Free {
            let own: Vec<(f64, usize)> = self.hits.iter().filter(|h| h.raw.is_some()).map(|h| (h.time, h.pad)).collect();
            let pads = &self.pads;
            self.hits.retain(|h| h.raw.is_some() || !own.iter().any(|o| o.1 != h.pad && pads[o.1].kind == pads[h.pad].kind && (o.0 - h.time).abs() < HIT_GAP));
        }
        self.park();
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
        self.reach(k, t);
        if k < self.pads.len() && !self.hits.iter().any(|h| h.pad == k && (h.time - t).abs() < HIT_GAP) {
            self.hits.push(KitHit { time: t, pad: k, strength: 0.9, raw: Some(t), free: false });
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

/// De naam van een drum of drumset zoals je hem leest. Bewaard wordt altijd de Nederlandse naam; alleen de namen
/// die PadPlay zelf gaf worden vertaald, met een volgnummer of stemming erachter ("Percussie 2", "Koebel -5").
pub fn shown_name(name: &str) -> String {
    if !crate::i18n::english() {
        return name.to_string();
    }
    let number = |t: &str| t.trim_start_matches(['+', '-']).parse::<u32>().is_ok();
    let (base, tail) = name.rsplit_once(' ').filter(|(_, t)| number(t)).map_or((name, None), |(b, t)| (b, Some(t)));
    let base = match base {
        "Harde kick" => "Hard kick",
        "Strakke snare" => "Tight snare",
        "Hi-hat dicht" => "Closed hi-hat",
        "Hi-hat pedaal" => "Pedal hi-hat",
        "Hi-hat open" => "Open hi-hat",
        "Tamboerijn" => "Tambourine",
        "Tom laag" => "Low tom",
        "Tom midden" => "Mid tom",
        "Tom hoog" => "High tom",
        "Koebel" => "Cowbell",
        "Percussie" => "Percussion",
        "Drumset" => "Drum set",
        own => own,
    };
    tail.map_or_else(|| base.to_string(), |t| format!("{base} {t}"))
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
            pads.push(KitPad { pad, name: synth_name(sound, tune), kind, source: KitSource::Synth { sound, tune, decay: 1.0 }, color, lights: kind_lights(kind, color), ..KitPad::default() });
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
    hits.iter()
        .filter(|h| h.strength > 0.12 && h.kind != DrumKind::Perc)
        .filter_map(|h| Some(KitHit { time: h.time, pad: lookup[h.kind.index()]?, strength: h.strength, raw: None, free: false }))
        .collect()
}

/// Alle pads van de kit een klank uit het liedje zelf geven. Pads van dezelfde soort krijgen om de
/// beurt een andere. Komt een soort niet voor, dan houdt die pad zijn klank. Geeft hoeveel er lukten.
pub fn sounds_from_song(kit: &mut Kit, voices: &[Voice]) -> usize {
    let mut n = 0;
    for kind in DrumKind::ALL {
        // Wat het vaakst klinkt eerst: dat is de hoofdklank.
        let mut best: Vec<&Voice> = voices.iter().filter(|v| v.kind == kind).collect();
        best.sort_by_key(|v| std::cmp::Reverse(v.count));
        for (p, v) in kit.pads.iter_mut().filter(|p| p.kind == kind).zip(best.iter().cycle()) {
            p.source = KitSource::Stem { start: v.start, end: v.end };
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::samples::lay::Heard;

    fn voices(hits: &[DrumHit], wave: &[f32], secs: f64) -> Vec<Voice> {
        Heard::mixed(hits, wave, secs).voices()
    }

    fn main_voice(hits: &[DrumHit], wave: &[f32], kind: DrumKind, secs: f64) -> Option<Voice> {
        Heard::mixed(hits, wave, secs).main_voice(kind)
    }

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
        assert_eq!(sounds_from_song(&mut kit, &voices(&hits, &[], 8.0)), want);
        for p in &kit.pads {
            match p.source {
                KitSource::Stem { start, end } => assert!(end > start && end <= 8.0),
                _ => assert!(!matches!(p.kind, DrumKind::Kick | DrumKind::Snare)),
            }
        }
        built_in_sounds(&mut kit);
        assert_eq!(kit.pads, before.pads);
    }

    fn add(kit: &mut Kit, kind: DrumKind, x: u8, found: &[DrumHit]) -> usize {
        kit.add_drum(kind, Pad::grid(x, 7), main_voice(found, &[], kind, 8.0).as_ref(), found)
    }

    /// Een doffe en een heldere kick om en om, 16 klappen van 0 tot 8 s.
    fn two_kicks() -> (Vec<DrumHit>, crate::analysis::Analysis) {
        let found = (0..16).map(|i| hit(f64::from(i) * 0.5, DrumKind::Kick, if i % 2 == 0 { 100.0 } else { 400.0 })).collect();
        (found, crate::analysis::Analysis { bars: (0..4).map(|i| f64::from(i) * 2.0).collect(), ..beat().1 })
    }

    /// Vier kicks op de tel, en een drumkit met één kick en één snare.
    fn on_the_beat() -> (Vec<DrumHit>, crate::analysis::Analysis, Kit) {
        let found: Vec<DrumHit> = (0..8).map(|i| hit(f64::from(i), DrumKind::Kick, 100.0)).collect();
        let mut kit = Kit { zone: Zone::Free, ..Default::default() };
        add(&mut kit, DrumKind::Kick, 0, &found);
        add(&mut kit, DrumKind::Snare, 1, &found);
        (found, beat().1, kit)
    }

    #[test]
    fn a_take_can_be_in_time_or_exactly_as_played() {
        let (found, a, kit) = on_the_beat();
        let played = [(2.06, 0, 0.7), (3.05, 0, 0.7)];
        let mut even = kit.clone();
        assert_eq!(even.lay_take(&played, (1.5, 3.5), true, &found, &a), 2);
        assert!(times(&even, 0).contains(&2.0) && times(&even, 0).contains(&3.0));
        assert_eq!(even.even(), Some(true));
        let mut free = kit.clone();
        free.lay_take(&played, (1.5, 3.5), false, &found, &a);
        assert!(times(&free, 0).contains(&2.06) && times(&free, 0).contains(&3.05), "precies zoals gespeeld");
        assert_eq!(free.even(), Some(false));
        // Heen en terug verliest niets.
        let before = free.clone();
        free.set_even(true, &found, &a);
        assert_eq!(times(&free, 0), times(&even, 0));
        free.set_even(false, &found, &a);
        assert_eq!(times(&free, 0), times(&before, 0));
        assert_eq!(kit.even(), None, "niets zelf gespeeld");
    }

    #[test]
    fn a_hit_moved_into_time_never_falls_out_of_its_part() {
        let (found, a, mut kit) = on_the_beat();
        // De drum doet mee vanaf 2,06; gelijk gezet hoort de slag op 2,0.
        kit.pads[0].span = Some((2.06, 6.0));
        kit.lay_take(&[(2.06, 0, 0.7)], (1.9, 2.5), true, &found, &a);
        let own = |kit: &Kit| -> Vec<f64> { kit.hits.iter().filter(|h| h.raw.is_some()).map(|h| h.time).collect() };
        assert_eq!(own(&kit), [2.0]);
        // Zet je de drum daar zelf uit, dan blijft hij daar uit.
        kit.set_span(0, Some((4.0, 6.0)), &found);
        kit.settle(&found, &a);
        assert!(own(&kit).is_empty());
    }

    #[test]
    fn an_earlier_take_keeps_its_own_choice() {
        let (found, a, mut kit) = on_the_beat();
        kit.lay_take(&[(1.06, 0, 0.7)], (0.5, 1.5), false, &found, &a);
        kit.lay_take(&[(4.06, 0, 0.7)], (3.5, 4.5), true, &found, &a);
        let own: Vec<f64> = kit.hits.iter().filter(|h| h.raw.is_some()).map(|h| h.time).collect();
        assert_eq!(own, [1.06, 4.0]);
    }

    #[test]
    fn nothing_played_changes_nothing() {
        let (found, a, mut kit) = on_the_beat();
        let before = kit.clone();
        assert_eq!(kit.lay_take(&[], (0.0, 8.0), true, &found, &a), 0);
        assert_eq!(kit, before);
    }

    #[test]
    fn a_recorded_hit_finds_its_drum_again() {
        let (_, _, kit) = on_the_beat();
        let (kick, snare) = (kit.pads[0].pad, kit.pads[1].pad);
        assert_eq!(kit.drum_for(1.0, snare, DrumKind::Snare), Some(1));
        assert_eq!(kit.drum_for(1.0, Pad::grid(5, 5), DrumKind::Kick), Some(0), "intussen verplaatst");
        assert_eq!(kit.drum_for(1.0, kick, DrumKind::Snare), Some(1), "er ligt nu iets anders op die pad");
        assert_eq!(kit.drum_for(1.0, kick, DrumKind::Perc), None);
    }

    #[test]
    fn only_built_in_names_are_translated() {
        assert_eq!(shown_name("Percussie 2"), "Percussie 2");
        crate::i18n::set(crate::i18n::Language::English);
        assert_eq!(shown_name("Percussie 2"), "Percussion 2");
        assert_eq!(shown_name("Koebel -5"), "Cowbell -5");
        assert_eq!(shown_name("Drumset 3"), "Drum set 3");
        assert_eq!(shown_name("Kick 4"), "Kick 4");
        assert_eq!(shown_name("Mijn klap"), "Mijn klap");
    }

    fn times(kit: &Kit, k: usize) -> Vec<f64> {
        kit.hits.iter().filter(|h| h.pad == k).map(|h| h.time).collect()
    }

    #[test]
    fn every_hit_goes_to_the_pad_that_sounds_like_it() {
        let (found, _) = two_kicks();
        let v = voices(&found, &[], 8.0);
        assert_eq!(v.iter().map(|v| (v.name.as_str(), v.count)).collect::<Vec<_>>(), [("Kick 1", 8), ("Kick 2", 8)]);
        let mut kit = Kit { zone: Zone::Free, ..Default::default() };
        let low = kit.add_drum(DrumKind::Kick, Pad::grid(0, 7), Some(&v[0]), &found);
        assert_eq!(times(&kit, low).len(), 16, "één kick speelt ze allemaal");
        let high = kit.add_drum(DrumKind::Kick, Pad::grid(1, 7), Some(&v[1]), &found);
        assert!(times(&kit, low).iter().all(|t| t.fract() == 0.0) && times(&kit, high).iter().all(|t| t.fract() == 0.5));
        assert_eq!((times(&kit, low).len(), times(&kit, high).len()), (8, 8));
        // Nog een keer dezelfde klank: om en om over die twee pads.
        let twin = kit.add_drum(DrumKind::Kick, Pad::grid(2, 7), Some(&v[1]), &found);
        assert_eq!((times(&kit, low).len(), times(&kit, high).len(), times(&kit, twin).len()), (8, 4, 4));
        // Weg ermee: niets raakt kwijt.
        kit.remove_drum(twin, &found);
        kit.remove_drum(low, &found);
        assert_eq!((kit.pads.len(), kit.hits.len(), kit.pads[0].name.as_str()), (1, 16, "Kick 2"));
        // Een andere klank op dezelfde pad.
        assert_eq!(kit.add_drum(DrumKind::Kick, Pad::grid(1, 7), Some(&v[0]), &found), 0);
        assert_eq!((kit.pads.len(), kit.hits.len(), kit.pads[0].name.as_str()), (1, 16, "Kick 1"));
    }

    #[test]
    fn a_drum_plays_only_in_its_own_stretch() {
        let (found, _) = two_kicks();
        let v = voices(&found, &[], 8.0);
        let mut kit = Kit { zone: Zone::Free, rest: true, ..Default::default() };
        let low = kit.add_drum(DrumKind::Kick, Pad::grid(0, 7), Some(&v[0]), &found);
        kit.set_span(low, Some((0.0, 4.0)), &found);
        assert_eq!(times(&kit, low).len(), 8);
        assert_eq!(kit.gone(&found).unwrap(), (0..8).collect::<Vec<_>>(), "na het eind speelt het liedje hem zelf");
        // Een andere kick neemt het over: die krijgt daar alle klappen.
        let high = kit.add_drum(DrumKind::Kick, Pad::grid(1, 7), Some(&v[1]), &found);
        kit.set_span(high, Some((4.0, 8.0)), &found);
        assert_eq!((times(&kit, low).len(), times(&kit, high).len()), (8, 8));
        assert!(times(&kit, low).iter().all(|t| *t < 4.0) && times(&kit, high).iter().all(|t| *t >= 4.0));
        // Weer het hele liedje: alles is er nog.
        kit.set_span(low, None, &found);
        kit.set_span(high, None, &found);
        assert_eq!((kit.hits.len(), kit.parked.len()), (16, 0));
    }

    #[test]
    fn stopping_early_gives_the_rest_back_to_the_song() {
        let found: Vec<DrumHit> = (0..64).map(|i| hit(f64::from(i) * 0.5, DrumKind::Kick, 100.0)).collect();
        let a =
            crate::analysis::Analysis { bpm: 120.0, duration: 32.0, beats: (0..64).map(|i| f64::from(i) * 0.5).collect(), bars: (0..16).map(|i| f64::from(i) * 2.0).collect(), ..Default::default() };
        let mut kit = Kit { zone: Zone::Free, rest: true, ..Default::default() };
        let k = add(&mut kit, DrumKind::Kick, 0, &found);
        // Van 8 tot 15,5 s gespeeld, daarna alleen nog geluisterd.
        let played: Vec<(f64, usize, f32)> = (16..32).map(|i| (f64::from(i) * 0.5 + 0.02, k, 0.9)).collect();
        assert_eq!(kit.fit_spans(&played, (0.0, 32.0), &a), [k]);
        kit.record(&played, (0.0, 32.0));
        kit.settle(&found, &a);
        assert_eq!(kit.pads[k].span, Some((8.0, 16.0)));
        assert_eq!((kit.hits.len(), kit.hits.iter().filter(|h| h.raw.is_some()).count()), (16, 16));
        // De balk langer maken: daar zijn de klappen van het liedje er weer.
        kit.set_span(k, Some((8.0, 20.0)), &found);
        assert_eq!(kit.hits.len(), 16 + 8);
        // Twee kicks stoppen samen, ook als de ene eerder klaar was.
        let mut two = Kit { zone: Zone::Free, rest: true, ..Default::default() };
        let (x, y) = (add(&mut two, DrumKind::Kick, 0, &found), add(&mut two, DrumKind::Kick, 1, &found));
        two.fit_spans(&[(0.0, x, 0.9), (2.0, x, 0.9), (3.0, y, 0.9), (13.0, y, 0.9)], (0.0, 32.0), &a);
        assert_eq!((two.pads[x].span, two.pads[y].span), (Some((0.0, 14.0)), Some((0.0, 14.0))));
        // Daar erbij spelen maakt hem vanzelf langer.
        kit.record(&[(24.51, k, 1.0)], (24.0, 26.0));
        kit.settle(&found, &a);
        assert!(kit.hits.iter().any(|h| h.time == 24.5 && h.raw.is_some()), "{:?}", kit.pads[k].span);
    }

    #[test]
    fn one_hit_is_never_on_two_kicks() {
        let (found, a) = two_kicks();
        let v = voices(&found, &[], 8.0);
        let mut kit = Kit { zone: Zone::Free, ..Default::default() };
        let low = kit.add_drum(DrumKind::Kick, Pad::grid(0, 7), Some(&v[0]), &found);
        let high = kit.add_drum(DrumKind::Kick, Pad::grid(1, 7), Some(&v[1]), &found);
        // Een klap van de heldere kick op de doffe gespeeld.
        kit.record(&[(0.52, low, 1.0)], (0.0, 1.0));
        kit.settle(&found, &a);
        let at: Vec<usize> = kit.hits.iter().filter(|h| (h.time - 0.5).abs() < 0.01).map(|h| h.pad).collect();
        assert_eq!(at, [low]);
        assert!(times(&kit, high).len() == 7);
    }

    #[test]
    fn only_the_hits_you_play_leave_the_song() {
        // Kick met een klap eroverheen op elke tel, en een losse klap ertussen.
        let mut found = Vec::new();
        for i in 0..8 {
            let t = f64::from(i);
            found.extend([hit(t, DrumKind::Kick, 900.0), hit(t, DrumKind::Snare, 900.0), hit(t + 0.5, DrumKind::Snare, 1500.0)]);
        }
        let mut kit = Kit { zone: Zone::Free, rest: true, ..Default::default() };
        let k = add(&mut kit, DrumKind::Kick, 0, &found);
        kit.set_span(k, Some((0.0, 4.0)), &found);
        let gone = |kit: &Kit| -> Vec<(f64, DrumKind)> { kit.gone(&found).unwrap().into_iter().map(|i| (found[i].time, found[i].kind)).collect() };
        let kicks = |t: &[f64]| t.iter().map(|t| (*t, DrumKind::Kick)).collect::<Vec<_>>();
        assert_eq!(gone(&kit), kicks(&[0.0, 1.0, 2.0, 3.0]), "de klap op dezelfde tel blijft in het liedje");
        // Twee van de vier gespeeld, een ervan 30 ms te laat en niet rechtgezet, en een slag erbij.
        kit.snap = false;
        kit.record(&[(1.03, k, 1.0), (2.0, k, 1.0), (2.5, k, 1.0)], (0.0, 4.0));
        assert_eq!(gone(&kit), kicks(&[1.0, 2.0]));
        kit.melody_only = false;
        assert_eq!(kit.gone(&found), None);
    }

    #[test]
    fn every_set_has_its_own_drums_on_the_same_pads() {
        let (mut found, _) = two_kicks();
        found.extend((0..8).map(|i| hit(f64::from(i) + 0.25, DrumKind::Snare, 1500.0)));
        found.sort_by(|a, b| a.time.total_cmp(&b.time));
        let v = voices(&found, &[], 8.0);
        let snare = v.iter().find(|v| v.kind == DrumKind::Snare).unwrap();
        let pad = Pad::grid(0, 7);
        let mut kit = Kit { zone: Zone::Free, rest: true, ..Default::default() };
        let low = kit.add_drum(DrumKind::Kick, pad, Some(&v[0]), &found);
        assert_eq!(kit.split_set(4.0, 8.0, &found), Some(1));
        assert_eq!((times(&kit, low).len(), kit.pads[low].span), (8, Some((0.0, 4.0))));
        // Dezelfde pad, een andere drum in de tweede set.
        kit.shown = Shown(1);
        assert_eq!(kit.pad_at(pad), None);
        let s = kit.add_drum(DrumKind::Snare, pad, Some(snare), &found);
        assert_eq!((kit.pad_at(pad), kit.pads.len()), (Some(s), 2));
        assert_eq!(times(&kit, s), [4.25, 5.25, 6.25, 7.25]);
        let high = kit.add_drum(DrumKind::Kick, Pad::grid(1, 7), Some(&v[1]), &found);
        assert_eq!((times(&kit, low).len(), times(&kit, high).len()), (8, 8), "elke set speelt zijn eigen kicks");
        assert_eq!([0.0, 3.5, 3.9, 6.0].map(|t| kit.set_at(t)), [0, 0, 1, 1]);
        // De eerste set stopt eerder: de tweede ligt daarna al klaar.
        kit.set_span(low, Some((0.0, 2.0)), &found);
        assert_eq!((kit.set_ahead(1.0), kit.set_ahead(2.5), kit.set_at(2.5)), (0, 1, 0));
        // Later wisselen; wat tot de wissel liep, loopt mee.
        kit.move_set(1, 6.0, &found);
        assert_eq!((kit.pads[low].span, kit.pads[s].span, times(&kit, s).len()), (Some((0.0, 2.0)), Some((6.0, 8.0)), 2));
        // Bewaren en weer openen.
        assert_eq!(serde_json::from_str::<Kit>(&serde_json::to_string(&kit).unwrap()).unwrap(), kit);
        // Eerder wisselen dan waar de eerste set nog speelt: die houdt dan op, de tweede begint er.
        kit.move_set(1, 1.0, &found);
        assert_eq!((kit.pads[low].span, times(&kit, s).len()), (Some((0.0, 1.0)), 7));
        // Heeft de eerste set daar niets te spelen, dan wordt hij niet langer.
        kit.hits.retain(|h| kit.pads[h.pad].kind != DrumKind::Kick || h.time < 1.0);
        kit.parked.clear();
        kit.move_set(1, 6.0, &found);
        assert_eq!((kit.pads[low].span, kit.pads[s].span), (Some((0.0, 1.0)), Some((6.0, 8.0))));
        kit.remove_set(1, &found);
        assert_eq!((kit.sets.len(), kit.pads.len(), kit.shown.0), (0, 1, 0));
        assert!(kit.hits.iter().chain(&kit.parked).all(|h| h.pad == 0));
        assert_eq!(kit.split_set(7.9, 8.0, &found), None);
        assert!(kit.sets.is_empty());
    }

    #[test]
    fn older_covers_open_unchanged() {
        let (found, _) = beat();
        let mut kit = Kit { zone: Zone::Free, ..Default::default() };
        add(&mut kit, DrumKind::Kick, 0, &found);
        kit.pads[0].tone = None;
        let text = serde_json::to_string(&kit).unwrap();
        assert!(!text.contains("parked") && !text.contains("span") && !text.contains("tone") && !text.contains("set") && !text.contains("order"));
        assert_eq!(serde_json::from_str::<Kit>(&text).unwrap(), kit);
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
        let kick = add(&mut kit, DrumKind::Kick, 6, &found);
        let hat = add(&mut kit, DrumKind::HiHat, 7, &found);
        assert!(kit.covers(Pad::grid(6, 7)) && !kit.covers(Pad::grid(5, 7)));
        kit.rest = true;
        assert_eq!(kit.gone(&found).unwrap().len(), found.len());
        let count = |kit: &Kit, k| kit.hits.iter().filter(|h| h.pad == k).count();
        assert_eq!((count(&kit, kick), count(&kit, hat)), (16, 16));
        // Iets te vroeg en te laat gespeeld in 2..4 s, met één extra slag tussendoor.
        assert_eq!(kit.record(&[(2.03, kick, 1.0), (2.46, kick, 0.8), (2.77, kick, 0.5), (3.08, kick, 1.0)], (2.0, 4.0)), 4);
        kit.settle(&found, &a);
        let mine: Vec<f64> = kit.hits.iter().filter(|h| h.pad == kick && h.raw.is_some()).map(|h| h.time).collect();
        assert_eq!(mine, [2.0, 2.5, 2.75, 3.0]);
        // De kick op 3,5 sloeg je niet: die speelt het liedje zelf.
        let left: Vec<f64> = (0..found.len()).filter(|i| !kit.gone(&found).unwrap().contains(i)).map(|i| found[i].time).collect();
        assert_eq!(left, [3.5]);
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
        let kick = add(&mut kit, DrumKind::Kick, 6, &found);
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
        let kick = add(&mut kit, DrumKind::Kick, 6, &found);
        assert!(!kit.toggle_hit(kick, 1.01, 0.05, &found, &a));
        assert_eq!(kit.hits.len(), 15);
        assert!(kit.toggle_hit(kick, 1.24, 0.05, &found, &a));
        assert!(kit.hits.iter().any(|h| h.time == 1.25 && h.raw.is_some()));
        kit.remove_drum(kick, &found);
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
