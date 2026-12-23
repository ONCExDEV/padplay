//! Melodie en drums uit elkaar halen en drumklappen herkennen.
//!
//! Methode: harmonisch/percussief scheiden (HPSS, Fitzgerald 2010). In een spectrogram zijn
//! tonen horizontale lijnen (lang dezelfde frequentie) en drumklappen verticale lijnen (kort, alle
//! frequenties). Een mediaanfilter over de tijd houdt de tonen over, een mediaanfilter over de
//! frequenties de klappen. Daarmee maken we zachte maskers en splitsen we het stereosignaal.
//! Daarna zoeken we in het drumdeel de klappen en bepalen we per klap of het een kick, snare/clap,
//! hi-hat of iets anders is.

use rustfft::{FftPlanner, num_complex::Complex32};
use serde::{Deserialize, Serialize};

/// Soort drumklank.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum DrumKind {
    Kick,
    Snare,
    HiHat,
    Perc,
}

impl DrumKind {
    pub const ALL: [DrumKind; 4] = [DrumKind::Kick, DrumKind::Snare, DrumKind::HiHat, DrumKind::Perc];

    pub fn name(self) -> &'static str {
        match self {
            DrumKind::Kick => "Kick",
            DrumKind::Snare => "Snare",
            DrumKind::HiHat => "Hi-hat",
            DrumKind::Perc => "Percussie",
        }
    }

    /// Hoe lang een losse klap van deze soort ongeveer duurt (s).
    pub fn length(self) -> f64 {
        match self {
            DrumKind::Kick => 0.38,
            DrumKind::Snare => 0.32,
            DrumKind::HiHat => 0.14,
            DrumKind::Perc => 0.3,
        }
    }

    pub fn index(self) -> usize {
        self as usize
    }
}

/// Eén herkende drumklap.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct DrumHit {
    pub time: f64,
    pub kind: DrumKind,
    /// 0..1
    pub strength: f32,
    /// Zwaartepunt van het spectrum (Hz): hoe "helder" de klap klinkt.
    pub centroid: f32,
}

/// Resultaat van het scheiden (stereo, interleaved, zelfde lengte en samplefrequentie als de invoer).
pub struct Separation {
    pub melody: Vec<f32>,
    pub drums: Vec<f32>,
    pub hits: Vec<DrumHit>,
}

const MEDIAN_TIME: usize = 17;
const MEDIAN_FREQ: usize = 17;

/// Logaritmische codering in u16: de volgorde blijft gelijk (dus ook de mediaan) en het geheugen halveert.
fn enc(m: f32) -> u16 {
    (((m.max(1e-9)).log2() + 30.0) * 1000.0).clamp(0.0, 65535.0) as u16
}

fn dec(q: u16) -> f32 {
    2f32.powf(q as f32 / 1000.0 - 30.0)
}

fn median(buf: &mut [u16]) -> u16 {
    let mid = buf.len() / 2;
    *buf.select_nth_unstable(mid).1
}

