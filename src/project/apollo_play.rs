//! Een Apollo-project omzetten naar het eigen model.
//!
//! Apollo heeft geen geluid: een knopdruk gaat als signaal door een keten devices (Key Filter,
//! Pattern, Fade, Group, Multi …) en wat eruit komt zijn lampjes. PadPlay voert dat niet live uit,
//! maar drukt bij het importeren elke knop één keer virtueel in (en laat hem veel later los) en
//! legt vast wat er gebeurt: een RGB-lichtclip voor indrukken en een voor loslaten.
//!
//! Multi-devices kiezen per druk een andere keten. Zolang hun tellers rondgaan, worden de
//! opeenvolgende drukken varianten (`Action::Cycle`). Wat niet exact na te bootsen is, staat per
//! device in het rapport; niets wordt stil weggelaten.

use super::apollo::{self, ApProject, Chain, Color, Kind, Offset, Track};
use super::layout::pad_to_note;
use super::model::*;
use crate::device::Pad;
use crate::device::palette::palette_rgb;
use std::collections::HashMap;

/// Moment van loslaten in de simulatie (ms): ruim na alles wat een druk zelf doet.
const RELEASE_AT: f64 = 3_600_000.0;
/// Lussen (Pattern/Fade in lus-stand, Loop met vasthouden) stoppen hooguit na zoveel ms.
const LOOP_CAP: f64 = 30_000.0;
/// Maximaal aantal signalen per druk.
const MAX_SIGNALS: usize = 200_000;
/// Maximaal aantal varianten per knop (Multi-tellers).
const MAX_VARIANTS: usize = 16;
const TPB: u16 = 960;
/// Hoogste macrowaarde die nog een eigen pagina wordt.
const MAX_MACRO_PAGES: i32 = 16;
const OFF: Color = [0, 0, 0];

#[derive(Clone, Copy, Debug, PartialEq)]
struct Sig {
    t: f64,
    idx: u8,
    c: Color,
    layer: i32,
}

impl Sig {
    fn lit(&self) -> bool {
        self.c != OFF
    }
    fn at(self, t: f64, idx: u8, c: Color) -> Sig {
        Sig { t, idx, c, layer: self.layer }
    }
}

struct Ctx<'a> {
    bpm: f64,
    macros: [i32; 4],
    tracks: &'a [Track],
    lp: Option<&'a str>,
    /// Laatst gekozen keten per Multi (sleutel: adres van het device).
    counters: HashMap<usize, usize>,
    /// Knoppen die bij een Multi uitkwamen (voor het rapport: gedeelde tellers).
    multi_keys: HashMap<usize, Vec<u8>>,
    truncated: bool,
    dropped_output: usize,
    /// De macro die als paginakeuze dient (1..=4), als het project hem met Switch wisselt.
    page_macro: Option<i32>,
    /// Waarde waar een Switch de paginamacro bij deze druk op zet.
    switch_to: Option<i32>,
    /// Clear bij deze druk: (lichten wissen, Multi-tellers terug).
    clear: (bool, bool),
}

fn sort(v: &mut [Sig]) {
    v.sort_by(|a, b| a.t.total_cmp(&b.t));
}

fn xy(i: u8) -> (i32, i32) {
    ((i % 10) as i32, (i / 10) as i32)
}

fn from_xy(x: i32, y: i32) -> Option<u8> {
    ((0..=9).contains(&x) && (0..=9).contains(&y)).then(|| (y * 10 + x) as u8)
}

/// Verschuiving zoals Move/Copy: relatief of naar een vaste plek; Square = alleen het 8×8-veld.
fn apply_offset(i: u8, o: &Offset, square: bool, wrap: bool) -> Option<u8> {
    if i >= 100 {
        return Some(i);
    }
    let (x, y) = xy(i);
    let (mut nx, mut ny) = if o.absolute { (o.ax, o.ay) } else { (x + o.x, y + o.y) };
    let (lo, hi) = if square { (1, 8) } else { (0, 9) };
    if wrap {
        let n = hi - lo + 1;
        nx = (nx - lo).rem_euclid(n) + lo;
        ny = (ny - lo).rem_euclid(n) + lo;
    }
    if nx < lo || nx > hi || ny < lo || ny > hi {
        return None;
    }
    from_xy(nx, ny)
}

fn flip(i: u8, mode: i32) -> u8 {
    if i >= 100 {
        return i;
    }
    let (mut x, mut y) = xy(i);
    match mode {
        0 => x = 9 - x,
        1 => y = 9 - y,
        2 => std::mem::swap(&mut x, &mut y),
        _ => {
            x = 9 - x;
            y = 9 - y;
            std::mem::swap(&mut x, &mut y);
        }
    }
    (y * 10 + x) as u8
}

fn rotate(i: u8, mode: i32) -> u8 {
    if i >= 100 {
        return i;
    }
    let (x, y) = xy(i);
    match mode {
        0 => ((9 - x) * 10 + y) as u8,
        1 => ((9 - y) * 10 + 9 - x) as u8,
        _ => (x * 10 + 9 - y) as u8,
    }
}

/// Frame-index verschuiven ten opzichte van de ingedrukte knop (Pattern met grondtoon).
fn apply_root(i: usize, trigger: u8, root: u8, wrap: bool) -> Option<u8> {
    if i >= 100 {
        return None;
    }
    let (ix, iy) = ((i % 10) as i32, (i / 10) as i32);
    let (tx, ty) = xy(trigger);
    let (rx, ry) = xy(root);
    let (mut x, mut y) = (ix + tx - rx, iy + ty - ry);
    if wrap {
        x = x.rem_euclid(10);
        y = y.rem_euclid(10);
    }
    if (0..=9).contains(&x) && (0..=9).contains(&y) {
        Some((y * 10 + x) as u8)
    } else if y == -1 && (x == 4 || x == 5) {
        Some(100)
    } else {
        None
    }
}

fn hsv(c: Color) -> (f64, f64, f64) {
    let [r, g, b] = c.map(|v| v as f64 / 63.0);
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let d = max - min;
    let h = if d == 0.0 {
        0.0
    } else if max == r {
        60.0 * ((g - b) / d).rem_euclid(6.0)
    } else if max == g {
        60.0 * ((b - r) / d + 2.0)
    } else {
        60.0 * ((r - g) / d + 4.0)
    };
    (h, if max == 0.0 { 0.0 } else { d / max }, max)
}

fn from_hsv(h: f64, s: f64, v: f64) -> Color {
    let c = v * s;
    let hp = (h.rem_euclid(360.0)) / 60.0;
    let x = c * (1.0 - (hp % 2.0 - 1.0).abs());
    let (r, g, b) = match hp as i32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    let m = v - c;
    [r, g, b].map(|q| ((q + m) * 63.0).round().clamp(0.0, 63.0) as u8)
}

