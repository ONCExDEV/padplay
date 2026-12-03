//! Basis-signaalbewerking voor de analyse: spectrogram, banden, chroma en onset-curve.

use rustfft::FftPlanner;
use rustfft::num_complex::Complex;

pub const N_FFT: usize = 2048;
pub const HOP: usize = 512;
pub const N_BANDS: usize = 24;

/// Alle per-frame kenmerken die de rest van de analyse gebruikt.
pub struct Features {
    pub rate: f32,
    /// Frames per seconde.
    pub fps: f32,
    pub n_frames: usize,
    /// Spectral flux (breedband), genormaliseerd.
    pub onset: Vec<f32>,
    /// Flux in de lage tonen (kick/bas).
    pub low_onset: Vec<f32>,
    /// Log-energie per band per frame.
    pub bands: Vec<[f32; N_BANDS]>,
    /// Chroma (12 toonklassen) per frame.
    pub chroma: Vec<[f32; 12]>,
    /// RMS-luidheid per frame.
    pub rms: Vec<f32>,
}

impl Features {
    /// Tijd (s) van het midden van frame `t`.
    pub fn frame_time(&self, t: usize) -> f64 {
        (t * HOP + N_FFT / 2) as f64 / self.rate as f64
    }

    pub fn time_frame(&self, secs: f64) -> usize {
        let f = (secs * self.rate as f64 - (N_FFT / 2) as f64) / HOP as f64;
        f.round().max(0.0) as usize
    }
}

/// Mono-signaal omlaag samplen naar ~22 kHz (genoeg voor analyse, 2× sneller).
pub fn downsample(mono: &[f32], rate: u32) -> (Vec<f32>, f32) {
    let k = ((rate as f32 / 22050.0).round() as usize).max(1);
    if k == 1 {
        return (mono.to_vec(), rate as f32);
    }
    let out = mono.chunks(k).map(|c| c.iter().sum::<f32>() / c.len() as f32).collect();
    (out, rate as f32 / k as f32)
}

pub fn compute(mono: &[f32], rate: f32) -> Features {
    let n_frames = if mono.len() > N_FFT { (mono.len() - N_FFT) / HOP + 1 } else { 1 };
    let window: Vec<f32> =
        (0..N_FFT).map(|i| 0.5 - 0.5 * (2.0 * std::f32::consts::PI * i as f32 / N_FFT as f32).cos()).collect();
    let mut planner = FftPlanner::<f32>::new();
    let fft = planner.plan_fft_forward(N_FFT);
    let n_bins = N_FFT / 2 + 1;
    let bin_hz = rate / N_FFT as f32;

    // Band-indeling (logaritmisch 40 Hz .. 11 kHz).
    let lo = 40.0f32.ln();
    let hi = (11000.0f32.min(rate * 0.49)).ln();
    let band_of_bin: Vec<Option<usize>> = (0..n_bins)
        .map(|b| {
            let f = b as f32 * bin_hz;
            if f < 40.0 || f > hi.exp() {
                None
            } else {
                Some((((f.ln() - lo) / (hi - lo)) * N_BANDS as f32).min(N_BANDS as f32 - 1.0) as usize)
            }
        })
        .collect();
    let chroma_of_bin: Vec<Option<usize>> = (0..n_bins)
        .map(|b| {
            let f = b as f32 * bin_hz;
            if !(60.0..=5000.0).contains(&f) {
                None
            } else {
                let midi = 69.0 + 12.0 * (f / 440.0).log2();
                Some((midi.round() as i32).rem_euclid(12) as usize)
            }
        })
        .collect();
    let flux_max_bin = ((8000.0 / bin_hz) as usize).min(n_bins);
    let low_max_bin = ((200.0 / bin_hz) as usize).max(2).min(n_bins);

    let mut buf = vec![Complex::new(0.0f32, 0.0); N_FFT];
    let mut prev_log = vec![0.0f32; n_bins];
    let mut onset = Vec::with_capacity(n_frames);
    let mut low_onset = Vec::with_capacity(n_frames);
    let mut bands = Vec::with_capacity(n_frames);
    let mut chroma = Vec::with_capacity(n_frames);
    let mut rms = Vec::with_capacity(n_frames);
    let mut log_mag = vec![0.0f32; n_bins];

    for t in 0..n_frames {
        let start = t * HOP;
        let mut sum_sq = 0.0f32;
        for i in 0..N_FFT {
            let s = mono.get(start + i).copied().unwrap_or(0.0);
            sum_sq += s * s;
            buf[i] = Complex::new(s * window[i], 0.0);
        }
        rms.push((sum_sq / N_FFT as f32).sqrt());
        fft.process(&mut buf);
        let mut band = [0.0f32; N_BANDS];
        let mut ch = [0.0f32; 12];
        for b in 0..n_bins {
            let m = buf[b].norm();
            log_mag[b] = (1.0 + 100.0 * m).ln();
            if let Some(i) = band_of_bin[b] {
                band[i] += m * m;
            }
            if let Some(i) = chroma_of_bin[b] {
                ch[i] += m;
            }
        }
        let mut flux = 0.0;
        let mut low = 0.0;
        if t > 0 {
            for b in 1..flux_max_bin {
                let d = log_mag[b] - prev_log[b];
                if d > 0.0 {
                    flux += d;
                    if b < low_max_bin {
                        low += d;
                    }
                }
            }
        }
        prev_log.copy_from_slice(&log_mag);
        for v in band.iter_mut() {
            *v = (1e-6 + *v).ln();
        }
        let csum: f32 = ch.iter().sum::<f32>() + 1e-9;
        for v in ch.iter_mut() {
            *v /= csum;
        }
        onset.push(flux);
        low_onset.push(low);
        bands.push(band);
        chroma.push(ch);
    }
    let fps = rate / HOP as f32;
    let onset = normalize_onset(&onset, fps);
    let low_onset = normalize_onset(&low_onset, fps);
    Features { rate, fps, n_frames, onset, low_onset, bands, chroma, rms }
}

/// Lokaal gemiddelde eraf, half-wave gelijkrichten, delen door standaardafwijking.
fn normalize_onset(x: &[f32], fps: f32) -> Vec<f32> {
    let w = ((fps * 0.25) as usize).max(1);
    let mean = moving_average(x, w);
    let y: Vec<f32> = x.iter().zip(&mean).map(|(v, m)| (v - m).max(0.0)).collect();
    let n = y.len().max(1) as f32;
    let mu = y.iter().sum::<f32>() / n;
    let sd = (y.iter().map(|v| (v - mu) * (v - mu)).sum::<f32>() / n).sqrt().max(1e-9);
    y.iter().map(|v| v / sd).collect()
}

pub fn moving_average(x: &[f32], half: usize) -> Vec<f32> {
    let n = x.len();
    let mut prefix = vec![0.0f64; n + 1];
    for i in 0..n {
        prefix[i + 1] = prefix[i] + x[i] as f64;
    }
    (0..n)
        .map(|i| {
            let a = i.saturating_sub(half);
            let b = (i + half + 1).min(n);
            ((prefix[b] - prefix[a]) / (b - a) as f64) as f32
        })
        .collect()
}

pub fn mean(x: &[f32]) -> f32 {
    if x.is_empty() { 0.0 } else { x.iter().sum::<f32>() / x.len() as f32 }
}

pub fn std_dev(x: &[f32]) -> f32 {
    let m = mean(x);
    if x.is_empty() { 0.0 } else { (x.iter().map(|v| (v - m) * (v - m)).sum::<f32>() / x.len() as f32).sqrt() }
}
