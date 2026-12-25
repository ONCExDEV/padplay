//! De "cover-indeling" van een liedje: in welke stukjes het geknipt is, welk stukje op welke pad
//! zit, kleuren, lichteffecten, pagina's en (optioneel) een drumkit. Automatisch gemaakt, daarna
//! volledig aan te passen of zelf in te spelen.

use super::kit::Kit;
use crate::analysis::Analysis;
use crate::device::{Pad, Rgb, color::SECTION_PALETTE};
use crate::lights::{Direction, LayerOrder, LightFx, Palette, Shape};
use crate::util::{self, Rng};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

pub const MAP_VERSION: u32 = 3;
pub const MAX_PAGES: u8 = 8;
/// "Pagina" van een stukje dat nog op geen enkele pad staat (lege Launchpad / profiel).
pub const UNPLACED: u8 = u8::MAX;
/// Hoe ver (s) een ingespeelde druk naar een tel of aanslag getrokken wordt.
const REC_SNAP: f64 = 0.04;

/// Rustige, neutrale padkleur voor een lege Launchpad en opnames zonder automatische kleuren.
pub const PLAIN: Rgb = Rgb::new(190, 190, 205);

/// Welke kleur nieuwe pads krijgen als je inspeelt.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, Default)]
pub enum RecColor {
    /// Eén rustige kleur (zelf later kleuren).
    #[default]
    Plain,
    /// Een kleur die je zelf kiest.
    Own(Rgb),
    /// Per deel van het liedje een kleur (automatisch).
    Sections,
}

/// Hoe nieuwe pads eruitzien als je inspeelt.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct RecordStyle {
    pub color: RecColor,
    /// Automatisch een lichteffect per pad (anders geen; die kies je zelf).
    pub lights: bool,
}

impl Default for RecordStyle {
    fn default() -> Self {
        Self { color: RecColor::Plain, lights: false }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Difficulty {
    Easy,
    Normal,
    Hard,
    Expert,
}

impl Difficulty {
    pub const ALL: [Difficulty; 4] = [Difficulty::Easy, Difficulty::Normal, Difficulty::Hard, Difficulty::Expert];

    pub fn name(self) -> &'static str {
        match self {
            Difficulty::Easy => t!("Makkelijk", "Easy"),
            Difficulty::Normal => t!("Normaal", "Normal"),
            Difficulty::Hard => t!("Moeilijk", "Hard"),
            Difficulty::Expert => t!("Expert", "Expert"),
        }
    }

    /// Hoeveel tellen één stukje duurt in "Speel het liedje".
    pub fn beats_per_slice(self) -> f64 {
        match self {
            Difficulty::Easy => 4.0,
            Difficulty::Normal => 2.0,
            Difficulty::Hard => 1.0,
            Difficulty::Expert => 0.5,
        }
    }

    pub fn slice_description(self) -> &'static str {
        match self {
            Difficulty::Easy => t!("1 maat per knop", "1 bar per button"),
            Difficulty::Normal => t!("halve maat per knop", "half a bar per button"),
            Difficulty::Hard => t!("1 tel per knop", "1 beat per button"),
            Difficulty::Expert => t!("tel + accenten", "beat + accents"),
        }
    }

    /// Kortste stukje (s): zo wordt het nooit onspeelbaar snel.
    pub fn min_slice(self) -> f64 {
        match self {
            Difficulty::Easy => 0.9,
            Difficulty::Normal => 0.45,
            Difficulty::Hard => 0.32,
            Difficulty::Expert => 0.2,
        }
    }
}

/// Hoe de stukjes over de pads verdeeld worden.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub enum LayoutStyle {
    /// Elke maat of frase vormt een vormpje (blok, U, zigzag); makkelijk te onthouden.
    #[default]
    Patterns,
    /// Delen afwisselend links en rechts (couplet links, refrein rechts).
    Halves,
    /// Klassiek: rij na rij.
    Rows,
    /// Verspreid over de grid (vast per liedje): meer bewegen, meer uitdaging.
    Scatter,
}

impl LayoutStyle {
    pub const ALL: [LayoutStyle; 4] = [LayoutStyle::Patterns, LayoutStyle::Halves, LayoutStyle::Rows, LayoutStyle::Scatter];

    pub fn name(self) -> &'static str {
        match self {
            LayoutStyle::Patterns => t!("Patronen", "Patterns"),
            LayoutStyle::Halves => t!("Twee helften", "Two halves"),
            LayoutStyle::Rows => t!("Rijen", "Rows"),
            LayoutStyle::Scatter => t!("Uitdaging", "Challenge"),
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            LayoutStyle::Patterns => t!("Elke maat vormt een herkenbaar vormpje; herhalingen gebruiken dezelfde pads", "Each bar makes a recognisable shape; repeats use the same pads"),
            LayoutStyle::Halves => t!("Delen afwisselend links en rechts, zoals couplet links en refrein rechts", "Parts alternate left and right, like verse on the left and chorus on the right"),
            LayoutStyle::Rows => t!("Rij na rij, van links naar rechts", "Row by row, from left to right"),
            LayoutStyle::Scatter => t!("Verspreid over de hele grid, vast per liedje", "Spread across the whole grid, fixed for each song"),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Slice {
    pub start: f64,
    pub end: f64,
    pub group: usize,
    /// Index in `Analysis::sections`.
    pub section: usize,
    /// Begint dit stukje op tel 1 van een maat?
    pub downbeat: bool,
    /// 0..1, hoe hard het begin klinkt.
    pub strength: f32,
    /// Extra pads die tegelijk met `group` gedrukt worden (een akkoord): elk ervan speelt dit
    /// stukje en krijgt zijn eigen licht. Leeg = alleen `group`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub with: Vec<usize>,
    /// Drukken met een eigen licht: op deze pad (`group`) licht dit stukje anders op dan de
    /// andere stukjes van de pad. Leeg = het gewone licht van de pad.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub own: Vec<PressLight>,
}

/// Eigen licht van één druk: wat groep `group` bij dit ene stukje laat zien.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PressLight {
    pub group: usize,
    pub lights: Vec<LightFx>,
    #[serde(default, skip_serializing_if = "LayerOrder::is_together")]
    pub order: LayerOrder,
}

impl Slice {
    pub fn duration(&self) -> f64 {
        (self.end - self.start).max(0.0)
    }

    /// Hoort groep `g` bij dit stukje (de hoofdpad of een pad die tegelijk gedrukt wordt)?
    pub fn has_group(&self, g: usize) -> bool {
        self.group == g || self.with.contains(&g)
    }

    /// Alle groepen van dit stukje: eerst de hoofdpad, dan de pads die tegelijk gaan.
    pub fn groups(&self) -> impl Iterator<Item = usize> + '_ {
        std::iter::once(self.group).chain(self.with.iter().copied())
    }

    /// `with` opschonen: geen hoofdpad, geen dubbele, alleen bestaande groepen. Eigen lichten van
    /// pads die dit stukje niet (meer) spelen gaan ook weg.
    fn tidy_with(&mut self, groups: usize) {
        let main = self.group;
        let mut seen = Vec::with_capacity(self.with.len());
        self.with.retain(|&w| {
            let keep = w != main && w < groups && !seen.contains(&w);
            seen.push(w);
            keep
        });
        if !self.own.is_empty() {
            let mut own = std::mem::take(&mut self.own);
            let mut seen = Vec::with_capacity(own.len());
            own.retain(|o| {
                let keep = o.group < groups && self.has_group(o.group) && !seen.contains(&o.group);
                seen.push(o.group);
                keep
            });
            self.own = own;
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Group {
    pub page: u8,
    pub pad: Pad,
    pub color: Rgb,
    /// Lichteffect(en) bij het indrukken.
    pub lights: Vec<LightFx>,
    #[serde(default, skip_serializing_if = "LayerOrder::is_together")]
    pub light_order: LayerOrder,
    /// Sectielabel waar deze groep bij hoort.
    pub label: usize,
    /// Hoe de padkleur zelf op de Launchpad brandt (altijd, alleen na een druk, of niet).
    #[serde(default, skip_serializing_if = "PadGlow::is_default")]
    pub glow: PadGlow,
}

/// Wanneer de padkleur op de Launchpad brandt.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum PadShow {
    /// Altijd (zwak), zodat je ziet waar de pad is.
    #[default]
    Always,
    /// Alleen nadat je erop drukt: een aantal seconden of tot de volgende pad.
    Press,
    /// Nooit: alleen de lichteffecten.
    Off,
}

/// Hoe de padkleur beweegt terwijl hij brandt.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum PadAnim {
    #[default]
    Steady,
    /// Zacht feller en zwakker.
    Pulse,
    /// Aan en uit.
    Blink,
    /// Loopt door alle kleuren, beginnend bij de padkleur.
    Rainbow,
}

impl PadAnim {
    pub const ALL: [PadAnim; 4] = [PadAnim::Steady, PadAnim::Pulse, PadAnim::Blink, PadAnim::Rainbow];

    pub fn name(self) -> &'static str {
        match self {
            PadAnim::Steady => t!("Vast", "Steady"),
            PadAnim::Pulse => t!("Pulseren", "Pulse"),
            PadAnim::Blink => t!("Knipperen", "Blink"),
            PadAnim::Rainbow => t!("Regenboog", "Rainbow"),
        }
    }
}

/// Het gedrag van de padkleur. De standaard is zoals het altijd was: altijd zwak in de padkleur.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PadGlow {
    pub show: PadShow,
    /// Bij `Press`: zoveel seconden na de druk; 0 = tot je een andere pad indrukt.
    pub stay: f32,
    /// Uitdoven na het einde (s).
    pub fade: f32,
    pub anim: PadAnim,
    /// Rondes per seconde voor pulseren, knipperen en regenboog.
    pub speed: f32,
    /// Helderheid 0..1; 0 = standaard (zwak bij Altijd, fel na een druk).
    pub level: f32,
}

impl Default for PadGlow {
    fn default() -> Self {
        Self { show: PadShow::Always, stay: 1.0, fade: 0.3, anim: PadAnim::Steady, speed: 1.0, level: 0.0 }
    }
}

impl PadGlow {
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }

    /// De kleur van de pad op `now`. `dim` = de gewone zwakke helderheid, `pressed` = laatste druk
    /// op deze pad, `next` = de eerste druk op een andere pad daarna. `None` = de pad blijft donker.
    pub fn color(&self, base: Rgb, dim: f32, now: f64, pressed: Option<f64>, next: Option<f64>) -> Option<Rgb> {
        let (gain, t) = match self.show {
            PadShow::Off => return None,
            PadShow::Always => (if self.level > 0.0 { self.level } else { dim }, now),
            PadShow::Press => {
                let p = pressed.filter(|p| p.is_finite() && *p <= now)?;
                let end = if self.stay > 0.0 { p + f64::from(self.stay) } else { next.filter(|n| *n > p).unwrap_or(f64::INFINITY) };
                let k = if now < end {
                    1.0
                } else {
                    let fade = f64::from(self.fade.max(0.0));
                    if fade <= 0.0 || now >= end + fade {
                        return None;
                    }
                    (1.0 - (now - end) / fade) as f32
                };
                (k * if self.level > 0.0 { self.level } else { 1.0 }, now - p)
            }
        };
        let phase = (t * f64::from(self.speed.clamp(0.05, 20.0))).rem_euclid(1.0) as f32;
        let (color, gain) = match self.anim {
            PadAnim::Steady => (base, gain),
            PadAnim::Pulse => (base, gain * (0.3 + 0.7 * (0.5 + 0.5 * (phase * std::f32::consts::TAU).cos()))),
            PadAnim::Blink => (base, if phase < 0.5 { gain } else { 0.0 }),
            PadAnim::Rainbow => (Rgb::hsv(crate::lights::fx::hue_of(base) + phase, 1.0, 1.0), gain),
        };
        (gain > 0.004).then(|| color.scale(gain.clamp(0.0, 1.0)))
    }
}

impl Group {
    /// Staat dit stukje op een pad? (Op een lege Launchpad nog niet.)
    pub fn placed(&self) -> bool {
        self.page != UNPLACED
    }
}

/// Knipmomenten tussen `start` en `end`, elke `step` tellen: 1 = per tel, 0,5 = per halve tel,
/// 1/3 = triolen, 2 = om de twee tellen. Volgt de gevonden tellen (ook als het tempo wat schuift);
/// na de laatste tel gaat het verder met de gewone tellengte.
pub fn beat_cuts(a: &Analysis, start: f64, end: f64, step: f64) -> Vec<f64> {
    let step = if step.is_finite() { step.clamp(1.0 / 16.0, 64.0) } else { 1.0 };
    let period = a.beat_period().max(1e-3);
    let i0 = a.beats.iter().rposition(|&b| b <= start);
    // Tijd van tel j, geteld vanaf de tel waar `start` in valt.
    let at = |j: usize| -> f64 {
        match i0 {
            Some(i) => {
                let k = i + j;
                match a.beats.get(k) {
                    Some(&t) => t,
                    None => {
                        let last = a.beats.len() - 1;
                        a.beats[last] + (k - last) as f64 * period
                    }
                }
            }
            None => start + j as f64 * period,
        }
    };
    let mut out = Vec::new();
    for n in 0..100_000usize {
        let pos = n as f64 * step;
        let j = pos.floor() as usize;
        let t = at(j) + (at(j + 1) - at(j)) * (pos - j as f64);
        if t >= end {
            break;
        }
        out.push(t);
    }
    out
}

/// Hoe een stukje met meer pads (samen gedrukt) klinkt.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum ChordPlay {
    /// Meteen bij de eerste pad; de andere pads geven alleen hun licht.
    #[default]
    First,
    /// Pas als alle pads gedrukt zijn.
    All,
}

impl ChordPlay {
    fn is_first(&self) -> bool {
        *self == ChordPlay::First
    }
}

/// Een deel van het liedje is minstens zo lang (s).
pub const MIN_PART: f64 = 1.0;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SongMap {
    pub version: u32,
    pub difficulty: Difficulty,
    pub slices: Vec<Slice>,
    pub groups: Vec<Group>,
    pub pages: u8,
    /// Door de gebruiker aangepast?
    pub edited: bool,
    /// Kleur per sectielabel (aanpasbaar).
    pub label_colors: Vec<Rgb>,
    /// Hoe de pads verdeeld zijn.
    #[serde(default)]
    pub style: LayoutStyle,
    /// Drumkit in een vaste zone (op elke pagina hetzelfde).
    #[serde(default)]
    pub kit: Option<Kit>,
    /// Eigen lichtjes voor de randknoppen en het logo.
    #[serde(default)]
    pub edge: crate::lights::edge::EdgeLights,
    /// Zelf getekende lichten die deze cover gebruikt (een kopie, zodat de cover op zichzelf staat).
    #[serde(default)]
    pub drawings: Vec<crate::lights::drawing::Drawing>,
    /// Waar de laatst toegepaste opname eindigt.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recorded_until: Option<f64>,
    /// Lichten van knoppen waar (even) geen stukje meer op staat, bv. na opnieuw opnemen of een
    /// stukje verplaatsen. Komt er weer een stukje zonder licht op die knop, dan krijgt hij ze terug:
    /// lichten horen bij de knop, niet bij het stukje.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub kept_lights: Vec<KeptLights>,
    /// Hoe stukjes met meer pads klinken (voor de hele cover).
    #[serde(default, skip_serializing_if = "ChordPlay::is_first")]
    pub chord_play: ChordPlay,
    /// Alleen dit deel van het liedje spelen (begin en eind in s). None = het hele liedje.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub part: Option<(f64, f64)>,
    /// Alleen tijdens het bewerken: van deze druk (stukje, groep) staat het eigen licht nu in
    /// `groups[groep].lights`, en het gewone licht van de pad zolang in het stukje. Zo werkt alles
    /// in de Studio ook op één druk. Zie `focus_press`.
    #[serde(skip)]
    focus: Option<(usize, usize)>,
    /// Alleen tijdens het bewerken van licht: de drumpads staan als gewone pads achteraan in `groups`
    /// (pagina, index in `Kit::pads`, plek). Zie `lend_drums`.
    #[serde(skip)]
    lent: Option<(u8, Vec<(usize, Pad)>)>,
}

