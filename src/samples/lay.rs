//! Een stuk van een liedje in losse klanken op de Launchpad leggen. Elke soort krijgt zijn eigen rij
//! en kleur, zodat je altijd weet waar wat zit: drums warm (rood, oranje, geel, roze), de rest koel.

use super::rhythm::{self, BarBeat};
use super::{MAX_SECS, PadMode, SamplePad, best_bars, from_bottom, hit_range, peak, phrases};
use crate::analysis::Analysis;
use crate::analysis::stems::{DrumHit, DrumKind, best_hits};
use crate::device::Rgb;
use crate::mix::{Grid, Source};
use crate::song::parts::{Info, Part, WAVE_RATE};
use serde::{Deserialize, Serialize};
use std::path::Path;

/// Soort klank. De volgorde is die van de rijen, van onder naar boven.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Cat {
    Kick,
    Snare,
    HiHat,
    Perc,
    /// Hele maten van de drums.
    Beat,
    Bass,
    Melody,
    Vocals,
}

/// Een keuze uit de soorten (één bit per soort).
pub type Cats = u8;

pub const EVERYTHING: Cats = 0xFF;
/// Alles wat bij de drums hoort.
pub const DRUMS: Cats = 0b1_1111;

impl Cat {
    pub const ALL: [Cat; 8] = [Cat::Kick, Cat::Snare, Cat::HiHat, Cat::Perc, Cat::Beat, Cat::Bass, Cat::Melody, Cat::Vocals];

    pub fn bit(self) -> Cats {
        1 << self as u8
    }

    pub fn within(self, c: Cats) -> bool {
        c & self.bit() != 0
    }

    pub fn name(self) -> &'static str {
        match self {
            Cat::Kick => "Kick",
            Cat::Snare => "Snare",
            Cat::HiHat => "Hi-hat",
            Cat::Perc => t!("Percussie", "Percussion"),
            Cat::Beat => "Beat",
            Cat::Bass => t!("Bas", "Bass"),
            Cat::Melody => t!("Melodie", "Melody"),
            Cat::Vocals => t!("Zang", "Vocals"),
        }
    }

    /// Korte naam, voor op een pad.
    pub fn short(self) -> &'static str {
        match self {
            Cat::HiHat => "Hat",
            Cat::Perc => "Perc",
            Cat::Melody => "Mel",
            Cat::Vocals => t!("Zang", "Vocal"),
            c => c.name(),
        }
    }

    pub fn help(self) -> &'static str {
        match self {
            Cat::Kick => t!("De lage dreun, meestal op de tel", "The low thump, usually on the beat"),
            Cat::Snare => t!("De harde klap, meestal op tel 2 en 4", "The hard crack, usually on beats 2 and 4"),
            Cat::HiHat => t!("Het hoge tikken dat het tempo voelbaar maakt", "The high ticking that keeps time"),
            Cat::Perc => t!("Toms, bekkens en andere drums", "Toms, cymbals and other drums"),
            Cat::Beat => t!("Hele maten van de drums, om te herhalen", "Whole bars of drums, made to repeat"),
            Cat::Bass => t!("De lage tonen", "The low notes"),
            Cat::Melody => t!("Alles wat geen drums, bas of zang is", "Everything that isn't drums, bass or vocals"),
            Cat::Vocals => t!("De stem, zin voor zin", "The voice, line by line"),
        }
    }

    pub fn part(self) -> Part {
        match self {
            Cat::Bass => Part::Bass,
            Cat::Melody => Part::Rest,
            Cat::Vocals => Part::Vocals,
            _ => Part::Drums,
        }
    }

    /// Het spoor waar één klap van deze soort uit komt: zijn eigen, als de drums uit elkaar gehaald zijn.
    pub fn own_part(self, apart: bool) -> Part {
        self.kind().filter(|_| apart).map_or(self.part(), |k| Part::KIT[k.index()])
    }

    pub fn kind(self) -> Option<DrumKind> {
        match self {
            Cat::Kick => Some(DrumKind::Kick),
            Cat::Snare => Some(DrumKind::Snare),
            Cat::HiHat => Some(DrumKind::HiHat),
            Cat::Perc => Some(DrumKind::Perc),
            _ => None,
        }
    }

    pub fn color(self) -> Rgb {
        match self {
            Cat::Kick => Rgb::new(255, 30, 20),
            Cat::Snare => Rgb::new(255, 130, 0),
            Cat::HiHat => Rgb::new(255, 220, 30),
            Cat::Perc => Rgb::new(255, 60, 120),
            Cat::Beat => super::part_color(Part::Drums),
            c => super::part_color(c.part()),
        }
    }

    /// De soort van een pad; borden van vroeger hebben het niet opgeschreven. De namen van de drums beginnen
    /// in elke taal hetzelfde.
    pub fn of(p: &SamplePad) -> Option<Cat> {
        if p.cat.is_some() {
            return p.cat;
        }
        let Source::Song { parts, .. } = &p.source else { return None };
        match parts.as_slice() {
            [Part::Drums] => Some([Cat::Kick, Cat::Snare, Cat::HiHat, Cat::Perc].into_iter().find(|c| p.name.starts_with(c.name()) || p.name.starts_with(c.short())).unwrap_or(Cat::Beat)),
            [Part::Bass] => Some(Cat::Bass),
            [Part::Vocals] => Some(Cat::Vocals),
            [Part::Rest] => Some(Cat::Melody),
            [Part::Kick] => Some(Cat::Kick),
            [Part::Snare] => Some(Cat::Snare),
            [Part::Hats] => Some(Cat::HiHat),
            [Part::Toms] => Some(Cat::Perc),
            _ => None,
        }
    }
}

/// Hoe het stuk geknipt wordt.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Cut {
    /// Elke klank die erin zit één keer: losse drums, maten, zinnen.
    #[default]
    Sounds,
    /// Het stuk in gelijke blokjes, op volgorde: pad voor pad speel je het na.
    Order,
}

/// Waar het op de Launchpad komt.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Area {
    #[default]
    Whole,
    Left,
    Right,
    Bottom,
    Top,
}