/// Splits een stereobuffer in melodie en drums en zoek de drumklappen.
pub fn separate(stereo: &[f32], rate: u32) -> Separation {
    let frames = stereo.len() / 2;
    let n = if rate > 60_000 { 4096 } else { 2048 };
    let hop = n / 4;
    let bins = n / 2 + 1;
    if frames < n * 2 {
        return Separation { melody: stereo.to_vec(), drums: vec![0.0; stereo.len()], hits: Vec::new() };
    }
    let window: Vec<f32> = (0..n).map(|i| 0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / n as f32).cos()).collect();
    let mut planner = FftPlanner::<f32>::new();
    let fft = planner.plan_fft_forward(n);
    let ifft = planner.plan_fft_inverse(n);
    let n_frames = frames.div_ceil(hop) + 1;
    // Frame f is gecentreerd op sample f·hop.
    let frame_start = |f: usize| f as isize * hop as isize - (n / 2) as isize;

    // ---- Stap 1: spectrogram van het midden (L+R) ----
    let mut mags: Vec<u16> = vec![0; n_frames * bins];
    let mut buf = vec![Complex32::new(0.0, 0.0); n];
    for f in 0..n_frames {
        let s0 = frame_start(f);
        for (i, b) in buf.iter_mut().enumerate() {
            let k = s0 + i as isize;
            let v = if k >= 0 && (k as usize) < frames { 0.5 * (stereo[k as usize * 2] + stereo[k as usize * 2 + 1]) } else { 0.0 };
            *b = Complex32::new(v * window[i], 0.0);
        }
        fft.process(&mut buf);
        for k in 0..bins {
            mags[f * bins + k] = enc(buf[k].norm());
        }
    }

    // ---- Stap 2: maskers per frame, toepassen op L en R ----
    let mut harm = vec![0.0f32; stereo.len()];
    let mut wsum = vec![0.0f32; frames];
    let mut buf_l = vec![Complex32::new(0.0, 0.0); n];
    let mut buf_r = vec![Complex32::new(0.0, 0.0); n];
    let mut tmp: Vec<u16> = Vec::with_capacity(MEDIAN_TIME.max(MEDIAN_FREQ));
    let mut mask = vec![0.0f32; bins];
    let bin_hz = rate as f32 / n as f32;
    let low_max = (150.0 / bin_hz) as usize;
    let mid_max = (4000.0 / bin_hz) as usize;
    let high_min = (5000.0 / bin_hz) as usize;
    // Kenmerken van het drumdeel per frame: flux, laag, midden, hoog, zwaartepunt.
    let mut flux = vec![0.0f32; n_frames];
    let mut bands = vec![[0.0f32; 4]; n_frames];
    let mut prev_p = vec![0.0f32; bins];
    for f in 0..n_frames {
        let (t0, t1) = (f.saturating_sub(MEDIAN_TIME / 2), (f + MEDIAN_TIME / 2 + 1).min(n_frames));
        let mut fl = 0.0f32;
        let (mut lo, mut mi, mut hi, mut tot, mut cen) = (0.0f32, 0.0f32, 0.0f32, 0.0f32, 0.0f32);
        for k in 0..bins {
            tmp.clear();
            tmp.extend((t0..t1).map(|t| mags[t * bins + k]));
            let h = dec(median(&mut tmp));
            let (k0, k1) = (k.saturating_sub(MEDIAN_FREQ / 2), (k + MEDIAN_FREQ / 2 + 1).min(bins));
            tmp.clear();
            tmp.extend(mags[f * bins + k0..f * bins + k1].iter().copied());
            let p = dec(median(&mut tmp));
            let (h2, p2) = (h * h, p * p);
            let mh = h2 / (h2 + p2 + 1e-12);
            mask[k] = mh;
            // Drumdeel van dit frame (voor het zoeken van klappen).
            let pm = dec(mags[f * bins + k]) * (1.0 - mh);
            fl += (pm - prev_p[k]).max(0.0);
            prev_p[k] = pm;
            let e = pm * pm;
            tot += e;
            cen += e * k as f32 * bin_hz;
            if k <= low_max {
                lo += e;
            } else if k <= mid_max {
                mi += e;
            } else if k >= high_min {
                hi += e;
            }
        }
        flux[f] = fl;
        bands[f] = [lo, mi, hi, if tot > 0.0 { cen / tot } else { 0.0 }];
        let s0 = frame_start(f);
        for i in 0..n {
            let k = s0 + i as isize;
            let (l, r) = if k >= 0 && (k as usize) < frames { (stereo[k as usize * 2], stereo[k as usize * 2 + 1]) } else { (0.0, 0.0) };
            buf_l[i] = Complex32::new(l * window[i], 0.0);
            buf_r[i] = Complex32::new(r * window[i], 0.0);
        }
        fft.process(&mut buf_l);
        fft.process(&mut buf_r);
        for k in 0..n {
            let m = mask[if k < bins { k } else { n - k }];
            buf_l[k] *= m;
            buf_r[k] *= m;
        }
        ifft.process(&mut buf_l);
        ifft.process(&mut buf_r);
        let norm = 1.0 / n as f32;
        for i in 0..n {
            let k = s0 + i as isize;
            if k < 0 || k as usize >= frames {
                continue;
            }
            let k = k as usize;
            let w = window[i];
            harm[k * 2] += buf_l[i].re * norm * w;
            harm[k * 2 + 1] += buf_r[i].re * norm * w;
            wsum[k] += w * w;
        }
    }
    drop(mags);
    for (k, w) in wsum.iter().enumerate() {
        if *w > 1e-3 {
            harm[k * 2] /= w;
            harm[k * 2 + 1] /= w;
        }
    }
    let drums: Vec<f32> = stereo.iter().zip(&harm).map(|(x, h)| x - h).collect();
    let hits = find_hits(&flux, &bands, hop as f64 / rate as f64);
    Separation { melody: harm, drums, hits }
}

/// Klappen zoeken in de flux van het drumdeel en ze indelen.
fn find_hits(flux: &[f32], bands: &[[f32; 4]], frame_dt: f64) -> Vec<DrumHit> {
    if flux.len() < 8 {
        return Vec::new();
    }
    let mut sorted: Vec<f32> = flux.to_vec();
    sorted.sort_by(|a, b| a.total_cmp(b));
    let p95 = sorted[(sorted.len() as f32 * 0.95) as usize].max(1e-9);
    let floor = sorted[(sorted.len() as f32 * 0.5) as usize];
    let half = 8usize;
    let min_gap = (0.06 / frame_dt).ceil() as usize;
    let mut hits = Vec::new();
    let mut last: Option<usize> = None;
    for t in 1..flux.len() - 1 {
        let v = flux[t];
        if v < flux[t - 1] || v < flux[t + 1] {
            continue;
        }
        let (a, b) = (t.saturating_sub(half), (t + half + 1).min(flux.len()));
        let mean = flux[a..b].iter().sum::<f32>() / (b - a) as f32;
        if v < mean * 1.4 + 0.1 * p95 || v < floor * 2.0 {
            continue;
        }
        if last.is_some_and(|l| t - l < min_gap) {
            continue;
        }
        last = Some(t);
        // Kenmerken: dit frame en het volgende (de klap zelf).
        let mut e = [0.0f32; 4];
        for f in t..(t + 2).min(bands.len()) {
            for i in 0..3 {
                e[i] += bands[f][i];
            }
            e[3] = e[3].max(bands[f][3]);
        }
        let total = (e[0] + e[1] + e[2]).max(1e-12);
        let (lo, hi) = (e[0] / total, e[2] / total);
        let centroid = e[3];
        let kind = if lo > 0.45 {
            DrumKind::Kick
        } else if hi > 0.4 && lo < 0.12 {
            DrumKind::HiHat
        } else if centroid > 900.0 && centroid < 6000.0 {
            DrumKind::Snare
        } else {
            DrumKind::Perc
        };
        hits.push(DrumHit { time: t as f64 * frame_dt, kind, strength: (v / p95).min(1.0), centroid });
    }
    hits
}