/// Het deel van een uitgeleende drumpad: drums horen bij geen deel van het liedje.
const DRUM_LABEL: usize = usize::MAX;

/// Lagen die de padkleur volgden, gaan mee met de nieuwe kleur.
fn follow_color(lights: &mut [LightFx], old: Rgb, new: Rgb) {
    for fx in lights.iter_mut() {
        if fx.color == old {
            fx.color = new;
        }
        if fx.color2 == old {
            fx.color2 = new;
        }
    }
}

/// Bewaarde lichten van een knop (pagina + pad) zonder stukje.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct KeptLights {
    pub page: u8,
    pub pad: Pad,
    pub lights: Vec<LightFx>,
    #[serde(default, skip_serializing_if = "LayerOrder::is_together")]
    pub order: LayerOrder,
}

impl SongMap {
    pub fn recording_resume_at(&self, duration: f64) -> Option<f64> {
        self.recorded_until
            .or_else(|| {
                if !self.edited {
                    return None;
                }
                self.slices.iter().rev().find(|slice| self.groups.get(slice.group).is_some_and(Group::placed)).map(|slice| slice.end)
            })
            .filter(|&t| t > 0.0 && t < duration - 0.01)
    }

    // ---- Eigen licht per druk ----

    /// De stukjes die pad `g` speelt, in de volgorde van het liedje: druk 1, druk 2, …
    pub fn presses_of(&self, g: usize) -> Vec<usize> {
        self.slices.iter().enumerate().filter(|(_, s)| s.has_group(g)).map(|(i, _)| i).collect()
    }

    /// Het licht van pad `g` bij stukje `i`: het eigen licht van die druk, anders dat van de pad.
    pub fn press_lights(&self, i: usize, g: usize) -> (&[LightFx], LayerOrder) {
        let grp = &self.groups[g];
        let entry = |i: usize| self.slices.get(i).and_then(|s| s.own.iter().find(|o| o.group == g));
        let found = match self.focus {
            Some(f) if f == (i, g) => None,
            // Van een andere druk staat het licht in de groep: het gewone licht ligt bij die druk.
            Some((fi, fg)) if fg == g => entry(i).or_else(|| entry(fi)),
            _ => entry(i),
        };
        found.map_or((grp.lights.as_slice(), grp.light_order), |o| (o.lights.as_slice(), o.order))
    }

    /// Heeft pad `g` bij stukje `i` een ander licht dan normaal?
    pub fn has_press_light(&self, i: usize, g: usize) -> bool {
        self.slices.get(i).and_then(|s| s.own.iter().find(|o| o.group == g)).is_some_and(|o| self.focus != Some((i, g)) || o.lights != self.groups[g].lights || o.order != self.groups[g].light_order)
    }

    /// Het licht van één druk bewerken: tot `unfocus_press` staat het in `groups[g]`. Had de druk
    /// nog geen eigen licht, dan begint hij met dat van de pad.
    pub fn focus_press(&mut self, i: usize, g: usize) -> bool {
        self.unfocus_press();
        if g >= self.groups.len() || !self.slices.get(i).is_some_and(|s| s.has_group(g)) {
            return false;
        }
        let grp = &self.groups[g];
        let own = &mut self.slices[i].own;
        if !own.iter().any(|o| o.group == g) {
            own.push(PressLight { group: g, lights: grp.lights.clone(), order: grp.light_order });
        }
        self.swap_press(i, g);
        self.focus = Some((i, g));
        true
    }

    /// Klaar met één druk: alles weer op zijn plek. Is het licht gelijk aan dat van de pad, dan
    /// heeft de druk geen eigen licht (meer). Geeft terug welke druk het was.
    pub fn unfocus_press(&mut self) -> Option<(usize, usize)> {
        let (i, g) = self.focus.take()?;
        self.swap_press(i, g);
        let grp = self.groups.get(g)?;
        let sl = self.slices.get_mut(i)?;
        sl.own.retain(|o| o.group != g || o.lights != grp.lights || o.order != grp.light_order);
        Some((i, g))
    }

    /// De drumpads (van de set die nu onder je vingers ligt) tijdelijk als gewone pads op `page`
    /// zetten, zodat alles bij Licht er ook op werkt. Tot `take_back_drums`.
    pub fn lend_drums(&mut self, page: u8) {
        self.take_back_drums();
        let Some(kit) = &self.kit else { return };
        let mut lent = Vec::new();
        for (k, p) in kit.shown_pads().filter(|(_, p)| p.pad.is_grid()) {
            lent.push((k, p.pad));
            self.groups.push(Group { page, pad: p.pad, color: p.color, lights: p.lights.clone(), light_order: p.order, label: DRUM_LABEL, glow: PadGlow::default() });
        }
        self.lent = Some((page, lent));
    }

    /// De drumpads weer uit `groups` halen, met wat er aan hun licht veranderde. Geeft de pagina.
    pub fn take_back_drums(&mut self) -> Option<u8> {
        let (page, lent) = self.lent.take()?;
        for (k, pad) in lent {
            let Some(g) = self.groups.iter().rposition(|g| g.page == page && g.pad == pad) else { continue };
            let grp = self.groups.remove(g);
            if let Some(p) = self.kit.as_mut().and_then(|kit| kit.pads.get_mut(k)).filter(|p| p.pad == pad) {
                (p.color, p.lights, p.order) = (grp.color, grp.lights, grp.light_order);
            }
        }
        Some(page)
    }

    pub fn drums_lent(&self) -> bool {
        self.lent.is_some()
    }

    /// Is groep `g` een uitgeleende drumpad? Dan welke drum.
    pub fn lent_drum(&self, g: usize) -> Option<usize> {
        let (page, lent) = self.lent.as_ref()?;
        let grp = self.groups.get(g).filter(|grp| grp.page == *page)?;
        lent.iter().find(|l| l.1 == grp.pad).map(|l| l.0)
    }

    /// Wordt nu het licht van één druk bewerkt?
    pub fn press_focused(&self) -> bool {
        self.focus.is_some()
    }

    fn swap_press(&mut self, i: usize, g: usize) {
        if let (Some(sl), Some(grp)) = (self.slices.get_mut(i), self.groups.get_mut(g))
            && let Some(o) = sl.own.iter_mut().find(|o| o.group == g)
        {
            std::mem::swap(&mut o.lights, &mut grp.lights);
            std::mem::swap(&mut o.order, &mut grp.light_order);
        }
    }

    /// Het eigen licht van een druk weghalen: hij doet weer mee met de pad.
    pub fn clear_press_light(&mut self, i: usize, g: usize) {
        let focus = self.unfocus_press();
        if let Some(sl) = self.slices.get_mut(i) {
            sl.own.retain(|o| o.group != g);
        }
        if let Some((i, g)) = focus {
            self.focus_press(i, g);
        }
        self.edited = true;
    }

    /// Tekeningen die de pads gebruiken bij de cover bewaren, en ongebruikte weghalen.
    /// `library` = de eigen tekeningen (nieuwste versie wint).
    pub fn keep_drawings(&mut self, library: &[crate::lights::drawing::Drawing]) {
        use crate::lights::Shape;
        let pads = self
            .groups
            .iter()
            .flat_map(|g| g.lights.iter())
            .chain(self.slices.iter().flat_map(|s| s.own.iter().flat_map(|o| o.lights.iter())))
            .chain(self.kept_lights.iter().flat_map(|k| k.lights.iter()))
            .chain(self.kit.iter().flat_map(|k| k.pads.iter().flat_map(|p| p.lights.iter())))
            .filter(|f| f.shape == Shape::Drawing && f.drawing != 0)
            .map(|f| f.drawing);
        // Getekend randlicht gaat ook mee.
        let edges = self.edge.looks.iter().filter(|(_, l)| l.anim == crate::lights::edge::EdgeAnim::Drawn && l.drawing != 0).map(|(_, l)| l.drawing);
        let used: std::collections::BTreeSet<u32> = pads.chain(edges).collect();
        let mut out = Vec::new();
        for id in used {
            if let Some(d) = library.iter().find(|d| d.id == id).or_else(|| self.drawings.iter().find(|d| d.id == id)) {
                out.push(d.clone());
            } else if let Some(d) = crate::lights::drawing::get(id) {
                // Een licht uit een geïmporteerd project (alleen in het register): gaat zo mee met
                // de cover en werkt ook na herstarten.
                out.push((*d).clone());
            }
        }
        self.drawings = out;
    }

    /// Waar een groep staat.
    pub fn group_at(&self, page: u8, pad: Pad) -> Option<usize> {
        self.groups.iter().position(|g| g.page == page && g.pad == pad)
    }

    /// Kitpad op deze plek (zelfde op elke pagina).
    pub fn kit_pad_at(&self, pad: Pad) -> Option<usize> {
        self.kit.as_ref().and_then(|k| k.pad_at(pad))
    }

    /// Hoort deze pad bij de drumzone?
    pub fn in_kit_zone(&self, pad: Pad) -> bool {
        self.kit.as_ref().is_some_and(|k| k.covers(pad))
    }

    /// Stukjes die meespelen: allemaal, of alleen die in het gekozen deel.
    pub fn played(&self) -> std::ops::Range<usize> {
        let all = 0..self.slices.len();
        let Some((from, to)) = self.part else { return all };
        let a = self.slices.partition_point(|s| s.end <= from + 0.05);
        let b = self.slices.partition_point(|s| s.start < to - 0.05);
        if a < b { a..b } else { all }
    }

    /// Begin en eind (s) van stukje `i` zoals het klinkt: niet voorbij het gekozen deel.
    pub fn span(&self, i: usize) -> (f64, f64) {
        let Some(s) = self.slices.get(i) else { return (0.0, 0.0) };
        match self.part {
            Some((from, to)) if self.played().contains(&i) && s.end > from && s.start < to => (s.start.max(from), s.end.min(to)),
            _ => (s.start, s.end),
        }
    }

    /// Het deel dat speelt (s).
    pub fn played_span(&self, duration: f64) -> (f64, f64) {
        self.part.map_or((0.0, duration), |(a, b)| (a.clamp(0.0, duration), b.clamp(0.0, duration)))
    }

    /// Pads voor nieuwe drums: zo laag en ver naar rechts mogelijk, liefst waar geen stukje staat.
    pub fn drum_spots(&self, n: usize) -> Vec<Pad> {
        let mut free: Vec<Pad> = (0..64u8).map(|i| Pad::grid(7 - i % 8, 7 - i / 8)).filter(|p| !self.in_kit_zone(*p)).collect();
        free.sort_by_key(|p| self.groups.iter().filter(|g| g.placed() && g.pad == *p).count());
        free.truncate(n);
        free
    }

    /// Drum `k` op een andere pad. Staat daar een drum, dan wisselen ze; staat er een stukje van het
    /// liedje, dan maakt dat plaats.
    pub fn place_drum(&mut self, k: usize, pad: Pad) -> bool {
        let Some(kit) = &mut self.kit else { return false };
        if !pad.is_grid() || kit.pads.get(k).is_none_or(|p| p.pad == pad) {
            return false;
        }
        let old = kit.pads[k].pad;
        if let Some(other) = kit.pad_in(kit.pads[k].set, pad) {
            kit.pads[other].pad = old;
        }
        kit.pads[k].pad = pad;
        // De oude plek kan nog bij een andere drumset horen.
        self.make_room(pad, Some(old));
        self.give_back();
        self.edited = true;
        true
    }

    /// Stukjes onder een drumpad verhuizen: naar `prefer` als dat kan, anders naar een vrije pad.
    pub fn make_room(&mut self, pad: Pad, prefer: Option<Pad>) {
        for g in 0..self.groups.len() {
            if !self.groups[g].placed() || self.groups[g].pad != pad {
                continue;
            }
            let page = self.groups[g].page;
            self.groups[g].page = UNPLACED;
            let near = prefer.filter(|p| self.group_at(page, *p).is_none() && !self.in_kit_zone(*p)).map(|p| (page, p));
            let Some(to) = near.or_else(|| self.free_spot(page)) else { continue };
            (self.groups[g].page, self.groups[g].pad) = to;
            self.pages = self.pages.max(to.0 + 1);
            if let Some(kit) = &mut self.kit {
                match kit.moved.iter_mut().find(|m| m.to == (page, pad)) {
                    Some(m) => m.to = to,
                    None => kit.moved.push(super::kit::Moved { page, from: pad, to }),
                }
            }
        }
    }

    /// Stukjes die plaats maakten voor een drum die daar niet meer staat, gaan terug.
    pub fn give_back(&mut self) {
        let moved = self.kit.as_mut().map(|k| std::mem::take(&mut k.moved)).unwrap_or_default();
        self.put_back(moved);
    }

    fn put_back(&mut self, moved: Vec<super::kit::Moved>) {
        for m in moved {
            // Zelf al verplaatst: dan blijft het staan.
            let Some(g) = self.group_at(m.to.0, m.to.1) else { continue };
            if m.from == m.to.1 && m.page == m.to.0 {
                continue;
            }
            if self.in_kit_zone(m.from) || self.group_at(m.page, m.from).is_some() {
                if let Some(kit) = &mut self.kit {
                    kit.moved.push(m);
                }
            } else {
                (self.groups[g].page, self.groups[g].pad) = (m.page, m.from);
            }
        }
    }

    /// Eerste stukje van een groep (wat er klinkt in Jam).
    pub fn representative_slice(&self, group: usize) -> Option<usize> {
        self.slices.iter().position(|s| s.has_group(group))
    }

    pub fn slice_at_time(&self, t: f64) -> Option<usize> {
        self.slices.iter().position(|s| t >= s.start && t < s.end)
    }