fn lerp(a: Color, b: Color, f: f64) -> Color {
    [0, 1, 2].map(|i| (a[i] as f64 + (b[i] as f64 - a[i] as f64) * f).round().clamp(0.0, 63.0) as u8)
}

fn run_chain(ctx: &mut Ctx, chain: &Chain, input: Vec<Sig>) -> Vec<Sig> {
    if !chain.enabled {
        return Vec::new();
    }
    let mut s = input;
    for d in &chain.devices {
        if !d.enabled {
            continue;
        }
        s = run_device(ctx, &d.kind, s);
        sort(&mut s);
        if s.len() > MAX_SIGNALS {
            s.truncate(MAX_SIGNALS);
            ctx.truncated = true;
        }
        if s.is_empty() {
            break;
        }
    }
    s
}

fn run_device(ctx: &mut Ctx, kind: &Kind, input: Vec<Sig>) -> Vec<Sig> {
    let bpm = ctx.bpm;
    match kind {
        Kind::KeyFilter { filter } => input.into_iter().filter(|s| filter.get(s.idx as usize).copied().unwrap_or(false)).collect(),
        Kind::Delay { time, gate } => {
            let d = time.ms(bpm) * gate.clamp(0.01, 4.0);
            input.into_iter().map(|s| Sig { t: s.t + d, ..s }).collect()
        }
        Kind::Paint { color } => input.into_iter().map(|s| if s.lit() { Sig { c: *color, ..s } } else { s }).collect(),
        Kind::Group { chains } => {
            if chains.is_empty() {
                return input;
            }
            let mut out = Vec::new();
            for c in chains {
                out.extend(run_chain(ctx, c, input.clone()));
            }
            out
        }
        Kind::Choke { chain, .. } => run_chain(ctx, chain, input),
        Kind::Flip { mode, bypass } | Kind::Rotate { mode, bypass } => {
            let f = |i| if matches!(kind, Kind::Flip { .. }) { flip(i, *mode) } else { rotate(i, *mode) };
            let mut out = Vec::new();
            for s in input {
                if *bypass {
                    out.push(s);
                }
                if !*bypass || s.idx != 100 {
                    out.push(Sig { idx: f(s.idx), ..s });
                }
            }
            out
        }
        Kind::Move { offset, grid, wrap } => input.into_iter().filter_map(|s| apply_offset(s.idx, offset, *grid == 1, *wrap).map(|i| Sig { idx: i, ..s })).collect(),
        Kind::Copy { offsets, grid, wrap, .. } => {
            let mut out = Vec::new();
            for s in input {
                out.push(s);
                for o in offsets {
                    if let Some(i) = apply_offset(s.idx, o, *grid == 1, *wrap) {
                        out.push(Sig { idx: i, ..s });
                    }
                }
            }
            out
        }
        Kind::Tone { values: [hue, sat_hi, sat_lo, val_hi, val_lo] } => input
            .into_iter()
            .map(|s| {
                if !s.lit() {
                    return s;
                }
                let (h, sa, v) = hsv(s.c);
                let c = from_hsv((h + hue + 360.0) % 360.0, sa * (sat_hi - sat_lo) + sat_lo, v * (val_hi - val_lo) + val_lo);
                Sig { c, ..s }
            })
            .collect(),
        Kind::ColorFilter { values: [hue, sat, val, hue_tol, sat_tol, val_tol] } => input
            .into_iter()
            .filter(|s| {
                if !s.lit() {
                    return true;
                }
                let (h, sa, v) = hsv(s.c);
                let dh = (180.0 - ((h - (hue + 360.0) % 360.0).abs() - 180.0).abs()) / 180.0;
                dh <= *hue_tol && (sa - sat).abs() <= *sat_tol && (v - val).abs() <= *val_tol
            })
            .collect(),
        Kind::Layer { target, .. } => input.into_iter().map(|s| Sig { layer: *target, ..s }).collect(),
        Kind::LayerFilter { target, range } => input.into_iter().filter(|s| (s.layer - target).abs() <= *range).collect(),
        Kind::Output { target } => {
            let same = match (ctx.lp, ctx.tracks.get(*target as usize)) {
                (_, None) => false,
                (None, Some(_)) => true,
                (Some(lp), Some(t)) => t.launchpad == lp,
            };
            if same {
                input
            } else {
                ctx.dropped_output += input.len();
                Vec::new()
            }
        }
        Kind::MacroFilter { target, filter } => {
            let m = ctx.macros[(*target - 1).clamp(0, 3) as usize];
            let pass = filter.get((m - 1).clamp(0, 99) as usize).copied().unwrap_or(false);
            if pass { input } else { Vec::new() }
        }
        // Apollo voert Switch en Clear uit als er een brandend signaal langskomt (een druk).
        Kind::Switch { target, value } => {
            if input.iter().any(Sig::lit) && ctx.page_macro == Some(*target) {
                ctx.switch_to = Some(*value);
            }
            input
        }
        Kind::Clear { mode } => {
            if input.iter().any(Sig::lit) {
                // 0 = lichten, 1 = Multi, 2 = beide.
                ctx.clear.0 |= *mode != 1;
                ctx.clear.1 |= *mode != 0;
            }
            input
        }
        Kind::Refresh | Kind::Preview => input,
        Kind::Hold { time, gate, mode, release } => hold(input, time.ms(bpm) * gate.clamp(0.01, 4.0), *mode, *release),
        Kind::Fade { time, gate, mode, colors, positions, types } => fade(ctx, input, time.ms(bpm) * gate.clamp(0.01, 4.0), *mode, colors, positions, types),
        Kind::Loop { rate, gate, repeats, hold } => {
            let step = (rate.ms(bpm) * gate.clamp(0.01, 4.0)).max(1.0);
            let mut out = Vec::new();
            for (k, s) in input.iter().enumerate() {
                out.push(*s);
                if !s.lit() {
                    continue;
                }
                let end = if *hold {
                    input[k + 1..].iter().find(|o| o.idx == s.idx && !o.lit()).map(|o| o.t).unwrap_or(f64::INFINITY).min(s.t + LOOP_CAP)
                } else {
                    s.t + step * ((*repeats).clamp(1, 128) - 1) as f64 + 0.5
                };
                let mut t = s.t + step;
                while t < end && out.len() < MAX_SIGNALS {
                    out.push(Sig { t, ..*s });
                    t += step;
                }
            }
            out
        }
        Kind::Pattern { repeats, gate, frames, mode, infinite, root, wrap, .. } => run_pattern(ctx, input, *repeats, *gate, frames, *mode, *infinite, *root, *wrap),
        Kind::Multi { pre, chains, mode } => {
            let key = kind as *const Kind as usize;
            let s = run_chain(ctx, pre, input);
            if chains.is_empty() {
                return s;
            }
            let n = chains.len();
            let mut routed: Vec<Vec<Sig>> = vec![Vec::new(); n];
            let mut held: HashMap<u8, Vec<usize>> = HashMap::new();
            for sig in s {
                let targets = if sig.lit() && !held.contains_key(&sig.idx) {
                    ctx.multi_keys.entry(key).or_default().push(sig.idx);
                    let t = if *mode == 4 {
                        (0..n).filter(|&i| chains[i].filter.as_ref().is_some_and(|f| f.get(sig.idx as usize).copied().unwrap_or(false))).collect()
                    } else {
                        // Forward (en willekeurig, benaderd) gaat vooruit, Backward achteruit; de teller
                        // begint vóór de eerste keten.
                        let c = ctx.counters.get(&key).copied();
                        let next = match (*mode, c) {
                            (1, None) => n - 1,
                            (1, Some(c)) => (c + n - 1) % n,
                            (_, None) => 0,
                            (_, Some(c)) => (c + 1) % n,
                        };
                        ctx.counters.insert(key, next);
                        vec![next]
                    };
                    held.insert(sig.idx, t.clone());
                    t
                } else if sig.lit() {
                    held.get(&sig.idx).cloned().unwrap_or_default()
                } else {
                    held.remove(&sig.idx).unwrap_or_else(|| ctx.counters.get(&key).map(|c| vec![*c]).unwrap_or_default())
                };
                for t in targets {
                    routed[t].push(sig);
                }
            }
            let mut out = Vec::new();
            for (i, r) in routed.into_iter().enumerate() {
                if !r.is_empty() {
                    out.extend(run_chain(ctx, &chains[i], r));
                }
            }
            out
        }
    }
}

