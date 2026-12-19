//! Arrangement-audioclips vooraf renderen zoals ze in het arrangement klinken: Warp (tijdrekken
//! met behoud van toonhoogte, of Re-Pitch), warpmarkers met wisselende verhouding, tempowissels,
//! cliploops en fades. Alles wordt bij het laden één keer berekend; afspelen blijft een gewone
//! buffer.
//!
//! Tijdrekken gebeurt met WSOLA (waveform similarity overlap-add): korte stukken bron onder een
//! Hann-venster, elk stuk iets verschoven zodat het zo goed mogelijk aansluit op het vorige. Dat
//! is niet Abletons eigen algoritme (Beats, Tones, Texture, Complex en Complex Pro zijn gesloten):
//! lengte, plaats in de tijd en toonhoogte kloppen, de klankkleur bij grote verhoudingen niet
//! precies.

use serde::{Deserialize, Serialize};

use super::resample::Reader;

/// Een stuk van de klank met een vaste afspeelsnelheid. Het loopt tot het begin van het volgende
/// stuk (het laatste tot het einde van de klank).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct WarpPiece {
    /// Begin in de klank (seconden).
    pub at: f64,
    /// Plaats in het bronbestand op `at` (seconden; buiten het bestand klinkt stilte).
    pub src: f64,
    /// Seconden bron per seconde klank (1 = zoals opgenomen).
    pub rate: f64,
}

/// Hoe een arrangement-audioclip vooraf gerenderd wordt.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ClipRender {
    /// Op volgorde van `at`; het eerste stuk begint op 0.
    pub pieces: Vec<WarpPiece>,
    /// Lengte van de klank in seconden.
    pub length: f64,
    /// Toonhoogte behouden bij een andere snelheid (tijdrekken, de Warp-modi behalve Re-Pitch).
    /// Uit: de toonhoogte gaat mee met de snelheid (Re-Pitch, of een clip zonder Warp).
    pub keep_pitch: bool,
    /// Lineaire fades aan het begin en einde (seconden van de klank).
    #[serde(default)]
    pub fade_in: f64,
    #[serde(default)]
    pub fade_out: f64,
}

pub const MAX_PIECES: usize = 100_000;
/// Langste klank die gerenderd wordt (seconden).
pub const MAX_SECONDS: f64 = 20.0 * 60.0;

impl ClipRender {
    /// Bronpositie (seconden) en snelheid op klanktijd `t` (seconden).
    pub fn source_at(&self, t: f64) -> (f64, f64) {
        let i = self.pieces.partition_point(|p| p.at <= t).saturating_sub(1);
        match self.pieces.get(i) {
            Some(p) => (p.src + (t - p.at) * p.rate, p.rate),
            None => (t, 1.0),
        }
    }

    /// Het deel van de bron (seconden, van–tot) dat de klank gebruikt.
    pub fn source_range(&self) -> (f64, f64) {
        let (mut lo, mut hi) = (f64::INFINITY, f64::NEG_INFINITY);
        for (i, p) in self.pieces.iter().enumerate() {
            let end = self.pieces.get(i + 1).map_or(self.length, |n| n.at);
            let last = p.src + (end - p.at) * p.rate;
            lo = lo.min(p.src).min(last);
            hi = hi.max(p.src).max(last);
        }
        (lo, hi)
    }

    /// Geldig en begrensd (projectbestanden zijn onbetrouwbaar).
    pub fn is_valid(&self) -> bool {
        let pieces_ok = !self.pieces.is_empty()
            && self.pieces.len() <= MAX_PIECES
            && self.pieces[0].at.abs() < 1e-9
            && self.pieces.windows(2).all(|w| w[1].at >= w[0].at)
            && self.pieces.iter().all(|p| p.at.is_finite() && p.at <= self.length && p.src.is_finite() && p.src.abs() < 1e7 && p.rate.is_finite() && p.rate > 0.0 && p.rate <= 64.0);
        let fades_ok = [self.fade_in, self.fade_out].iter().all(|f| f.is_finite() && *f >= 0.0);
        self.length.is_finite() && self.length > 0.0 && self.length <= MAX_SECONDS && pieces_ok && fades_ok
    }
}

/// Rendert de klank op de samplefrequentie van de bron (`rate`, stereo-interleaved). `scale` rekt
/// het resultaat voor een transpositie die daarna met de gewone resampling gebeurt
/// (`2^(halve tonen/12)`): de klank wordt `scale` keer zo lang en duurt na het verschuiven weer
/// `length` seconden.
pub fn render(input: &[f32], rate: u32, clip: &ClipRender, scale: f64) -> Vec<f32> {
    let sr = f64::from(rate.max(1));
    let scale = if scale.is_finite() && scale > 0.0 { scale } else { 1.0 };
    let n = (clip.length.clamp(0.0, MAX_SECONDS) * scale * sr).round() as usize;
    // Bronpositie (frames) en snelheid (bronframes per uitvoerframe) voor uitvoerframe `i`.
    let at = |i: f64| {
        let (src, speed) = clip.source_at(i / (scale * sr));
        (src * sr, speed / scale)
    };
    let mut out = if clip.keep_pitch { wsola(input, n, sr, &at) } else { varispeed(input, n, sr, scale, clip, &at) };
    fade(&mut out, clip.fade_in * scale * sr, clip.fade_out * scale * sr);
    out
}