impl Area {
    pub const ALL: [Area; 5] = [Area::Whole, Area::Left, Area::Right, Area::Bottom, Area::Top];

    pub fn name(self) -> &'static str {
        match self {
            Area::Whole => t!("Overal", "All pads"),
            Area::Left => t!("Links", "Left"),
            Area::Right => t!("Rechts", "Right"),
            Area::Bottom => t!("Onder", "Bottom"),
            Area::Top => t!("Boven", "Top"),
        }
    }

    /// (kolom, rij van onder, breedte, hoogte)
    fn rect(self) -> (usize, usize, usize, usize) {
        match self {
            Area::Whole => (0, 0, 8, 8),
            Area::Left => (0, 0, 4, 8),
            Area::Right => (4, 0, 4, 8),
            Area::Bottom => (0, 0, 8, 4),
            Area::Top => (0, 4, 8, 4),
        }
    }

    pub fn has(self, p: crate::device::Pad) -> bool {
        let (x, y, w, h) = self.rect();
        (0..w * h).any(|i| from_bottom((x + i % w) as u8, (y + i / w) as u8) == p)
    }
}

/// Waar het uit komt.
pub struct Song<'a> {
    pub key: &'a str,
    pub path: &'a Path,
    pub info: &'a Info,
    pub analysis: &'a Analysis,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Wish {
    pub cats: Cats,
    pub cut: Cut,
    pub area: Area,
    /// Alleen dit stuk (seconden); None = het hele liedje.
    pub range: Option<(f64, f64)>,
    /// Eén kick, één snare en één hi-hat, in plaats van elke klank die er net iets anders uitziet.
    pub one: bool,
}

impl Default for Wish {
    fn default() -> Self {
        Self { cats: EVERYTHING, cut: Cut::Sounds, area: Area::Whole, range: None, one: false }
    }
}

/// Eén gevonden klank.
struct Found {
    start: f64,
    end: f64,
    /// Elk moment waarop hij in het liedje klinkt.
    times: Vec<f64>,
    name: Option<String>,
    /// Hier klinkt niets: de plek blijft leeg, zodat de maten recht onder elkaar staan.
    silent: bool,
}

impl Found {
    fn once(start: f64, end: f64) -> Self {
        Self { start, end, times: vec![start], name: None, silent: false }
    }
}

/// De pads voor deze wens. Leeg als er in het stuk niets te vinden is.
pub fn lay(s: &Song, w: &Wish) -> Vec<SamplePad> {
    let grid = Grid::of(s.analysis);
    let end = s.info.duration.max(0.0);
    let range = w.range.map_or((0.0, end), |(a, b)| (a.max(0.0).min(end), b.min(end)));
    if range.1 - range.0 < 0.05 {
        return Vec::new();
    }
    let mut cats: Vec<Cat> = Cat::ALL.into_iter().filter(|c| c.within(w.cats)).collect();
    if w.cut == Cut::Order {
        // Op volgorde knippen gaat per spoor: alle drums samen zijn de beat.
        cats = cats.into_iter().map(|c| if c.part() == Part::Drums { Cat::Beat } else { c }).collect();
        cats.dedup();
    }
    let (_, _, aw, ah) = w.area.rect();
    // Eén per soort houdt het overzichtelijk: de beat krijgt dan hooguit één rij, tenzij je alleen die vraagt.
    let most = |c: Cat, n: usize| match c {
        _ if !w.one => n,
        c if single(c) => 1,
        Cat::Beat if w.cats != Cat::Beat.bit() => n.min(8),
        _ => n,
    };
    let find = |c: Cat, n: usize| match w.cut {
        Cut::Sounds => sounds(s, grid.as_ref(), c, range, w.range.is_some(), most(c, n)),
        Cut::Order => in_order(s, grid.as_ref(), c, range, n),
    };
    // Eerst tellen wat er is; soorten met meer klanken krijgen de rijen die over zijn.
    let wants: Vec<(Cat, usize)> = cats.into_iter().map(|c| (c, find(c, aw * ah).len())).filter(|x| x.1 > 0).collect();
    let cells = blocks(&wants.iter().map(|x| x.1).collect::<Vec<_>>(), w.area);
    let mut out = Vec::new();
    for ((c, _), cells) in wants.into_iter().zip(cells) {
        for (i, (f, (x, y))) in find(c, cells.len()).into_iter().zip(cells).enumerate().filter(|x| !x.1.0.silent) {
            let (mode, choke) = match (w.cut, c) {
                (Cut::Order, c) => (PadMode::Once, 2 + c.part() as u8),
                (_, Cat::HiHat) => (PadMode::Once, 1),
                (_, Cat::Beat) => (PadMode::Loop, 2),
                (_, Cat::Bass) => (PadMode::Loop, 3),
                (_, Cat::Vocals) => (PadMode::Hold, 4),
                (_, Cat::Melody) => (PadMode::Hold, 5),
                _ => (PadMode::Once, 0),
            };
            out.push(SamplePad {
                pad: from_bottom(x as u8, y as u8),
                name: f.name.unwrap_or_else(|| {
                    if w.one && w.cut == Cut::Sounds && single(c) {
                        c.name().to_string()
                    } else if w.cut == Cut::Order && c == Cat::Beat {
                        (i + 1).to_string()
                    } else {
                        format!("{} {}", c.short(), i + 1)
                    }
                }),
                color: c.color(),
                source: Source::song(s.key, s.path, &[c.own_part(s.info.apart())]),
                start: f.start,
                end: f.end.min(f.start + MAX_SECS),
                gain: 1.0,
                pitch: 0.0,
                mode,
                choke,
                reverse: false,
                cat: Some(c),
                times: f.times,
                set: 0,
                beat: None,
            });
        }
    }
    out
}