fn hold(input: Vec<Sig>, d: f64, mode: i32, release: bool) -> Vec<Sig> {
    let actual_release = mode != 1 && release;
    let mut out = Vec::new();
    let mut stored: HashMap<u8, Color> = HashMap::new();
    let mut started: HashMap<u8, f64> = HashMap::new();
    for s in input {
        if s.lit() != actual_release {
            let c = if actual_release {
                match stored.remove(&s.idx) {
                    Some(c) => c,
                    None => continue,
                }
            } else {
                s.c
            };
            out.push(Sig { c, ..s });
            match mode {
                2 => {}
                1 => {
                    started.insert(s.idx, s.t);
                }
                _ => out.push(Sig { t: s.t + d, c: OFF, ..s }),
            }
        } else if actual_release && s.lit() {
            stored.insert(s.idx, s.c);
        } else if mode == 1
            && !s.lit()
            && let Some(t0) = started.remove(&s.idx)
        {
            out.push(Sig { t: s.t.max(t0 + d), c: OFF, ..s });
        }
    }
    out
}

fn ease(kind: i32, f: f64) -> f64 {
    match kind {
        1 => f * f * (3.0 - 2.0 * f),
        3 => 1.0 - (1.0 - f) * (1.0 - f),
        4 => f * f,
        5 => 0.0,
        6 => 1.0,
        _ => f,
    }
}

/// Eén kleurverloop van `d` ms, bemonsterd op 60 stappen per seconde.
fn fade_curve(d: f64, colors: &[Color], positions: &[f64], types: &[i32]) -> Vec<(f64, Color)> {
    let mut stops: Vec<(f64, Color, i32)> = colors.iter().zip(positions).enumerate().map(|(i, (c, p))| (p.clamp(0.0, 1.0), *c, types.get(i).copied().unwrap_or(0))).collect();
    stops.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut out: Vec<(f64, Color)> = Vec::new();
    let mut push = |t: f64, c: Color| {
        if out.last().is_none_or(|l| l.1 != c) {
            out.push((t, c));
        }
    };
    for w in stops.windows(2) {
        let (p0, c0, k) = w[0];
        let (p1, c1, _) = w[1];
        let seg = (p1 - p0) * d;
        let n = ((seg / (1000.0 / 60.0)).ceil() as usize).clamp(1, 2000);
        for j in 0..n {
            let f = j as f64 / n as f64;
            push(p0 * d + f * seg, lerp(c0, c1, ease(k, f)));
        }
    }
    if let Some(last) = stops.last() {
        push(last.0 * d, last.1);
    }
    out
}

fn fade(ctx: &mut Ctx, input: Vec<Sig>, d: f64, mode: i32, colors: &[Color], positions: &[f64], types: &[i32]) -> Vec<Sig> {
    let curve = fade_curve(d.max(1.0), colors, positions, types);
    let mut out: Vec<Sig> = Vec::new();
    // Per knop: index in `out` vanaf waar de lopende fade staat, en zijn starttijd.
    let mut running: HashMap<u8, f64> = HashMap::new();
    for (k, s) in input.iter().enumerate() {
        if !s.lit() {
            continue; // loslaten stopt een gewone fade niet; bij een lus hieronder
        }
        // Een nieuwe druk op dezelfde knop breekt de vorige af.
        if running.contains_key(&s.idx) {
            out.retain(|o| o.idx != s.idx || o.t < s.t);
        }
        running.insert(s.idx, s.t);
        if mode == 1 {
            let stop = input[k + 1..].iter().find(|o| o.idx == s.idx && !o.lit()).map(|o| o.t).unwrap_or(f64::INFINITY).min(s.t + LOOP_CAP);
            let mut start = s.t;
            'outer: while start < stop {
                for (dt, c) in &curve {
                    if start + dt >= stop || out.len() >= MAX_SIGNALS {
                        break 'outer;
                    }
                    out.push(s.at(start + dt, s.idx, *c));
                }
                start += d.max(1.0);
            }
            out.push(s.at(stop.min(s.t + LOOP_CAP), s.idx, OFF));
        } else {
            for (dt, c) in &curve {
                out.push(s.at(s.t + dt, s.idx, *c));
            }
        }
        if out.len() >= MAX_SIGNALS {
            ctx.truncated = true;
            break;
        }
    }
    out
}