/// Rekken en/of verschuiven in toonhoogte (halve tonen), los van elkaar. Geeft `clip.length`
/// seconden op de samplefrequentie van de bron.
pub fn stretch(input: &[f32], rate: u32, clip: &ClipRender, semitones: f32) -> Vec<f32> {
    if semitones.abs() < 0.005 {
        return render(input, rate, clip, 1.0);
    }
    let p = 2f64.powf(f64::from(semitones) / 12.0);
    let long = render(input, rate, clip, p);
    let n = (clip.length * f64::from(rate)).round() as usize;
    let reader = Reader::default();
    (0..n).flat_map(|i| reader.read(&long, i as f64 * p, p)).collect()
}

fn sample(buf: &[f32], i: isize) -> f32 {
    if i >= 0 && (i as usize) < buf.len() { buf[i as usize] } else { 0.0 }
}

/// Afspelen met wisselende snelheid (de toonhoogte gaat mee). Bij een sprong in de bron (een
/// cliplus) loopt het oude stuk 2 ms door en vloeit over in het nieuwe, tegen een tik.
fn varispeed(input: &[f32], n: usize, sr: f64, scale: f64, clip: &ClipRender, at: &dyn Fn(f64) -> (f64, f64)) -> Vec<f32> {
    let reader = Reader::default();
    let blend = ((sr * 0.002) as usize).max(1);
    // (uitvoerframe van de sprong, stuk ervoor)
    let jumps: Vec<(usize, WarpPiece)> =
        clip.pieces.windows(2).filter(|w| (w[0].src + (w[1].at - w[0].at) * w[0].rate - w[1].src).abs() > 1e-6).map(|w| ((w[1].at * scale * sr).round() as usize, w[0])).collect();
    let mut next_jump = 0usize;
    let mut out = Vec::with_capacity(n * 2);
    for i in 0..n {
        let (pos, speed) = at(i as f64);
        let mut v = reader.read(input, pos, speed);
        while next_jump < jumps.len() && jumps[next_jump].0 + blend <= i {
            next_jump += 1;
        }
        if let Some(&(j, prev)) = jumps.get(next_jump)
            && i >= j
        {
            let t = i as f64 / (scale * sr);
            let old = reader.read(input, (prev.src + (t - prev.at) * prev.rate) * sr, prev.rate / scale);
            let g = (i - j) as f32 / blend as f32;
            v = [old[0] * (1.0 - g) + v[0] * g, old[1] * (1.0 - g) + v[1] * g];
        }
        out.extend_from_slice(&v);
    }
    out
}

/// Tijdrekken met behoud van toonhoogte (WSOLA): vensters van ±46 ms met de helft overlap; elk
/// venster komt uit de bron rond de plek die de stukken voorschrijven, tot ±11 ms verschoven naar
/// de best passende aansluiting op het vorige venster.
fn wsola(input: &[f32], n: usize, sr: f64, at: &dyn Fn(f64) -> (f64, f64)) -> Vec<f32> {
    let frames = input.len() / 2;
    let w = (((sr * 0.046) as usize) / 2 * 2).max(64);
    let hop = w / 2;
    let tol = (w / 4) as isize;
    // Periodiek Hann-venster: op de halve vensterlengte opgeteld precies 1.
    let window: Vec<f32> = (0..w).map(|k| (0.5 - 0.5 * (std::f64::consts::TAU * k as f64 / w as f64).cos()) as f32).collect();
    let mono: Vec<f32> = input.as_chunks::<2>().0.iter().map(|f| 0.5 * (f[0] + f[1])).collect();
    let dec = ((sr / 11_025.0).round() as usize).max(1);
    let coarse: Vec<f32> = mono.chunks(dec).map(|c| c.iter().sum::<f32>() / c.len() as f32).collect();
    let mut out = vec![0.0f32; n * 2];
    let mut prev: Option<isize> = None;
    let mut j = 0isize;
    loop {
        // Het eerste venster begint een halve stap vóór de klank, zodat elk uitvoerframe onder
        // twee vensters valt.
        let o = j * hop as isize - hop as isize;
        if o >= n as isize {
            break;
        }
        let (center, _) = at(o as f64 + w as f64 / 2.0);
        let nominal = (center - w as f64 / 2.0).round() as isize;
        let chosen = match prev {
            Some(p) if (nominal - (p + hop as isize)).abs() > 1 => best_match(&mono, &coarse, dec, nominal, p + hop as isize, tol, hop),
            Some(p) => p + hop as isize,
            None => nominal,
        };
        for (k, g) in window.iter().enumerate() {
            let oi = o + k as isize;
            let si = chosen + k as isize;
            if oi < 0 || oi as usize >= n || si < 0 || si as usize >= frames {
                continue;
            }
            let (oi, si) = (oi as usize * 2, si as usize * 2);
            out[oi] += input[si] * g;
            out[oi + 1] += input[si + 1] * g;
        }
        prev = Some(chosen);
        j += 1;
    }
    out
}