/// Stapgrootte bij het zoeken naar klappen (samples).
const STEP: usize = 256;

/// Hoe klappen van één soort te herkennen zijn op hun eigen spoor.
struct Ear {
    /// Zachter dan dit deel van een flinke klap telt niet mee.
    least: f32,
    /// Zoveel keer luider dan vlak ervoor.
    rise: f32,
    /// Het hele spoor stiller dan dit deel van het luidste spoor: dan zit deze soort niet in het liedje.
    floor: f32,
    /// Een echte klap springt ook boven deze frequentie op, en wel zoveel keer. Een nadreun niet.
    above: f32,
    jump: f32,
}

/// Kick, snare, hi-hat, toms. Afgesteld op opnames waarvan elke klap bekend is.
const EARS: [Ear; 4] = [
    Ear { least: 0.3, rise: 1.3, floor: 0.05, above: 90.0, jump: 4.0 },
    Ear { least: 0.28, rise: 1.6, floor: 0.05, above: 150.0, jump: 2.0 },
    Ear { least: 0.07, rise: 1.5, floor: 0.02, above: 3000.0, jump: 1.5 },
    Ear { least: 0.3, rise: 2.0, floor: 0.12, above: 60.0, jump: 2.0 },
];

/// Volumeverloop: om de `STEP` samples de sterkte van de `win` samples erna.
fn levels(x: &[f32], win: usize) -> Vec<f32> {
    let mut sum = Vec::with_capacity(x.len() + 1);
    sum.push(0.0f64);
    let mut t = 0.0f64;
    for v in x {
        t += f64::from(v * v);
        sum.push(t);
    }
    (0..x.len() / STEP).map(|i| ((sum[(i * STEP + win).min(x.len())] - sum[i * STEP]) / win as f64).max(0.0).sqrt() as f32).collect()
}

/// Hoe hard een flinke klap is.
fn loudest(level: &[f32]) -> f32 {
    let mut v = level.to_vec();
    v.sort_by(f32::total_cmp);
    v.get(v.len() * 995 / 1000).copied().unwrap_or(0.0)
}

/// Alles onder `hz` weg.
fn high_pass(x: &[f32], hz: f32, rate: u32) -> Vec<f32> {
    pass(x, hz, rate, true)
}

/// Alleen wat boven (`high`) of juist onder `hz` zit.
fn pass(x: &[f32], hz: f32, rate: u32, high: bool) -> Vec<f32> {
    let (sin, c) = (std::f32::consts::TAU * hz / rate as f32).sin_cos();
    let al = sin / std::f32::consts::SQRT_2;
    let b1 = if high { -(1.0 + c) } else { 1.0 - c } / (1.0 + al);
    let (b0, a1, a2) = (b1.abs() / 2.0, -2.0 * c / (1.0 + al), (1.0 - al) / (1.0 + al));
    let mut out = x.to_vec();
    for _ in 0..2 {
        let (mut z1, mut z2) = (0.0f32, 0.0f32);
        for v in &mut out {
            let y = b0 * *v + z1;
            z1 = b1 * *v - a1 * y + z2;
            z2 = b0 * *v - a2 * y;
            *v = y;
        }
    }
    out
}