#[allow(clippy::too_many_arguments)]
fn run_pattern(ctx: &mut Ctx, input: Vec<Sig>, repeats: i32, gate: f64, frames: &[apollo::Frame], mode: i32, infinite: bool, root: Option<i32>, wrap: bool) -> Vec<Sig> {
    if frames.is_empty() {
        return Vec::new();
    }
    let gate = gate.clamp(0.01, 4.0);
    let durs: Vec<f64> = frames.iter().map(|f| f.time.ms(ctx.bpm) * gate).collect();
    let adj = if mode == 2 || infinite { 1 } else { repeats.clamp(1, 128) as usize };
    // Stemmen: (stem, signaal). Mono en Loop delen één stem; Poly heeft er een per druk.
    let mut voices: Vec<Vec<Sig>> = Vec::new();
    let mut shared: Option<usize> = None;
    for (k, s) in input.iter().enumerate() {
        if !s.lit() {
            continue;
        }
        let trigger = s.idx;
        let map = |i: usize| -> Option<u8> {
            match root {
                Some(r) if (0..100).contains(&r) => apply_root(i, trigger, r as u8, wrap),
                _ => (i <= 100).then_some(i as u8),
            }
        };
        // Mono/Loop: de lopende stem stopt (lampjes die nog aan zijn gaan uit).
        if mode != 1
            && let Some(v) = shared
        {
            let old = &mut voices[v];
            old.retain(|o| o.t < s.t);
            let mut lit: HashMap<u8, Color> = HashMap::new();
            for o in old.iter() {
                lit.insert(o.idx, o.c);
            }
            for (i, c) in lit {
                if c != OFF {
                    old.push(s.at(s.t, i, OFF));
                }
            }
        }
        let stop = if mode == 2 { input[k + 1..].iter().find(|o| o.idx == trigger && !o.lit()).map(|o| o.t).unwrap_or(f64::INFINITY).min(s.t + LOOP_CAP) } else { f64::INFINITY };
        let mut ev = Vec::new();
        let mut cur: HashMap<u8, Color> = HashMap::new();
        let mut t = s.t;
        let mut step = 0usize;
        loop {
            let fi = step % frames.len();
            if mode != 2 && step >= frames.len() * adj {
                break;
            }
            if t >= stop || ev.len() >= MAX_SIGNALS {
                break;
            }
            let mut next: HashMap<u8, Color> = HashMap::new();
            for (i, c) in frames[fi].screen.iter().enumerate() {
                if *c != OFF
                    && let Some(j) = map(i)
                {
                    next.insert(j, *c);
                }
            }
            for (j, c) in &next {
                if cur.get(j) != Some(c) {
                    ev.push(s.at(t, *j, *c));
                }
            }
            for j in cur.keys() {
                if !next.contains_key(j) {
                    ev.push(s.at(t, *j, OFF));
                }
            }
            cur = next;
            t += durs[fi];
            step += 1;
        }
        // Einde: uit, tenzij het laatste beeld blijft staan.
        if !(infinite && mode != 2) {
            let end = t.min(stop);
            for j in cur.keys() {
                ev.push(s.at(end, *j, OFF));
            }
        }
        if ev.len() >= MAX_SIGNALS {
            ctx.truncated = true;
        }
        voices.push(ev);
        if mode != 1 {
            shared = Some(voices.len() - 1);
        }
    }
    voices.into_iter().flatten().collect()
}

/// Kleur → dichtstbijzijnde paletkleur (voor onderdelen die alleen het palet kennen).
fn nearest_palette(c: Color) -> u8 {
    let rgb = c.map(|v| (v as i32 * 255 / 63) as u8);
    (1..=127u8)
        .min_by_key(|&i| {
            let p = palette_rgb(i);
            let d = |a: u8, b: u8| (a as i32 - b as i32).pow(2);
            d(p.r, rgb[0]) + d(p.g, rgb[1]) + d(p.b, rgb[2])
        })
        .unwrap_or(3)
}

pub struct Converted {
    pub project: Project,
}

/// Wat één druk (en het loslaten) op Apollo-index `idx` oplevert.
fn press(ctx: &mut Ctx, idx: u8) -> (Vec<Sig>, Vec<Sig>) {
    let input = vec![Sig { t: 0.0, idx, c: [63, 63, 63], layer: 0 }, Sig { t: RELEASE_AT, idx, c: OFF, layer: 0 }];
    let mut out = Vec::new();
    let tracks = ctx.tracks;
    let lp = ctx.lp;
    for t in tracks.iter().filter(|t| t.enabled && lp.is_none_or(|l| t.launchpad == l)) {
        out.extend(run_chain(ctx, &t.chain, input.clone()));
    }
    sort(&mut out);
    let split = out.partition_point(|s| s.t < RELEASE_AT);
    let release = out.split_off(split).into_iter().map(|s| Sig { t: s.t - RELEASE_AT, ..s }).collect();
    (out, release)
}

