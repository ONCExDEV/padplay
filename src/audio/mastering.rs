//! Nabootsing van Ableton-audio-effecten uit geïmporteerde projecten.
//!
//! - [`EqBand`] / [`apply_eq`]: EQ Eight, vooraf toegepast op de klank (een EQ is lineair en
//!   tijdsinvariant, dus vooraf rekenen klinkt hetzelfde als live).
//! - [`BusChain`]: wat er na het optellen van alle klanken gebeurt, zoals in Ableton: per stap een
//!   versterking en eventueel een Limiter (spoor, groep, master).
//!
//! Filters volgen de bekende "Audio EQ Cookbook"-formules (R. Bristow-Johnson); de limiter is een
//! eigen ontwerp met vooruitkijken (geen code van derden).

use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::f64::consts::PI;

/// Eén band van EQ Eight. `mode` zoals in de keuzelijst van EQ Eight:
/// 0 = 48 dB low cut, 1 = 12 dB low cut, 2 = low shelf, 3 = bell, 4 = notch, 5 = high shelf,
/// 6 = 12 dB high cut, 7 = 48 dB high cut.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct EqBand {
    pub mode: u8,
    pub freq: f32,
    /// dB (alleen voor shelf en bell).
    pub gain_db: f32,
    pub q: f32,
}

/// Eén EQ Eight: de actieve banden, de Scale-knop (1 = 100 %) en de uitgangsversterking (dB).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct EqDevice {
    pub bands: Vec<EqBand>,
    pub scale: f32,
    pub out_db: f32,
}

impl EqDevice {
    pub fn apply(&self, data: &mut [f32], rate: u32) {
        apply_eq(data, rate, &self.bands, self.scale, self.out_db);
    }

    /// Doet deze EQ iets?
    pub fn is_neutral(&self) -> bool {
        self.bands.iter().all(EqBand::is_neutral) && self.out_db.abs() < 0.01
    }
}

impl EqBand {
    /// Verandert deze band niets (bell of shelf op 0 dB)?
    pub fn is_neutral(&self) -> bool {
        matches!(self.mode, 2 | 3 | 5) && self.gain_db.abs() < 0.01
    }
}

/// Tweede-ordefilter (getransponeerde directe vorm II), per kanaal.
#[derive(Clone, Copy, Debug)]
struct Biquad {
    b: [f64; 3],
    a: [f64; 2],
    s: [[f64; 2]; 2],
}

impl Biquad {
    fn new(b0: f64, b1: f64, b2: f64, a0: f64, a1: f64, a2: f64) -> Self {
        Self { b: [b0 / a0, b1 / a0, b2 / a0], a: [a1 / a0, a2 / a0], s: [[0.0; 2]; 2] }
    }

    /// Filter volgens het cookbook. `kind`: 0 hoogdoorlaat, 1 laagdoorlaat, 2 low shelf, 3 bell,
    /// 4 notch, 5 high shelf.
    fn design(kind: u8, freq: f64, gain_db: f64, q: f64, rate: f64) -> Self {
        let w0 = 2.0 * PI * (freq / rate).clamp(1e-5, 0.49);
        let (sin, cos) = w0.sin_cos();
        let alpha = sin / (2.0 * q.max(0.05));
        let a = 10f64.powf(gain_db / 40.0);
        match kind {
            0 => Self::new((1.0 + cos) / 2.0, -(1.0 + cos), (1.0 + cos) / 2.0, 1.0 + alpha, -2.0 * cos, 1.0 - alpha),
            1 => Self::new((1.0 - cos) / 2.0, 1.0 - cos, (1.0 - cos) / 2.0, 1.0 + alpha, -2.0 * cos, 1.0 - alpha),
            2 => {
                let k = 2.0 * a.sqrt() * alpha;
                Self::new(
                    a * ((a + 1.0) - (a - 1.0) * cos + k),
                    2.0 * a * ((a - 1.0) - (a + 1.0) * cos),
                    a * ((a + 1.0) - (a - 1.0) * cos - k),
                    (a + 1.0) + (a - 1.0) * cos + k,
                    -2.0 * ((a - 1.0) + (a + 1.0) * cos),
                    (a + 1.0) + (a - 1.0) * cos - k,
                )
            }
            3 => Self::new(1.0 + alpha * a, -2.0 * cos, 1.0 - alpha * a, 1.0 + alpha / a, -2.0 * cos, 1.0 - alpha / a),
            4 => Self::new(1.0, -2.0 * cos, 1.0, 1.0 + alpha, -2.0 * cos, 1.0 - alpha),
            _ => {
                let k = 2.0 * a.sqrt() * alpha;
                Self::new(
                    a * ((a + 1.0) + (a - 1.0) * cos + k),
                    -2.0 * a * ((a - 1.0) + (a + 1.0) * cos),
                    a * ((a + 1.0) + (a - 1.0) * cos - k),
                    (a + 1.0) - (a - 1.0) * cos + k,
                    2.0 * ((a - 1.0) - (a + 1.0) * cos),
                    (a + 1.0) - (a - 1.0) * cos - k,
                )
            }
        }
    }