    /// Maak een (geïmporteerde of beschadigde) indeling veilig om te spelen: ongeldige verwijzingen
    /// eruit, onmogelijke waarden begrensd. Geeft terug wat er gerepareerd is (leeg = alles in orde).
    /// Ontbrekende eigen geluiden worden gemeld maar blijven staan (het bestand kan terugkomen).
    pub fn sanitize(&mut self) -> Vec<String> {
        let mut notes = Vec::new();
        let groups = self.groups.len();
        let before = self.slices.len();
        self.slices.retain(|s| s.group < groups && s.start.is_finite() && s.end.is_finite() && s.end > s.start && s.start >= 0.0);
        for s in &mut self.slices {
            s.tidy_with(groups);
        }
        let dropped = before - self.slices.len();
        if dropped > 0 {
            notes.push(tf!("{dropped} stukje(s) met een ongeldige groep of tijd verwijderd", "{dropped} slice(s) with an invalid group or time removed"));
        }
        self.slices.sort_by(|a, b| a.start.total_cmp(&b.start));
        for s in &mut self.slices {
            s.strength = if s.strength.is_finite() { s.strength.clamp(0.0, 1.0) } else { 0.5 };
        }
        let mut moved = 0;
        for g in &mut self.groups {
            if g.page != UNPLACED && (g.page >= MAX_PAGES || !g.pad.is_grid()) {
                g.page = UNPLACED;
                g.pad = Pad::grid(0, 0);
                moved += 1;
            }
        }
        if moved > 0 {
            notes.push(tf!("{moved} pad(s) op een ongeldige plek staan nu nog niet geplaatst", "{moved} pad(s) in an invalid place are now unplaced"));
        }
        let max_label = self.groups.iter().map(|g| g.label).max().unwrap_or(0);
        if self.label_colors.len() <= max_label {
            self.label_colors.resize(max_label + 1, PLAIN);
        }
        let used_pages = self.groups.iter().filter(|g| g.placed()).map(|g| g.page + 1).max().unwrap_or(1);
        self.pages = self.pages.clamp(1, MAX_PAGES).max(used_pages);
        if self.part.is_some_and(|(a, b)| !(a.is_finite() && b.is_finite() && a >= 0.0 && b - a >= MIN_PART)) {
            self.part = None;
            notes.push(t!("Het gekozen deel klopte niet: het hele liedje speelt", "The chosen part was not valid: the whole song plays").to_string());
        }
        if let Some(kit) = &mut self.kit {
            let n = kit.pads.len();
            let before = kit.hits.len();
            let good = |h: &super::kit::KitHit| h.pad < n && h.time.is_finite() && h.time >= 0.0;
            kit.hits.retain(good);
            kit.parked.retain(good);
            let fits = kit.sets.windows(2).all(|w| (w[0].to - w[1].from).abs() < 1e-6) && kit.sets.iter().all(|s| s.from.is_finite() && s.to.is_finite() && s.to > s.from);
            if !fits {
                kit.sets.clear();
                notes.push(t!("De drumsets klopten niet: alle drums staan nu in één set", "The drum sets were not valid: all drums are now in one set").to_string());
            }
            let last = kit.sets.len().saturating_sub(1);
            for p in &mut kit.pads {
                p.set = p.set.min(last);
                p.span = p.span.filter(|(a, b)| a.is_finite() && b.is_finite() && b > a);
            }
            if kit.hits.len() != before {
                notes.push(tf!("{} drumslag(en) naar een niet-bestaande kitpad verwijderd", "{} drum hit(s) on a pad that does not exist removed", before - kit.hits.len()));
            }
            let before = kit.pads.len();
            if before > 0 {
                // Kitpads buiten het speelveld kunnen niet gespeeld worden; verwijzingen schuiven mee.
                let keep: Vec<bool> = kit.pads.iter().map(|p| p.pad.is_grid()).collect();
                let mut remap = vec![usize::MAX; before];
                let mut k = 0;
                for (i, ok) in keep.iter().enumerate() {
                    if *ok {
                        remap[i] = k;
                        k += 1;
                    }
                }
                if k != before {
                    let mut i = 0;
                    kit.pads.retain(|_| {
                        i += 1;
                        keep[i - 1]
                    });
                    for list in [&mut kit.hits, &mut kit.parked] {
                        list.retain_mut(|h| {
                            h.pad = remap[h.pad];
                            h.pad != usize::MAX
                        });
                    }
                    notes.push(tf!("{} kitpad(s) buiten het speelveld verwijderd", "{} drum pad(s) outside the grid removed", before - k));
                }
            }
            for p in &kit.pads {
                if let super::kit::KitSource::File { path } = &p.source
                    && !path.is_file()
                {
                    notes.push(tf!("Geluid voor kitpad '{}' ontbreekt: {}", "Sound for drum pad '{}' is missing: {}", p.name, path.display()));
                }
                if let super::kit::KitSource::Stem { start, end } = &p.source
                    && !(start.is_finite() && end.is_finite() && end > start)
                {
                    notes.push(tf!("Kitpad '{}' verwijst naar een ongeldig stuk van het liedje", "Drum pad '{}' refers to an invalid section of the song", p.name));
                }
            }
        }
        notes
    }

    /// Eerste stukje van deel `section` (om vanaf daar te oefenen).
    pub fn first_slice_of_section(&self, section: usize) -> Option<usize> {
        self.slices.iter().position(|s| s.section == section)
    }

    /// Plaats de groep `g` op een andere pad; als daar al iets staat wisselen ze van plek.
    pub fn move_group(&mut self, g: usize, page: u8, pad: Pad) {
        if let Some(other) = self.group_at(page, pad)
            && other != g
        {
            let (op, opad) = (self.groups[g].page, self.groups[g].pad);
            self.groups[other].page = op;
            self.groups[other].pad = opad;
        }
        self.groups[g].page = page;
        self.groups[g].pad = pad;
        self.pages = self.pages.max(page + 1);
        self.edited = true;
    }

    /// Zet een knippunt (begin van stukje `i`) op een nieuwe tijd.
    pub fn move_cut(&mut self, i: usize, t: f64) {
        if i == 0 || i >= self.slices.len() {
            return;
        }
        let lo = self.slices[i - 1].start + 0.05;
        let hi = self.slices[i].end - 0.05;
        if lo >= hi {
            return;
        }
        let t = t.clamp(lo, hi);
        self.slices[i - 1].end = t;
        self.slices[i].start = t;
        self.edited = true;
    }

    /// Knip stukje `i` in tweeën op tijd `t` (het nieuwe deel krijgt een nieuwe groep op een vrije pad).
    pub fn split_slice(&mut self, i: usize, t: f64) -> bool {
        self.unfocus_press();
        let Some(s) = self.slices.get(i).cloned() else { return false };
        if t <= s.start + 0.05 || t >= s.end - 0.05 {
            return false;
        }
        let mut second = s.clone();
        second.start = t;
        second.downbeat = false;
        self.slices[i].end = t;
        let label = self.groups[s.group].label;
        let color = self.groups[s.group].color;
        let (lights, light_order) = self.press_lights(i, s.group);
        let lights = lights.to_vec();
        // Een stukje dat nog nergens staat, blijft na het knippen ook nergens staan.
        let (page, pad) = if self.groups[s.group].placed() { self.free_spot(self.groups[s.group].page).unwrap_or((0, Pad::grid(7, 0))) } else { (UNPLACED, Pad::grid(0, 0)) };
        self.groups.push(Group { page, pad, color, lights, light_order, label, glow: PadGlow::default() });
        second.group = self.groups.len() - 1;
        second.tidy_with(self.groups.len());
        self.slices.insert(i + 1, second);
        if page != UNPLACED {
            self.pages = self.pages.max(page + 1);
        }
        self.edited = true;
        true
    }

    /// Hak stukje `i` in kleine stukjes op de tijden `cuts`. Alle stukjes blijven op dezelfde pad,
    /// zodat je in een snel deel dezelfde pad een paar keer achter elkaar tikt.
    /// Geeft het aantal extra stukjes terug (0 = niets gedaan).
    pub fn chop_slice(&mut self, i: usize, cuts: &[f64]) -> usize {
        const MIN: f64 = 0.04;
        self.unfocus_press();
        let Some(s) = self.slices.get(i).cloned() else { return 0 };
        let mut ts: Vec<f64> = cuts.iter().copied().filter(|&t| t > s.start + MIN && t < s.end - MIN).collect();
        ts.sort_by(f64::total_cmp);
        ts.dedup_by(|a, b| (*a - *b).abs() < MIN);
        if ts.is_empty() {
            return 0;
        }
        let mut pieces = Vec::with_capacity(ts.len() + 1);
        let mut a = s.start;
        for t in ts.into_iter().chain(std::iter::once(s.end)) {
            pieces.push(Slice { start: a, end: t, downbeat: s.downbeat && a == s.start, strength: if a == s.start { s.strength } else { s.strength * 0.8 }, ..s.clone() });
            a = t;
        }
        let extra = pieces.len() - 1;
        self.slices.splice(i..=i, pieces);
        self.edited = true;
        extra
    }

    /// Alle stukjes van groep `g` in tikken op dezelfde pad hakken, `per_beat` tikken per tel.
    /// Geeft het aantal extra stukjes terug.
    /// Elk stukje van groep `g` in tikken van `step` tellen hakken (zie [`beat_cuts`]).
    pub fn chop_group(&mut self, g: usize, a: &Analysis, step: f64) -> usize {
        let mut extra = 0;
        let mut i = 0;
        while i < self.slices.len() {
            if self.slices[i].group == g {
                let (s, e) = (self.slices[i].start, self.slices[i].end);
                let n = self.chop_slice(i, &beat_cuts(a, s, e, step));
                extra += n;
                i += n + 1;
            } else {
                i += 1;
            }
        }
        extra
    }

    /// "Doorgaan op deze pad": na elk stukje van groep `g` komen de volgende `n` stukjes
    /// (None = tot het eind van dat deel van het liedje) ook op deze pad. Dan druk je een paar
    /// keer op dezelfde pad en gaat het liedje gewoon verder, zonder hetzelfde stukje te herhalen.
    /// Geeft (aantal verplaatste stukjes, nieuwe index van de groep) terug.
    pub fn continue_on_pad(&mut self, g: usize, n: Option<usize>) -> (usize, usize) {
        self.unfocus_press();
        let mut moved = 0;
        let mut i = 0;
        while i < self.slices.len() {
            let run_end = self.slices[i].group == g && self.slices.get(i + 1).is_some_and(|s| s.group != g);
            if !run_end {
                i += 1;
                continue;
            }
            let section = self.slices[i].section;
            let mut k = i + 1;
            while k < self.slices.len() {
                let s = &mut self.slices[k];
                let more = match n {
                    Some(n) => k - i <= n,
                    None => s.section == section,
                };
                if !more {
                    break;
                }
                if s.group != g {
                    s.group = g;
                    moved += 1;
                }
                k += 1;
            }
            i = k;
        }
        if moved == 0 {
            return (0, g);
        }
        // Groepen die niets meer hebben verdwijnen; zoek onze groep terug via een stukje.
        let anchor = self.slices.iter().position(|s| s.group == g);
        self.remove_unused_groups();
        self.edited = true;
        (moved, anchor.map(|i| self.slices[i].group).unwrap_or(g))
    }

    /// Voeg stukje `i` samen met het volgende.
    pub fn merge_with_next(&mut self, i: usize) -> bool {
        if i + 1 >= self.slices.len() {
            return false;
        }
        self.unfocus_press();
        let end = self.slices[i + 1].end;
        self.slices[i].end = end;
        self.slices.remove(i + 1);
        self.remove_unused_groups();
        self.edited = true;
        true
    }

    /// Pad (`page`, `pad`) bij stukje `i` zetten: samen met de hoofdpad gedrukt. Staat er nog
    /// niets, dan komt er een nieuwe pad in de kleur en met de lichten van de hoofdpad.
    /// Geeft de groep van die pad terug (None = kan niet, of het is de hoofdpad al).
    pub fn add_to_chord(&mut self, i: usize, page: u8, pad: Pad) -> Option<usize> {
        if !pad.is_grid() || page >= MAX_PAGES {
            return None;
        }
        let main = self.slices.get(i)?.group;
        let g = match self.group_at(page, pad) {
            Some(g) => g,
            None => {
                let m = &self.groups[main];
                let g = Group { page, pad, color: m.color, lights: m.lights.clone(), light_order: m.light_order, label: m.label, glow: m.glow };
                self.groups.push(g);
                self.pages = self.pages.max(page + 1);
                self.groups.len() - 1
            }
        };
        let sl = &mut self.slices[i];
        if sl.has_group(g) {
            return None;
        }
        sl.with.push(g);
        self.edited = true;
        Some(g)
    }

    /// Een extra pad weer van stukje `i` afhalen. Een pad die nergens anders meer voor dient,
    /// verdwijnt (zijn lichten blijven bewaard voor die plek).
    pub fn remove_from_chord(&mut self, i: usize, g: usize) -> bool {
        self.unfocus_press();
        let Some(sl) = self.slices.get_mut(i) else { return false };
        let before = sl.with.len();
        sl.with.retain(|&w| w != g);
        if sl.with.len() == before {
            return false;
        }
        self.remove_unused_groups();
        self.edited = true;
        true
    }

    /// Een extra pad van stukje `i` de hoofdpad maken (de oude hoofdpad wordt een extra pad).
    pub fn make_chord_main(&mut self, i: usize, g: usize) -> bool {
        let Some(sl) = self.slices.get_mut(i) else { return false };
        let Some(k) = sl.with.iter().position(|&w| w == g) else { return false };
        sl.with[k] = sl.group;
        sl.group = g;
        self.edited = true;
        true
    }

    /// Laat stukje `i` voortaan op de pad van groep `g` klinken.
    pub fn assign_slice(&mut self, i: usize, g: usize) {
        self.unfocus_press();
        if i < self.slices.len() && g < self.groups.len() {
            self.slices[i].group = g;
            let n = self.groups.len();
            self.slices[i].tidy_with(n);
            self.remove_unused_groups();
            self.edited = true;
        }
    }

    /// Geef stukje `i` een eigen, nieuwe pad. Geeft de nieuwe groep terug.
    pub fn detach_slice(&mut self, i: usize) -> Option<usize> {
        self.unfocus_press();
        let s = self.slices.get(i)?;
        let old = &self.groups[s.group];
        let (page, pad) = self.free_spot(old.page)?;
        let (lights, light_order) = self.press_lights(i, s.group);
        let g = Group { page, pad, color: old.color, lights: lights.to_vec(), light_order, label: old.label, glow: old.glow };
        self.groups.push(g);
        let new = self.groups.len() - 1;
        self.slices[i].group = new;
        self.pages = self.pages.max(page + 1);
        self.remove_unused_groups();
        self.edited = true;
        self.slices.get(i).map(|s| s.group)
    }

    pub fn remove_unused_groups(&mut self) {
        self.unfocus_press();
        let used: Vec<bool> = (0..self.groups.len()).map(|g| self.slices.iter().any(|s| s.has_group(g))).collect();
        let mut remap = vec![usize::MAX; self.groups.len()];
        let mut new_groups = Vec::new();
        for (g, grp) in self.groups.iter().enumerate() {
            if used[g] {
                remap[g] = new_groups.len();
                new_groups.push(grp.clone());
            } else if grp.placed() && !grp.lights.is_empty() {
                // De lichten van deze knop niet kwijtraken.
                self.kept_lights.retain(|k| !(k.page == grp.page && k.pad == grp.pad));
                self.kept_lights.push(KeptLights { page: grp.page, pad: grp.pad, lights: grp.lights.clone(), order: grp.light_order });
            }
        }
        for s in self.slices.iter_mut() {
            s.group = remap[s.group];
            for w in s.with.iter_mut() {
                *w = remap[*w];
            }
            for o in s.own.iter_mut() {
                o.group = remap.get(o.group).copied().unwrap_or(usize::MAX);
            }
            s.tidy_with(new_groups.len());
        }
        self.groups = new_groups;
        self.restore_kept_lights();
    }

    /// Knoppen die weer een stukje hebben maar nog geen licht: hun bewaarde lichten terug.
    /// Geeft het aantal knoppen dat zijn lichten terugkreeg.
    pub fn restore_kept_lights(&mut self) -> usize {
        if self.kept_lights.is_empty() {
            return 0;
        }
        let mut n = 0;
        for g in self.groups.iter_mut().filter(|g| g.placed() && g.lights.is_empty()) {
            if let Some(i) = self.kept_lights.iter().position(|k| k.page == g.page && k.pad == g.pad) {
                let k = self.kept_lights.remove(i);
                g.lights = k.lights;
                g.light_order = k.order;
                n += 1;
            }
        }
        // Een knop die zelf al nieuwe lichten heeft, houdt die.
        let groups = &self.groups;
        self.kept_lights.retain(|k| !groups.iter().any(|g| g.placed() && g.page == k.page && g.pad == k.pad));
        n
    }