pub fn convert(bytes: &[u8], file_name: &str) -> anyhow::Result<Converted> {
    let ap: ApProject = apollo::decode(bytes)?;
    let mut r = Report::default();
    let bpm = if (20..=400).contains(&ap.bpm) {
        ap.bpm as f64
    } else {
        r.issue(Severity::Warning, format!("Tempo {} BPM valt buiten 20–400; PadPlay gebruikt 120", ap.bpm));
        120.0
    };
    if ap.version > apollo::MAX_VERSION {
        r.issue(Severity::Warning, format!("Apollo-versie {} is nieuwer dan PadPlay kent ({}); onbekende velden kunnen verkeerd gelezen zijn", ap.version, apollo::MAX_VERSION));
    }

    // De Launchpad waar het project voor gemaakt is: de meest gebruikte bij de aan-staande sporen.
    let mut lps: HashMap<&str, usize> = HashMap::new();
    for t in ap.tracks.iter().filter(|t| t.enabled && !t.launchpad.is_empty()) {
        *lps.entry(t.launchpad.as_str()).or_default() += 1;
    }
    let lp = lps.iter().max_by_key(|(name, n)| (**n, std::cmp::Reverse(*name))).map(|(name, _)| *name);
    let used: Vec<&Track> = ap.tracks.iter().filter(|t| t.enabled && lp.is_none_or(|l| t.launchpad == l)).collect();
    let skipped = ap.tracks.len() - used.len();
    if skipped > 0 {
        r.issue(Severity::Warning, format!("{skipped} spoor/sporen zijn uitgeschakeld of horen bij een andere Launchpad en spelen niet mee"));
    }
    if used.iter().any(|t| t.rotation != 0) {
        r.issue(Severity::Info, "Een spoor is in Apollo gedraaid ingesteld; PadPlay speelt het project zonder draaiing");
    }

    // Paginamacro: de macro die Switch-devices het vaakst zetten. Elke waarde wordt een pagina
    // (waarde 1 = pagina 1); Macro Filter kiest dan per pagina welke ketens meedoen.
    let mut switches: Vec<(i32, i32)> = Vec::new();
    for t in &used {
        collect_switches(&t.chain, &mut switches);
    }
    let page_macro = (1..=4).filter(|m| switches.iter().any(|(t, _)| t == m)).max_by_key(|m| (switches.iter().filter(|(t, _)| t == m).count(), -m));
    let mut page_values: Vec<i32> = match page_macro {
        Some(m) => std::iter::once(ap.macros[(m - 1) as usize]).chain(switches.iter().filter(|(t, _)| *t == m).map(|(_, v)| *v)).filter(|v| (1..=MAX_MACRO_PAGES).contains(v)).collect(),
        None => Vec::new(),
    };
    page_values.sort_unstable();
    page_values.dedup();
    let page_count = page_values.last().map_or(1, |v| *v as usize);
    let mut ctx = Ctx {
        bpm: ap.bpm.max(1) as f64,
        macros: ap.macros,
        tracks: &ap.tracks,
        lp,
        counters: HashMap::new(),
        multi_keys: HashMap::new(),
        truncated: false,
        dropped_output: 0,
        page_macro: page_macro.filter(|_| !page_values.is_empty()),
        switch_to: None,
        clear: (false, false),
    };
    let mut project = Project {
        format_version: FORMAT_VERSION,
        bpm,
        pages: (1..=page_count).map(|i| Page { name: format!("Pagina {i}") }).collect(),
        start_page: page_macro.map_or(0, |m| (ap.macros[(m - 1) as usize].clamp(1, page_count as i32) - 1) as usize),
        meta: Meta {
            title: std::path::Path::new(file_name).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default(),
            author: ap.author.clone(),
            source: format!("Apollo Studio (formaatversie {})", ap.version),
            source_format: SourceFormat::Apollo,
            ..Default::default()
        },
        ..Default::default()
    };
    let to_tick = |ms: f64| (ms.max(0.0) * bpm / 60_000.0 * TPB as f64).round().min(u32::MAX as f64) as u32;
    let mut unplaced = 0usize;
    let mut capped = 0usize;
    let mut clip = |project: &mut Project, name: String, sigs: &[Sig]| -> Option<usize> {
        if sigs.is_empty() {
            return None;
        }
        let mut events = Vec::with_capacity(sigs.len());
        for s in sigs {
            let note = Pad::from_index(s.idx as usize).and_then(pad_to_note);
            let Some(note) = note else {
                unplaced += 1;
                continue;
            };
            let lit = s.lit();
            events.push(LightEvent { tick: to_tick(s.t), note, color: if lit { nearest_palette(s.c) } else { 0 }, rgb: lit.then_some(s.c), ..Default::default() });
        }
        if events.is_empty() {
            return None;
        }
        project.lights.push(LightClip { name, ticks_per_beat: TPB, events, ..LightClip::default() });
        Some(project.lights.len() - 1)
    };

    let pages: Vec<Option<i32>> = if page_values.is_empty() { vec![None] } else { page_values.iter().map(|v| Some(*v)).collect() };
    let mut switched = 0usize;
    for &value in &pages {
        let page = value.map_or(0, |v| (v - 1) as usize);
        if let (Some(m), Some(v)) = (ctx.page_macro, value) {
            ctx.macros[(m - 1) as usize] = v;
        }
        for idx in 0..100u8 {
            let Some(note) = Pad::from_index(idx as usize).and_then(pad_to_note) else { continue };
            ctx.counters.clear();
            ctx.switch_to = None;
            ctx.clear = (false, false);
            let mut variants: Vec<(Option<usize>, Option<usize>)> = Vec::new();
            let mut first_state: Option<Vec<(usize, usize)>> = None;
            let mut switch_to = None;
            let mut clear = (false, false);
            for v in 0..=MAX_VARIANTS {
                if v == MAX_VARIANTS {
                    capped += 1;
                    break;
                }
                let (p, rel) = press(&mut ctx, idx);
                if v == 0 {
                    switch_to = ctx.switch_to.take();
                    clear = std::mem::take(&mut ctx.clear);
                }
                let mut state: Vec<(usize, usize)> = ctx.counters.iter().map(|(k, c)| (*k, *c)).collect();
                state.sort();
                // Terug bij de stand na de eerste druk: de reeks herhaalt zich.
                if v > 0 && first_state.as_ref() == Some(&state) {
                    break;
                }
                let base = if value.is_some() { format!("P{} knop {idx}", page + 1) } else { format!("Knop {idx}") };
                let label = if v == 0 { base } else { format!("{base} ({})", v + 1) };
                let pc = clip(&mut project, label.clone(), &p);
                let rc = clip(&mut project, format!("{label} los"), &rel);
                variants.push((pc, rc));
                if v == 0 {
                    if state.is_empty() {
                        break;
                    }
                    first_state = Some(state);
                }
            }
            if (clear.0 || clear.1) && !project.controls.iter().any(|c| c.note == note && c.event.is_none()) {
                project.controls.push(ProjectControl { note, stop_lights: clear.0, reset_cycles: clear.1, stop_transport: false, reset_page: None, event: None });
            }
            let switch_to = switch_to.filter(|v| (1..=page_count as i32).contains(v));
            if switch_to.is_none() && variants.iter().all(|(p, r)| p.is_none() && r.is_none()) {
                continue;
            }
            let lights = |c: Option<usize>| c.map(|clip| vec![Action::StartLight { clip }]).unwrap_or_default();
            let (mut press_actions, release_actions) = if variants.len() == 1 {
                (lights(variants[0].0), lights(variants[0].1))
            } else {
                (vec![Action::Cycle { variants: variants.iter().map(|v| lights(v.0)).collect() }], vec![Action::Cycle { variants: variants.iter().map(|v| lights(v.1)).collect() }])
            };
            // Switch: na de lichten van deze druk naar de pagina van de nieuwe macrowaarde.
            if let Some(to) = switch_to {
                switched += 1;
                press_actions.push(Action::SetPage { page: (to - 1) as usize, delay: Delay::None });
            }
            project.bindings.push(Binding { page, note, choke: 0, press: press_actions, release: release_actions });
        }
    }

    // ---- Rapport ----
    let mut walk_report = |chain: &Chain| report_chain(&mut r, chain, &ctx);
    for t in &used {
        walk_report(&t.chain);
    }
    if ctx.truncated {
        r.issue(Severity::Warning, format!("Sommige effecten maken meer dan {MAX_SIGNALS} lichtgebeurtenissen per druk; de rest is afgekapt"));
    }
    if capped > 0 {
        r.issue(Severity::Warning, format!("{capped} knop(pen) hebben meer dan {MAX_VARIANTS} varianten (Multi); alleen de eerste {MAX_VARIANTS} worden gespeeld"));
    }
    if unplaced > 0 {
        r.issue(Severity::Info, format!("{unplaced} lichtgebeurtenissen gebruiken plekken die deze Launchpad niet heeft (hoeken, logo, modusknop) en worden niet getoond"));
    }
    if ctx.dropped_output > 0 {
        r.issue(Severity::Info, "Een Output-device stuurt licht naar een andere Launchpad; dat licht wordt niet getoond");
    }
    let buttons = project.bindings.len();
    r.area(AREA_AUDIO, Level::Absent, "Apollo-projecten bevatten alleen licht, geen geluid");
    r.area(AREA_PADS, if buttons > 0 { Level::Full } else { Level::None }, format!("{buttons} knoppen met licht"));
    match ctx.page_macro {
        Some(m) => r.area(AREA_PAGES, Level::Full, format!("{page_count} pagina's uit macro {m} ({switched} Switch-knoppen wisselen de pagina)")),
        None => r.area(AREA_PAGES, Level::Full, "Eén pagina (geen Switch die een macro wisselt)"),
    }
    let approx = r.devices.iter().any(|d| matches!(d.support, Support::Approximated | Support::Unsupported));
    let events: usize = project.lights.iter().map(|c| c.events.len()).sum();
    r.area(
        AREA_LIGHTS,
        if events == 0 {
            Level::None
        } else if approx {
            Level::Partial
        } else {
            Level::Full
        },
        format!("{} lichtclips, {events} gebeurtenissen (RGB)", project.lights.len()),
    );
    r.area(AREA_TUTORIAL, Level::Absent, "Geen tutorial in een Apollo-project");
    r.area(AREA_AUTOPLAY, Level::Absent, "Geen opgenomen uitvoering in een Apollo-project");
    r.finish();
    project.report = r;
    Ok(Converted { project })
}