/// De vakjes per soort, in leesvolgorde. Passen er niet genoeg rijen, dan komen ze in twee kolommen.
fn blocks(wants: &[usize], area: Area) -> Vec<Vec<(usize, usize)>> {
    let (x0, y0, w, h) = area.rect();
    let cols = wants.len().div_ceil(h).max(1);
    let bw = w / cols;
    let mut out = Vec::new();
    for (c, chunk) in wants.chunks(h).enumerate() {
        let mut rows = vec![1usize; chunk.len()];
        for _ in chunk.len()..h {
            let most = (0..chunk.len()).max_by_key(|i| chunk[*i].saturating_sub(rows[*i] * bw)).unwrap_or(0);
            if chunk[most] <= rows[most] * bw {
                break;
            }
            rows[most] += 1;
        }
        let mut y = y0;
        for n in rows {
            out.push((0..n * bw).map(|i| (x0 + c * bw + i % bw, y + n - 1 - i / bw)).collect());
            y += n;
        }
    }
    out
}

/// Een soort waar je er bijna altijd maar één van nodig hebt. Percussie is juist van alles wat.
pub fn single(c: Cat) -> bool {
    matches!(c, Cat::Kick | Cat::Snare | Cat::HiHat)
}

fn sounds(s: &Song, grid: Option<&Grid>, c: Cat, (from, to): (f64, f64), piece: bool, n: usize) -> Vec<Found> {
    if let Some(kind) = c.kind() {
        let hits: Vec<DrumHit> = s.info.hits.iter().filter(|h| h.time >= from - 0.02 && h.time < to - 0.02).copied().collect();
        // Meer dan vier kicks naast elkaar hoor je niet uit elkaar; percussie is juist van alles wat.
        let most = if kind == DrumKind::Perc { 8 } else { 4 };
        let heard = Heard::of(s.info);
        return variants(&Heard { hits: &hits, ..heard }, kind, n.min(most))
            .into_iter()
            .map(|(h, times, _)| (heard.range(&h), times))
            .map(|((start, end), times)| Found { start, end, times, name: None, silent: false })
            .collect();
    }
    let w = s.info.wave(c.part());
    if c == Cat::Vocals {
        let cut = |t: f64| ((t * WAVE_RATE) as usize).min(w.len());
        let mut v: Vec<Found> = phrases(&w[cut(from)..cut(to)], n).into_iter().map(|(a, b)| Found::once(from + a, (from + b).min(to))).collect();
        // Een kort stuk zonder stiltes is zelf de zin.
        if v.is_empty() && piece && peak(w, from, to) > 0.05 {
            v.push(Found::once(from, to));
        }
        return v;
    }
    let whole = |v: Vec<Found>| if v.is_empty() && piece && peak(w, from, to) > 0.02 { vec![Found::once(from, to)] } else { v };
    let Some(g) = grid else { return whole(Vec::new()) };
    let (a, b) = ((g.beat(from) / 4.0 - 0.05).ceil().max(0.0) as i64, (g.beat(to) / 4.0 + 0.05).floor() as i64);
    let time = |bar: i64| g.time(bar as f64 * 4.0).max(0.0);
    if b <= a {
        return whole(Vec::new());
    }
    if c != Cat::Beat {
        let v = best_bars(w, (b - a) as usize, 1, n, &|k| time(a + k as i64)).into_iter().map(|k| Found::once(time(a + k as i64), time(a + k as i64 + 1))).collect();
        return whole(v);
    }
    let bars = rhythm::bars(&s.info.hits, g, a, b);
    let p = rhythm::patterns(&bars);
    let mut found: Vec<(usize, Found)> = p
        .beats
        .iter()
        .enumerate()
        .filter_map(|(i, beat)| {
            let mine: Vec<usize> = (0..bars.len()).filter(|k| p.of[*k] == Some(i)).collect();
            // De maat die er het meest op lijkt mag het patroon laten horen.
            let score = |k: usize| beat.like(&bars[k]) + loud(&bars[k]) * 0.2;
            let best = mine.iter().copied().reduce(|x, y| if score(y) > score(x) { y } else { x })?;
            let at = |k: usize| time(a + k as i64);
            Some((mine.len(), Found { start: at(best), end: at(best + 1), times: mine.iter().map(|k| at(*k)).collect(), name: None, silent: false }))
        })
        .collect();
    // Wat het vaakst klinkt gaat voor; daarna weer op volgorde.
    let long = piece && b - a > 1 && time(b) - time(a) <= MAX_SECS.min(20.0);
    found.sort_by_key(|x| std::cmp::Reverse(x.0));
    found.truncate(if long { n.saturating_sub(1).max(1) } else { n });
    let mut found: Vec<Found> = found.into_iter().map(|x| x.1).collect();
    found.sort_by(|x, y| x.times[0].total_cmp(&y.times[0]));
    if long && !found.is_empty() && found.len() < n {
        found.push(Found { name: Some(t!("Hele beat", "Whole beat").into()), ..Found::once(time(a), time(b)) });
    }
    whole(found)
}

fn loud(b: &BarBeat) -> f32 {
    b.hits.iter().flatten().sum::<f32>() / 16.0
}

/// De drums van een liedje: elke klap en hoe hij klinkt.
#[derive(Clone, Copy)]
pub struct Heard<'a> {
    pub hits: &'a [DrumHit],
    /// Golfvorm per soort: van zijn eigen spoor, of anders van alle drums samen.
    pub waves: [&'a [f32]; 4],
    /// Heeft elke soort zijn eigen spoor?
    pub apart: bool,
    pub duration: f64,
}

impl<'a> Heard<'a> {
    pub fn of(info: &'a Info) -> Self {
        let apart = info.apart();
        Self { hits: &info.hits, waves: std::array::from_fn(|k| info.wave(if apart { Part::KIT[k] } else { Part::Drums })), apart, duration: info.duration }
    }

    /// Alleen één drumspoor, met alles door elkaar.
    pub fn mixed(hits: &'a [DrumHit], wave: &'a [f32], duration: f64) -> Self {
        Self { hits, waves: [wave; 4], apart: false, duration }
    }