/// Klappen zoeken in de losse drumsporen van de AI (kick, snare, hi-hat, toms). Elke soort heeft zijn eigen
/// spoor, dus klappen tegelijk zitten elkaar niet in de weg.
pub fn kit_hits(kit: &[Vec<f32>; 4], rate: u32) -> Vec<DrumHit> {
    let mono: Vec<Vec<f32>> = kit.iter().map(|k| k.as_chunks::<2>().0.iter().map(|f| 0.5 * (f[0] + f[1])).collect()).collect();
    let level: Vec<Vec<f32>> = mono.iter().map(|m| levels(m, 512)).collect();
    let top: Vec<f32> = level.iter().map(|l| loudest(l)).collect();
    let most = top.iter().copied().fold(0.0f32, f32::max);
    let mut found: Vec<Vec<DrumHit>> = std::thread::scope(|s| {
        let jobs: Vec<_> = DrumKind::ALL.into_iter().zip(&EARS).zip(mono.iter().zip(&level)).map(|((kind, ear), (x, l))| (kind, ear, x, l, top[kind.index()])).collect();
        let jobs: Vec<_> = jobs.into_iter().map(|(kind, ear, x, l, top)| s.spawn(move || if top <= (most * ear.floor).max(1e-4) { Vec::new() } else { hits_on(x, l, top, kind, ear, rate) })).collect();
        jobs.into_iter().map(|j| j.join().unwrap_or_default()).collect()
    });
    // Een zwakke kick precies onder een hardere snare (of andersom) kan zijn wat de AI liet doorlekken.
    let louder = |all: &[DrumHit], h: &DrumHit| all.iter().skip(all.partition_point(|o| o.time < h.time - 0.03)).take_while(|o| o.time < h.time + 0.03).any(|o| o.strength > h.strength);
    let (sure, unsure): (Vec<DrumHit>, Vec<DrumHit>) = found[0].iter().partition(|h| h.strength >= 0.8 || !louder(&found[1], h));
    let mut kicks = sure;
    if !unsure.is_empty() && !kicks.is_empty() {
        // Een echte kick brengt nieuw diep laag mee, ongeveer evenveel als de andere kicks. Wat van een snare
        // komt niet; wat er dan aan laag klinkt is de nadreun van de vorige kick, en die telt dus niet.
        let low = pass(&mono[0], 100.0, rate, false);
        let len = rate as usize * 80 / 1000;
        let deep = |h: &DrumHit| {
            let at = ((h.time * f64::from(rate)) as usize).min(low.len());
            let power = |x: &[f32], a: usize, b: usize| x[a..b.min(x.len())].iter().map(|v| v * v).sum::<f32>() / (b - a).max(1) as f32;
            (power(&low, at, at + len) - power(&low, at.saturating_sub(len / 2), at)).max(0.0) / power(&mono[0], at, at + len).max(1e-9)
        };
        let mut usual: Vec<f32> = kicks.iter().map(deep).collect();
        usual.sort_by(f32::total_cmp);
        let least = usual[usual.len() / 2] * 0.1;
        kicks.extend(unsure.iter().filter(|h| deep(h) > least));
        kicks.sort_by(|a, b| a.time.total_cmp(&b.time));
    }
    let snares: Vec<DrumHit> = found[1].iter().filter(|h| h.strength >= 0.6 || !louder(&found[0], h)).copied().collect();
    (found[0], found[1]) = (kicks, snares);
    let mut hits = found.concat();
    hits.sort_by(|a, b| a.time.total_cmp(&b.time));
    hits
}

/// Waar een klap rond sample `near` precies begint, op 1 ms: waar het geluid een vijfde van zijn piek haalt.
fn starts_at(x: &[f32], near: usize, rate: u32) -> usize {
    let ms = (rate / 1000).max(1) as usize;
    let from = near.saturating_sub(15 * ms);
    let loud: Vec<f32> = x[from.min(x.len())..(near + 15 * ms).min(x.len())].chunks_exact(ms).map(|c| c.iter().fold(0.0, |a: f32, v| a.max(v.abs()))).collect();
    let top = |v: &[f32]| v.iter().copied().fold(0.0, f32::max);
    // Wat er vlak ervoor nog naklinkt is het begin niet.
    let enough = (top(&loud) * 0.2).max(top(&loud[..loud.len().min(5)]) * 1.3);
    loud.iter().position(|v| *v > enough).map_or(near, |i| from + i * ms)
}

fn hits_on(x: &[f32], e: &[f32], top: f32, kind: DrumKind, ear: &Ear, rate: u32) -> Vec<DrumHit> {
    let n = e.len();
    if n < 20 {
        return Vec::new();
    }
    let dt = STEP as f64 / f64::from(rate);
    let crisp = high_pass(x, ear.above, rate);
    let sharp = levels(&crisp, 256);
    let sharp_top = loudest(&sharp);
    let peak = |v: &[f32], a: usize, b: usize| v[a.min(v.len())..b.min(v.len())].iter().copied().fold(0.0f32, f32::max);
    let at = |i: usize| e[i.min(n - 1)];
    let fft = FftPlanner::<f32>::new().plan_fft_forward(2048);
    let mut out: Vec<DrumHit> = Vec::new();
    let mut last: Option<usize> = None;
    for i in 1..n - 1 {
        let before = e[i.saturating_sub(3)..=i].iter().copied().fold(f32::MAX, f32::min);
        let p = peak(e, i, i + 5);
        let slope = at(i + 1) - at(i - 1);
        // Het moet hier ook echt stijgen: in de stilte vlak ervoor telt nog niet.
        if p <= ear.least * top || p <= ear.rise * before || slope <= 0.2 * (p - before) || slope < at(i + 2) - at(i) || slope < at(i) - at(i.saturating_sub(2)) {
            continue;
        }
        if last.is_some_and(|l| (i - l) as f64 * dt < 0.05) {
            continue;
        }
        last = Some(i);
        let was = &sharp[i.saturating_sub(10)..i.saturating_sub(3).max(1)];
        let now = peak(&sharp, i.saturating_sub(2), i + 6);
        if now <= ear.jump * was.iter().sum::<f32>() / was.len() as f32 || now <= sharp_top * 0.02 {
            continue;
        }
        // Hoe helder de klap klinkt: het zwaartepunt van zijn eerste 46 ms.
        let from = i * STEP + 128;
        let mut buf: Vec<Complex32> = (0..2048).map(|k| Complex32::new(x.get(from + k).copied().unwrap_or(0.0) * (0.5 + 0.5 * (std::f32::consts::PI * k as f32 / 2048.0).cos()), 0.0)).collect();
        fft.process(&mut buf);
        let (mut all, mut sum) = (0.0f32, 0.0f32);
        for (k, b) in buf[1..1024].iter().enumerate() {
            all += b.norm_sqr();
            sum += b.norm_sqr() * (k + 1) as f32;
        }
        let centroid = if all > 1e-12 { sum / all * rate as f32 / 2048.0 } else { 0.0 };
        out.push(DrumHit { time: starts_at(&crisp, i * STEP + 256, rate) as f64 / f64::from(rate), kind, strength: (p / top).clamp(0.05, 1.0), centroid });
    }
    out
}