    /// Drumkit erbij zetten (of weghalen) zonder de eigen indeling kwijt te raken: pads die in de
    /// drumzone staan, verhuizen naar een vrije plek (of worden "nog niet geplaatst" als alles vol is).
    pub fn set_kit(&mut self, kit: Option<Kit>) {
        let moved = std::mem::replace(&mut self.kit, kit).map(|k| k.moved).unwrap_or_default();
        self.put_back(moved);
        self.edited = true;
        if self.kit.is_none() {
            return;
        }
        let movers: Vec<usize> = (0..self.groups.len()).filter(|&g| self.groups[g].placed() && self.in_kit_zone(self.groups[g].pad)).collect();
        for g in movers {
            let page = self.groups[g].page;
            self.groups[g].page = UNPLACED;
            if let Some((p, pad)) = self.free_spot(page) {
                self.groups[g].page = p;
                self.groups[g].pad = pad;
                self.pages = self.pages.max(p + 1);
            }
        }
    }

    /// Eerste vrije pad (niet in de drumzone), beginnend bij pagina `from_page`.
    pub fn free_spot(&self, from_page: u8) -> Option<(u8, Pad)> {
        // Ongeplaatst (of onzin): gewoon vooraan zoeken.
        let from_page = if from_page < MAX_PAGES { from_page } else { 0 };
        for page in (from_page..MAX_PAGES).chain(0..from_page) {
            for pad in Pad::all_grid() {
                if self.group_at(page, pad).is_none() && !self.in_kit_zone(pad) {
                    return Some((page, pad));
                }
            }
        }
        None
    }

    /// Alle lichteffecten weg; alleen de padkleuren blijven.
    pub fn clear_all_lights(&mut self) {
        self.unfocus_press();
        for g in self.groups.iter_mut() {
            g.lights.clear();
        }
        for s in self.slices.iter_mut() {
            s.own.clear();
        }
        self.edited = true;
    }

    /// Kleurthema op het hele liedje: elk deel krijgt een kleur uit het thema (lichten gaan mee).
    /// Met één kleur wordt alles die kleur.
    pub fn apply_color_theme(&mut self, colors: &[Rgb]) {
        if colors.is_empty() {
            return;
        }
        for label in 0..self.label_colors.len() {
            self.set_label_color(label, colors[label % colors.len()]);
        }
        // Drums houden hun eigen kleuren, tenzij alles dezelfde kleur wordt.
        if let [one] = colors {
            self.set_label_color(DRUM_LABEL, *one);
        }
        self.edited = true;
    }

    pub fn set_label_color(&mut self, label: usize, color: Rgb) {
        if label < self.label_colors.len() {
            self.label_colors[label] = color;
        }
        for g in 0..self.groups.len() {
            if self.groups[g].label == label {
                self.set_group_color(g, color);
            }
        }
        self.edited = true;
    }

    /// Kleur van één pad veranderen; lichtlagen die de padkleur volgden gaan mee.
    pub fn set_group_color(&mut self, g: usize, color: Rgb) {
        let Some(grp) = self.groups.get_mut(g) else { return };
        let old = std::mem::replace(&mut grp.color, color);
        follow_color(&mut grp.lights, old, color);
        for o in self.slices.iter_mut().flat_map(|s| s.own.iter_mut()).filter(|o| o.group == g) {
            follow_color(&mut o.lights, old, color);
        }
        self.edited = true;
    }

    /// Alle lichtlagen van groep `from` kopiëren naar `targets` (kleuren passen zich aan elke pad aan).
    pub fn copy_lights(&mut self, from: usize, targets: &[usize]) {
        let Some(src) = self.groups.get(from).cloned() else { return };
        for &t in targets {
            if t == from || t >= self.groups.len() {
                continue;
            }
            let tc = self.groups[t].color;
            self.groups[t].lights = src
                .lights
                .iter()
                .map(|fx| {
                    let mut f = *fx;
                    if f.color == src.color {
                        f.color = tc;
                    }
                    if f.color2 == src.color {
                        f.color2 = tc;
                    }
                    f
                })
                .collect();
            self.groups[t].light_order = src.light_order;
        }
        self.edited = true;
    }

    /// Willekeurige volgorde: de pads per pagina door elkaar husselen (zelfde stukjes, kleuren en lichten).
    /// Dezelfde `seed` geeft altijd dezelfde volgorde.
    pub fn shuffle_pads(&mut self, seed: u64) {
        let mut rng = crate::util::Rng::new(seed | 1);
        for page in 0..self.pages {
            let idx: Vec<usize> = self.groups.iter().enumerate().filter(|(_, g)| g.page == page).map(|(i, _)| i).collect();
            let mut pads: Vec<Pad> = idx.iter().map(|&i| self.groups[i].pad).collect();
            // Fisher–Yates.
            for k in (1..pads.len()).rev() {
                let j = rng.below(k + 1);
                pads.swap(k, j);
            }
            for (&i, p) in idx.iter().zip(pads) {
                self.groups[i].pad = p;
            }
        }
        self.edited = true;
    }

    /// Kleur én lichteffecten van groep `from` overnemen op `targets` (stijl kopiëren).
    pub fn copy_style(&mut self, from: usize, targets: &[usize]) {
        let Some(src) = self.groups.get(from).cloned() else { return };
        for &t in targets {
            if t != from && t < self.groups.len() {
                self.groups[t].color = src.color;
                self.groups[t].lights = src.lights.clone();
                self.groups[t].light_order = src.light_order;
            }
        }
        self.edited = true;
    }

    /// Een bewaarde stijl (kleur + lagen) op groepen zetten.
    pub fn paste_style(&mut self, color: Rgb, lights: &[LightFx], light_order: LayerOrder, targets: &[usize]) {
        for &t in targets {
            if let Some(g) = self.groups.get_mut(t) {
                g.color = color;
                g.lights = lights.to_vec();
                g.light_order = light_order;
            }
        }
        self.edited = true;
    }

    /// Nieuwe indeling vanaf een lege Launchpad, uit een opname. Alleen wat je ingespeeld hebt
    /// staat op een pad; wat vóór je eerste en na je laatste druk komt, staat nog op geen pad
    /// (speelt vanzelf en kun je later zelf plaatsen).
    pub fn from_recording(a: &Analysis, difficulty: Difficulty, presses: &[(f64, u8, Pad)], end: f64, style: RecordStyle) -> Option<SongMap> {
        let mut m = SongMap::blank(a, difficulty);
        if !m.apply_recording(presses, end, a, style) {
            return None;
        }
        Some(m)
    }

    /// Lege Launchpad: dezelfde stukjes als de automatische indeling, maar nog op geen enkele pad,
    /// zonder lichten en in één rustige kleur. Herhalingen blijven bij elkaar, zodat één keer
    /// plaatsen genoeg is.
    pub fn blank(a: &Analysis, difficulty: Difficulty) -> SongMap {
        let mut m = generate_with(a, difficulty, LayoutStyle::default(), None);
        for g in m.groups.iter_mut() {
            g.page = UNPLACED;
            g.pad = Pad::grid(0, 0);
            g.lights.clear();
            g.color = PLAIN;
        }
        for c in m.label_colors.iter_mut() {
            *c = PLAIN;
        }
        m.pages = 1;
        m.edited = true;
        m
    }

    /// Staat er nog helemaal niets op: geen pads, lichten of drums?
    pub fn is_blank(&self) -> bool {
        !self.groups.is_empty() && self.kit.is_none() && self.edge == Default::default() && self.groups.iter().all(|g| !g.placed() && g.lights.is_empty())
    }

    /// Hoeveel stukjes (groepen) nog niet op een pad staan.
    pub fn unplaced_count(&self) -> usize {
        self.groups.iter().filter(|g| !g.placed()).count()
    }

    /// Een stukje dat nog nergens staat op een pad zetten. Staat daar al iets, dan gaat dat
    /// terug naar "niet geplaatst".
    pub fn place_group(&mut self, g: usize, page: u8, pad: Pad) {
        if g >= self.groups.len() || !pad.is_grid() || page >= MAX_PAGES {
            return;
        }
        if let Some(other) = self.group_at(page, pad)
            && other != g
        {
            self.groups[other].page = UNPLACED;
        }
        self.groups[g].page = page;
        self.groups[g].pad = pad;
        self.pages = self.pages.max(page + 1);
        self.edited = true;
    }

    /// Een pad leegmaken: de stukjes erop gaan terug naar "niet geplaatst".
    pub fn unplace_group(&mut self, g: usize) {
        if let Some(grp) = self.groups.get_mut(g) {
            grp.page = UNPLACED;
            self.edited = true;
        }
    }

    /// Alle stukjes van groep `from` voortaan op de pad van groep `to` laten klinken.
    pub fn merge_group_into(&mut self, from: usize, to: usize) {
        if from == to || from >= self.groups.len() || to >= self.groups.len() {
            return;
        }
        self.unfocus_press();
        for s in self.slices.iter_mut() {
            if s.group == from {
                s.group = to;
            }
            if !s.own.iter().any(|o| o.group == to) {
                for o in s.own.iter_mut().filter(|o| o.group == from) {
                    o.group = to;
                }
            }
            for w in s.with.iter_mut().filter(|w| **w == from) {
                *w = to;
            }
        }
        self.remove_unused_groups();
        self.edited = true;
    }

    pub fn groups_on_page(&self, page: u8) -> impl Iterator<Item = (usize, &Group)> {
        self.groups.iter().enumerate().filter(move |(_, g)| g.page == page)
    }

    /// Een opname toepassen: elke druk (songtijd, pagina, pad) wordt een knipmoment, en het stukje
    /// vanaf die druk klinkt voortaan op die pad. Wat vóór de eerste druk en na `end` ligt, blijft.
    pub fn apply_recording(&mut self, presses: &[(f64, u8, Pad)], end: f64, a: &Analysis, style: RecordStyle) -> bool {
        self.apply_take(presses, &[], end, a, style)
    }

    /// Als `apply_recording`, met stukjes die op geen pad staan: vanaf elke tijd in `rests` speelt
    /// het liedje vanzelf, tot de volgende druk.
    pub fn apply_take(&mut self, presses: &[(f64, u8, Pad)], rests: &[f64], end: f64, a: &Analysis, style: RecordStyle) -> bool {
        // Elke druk op de dichtstbijzijnde tel of aanslag (binnen 40 ms): menselijke timing gaf
        // anders knipmomenten net naast de muziek, en dus hakjes bij het terugspelen.
        let mut presses: Vec<(f64, u8, Pad)> = presses.iter().copied().filter(|p| p.2.is_grid() && p.0 >= 0.0 && p.0 < end).collect();
        presses.sort_by(|x, y| x.0.total_cmp(&y.0));
        // Drukken op (vrijwel) hetzelfde moment horen bij elkaar: een akkoord van pads die samen
        // één stukje spelen. Dezelfde pad twee keer vlak na elkaar telt één keer. Eerst bundelen,
        // dan pas het akkoord als geheel op de muziek leggen (anders kan het uiteenvallen).
        let mut chords: Vec<(f64, Vec<(u8, Pad)>)> = Vec::new();
        for (t, page, pad) in presses {
            match chords.last_mut() {
                Some((start, pads)) if t - *start < CHORD_GAP => {
                    if !pads.contains(&(page, pad)) {
                        pads.push((page, pad));
                    }
                }
                _ => chords.push((t, vec![(page, pad)])),
            }
        }
        // Wat precies op een bestaande knip valt, blijft daar. Komen twee momenten door het
        // verleggen te dicht bij elkaar, dan blijven ze waar ze gedrukt zijn.
        let kept = |t: f64| self.slices.iter().any(|s| (s.start - t).abs() < 1e-6);
        let played: Vec<f64> = chords.iter().map(|c| c.0).collect();
        let mut at: Vec<f64> = played.iter().map(|&t| if kept(t) { t } else { a.snap_point(t, REC_SNAP).max(0.0) }).collect();
        while let Some(k) = (1..at.len()).find(|&k| at[k] - at[k - 1] < CHORD_GAP - 0.01 && (at[k] != played[k] || at[k - 1] != played[k - 1])) {
            at[k] = played[k];
            at[k - 1] = played[k - 1];
        }
        for (c, t) in chords.iter_mut().zip(at) {
            c.0 = t;
        }
        let Some(&(first, _)) = chords.first() else { return false };
        for &t in rests {
            if t > first && t < end && !chords.iter().any(|c| (c.0 - t).abs() < CHORD_GAP - 0.01) {
                chords.push((t, Vec::new()));
            }
        }
        chords.sort_by(|x, y| x.0.total_cmp(&y.0));
        let end = end.min(a.duration);
        self.unfocus_press();
        // Eigen lichten per druk blijven bij opnieuw opnemen: druk 2 op een pad krijgt weer wat
        // druk 2 in dit stuk van het liedje had.
        let mut nth = std::collections::HashMap::<usize, usize>::new();
        let mut own_of = std::collections::HashMap::<(usize, usize), (f64, PressLight)>::new();
        let mut played_at: Vec<(usize, f64)> = Vec::new();
        for s in self.slices.iter().filter(|s| s.start >= first - REC_SNAP && s.start < end) {
            for g in s.groups() {
                let k = nth.entry(g).or_default();
                played_at.push((g, s.start));
                if let Some(o) = s.own.iter().find(|o| o.group == g) {
                    own_of.insert((g, *k), (s.start, o.clone()));
                }
                *k += 1;
            }
        }
        nth.clear();
        let mut before: Vec<Slice> = Vec::new();
        let mut after: Vec<Slice> = Vec::new();
        for s in &self.slices {
            if s.end <= first + 1e-9 {
                before.push(s.clone());
            } else if s.start < first {
                let mut t = s.clone();
                t.end = first;
                before.push(t);
            }
            if s.start >= end - 1e-9 {
                after.push(s.clone());
            } else if s.end > end {
                let mut t = s.clone();
                t.start = end;
                after.push(t);
            }
        }
        // Te kleine restjes bij het vorige/volgende stukje voegen.
        if before.last().is_some_and(|s| s.duration() < 0.05) {
            before.pop();
            if let Some(l) = before.last_mut() {
                l.end = first;
            }
        }
        let mut new_slices = before;
        if new_slices.is_empty() && first > 0.05 {
            // Begin van het liedje vóór de eerste druk: nog op geen pad (speelt vanzelf).
            self.groups.push(Group { page: UNPLACED, pad: Pad::grid(0, 0), color: PLAIN, lights: Vec::new(), light_order: LayerOrder::default(), label: 0, glow: PadGlow::default() });
            new_slices.push(Slice { start: 0.0, end: first, group: self.groups.len() - 1, section: 0, downbeat: true, strength: 0.5, with: Vec::new(), own: Vec::new() });
        } else if let Some(l) = new_slices.last_mut() {
            l.end = first;
        }
        for (k, (t, pads)) in chords.iter().enumerate() {
            let t = *t;
            let stop = chords.get(k + 1).map(|c| c.0).unwrap_or(end);
            if stop - t < 0.02 {
                continue;
            }
            let bar = a.bar_at(t);
            let section = a.section_at_bar(bar).unwrap_or(0);
            let label = a.sections.get(section).map(|s| s.label).unwrap_or(0);
            let downbeat = a.bars.get(bar).is_some_and(|b| (t - b).abs() < 0.06);
            let beat = a.beat_at(t);
            let strength = a.beat_strength.get(beat).copied().unwrap_or(0.5);
            let mut groups: Vec<usize> = Vec::with_capacity(pads.len());
            for &(page, pad) in pads {
                let g = match self.group_at(page, pad) {
                    Some(g) => g,
                    None => {
                        let color = match style.color {
                            RecColor::Plain => PLAIN,
                            RecColor::Own(c) => c,
                            RecColor::Sections => match self.label_colors.get(label).copied() {
                                Some(c) if c != PLAIN => c,
                                _ => SECTION_PALETTE[label % SECTION_PALETTE.len()],
                            },
                        };
                        let energy = a.sections.get(section).map(|s| s.energy).unwrap_or(0.5);
                        let lights = if style.lights { vec![pick_effect(energy, downbeat, k, color)] } else { Vec::new() };
                        self.groups.push(Group { page, pad, color, lights, light_order: LayerOrder::default(), label, glow: PadGlow::default() });
                        self.groups.len() - 1
                    }
                };
                if !groups.contains(&g) {
                    groups.push(g);
                }
            }
            if groups.is_empty() {
                // Nog op geen pad: het stukje dat hier al stond, of een nieuw.
                let old = self.slices.iter().find(|s| s.start <= t + 1e-6 && s.end > t + 1e-6).map(|s| s.group).filter(|&g| !self.groups[g].placed());
                groups.push(old.unwrap_or_else(|| {
                    self.groups.push(Group { page: UNPLACED, pad: Pad::grid(0, 0), color: PLAIN, lights: Vec::new(), light_order: LayerOrder::default(), label, glow: PadGlow::default() });
                    self.groups.len() - 1
                }));
            }
            let g = groups[0];
            let with = groups[1..].to_vec();
            let mut own = Vec::new();
            for &g in &groups {
                let k = nth.entry(g).or_default();
                let same = |s: f64| (s - t).abs() < 1e-6;
                if played_at.iter().any(|&(h, s)| h == g && same(s)) {
                    // Deze druk was er al: zijn eigen licht, ook als er drukken bij gekomen zijn.
                    let key = own_of.iter().find(|((h, _), (s, _))| *h == g && same(*s)).map(|(key, _)| *key);
                    own.extend(key.and_then(|key| own_of.remove(&key)).map(|o| o.1));
                } else if own_of.get(&(g, *k)).is_some_and(|(s, _)| !chords.iter().any(|c| (c.0 - s).abs() < 1e-6)) {
                    own.extend(own_of.remove(&(g, *k)).map(|o| o.1));
                }
                *k += 1;
            }
            new_slices.push(Slice { start: t, end: stop, group: g, section, downbeat, strength, with, own });
        }
        new_slices.extend(after);
        new_slices.retain(|s| s.duration() > 0.0);
        self.slices = new_slices;
        self.remove_unused_groups();
        self.pages = self.groups.iter().filter(|g| g.placed()).map(|g| g.page + 1).max().unwrap_or(1).max(1);
        self.edited = true;
        self.recorded_until = Some(self.recorded_until.map_or(end, |previous| previous.max(end)));
        true
    }
}