    /// Van net voor de klap tot hij uitgeklonken is. Op een eigen spoor zitten andere drums niet in de weg,
    /// dus kapt alleen een volgende klap van dezelfde soort hem af.
    pub fn range(&self, h: &DrumHit) -> (f64, f64) {
        if !self.apart {
            return hit_range(self.hits, h, self.duration);
        }
        let start = (h.time - LEAD).max(0.0);
        let next = self.hits[self.hits.partition_point(|o| o.time <= h.time + 0.02)..].iter().find(|o| o.kind == h.kind).map_or(self.duration, |o| o.time - 0.012);
        let w = self.waves[h.kind.index()];
        let at = (h.time * WAVE_RATE) as usize;
        let top = peak(w, h.time, h.time + 0.08);
        let quiet = (at + 4..at + (RING * WAVE_RATE) as usize).find(|i| w.get(*i).copied().unwrap_or(0.0) < top * 0.06);
        let end = quiet.map_or(h.time + RING, |i| (i + 1) as f64 / WAVE_RATE);
        (start, end.min(next).min(self.duration).max(start + 0.05))
    }

    /// De gewoonste van deze klappen (van één soort).
    pub fn usual(&self, group: &[DrumHit]) -> Option<DrumHit> {
        typical(self, group)
    }

    /// Alle drumklanken van het liedje, met dezelfde namen als op een bord in Samples.
    pub fn voices(&self) -> Vec<Voice> {
        let most = |kind| if kind == DrumKind::Perc { 8 } else { 4 };
        DrumKind::ALL.into_iter().flat_map(|kind| self.voices_of(kind, most(kind))).collect()
    }

    /// Eén klank per soort: dé kick, dé snare en dé hi-hat. Percussie blijft zoals hij is.
    pub fn singles(&self) -> Vec<Voice> {
        DrumKind::ALL.into_iter().flat_map(|kind| if kind == DrumKind::Perc { self.voices_of(kind, 8) } else { self.main_voice(kind).into_iter().collect() }).collect()
    }

    /// De gewoonste klap van deze soort, voor één pad die ze allemaal speelt.
    pub fn main_voice(&self, kind: DrumKind) -> Option<Voice> {
        let v = self.voices_of(kind, 1).into_iter().next()?;
        Some(Voice { name: kind.name().into(), ..v })
    }

    fn voices_of(&self, kind: DrumKind, n: usize) -> Vec<Voice> {
        let cat = Cat::ALL.into_iter().find(|c| c.kind() == Some(kind)).unwrap_or(Cat::Perc);
        variants(self, kind, n)
            .into_iter()
            .enumerate()
            .map(|(i, (h, times, tone))| {
                let (start, end) = self.range(&h);
                // Lichter per klank, zodat je twee kicks op de Launchpad uit elkaar houdt.
                let color = cat.color().lerp(Rgb::WHITE, i as f32 * 0.14);
                Voice { kind, name: format!("{} {}", cat.short(), i + 1), color, start, end, tone, count: times.len() }
            })
            .collect()
    }

    /// Welke klank van het liedje op deze momenten klinkt.
    pub fn voice_at(&self, kind: DrumKind, times: &[f64]) -> Option<Voice> {
        let most = if kind == DrumKind::Perc { 8 } else { 4 };
        let same = |v: &[f64]| times.iter().filter(|t| v.get(v.partition_point(|x| *x < **t - 1e-6)).is_some_and(|x| (x - **t).abs() < 1e-6)).count();
        let count: Vec<usize> = variants(self, kind, most).iter().map(|v| same(&v.1)).collect();
        let i = (0..count.len()).rev().max_by_key(|i| count[*i]).filter(|i| count[*i] > 0)?;
        // Klinkt hij op de momenten van meer klanken, dan is hij er een voor de hele soort.
        if count[i] * 10 < count.iter().sum::<usize>() * 9 {
            return self.main_voice(kind);
        }
        self.voices_of(kind, most).into_iter().nth(i)
    }

    /// Elk moment waarop dezelfde klank klinkt als bij `h`.
    pub fn alike(&self, h: &DrumHit, one: bool) -> Vec<f64> {
        let most = if h.kind == DrumKind::Perc {
            8
        } else if one {
            1
        } else {
            4
        };
        let found = variants(self, h.kind, most).into_iter().map(|v| v.1).find(|t| t.contains(&h.time));
        found.unwrap_or_else(|| vec![h.time])
    }
}

/// Zoveel voor het begin van de klap begint de klank (s): genoeg om de tik niet af te snijden, te weinig om
/// te merken als je drukt.
pub const LEAD: f64 = 0.003;

/// Zo lang mag een drumklap hooguit naklinken (s).
const RING: f64 = 1.2;