/// Het drumspoor zonder de klappen waarvoor `mine` waar is, met de losse sporen erbij: van elke soort gaat
/// precies zijn eigen geluid eruit, vanaf jouw klap tot de volgende die blijft. De rest klinkt onveranderd.
pub fn without_apart(drums: &[f32], kit: [&[f32]; 4], hits: &[DrumHit], mine: &[bool], rate: u32) -> Vec<f32> {
    if hits.iter().zip(mine).all(|(_, m)| *m) {
        return vec![0.0; drums.len()];
    }
    let mut out = drums.to_vec();
    let fade = f64::from(rate) * 0.006;
    for kind in DrumKind::ALL {
        let own: Vec<(f64, bool)> = hits.iter().zip(mine).filter(|(h, _)| h.kind == kind).map(|(h, m)| ((h.time - 0.008) * f64::from(rate), *m)).collect();
        if !own.iter().any(|o| o.1) {
            continue;
        }
        let (mut i, mut gate) = (0usize, 0.0f32);
        for (f, (o, k)) in out.as_chunks_mut::<2>().0.iter_mut().zip(kit[kind.index()].as_chunks::<2>().0).enumerate() {
            while i < own.len() && own[i].0 <= f as f64 {
                i += 1;
            }
            // Voor de eerste klap hoort wat er klinkt bij die klap.
            let gone = own[i.saturating_sub(1)].1;
            let step = (1.0 / fade) as f32;
            gate = if gone { (gate + step).min(1.0) } else { (gate - step).max(0.0) };
            o[0] -= k[0] * gate;
            o[1] -= k[1] * gate;
        }
    }
    out
}

/// Het drumspoor zonder de soorten in `mine`: rond elke klap daarvan gaat alleen het stuk van het
/// geluid weg waar die soort klinkt (een kick laag, een hi-hat hoog). Speelt er verder niets, dan is
/// het stil; zo blijven er geen restjes over.
pub fn without_kinds(drums: &[f32], hits: &[DrumHit], mine: &[DrumKind], rate: u32) -> Vec<f32> {
    without(drums, hits, &hits.iter().map(|h| mine.contains(&h.kind)).collect::<Vec<_>>(), rate)
}