/// Wat er bij het samenvoegen met een Live Set gebeurde.
#[derive(Debug, Default, PartialEq)]
pub struct Merged {
    pub buttons: usize,
    pub pages: usize,
    /// Knoppen op Apollo-pagina's die de Set niet heeft.
    pub dropped_pages: usize,
    /// Knoppen die in de Set paginaknoppen zijn (die wisselen daar de pagina).
    pub page_buttons: usize,
}

/// De lichten van een omgezet Apollo-project (`lights`) toevoegen aan een Live Set die via de
/// Apollo Connector alle padnoten naar Apollo stuurt. Apollo-pagina `p` (macrowaarde `p + 1`)
/// hoort bij pagina `p` van de Set; een Apollo-project zonder paginamacro geldt op elke pagina.
/// Heeft de Set eigen paginaknoppen, dan wisselen die de pagina en vallen Apollo's Switches weg.
pub fn merge_into(target: &mut Project, lights: Project) -> Merged {
    let offset = target.lights.len();
    // Ticks van Apollo zijn op Apollo's tempo omgerekend; de speler gebruikt het tempo van de Set.
    let scale = target.bpm.max(1.0) / lights.bpm.max(1.0);
    for mut clip in lights.lights {
        if (scale - 1.0).abs() > 1e-9 {
            for e in &mut clip.events {
                e.tick = (e.tick as f64 * scale).round().min(u32::MAX as f64) as u32;
            }
        }
        target.lights.push(clip);
    }
    fn remap(actions: Vec<Action>, offset: usize, keep_pages: bool) -> Vec<Action> {
        actions
            .into_iter()
            .filter(|a| keep_pages || !matches!(a, Action::SetPage { .. }))
            .map(|a| match a {
                Action::StartLight { clip } => Action::StartLight { clip: clip + offset },
                Action::StopLight { clip } => Action::StopLight { clip: clip + offset },
                Action::Cycle { variants } => Action::Cycle { variants: variants.into_iter().map(|v| remap(v, offset, keep_pages)).collect() },
                Action::Select { automation, values, variants } => Action::Select { automation, values, variants: variants.into_iter().map(|v| remap(v, offset, keep_pages)).collect() },
                a => a,
            })
            .collect()
    }
    let keep_pages = target.page_buttons.is_empty();
    let pages = target.pages.len().max(1);
    let single = lights.pages.len() <= 1;
    let mut m = Merged { pages: if single { 1 } else { lights.pages.len().min(pages) }, ..Merged::default() };
    for b in lights.bindings {
        if !keep_pages && target.page_buttons.iter().any(|p| p.note == b.note) {
            m.page_buttons += 1;
            continue;
        }
        let on: Vec<usize> = if single {
            (0..pages).collect()
        } else if b.page < pages {
            vec![b.page]
        } else {
            Vec::new()
        };
        if on.is_empty() {
            m.dropped_pages += 1;
            continue;
        }
        let press = remap(b.press, offset, keep_pages);
        let release = remap(b.release, offset, keep_pages);
        if press.is_empty() && release.is_empty() {
            continue;
        }
        m.buttons += 1;
        for page in on {
            match target.bindings.iter_mut().find(|x| x.page == page && x.note == b.note) {
                Some(x) => {
                    x.press.extend(press.iter().cloned());
                    x.release.extend(release.iter().cloned());
                }
                None => target.bindings.push(Binding { page, note: b.note, choke: 0, press: press.clone(), release: release.clone() }),
            }
        }
    }
    for c in lights.controls {
        match target.controls.iter_mut().find(|x| x.event.is_none() && c.event.is_none() && x.note == c.note) {
            Some(x) => {
                x.stop_lights |= c.stop_lights;
                x.reset_cycles |= c.reset_cycles;
            }
            None => target.controls.push(c),
        }
    }
    for d in lights.report.devices {
        for _ in 0..d.count {
            target.report.device(&format!("{} (Apollo)", d.name), d.support, &d.note);
        }
    }
    for i in lights.report.issues {
        target.report.issue(i.severity, format!("Apollo: {}", i.text));
    }
    m
}

/// Alle (macro, waarde) van aan-staande Switch-devices in deze keten en dieper.
fn collect_switches(chain: &Chain, out: &mut Vec<(i32, i32)>) {
    if !chain.enabled {
        return;
    }
    for d in chain.devices.iter().filter(|d| d.enabled) {
        match &d.kind {
            Kind::Switch { target, value } => out.push((*target, *value)),
            Kind::Group { chains } => chains.iter().for_each(|c| collect_switches(c, out)),
            Kind::Multi { pre, chains, .. } => {
                collect_switches(pre, out);
                chains.iter().for_each(|c| collect_switches(c, out));
            }
            Kind::Choke { chain, .. } => collect_switches(chain, out),
            _ => {}
        }
    }
}