/// Drukken die dichter dan dit bij elkaar liggen, zijn samen gedrukt (een akkoord).
pub const CHORD_GAP: f64 = 0.06;

/// Tijden waarop geknipt wordt, op basis van tellen, maten en (Expert) sterke tussentellen.
fn cut_times(a: &Analysis, difficulty: Difficulty) -> Vec<(f64, bool)> {
    let mut cuts: Vec<(f64, bool)> = Vec::new();
    let per = difficulty.beats_per_slice();
    let half = a.beat_period() / 2.0;
    for (bi, &bar_start) in a.bars.iter().enumerate() {
        let bar_end = a.bar_end(bi);
        cuts.push((bar_start, true));
        if per >= 4.0 {
            continue;
        }
        // Tellen binnen deze maat.
        let mut grid: Vec<f64> = vec![bar_start];
        grid.extend(a.beats.iter().copied().filter(|&b| b > bar_start + 0.02 && b < bar_end - 0.02));
        let step = if per >= 2.0 { 2 } else { 1 };
        for (k, &t) in grid.iter().enumerate().skip(1) {
            if k % step == 0 {
                cuts.push((t, false));
            }
        }
        if difficulty == Difficulty::Expert {
            // Tussentellen alleen waar de muziek echt een accent heeft.
            for (k, &t) in grid.iter().enumerate() {
                let next = grid.get(k + 1).copied().unwrap_or(bar_end);
                let mid = (t + next) / 2.0;
                let accent = a.onsets.iter().any(|&(ot, s)| s >= 0.3 && (ot - mid).abs() < half * 0.35);
                if accent {
                    cuts.push((mid, false));
                }
            }
        }
    }
    cuts.sort_by(|x, y| x.0.total_cmp(&y.0));
    cuts.dedup_by(|x, y| (x.0 - y.0).abs() < 0.05);
    // Te korte stukjes overslaan (maatstrepen gaan voor).
    let min = difficulty.min_slice().min(a.beat_period() * per * 0.75);
    let mut out: Vec<(f64, bool)> = Vec::new();
    for c in cuts {
        if let Some(last) = out.last()
            && c.0 - last.0 < min
        {
            if c.1 && !last.1 && out.len() > 1 {
                out.pop();
            } else {
                continue;
            }
        }
        out.push(c);
    }
    if out.first().is_none_or(|c| c.0 > 0.0) {
        out.insert(0, (0.0, true));
    }
    out
}

/// Bezetting van de pads per pagina tijdens het indelen.
struct Occupancy {
    used: Vec<[bool; 64]>,
    blocked: [bool; 64],
}

impl Occupancy {
    fn new(kit: Option<&Kit>) -> Self {
        let mut blocked = [false; 64];
        if let Some(k) = kit {
            for (i, b) in blocked.iter_mut().enumerate() {
                *b = k.covers(Pad::grid((i % 8) as u8, (i / 8) as u8));
            }
        }
        Self { used: vec![[false; 64]; MAX_PAGES as usize], blocked }
    }

    fn free(&self, page: usize, c: usize, r: usize) -> bool {
        c < 8 && r < 8 && !self.blocked[r * 8 + c] && !self.used[page][r * 8 + c]
    }

    fn take(&mut self, page: usize, c: usize, r: usize) {
        self.used[page][r * 8 + c] = true;
    }

    /// Eerste plek (rij voor rij) waar een blok w×h past, binnen kolommen `cols`.
    fn find_block(&self, page: usize, w: usize, h: usize, cols: (usize, usize)) -> Option<(usize, usize)> {
        for r in 0..=8usize.saturating_sub(h) {
            for c in cols.0..=cols.1.saturating_sub(w) {
                if (0..h).all(|dy| (0..w).all(|dx| self.free(page, c + dx, r + dy))) {
                    return Some((c, r));
                }
            }
        }
        None
    }

    fn first_free(&self, from_page: usize) -> Option<(usize, usize, usize)> {
        for page in from_page..MAX_PAGES as usize {
            for r in 0..8 {
                for c in 0..8 {
                    if self.free(page, c, r) {
                        return Some((page, c, r));
                    }
                }
            }
        }
        None
    }
}

/// Volgorde van de cellen binnen een blokje: verschillende vormpjes per soort deel.
fn tile_order(w: usize, h: usize, pattern: usize) -> Vec<(usize, usize)> {
    let mut out = Vec::with_capacity(w * h);
    if h == 1 {
        if pattern % 4 == 3 {
            out.extend((0..w).rev().map(|x| (x, 0)));
        } else {
            out.extend((0..w).map(|x| (x, 0)));
        }
        return out;
    }
    match pattern % 4 {
        // Z: boven links→rechts, onder links→rechts.
        0 => (0..h).for_each(|y| out.extend((0..w).map(|x| (x, y)))),
        // U: boven links→rechts, onder terug (rondje).
        1 => (0..h).for_each(|y| {
            if y % 2 == 0 {
                out.extend((0..w).map(|x| (x, y)));
            } else {
                out.extend((0..w).rev().map(|x| (x, y)));
            }
        }),
        // N: kolom voor kolom, steeds omlaag.
        2 => (0..w).for_each(|x| out.extend((0..h).map(|y| (x, y)))),
        // Spiegel-Z: rechts→links.
        _ => (0..h).for_each(|y| out.extend((0..w).rev().map(|x| (x, y)))),
    }
    out
}

fn tile_size(n: usize) -> (usize, usize) {
    match n {
        0 | 1 => (1, 1),
        2 => (2, 1),
        3 | 4 => (2, 2),
        _ => (n.div_ceil(2).min(4), 2),
    }
}

/// Maak automatisch een complete indeling voor een liedje (standaardstijl, geen drumkit).
pub fn generate(a: &Analysis, difficulty: Difficulty) -> SongMap {
    generate_with(a, difficulty, LayoutStyle::default(), None)
}

/// Maak automatisch een indeling met een gekozen stijl en eventueel een drumkit.
pub fn generate_with(a: &Analysis, difficulty: Difficulty, style: LayoutStyle, kit: Option<Kit>) -> SongMap {
    let cuts = cut_times(a, difficulty);
    let n_labels = a.label_count().max(1);
    let label_colors: Vec<Rgb> = (0..n_labels).map(|l| SECTION_PALETTE[l % SECTION_PALETTE.len()]).collect();

    // Stukjes + groepssleutel (label, positie binnen deze herhaling van het deel).
    let mut slices = Vec::with_capacity(cuts.len());
    let mut keys: Vec<(usize, usize)> = Vec::with_capacity(cuts.len());
    let mut section_slice_counter: HashMap<usize, usize> = HashMap::new();
    for (i, &(start, downbeat)) in cuts.iter().enumerate() {
        let end = cuts.get(i + 1).map(|c| c.0).unwrap_or(a.duration);
        if end - start < 0.03 {
            continue;
        }
        let bar = a.bar_at(start + 0.01);
        let section = a.section_at_bar(bar).unwrap_or(0);
        let label = a.sections.get(section).map(|s| s.label).unwrap_or(0);
        let pos = {
            let c = section_slice_counter.entry(section).or_insert(0);
            let p = *c;
            *c += 1;
            p
        };
        let beat = a.beat_at(start + 0.01);
        let strength = a.beat_strength.get(beat).copied().unwrap_or(0.5);
        keys.push((label, pos));
        slices.push(Slice { start, end, group: 0, section, downbeat, strength, with: Vec::new(), own: Vec::new() });
    }

    // Unieke sleutels per label, in volgorde van eerste verschijning.
    let mut label_order: Vec<usize> = Vec::new();
    for (label, _) in &keys {
        if !label_order.contains(label) {
            label_order.push(*label);
        }
    }
    let downbeat_of: HashMap<(usize, usize), bool> = keys.iter().zip(&slices).rev().map(|(k, s)| (*k, s.downbeat)).collect();
    let mut occ = Occupancy::new(kit.as_ref());
    let halves_ok = style == LayoutStyle::Halves && !matches!(kit.as_ref().map(|k| k.zone), Some(super::kit::Zone::LeftHalf | super::kit::Zone::RightHalf));
    let mut rng = Rng::new(a.duration.to_bits() ^ a.beats.len() as u64);
    let mut group_of_key: HashMap<(usize, usize), usize> = HashMap::new();
    let mut groups: Vec<Group> = Vec::new();
    let mut page = 0usize;
    let mut last_pad: Option<(usize, usize)> = None;
    for (rank, &label) in label_order.iter().enumerate() {
        let mut positions: Vec<usize> = keys.iter().filter(|k| k.0 == label).map(|k| k.1).collect();
        positions.sort_unstable();
        positions.dedup();
        let energy = a.sections.iter().filter(|s| s.label == label).map(|s| s.energy).fold(0.0f32, f32::max);
        let base = label_colors[label % label_colors.len()];
        // Blokjes: 4 stukjes per blok, bij Expert per maat (max 8).
        let mut tiles: Vec<Vec<usize>> = Vec::new();
        for &pos in &positions {
            let db = downbeat_of.get(&(label, pos)).copied().unwrap_or(false);
            let new_tile = match tiles.last() {
                None => true,
                Some(t) if difficulty == Difficulty::Expert => (db && !t.is_empty()) || t.len() >= 8,
                Some(t) => t.len() >= 4,
            };
            if new_tile {
                tiles.push(Vec::new());
            }
            tiles.last_mut().unwrap().push(pos);
        }
        let cols = if halves_ok { if rank % 2 == 0 { (0, 4) } else { (4, 8) } } else { (0, 8) };
        for (ti, tile) in tiles.iter().enumerate() {
            let color = if ti % 2 == 1 { base.lerp(Rgb::WHITE, 0.14).scale(0.92) } else { base };
            let mut spots: Vec<(usize, usize, usize)> = Vec::with_capacity(tile.len());
            match style {
                LayoutStyle::Rows => {
                    for _ in tile {
                        if let Some(s) = occ.first_free(page) {
                            occ.take(s.0, s.1, s.2);
                            page = s.0;
                            spots.push(s);
                        }
                    }
                }
                LayoutStyle::Scatter => {
                    for _ in tile {
                        let mut best: Option<(usize, usize, usize)> = None;
                        for _ in 0..40 {
                            let (c, r) = (rng.below(8), rng.below(8));
                            if !occ.free(page, c, r) {
                                continue;
                            }
                            let ok = last_pad.is_none_or(|(lc, lr)| {
                                let d = ((c as f32 - lc as f32).powi(2) + (r as f32 - lr as f32).powi(2)).sqrt();
                                (2.0..=5.5).contains(&d)
                            });
                            best = Some((page, c, r));
                            if ok {
                                break;
                            }
                        }
                        let s = best.or_else(|| occ.first_free(page));
                        if let Some(s) = s {
                            occ.take(s.0, s.1, s.2);
                            page = s.0;
                            last_pad = Some((s.1, s.2));
                            spots.push(s);
                        }
                    }
                }
                LayoutStyle::Patterns | LayoutStyle::Halves => {
                    let (w, h) = tile_size(tile.len());
                    let mut placed = None;
                    for p in page..MAX_PAGES as usize {
                        let found = occ.find_block(p, w, h, cols).or_else(|| if cols != (0, 8) { occ.find_block(p, w, h, (0, 8)) } else { None });
                        if let Some((c, r)) = found {
                            placed = Some((p, c, r));
                            break;
                        }
                    }
                    match placed {
                        Some((p, c, r)) => {
                            page = p;
                            for &(dx, dy) in tile_order(w, h, rank).iter().take(tile.len()) {
                                occ.take(p, c + dx, r + dy);
                                spots.push((p, c + dx, r + dy));
                            }
                        }
                        None => {
                            for _ in tile {
                                if let Some(s) = occ.first_free(page) {
                                    occ.take(s.0, s.1, s.2);
                                    page = s.0;
                                    spots.push(s);
                                }
                            }
                        }
                    }
                }
            }
            for (k, &pos) in tile.iter().enumerate() {
                // Meer dan alle pagina's vol (zeldzaam): pads delen.
                let (p, c, r) = spots.get(k).copied().unwrap_or_else(|| (MAX_PAGES as usize - 1, groups.len() % 8, (groups.len() / 8) % 8));
                let first_of_bar = downbeat_of.get(&(label, pos)).copied().unwrap_or(false);
                let lights = vec![pick_effect(energy, first_of_bar, pos, color)];
                group_of_key.insert((label, pos), groups.len());
                groups.push(Group { page: p as u8, pad: Pad::grid(c as u8, r as u8), color, lights, light_order: LayerOrder::default(), label, glow: PadGlow::default() });
            }
        }
    }
    for (s, k) in slices.iter_mut().zip(&keys) {
        s.group = group_of_key[k];
    }
    let pages = groups.iter().map(|g| g.page + 1).max().unwrap_or(1);
    SongMap {
        version: MAP_VERSION,
        difficulty,
        slices,
        groups,
        pages,
        edited: false,
        label_colors,
        style,
        kit,
        edge: Default::default(),
        drawings: Vec::new(),
        recorded_until: None,
        part: None,
        kept_lights: Vec::new(),
        chord_play: ChordPlay::First,
        focus: None,
        lent: None,
    }
}

