//! Ingebouwde drumklanken, berekend in plaats van opgenomen (zoals een drumcomputer).
//!
//! Drums uit een liedje knippen lukt zonder AI-scheiding nooit echt schoon: er klinken stemmen,
//! gitaren en bas mee. Deze klanken zijn altijd schoon, kosten geen download en zijn per pad
//! te stemmen (toonhoogte) en korter of langer te maken.

use crate::analysis::stems::DrumKind;
use serde::{Deserialize, Serialize};
use std::f32::consts::TAU;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum DrumSound {
    Kick,
    Kick808,
    KickHard,
    Snare,
    SnareTight,
    Clap,
    Rim,
    Snap,
    HatClosed,
    HatPedal,
    HatOpen,
    Shaker,
    Tambourine,
    TomLow,
    TomMid,
    TomHigh,
    Conga,
    Clave,
    Cowbell,
    Crash,
    Ride,
    Zap,
}

impl DrumSound {
    pub const ALL: [DrumSound; 22] = [
        DrumSound::Kick,
        DrumSound::Kick808,
        DrumSound::KickHard,
        DrumSound::Snare,
        DrumSound::SnareTight,
        DrumSound::Clap,
        DrumSound::Rim,
        DrumSound::Snap,
        DrumSound::HatClosed,
        DrumSound::HatPedal,
        DrumSound::HatOpen,
        DrumSound::Shaker,
        DrumSound::Tambourine,
        DrumSound::TomLow,
        DrumSound::TomMid,
        DrumSound::TomHigh,
        DrumSound::Conga,
        DrumSound::Clave,
        DrumSound::Cowbell,
        DrumSound::Crash,
        DrumSound::Ride,
        DrumSound::Zap,
    ];