/// De verschillende klanken van één soort drum, van donker naar helder, met alle momenten waarop ze
/// klinken en hoe helder ze zijn (log Hz). Klinken alle klappen hetzelfde, dan is het er één.
fn variants(d: &Heard, kind: DrumKind, n: usize) -> Vec<(DrumHit, Vec<f64>, f32)> {
    let hits = d.hits;
    let mine: Vec<(f32, DrumHit)> = hits.iter().filter(|h| h.kind == kind).map(|h| (h.centroid.max(1.0).ln(), *h)).collect();
    // Nauwelijks hoorbare tikjes zijn meestal restjes van iets anders.
    let mine = if mine.iter().any(|x| x.1.strength > 0.1) { mine.into_iter().filter(|x| x.1.strength > 0.1).collect() } else { mine };
    if mine.is_empty() || n == 0 {
        return Vec::new();
    }
    // Een klap met andere drums erdoorheen klinkt helderder dan hij is: die tellen alleen mee voor hoeveel
    // klanken er zijn als er niets anders is.
    let alone = |h: &DrumHit| d.apart || !hits.iter().skip(hits.partition_point(|o| o.time < h.time - 0.03)).take_while(|o| o.time < h.time + 0.03).any(|o| o.kind != kind);
    let clean: Vec<f32> = mine.iter().filter(|x| alone(&x.1)).map(|x| x.0).collect();
    let mut tone: Vec<f32> = if clean.len() >= 4 { clean } else { mine.iter().map(|x| x.0).collect() };
    tone.sort_by(f32::total_cmp);
    let at = |q: f32| tone[((tone.len() - 1) as f32 * q).round() as usize];
    let (lo, hi) = (at(0.04), at(0.96));
    let k = ((1.0 + (hi - lo) / 0.3).round() as usize).clamp(1, n).min(mine.len());
    let mut mid: Vec<f32> = (0..k).map(|i| lo + (hi - lo) * (i as f32 + 0.5) / k as f32).collect();
    let nearest = |mid: &[f32], x: f32| (0..mid.len()).min_by(|a, b| (mid[*a] - x).abs().total_cmp(&(mid[*b] - x).abs())).unwrap_or(0);
    for _ in 0..12 {
        for i in 0..k {
            let v: Vec<f32> = mine.iter().filter(|x| nearest(&mid, x.0) == i).map(|x| x.0).collect();
            if !v.is_empty() {
                mid[i] = v.iter().sum::<f32>() / v.len() as f32;
            }
        }
    }
    let groups: Vec<(f32, Vec<DrumHit>)> = (0..k).map(|i| (mid[i], mine.iter().filter(|x| nearest(&mid, x.0) == i).map(|x| x.1).collect())).collect();
    // Een klank die maar een enkele keer voorkomt of steeds veel zachter is dan de rest, is geen eigen
    // drum maar een toevallige of half hoorbare klap.
    let most = groups.iter().map(|g| g.1.len()).max().unwrap_or(0);
    let loud = |g: &[DrumHit]| {
        let mut s: Vec<f32> = g.iter().map(|h| h.strength).collect();
        s.sort_by(f32::total_cmp);
        s.get(s.len() / 2).copied().unwrap_or(0.0)
    };
    let top = groups.iter().map(|g| loud(&g.1)).fold(0.0, f32::max);
    groups.into_iter().filter(|(_, g)| g.len() * 25 >= most && loud(g) >= top * 0.25).filter_map(|(tone, g)| Some((typical(d, &g)?, g.iter().map(|h| h.time).collect(), tone))).collect()
}

/// Een drumklank uit het liedje, zoals Samples en Drums hem allebei laten kiezen.
#[derive(Clone, Debug, PartialEq)]
pub struct Voice {
    pub kind: DrumKind,
    pub name: String,
    pub color: Rgb,
    /// Waar hij uit geknipt wordt (seconden).
    pub start: f64,
    pub end: f64,
    /// Hoe helder (log Hz): klappen die hier het dichtst bij liggen, horen bij deze klank.
    pub tone: f32,
    /// Hoe vaak hij in het liedje klinkt.
    pub count: usize,
}

/// De klap die het meest lijkt op alle andere in zijn groep: zo klinkt de pad als het liedje op de
/// momenten waarop hij oplicht. Juist niet de schoonste: een kick die altijd samen met een snare klinkt,
/// klinkt zonder die snare als een andere kick.
fn typical(d: &Heard, group: &[DrumHit]) -> Option<DrumHit> {
    let (hits, w) = (d.hits, d.waves[group.first()?.kind.index()]);
    struct Look {
        tone: f32,
        strength: f32,
        /// Verloop van het volume na de klap.
        shape: [f32; 8],
        /// Hoe hij daarna uitklinkt, tot de volgende; alleen te horen op een eigen spoor.
        tail: [Option<f32>; 6],
        /// Welke soorten drums er tegelijk klinken.
        with: [bool; 4],
        /// Welk deel van de klap er past voor de volgende komt.
        room: f32,
    }
    let look = |h: &DrumHit| {
        let from = (h.time.max(0.0) * WAVE_RATE) as usize;
        let near = || hits.iter().skip(hits.partition_point(|o| o.time < h.time - 0.03));
        let mut with = [false; 4];
        near().take_while(|o| !d.apart && o.time < h.time + 0.03).for_each(|o| with[o.kind.index()] = true);
        let next = near().filter(|o| !d.apart || o.kind == h.kind).map(|o| o.time - h.time).find(|d| *d > 0.06).unwrap_or(1.0);
        // Het laatste stukje voor de volgende klap telt niet mee: daar begint die al.
        let tail = |i: usize| (d.apart && next > (8 + 3 * i + 4) as f64 / WAVE_RATE).then(|| w[(from + 8 + 3 * i).min(w.len())..(from + 11 + 3 * i).min(w.len())].iter().sum::<f32>() / 3.0);
        Look {
            tail: std::array::from_fn(tail),
            tone: h.centroid.max(1.0).ln(),
            strength: h.strength,
            shape: std::array::from_fn(|i| w.get(from + i).copied().unwrap_or(0.0)),
            with,
            room: (next / h.kind.length()).min(1.0) as f32,
        }
    };
    let looks: Vec<Look> = group.iter().map(look).collect();
    let mean = looks.iter().flat_map(|l| l.shape).sum::<f32>() / (looks.len() * 8).max(1) as f32;
    // Tweehonderd om mee te vergelijken is genoeg, ook bij een heel lang liedje.
    let some: Vec<&Look> = looks.iter().step_by(looks.len().div_ceil(200).max(1)).collect();
    let apart = |a: &Look, b: &Look| {
        let shape = a.shape.iter().zip(&b.shape).map(|(x, y)| (x - y).abs()).sum::<f32>() / 8.0 / mean.max(0.02);
        let with = a.with.iter().zip(&b.with).filter(|(x, y)| x != y).count() as f32;
        // Is `a` hier al afgekapt door de volgende klap, dan is het op de pad stil.
        let tail: Vec<f32> = a.tail.iter().zip(&b.tail).filter_map(|(x, y)| Some((x.unwrap_or(0.0) - y.as_ref()?).abs())).collect();
        let tail = tail.iter().sum::<f32>() / tail.len().max(1) as f32 / mean.max(0.02);
        (a.tone - b.tone).abs() * 2.0 + (a.strength - b.strength).abs() * 0.5 + shape + tail * 2.0 + with * 0.5
    };
    // Een klap die meteen wordt afgekapt door de volgende klinkt te kort op een pad.
    let cost = |l: &Look| some.iter().map(|o| apart(l, o)).sum::<f32>() / some.len() as f32 + (0.8 - l.room).max(0.0);
    looks.iter().map(cost).zip(group).min_by(|a, b| a.0.total_cmp(&b.0)).map(|x| *x.1)
}