/// Automatische keuze van een lichteffect: rustig bij zachte delen, groot bij refreinen.
pub fn pick_effect(energy: f32, downbeat: bool, pos: usize, color: Rgb) -> LightFx {
    let fx = |shape: Shape| LightFx::new(shape, color);
    if pos == 0 {
        // Begin van een deel: iets groots over de hele grid.
        return if energy > 0.7 {
            LightFx { palette: Palette::Gradient, color: Rgb::WHITE, color2: color, ..fx(Shape::Flash) }
        } else {
            LightFx { size: 2.0, direction: Direction::Auto, ..fx(Shape::Sweep) }
        };
    }
    if energy > 0.8 {
        if downbeat {
            fx(Shape::Burst)
        } else if pos.is_multiple_of(3) {
            fx(Shape::Star)
        } else {
            fx(Shape::Ripple)
        }
    } else if energy > 0.55 {
        if downbeat {
            fx(Shape::Ripple)
        } else if pos.is_multiple_of(2) {
            fx(Shape::Plus)
        } else {
            fx(Shape::Sparkle)
        }
    } else if downbeat {
        fx(Shape::Ripple)
    } else {
        fx(Shape::Glow)
    }
}

// ---------- opslag ----------

pub fn map_path(key: &str, difficulty: Difficulty) -> std::path::PathBuf {
    util::sub_dir("maps").join(format!("{key}-{difficulty:?}.json"))
}

/// Laad een eerder aangepaste indeling, of maak een nieuwe in de gekozen stijl.
pub fn load_or_generate(key: &str, a: &Analysis, difficulty: Difficulty, style: LayoutStyle) -> SongMap {
    if let Some(mut m) = util::load_json::<SongMap>(&map_path(key, difficulty))
        && m.version == MAP_VERSION
        && !m.slices.is_empty()
    {
        let _ = m.sanitize();
        if !m.slices.is_empty() {
            return m;
        }
    }
    generate_with(a, difficulty, style, None)
}

pub fn save(key: &str, map: &SongMap) {
    util::save_kept(&map_path(key, map.difficulty), map, "Cover");
}

pub fn delete_saved(key: &str, difficulty: Difficulty) {
    let _ = std::fs::remove_file(map_path(key, difficulty));
}

/// Een cover om te delen: de indeling plus waar hij bij hoort.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CoverFile {
    pub app: String,
    pub title: String,
    pub artist: String,
    pub duration: f64,
    pub map: SongMap,
}

impl CoverFile {
    /// Bewaar de cover en het originele audiobestand samen in een deelbaar ZIP-archief.
    pub fn save_with_audio(&self, path: &std::path::Path, name: &str, audio_path: &std::path::Path) -> anyhow::Result<()> {
        use anyhow::Context;
        use std::{fs::File, io, path::Path};
        use zip::{CompressionMethod, ZipWriter, write::SimpleFileOptions};

        let extension = audio_path.extension().and_then(|ext| ext.to_str()).context(t!("Het audiobestand heeft geen geldige extensie", "The audio file has no valid extension"))?;
        let mut audio = File::open(audio_path).context(t!("Het originele audiobestand kan niet worden geopend", "The original audio file cannot be opened"))?;
        let parent = path.parent().filter(|dir| !dir.as_os_str().is_empty()).unwrap_or(Path::new("."));
        let mut temporary = tempfile::NamedTempFile::new_in(parent)?;
        let mut zip = ZipWriter::new(temporary.as_file_mut());
        zip.start_file(format!("{name}.padplay"), SimpleFileOptions::default())?;
        serde_json::to_writer(&mut zip, self)?;
        let audio_options = SimpleFileOptions::default().compression_method(CompressionMethod::Stored).large_file(audio.metadata()?.len() >= u32::MAX as u64);
        zip.start_file(format!("{name}.{extension}"), audio_options)?;
        io::copy(&mut audio, &mut zip).context(t!("Het originele audiobestand kan niet worden gekopieerd", "The original audio file cannot be copied"))?;
        zip.finish()?;
        temporary.persist(path)?;
        Ok(())
    }
}

/// Grootste coverbestand in een cover-ZIP.
const MAX_COVER_BYTES: u64 = 64 * 1024 * 1024;
/// Grootste liedje in een cover-ZIP.
const MAX_COVER_AUDIO_BYTES: u64 = 2 * 1024 * 1024 * 1024;

/// Namen van het coverbestand en het liedje in een cover-ZIP (gemaakt met "Cover met liedje"):
/// precies één `.padplay` en één audiobestand, beide in de hoofdmap van het archief.
fn cover_zip_entries<R: std::io::Read + std::io::Seek>(zip: &mut zip::ZipArchive<R>) -> Option<(usize, usize)> {
    let (mut cover, mut audio) = (None, None);
    for i in 0..zip.len() {
        let entry = zip.by_index_raw(i).ok()?;
        if entry.is_dir() {
            continue;
        }
        let name = entry.enclosed_name()?;
        // Alleen bestanden in de hoofdmap; een Live-project of iets anders is geen cover-ZIP.
        if name.components().count() != 1 {
            return None;
        }
        if name.extension().is_some_and(|e| e.eq_ignore_ascii_case("padplay")) {
            if cover.replace(i).is_some() {
                return None;
            }
        } else if crate::audio::is_audio_file(&name) {
            if audio.replace(i).is_some() {
                return None;
            }
        } else {
            return None;
        }
    }
    Some((cover?, audio?))
}

/// Is dit een cover-ZIP (cover + liedje)? Leest alleen de inhoudsopgave.
pub fn is_cover_zip(path: &std::path::Path) -> bool {
    path.extension().is_some_and(|e| e.eq_ignore_ascii_case("zip"))
        && std::fs::File::open(path).ok().and_then(|f| zip::ZipArchive::new(std::io::BufReader::new(f)).ok()).is_some_and(|mut z| cover_zip_entries(&mut z).is_some())
}