    #[inline]
    fn run(&mut self, ch: usize, x: f64) -> f64 {
        let s = &mut self.s[ch];
        let y = self.b[0] * x + s[0];
        s[0] = self.b[1] * x - self.a[0] * y + s[1];
        s[1] = self.b[2] * x - self.a[1] * y;
        y
    }
}

/// Q-waarden van een Butterworth-filter van de achtste orde (vier tweede-ordestappen).
const BUTTER8: [f64; 4] = [0.5098, 0.6013, 0.9000, 2.5629];

/// De filterstappen voor één band. Een 48 dB-filter wordt vier stappen; de Q van de band schaalt
/// de Butterworth-waarden (Q 0,71 = Butterworth). Dat laatste is een benadering.
fn stages(band: &EqBand, scale: f32, rate: u32) -> Vec<Biquad> {
    let rate = rate as f64;
    let (f, g, q) = (band.freq.clamp(10.0, 22_000.0) as f64, (band.gain_db * scale).clamp(-30.0, 30.0) as f64, band.q.clamp(0.1, 18.0) as f64);
    let steep = |kind: u8| BUTTER8.iter().map(|b| Biquad::design(kind, f, 0.0, b * q / std::f64::consts::FRAC_1_SQRT_2, rate)).collect();
    match band.mode {
        0 => steep(0),
        1 => vec![Biquad::design(0, f, 0.0, q, rate)],
        2 => vec![Biquad::design(2, f, g, q, rate)],
        3 => vec![Biquad::design(3, f, g, q, rate)],
        4 => vec![Biquad::design(4, f, 0.0, q, rate)],
        5 => vec![Biquad::design(5, f, g, q, rate)],
        6 => vec![Biquad::design(1, f, 0.0, q, rate)],
        _ => steep(1),
    }
}

/// EQ Eight op een stereobuffer (L, R afwisselend) toepassen. `scale` = de Scale-knop (1 = 100 %),
/// `out_db` = de uitgangsversterking.
pub fn apply_eq(data: &mut [f32], rate: u32, bands: &[EqBand], scale: f32, out_db: f32) {
    let mut filters: Vec<Biquad> = bands.iter().filter(|b| !b.is_neutral()).flat_map(|b| stages(b, scale, rate)).collect();
    let out = 10f32.powf(out_db / 20.0);
    for frame in data.as_chunks_mut::<2>().0 {
        for (ch, v) in frame.iter_mut().enumerate() {
            let mut x = *v as f64;
            for f in &mut filters {
                x = f.run(ch, x);
            }
            *v = x as f32 * out;
        }
    }
}

/// Instellingen van Ableton's Limiter (de Gain-knop zit in [`BusStage::gain`]).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct LimiterParams {
    pub ceiling_db: f32,
    pub release_ms: f32,
    pub lookahead_ms: f32,
    /// Ableton's automatische release; PadPlay gebruikt dan de ingestelde release (benadering).
    pub auto_release: bool,
}

/// Eén stap na het optellen: eerst `gain` (lineair), dan eventueel een limiter.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct BusStage {
    pub gain: f32,
    pub limiter: Option<LimiterParams>,
}

/// Begrenzer met vooruitkijken: komt nooit boven het plafond en zet de versterking al vóór een
/// piek omlaag (geen vervorming). Gekoppeld: links en rechts krijgen dezelfde versterking.
pub struct Limiter {
    ceil: f32,
    len: usize,
    delay: Vec<[f32; 2]>,
    pos: usize,
    min: VecDeque<(u64, f32)>,
    idx: u64,
    env: f32,
    rel: f32,
    boxed: Vec<f32>,
    box_sum: f64,
}

