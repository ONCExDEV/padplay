//! De toonsoort van een liedje, om liedjes te mengen zonder dat het vals klinkt.
//!
//! Per toon (C, C#, D …) wordt opgeteld hoe sterk hij klinkt; het profiel dat daar het best op past
//! (Krumhansl-Schmuckler) is de toonsoort.

use rustfft::{FftPlanner, num_complex::Complex32};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SongKey {
    /// 0 = C, 1 = C#, … 11 = B.
    pub tonic: u8,
    pub minor: bool,
}

const NAMES: [&str; 12] = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];
const MAJOR: [f32; 12] = [6.35, 2.23, 3.48, 2.33, 4.38, 4.09, 2.52, 5.19, 2.39, 3.66, 2.29, 2.88];
const MINOR: [f32; 12] = [6.33, 2.68, 3.52, 5.38, 2.60, 3.53, 2.54, 4.75, 3.98, 2.69, 3.34, 3.17];

impl SongKey {
    pub fn name(self) -> String {
        format!("{} {}", NAMES[self.tonic as usize % 12], if self.minor { "mineur" } else { "majeur" })
    }

    /// De grote-tertstoonsoort met dezelfde tonen (A mineur hoort bij C majeur).
    fn notes_of(self) -> i32 {
        (i32::from(self.tonic) + if self.minor { 3 } else { 0 }).rem_euclid(12)
    }

    /// Hoeveel halve tonen dit liedje omhoog of omlaag moet om bij `to` te passen (−6..=5), met zo
    /// weinig mogelijk verschuiven.
    pub fn shift_to(self, to: SongKey) -> i32 {
        (to.notes_of() - self.notes_of() + 6).rem_euclid(12) - 6
    }
}

fn correlate(chroma: &[f32; 12], profile: &[f32; 12], tonic: usize) -> f32 {
    let mc = chroma.iter().sum::<f32>() / 12.0;
    let mp = profile.iter().sum::<f32>() / 12.0;
    let (mut num, mut a, mut b) = (0.0, 0.0, 0.0);
    for i in 0..12 {
        let x = chroma[(tonic + i) % 12] - mc;
        let y = profile[i] - mp;
        num += x * y;
        a += x * x;
        b += y * y;
    }
    num / (a * b).sqrt().max(1e-9)
}

/// Toonsoort van een stereobuffer; `None` als er geen duidelijke tonen zijn.
pub fn detect(stereo: &[f32], rate: u32) -> Option<SongKey> {
    const N: usize = 8192;
    let mono: Vec<f32> = stereo.as_chunks::<2>().0.iter().map(|f| 0.5 * (f[0] + f[1])).collect();
    if mono.len() < N * 2 {
        return None;
    }
    let fft = FftPlanner::<f32>::new().plan_fft_forward(N);
    let window: Vec<f32> = (0..N).map(|i| 0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / N as f32).cos()).collect();
    // Hooguit 600 momenten, verspreid over het hele liedje.
    let hop = ((mono.len() - N) / 600).max(N / 2);
    let hz = rate as f32 / N as f32;
    let class: Vec<Option<usize>> = (0..N / 2)
        .map(|k| {
            let f = k as f32 * hz;
            (100.0..2000.0).contains(&f).then(|| ((69.0 + 12.0 * (f / 440.0).log2()).round() as i32).rem_euclid(12) as usize)
        })
        .collect();
    let mut chroma = [0.0f32; 12];
    let mut buf = vec![Complex32::default(); N];
    for at in (0..mono.len() - N).step_by(hop) {
        for (b, (x, w)) in buf.iter_mut().zip(mono[at..at + N].iter().zip(&window)) {
            *b = Complex32::new(x * w, 0.0);
        }
        fft.process(&mut buf);
        let mut here = [0.0f32; 12];
        for k in 1..N / 2 - 1 {
            let Some(c) = class[k] else { continue };
            let m = buf[k].norm();
            // Alleen echte tonen (pieken), geen ruis.
            if m > buf[k - 1].norm() && m > buf[k + 1].norm() {
                here[c] += m.sqrt();
            }
        }
        let sum: f32 = here.iter().sum();
        if sum > 1e-3 {
            for (c, h) in chroma.iter_mut().zip(here) {
                *c += h / sum;
            }
        }
    }
    if chroma.iter().sum::<f32>() < 1e-3 {
        return None;
    }
    (0..24usize).map(|i| (SongKey { tonic: (i % 12) as u8, minor: i >= 12 }, correlate(&chroma, if i < 12 { &MAJOR } else { &MINOR }, i % 12))).max_by(|a, b| a.1.total_cmp(&b.1)).map(|x| x.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chords(notes: &[[i32; 3]], rate: u32) -> Vec<f32> {
        let mut out = Vec::new();
        for c in notes {
            for i in 0..rate as usize {
                let t = i as f32 / rate as f32;
                let v: f32 = c.iter().map(|n| (std::f32::consts::TAU * 440.0 * 2f32.powf((n - 69) as f32 / 12.0) * t).sin() * 0.15).sum();
                out.extend([v, v]);
            }
        }
        out
    }

    #[test]
    fn finds_the_key_of_simple_chords() {
        // C – F – G – C.
        let k = detect(&chords(&[[60, 64, 67], [65, 69, 72], [67, 71, 74], [60, 64, 67]], 22_050), 22_050).unwrap();
        assert_eq!(k, SongKey { tonic: 0, minor: false }, "{}", k.name());
        // A mineur – D mineur – E – A mineur.
        let k = detect(&chords(&[[57, 60, 64], [62, 65, 69], [64, 68, 71], [57, 60, 64]], 22_050), 22_050).unwrap();
        assert_eq!(k, SongKey { tonic: 9, minor: true }, "{}", k.name());
        assert!(detect(&vec![0.0; 100_000], 44_100).is_none());
    }

    #[test]
    fn shifts_as_little_as_possible() {
        let k = |tonic, minor| SongKey { tonic, minor };
        assert_eq!(k(0, false).shift_to(k(0, false)), 0);
        assert_eq!(k(9, true).shift_to(k(0, false)), 0, "A mineur past bij C majeur");
        assert_eq!(k(11, false).shift_to(k(0, false)), 1);
        assert_eq!(k(0, false).shift_to(k(11, false)), -1);
        assert_eq!(k(0, false).shift_to(k(6, false)), -6);
    }
}
