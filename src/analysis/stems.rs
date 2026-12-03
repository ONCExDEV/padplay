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

#[cfg(test)]
mod tests {
    use super::*;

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
}