/// Het drumspoor zonder de klappen waarvoor `mine` (zelfde volgorde als `hits`) waar is.
pub fn without(drums: &[f32], hits: &[DrumHit], mine: &[bool], rate: u32) -> Vec<f32> {
    let frames = drums.len() / 2;
    let others: Vec<f64> = hits.iter().zip(mine).filter(|(_, m)| !**m).map(|(h, _)| h.time).collect();
    let gone: Vec<(f64, DrumKind)> = hits.iter().zip(mine).filter(|(_, m)| **m).map(|(h, _)| (h.time, h.kind)).collect();
    if others.is_empty() || frames == 0 {
        return vec![0.0; drums.len()];
    }
    if gone.is_empty() {
        return drums.to_vec();
    }
    let n = if rate > 60_000 { 4096 } else { 2048 };
    let hop = n / 4;
    let hz = rate as f32 / n as f32;
    let window: Vec<f32> = (0..n).map(|i| 0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / n as f32).cos()).collect();
    let mut planner = FftPlanner::<f32>::new();
    let (fft, ifft) = (planner.plan_fft_forward(n), planner.plan_fft_inverse(n));
    // Welk deel van het geluid bij een soort hoort, en hoe lang de harde tik van het begin over alles
    // heen klinkt.
    let band = |k: DrumKind| match k {
        DrumKind::Kick => (0.0, 260.0),
        DrumKind::Snare => (140.0, 7000.0),
        DrumKind::HiHat => (5000.0, 30_000.0),
        DrumKind::Perc => (120.0, 12_000.0),
    };
    let edge = n as f64 / 2.0 / f64::from(rate);
    let mut out = vec![0.0f32; drums.len()];
    let mut sum = vec![0.0f32; frames];
    let mut buf = vec![Complex32::default(); n];
    let mut gain = vec![1.0f32; n / 2 + 1];
    let (mut first, mut next_other) = (0usize, 0usize);
    for f in 0..frames.div_ceil(hop) + 1 {
        let s0 = (f * hop) as isize - (n / 2) as isize;
        let t = (f * hop) as f64 / f64::from(rate);
        while next_other < others.len() && others[next_other] <= t + edge {
            next_other += 1;
        }
        // Hoe lang geleden iets klonk dat moet blijven: daarna zacht naar stil.
        let quiet = next_other.checked_sub(1).map_or(f64::INFINITY, |i| t - others[i]);
        let open = (1.0 - (quiet - 0.9) / 0.4).clamp(0.0, 1.0) as f32;
        gain.fill(open);
        while first < gone.len() && gone[first].0 < t - 0.6 {
            first += 1;
        }
        for &(at, kind) in gone[first..].iter().take_while(|g| g.0 <= t + edge) {
            let dt = t - at;
            // Klinkt er precies tegelijk iets anders, dan blijft de tik daarvan staan.
            let i = others.partition_point(|o| *o < at - 0.03);
            let alone = others.get(i).is_none_or(|o| *o > at + 0.03);
            let body = (1.0 - (dt - kind.length()) / 0.08).clamp(0.0, 1.0) as f32;
            let tick = if alone { (1.0 - (dt - 0.03) / 0.04).clamp(0.0, 1.0) as f32 } else { 0.0 };
            let (lo, hi) = band(kind);
            for (k, g) in gain.iter_mut().enumerate() {
                let fr = k as f32 * hz;
                let in_band = fr >= lo && fr <= hi;
                *g *= 1.0 - if in_band { body.max(tick) } else { tick };
            }
        }
        if gain.iter().all(|g| *g < 1e-3) {
            // Niets te horen: alleen het gewicht telt mee.
            for (i, w) in window.iter().enumerate() {
                let k = s0 + i as isize;
                if k >= 0 && (k as usize) < frames {
                    sum[k as usize] += w * w;
                }
            }
            continue;
        }
        // Links en rechts in één keer: de versterking is voor beide gelijk.
        for (i, b) in buf.iter_mut().enumerate() {
            let k = s0 + i as isize;
            *b = if k >= 0 && (k as usize) < frames { Complex32::new(drums[k as usize * 2] * window[i], drums[k as usize * 2 + 1] * window[i]) } else { Complex32::default() };
        }
        fft.process(&mut buf);
        for (k, b) in buf.iter_mut().enumerate() {
            *b *= gain[k.min(n - k)];
        }
        ifft.process(&mut buf);
        for (i, b) in buf.iter().enumerate() {
            let k = s0 + i as isize;
            if k >= 0 && (k as usize) < frames {
                let (k, w) = (k as usize, window[i]);
                out[k * 2] += b.re / n as f32 * w;
                out[k * 2 + 1] += b.im / n as f32 * w;
                sum[k] += w * w;
            }
        }
    }
    for (k, w) in sum.iter().enumerate() {
        if *w > 1e-3 {
            out[k * 2] /= w;
            out[k * 2 + 1] /= w;
        }
    }
    out
}