    pub fn name(self) -> &'static str {
        match self {
            DrumSound::Kick => "Kick",
            DrumSound::Kick808 => "808 kick",
            DrumSound::KickHard => t!("Harde kick", "Hard kick"),
            DrumSound::Snare => "Snare",
            DrumSound::SnareTight => t!("Strakke snare", "Tight snare"),
            DrumSound::Clap => "Clap",
            DrumSound::Rim => "Rimshot",
            DrumSound::Snap => "Snap",
            DrumSound::HatClosed => t!("Hi-hat dicht", "Closed hi-hat"),
            DrumSound::HatPedal => t!("Hi-hat pedaal", "Pedal hi-hat"),
            DrumSound::HatOpen => t!("Hi-hat open", "Open hi-hat"),
            DrumSound::Shaker => "Shaker",
            DrumSound::Tambourine => t!("Tamboerijn", "Tambourine"),
            DrumSound::TomLow => t!("Tom laag", "Low tom"),
            DrumSound::TomMid => t!("Tom midden", "Mid tom"),
            DrumSound::TomHigh => t!("Tom hoog", "High tom"),
            DrumSound::Conga => "Conga",
            DrumSound::Clave => "Clave",
            DrumSound::Cowbell => t!("Koebel", "Cowbell"),
            DrumSound::Crash => "Crash",
            DrumSound::Ride => "Ride",
            DrumSound::Zap => "Zap",
        }
    }

    /// Bij welke soort hoort deze klank (kleur, choke, welke klappen uit het liedje hij speelt).
    pub fn kind(self) -> DrumKind {
        use DrumSound::*;
        match self {
            Kick | Kick808 | KickHard => DrumKind::Kick,
            Snare | SnareTight | Clap | Rim | Snap => DrumKind::Snare,
            HatClosed | HatPedal | HatOpen | Shaker | Tambourine => DrumKind::HiHat,
            TomLow | TomMid | TomHigh | Conga | Clave | Cowbell | Crash | Ride | Zap => DrumKind::Perc,
        }
    }

    /// Stopt deze klank een open hi-hat (zoals op een echt drumstel)?
    pub fn chokes_hats(self) -> bool {
        matches!(self, DrumSound::HatClosed | DrumSound::HatPedal | DrumSound::HatOpen)
    }

    /// Stereo (interleaved) op samplefrequentie `rate`. `tune` in halve tonen, `decay` 0,25..3 (1 = normaal).
    pub fn render(self, rate: u32, tune: f32, decay: f32) -> Vec<f32> {
        let p = 2f32.powf(tune.clamp(-24.0, 24.0) / 12.0);
        let d = decay.clamp(0.1, 4.0);
        let sr = rate.max(8000) as f32;
        let mut v = Voice::new(sr, self as u32 * 7919 + 17);
        let mono = match self {
            DrumSound::Kick => v.kick(160.0 * p, 52.0 * p, 0.045, 0.32 * d, 1.4, 0.35),
            DrumSound::Kick808 => v.kick(130.0 * p, 46.0 * p, 0.07, 0.85 * d, 1.8, 0.1),
            DrumSound::KickHard => v.kick(230.0 * p, 56.0 * p, 0.03, 0.24 * d, 3.5, 0.6),
            DrumSound::Snare => v.snare(185.0 * p, 0.17 * d, 0.55, 1400.0 * p),
            DrumSound::SnareTight => v.snare(240.0 * p, 0.1 * d, 0.45, 2200.0 * p),
            DrumSound::Clap => v.clap(1250.0 * p, 0.2 * d),
            DrumSound::Rim => v.rim(1700.0 * p, 0.035 * d),
            DrumSound::Snap => v.snap(2300.0 * p, 0.06 * d),
            DrumSound::HatClosed => v.metal(p, 0.045 * d, 7000.0, 0.25),
            DrumSound::HatPedal => v.metal(p, 0.09 * d, 6000.0, 0.35),
            DrumSound::HatOpen => v.metal(p, 0.45 * d, 6500.0, 0.3),
            DrumSound::Shaker => v.shaker(5500.0 * p, 0.09 * d),
            DrumSound::Tambourine => v.tambourine(p, 0.22 * d),
            DrumSound::TomLow => v.tom(95.0 * p, 0.42 * d),
            DrumSound::TomMid => v.tom(135.0 * p, 0.36 * d),
            DrumSound::TomHigh => v.tom(190.0 * p, 0.3 * d),
            DrumSound::Conga => v.conga(320.0 * p, 0.2 * d),
            DrumSound::Clave => v.clave(2500.0 * p, 0.05 * d),
            DrumSound::Cowbell => v.cowbell(p, 0.3 * d),
            DrumSound::Crash => v.metal(p * 0.9, 1.6 * d, 4500.0, 0.65),
            DrumSound::Ride => v.ride(p, 1.2 * d),
            DrumSound::Zap => v.zap(2400.0 * p, 70.0 * p, 0.16 * d),
        };
        to_stereo(mono, self.width())
    }

    /// Hoe breed in stereo (bekkens breed, kick in het midden).
    fn width(self) -> f32 {
        match self.kind() {
            DrumKind::Kick => 0.0,
            DrumKind::Snare => 0.08,
            DrumKind::HiHat => 0.25,
            DrumKind::Perc => 0.2,
        }
    }
}

/// Mono naar stereo met een heel klein beetje verschil links/rechts, en normaliseren.
fn to_stereo(mono: Vec<f32>, width: f32) -> Vec<f32> {
    let peak = mono.iter().fold(0.0f32, |m, x| m.max(x.abs())).max(1e-6);
    let g = 0.9 / peak;
    let delay = (width * 24.0) as usize;
    let mut out = Vec::with_capacity(mono.len() * 2);
    for i in 0..mono.len() {
        let l = mono[i] * g;
        let r = if i >= delay { mono[i - delay] * g } else { 0.0 };
        out.push(l * (1.0 - width * 0.3) + r * width * 0.3);
        out.push(r * (1.0 - width * 0.3) + l * width * 0.3);
    }
    // Laatste paar milliseconden zacht uitfaden: geen tik als de klank stopt.
    let fade = (out.len() / 2).min(256);
    let n = out.len() / 2;
    for i in 0..fade {
        let g = i as f32 / fade as f32;
        out[(n - 1 - i) * 2] *= g;
        out[(n - 1 - i) * 2 + 1] *= g;
    }
    out
}

/// Rekenhulp: tijd, ruis en filters.
struct Voice {
    sr: f32,
    seed: u32,
}