/// Borden van voor versie 1: drums speelden de schoonste klap van hun groep in plaats van de gewoonste.
/// Alleen pads die nog precies zo staan als ze gemaakt zijn; wat iemand zelf koos of bijknipte blijft.
pub(super) fn retune(p: &mut SamplePad, info: &Info) {
    let Some(kind) = Cat::of(p).and_then(Cat::kind).filter(|_| p.times.len() > 1) else { return };
    let mine = |h: &DrumHit| h.kind == kind && p.times.get(p.times.partition_point(|t| *t < h.time - 1e-6)).is_some_and(|t| (t - h.time).abs() < 1e-6);
    let group: Vec<DrumHit> = info.hits.iter().filter(|h| mine(h)).copied().collect();
    let Some(old) = best_hits(&info.hits, kind, usize::MAX).into_iter().find(|h| group.contains(h)) else { return };
    let same = |(a, b): (f64, f64)| (a - p.start).abs() < 1e-6 && (b - p.end).abs() < 1e-6;
    if same(hit_range(&info.hits, &old, info.duration))
        && let Some(h) = typical(&Heard::of(info), &group)
    {
        (p.start, p.end) = hit_range(&info.hits, &h, info.duration);
    }
}

/// Het liedje is opnieuw gesplitst: pads die nog precies zo staan als PadPlay ze maakte, krijgen de klank
/// die er nu gevonden is, van zijn eigen spoor. Zijn er minder verschillende klanken dan toen, dan gaan de
/// dubbele weg. Wat iemand zelf koos of bijknipte blijft. `true` = er veranderde iets.
pub fn renew(pads: &mut Vec<SamplePad>, key: &str, info: &Info) -> bool {
    if !info.apart() || info.before.is_empty() {
        return false;
    }
    let heard = Heard::of(info);
    let as_made = |p: &SamplePad| {
        let from_drums = matches!(&p.source, Source::Song { key: k, parts, .. } if k == key && parts[..] == [Part::Drums]);
        let kind = Cat::of(p).and_then(Cat::kind).filter(|_| from_drums)?;
        let near = &info.before[info.before.partition_point(|h| h.time < p.start - 0.05)..];
        let same = |h: &DrumHit| {
            let (a, b) = hit_range(&info.before, h, info.duration);
            h.kind == kind && (a - p.start).abs() < 1e-6 && (b - p.end).abs() < 1e-6
        };
        near.iter().take_while(|h| h.time < p.start + 0.05).any(same).then_some(kind)
    };
    let (mut changed, mut gone) = (false, Vec::new());
    for kind in DrumKind::ALL {
        let mine: Vec<usize> = (0..pads.len()).filter(|i| as_made(&pads[*i]) == Some(kind)).collect();
        // Pads voor de hele soort, en pads met één zelf aangeklikte klap.
        let (all, one): (Vec<usize>, Vec<usize>) = mine.into_iter().partition(|i| pads[*i].times.len() > 1);
        let found = variants(&heard, kind, all.len().max(1));
        for (n, i) in all.iter().enumerate().filter(|_| !found.is_empty()) {
            let Some((h, times, _)) = found.get(n) else {
                gone.push(*i);
                continue;
            };
            (pads[*i].start, pads[*i].end) = heard.range(h);
            pads[*i].times.clone_from(times);
        }
        let all = all.into_iter().filter(|_| !found.is_empty());
        for i in one {
            let Some(h) = info.hits.iter().filter(|h| h.kind == kind && (h.time - pads[i].start).abs() < 0.05).min_by(|a, b| (a.time - pads[i].start).abs().total_cmp(&(b.time - pads[i].start).abs()))
            else {
                continue;
            };
            (pads[i].start, pads[i].end) = heard.range(h);
            pads[i].times = vec![h.time];
            pads[i].source.set_parts(&[Part::KIT[kind.index()]]);
            changed = true;
        }
        for i in all {
            pads[i].source.set_parts(&[Part::KIT[kind.index()]]);
            changed = true;
        }
    }
    let mut i = 0;
    pads.retain(|_| {
        i += 1;
        !gone.contains(&(i - 1))
    });
    changed
}

/// Het stuk in gelijke blokjes op de tel, zo klein als er pads zijn.
fn in_order(s: &Song, grid: Option<&Grid>, c: Cat, (from, to): (f64, f64), n: usize) -> Vec<Found> {
    let w = s.info.wave(c.part());
    let made: Vec<(f64, f64)> = match grid {
        Some(g) => {
            let (a, b) = (g.beat(from), g.beat(to));
            let mut step = 0.25;
            while ((b - a) / step - 0.02).ceil() > n as f64 {
                step *= 2.0;
            }
            (0..((b - a) / step - 0.02).ceil() as usize).map(|i| (g.time(a + i as f64 * step).max(0.0), g.time((a + (i + 1) as f64 * step).min(b)))).collect()
        }
        None => (0..n).map(|i| (from + (to - from) * i as f64 / n as f64, from + (to - from) * (i + 1) as f64 / n as f64)).collect(),
    };
    let all: Vec<Found> = made.into_iter().filter(|(a, b)| b - a > 0.02).map(|(a, b)| Found { silent: peak(w, a, b) <= 0.015, ..Found::once(a, b) }).collect();
    if all.iter().all(|f| f.silent) { Vec::new() } else { all }
}

#[cfg(test)]
mod tests {
    use super::super::rhythm::tests::house;
    use super::*;
    use std::collections::{HashMap, HashSet};

