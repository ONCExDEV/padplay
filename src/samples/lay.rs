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
            Cat::Perc => "Percussie",
            Cat::Beat => "Beat",
            Cat::Bass => "Bas",
            Cat::Melody => "Melodie",
            Cat::Vocals => "Zang",
        }
    }

    /// Korte naam, voor op een pad.
    fn short(self) -> &'static str {
        match self {
            Cat::HiHat => "Hat",
            Cat::Perc => "Perc",
            Cat::Melody => "Mel",
            c => c.name(),
        }
    }

    pub fn help(self) -> &'static str {
        match self {
            Cat::Kick => "De lage dreun, meestal op de tel",
            Cat::Snare => "De harde klap, meestal op tel 2 en 4",
            Cat::HiHat => "Het hoge tikken dat het tempo voelbaar maakt",
            Cat::Perc => "Toms, bekkens en andere drums",
            Cat::Beat => "Hele maten van de drums, om te herhalen",
            Cat::Bass => "De lage tonen",
            Cat::Melody => "Alles wat geen drums, bas of zang is",
            Cat::Vocals => "De stem, zin voor zin",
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

    /// De soort van een pad; borden van vroeger hebben het niet opgeschreven.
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
            Area::Whole => "Overal",
            Area::Left => "Links",
            Area::Right => "Rechts",
            Area::Bottom => "Onder",
            Area::Top => "Boven",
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
}