impl Limiter {
    pub fn new(p: LimiterParams, rate: u32) -> Self {
        let len = ((p.lookahead_ms.clamp(0.1, 50.0) / 1000.0 * rate as f32) as usize).max(1);
        let rel_s = p.release_ms.clamp(1.0, 5000.0) / 1000.0;
        Self {
            ceil: 10f32.powf(p.ceiling_db.clamp(-60.0, 0.0) / 20.0),
            len,
            delay: vec![[0.0; 2]; len],
            pos: 0,
            min: VecDeque::with_capacity(len + 2),
            idx: 0,
            env: 1.0,
            rel: 1.0 - (-1.0 / (rel_s * rate as f32)).exp(),
            boxed: vec![1.0; len],
            box_sum: len as f64,
        }
    }

    /// Vertraging in frames (het vooruitkijken).
    pub fn latency(&self) -> usize {
        self.len
    }

    #[inline]
    pub fn process(&mut self, l: f32, r: f32) -> (f32, f32) {
        let peak = l.abs().max(r.abs());
        let need = if peak > self.ceil { self.ceil / peak } else { 1.0 };
        // Kleinste benodigde versterking over de laatste `len + 1` frames.
        while self.min.back().is_some_and(|&(_, v)| v >= need) {
            self.min.pop_back();
        }
        self.min.push_back((self.idx, need));
        while self.min.front().is_some_and(|&(i, _)| i + (self.len as u64) < self.idx) {
            self.min.pop_front();
        }
        let m = self.min.front().map(|&(_, v)| v).unwrap_or(1.0);
        // Meteen omlaag, langzaam terug (release); nooit boven wat nodig is.
        self.env = if m < self.env { m } else { self.env + (m - self.env) * self.rel };
        // Glad maken over het vooruitkijkvenster: de versterking is al laag als de piek eruit komt.
        let slot = (self.idx % self.len as u64) as usize;
        self.box_sum += self.env as f64 - self.boxed[slot] as f64;
        self.boxed[slot] = self.env;
        let g = (self.box_sum / self.len as f64) as f32;
        let out = self.delay[self.pos];
        self.delay[self.pos] = [l, r];
        self.pos = (self.pos + 1) % self.len;
        self.idx += 1;
        let c = self.ceil;
        ((out[0] * g).clamp(-c, c), (out[1] * g).clamp(-c, c))
    }
}

/// De hele keten na het optellen.
pub struct BusChain {
    stages: Vec<(f32, Option<Limiter>)>,
}

impl BusChain {
    pub fn new(stages: &[BusStage], rate: u32) -> Self {
        Self { stages: stages.iter().map(|s| (s.gain, s.limiter.map(|p| Limiter::new(p, rate)))).collect() }
    }

    #[inline]
    pub fn process(&mut self, l: f32, r: f32) -> (f32, f32) {
        let (mut l, mut r) = (l, r);
        for (g, lim) in &mut self.stages {
            l *= *g;
            r *= *g;
            if let Some(lim) = lim {
                (l, r) = lim.process(l, r);
            }
        }
        (l, r)
    }