/// Het begin (in bronframes) binnen `nominal ± tol` dat het best aansluit op `natural` (waar het
/// vorige venster vanzelf zou doorlopen): genormaliseerde kruiscorrelatie over `len` frames, eerst
/// grof op een gedecimeerde mono-reeks, dan fijn rond het beste punt.
fn best_match(mono: &[f32], coarse: &[f32], dec: usize, nominal: isize, natural: isize, tol: isize, len: usize) -> isize {
    let d = dec as isize;
    let score = |buf: &[f32], reference: &[f32], start: isize| {
        let (mut dot, mut energy) = (0.0f32, 0.0f32);
        for (k, r) in reference.iter().enumerate() {
            let x = sample(buf, start + k as isize);
            dot += x * r;
            energy += x * x;
        }
        dot / (energy + 1e-9).sqrt()
    };
    let len_c = (len / dec).max(1);
    let reference: Vec<f32> = (0..len_c as isize).map(|k| sample(coarse, natural.div_euclid(d) + k)).collect();
    let nom_c = nominal.div_euclid(d);
    let tol_c = (tol / d).max(1);
    let mut best = (score(coarse, &reference, nom_c), nom_c);
    for off in -tol_c..=tol_c {
        let s = score(coarse, &reference, nom_c + off);
        if s > best.0 {
            best = (s, nom_c + off);
        }
    }
    let reference: Vec<f32> = (0..len as isize).map(|k| sample(mono, natural + k)).collect();
    let around = best.1 * d;
    let (lo, hi) = ((around - d).max(nominal - tol), (around + d).min(nominal + tol));
    let mut fine = (f32::MIN, around.clamp(nominal - tol, nominal + tol));
    for s in lo..=hi {
        let v = score(mono, &reference, s);
        if v > fine.0 {
            fine = (v, s);
        }
    }
    fine.1
}

