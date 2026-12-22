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

/// Klappen zoeken in een schoon drumspoor (van de AI). Anders dan bij HPSS kunnen er op hetzelfde
/// moment meer klappen gevonden worden, zoals een kick met een hi-hat erop.
pub fn detect_hits(drums: &[f32], rate: u32) -> Vec<DrumHit> {
    let n = if rate > 60_000 { 4096 } else { 2048 };
    let hop = (rate as usize / 172).max(64);
    let mono: Vec<f32> = drums.as_chunks::<2>().0.iter().map(|f| 0.5 * (f[0] + f[1])).collect();
    if mono.len() < n * 2 {
        return Vec::new();
    }
    let fft = FftPlanner::<f32>::new().plan_fft_forward(n);
    let window: Vec<f32> = (0..n).map(|i| 0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / n as f32).cos()).collect();
    let hz = rate as f32 / n as f32;
    // Laag = kick, midden = snare en toms, kraak = de ruis van een snare, hoog = hi-hat en bekkens.
    const BANDS: [(f32, f32); 4] = [(30.0, 110.0), (150.0, 600.0), (1800.0, 5000.0), (7500.0, 16_000.0)];
    let frames = mono.len() / hop;
    let mut level = vec![[0.0f32; 4]; frames];
    let mut centroid = vec![0.0f32; frames];
    let mut buf = vec![Complex32::default(); n];
    for f in 0..frames {
        let s0 = (f * hop) as isize - (n / 2) as isize;
        for (i, b) in buf.iter_mut().enumerate() {
            let k = s0 + i as isize;
            let v = if k >= 0 && (k as usize) < mono.len() { mono[k as usize] } else { 0.0 };
            *b = Complex32::new(v * window[i], 0.0);
        }
        fft.process(&mut buf);
        let (mut tot, mut cen) = (0.0f32, 0.0f32);
        for k in 1..n / 2 {
            let fr = k as f32 * hz;
            let e = buf[k].norm_sqr();
            tot += e;
            cen += e * fr;
            for (b, (lo, hi)) in BANDS.iter().enumerate() {
                if fr >= *lo && fr < *hi {
                    level[f][b] += e;
                }
            }
        }
        for b in &mut level[f] {
            *b = b.sqrt();
        }
        centroid[f] = if tot > 1e-9 { cen / tot } else { 0.0 };
    }
    // Hoe sterk elke band ineens luider wordt, vergeleken met de harde klappen in het liedje.
    let rise: Vec<[f32; 4]> = (0..frames).map(|f| std::array::from_fn(|b| if f < 3 { level[f][b] } else { (level[f][b] - level[f - 3][b]).max(0.0) })).collect();
    let loud: [f32; 4] = std::array::from_fn(|b| {
        let mut v: Vec<f32> = rise.iter().map(|r| r[b]).collect();
        v.sort_by(f32::total_cmp);
        v[(v.len() * 985 / 1000).min(v.len() - 1)]
    });
    let top = loud.iter().copied().fold(0.0f32, f32::max);
    if top < 1e-4 {
        return Vec::new();
    }
    // Een band die nooit echt meedoet (geen hi-hats in het liedje) telt niet mee.
    let scale: [f32; 4] = std::array::from_fn(|b| loud[b].max(top * 0.02));
    let dt = hop as f64 / f64::from(rate);
    let gap = (0.07 / dt).ceil() as usize;
    let strength: Vec<f32> = rise.iter().map(|r| (0..4).map(|b| (r[b] / scale[b]).min(1.5)).fold(0.0, f32::max)).collect();
    let mut hits = Vec::new();
    let mut last = 0usize;
    let mut f = 1;
    while f + 1 < frames {
        let s = strength[f];
        let peak = s >= 0.22 && s >= strength[f - 1] && s > strength[f + 1] && (hits.is_empty() || f - last >= gap);
        if !peak {
            f += 1;
            continue;
        }
        last = f;
        let around = f.saturating_sub(2)..(f + 4).min(frames);
        let r: [f32; 4] = std::array::from_fn(|b| around.clone().map(|k| rise[k][b]).fold(0.0, f32::max) / scale[b]);
        let cen = around.clone().map(|k| centroid[k]).fold(0.0, f32::max);
        // Het begin van de klap ligt net voor de piek.
        let time = ((f as f64 - 1.5) * dt).max(0.0);
        let mut add = |kind, strength: f32| hits.push(DrumHit { time, kind, strength: strength.clamp(0.05, 1.0), centroid: cen });
        let kick = r[0] > 0.3;
        let snare = r[2] > 0.35 && r[1] > 0.25 && r[2] + r[1] > r[0] * 0.6;
        if kick {
            add(DrumKind::Kick, r[0]);
        }
        if snare {
            add(DrumKind::Snare, (r[1] + r[2]) * 0.5);
        }
        if r[3] > 0.25 && !snare {
            add(DrumKind::HiHat, r[3]);
        }
        if !kick && !snare && r[3] <= 0.25 {
            add(DrumKind::Perc, r[1].max(r[2]));
        }
        f += 1;
    }
    hits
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

    #[test]
    fn finds_kicks_snares_and_hats_in_a_clean_drum_track() {
        use crate::audio::drums::DrumSound;
        let rate = 44_100u32;
        // 120 BPM: kick op 1 en 3, snare op 2 en 4, hi-hat op elke achtste.
        let mut s = vec![0.0f32; rate as usize * 2 * 8];
        let mut put = |sound: DrumSound, t: f64, g: f32| {
            let at = (t * f64::from(rate)) as usize * 2;
            for (i, v) in sound.render(rate, 0.0, 1.0).iter().enumerate() {
                if let Some(x) = s.get_mut(at + i) {
                    *x += v * g;
                }
            }
        };
        for e in 0..32 {
            let t = e as f64 * 0.25;
            put(DrumSound::HatClosed, t, 0.35);
            match e % 4 {
                0 => put(DrumSound::Kick, t, 0.8),
                2 => put(DrumSound::Snare, t, 0.7),
                _ => {}
            }
        }
        let hits = detect_hits(&s, rate);
        let near = |kind, t: f64| hits.iter().any(|h| h.kind == kind && (h.time - t).abs() < 0.03);
        let kicks = (0..8).filter(|k| near(DrumKind::Kick, *k as f64)).count();
        let snares = (0..8).filter(|k| near(DrumKind::Snare, *k as f64 + 0.5)).count();
        let hats = (0..16).filter(|k| near(DrumKind::HiHat, *k as f64 * 0.5 + 0.25)).count();
        assert!(kicks >= 7 && snares >= 7 && hats >= 14, "kick {kicks}/8 snare {snares}/8 hat {hats}/16 {:?}", &hits[..hits.len().min(12)]);
        assert!(hits.iter().filter(|h| h.kind == DrumKind::Kick).count() <= 10, "geen verzonnen kicks");
        let best = best_hits(&hits, DrumKind::HiHat, 3);
        assert!(best.len() == 3 && best.iter().all(|h| (h.time / 0.5).fract() > 0.2), "losse hi-hats eerst: {best:?}");
        assert!(detect_hits(&vec![0.0; 200_000], rate).is_empty());
    }
}