impl Voice {
    fn new(sr: f32, seed: u32) -> Self {
        Self { sr, seed: seed.max(1) }
    }

    fn len(&self, secs: f32) -> usize {
        ((secs * self.sr) as usize).max(16)
    }

    fn noise(&mut self) -> f32 {
        // xorshift: altijd dezelfde klank bij dezelfde instellingen.
        let mut x = self.seed;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.seed = x;
        (x as f32 / u32::MAX as f32) * 2.0 - 1.0
    }

    fn noise_buf(&mut self, n: usize) -> Vec<f32> {
        (0..n).map(|_| self.noise()).collect()
    }

    /// Lengte voor een exponentieel uitstervende klank (tot ongeveer -45 dB, dan is hij niet meer te horen).
    fn tail(&self, decay: f32) -> usize {
        self.len(decay * 5.2 + 0.01)
    }

    fn kick(&mut self, f_hi: f32, f_lo: f32, sweep: f32, decay: f32, drive: f32, click: f32) -> Vec<f32> {
        let n = self.tail(decay);
        let mut phase = 0.0f32;
        let clicks = bandpass(&self.noise_buf(self.len(0.01)), self.sr, 3000.0, 0.8);
        (0..n)
            .map(|i| {
                let t = i as f32 / self.sr;
                let f = f_lo + (f_hi - f_lo) * (-t / sweep).exp();
                phase += TAU * f / self.sr;
                let body = phase.sin() * (-t / decay).exp();
                let c = clicks.get(i).copied().unwrap_or(0.0) * click * (-t / 0.003).exp();
                ((body + c) * drive).tanh()
            })
            .collect()
    }

    fn snare(&mut self, tone: f32, decay: f32, tone_mix: f32, cutoff: f32) -> Vec<f32> {
        let n = self.tail(decay.max(0.06));
        let noise = highpass(&self.noise_buf(n), self.sr, cutoff);
        (0..n)
            .map(|i| {
                let t = i as f32 / self.sr;
                let body = ((TAU * tone * t).sin() + 0.6 * (TAU * tone * 1.78 * t).sin()) * (-t / 0.06).exp();
                tone_mix * body + (1.0 - tone_mix) * 1.6 * noise[i] * (-t / decay).exp()
            })
            .collect()
    }

    fn clap(&mut self, center: f32, decay: f32) -> Vec<f32> {
        let n = self.tail(decay);
        let noise = bandpass(&self.noise_buf(n), self.sr, center, 1.4);
        (0..n)
            .map(|i| {
                let t = i as f32 / self.sr;
                // Drie snelle handklappen en dan de galm.
                let burst = [0.0f32, 0.011, 0.022].iter().map(|&b| if t >= b { (-(t - b) / 0.006).exp() } else { 0.0 }).fold(0.0, f32::max);
                let tail = if t >= 0.022 { 0.55 * (-(t - 0.022) / decay).exp() } else { 0.0 };
                noise[i] * burst.max(tail)
            })
            .collect()
    }

    fn rim(&mut self, f: f32, decay: f32) -> Vec<f32> {
        let n = self.tail(decay);
        (0..n)
            .map(|i| {
                let t = i as f32 / self.sr;
                let s = (TAU * f * t).sin() + 0.7 * (TAU * f * 0.29 * t).sin().signum() * 0.5;
                s * (-t / decay).exp()
            })
            .collect()
    }

    fn snap(&mut self, f: f32, decay: f32) -> Vec<f32> {
        let n = self.tail(decay);
        let noise = bandpass(&self.noise_buf(n), self.sr, f, 2.0);
        (0..n)
            .map(|i| {
                let t = i as f32 / self.sr;
                (noise[i] + 0.4 * (TAU * f * 0.5 * t).sin() * (-t / 0.01).exp()) * (-t / decay).exp()
            })
            .collect()
    }