/// Lineaire fades (lengtes in frames).
fn fade(out: &mut [f32], fade_in: f64, fade_out: f64) {
    let n = out.len() / 2;
    let fi = fade_in.clamp(0.0, n as f64);
    let fo = fade_out.clamp(0.0, n as f64);
    for (i, f) in out.as_chunks_mut::<2>().0.iter_mut().enumerate() {
        let mut g = 1.0f64;
        if fi >= 1.0 && (i as f64) < fi {
            g *= i as f64 / fi;
        }
        let left = (n - i) as f64;
        if fo >= 1.0 && left <= fo {
            g *= (left - 1.0).max(0.0) / fo;
        }
        if g < 1.0 {
            f[0] *= g as f32;
            f[1] *= g as f32;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sine(rate: u32, freq: f64, secs: f64) -> Vec<f32> {
        let n = (f64::from(rate) * secs) as usize;
        (0..n)
            .flat_map(|i| {
                let v = ((std::f64::consts::TAU * freq * i as f64 / f64::from(rate)).sin() * 0.5) as f32;
                [v, v]
            })
            .collect()
    }

    /// Frequentie uit de nuldoorgangen (links) tussen twee frames.
    fn frequency(buf: &[f32], rate: u32, from: usize, to: usize) -> f64 {
        let left: Vec<f32> = buf.as_chunks::<2>().0.iter().map(|f| f[0]).collect();
        let crossings = left[from..to].windows(2).filter(|w| w[0] <= 0.0 && w[1] > 0.0).count();
        crossings as f64 * f64::from(rate) / (to - from) as f64
    }

    fn rms(buf: &[f32], from: usize, to: usize) -> f64 {
        let s: f64 = buf.as_chunks::<2>().0.iter().skip(from).take(to - from).map(|f| f64::from(f[0]) * f64::from(f[0])).sum();
        (s / (to - from) as f64).sqrt()
    }

    fn one(rate: f64, length: f64, keep_pitch: bool) -> ClipRender {
        ClipRender { pieces: vec![WarpPiece { at: 0.0, src: 0.0, rate }], length, keep_pitch, fade_in: 0.0, fade_out: 0.0 }
    }

    #[test]
    fn stretching_keeps_the_pitch_and_reaches_the_length() {
        let input = sine(44_100, 440.0, 2.0);
        // Half zo snel: 1 s bron vult 2 s klank.
        let out = render(&input, 44_100, &one(0.5, 2.0, true), 1.0);
        assert_eq!(out.len() / 2, 88_200);
        let f = frequency(&out, 44_100, 4_000, 84_000);
        assert!((f - 440.0).abs() < 4.0, "toonhoogte {f}");
        // Geen gaten of dubbele sterkte door de overlap: de sterkte blijft die van de sinus.
        let level = rms(&out, 4_000, 84_000);
        assert!((level - 0.5 / 2f64.sqrt()).abs() < 0.04, "sterkte {level}");
        // Sneller (1,5×) en met transpositie (scale): lengte schaalt mee, toon blijft.
        let out = render(&input, 44_100, &one(1.5, 1.0, true), 2.0);
        assert_eq!(out.len() / 2, 88_200);
        let f = frequency(&out, 44_100, 4_000, 84_000);
        assert!((f - 440.0).abs() < 4.0, "toonhoogte {f}");
    }

    #[test]
    fn at_the_original_speed_stretching_is_the_source_itself() {
        let input = sine(48_000, 330.0, 1.0);
        let out = render(&input, 48_000, &ClipRender { pieces: vec![WarpPiece { at: 0.0, src: 0.25, rate: 1.0 }], ..one(1.0, 0.5, true) }, 1.0);
        let err = out.iter().zip(&input[24_000..]).map(|(a, b)| (a - b).abs()).fold(0.0f32, f32::max);
        assert!(err < 1e-5, "afwijking {err}");
    }

    #[test]
    fn re_pitch_changes_the_pitch_with_the_speed() {
        let input = sine(48_000, 300.0, 2.0);
        let out = render(&input, 48_000, &one(1.5, 1.0, false), 1.0);
        assert_eq!(out.len() / 2, 48_000);
        let f = frequency(&out, 48_000, 2_000, 46_000);
        assert!((f - 450.0).abs() < 3.0, "toonhoogte {f}");
    }

    #[test]
    fn a_loop_jumps_back_and_beyond_the_file_is_silence() {
        // 0,1 s bron, herhaald: stuk 2 springt terug naar het begin.
        let input = sine(10_000, 100.0, 0.1);
        let clip = ClipRender {
            pieces: vec![WarpPiece { at: 0.0, src: 0.0, rate: 1.0 }, WarpPiece { at: 0.1, src: 0.0, rate: 1.0 }, WarpPiece { at: 0.2, src: 5.0, rate: 1.0 }],
            length: 0.3,
            keep_pitch: false,
            fade_in: 0.0,
            fade_out: 0.0,
        };
        assert!(clip.is_valid());
        let (lo, hi) = clip.source_range();
        assert!(lo.abs() < 1e-9 && (hi - 5.1).abs() < 1e-9, "{lo} {hi}");
        let out = render(&input, 10_000, &clip, 1.0);
        assert_eq!(out.len() / 2, 3_000);
        // Tweede ronde = eerste ronde (na de korte overvloeiing).
        for i in 1_100..1_900 {
            assert!((out[i * 2] - out[(i - 1_000) * 2]).abs() < 0.02, "frame {i}");
        }
        assert!(out[2_100 * 2..].iter().all(|v| v.abs() < 1e-6));
    }

    #[test]
    fn fades_ramp_the_start_and_the_end() {
        let input: Vec<f32> = vec![1.0; 2_000];
        let clip = ClipRender { fade_in: 0.01, fade_out: 0.02, ..one(1.0, 0.1, false) };
        let out = render(&input, 10_000, &clip, 1.0);
        assert_eq!(out.len(), 2_000);
        assert!(out[0].abs() < 1e-3);
        assert!((out[50 * 2] - 0.5).abs() < 0.02);
        assert!((out[500 * 2] - 1.0).abs() < 1e-3);
        assert!((out[900 * 2] - 0.5).abs() < 0.02);
        assert!(out[999 * 2].abs() < 1e-3);
    }

    #[test]
    fn invalid_renders_are_refused() {
        assert!(!ClipRender { pieces: Vec::new(), ..one(1.0, 1.0, true) }.is_valid());
        assert!(!one(0.0, 1.0, true).is_valid());
        assert!(!one(1.0, f64::NAN, true).is_valid());
        assert!(!ClipRender { pieces: vec![WarpPiece { at: 0.5, src: 0.0, rate: 1.0 }], ..one(1.0, 1.0, true) }.is_valid());
        assert!(!ClipRender { fade_in: -1.0, ..one(1.0, 1.0, true) }.is_valid());
    }
}