/// Een cover-ZIP uitpakken: het liedje komt in `dest` (een bestaand gelijk bestand wordt
/// hergebruikt, anders een vrije naam) en de cover wordt gelezen. Geeft de cover en het pad van het
/// liedje terug.
pub fn open_cover_zip(path: &std::path::Path, dest: &std::path::Path) -> anyhow::Result<(CoverFile, std::path::PathBuf)> {
    use anyhow::{Context, bail};
    use std::io::Read;

    let file = std::fs::File::open(path).context(t!("Het ZIP-bestand kan niet worden geopend", "The ZIP file cannot be opened"))?;
    let mut zip = zip::ZipArchive::new(std::io::BufReader::new(file)).context(t!("Dit is geen geldig ZIP-bestand", "This is not a valid ZIP file"))?;
    let Some((cover_i, audio_i)) = cover_zip_entries(&mut zip) else { bail!(t!("Dit ZIP-bestand is geen PadPlay-cover met liedje", "This ZIP file is not a PadPlay cover with a song")) };
    let cover: CoverFile = {
        let entry = zip.by_index(cover_i)?;
        if entry.size() > MAX_COVER_BYTES {
            bail!(t!("Het coverbestand in de ZIP is te groot", "The cover file in the ZIP is too large"));
        }
        let mut text = Vec::new();
        entry.take(MAX_COVER_BYTES + 1).read_to_end(&mut text)?;
        serde_json::from_slice(&text).context(t!("Het coverbestand in de ZIP is beschadigd", "The cover file in the ZIP is damaged"))?
    };
    let mut entry = zip.by_index(audio_i)?;
    let size = entry.size();
    if size > MAX_COVER_AUDIO_BYTES {
        bail!(t!("Het liedje in de ZIP is te groot", "The song in the ZIP is too large"));
    }
    let name = entry.enclosed_name().and_then(|n| n.file_name().map(std::ffi::OsStr::to_os_string)).context(t!("Ongeldige bestandsnaam in de ZIP", "Invalid file name in the ZIP"))?;
    std::fs::create_dir_all(dest).context(t!("De muziekmap kan niet worden aangemaakt", "The music folder cannot be created"))?;
    let wanted = dest.join(&name);
    // Hetzelfde liedje staat er al (zelfde naam en grootte): niet nog eens neerzetten.
    if std::fs::metadata(&wanted).is_ok_and(|m| m.len() == size) {
        return Ok((cover, wanted));
    }
    let stem = wanted.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let ext = wanted.extension().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let target = (1..1000)
        .map(|n| if n == 1 { wanted.clone() } else { dest.join(format!("{stem} ({n}).{ext}")) })
        .find(|p| !p.exists())
        .context(t!("Geen vrije bestandsnaam in de muziekmap", "No free file name in the music folder"))?;
    let mut temporary = tempfile::NamedTempFile::new_in(dest)?;
    let copied = std::io::copy(&mut (&mut entry).take(MAX_COVER_AUDIO_BYTES + 1), temporary.as_file_mut()).context(t!("Het liedje kan niet worden uitgepakt", "The song cannot be unpacked"))?;
    if copied != size {
        bail!(t!("Het liedje in de ZIP is beschadigd", "The song in the ZIP is damaged"));
    }
    temporary.persist_noclobber(&target)?;
    Ok((cover, target))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::analysis;
    use crate::song::kit::{Kit, Zone};

    fn song() -> Analysis {
        analysis::analyze(&analysis::tests::synth_song(120.0, 32, 22050))
    }

    #[test]
    fn the_pad_color_can_stay_only_after_a_press_and_move() {
        let red = Rgb::RED;
        // Standaard: altijd zwak, zoals vroeger.
        let always = PadGlow::default();
        assert!(always.is_default());
        assert_eq!(always.color(red, 0.2, 5.0, None, None), Some(red.scale(0.2)));
        // Na een druk, 1 seconde, uitdoven in 0,5 s.
        let press = PadGlow { show: PadShow::Press, stay: 1.0, fade: 0.5, ..PadGlow::default() };
        assert_eq!(press.color(red, 0.2, 5.0, None, None), None, "zonder druk donker");
        assert_eq!(press.color(red, 0.2, 5.5, Some(5.0), None), Some(red), "fel na de druk");
        let fading = press.color(red, 0.2, 6.25, Some(5.0), None).unwrap();
        assert!(fading.r > 0 && fading.r < 255, "dooft uit: {fading:?}");
        assert_eq!(press.color(red, 0.2, 6.6, Some(5.0), None), None);
        // Tot de volgende pad: blijft branden tot er een andere pad is ingedrukt.
        let until = PadGlow { stay: 0.0, fade: 0.0, ..press };
        assert_eq!(until.color(red, 0.2, 60.0, Some(5.0), None), Some(red));
        assert_eq!(until.color(red, 0.2, 60.0, Some(5.0), Some(8.0)), None);
        assert_eq!(until.color(red, 0.2, 7.0, Some(5.0), Some(8.0)), Some(red));
        // Regenboog: de kleur loopt door; nooit: donker.
        let rainbow = PadGlow { anim: PadAnim::Rainbow, speed: 1.0, ..until };
        assert_ne!(rainbow.color(red, 0.2, 5.25, Some(5.0), None), rainbow.color(red, 0.2, 5.6, Some(5.0), None));
        assert_eq!(PadGlow { show: PadShow::Off, ..PadGlow::default() }.color(red, 0.2, 1.0, Some(0.5), None), None);
        // Oude bestanden zonder `glow` lezen gewoon (standaard).
        let g: Group = serde_json::from_str(r#"{"page":0,"pad":{"x":1,"y":1},"color":{"r":1,"g":2,"b":3},"lights":[],"label":0}"#).unwrap();
        assert!(g.glow.is_default());
    }

    #[test]
    fn a_button_keeps_its_lights_when_its_pad_empties_and_gets_them_back() {
        let a = song();
        let mut m = generate(&a, Difficulty::Normal);
        let g = m.slices[0].group;
        let (page, pad) = (m.groups[g].page, m.groups[g].pad);
        let fx = vec![crate::lights::LightFx::drawn(77)];
        m.groups[g].lights = fx.clone();
        // Alle stukjes van deze knop naar een andere pad (zoals bij opnieuw opnemen).
        let other = m.slices.iter().map(|s| s.group).find(|&o| o != g).unwrap();
        for s in m.slices.iter_mut().filter(|s| s.group == g) {
            s.group = other;
        }
        m.remove_unused_groups();
        assert!(m.group_at(page, pad).is_none(), "de knop is leeg");
        assert_eq!(m.kept_lights.len(), 1, "maar zijn lichten zijn bewaard");
        // Er komt weer een stukje op die knop, nog zonder licht: de lichten komen terug.
        m.groups.push(Group { page, pad, color: PLAIN, lights: Vec::new(), light_order: LayerOrder::default(), label: 0, glow: PadGlow::default() });
        m.slices[0].group = m.groups.len() - 1;
        assert_eq!(m.restore_kept_lights(), 1);
        assert_eq!(m.groups[m.group_at(page, pad).unwrap()].lights, fx);
        assert!(m.kept_lights.is_empty());
        // De tekening van bewaarde lichten blijft in de cover.
        m.kept_lights.push(KeptLights { page: 9, pad, lights: fx.clone(), order: LayerOrder::default() });
        let d = crate::lights::drawing::Drawing { id: 77, ..crate::lights::drawing::Drawing::new("x") };
        m.keep_drawings(std::slice::from_ref(&d));
        assert!(m.drawings.iter().any(|x| x.id == 77));
    }

    #[test]
    fn cover_zip_keeps_track_name_and_original_audio() {
        use std::{fs, io::Read};

        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("anoniem.flac");
        let destination = dir.path().join("cover.zip");
        let audio = b"fLaC original audio";
        fs::write(&source, audio).unwrap();
        let a = song();
        let cover = CoverFile { app: "PadPlay".into(), title: "Liedje".into(), artist: "Artiest".into(), duration: a.duration, map: generate(&a, Difficulty::Normal) };
        cover.save_with_audio(&destination, "Artiest – Liedje", &source).unwrap();
        assert!(cover.save_with_audio(&destination, "Artiest – Liedje", &dir.path().join("ontbreekt.flac")).is_err());

        let mut archive = zip::ZipArchive::new(fs::File::open(destination).unwrap()).unwrap();
        assert_eq!(archive.len(), 2);
        let entry = archive.by_name("Artiest – Liedje.padplay").unwrap();
        let restored: CoverFile = serde_json::from_reader(entry).unwrap();
        assert_eq!(restored.title, cover.title);
        assert_eq!(restored.artist, cover.artist);
        assert_eq!(restored.map.groups, cover.map.groups);
        let mut restored_audio = Vec::new();
        archive.by_name("Artiest – Liedje.flac").unwrap().read_to_end(&mut restored_audio).unwrap();
        assert_eq!(restored_audio, audio);
        drop(archive);

        // Terug openen: het liedje komt in de muziekmap, een tweede keer wordt het hergebruikt.
        let zip = dir.path().join("cover.zip");
        assert!(is_cover_zip(&zip));
        let music = dir.path().join("muziek");
        let (opened, song) = open_cover_zip(&zip, &music).unwrap();
        assert_eq!(opened.title, "Liedje");
        assert_eq!(song, music.join("Artiest – Liedje.flac"));
        assert_eq!(fs::read(&song).unwrap(), audio);
        let (_, again) = open_cover_zip(&zip, &music).unwrap();
        assert_eq!(again, song);
        // Een ander bestand met dezelfde naam blijft staan: het liedje krijgt een vrije naam.
        fs::write(&song, b"ander liedje").unwrap();
        let (_, other) = open_cover_zip(&zip, &music).unwrap();
        assert_eq!(other, music.join("Artiest – Liedje (2).flac"));
        assert_eq!(fs::read(&song).unwrap(), b"ander liedje");
    }

    #[test]
    fn other_zips_are_not_cover_zips() {
        use std::io::Write;
        let dir = tempfile::tempdir().unwrap();
        let make = |name: &str, entries: &[&str]| {
            let p = dir.path().join(name);
            let mut z = zip::ZipWriter::new(std::fs::File::create(&p).unwrap());
            for e in entries {
                z.start_file(*e, zip::write::SimpleFileOptions::default()).unwrap();
                z.write_all(b"{}").unwrap();
            }
            z.finish().unwrap();
            p
        };
        assert!(!is_cover_zip(&make("project.zip", &["Liedje Project/Liedje.als", "Liedje Project/a.wav"])));
        assert!(!is_cover_zip(&make("los.zip", &["a.padplay"])));
        assert!(!is_cover_zip(&make("twee.zip", &["a.padplay", "a.wav", "b.wav"])));
        assert!(!is_cover_zip(&make("pad.zip", &["../a.padplay", "a.wav"])));
        assert!(is_cover_zip(&make("goed.zip", &["a.padplay", "a.wav"])));
        assert!(open_cover_zip(&make("kapot.zip", &["a.padplay", "a.wav"]), &dir.path().join("m")).is_err());
    }

    fn check_valid(m: &SongMap, a: &Analysis) {
        assert!(!m.slices.is_empty());
        assert_eq!(m.slices[0].start, 0.0);
        assert!((m.slices.last().unwrap().end - a.duration).abs() < 1e-9);
        for w in m.slices.windows(2) {
            assert!((w[0].end - w[1].start).abs() < 1e-9, "gat tussen stukjes");
        }
        for (i, g) in m.groups.iter().enumerate() {
            assert!(g.pad.is_grid());
            for h in &m.groups[i + 1..] {
                assert!(!(g.placed() && g.page == h.page && g.pad == h.pad), "dubbele plek {:?}", g.pad);
            }
        }
        assert!(m.slices.iter().all(|s| s.group < m.groups.len()));
        assert!(m.pages >= 1 && m.pages <= MAX_PAGES);
    }

    #[test]
    fn damaged_cover_is_repaired_not_crashing() {
        let a = song();
        let mut m = generate(&a, Difficulty::Normal);
        let n = m.groups.len();
        m.slices[0].group = n + 5; // ongeldige groep
        m.slices[1].end = f64::NAN; // onmogelijke tijd
        m.groups[0].page = 200; // pagina die niet bestaat
        m.groups[1].pad = Pad::top(0); // geen speelpad
        m.groups[2].label = 99; // label zonder kleur
        m.pages = 0;
        m.kit = Some(Kit {
            zone: Zone::default(),
            melody_only: false,
            pads: Vec::new(),
            hits: vec![crate::song::kit::KitHit { time: 1.0, pad: 999, strength: 1.0, raw: None, free: false }],
            guide_hits: false,
            auto_drums: false,
            ..Default::default()
        });
        let notes = m.sanitize();
        assert!(notes.len() >= 3, "{notes:?}");
        assert!(m.slices.iter().all(|s| s.group < m.groups.len() && s.end > s.start));
        assert!(m.groups.iter().all(|g| !g.placed() || (g.page < MAX_PAGES && g.pad.is_grid())));
        assert!(m.label_colors.len() > 99);
        assert!(m.pages >= 1 && m.pages <= MAX_PAGES);
        let k = m.kit.as_ref().unwrap();
        assert!(k.hits.iter().all(|h| h.pad < k.pads.len()));
        // Een gezonde indeling blijft ongemoeid.
        let mut ok = generate(&a, Difficulty::Normal);
        let copy = ok.clone();
        assert!(ok.sanitize().is_empty());
        assert_eq!(ok, copy);
    }

    #[test]
    fn slices_cover_whole_song() {
        let a = song();
        for d in Difficulty::ALL {
            let m = generate(&a, d);
            check_valid(&m, &a);
            // Gemiddelde lengte past bij de moeilijkheid (120 BPM → 0,5 s per tel).
            let avg = a.duration / m.slices.len() as f64;
            let expected = 0.5 * d.beats_per_slice();
            if d == Difficulty::Expert {
                assert!((0.24..=0.55).contains(&avg), "Expert: gem {avg:.2}s");
            } else {
                assert!((avg - expected).abs() < expected * 0.35, "{d:?}: gem {avg:.2}s, verwacht {expected:.2}s");
            }
            // Nooit sneller dan het minimum.
            let shortest = m.slices[..m.slices.len() - 1].iter().map(|s| s.duration()).fold(f64::MAX, f64::min);
            assert!(shortest >= d.min_slice().min(0.5 * d.beats_per_slice() * 0.75) - 1e-6, "{d:?}: {shortest}");
        }
    }

    #[test]
    fn every_style_is_valid_and_repeats_share_pads() {
        let a = song();
        for style in LayoutStyle::ALL {
            for d in Difficulty::ALL {
                let m = generate_with(&a, d, style, None);
                check_valid(&m, &a);
                assert!(m.groups.len() * 2 <= m.slices.len(), "{style:?} {d:?}: {} groepen, {} stukjes", m.groups.len(), m.slices.len());
            }
        }
    }

    #[test]
    fn patterns_keep_consecutive_pads_close() {
        let a = song();
        let m = generate_with(&a, Difficulty::Hard, LayoutStyle::Patterns, None);
        // Opeenvolgende stukjes liggen bijna altijd naast elkaar (zelfde blokje).
        let mut near = 0;
        let mut total = 0;
        for w in m.slices.windows(2) {
            let (g0, g1) = (&m.groups[w[0].group], &m.groups[w[1].group]);
            if g0.page == g1.page && g0.label == g1.label {
                total += 1;
                if g0.pad.distance(g1.pad) <= 1.5 {
                    near += 1;
                }
            }
        }
        assert!(near * 10 >= total * 6, "{near}/{total} dichtbij");
        // Rijen-stijl is anders dan patronen.
        let rows = generate_with(&a, Difficulty::Hard, LayoutStyle::Rows, None);
        assert_ne!(rows.groups.iter().map(|g| g.pad).collect::<Vec<_>>(), m.groups.iter().map(|g| g.pad).collect::<Vec<_>>());
    }

    #[test]
    fn drums_can_be_edited_like_the_other_pads() {
        let mut m = generate_with(&song(), Difficulty::Normal, LayoutStyle::Patterns, None);
        let pad = m.drum_spots(1)[0];
        let mut kit = Kit { zone: Zone::Free, ..Default::default() };
        kit.add_drum(crate::analysis::stems::DrumKind::Kick, pad, None, &[]);
        m.kit = Some(kit);
        m.make_room(pad, None);
        let (before, n) = (m.clone(), m.groups.len());
        // Lenen en meteen terug verandert niets.
        m.lend_drums(0);
        let g = m.group_at(0, pad).unwrap();
        assert_eq!((g, m.lent_drum(g), m.lent_drum(0)), (n, Some(0), None));
        assert_eq!(m.take_back_drums(), Some(0));
        assert_eq!(m, before);
        // Een ander licht en een andere kleur komen bij de drum terecht.
        m.lend_drums(0);
        m.groups[g].lights = vec![LightFx::new(crate::lights::Shape::Ripple, Rgb::WHITE)];
        m.groups[g].light_order = LayerOrder::Sequential;
        m.set_group_color(g, Rgb::new(1, 2, 3));
        m.take_back_drums();
        let p = &m.kit.as_ref().unwrap().pads[0];
        assert_eq!((m.groups.len(), p.lights.len(), p.order, p.color), (n, 1, LayerOrder::Sequential, Rgb::new(1, 2, 3)));
        // Een kleurthema laat de drums met rust; één kleur voor alles niet.
        for (theme, want) in [(vec![Rgb::WHITE, Rgb::new(9, 9, 9)], Rgb::new(1, 2, 3)), (vec![Rgb::new(7, 7, 7)], Rgb::new(7, 7, 7))] {
            m.lend_drums(0);
            m.apply_color_theme(&theme);
            m.take_back_drums();
            assert_eq!(m.kit.as_ref().unwrap().pads[0].color, want);
        }
    }

    #[test]
    fn a_drum_takes_a_pad_and_gives_it_back() {
        use crate::analysis::stems::DrumKind;
        let a = song();
        let mut m = generate_with(&a, Difficulty::Normal, LayoutStyle::Patterns, None);
        let before: Vec<(u8, Pad)> = m.groups.iter().map(|g| (g.page, g.pad)).collect();
        let (busy, page) = m.groups.iter().find(|g| g.placed()).map(|g| (g.pad, g.page)).unwrap();
        let mut kit = Kit { zone: Zone::Free, ..Default::default() };
        let spot = m.drum_spots(1)[0];
        kit.add_drum(DrumKind::Kick, spot, None, &[]);
        m.kit = Some(kit);
        m.make_room(spot, None);
        // Op een pad met een stukje: dat stukje gaat opzij en speelt nog steeds.
        assert!(m.place_drum(0, busy));
        assert!(m.group_at(page, busy).is_none() && m.in_kit_zone(busy));
        assert!(m.groups.iter().all(|g| !g.placed() || g.pad != busy));
        assert_eq!(m.unplaced_count(), before.iter().filter(|b| b.0 == UNPLACED).count());
        // Nog een keer verplaatsen: het eerste stukje gaat terug.
        let next = m.groups.iter().find(|g| g.placed() && g.pad != busy).map(|g| g.pad).unwrap();
        assert!(m.place_drum(0, next));
        assert!(m.group_at(page, busy).is_some());
        // Drum weg: alles staat weer zoals het stond.
        m.set_kit(None);
        assert_eq!(m.groups.iter().map(|g| (g.page, g.pad)).collect::<Vec<_>>(), before);
    }

    #[test]
    fn a_part_cuts_the_first_and_last_piece() {
        let a = song();
        let mut m = generate_with(&a, Difficulty::Normal, LayoutStyle::Patterns, None);
        assert_eq!(m.played(), 0..m.slices.len());
        let (s2, s5) = (m.slices[2].clone(), m.slices[5].clone());
        let (from, to) = ((s2.start + s2.end) / 2.0, (s5.start + s5.end) / 2.0);
        m.part = Some((from, to));
        assert_eq!(m.played(), 2..6);
        assert_eq!((m.span(2), m.span(5)), ((from, s2.end), (s5.start, to)));
        assert_eq!(m.span(0), (m.slices[0].start, m.slices[0].end));
        m.part = Some((3.0, f64::NAN));
        assert!(!m.sanitize().is_empty() && m.part.is_none());
    }

    #[test]
    fn kit_zone_stays_free() {
        let a = song();
        for zone in Zone::ALL {
            let kit = Kit { zone, ..Default::default() };
            let m = generate_with(&a, Difficulty::Normal, LayoutStyle::Patterns, Some(kit));
            check_valid(&m, &a);
            assert!(m.groups.iter().all(|g| !zone.contains(g.pad)), "{zone:?}");
            assert!(m.free_spot(0).is_some_and(|(_, p)| !zone.contains(p)));
        }
    }

    /// Eén druk een ander licht geven raakt de andere drukken en de pad niet, en het overleeft
    /// bewaren, kleuren, knippen en opnieuw opnemen.
    #[test]
    fn one_press_can_have_its_own_light() {
        use crate::lights::Shape;
        let a = song();
        let style = RecordStyle { color: RecColor::Plain, lights: false };
        let (p, q) = (Pad::grid(0, 0), Pad::grid(3, 3));
        let takes: Vec<(f64, u8, Pad)> = vec![(0.0, 0, p), (2.0, 0, p), (4.0, 0, q), (6.0, 0, p)];
        let mut m = SongMap::from_recording(&a, Difficulty::Normal, &takes, 8.0, style).unwrap();
        let g = m.group_at(0, p).unwrap();
        let (base, red) = (LightFx::new(Shape::Ripple, Rgb::WHITE), LightFx::new(Shape::Burst, Rgb::RED));
        m.groups[g].lights = vec![base];
        let presses = m.presses_of(g);
        let mine: Vec<usize> = presses.iter().copied().filter(|&i| m.slices[i].start < 8.0).collect();
        assert_eq!(mine.len(), 3);
        // Alleen kijken verandert niets.
        let before = m.clone();
        assert!(m.focus_press(mine[1], g));
        assert!(!m.has_press_light(mine[1], g));
        assert_eq!(m.unfocus_press(), Some((mine[1], g)));
        assert_eq!(m, before);
        // Druk 2 rood maken; ook tijdens het bewerken kloppen de andere drukken.
        m.focus_press(mine[1], g);
        m.groups[g].lights = vec![red];
        assert_eq!(m.press_lights(mine[0], g).0, &[base]);
        assert_eq!(m.press_lights(mine[1], g).0, &[red]);
        assert!(m.has_press_light(mine[1], g));
        m.unfocus_press();
        assert_eq!(m.groups[g].lights, vec![base]);
        assert_eq!((m.press_lights(mine[0], g).0, m.press_lights(mine[1], g).0, m.press_lights(mine[2], g).0), (&[base][..], &[red][..], &[base][..]));
        // Bewaren en openen; een oude cover zonder dit veld blijft ook werken.
        let again: SongMap = serde_json::from_str(&serde_json::to_string(&m).unwrap()).unwrap();
        assert_eq!(again.groups, m.groups);
        assert!(again.slices.iter().zip(&m.slices).all(|(x, y)| x.own == y.own));
        assert!(!serde_json::to_string(&before).unwrap().contains("\"own\""));
        // Padkleur veranderen: lichten in de padkleur gaan mee, rood blijft rood.
        m.set_group_color(g, Rgb::WHITE);
        m.set_group_color(g, Rgb::BLUE);
        assert_eq!(m.press_lights(mine[1], g).0[0].color, Rgb::RED);
        // Opnieuw opnemen: druk 2 houdt zijn eigen licht.
        assert!(m.apply_recording(&takes, 8.0, &a, style));
        let g = m.group_at(0, p).unwrap();
        let now = m.presses_of(g);
        assert!(m.has_press_light(now[1], g) && !m.has_press_light(now[0], g) && !m.has_press_light(now[2], g));
        // Een eigen pad voor dat stukje neemt zijn licht mee.
        let mut d = m.clone();
        let new = d.detach_slice(now[1]).unwrap();
        assert_eq!(d.groups[new].lights[0].color, Rgb::RED);
        assert!(d.slices.iter().all(|s| s.own.is_empty()));
        // Weer gelijk aan de pad.
        m.clear_press_light(now[1], g);
        assert!(m.slices.iter().all(|s| s.own.is_empty()));
    }

    #[test]
    fn recording_becomes_the_layout() {
        let a = song();
        let mut m = generate(&a, Difficulty::Normal);
        let presses = vec![(2.0, 0, Pad::grid(0, 0)), (2.5, 0, Pad::grid(1, 0)), (3.0, 1, Pad::grid(0, 0)), (3.5, 0, Pad::grid(0, 0))];
        assert!(m.apply_recording(&presses, 4.0, &a, RecordStyle { color: RecColor::Sections, lights: true }));
        check_valid(&m, &a);
        let at = |t: f64| {
            let s = &m.slices[m.slice_at_time(t).unwrap()];
            let g = &m.groups[s.group];
            (g.page, g.pad, s.start)
        };
        // Knipmomenten liggen op de dichtstbijzijnde tel of aanslag (binnen 40 ms).
        let snap = |t: f64| a.snap_point(t, REC_SNAP);
        assert_eq!(at(2.1), (0, Pad::grid(0, 0), snap(2.0)));
        assert_eq!(at(2.6), (0, Pad::grid(1, 0), snap(2.5)));
        assert_eq!(at(3.2), (1, Pad::grid(0, 0), snap(3.0)));
        assert_eq!(at(3.7).0, 0);
        assert!(m.pages >= 2);
        // Na het einde van de opname is alles zoals het was.
        assert!(m.slice_at_time(5.0).is_some());
    }

    #[test]
    fn pads_recorded_together_share_one_piece() {
        let a = song();
        let mut m = generate(&a, Difficulty::Normal);
        // Drie pads (bijna) tegelijk, dan één pad alleen.
        let presses = vec![(2.0, 0, Pad::grid(0, 0)), (2.02, 0, Pad::grid(1, 1)), (2.03, 1, Pad::grid(2, 2)), (2.04, 0, Pad::grid(0, 0)), (3.0, 0, Pad::grid(5, 5))];
        assert!(m.apply_recording(&presses, 4.0, &a, RecordStyle::default()));
        check_valid(&m, &a);
        let s = &m.slices[m.slice_at_time(2.5).unwrap()];
        let pads: Vec<(u8, Pad)> = s.groups().map(|g| (m.groups[g].page, m.groups[g].pad)).collect();
        assert_eq!(pads, vec![(0, Pad::grid(0, 0)), (0, Pad::grid(1, 1)), (1, Pad::grid(2, 2))]);
        assert!(m.slices.iter().all(|x| x.start < 2.5 || x.start > 2.9 || x.start == s.start), "geen extra knip in het akkoord");
        // Groepen die alleen in een akkoord zitten, blijven bestaan (en indexen kloppen na opruimen).
        let mut m2 = m.clone();
        m2.remove_unused_groups();
        let s2 = &m2.slices[m2.slice_at_time(2.5).unwrap()];
        assert_eq!(s2.groups().map(|g| m2.groups[g].pad).collect::<Vec<_>>(), vec![Pad::grid(0, 0), Pad::grid(1, 1), Pad::grid(2, 2)]);
        // In Jam speelt elke pad van het akkoord dit stukje.
        let mate = m2.group_at(1, Pad::grid(2, 2)).unwrap();
        assert_eq!(m2.representative_slice(mate), m2.slice_at_time(2.5));
        // Bewaren en terugladen houdt het akkoord.
        let back: SongMap = serde_json::from_str(&serde_json::to_string(&m2).unwrap()).unwrap();
        let shape = |m: &SongMap| m.slices.iter().map(|x| (x.group, x.with.clone())).collect::<Vec<_>>();
        assert_eq!(shape(&back), shape(&m2));
    }

    #[test]
    fn pads_can_be_added_to_and_taken_from_a_piece() {
        let a = song();
        let mut m = generate(&a, Difficulty::Normal);
        let free: Vec<Pad> = (0..8).flat_map(|y| (0..8).map(move |x| Pad::grid(x, y))).filter(|p| m.group_at(0, *p).is_none()).take(1).collect();
        let main = m.slices[2].group;
        let other = m.slices[0].group;
        let other_pad = (m.groups[other].page, m.groups[other].pad);
        // Een lege pad erbij: nieuwe pad in de kleur van de hoofdpad.
        let g = m.add_to_chord(2, 0, free[0]).unwrap();
        assert_eq!(m.groups[g].color, m.groups[main].color);
        // Een bestaande pad erbij; dezelfde nog eens of de hoofdpad zelf kan niet.
        assert_eq!(m.add_to_chord(2, other_pad.0, other_pad.1), Some(other));
        assert!(m.add_to_chord(2, other_pad.0, other_pad.1).is_none());
        assert!(m.add_to_chord(2, m.groups[main].page, m.groups[main].pad).is_none());
        assert_eq!(m.slices[2].with, vec![g, other]);
        // Hoofdpad wisselen.
        assert!(m.make_chord_main(2, other));
        assert_eq!((m.slices[2].group, m.slices[2].with.clone()), (other, vec![g, main]));
        // De nieuwe pad weer weg: hij had verder niets, dus verdwijnt hij.
        let n = m.groups.len();
        let gp = m.groups[g].pad;
        assert!(m.remove_from_chord(2, g));
        assert_eq!(m.groups.len(), n - 1);
        assert!(m.group_at(0, gp).is_none());
        check_valid(&m, &a);
    }

    #[test]
    fn recorded_presses_snap_to_the_music() {
        let a = song();
        let beat = a.beats.iter().copied().find(|b| *b > 2.0).unwrap();
        let mut m = generate(&a, Difficulty::Normal);
        // 30 ms te laat en 25 ms te vroeg: de knip valt op de tel.
        let presses = vec![(beat + 0.03, 0, Pad::grid(0, 0)), (beat + 1.0 - 0.025, 0, Pad::grid(1, 0))];
        assert!(m.apply_recording(&presses, beat + 2.0, &a, RecordStyle { color: RecColor::Sections, lights: true }));
        check_valid(&m, &a);
        let s = &m.slices[m.slice_at_time(beat + 0.1).unwrap()];
        assert!((s.start - beat).abs() < 1e-9 || a.onsets.iter().any(|o| (o.0 - s.start).abs() < 1e-9), "start {} tel {}", s.start, beat);
        assert!((s.start - (beat + 0.03)).abs() > 1e-6, "niet meer op het menselijke moment");
        // Zonder tel of aanslag in de buurt blijft een tijd staan.
        let empty = crate::analysis::Analysis { beats: Vec::new(), onsets: Vec::new(), ..a.clone() };
        assert_eq!(empty.snap_point(1.234, 0.04), 1.234);
    }

    #[test]
    fn editing_operations() {
        let a = song();
        let mut m = generate(&a, Difficulty::Easy);
        let n = m.slices.len();
        let mid = (m.slices[3].start + m.slices[3].end) / 2.0;
        assert!(m.split_slice(3, mid));
        assert_eq!(m.slices.len(), n + 1);
        assert!(m.merge_with_next(3));
        assert_eq!(m.slices.len(), n);
        let old = m.slices[5].start;
        m.move_cut(5, old + 0.1);
        assert!((m.slices[5].start - old - 0.1).abs() < 1e-9);
        assert!((m.slices[4].end - m.slices[5].start).abs() < 1e-9);
        let (p0, pad0) = (m.groups[0].page, m.groups[0].pad);
        let (p1, pad1) = (m.groups[1].page, m.groups[1].pad);
        m.move_group(0, p1, pad1);
        assert_eq!((m.groups[1].page, m.groups[1].pad), (p0, pad0));
        assert!(m.edited);
    }

    #[test]
    fn new_version_from_empty_launchpad() {
        let a = song();
        let presses = [(1.0, 0, Pad::grid(0, 0)), (2.0, 0, Pad::grid(1, 0)), (3.0, 1, Pad::grid(0, 0)), (4.0, 0, Pad::grid(0, 0))];
        let m = SongMap::from_recording(&a, Difficulty::Normal, &presses, 5.0, RecordStyle::default()).unwrap();
        check_valid(&m, &a);
        let placed: Vec<&Group> = m.groups.iter().filter(|g| g.placed()).collect();
        assert_eq!(placed.len(), 3, "zelfde pad + pagina = zelfde groep");
        assert_eq!(m.pages, 2);
        assert_eq!(m.slices[0].start, 0.0);
        // Niets zelf ingevuld: geen automatische kleuren of lichten.
        assert!(placed.iter().all(|g| g.color == PLAIN && g.lights.is_empty()));
        // Vóór de eerste druk en na het stoppen staat nog niets op een pad.
        let group_at = |t: f64| &m.groups[m.slices[m.slice_at_time(t).unwrap()].group];
        assert!(!group_at(0.5).placed(), "intro staat nog op geen pad");
        assert!(group_at(4.5).placed());
        assert!(!group_at(6.0).placed(), "na het stoppen staat nog niets op een pad");
        // Eigen kleur.
        let own = Rgb::new(10, 200, 30);
        let m2 = SongMap::from_recording(&a, Difficulty::Normal, &presses, 5.0, RecordStyle { color: RecColor::Own(own), lights: false }).unwrap();
        assert!(m2.groups.iter().filter(|g| g.placed()).all(|g| g.color == own));
        assert!(SongMap::from_recording(&a, Difficulty::Normal, &[], 5.0, RecordStyle::default()).is_none());
        // Stijl kopiëren neemt kleur en lichten mee.
        let mut m = m;
        m.groups[0].color = Rgb::new(9, 9, 9);
        m.copy_style(0, &[1, 2]);
        assert!(m.groups[..3].iter().all(|g| g.color == Rgb::new(9, 9, 9) && g.lights == m.groups[0].lights));
    }

    #[test]
    fn used_drawings_travel_with_the_cover() {
        use crate::lights::drawing::Drawing;
        let a = song();
        let mut m = generate(&a, Difficulty::Normal);
        let used = Drawing::new("gebruikt");
        let unused = Drawing::new("niet gebruikt");
        m.groups[0].lights = vec![crate::lights::LightFx::drawn(used.id)];
        m.keep_drawings(&[used.clone(), unused.clone()]);
        assert_eq!(m.drawings, vec![used.clone()], "alleen wat de pads gebruiken");
        // Uit de eigen bibliotheek verwijderd: de cover houdt zijn kopie.
        m.keep_drawings(&[]);
        assert_eq!(m.drawings, vec![used]);
        m.groups[0].lights.clear();
        m.keep_drawings(std::slice::from_ref(&unused));
        assert!(m.drawings.is_empty());
        // Een getekende randanimatie gaat ook mee.
        let edge = Drawing::new("rand");
        m.edge.set(crate::lights::edge::LOGO, Some(crate::lights::edge::EdgeLook::drawn(edge.id)));
        m.keep_drawings(&[edge.clone(), unused]);
        assert_eq!(m.drawings, vec![edge]);
    }

    #[test]
    fn shuffle_keeps_pads_and_changes_order() {
        let a = song();
        let base = generate(&a, Difficulty::Normal);
        let mut m = base.clone();
        m.shuffle_pads(42);
        check_valid(&m, &a);
        for page in 0..m.pages {
            let mut before: Vec<Pad> = base.groups.iter().filter(|g| g.page == page).map(|g| g.pad).collect();
            let mut after: Vec<Pad> = m.groups.iter().filter(|g| g.page == page).map(|g| g.pad).collect();
            before.sort_by_key(|p| (p.x, p.y));
            after.sort_by_key(|p| (p.x, p.y));
            assert_eq!(before, after, "zelfde pads in gebruik");
        }
        assert!(m.groups.iter().zip(&base.groups).any(|(a, b)| a.pad != b.pad), "volgorde is anders");
        let mut again = base.clone();
        again.shuffle_pads(42);
        assert_eq!(again, m, "zelfde seed = zelfde volgorde");
    }

    #[test]
    fn chop_keeps_pieces_on_the_same_pad() {
        let a = song();
        let mut m = generate(&a, Difficulty::Normal);
        let (n, s0, groups) = (m.slices.len(), m.slices[0].clone(), m.groups.len());
        let cuts: Vec<f64> = (1..4).map(|k| s0.start + s0.duration() * k as f64 / 4.0).collect();
        assert_eq!(m.chop_slice(0, &cuts), 3);
        assert_eq!(m.slices.len(), n + 3);
        assert_eq!(m.groups.len(), groups, "geen nieuwe pads");
        for w in m.slices[..4].windows(2) {
            assert_eq!(w[0].group, w[1].group);
            assert!((w[0].end - w[1].start).abs() < 1e-9);
        }
        assert!((m.slices[3].end - s0.end).abs() < 1e-9);
        // Te dicht bij de rand of bij elkaar: niets doen.
        assert_eq!(m.chop_slice(0, &[m.slices[0].start + 0.01]), 0);
    }

    #[test]
    fn continue_on_pad_moves_the_next_pieces_onto_it() {
        let a = song();
        let mut m = generate(&a, Difficulty::Normal);
        let g = m.slices[0].group;
        let pad = m.groups[g].pad;
        let next: Vec<f64> = m.slices[1..3].iter().map(|s| s.start).collect();
        let (moved, g2) = m.continue_on_pad(g, Some(2));
        assert!(moved >= 2, "{moved}");
        assert_eq!(m.groups[g2].pad, pad, "dezelfde pad");
        for t in next {
            let i = m.slice_at_time(t + 0.01).unwrap();
            assert_eq!(m.slices[i].group, g2, "stukje op {t:.2} staat nu ook op deze pad");
        }
        // Elk stukje houdt zijn eigen stuk muziek: geen herhaling van hetzelfde stukje.
        assert!(m.slices.windows(2).all(|w| (w[0].end - w[1].start).abs() < 1e-9));
        // Tot het eind van het deel.
        let sec = m.slices[0].section;
        let (_, g3) = m.continue_on_pad(g2, None);
        assert!(m.slices.iter().take_while(|s| s.section == sec).all(|s| s.group == g3));
    }

    #[test]
    fn chop_group_makes_taps_per_beat_on_every_repeat() {
        let a = song();
        let mut m = generate(&a, Difficulty::Easy);
        let g = m.slices[0].group;
        let before = m.slices.iter().filter(|s| s.group == g).count();
        let extra = m.chop_group(g, &a, 1.0);
        assert!(extra >= before, "elk stukje van een maat wordt minstens 2 tikken: {extra}");
        assert_eq!(m.slices.iter().filter(|s| s.group == g).count(), before + extra);
    }

    #[test]
    fn beat_cuts_follow_any_step_in_beats() {
        let a = song();
        let p = a.beat_period();
        let s = a.beats[4];
        let e = s + 4.0 * p - 1e-6;
        assert_eq!(beat_cuts(&a, s, e, 1.0).len(), 4, "per tel");
        assert_eq!(beat_cuts(&a, s, e, 0.5).len(), 8, "per halve tel");
        assert_eq!(beat_cuts(&a, s, e, 2.0).len(), 2, "om de twee tellen");
        assert_eq!(beat_cuts(&a, s, e, 1.0 / 3.0).len(), 12, "triolen");
        let c = beat_cuts(&a, s, e, 0.25);
        assert!(c.windows(2).all(|w| w[1] > w[0]), "oplopend");
        assert!((c[1] - c[0] - p / 4.0).abs() < 0.02 * p);
    }

    #[test]
    fn blank_launchpad_place_and_merge() {
        let a = song();
        let mut m = SongMap::blank(&a, Difficulty::Normal);
        assert!(!m.slices.is_empty());
        assert_eq!(m.unplaced_count(), m.groups.len(), "alles begint ongeplaatst");
        assert!(m.groups.iter().all(|g| g.lights.is_empty()));
        assert_eq!(m.groups_on_page(0).count(), 0, "lege Launchpad");
        assert_eq!(m.free_spot(UNPLACED), Some((0, Pad::grid(0, 0))));
        // Knippen in een ongeplaatst stukje: beide helften blijven ongeplaatst.
        let s0 = m.slices[0].clone();
        assert!(m.split_slice(0, (s0.start + s0.end) / 2.0));
        assert_eq!(m.unplaced_count(), m.groups.len());
        // Plaatsen.
        let g0 = m.slices[0].group;
        m.place_group(g0, 0, Pad::grid(2, 3));
        assert_eq!(m.group_at(0, Pad::grid(2, 3)), Some(g0));
        // Een ander stukje op dezelfde pad: het vorige gaat terug.
        let g1 = m.slices[1].group;
        m.place_group(g1, 0, Pad::grid(2, 3));
        assert_eq!(m.group_at(0, Pad::grid(2, 3)), Some(g1));
        assert!(!m.groups[g0].placed());
        // Samenvoegen: alle stukjes van g0 klinken op de pad van g1.
        let n = m.groups.len();
        m.merge_group_into(g0, g1);
        assert_eq!(m.groups.len(), n - 1);
        assert_eq!(m.slices[0].group, m.slices[1].group);
        // Een pagina verder plaatsen telt de pagina's mee.
        let g = m.slices.last().unwrap().group;
        m.place_group(g, 2, Pad::grid(0, 0));
        assert_eq!(m.pages, 3);
        m.unplace_group(g);
        assert!(!m.groups[g].placed());
    }
}