impl Default for Wish {
    fn default() -> Self {
        Self { cats: EVERYTHING, cut: Cut::Sounds, area: Area::Whole, range: None }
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
    let find = |c: Cat, n: usize| match w.cut {
        Cut::Sounds => sounds(s, grid.as_ref(), c, range, w.range.is_some(), n),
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
                name: f.name.unwrap_or_else(|| if w.cut == Cut::Order && c == Cat::Beat { (i + 1).to_string() } else { format!("{} {}", c.short(), i + 1) }),
                color: c.color(),
                source: Source::song(s.key, s.path, &[c.part()]),
                start: f.start,
                end: f.end.min(f.start + MAX_SECS),
                gain: 1.0,
                pitch: 0.0,
                mode,
                choke,
                reverse: false,
                cat: Some(c),
                times: f.times,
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

fn wave(info: &Info, p: Part) -> &[f32] {
    info.waves.get(p as usize).map_or(&[][..], |v| &v[..])
}

fn sounds(s: &Song, grid: Option<&Grid>, c: Cat, (from, to): (f64, f64), piece: bool, n: usize) -> Vec<Found> {
    if let Some(kind) = c.kind() {
        let hits: Vec<DrumHit> = s.info.hits.iter().filter(|h| h.time >= from - 0.02 && h.time < to - 0.02).copied().collect();
        // Meer dan vier kicks naast elkaar hoor je niet uit elkaar; percussie is juist van alles wat.
        let most = if kind == DrumKind::Perc { 8 } else { 4 };
        return variants(&hits, wave(s.info, Part::Drums), kind, n.min(most))
            .into_iter()
            .map(|(h, times, _)| (hit_range(&s.info.hits, &h, s.info.duration), times))
            .map(|((start, end), times)| Found { start, end, times, name: None, silent: false })
            .collect();
    }
    let w = wave(s.info, c.part());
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
        found.push(Found { name: Some("Hele beat".into()), ..Found::once(time(a), time(b)) });
    }
    whole(found)
}

fn loud(b: &BarBeat) -> f32 {
    b.hits.iter().flatten().sum::<f32>() / 16.0
}

/// De verschillende klanken van één soort drum, van donker naar helder, met alle momenten waarop ze
/// klinken en hoe helder ze zijn (log Hz). Klinken alle klappen hetzelfde, dan is het er één.
fn variants(hits: &[DrumHit], w: &[f32], kind: DrumKind, n: usize) -> Vec<(DrumHit, Vec<f64>, f32)> {
    let mine: Vec<(f32, DrumHit)> = hits.iter().filter(|h| h.kind == kind).map(|h| (h.centroid.max(1.0).ln(), *h)).collect();
    // Nauwelijks hoorbare tikjes zijn meestal restjes van iets anders.
    let mine = if mine.iter().any(|x| x.1.strength > 0.1) { mine.into_iter().filter(|x| x.1.strength > 0.1).collect() } else { mine };
    if mine.is_empty() || n == 0 {
        return Vec::new();
    }
    // Een klap met andere drums erdoorheen klinkt helderder dan hij is: die tellen alleen mee voor hoeveel
    // klanken er zijn als er niets anders is.
    let alone = |h: &DrumHit| !hits.iter().skip(hits.partition_point(|o| o.time < h.time - 0.03)).take_while(|o| o.time < h.time + 0.03).any(|o| o.kind != kind);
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
    (0..k)
        .filter_map(|i| {
            let group: Vec<DrumHit> = mine.iter().filter(|x| nearest(&mid, x.0) == i).map(|x| x.1).collect();
            Some((typical(hits, w, &group)?, group.iter().map(|h| h.time).collect(), mid[i]))
        })
        .collect()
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

/// Alle drumklanken van het liedje, met dezelfde namen als op een bord in Samples.
pub fn voices(hits: &[DrumHit], w: &[f32], duration: f64) -> Vec<Voice> {
    let one = |kind| if kind == DrumKind::Perc { 8 } else { 4 };
    DrumKind::ALL.into_iter().flat_map(|kind| voices_of(hits, w, kind, one(kind), duration)).collect()
}

/// De gewoonste klap van deze soort, voor één pad die ze allemaal speelt.
pub fn main_voice(hits: &[DrumHit], w: &[f32], kind: DrumKind, duration: f64) -> Option<Voice> {
    let v = voices_of(hits, w, kind, 1, duration).into_iter().next()?;
    Some(Voice { name: kind.name().into(), ..v })
}

fn voices_of(hits: &[DrumHit], w: &[f32], kind: DrumKind, n: usize, duration: f64) -> Vec<Voice> {
    let cat = Cat::ALL.into_iter().find(|c| c.kind() == Some(kind)).unwrap_or(Cat::Perc);
    variants(hits, w, kind, n)
        .into_iter()
        .enumerate()
        .map(|(i, (h, times, tone))| {
            let (start, end) = hit_range(hits, &h, duration);
            // Lichter per klank, zodat je twee kicks op de Launchpad uit elkaar houdt.
            let color = cat.color().lerp(Rgb::WHITE, i as f32 * 0.14);
            Voice { kind, name: format!("{} {}", cat.short(), i + 1), color, start, end, tone, count: times.len() }
        })
        .collect()
}

/// De klap die het meest lijkt op alle andere in zijn groep: zo klinkt de pad als het liedje op de
/// momenten waarop hij oplicht. Juist niet de schoonste: een kick die altijd samen met een snare klinkt,
/// klinkt zonder die snare als een andere kick.
fn typical(hits: &[DrumHit], w: &[f32], group: &[DrumHit]) -> Option<DrumHit> {
    struct Look {
        tone: f32,
        strength: f32,
        /// Verloop van het volume na de klap.
        shape: [f32; 8],
        /// Welke soorten drums er tegelijk klinken.
        with: [bool; 4],
        /// Welk deel van de klap er past voor de volgende komt.
        room: f32,
    }
    let look = |h: &DrumHit| {
        let from = (h.time.max(0.0) * WAVE_RATE) as usize;
        let near = || hits.iter().skip(hits.partition_point(|o| o.time < h.time - 0.03));
        let mut with = [false; 4];
        near().take_while(|o| o.time < h.time + 0.03).for_each(|o| with[o.kind.index()] = true);
        let next = near().map(|o| o.time - h.time).find(|d| *d > 0.06).unwrap_or(1.0);
        Look { tone: h.centroid.max(1.0).ln(), strength: h.strength, shape: std::array::from_fn(|i| w.get(from + i).copied().unwrap_or(0.0)), with, room: (next / h.kind.length()).min(1.0) as f32 }
    };
    let looks: Vec<Look> = group.iter().map(look).collect();
    let mean = looks.iter().flat_map(|l| l.shape).sum::<f32>() / (looks.len() * 8).max(1) as f32;
    // Tweehonderd om mee te vergelijken is genoeg, ook bij een heel lang liedje.
    let some: Vec<&Look> = looks.iter().step_by(looks.len().div_ceil(200).max(1)).collect();
    let apart = |a: &Look, b: &Look| {
        let shape = a.shape.iter().zip(&b.shape).map(|(x, y)| (x - y).abs()).sum::<f32>() / 8.0 / mean.max(0.02);
        let with = a.with.iter().zip(&b.with).filter(|(x, y)| x != y).count() as f32;
        (a.tone - b.tone).abs() * 2.0 + (a.strength - b.strength).abs() * 0.5 + shape + with * 0.5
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
        && let Some(h) = typical(&info.hits, wave(info, Part::Drums), &group)
    {
        (p.start, p.end) = hit_range(&info.hits, &h, info.duration);
    }
}

/// Het stuk in gelijke blokjes op de tel, zo klein als er pads zijn.
fn in_order(s: &Song, grid: Option<&Grid>, c: Cat, (from, to): (f64, f64), n: usize) -> Vec<Found> {
    let w = wave(s.info, c.part());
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
        let kick = &variants(&info.hits, &info.waves[0], DrumKind::Kick, 4)[0];
        assert_eq!(kick.1.len(), 20);
        assert_ne!(kick.0.time, 8.0, "niet de ene losse, harde kick");
        assert!(kick.0.time > 5.5, "en niet een die wordt afgekapt: {}", kick.0.time);
        assert!(variants(&[], &[], DrumKind::Kick, 4).is_empty());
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
    }

    #[test]
    fn a_piece_can_be_played_back_in_order() {
        let pads = make(Wish { cats: Cat::Kick.bit() | Cat::Snare.bit(), cut: Cut::Order, area: Area::Bottom, range: Some((8.0, 12.0)) });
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