    /// Totale vertraging in frames.
    #[allow(dead_code)]
    pub fn latency(&self) -> usize {
        self.stages.iter().filter_map(|(_, l)| l.as_ref().map(Limiter::latency)).sum()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: u32 = 48_000;
    const BW: f32 = std::f32::consts::FRAC_1_SQRT_2;

    fn sine(f: f32, n: usize, amp: f32) -> Vec<f32> {
        (0..n)
            .flat_map(|i| {
                let v = amp * (std::f32::consts::TAU * f * i as f32 / RATE as f32).sin();
                [v, v]
            })
            .collect()
    }

    fn rms_db(v: &[f32]) -> f32 {
        let tail = &v[v.len() / 2..];
        let p = tail.iter().map(|x| (x * x) as f64).sum::<f64>() / tail.len() as f64;
        10.0 * p.log10() as f32
    }

    fn eq_db(f: f32, bands: &[EqBand]) -> f32 {
        let mut s = sine(f, 24_000, 0.5);
        let before = rms_db(&s);
        apply_eq(&mut s, RATE, bands, 1.0, 0.0);
        rms_db(&s) - before
    }

    /// De EQ Eight uit Bilewater (pagina 2–7, keten "Sample").
    fn bilewater() -> Vec<EqBand> {
        vec![
            EqBand { mode: 0, freq: 2665.65, gain_db: 0.0, q: 0.3949 },
            EqBand { mode: 3, freq: 200.0, gain_db: 0.0, q: BW },
            EqBand { mode: 3, freq: 1000.0, gain_db: 0.0, q: BW },
            EqBand { mode: 5, freq: 10886.36, gain_db: -6.57, q: BW },
        ]
    }

    #[test]
    fn eq_bands_shape_the_spectrum() {
        // Bell op 0 dB verandert niets.
        assert!(eq_db(1000.0, &[EqBand { mode: 3, freq: 1000.0, gain_db: 0.0, q: 1.0 }]).abs() < 0.01);
        // Bell +6 dB op de middenfrequentie.
        assert!((eq_db(1000.0, &[EqBand { mode: 3, freq: 1000.0, gain_db: 6.0, q: 1.0 }]) - 6.0).abs() < 0.2);
        // High shelf −6,57 dB: ver erboven bijna de volle verzwakking, ver eronder niets.
        let shelf = [EqBand { mode: 5, freq: 10886.36, gain_db: -6.57, q: BW }];
        assert!((eq_db(20_000.0, &shelf) + 6.57).abs() < 0.8, "{}", eq_db(20_000.0, &shelf));
        assert!(eq_db(500.0, &shelf).abs() < 0.1);
        // 48 dB low cut: twee octaven eronder minstens 80 dB weg, ruim erboven bijna niets.
        let cut = [EqBand { mode: 0, freq: 1000.0, gain_db: 0.0, q: BW }];
        assert!(eq_db(250.0, &cut) < -80.0, "{}", eq_db(250.0, &cut));
        assert!(eq_db(8000.0, &cut).abs() < 0.3);
        // Bilewater: lage tonen weg; boven de knik veel minder verzwakt. Hoe de lage Q (0,39) de
        // knik in Ableton precies rondt, is niet gemeten; hier alleen de grove vorm.
        let b = bilewater();
        assert!(eq_db(300.0, &b) < -60.0);
        let mid = eq_db(6000.0, &b);
        assert!((-12.0..0.5).contains(&mid), "{mid}");
        assert!(eq_db(6000.0, &b) > eq_db(2000.0, &b) + 10.0);
    }

    fn params() -> LimiterParams {
        LimiterParams { ceiling_db: -0.3, release_ms: 300.0, lookahead_ms: 3.0, auto_release: true }
    }

    #[test]
    fn limiter_never_exceeds_the_ceiling() {
        let mut lim = Limiter::new(params(), RATE);
        let ceil = 10f32.powf(-0.3 / 20.0);
        let mut seed = 1u32;
        let mut max = 0.0f32;
        for i in 0..96_000 {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let noise = (seed >> 8) as f32 / (1u32 << 24) as f32 * 2.0 - 1.0;
            let x = noise * if (i / 4000) % 2 == 0 { 3.0 } else { 0.2 };
            let (l, r) = lim.process(x, -x);
            max = max.max(l.abs()).max(r.abs());
        }
        assert!(max <= ceil + 1e-6, "{max}");
    }

    #[test]
    fn limiter_leaves_quiet_audio_alone_and_recovers() {
        let mut lim = Limiter::new(params(), RATE);
        let delay = lim.latency();
        assert_eq!(delay, 144);
        let input: Vec<f32> = (0..1000).map(|i| 0.5 * (i as f32 * 0.05).sin()).collect();
        let out: Vec<f32> = input.iter().map(|&x| lim.process(x, x).0).collect();
        for i in delay..1000 {
            assert!((out[i] - input[i - delay]).abs() < 1e-6);
        }
        // Na een harde piek komt de versterking binnen een paar keer de releasetijd terug.
        lim.process(4.0, 4.0);
        for _ in 0..(RATE as usize * 2) {
            lim.process(0.1, 0.1);
        }
        let (l, _) = lim.process(0.1, 0.1);
        assert!((l - 0.1).abs() < 0.002, "{l}");
    }

    #[test]
    fn chain_applies_gain_before_the_limiter() {
        let p = params();
        let mut c = BusChain::new(&[BusStage { gain: 10f32.powf(3.0 / 20.0), limiter: Some(p) }, BusStage { gain: 0.5, limiter: None }], RATE);
        assert_eq!(c.latency(), 144);
        let mut last = (0.0, 0.0);
        for _ in 0..500 {
            last = c.process(0.2, 0.2);
        }
        assert!((last.0 - 0.2 * 1.4125 * 0.5).abs() < 1e-3, "{last:?}");
    }
}