    /// Metaalklank zoals een 808: zes blokgolven op "onharmonische" afstanden, hoog gefilterd.
    fn metal(&mut self, p: f32, decay: f32, cutoff: f32, noise_mix: f32) -> Vec<f32> {
        const F: [f32; 6] = [205.3, 304.4, 369.6, 522.7, 540.0, 800.0];
        let n = self.tail(decay);
        let mut raw = Vec::with_capacity(n);
        let noise = self.noise_buf(n);
        for (i, nz) in noise.iter().enumerate() {
            let t = i as f32 / self.sr;
            let sq: f32 = F.iter().map(|f| (TAU * f * 1.7 * p * t).sin().signum()).sum::<f32>() / 6.0;
            raw.push(sq * (1.0 - noise_mix) + nz * noise_mix);
        }
        let hp = highpass(&highpass(&raw, self.sr, cutoff * p.min(1.5)), self.sr, cutoff * p.min(1.5));
        hp.iter()
            .enumerate()
            .map(|(i, x)| {
                let t = i as f32 / self.sr;
                x * (-t / decay).exp() * (1.0 - (-t / 0.0015).exp())
            })
            .collect()
    }

    fn shaker(&mut self, cutoff: f32, decay: f32) -> Vec<f32> {
        let n = self.tail(decay);
        let noise = highpass(&self.noise_buf(n), self.sr, cutoff);
        noise
            .iter()
            .enumerate()
            .map(|(i, x)| {
                let t = i as f32 / self.sr;
                // Langzaam aanzwellen: korrels die nog vallen.
                x * (1.0 - (-t / 0.012).exp()) * (-t / decay).exp()
            })
            .collect()
    }

    fn tambourine(&mut self, p: f32, decay: f32) -> Vec<f32> {
        let jingles = self.metal(p * 1.6, decay, 8000.0, 0.5);
        let shake = self.shaker(6000.0 * p, decay * 0.6);
        let n = jingles.len().max(shake.len());
        (0..n).map(|i| jingles.get(i).copied().unwrap_or(0.0) + 0.6 * shake.get(i).copied().unwrap_or(0.0)).collect()
    }

    fn tom(&mut self, f: f32, decay: f32) -> Vec<f32> {
        let n = self.tail(decay);
        let mut phase = 0.0f32;
        let noise = lowpass(&self.noise_buf(self.len(0.03)), self.sr, 3000.0);
        (0..n)
            .map(|i| {
                let t = i as f32 / self.sr;
                let freq = f * (1.0 + 0.5 * (-t / 0.04).exp());
                phase += TAU * freq / self.sr;
                let hit = noise.get(i).copied().unwrap_or(0.0) * 0.4 * (-t / 0.008).exp();
                ((phase.sin() + hit) * (-t / decay).exp() * 1.3).tanh()
            })
            .collect()
    }

    fn conga(&mut self, f: f32, decay: f32) -> Vec<f32> {
        let n = self.tail(decay);
        let mut phase = 0.0f32;
        (0..n)
            .map(|i| {
                let t = i as f32 / self.sr;
                let freq = f * (1.0 + 0.12 * (-t / 0.01).exp());
                phase += TAU * freq / self.sr;
                (phase.sin() + 0.2 * (2.0 * phase).sin()) * (-t / decay).exp()
            })
            .collect()
    }

    fn clave(&mut self, f: f32, decay: f32) -> Vec<f32> {
        let n = self.tail(decay);
        (0..n)
            .map(|i| {
                let t = i as f32 / self.sr;
                (TAU * f * t).sin() * (-t / decay).exp()
            })
            .collect()
    }

    fn cowbell(&mut self, p: f32, decay: f32) -> Vec<f32> {
        let n = self.tail(decay);
        let raw: Vec<f32> = (0..n)
            .map(|i| {
                let t = i as f32 / self.sr;
                let s = (TAU * 540.0 * p * t).sin().signum() + (TAU * 800.0 * p * t).sin().signum();
                // Kort en hard, dan een zachtere galm.
                s * (0.7 * (-t / 0.012).exp() + 0.3 * (-t / decay).exp())
            })
            .collect();
        bandpass(&raw, self.sr, 2600.0 * p, 0.9)
    }

    fn ride(&mut self, p: f32, decay: f32) -> Vec<f32> {
        let shimmer = self.metal(p * 1.3, decay, 5200.0, 0.3);
        let bell = self.cowbell(p * 2.1, decay * 0.35);
        let n = shimmer.len().max(bell.len());
        (0..n).map(|i| shimmer.get(i).copied().unwrap_or(0.0) + 0.25 * bell.get(i).copied().unwrap_or(0.0)).collect()
    }