/// De mooiste losse klappen van één soort, beste eerst: hard, en met zo lang mogelijk niets erna.
/// Klappen die precies samenvallen met een andere soort komen achteraan.
pub fn best_hits(hits: &[DrumHit], kind: DrumKind, n: usize) -> Vec<DrumHit> {
    let mut scored: Vec<(f32, DrumHit)> = hits
        .iter()
        .enumerate()
        .filter(|(_, h)| h.kind == kind)
        .map(|(i, h)| {
            let together = hits.iter().enumerate().skip(i.saturating_sub(3)).take(7).any(|(j, o)| j != i && (o.time - h.time).abs() < 0.03);
            let next = hits[i..].iter().map(|o| o.time - h.time).find(|d| *d > 0.03).unwrap_or(1.0);
            let room = (next / kind.length()).min(1.0) as f32;
            (h.strength * 0.5 + room - if together { 1.0 } else { 0.0 }, *h)
        })
        .collect();
    scored.sort_by(|a, b| b.0.total_cmp(&a.0));
    scored.into_iter().take(n).map(|x| x.1).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Andere drums blijven klinken als jij de kick speelt, en niets blijft over als jij alles doet.
    #[test]
    fn a_hit_you_do_not_play_stays_as_it_was() {
        let rate = 8000;
        let mut drums = vec![0.0f32; rate * 4 * 2];
        for at in [1, 3] {
            for i in 0..800 {
                let v = (i as f32 * 0.08).sin() * (1.0 - i as f32 / 800.0);
                drums[(at * rate + i) * 2] = v;
                drums[(at * rate + i) * 2 + 1] = v;
            }
        }
        let hit = |time| DrumHit { time, kind: DrumKind::Kick, strength: 1.0, centroid: 100.0 };
        // Alleen de kick in de eerste helft speel je zelf.
        let out = without(&drums, &[hit(1.0), hit(3.0)], &[true, false], rate as u32);
        let loud = |b: &[f32], at: usize| b[at * rate * 2..(at * rate + 800) * 2].iter().map(|v| v * v).sum::<f32>();
        assert!(loud(&out, 1) < loud(&drums, 1) * 0.05);
        // Op de afronding van de berekening na gelijk.
        assert!(out[2 * rate * 2..].iter().zip(&drums[2 * rate * 2..]).all(|(a, b)| (a - b).abs() < 1e-5));
    }

    #[test]
    fn drums_you_play_leave_and_the_others_stay() {
        let rate = 44_100u32;
        let n = rate as usize * 4;
        let mut x = vec![0.0f32; n * 2];
        let mut hits = Vec::new();
        let mut put = |t: f64, hz: f32, len: f32, kind| {
            hits.push(DrumHit { time: t, kind, strength: 1.0, centroid: hz });
            let s0 = (t * f64::from(rate)) as usize;
            for i in 0..(len * 3.0 * rate as f32) as usize {
                if s0 + i < n {
                    let s = i as f32 / rate as f32;
                    let v = 0.5 * (-s / len * 2.0).exp() * (std::f32::consts::TAU * hz * s).sin();
                    x[(s0 + i) * 2] += v;
                    x[(s0 + i) * 2 + 1] += v * 0.5;
                }
            }
        };
        for i in 0..4 {
            put(f64::from(i) + 0.2, 60.0, 0.15, DrumKind::Kick);
            put(f64::from(i) + 0.2, 9000.0, 0.04, DrumKind::HiHat);
            put(f64::from(i) + 0.7, 9000.0, 0.04, DrumKind::HiHat);
        }
        let level = |b: &[f32], t: f64, hz: f32| {
            let s0 = (t * f64::from(rate)) as usize;
            let (mut re, mut im) = (0.0f32, 0.0f32);
            for i in 0..3000 {
                let a = std::f32::consts::TAU * hz * i as f32 / rate as f32;
                re += b[(s0 + i) * 2] * a.cos();
                im += b[(s0 + i) * 2] * a.sin();
            }
            (re * re + im * im).sqrt()
        };
        let out = without_kinds(&x, &hits, &[DrumKind::Kick], rate);
        assert_eq!(out.len(), x.len());
        for i in 0..4 {
            let t = f64::from(i) + 0.2;
            assert!(level(&out, t, 60.0) < level(&x, t, 60.0) * 0.1, "kick weg");
            assert!(level(&out, t, 9000.0) > level(&x, t, 9000.0) * 0.8, "hi-hat op de kick blijft");
            assert!(level(&out, t + 0.5, 9000.0) > level(&x, t + 0.5, 9000.0) * 0.9, "losse hi-hat blijft");
        }
        assert!(without_kinds(&x, &hits, &[DrumKind::Kick, DrumKind::HiHat], rate).iter().all(|v| *v == 0.0));
        assert_eq!(without_kinds(&x, &hits, &[DrumKind::Snare], rate), x);
    }

    #[test]
    fn splits_tones_from_clicks_and_finds_kicks() {
        let rate = 22050u32;
        let secs = 4.0;
        let n = (rate as f64 * secs) as usize;
        let mut s = Vec::with_capacity(n * 2);
        for i in 0..n {
            let t = i as f64 / rate as f64;
            // Aanhoudende toon + een kick elke halve seconde.
            let tone = 0.2 * (std::f64::consts::TAU * 440.0 * t).sin();
            let bt = t % 0.5;
            let kick = if bt < 0.15 { 0.8 * (-bt * 30.0).exp() * (std::f64::consts::TAU * (55.0 + 90.0 * (-bt * 40.0).exp()) * bt).sin() } else { 0.0 };
            let v = (tone + kick) as f32;
            s.push(v);
            s.push(v);
        }
        let sep = separate(&s, rate);
        assert_eq!(sep.melody.len(), s.len());
        assert_eq!(sep.drums.len(), s.len());
        // Tussen de kicks in (stil drumdeel) zit de toon vooral in de melodie.
        let rms = |x: &[f32], a: usize, b: usize| (x[a * 2..b * 2].iter().map(|v| v * v).sum::<f32>() / (2 * (b - a)) as f32).sqrt();
        let (a, b) = ((rate as f64 * 1.3) as usize, (rate as f64 * 1.45) as usize);
        assert!(rms(&sep.melody, a, b) > 2.0 * rms(&sep.drums, a, b), "toon in melodie");
        // Kicks gevonden, ongeveer elke halve seconde.
        let kicks: Vec<&DrumHit> = sep.hits.iter().filter(|h| h.kind == DrumKind::Kick).collect();
        assert!(kicks.len() >= 5, "{:?}", sep.hits);
        for k in &kicks {
            let off = (k.time / 0.5 - (k.time / 0.5).round()).abs() * 0.5;
            assert!(off < 0.06, "kick op {}", k.time);
        }
    }

    /// 120 BPM: kick op 1 en 3, snare op 2 en 4, hi-hat op elke achtste; elk op zijn eigen spoor.
    fn kit(rate: u32) -> [Vec<f32>; 4] {
        use crate::audio::drums::DrumSound;
        let mut kit: [Vec<f32>; 4] = std::array::from_fn(|_| vec![0.0f32; rate as usize * 2 * 8]);
        let mut put = |k: usize, sound: DrumSound, t: f64, g: f32| {
            let at = (t * f64::from(rate)) as usize * 2;
            for (i, v) in sound.render(rate, 0.0, 1.0).iter().enumerate() {
                if let Some(x) = kit[k].get_mut(at + i) {
                    *x += v * g;
                }
            }
        };
        for e in 0..32 {
            let t = e as f64 * 0.25 + 0.01;
            put(2, DrumSound::HatClosed, t, 0.35);
            match e % 4 {
                0 => put(0, DrumSound::Kick, t, 0.8),
                2 => put(1, DrumSound::Snare, t, 0.7),
                _ => {}
            }
        }
        kit
    }

    /// Kick en klap samen, de kick wat zachter dan de rest: die hoort erbij. Een snare die in het kickspoor
    /// doorlekt mist het diepe laag en telt niet.
    #[test]
    fn a_soft_kick_under_a_snare_counts_and_a_leak_does_not() {
        use crate::audio::drums::DrumSound;
        let rate = 44_100u32;
        let mut kit: [Vec<f32>; 4] = std::array::from_fn(|_| vec![0.0f32; rate as usize * 2 * 9]);
        let mut put = |k: usize, sound: DrumSound, t: f64, g: f32| {
            let at = (t * f64::from(rate)) as usize * 2;
            for (x, v) in kit[k][at..].iter_mut().zip(sound.render(rate, 0.0, 1.0).iter()) {
                *x += v * g;
            }
        };
        for b in 0..4 {
            let t = f64::from(b) * 2.0 + 0.01;
            put(0, DrumSound::Kick, t, 0.8);
            put(0, DrumSound::Kick, t + 0.5, 0.45);
            put(1, DrumSound::Snare, t + 0.5, 0.8);
            put(0, DrumSound::Snare, t + 1.0, 0.5);
            put(1, DrumSound::Snare, t + 1.0, 0.8);
        }
        let hits = kit_hits(&kit, rate);
        let kicks: Vec<f64> = hits.iter().filter(|h| h.kind == DrumKind::Kick).map(|h| h.time).collect();
        assert_eq!(kicks.len(), 8, "{kicks:?}");
        assert!(kicks.iter().all(|t| t.rem_euclid(2.0) < 0.6), "{kicks:?}");
        // De proef klopt alleen als het lek zelf hard genoeg is om op te vallen.
        let alone = kit_hits(&[kit[0].clone(), vec![0.0; kit[0].len()], vec![0.0; kit[0].len()], vec![0.0; kit[0].len()]], rate);
        assert_eq!(alone.len(), 12, "zonder snarespoor tellen de lekken mee");
    }

    #[test]
    fn finds_every_hit_on_its_own_track_and_nothing_else() {
        let rate = 44_100u32;
        let mut kit = kit(rate);
        // Een lage nadreun zonder tik na elke kick is geen nieuwe klap.
        for b in 0..8 {
            let at = (f64::from(b) * f64::from(rate)) as usize + 8000;
            for i in 0..9000usize {
                let v = 0.4 * (i as f32 * std::f32::consts::PI / 9000.0).sin() * (std::f32::consts::TAU * 45.0 * i as f32 / rate as f32).sin();
                if let Some(f) = kit[0].get_mut((at + i) * 2..(at + i) * 2 + 2) {
                    f[0] += v;
                    f[1] += v;
                }
            }
        }
        let hits = kit_hits(&kit, rate);
        let times = |kind| hits.iter().filter(|h| h.kind == kind).map(|h| h.time).collect::<Vec<_>>();
        for (kind, n, first, every) in [(DrumKind::Kick, 8, 0.01, 1.0), (DrumKind::Snare, 8, 0.51, 1.0), (DrumKind::HiHat, 32, 0.01, 0.25)] {
            let t = times(kind);
            assert_eq!(t.len(), n, "{kind:?} {t:?}");
            for (i, t) in t.iter().enumerate() {
                assert!((t - first - i as f64 * every).abs() < 0.015, "{kind:?} {i} {t}");
            }
        }
        assert!(times(DrumKind::Perc).is_empty());
        assert!(hits.is_sorted_by(|a, b| a.time <= b.time));
        assert!(kit_hits(&std::array::from_fn(|_| vec![0.0; 200_000]), rate).is_empty());
    }

    #[test]
    fn your_own_drums_leave_from_their_own_track() {
        let rate = 44_100u32;
        let kit = kit(rate);
        let drums: Vec<f32> = (0..kit[0].len()).map(|i| kit.iter().map(|k| k[i]).sum()).collect();
        let hits = kit_hits(&kit, rate);
        let parts: [&[f32]; 4] = std::array::from_fn(|k| &kit[k][..]);
        let same = |a: &[f32], b: &dyn Fn(usize) -> f32, r: std::ops::Range<usize>| r.clone().all(|i| (a[i] - b(i)).abs() < 1e-3);
        let no_kick: Vec<bool> = hits.iter().map(|h| h.kind == DrumKind::Kick).collect();
        let out = without_apart(&drums, parts, &hits, &no_kick, rate);
        // Snare en hi-hat zijn onaangeroerd, ook precies op de kick. De eerste paar ms zijn de overgang.
        assert!(same(&out, &|i| kit[1][i] + kit[2][i] + kit[3][i], 2000..drums.len()));
        // Alleen de eerste kick zelf spelen: vanaf de tweede klinkt alles weer.
        let mut first = vec![false; hits.len()];
        first[hits.iter().position(|h| h.kind == DrumKind::Kick).unwrap()] = true;
        let out = without_apart(&drums, parts, &hits, &first, rate);
        assert!(same(&out, &|i| drums[i], rate as usize * 2 + 2000..drums.len()));
        assert!(without_apart(&drums, parts, &hits, &vec![true; hits.len()], rate).iter().all(|v| *v == 0.0));
    }
}