    fn song() -> (Info, Analysis) {
        let mut hits = house(0.0, 20);
        // Twee duidelijk verschillende hi-hats, om en om.
        for (i, h) in hits.iter_mut().filter(|h| h.kind == DrumKind::HiHat).enumerate() {
            h.centroid = if i % 2 == 0 { 6000.0 } else { 11_000.0 };
        }
        let loud: Vec<f32> = (0..(40.0 * WAVE_RATE) as usize).map(|i| if (i / 37) % 2 == 1 { 0.7 } else { 0.0 }).collect();
        let info = Info { duration: 40.0, hits, waves: vec![loud; 4], ..Default::default() };
        let a = Analysis { beats: (0..80).map(|i| i as f64 * 0.5).collect(), bpm: 120.0, duration: 40.0, ..Default::default() };
        (info, a)
    }

    fn make(w: Wish) -> Vec<SamplePad> {
        let (info, analysis) = song();
        lay(&Song { key: "k", path: Path::new("a.mp3"), info: &info, analysis: &analysis }, &w)
    }

    #[test]
    fn every_kind_gets_its_own_rows() {
        for area in Area::ALL {
            let pads = make(Wish { area, ..Default::default() });
            let places: HashSet<_> = pads.iter().map(|p| p.pad).collect();
            assert_eq!(places.len(), pads.len(), "{area:?}: elke pad één keer");
            assert!(pads.iter().all(|p| area.has(p.pad) && p.end > p.start && p.start >= 0.0 && p.end <= 40.1), "{area:?}");
            assert!(pads.iter().all(|p| !p.times.is_empty() && p.times.is_sorted()));
        }
        let mut rows: HashMap<u8, HashSet<Cat>> = HashMap::new();
        for p in make(Wish::default()) {
            rows.entry(p.pad.y).or_default().insert(p.cat.unwrap());
        }
        assert!(rows.values().all(|c| c.len() == 1), "één soort per rij: {rows:?}");
        assert_eq!(rows[&from_bottom(0, 0).y], HashSet::from([Cat::Kick]), "de kick onderop");
    }

    /// Bijna elke kick klinkt samen met een snare; die ene losse is niet hoe de kick in het liedje klinkt.
    fn kicks_with_snare() -> Info {
        let hit = |time, kind, strength| DrumHit { time, kind, strength, centroid: 900.0 };
        let mut hits = Vec::new();
        for i in 0..20 {
            let t = 1.0 + f64::from(i);
            hits.push(hit(t, DrumKind::Kick, if i == 7 { 1.0 } else { 0.6 }));
            if i != 7 {
                hits.push(hit(t + 0.004, DrumKind::Snare, 0.7));
            }
            // Bij een paar komt er meteen iets achteraan.
            if i < 5 {
                hits.push(hit(t + 0.1, DrumKind::HiHat, 0.5));
            }
        }
        Info { duration: 22.0, hits, waves: vec![vec![0.5; 1100]; 4], ..Default::default() }
    }

    #[test]
    fn a_drum_pad_sounds_like_most_of_its_moments() {
        let info = kicks_with_snare();
        let kick = &variants(&Heard::of(&info), DrumKind::Kick, 4)[0];
        assert_eq!(kick.1.len(), 20);
        assert_ne!(kick.0.time, 8.0, "niet de ene losse, harde kick");
        assert!(kick.0.time > 5.5, "en niet een die wordt afgekapt: {}", kick.0.time);
        assert!(variants(&Heard::mixed(&[], &[], 1.0), DrumKind::Kick, 4).is_empty());
    }

    #[test]
    fn a_chance_or_barely_audible_hit_is_no_sound_of_its_own() {
        let hit = |time: f64, centroid: f32, strength: f32| DrumHit { time, kind: DrumKind::Snare, strength, centroid };
        let mut info = kicks_with_snare();
        info.hits = (0..60).map(|i| hit(f64::from(i) * 0.25, if i % 2 == 0 { 900.0 } else { 2400.0 }, 0.9)).collect();
        let tones = |info: &Info| variants(&Heard::of(info), DrumKind::Snare, 4).iter().map(|v| v.1.len()).collect::<Vec<_>>();
        assert_eq!(tones(&info).iter().sum::<usize>(), 60);
        let before = tones(&info).len();
        assert!(before >= 2);
        // Een halve klap in een heel andere toon komt er niet als eigen pad bij.
        info.hits.push(hit(15.5, 9000.0, 0.9));
        info.hits.extend((0..6).map(|i| hit(16.0 + f64::from(i), 150.0, 0.12)));
        let heard = Heard::of(&info);
        assert!(variants(&heard, DrumKind::Snare, 4).iter().all(|v| v.0.strength > 0.5 && (500.0..5000.0).contains(&v.0.centroid)));
    }

    #[test]
    fn old_boards_get_the_typical_hit_unless_you_changed_it() {
        let info = kicks_with_snare();
        let times: Vec<f64> = info.hits.iter().filter(|h| h.kind == DrumKind::Kick).map(|h| h.time).collect();
        let lone = info.hits.iter().find(|h| h.time == 8.0).unwrap();
        let (start, end) = hit_range(&info.hits, lone, info.duration);
        let old = SamplePad { cat: Some(Cat::Kick), start, end, times: times.clone(), ..SamplePad::blank() };
        let mut p = old.clone();
        retune(&mut p, &info);
        assert!((p.start - start).abs() > 0.5 && p.end > p.start && p.times == times, "{p:?}");
        let cut = SamplePad { end: end - 0.05, ..old.clone() };
        let one = SamplePad { times: vec![8.0], ..old };
        for keep in [cut, one] {
            let mut p = keep.clone();
            retune(&mut p, &info);
            assert_eq!(p, keep, "zelf gekozen blijft");
        }
    }

    /// Elke soort op zijn eigen spoor: 0,3 s klank per klap.
    fn apart(mut info: Info) -> Info {
        info.before = info.hits.clone();
        for kind in DrumKind::ALL {
            let mut w = vec![0.0f32; (info.duration * WAVE_RATE) as usize];
            for h in info.hits.iter().filter(|h| h.kind == kind) {
                let at = (h.time * WAVE_RATE) as usize;
                (0..15).for_each(|i| w[at + i] = 0.8 * (1.0 - i as f32 / 15.0));
            }
            info.waves.push(w);
        }
        info
    }