    fn zap(&mut self, f_hi: f32, f_lo: f32, decay: f32) -> Vec<f32> {
        let n = self.tail(decay * 0.6);
        let mut phase = 0.0f32;
        (0..n)
            .map(|i| {
                let t = i as f32 / self.sr;
                let f = f_lo + (f_hi - f_lo) * (-t / (decay * 0.25)).exp();
                phase += TAU * f / self.sr;
                phase.sin() * (-t / decay).exp()
            })
            .collect()
    }
}

/// Eenpolig hoogdoorlaatfilter.
fn highpass(x: &[f32], sr: f32, cutoff: f32) -> Vec<f32> {
    let rc = 1.0 / (TAU * cutoff.clamp(20.0, sr * 0.45));
    let a = rc / (rc + 1.0 / sr);
    let mut out = Vec::with_capacity(x.len());
    let (mut py, mut px) = (0.0f32, 0.0f32);
    for &v in x {
        let y = a * (py + v - px);
        out.push(y);
        py = y;
        px = v;
    }
    out
}

/// Eenpolig laagdoorlaatfilter.
fn lowpass(x: &[f32], sr: f32, cutoff: f32) -> Vec<f32> {
    let dt = 1.0 / sr;
    let rc = 1.0 / (TAU * cutoff.clamp(20.0, sr * 0.45));
    let a = dt / (rc + dt);
    let mut y = 0.0f32;
    x.iter()
        .map(|&v| {
            y += a * (v - y);
            y
        })
        .collect()
}

/// Banddoorlaatfilter (biquad, RBJ-kookboek).
fn bandpass(x: &[f32], sr: f32, center: f32, q: f32) -> Vec<f32> {
    let w0 = TAU * center.clamp(30.0, sr * 0.45) / sr;
    let alpha = w0.sin() / (2.0 * q.max(0.1));
    let a0 = 1.0 + alpha;
    let (b0, b2) = (alpha / a0, -alpha / a0);
    let (a1, a2) = (-2.0 * w0.cos() / a0, (1.0 - alpha) / a0);
    let (mut x1, mut x2, mut y1, mut y2) = (0.0f32, 0.0f32, 0.0f32, 0.0f32);
    x.iter()
        .map(|&v| {
            let y = b0 * v + b2 * x2 - a1 * y1 - a2 * y2;
            x2 = x1;
            x1 = v;
            y2 = y1;
            y1 = y;
            y
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_sound_renders_clean_audio() {
        for s in DrumSound::ALL {
            let buf = s.render(44100, 0.0, 1.0);
            assert!(buf.len() >= 2 * 400, "{} te kort", s.name());
            assert!(buf.len() < 2 * 44100 * 13, "{} te lang", s.name());
            assert!(buf.iter().all(|x| x.is_finite() && x.abs() <= 1.0), "{} klipt", s.name());
            let peak = buf.iter().fold(0.0f32, |m, x| m.max(x.abs()));
            assert!(peak > 0.5, "{} te zacht ({peak})", s.name());
            // Het einde is (bijna) stil: geen klik als de klank stopt.
            let tail = &buf[buf.len() - 40..];
            assert!(tail.iter().all(|x| x.abs() < 0.05), "{} stopt niet zacht", s.name());
        }
    }

    #[test]
    fn tune_and_decay_change_the_sound() {
        let base = DrumSound::TomMid.render(22050, 0.0, 1.0);
        let longer = DrumSound::TomMid.render(22050, 0.0, 2.0);
        assert!(longer.len() > base.len() * 3 / 2);
        let up = DrumSound::TomMid.render(22050, 12.0, 1.0);
        // Een octaaf hoger = ongeveer twee keer zoveel nuldoorgangen in het eerste stuk.
        let zc = |b: &[f32]| b.chunks(2).take(4000).collect::<Vec<_>>().windows(2).filter(|w| (w[0][0] >= 0.0) != (w[1][0] >= 0.0)).count();
        assert!(zc(&up) as f32 > zc(&base) as f32 * 1.6);
    }
}