fn report_chain(r: &mut Report, chain: &Chain, ctx: &Ctx) {
    for d in &chain.devices {
        let k = &d.kind;
        if !d.enabled {
            r.device(&format!("{} (uit)", k.name()), Support::NotNeeded, "uitgeschakeld in Apollo");
            continue;
        }
        let (support, note) = match k {
            Kind::KeyFilter { .. }
            | Kind::Delay { .. }
            | Kind::Paint { .. }
            | Kind::Group { .. }
            | Kind::Flip { .. }
            | Kind::Rotate { .. }
            | Kind::LayerFilter { .. }
            | Kind::Preview
            | Kind::Refresh => (Support::Native, ""),
            Kind::Hold { .. } => (Support::Native, "indrukken en loslaten"),
            Kind::Pattern { pinch, mode, .. } if *pinch != 0.0 => {
                (Support::Approximated, if *mode == 2 { "pinch (tijdsvervorming) genegeerd; lus stopt bij loslaten, uiterlijk na 30 s" } else { "pinch (tijdsvervorming) genegeerd" })
            }
            Kind::Pattern { mode: 2, .. } => (Support::Approximated, "lus stopt bij loslaten, uiterlijk na 30 s"),
            Kind::Pattern { .. } => (Support::Native, "frames, herhalingen, grondtoon"),
            Kind::Fade { .. } => (Support::Approximated, "kleurverloop met 60 stappen per seconde; curves anders dan lineair benaderd"),
            Kind::Loop { hold: true, .. } => (Support::Approximated, "herhalen tijdens vasthouden, uiterlijk 30 s"),
            Kind::Loop { .. } => (Support::Native, ""),
            Kind::Multi { mode, .. } => {
                let key = k as *const Kind as usize;
                let mut keys = ctx.multi_keys.get(&key).cloned().unwrap_or_default();
                keys.sort_unstable();
                keys.dedup();
                if *mode == 2 || *mode == 3 {
                    (Support::Approximated, "willekeurige keuze wordt vaste volgorde")
                } else if *mode != 4 && keys.len() > 1 {
                    (Support::Approximated, "teller per knop in plaats van gedeeld door alle knoppen")
                } else {
                    (Support::Native, "volgende keten per druk")
                }
            }
            Kind::Choke { .. } => (Support::Approximated, "andere knoppen in dezelfde groep worden niet afgekapt"),
            Kind::Layer { blending, .. } => (Support::Approximated, if *blending == 0 { "lagen: laatste kleur wint" } else { "mengmodus genegeerd; laatste kleur wint" }),
            Kind::Move { .. } => (Support::Approximated, "verschuiving volgens aangenomen regels"),
            Kind::Copy { mode: 0, .. } => (Support::Approximated, "kopieën volgens aangenomen verschuivingsregels"),
            Kind::Copy { .. } => (Support::Approximated, "animatie niet nagebootst: alle kopieën tegelijk"),
            Kind::Tone { .. } | Kind::ColorFilter { .. } => (Support::Approximated, "kleurbewerking; volgorde van de instellingen aangenomen"),
            Kind::MacroFilter { target, .. } if ctx.page_macro == Some(*target) => (Support::Native, "per pagina (elke waarde van de paginamacro is een pagina)"),
            Kind::MacroFilter { .. } => (Support::Approximated, "gebruikt de beginwaarde van de macro"),
            Kind::Output { .. } => (Support::Native, "alleen naar dezelfde Launchpad"),
            Kind::Switch { target, .. } if ctx.page_macro == Some(*target) => (Support::Native, "zet de paginamacro: wisselt naar die pagina na de lichten van de druk"),
            Kind::Switch { .. } => (Support::Unsupported, "wisselt een tweede macro; alleen de paginamacro wordt gevolgd"),
            Kind::Clear { .. } => (Support::Approximated, "een druk wist de lichten en/of zet de Multi-tellers terug (stand 0 = lichten, 1 = Multi, 2 = beide, aangenomen); geldt op elke pagina"),
        };
        r.device(k.name(), support, note);
        match k {
            Kind::Group { chains } => chains.iter().for_each(|c| report_chain(r, c, ctx)),
            Kind::Multi { pre, chains, .. } => {
                report_chain(r, pre, ctx);
                chains.iter().for_each(|c| report_chain(r, c, ctx));
            }
            Kind::Choke { chain, .. } => report_chain(r, chain, ctx),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::apollo::tests::*;
    use super::*;

    const RED: Color = [63, 0, 0];
    const BLUE: Color = [0, 0, 63];

    #[test]
    fn switch_and_macro_filter_become_pages() {
        // Macro 1 begint op 2. Pagina 1 (macro 1) kleurt knop 11 rood, pagina 2 blauw; knop 89
        // zet macro 1 op 1, knop 79 op 2.
        let page = |value: i32, color: Color| vec![macro_filter(1, &[value]), key_filter(&[11]), pattern(&[(100, vec![(11, color)])], false)];
        let switches = vec![group(&[vec![key_filter(&[89]), switch(1, 1)], vec![key_filter(&[79]), switch(1, 2)]]), key_filter(&[])];
        let mut bytes = project(120, &[group(&[page(1, RED), page(2, BLUE), switches])]);
        // Beginwaarde van macro 1 (direct na het tempo in de projectkop) op 2.
        let at = bytes.windows(4).position(|w| w == 120i32.to_le_bytes()).unwrap() + 4;
        bytes[at..at + 4].copy_from_slice(&2i32.to_le_bytes());
        let p = convert(&bytes, "Pages.approj").unwrap().project;
        assert_eq!(p.pages.len(), 2);
        assert_eq!(p.start_page, 1);
        let n11 = Pad::from_index(11).and_then(pad_to_note).unwrap();
        let color = |page: usize| clip_of(&p, &p.binding(page, n11).unwrap().press[0]).events[0].rgb;
        assert_eq!(color(0), Some(RED));
        assert_eq!(color(1), Some(BLUE));
        let n89 = Pad::from_index(89).and_then(pad_to_note).unwrap();
        for page in 0..2 {
            assert_eq!(p.binding(page, n89).unwrap().press, vec![Action::SetPage { page: 0, delay: Delay::None }]);
        }
        let dev = |name: &str| p.report.devices.iter().find(|d| d.name == name).map(|d| d.support);
        assert_eq!(dev("Switch"), Some(Support::Native));
        assert_eq!(dev("Macro Filter"), Some(Support::Native));

        // Samenvoegen met een Set van twee pagina's met paginaknoppen: Switch valt weg, licht blijft per pagina.
        let mut set = Project { bpm: 60.0, pages: vec![Page { name: "1".into() }, Page { name: "2".into() }], ..Default::default() };
        set.page_buttons = vec![PageButton { note: n89, page: 0 }, PageButton { note: 101, page: 1 }];
        set.bindings.push(Binding { page: 1, note: n11, choke: 0, press: vec![Action::PlaySample { sample: 0 }], release: vec![] });
        let m = merge_into(&mut set, p.clone());
        // Knop 89 en 79 (noot 100 en 101) op beide pagina's.
        assert_eq!(m.page_buttons, 4);
        let b = set.binding(1, n11).unwrap();
        assert_eq!(b.press[0], Action::PlaySample { sample: 0 });
        let Action::StartLight { clip } = b.press[1] else { panic!("{:?}", b.press) };
        // Op 60 in plaats van 120 BPM: halve ticks voor dezelfde tijd.
        let original = clip_of(&p, &p.binding(1, n11).unwrap().press[0]);
        assert_eq!(set.lights[clip].events.last().unwrap().tick * 2, original.events.last().unwrap().tick);
        assert!(set.bindings.iter().all(|b| b.press.iter().all(|a| !matches!(a, Action::SetPage { .. }))));
    }

    fn clip_of<'a>(p: &'a Project, a: &Action) -> &'a LightClip {
        let Action::StartLight { clip } = a else { panic!("geen licht: {a:?}") };
        &p.lights[*clip]
    }

    fn ms(p: &Project, tick: u32) -> f64 {
        tick as f64 / TPB as f64 * 60_000.0 / p.bpm
    }

    #[test]
    fn pattern_on_one_pad_becomes_a_light_clip() {
        let bytes = project(120, &[key_filter(&[11]), pattern(&[(100, vec![(11, RED), (12, RED)]), (50, vec![(12, BLUE)])], false)]);
        let c = convert(&bytes, "Show.approj").unwrap();
        let p = &c.project;
        assert_eq!(p.meta.title, "Show");
        assert_eq!(p.bindings.len(), 1, "alleen knop 11 doet iets");
        let b = &p.bindings[0];
        assert_eq!(Pad::from_index(11).and_then(pad_to_note), Some(b.note));
        assert!(b.release.is_empty());
        let clip = clip_of(p, &b.press[0]);
        let n11 = pad_to_note(Pad::from_index(11).unwrap()).unwrap();
        let n12 = pad_to_note(Pad::from_index(12).unwrap()).unwrap();
        // t=0: 11 en 12 rood; t=100: 11 uit, 12 blauw; t=150: 12 uit.
        let ev: Vec<(f64, u8, Option<Color>)> = clip.events.iter().map(|e| (ms(p, e.tick).round(), e.note, e.rgb)).collect();
        assert!(ev.contains(&(0.0, n11, Some(RED))));
        assert!(ev.contains(&(0.0, n12, Some(RED))));
        assert!(ev.contains(&(100.0, n11, None)));
        assert!(ev.contains(&(100.0, n12, Some(BLUE))));
        assert!(ev.contains(&(150.0, n12, None)));
        assert_eq!(ev.len(), 5);
        assert!(p.validate().is_ok());
        assert_eq!(p.report.area_level(AREA_LIGHTS), Level::Full);
        assert!(p.report.status.can_play(), "{:?}", p.report.status);
    }

    #[test]
    fn multi_forward_becomes_variants() {
        let a = vec![pattern(&[(100, vec![(11, RED)])], false)];
        let b = vec![pattern(&[(100, vec![(11, BLUE)])], false)];
        let bytes = project(120, &[key_filter(&[11]), multi(&[a, b], 0)]);
        let p = convert(&bytes, "m.approj").unwrap().project;
        let Action::Cycle { variants } = &p.bindings[0].press[0] else { panic!("varianten verwacht") };
        assert_eq!(variants.len(), 2);
        assert_eq!(clip_of(&p, &variants[0][0]).events[0].rgb, Some(RED));
        assert_eq!(clip_of(&p, &variants[1][0]).events[0].rgb, Some(BLUE));
        assert!(p.validate().is_ok());
    }

    #[test]
    fn group_and_delay_combine() {
        let late = vec![delay(250), pattern(&[(100, vec![(22, BLUE)])], false)];
        let now = vec![pattern(&[(100, vec![(11, RED)])], false)];
        let bytes = project(120, &[key_filter(&[11]), group(&[now, late])]);
        let p = convert(&bytes, "g.approj").unwrap().project;
        let clip = clip_of(&p, &p.bindings[0].press[0]);
        let n22 = pad_to_note(Pad::from_index(22).unwrap()).unwrap();
        let first22 = clip.events.iter().find(|e| e.note == n22).unwrap();
        assert_eq!(ms(&p, first22.tick).round(), 250.0);
    }

    #[test]
    fn infinite_pattern_keeps_last_frame_and_hold_release_plays_on_release() {
        let bytes = project(120, &[key_filter(&[11]), pattern(&[(100, vec![(11, RED)])], true)]);
        let p = convert(&bytes, "i.approj").unwrap().project;
        let clip = clip_of(&p, &p.bindings[0].press[0]);
        assert!(clip.events.iter().all(|e| e.rgb.is_some()), "laatste beeld blijft staan");

        // Hold in loslaat-stand: niets bij indrukken, licht bij loslaten, 200 ms later uit.
        let mut w = W::default();
        w.u8(12).time(false, 5, 200).f64(1.0).i32(0).b(true);
        let bytes = project(120, &[key_filter(&[11]), w.0]);
        let p = convert(&bytes, "h.approj").unwrap().project;
        let b = &p.bindings[0];
        assert!(b.press.is_empty());
        let rel = clip_of(&p, &b.release[0]);
        assert_eq!(rel.events.len(), 2);
        assert_eq!(ms(&p, rel.events[1].tick).round(), 200.0);
    }

    #[test]
    fn flip_and_rotate_preserve_one_logo_event_in_bypass() {
        let mut ctx = Ctx {
            bpm: 120.0,
            macros: [0; 4],
            tracks: &[],
            lp: None,
            counters: HashMap::new(),
            multi_keys: HashMap::new(),
            truncated: false,
            dropped_output: 0,
            page_macro: None,
            switch_to: None,
            clear: (false, false),
        };
        let logo = Sig { t: 0.0, idx: 100, c: RED, layer: 0 };
        let pad = Sig { idx: 23, ..logo };
        for (transform, target) in [(Kind::Flip { mode: 0, bypass: true }, 26), (Kind::Rotate { mode: 0, bypass: true }, 62)] {
            let result = run_device(&mut ctx, &transform, vec![logo, pad]);
            assert_eq!(result, vec![logo, pad, Sig { idx: target, ..pad }]);
        }
    }

    #[test]
    fn geometry_helpers() {
        assert_eq!(flip(11, 0), 18);
        assert_eq!(flip(11, 1), 81);
        assert_eq!(rotate(rotate(rotate(rotate(23, 0), 0), 0), 0), 23);
        assert_eq!(apply_root(11, 22, 11, false), Some(22));
        assert_eq!(apply_root(88, 33, 11, false), None);
        assert_eq!(apply_root(88, 33, 11, true), Some(0));
        assert_eq!(apply_root(4, 11, 11, false), Some(4));
        let o = Offset { x: 1, y: 0, absolute: false, ax: 0, ay: 0 };
        assert_eq!(apply_offset(18, &o, true, false), None);
        assert_eq!(apply_offset(18, &o, true, true), Some(11));
        assert_eq!(from_hsv(0.0, 1.0, 1.0), RED);
        let (h, s, v) = hsv(BLUE);
        assert_eq!((h.round(), s, v), (240.0, 1.0, 1.0));
    }
}