    #[test]
    fn on_its_own_track_a_hit_rings_out() {
        let info = apart(kicks_with_snare());
        let first = info.hits.iter().find(|h| h.kind == DrumKind::Kick).unwrap();
        // De hi-hat vlak erna kapt hem niet meer af.
        assert!(hit_range(&info.hits, first, info.duration).1 < 1.1);
        let (a, b) = Heard::of(&info).range(first);
        assert!(a < 1.0 && (b - 1.3).abs() < 0.05, "{a} {b}");
        assert_eq!(Heard::of(&info).alike(first, false).len(), 20);
        // Komt dezelfde soort eerder terug, dan stopt hij daar.
        let mut quick = info.clone();
        quick.hits.insert(2, DrumHit { time: 1.15, ..*first });
        assert!(Heard::of(&quick).range(first).1 < 1.15);
    }

    #[test]
    fn after_splitting_again_pads_follow_unless_you_changed_them() {
        let old = kicks_with_snare();
        let song = |info: &Info, analysis: &Analysis| lay(&Song { key: "k", path: Path::new("a.mp3"), info, analysis }, &Wish { cats: DRUMS, ..Default::default() });
        let a = Analysis { duration: 22.0, ..Default::default() };
        let mut pads = song(&old, &a);
        assert!(!renew(&mut pads.clone(), "k", &old), "nog niet opnieuw gesplitst");
        let kick = pads.iter().position(|p| p.cat == Some(Cat::Kick)).unwrap();
        // Een tweede kick die er nu niet meer is, en een snare die zelf bijgeknipt is.
        let twin = SamplePad { pad: from_bottom(5, 5), ..pads[kick].clone() };
        pads.push(twin);
        let snare = pads.iter().position(|p| p.cat == Some(Cat::Snare)).unwrap();
        pads[snare].end -= 0.03;
        pads[kick].gain = 0.5;
        let (mut new, mine) = (pads.clone(), pads[snare].clone());
        let info = apart(old);
        assert!(!renew(&mut new, "ander", &info));
        assert!(renew(&mut new, "k", &info));
        assert_eq!(new.len(), pads.len() - 1, "dubbele weg");
        assert!(new.contains(&mine), "zelf geknipt blijft");
        let k = new.iter().find(|p| p.cat == Some(Cat::Kick)).unwrap();
        assert!(matches!(&k.source, Source::Song { parts, .. } if parts[..] == [Part::Kick]));
        assert!(k.gain == 0.5 && k.pad == pads[kick].pad && k.times.len() == 20 && k.end - k.start > 0.25);
        assert!(!renew(&mut new, "k", &info), "één keer is genoeg");
    }

    #[test]
    fn a_piece_gives_only_what_is_in_it() {
        let pads = make(Wish { cats: DRUMS, range: Some((8.0, 16.0)), ..Default::default() });
        assert!(pads.iter().all(|p| p.cat.unwrap().part() == Part::Drums && p.start >= 7.9 && p.end <= 16.4));
        assert!(pads.iter().flat_map(|p| &p.times).all(|t| (7.9..16.1).contains(t)));
        let n = |c: Cat| pads.iter().filter(|p| p.cat == Some(c)).count();
        assert_eq!((n(Cat::Kick), n(Cat::Snare), n(Cat::HiHat), n(Cat::Perc)), (1, 1, 2, 0), "elke klank één keer");
        assert_eq!(n(Cat::Beat), 2, "de maat en het hele stuk");
        let kick = pads.iter().find(|p| p.cat == Some(Cat::Kick)).unwrap();
        assert_eq!(kick.times.len(), 16, "vier maten, vier kicks per maat");
        assert!(make(Wish { range: Some((50.0, 60.0)), ..Default::default() }).is_empty());
        // Eén per soort: dezelfde kick voor elk moment, ook als er meer klanken te vinden zijn.
        let one = make(Wish { cats: Cat::Kick.bit() | Cat::Snare.bit(), one: true, ..Default::default() });
        assert_eq!(one.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(), ["Kick", "Snare"]);
        let all = make(Wish { cats: Cat::Kick.bit(), ..Default::default() });
        assert_eq!(one[0].times.len(), all.iter().map(|p| p.times.len()).sum::<usize>());
    }

    #[test]
    fn a_piece_can_be_played_back_in_order() {
        let pads = make(Wish { cats: Cat::Kick.bit() | Cat::Snare.bit(), cut: Cut::Order, area: Area::Bottom, range: Some((8.0, 12.0)), one: false });
        assert!(pads.len() > 16 && pads.len() < 32, "stille blokjes blijven leeg: {}", pads.len());
        // Elke rij een halve maat, dus de eerste klap van maat 2 staat onder die van maat 1.
        for p in &pads {
            let step = ((p.start - 8.0) / 0.125).round() as u8;
            assert_eq!(p.pad, from_bottom(step % 8, 3 - step / 8));
        }
        assert!(pads.iter().all(|p| p.cat == Some(Cat::Beat)));
        assert!(pads.windows(2).all(|w| w[0].end <= w[1].start + 1e-6), "aansluitend en op volgorde");
    }

    #[test]
    fn spare_rows_go_to_the_kind_with_the_most() {
        let b = blocks(&[3, 30, 2], Area::Whole);
        assert_eq!(b.iter().map(Vec::len).collect::<Vec<_>>(), [8, 32, 8]);
        let b = blocks(&[9; 8], Area::Top);
        assert!(b.iter().all(|c| c.len() == 4), "acht soorten in vier rijen: twee naast elkaar");
        assert_eq!(b.iter().flatten().collect::<HashSet<_>>().len(), 32);
    }

    #[test]
    fn old_boards_still_know_their_kind() {
        let mut p = make(Wish::default()).remove(0);
        p.cat = None;
        p.name = "Hi-hat 2".into();
        assert_eq!(Cat::of(&p), Some(Cat::HiHat));
        p.name = "Beat 3".into();
        assert_eq!(Cat::of(&p), Some(Cat::Beat));
    }
}
