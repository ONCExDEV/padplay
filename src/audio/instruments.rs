//! Instrumenten voor de Looper: ingebouwde synthesizers en drums (geen download nodig) en de
//! optionele SoundFont met 128 instrumenten, via de bibliotheek `rustysynth`.
//!
//! Een loop met noten wordt in één keer berekend tot een stereobuffer ([`render_notes`]). Live
//! spelen gaat met de SoundFont rechtstreeks door de synthesizer, en bij de rest met vooraf
//! berekende noten ([`NoteCache`]).

use super::SongBuffer;
use super::drums::DrumSound;
use rustysynth::{SoundFont, Synthesizer, SynthesizerSettings};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::f32::consts::{PI, TAU};
use std::path::Path;
use std::sync::{Arc, Mutex};

// ---------------------------------------------------------------------------------------------
// Ingebouwde synthesizers
// ---------------------------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Synth {
    Piano,
    EPiano,
    Organ,
    Bell,
    Pluck,
    Bass,
    Bass808,
    Lead,
    Pad,
    Strings,
    Brass,
}

impl Synth {
    pub const ALL: [Synth; 11] = [Synth::Piano, Synth::EPiano, Synth::Organ, Synth::Bell, Synth::Pluck, Synth::Bass, Synth::Bass808, Synth::Lead, Synth::Pad, Synth::Strings, Synth::Brass];

    pub fn name(self) -> &'static str {
        match self {
            Synth::Piano => "Piano",
            Synth::EPiano => t!("Elektrische piano", "Electric piano"),
            Synth::Organ => t!("Orgel", "Organ"),
            Synth::Bell => t!("Klokjes", "Bells"),
            Synth::Pluck => t!("Tokkel", "Pluck"),
            Synth::Bass => t!("Synth-bas", "Synth bass"),
            Synth::Bass808 => "808-bas",
            Synth::Lead => t!("Synth-lead", "Synth lead"),
            Synth::Pad => t!("Synth-pad", "Synth pad"),
            Synth::Strings => t!("Strijkers", "Strings"),
            Synth::Brass => t!("Trompet", "Trumpet"),
        }
    }

    /// Uitklinktijd na het loslaten (s).
    fn release(self) -> f32 {
        match self {
            Synth::Piano => 0.25,
            Synth::EPiano => 0.3,
            Synth::Organ => 0.06,
            Synth::Bell => 1.2,
            Synth::Pluck => 0.2,
            Synth::Bass => 0.08,
            Synth::Bass808 => 0.12,
            Synth::Lead => 0.15,
            Synth::Pad => 0.9,
            Synth::Strings => 0.35,
            Synth::Brass => 0.12,
        }
    }

    /// Hoe lang een noot vanzelf doorklinkt als je hem niet loslaat (None = zolang je hem vasthoudt).
    fn natural(self, f: f32) -> Option<f32> {
        match self {
            Synth::Piano => Some(piano_t60(f)),
            Synth::EPiano => Some(epiano_t60(f)),
            Synth::Bell => Some(4.0),
            Synth::Pluck => Some(pluck_t60(f)),
            Synth::Bass808 => Some(1.8),
            _ => None,
        }
    }

    /// Stereo (interleaved) op `rate`. `gate` = hoe lang de toets ingedrukt is (s).
    pub fn render(self, rate: u32, note: u8, gate: f32) -> Vec<f32> {
        let sr = rate.max(8000) as f32;
        let f = midi_freq(note);
        let gate = gate.clamp(0.02, 12.0);
        let rel = self.release();
        let len = match self.natural(f) {
            Some(n) => gate.min(n) + rel,
            None => gate + rel,
        };
        let n = (len * sr) as usize + 1;
        let mut l = vec![0.0f32; n];
        let mut r = vec![0.0f32; n];
        let mut noise = Noise(0x9E37_79B9 ^ note as u32);
        let env_gate = |t: f32| if t < gate { 1.0 } else { (-(t - gate) * 6.9 / rel).exp() };
        match self {
            Synth::Piano => {
                let t60 = piano_t60(f);
                let b = 0.00035;
                for k in 1..=16 {
                    let kf = k as f32;
                    let fk = f * kf * (1.0 + b * kf * kf).sqrt();
                    if fk > sr * 0.45 {
                        break;
                    }
                    let amp = 1.0 / kf.powf(1.25);
                    let dec = t60 / (1.0 + 0.28 * (kf - 1.0));
                    let (wl, wr) = (TAU * fk * 0.9996 / sr, TAU * fk * 1.0004 / sr);
                    let (mut pl, mut pr) = (0.0f32, 0.3 * kf);
                    let damp = (-6.9 / (dec * sr)).exp();
                    let mut e = amp;
                    for i in 0..n {
                        l[i] += e * pl.sin();
                        r[i] += e * pr.sin();
                        pl += wl;
                        pr += wr;
                        e *= damp;
                    }
                }
                // Hamertje: kort, gefilterd geruis.
                let mut lp = OnePole::default();
                for i in 0..(0.03 * sr) as usize {
                    let t = i as f32 / sr;
                    let h = lp.lp(noise.next(), 2500.0, sr) * (-t * 150.0).exp() * 0.35;
                    l[i] += h;
                    r[i] += h;
                }
                apply(&mut l, &mut r, sr, |t| attack(t, 0.002) * env_gate(t));
            }
            Synth::EPiano => {
                let t60 = epiano_t60(f);
                for i in 0..n {
                    let t = i as f32 / sr;
                    let index = 1.5 * (-t * 5.0).exp() + 0.25;
                    let m = (TAU * f * t).sin();
                    let c = (TAU * f * t + index * m).sin();
                    let tine = 0.12 * (TAU * f * 14.0 * t).sin() * (-t * 28.0).exp();
                    let v = (c + tine) * (-t * 6.9 / t60).exp();
                    let trem = (TAU * 4.5 * t).sin();
                    l[i] = v * (0.82 + 0.18 * trem);
                    r[i] = v * (0.82 - 0.18 * trem);
                }
                apply(&mut l, &mut r, sr, |t| attack(t, 0.002) * env_gate(t));
            }
            Synth::Organ => {
                let bars: [(f32, f32); 7] = [(0.5, 0.5), (1.0, 1.0), (1.5, 0.35), (2.0, 0.7), (3.0, 0.45), (4.0, 0.35), (6.0, 0.2)];
                for (ratio, amp) in bars {
                    let fk = f * ratio;
                    if fk > sr * 0.45 {
                        continue;
                    }
                    let w = TAU * fk / sr;
                    let mut p = 0.0f32;
                    for i in 0..n {
                        let s = amp * p.sin();
                        l[i] += s;
                        r[i] += s;
                        p += w;
                    }
                }
                // Draaiende luidspreker: zacht heen en weer.
                for i in 0..n {
                    let t = i as f32 / sr;
                    let rot = (TAU * 6.2 * t).sin() * 0.18;
                    l[i] *= 1.0 + rot;
                    r[i] *= 1.0 - rot;
                }
                apply(&mut l, &mut r, sr, |t| attack(t, 0.006) * env_gate(t));
            }
            Synth::Bell => {
                for i in 0..n {
                    let t = i as f32 / sr;
                    let index = 3.5 * (-t * 2.5).exp() + 0.2;
                    let m = (TAU * f * 3.5 * t).sin();
                    let a = (TAU * f * t + index * m).sin();
                    let b2 = 0.3 * (TAU * f * 2.0 * t + 0.5 * index * m).sin() * (-t * 3.0).exp();
                    let v = (a + b2) * (-t * 6.9 / 4.0).exp();
                    l[i] = v;
                    r[i] = v * 0.92 + 0.08 * a;
                }
                apply(&mut l, &mut r, sr, |t| attack(t, 0.001) * env_gate(t));
            }
            Synth::Pluck => {
                // Karplus-Strong: een vertraging ter lengte van één trilling, steeds iets gedempt.
                let period = sr / f;
                let size = period.ceil() as usize + 2;
                let mut line = vec![0.0f32; size];
                let mut lp = OnePole::default();
                for (i, v) in line.iter_mut().enumerate() {
                    if (i as f32) < period {
                        *v = lp.lp(noise.next(), 3500.0, sr);
                    }
                }
                let d = 0.001f32.powf(1.0 / (pluck_t60(f) * f));
                let mut w = 0usize;
                let mut prev = 0.0f32;
                for i in 0..n {
                    let rp = (w as f32 + size as f32 - period).rem_euclid(size as f32);
                    let i0 = rp.floor() as usize % size;
                    let fr = rp - rp.floor();
                    let y = line[i0] * (1.0 - fr) + line[(i0 + 1) % size] * fr;
                    let out = d * 0.5 * (y + prev);
                    prev = y;
                    line[w] = out;
                    w = (w + 1) % size;
                    l[i] = y;
                    r[i] = y;
                }
                apply(&mut l, &mut r, sr, |t| attack(t, 0.001) * env_gate(t));
            }
            Synth::Bass => {
                let (mut p1, mut p2) = (0.0f32, 0.0f32);
                let mut svf = Svf::default();
                for i in 0..n {
                    let t = i as f32 / sr;
                    let dt = f / sr;
                    let s = saw(p1, dt) + 0.55 * square(p2, dt * 0.5);
                    p1 = (p1 + dt).fract();
                    p2 = (p2 + dt * 0.5).fract();
                    let cut = 160.0 + f * 2.0 + 2200.0 * (-t * 9.0).exp();
                    let v = svf.lp(s, cut, 1.1, sr) * adsr(t, 0.003, 0.3, 0.75);
                    l[i] = v;
                    r[i] = v;
                }
                apply(&mut l, &mut r, sr, env_gate);
            }
            Synth::Bass808 => {
                let mut p = 0.0f32;
                for i in 0..n {
                    let t = i as f32 / sr;
                    let fi = f * (1.0 + 0.6 * (-t * 40.0).exp());
                    let v = (1.8 * p.sin()).tanh() / 1.8f32.tanh() * (-t * 6.9 / 1.8).exp();
                    p += TAU * fi / sr;
                    l[i] = v;
                    r[i] = v;
                }
                apply(&mut l, &mut r, sr, |t| attack(t, 0.002) * env_gate(t));
            }
            Synth::Lead => {
                let (mut a, mut b, mut c) = (0.0f32, 0.3f32, 0.6f32);
                let (mut fl, mut fr) = (Svf::default(), Svf::default());
                for i in 0..n {
                    let t = i as f32 / sr;
                    let vib = 1.0 + 0.004 * ((t - 0.25) / 0.3).clamp(0.0, 1.0) * (TAU * 5.5 * t).sin();
                    let dt = f * vib / sr;
                    let (da, db) = (dt * 0.994, dt * 1.006);
                    let sq = 0.3 * square(c, dt * 0.5);
                    let sl = saw(a, da) + sq;
                    let sr2 = saw(b, db) + sq;
                    a = (a + da).fract();
                    b = (b + db).fract();
                    c = (c + dt * 0.5).fract();
                    let cut = 1200.0 + f * 3.0 + 3500.0 * (-t * 4.0).exp();
                    let e = adsr(t, 0.008, 0.25, 0.85);
                    l[i] = fl.lp(sl, cut, 1.6, sr) * e;
                    r[i] = fr.lp(sr2, cut, 1.6, sr) * e;
                }
                apply(&mut l, &mut r, sr, env_gate);
            }
            Synth::Pad | Synth::Strings => {
                let pad = self == Synth::Pad;
                let det: &[(f32, f32)] = if pad { &[(-0.009, -1.0), (-0.003, -0.3), (0.003, 0.3), (0.009, 1.0)] } else { &[(-0.005, -0.8), (0.0, 0.0), (0.005, 0.8)] };
                let mut ph: Vec<f32> = (0..det.len()).map(|k| k as f32 * 0.37).collect();
                let (mut fl, mut fr) = (Svf::default(), Svf::default());
                let att = if pad { 0.35 } else { 0.12 };
                for i in 0..n {
                    let t = i as f32 / sr;
                    let vib = if pad { 1.0 } else { 1.0 + 0.003 * (TAU * 5.0 * t).sin() * (t / 0.4).min(1.0) };
                    let (mut sl, mut srr) = (0.0f32, 0.0f32);
                    for (k, (d, pan)) in det.iter().enumerate() {
                        let dt = f * vib * (1.0 + d) / sr;
                        let s = saw(ph[k], dt);
                        ph[k] = (ph[k] + dt).fract();
                        sl += s * (1.0 - pan) * 0.5;
                        srr += s * (1.0 + pan) * 0.5;
                    }
                    let cut = if pad { 900.0 + 700.0 * (0.5 + 0.5 * (TAU * 0.3 * t).sin()) + f * 1.5 } else { 2200.0 + f * 2.0 };
                    let q = if pad { 0.9 } else { 0.8 };
                    let e = attack(t, att);
                    l[i] = fl.lp(sl, cut, q, sr) * e;
                    r[i] = fr.lp(srr, cut, q, sr) * e;
                }
                apply(&mut l, &mut r, sr, env_gate);
            }
            Synth::Brass => {
                let (mut a, mut b) = (0.0f32, 0.5f32);
                let (mut fl, mut fr) = (Svf::default(), Svf::default());
                for i in 0..n {
                    let t = i as f32 / sr;
                    // Begint net iets te laag en schuift naar de toon, zoals een blazer.
                    let scoop = 1.0 - 0.017 * (-t * 35.0).exp();
                    let vib = 1.0 + 0.0035 * ((t - 0.35) / 0.3).clamp(0.0, 1.0) * (TAU * 5.0 * t).sin();
                    let dt = f * scoop * vib / sr;
                    let s1 = saw(a, dt);
                    let s2 = saw(b, dt * 1.003);
                    a = (a + dt).fract();
                    b = (b + dt * 1.003).fract();
                    let e = adsr(t, 0.05, 0.3, 0.8);
                    let cut = f * (1.2 + 7.0 * e);
                    l[i] = fl.lp(s1 * 0.7 + s2 * 0.3, cut, 1.2, sr) * e;
                    r[i] = fr.lp(s1 * 0.3 + s2 * 0.7, cut, 1.2, sr) * e;
                }
                apply(&mut l, &mut r, sr, env_gate);
            }
        }
        let target = match self {
            Synth::Bass808 => 0.7,
            Synth::Bass => 0.62,
            _ => 0.55,
        };
        finish(l, r, sr, target)
    }
}

fn midi_freq(note: u8) -> f32 {
    440.0 * 2f32.powf((note as f32 - 69.0) / 12.0)
}

fn piano_t60(f: f32) -> f32 {
    (3.6 * (110.0 / f).powf(0.35)).clamp(0.8, 6.0)
}

fn epiano_t60(f: f32) -> f32 {
    (2.8 * (220.0 / f).powf(0.3)).clamp(0.6, 4.0)
}

fn pluck_t60(f: f32) -> f32 {
    (2.5 * (110.0 / f).powf(0.4)).clamp(0.4, 3.0)
}

fn attack(t: f32, a: f32) -> f32 {
    if t >= a { 1.0 } else { t / a.max(1e-4) }
}

/// Aanslag, daarna zakken naar `s` (zonder loslaten; dat doet `env_gate`).
fn adsr(t: f32, a: f32, d: f32, s: f32) -> f32 {
    if t < a { t / a.max(1e-4) } else { s + (1.0 - s) * (-(t - a) * 5.0 / d.max(1e-4)).exp() }
}

fn apply(l: &mut [f32], r: &mut [f32], sr: f32, env: impl Fn(f32) -> f32) {
    for i in 0..l.len() {
        let e = env(i as f32 / sr);
        l[i] *= e;
        r[i] *= e;
    }
}

/// Op de gewenste sterkte brengen, het einde kort uitfaden en interleaven.
fn finish(l: Vec<f32>, r: Vec<f32>, sr: f32, target: f32) -> Vec<f32> {
    let peak = l.iter().chain(r.iter()).fold(0.0f32, |m, v| m.max(v.abs()));
    let g = if peak > 1e-6 { target / peak } else { 0.0 };
    let n = l.len();
    let fade = ((0.005 * sr) as usize).min(n);
    let mut out = Vec::with_capacity(n * 2);
    for i in 0..n {
        let k = if i + fade >= n { (n - i) as f32 / fade.max(1) as f32 } else { 1.0 };
        out.push(l[i] * g * k);
        out.push(r[i] * g * k);
    }
    out
}

/// Zaagtand zonder hinderlijke bijtonen (polyBLEP).
fn saw(phase: f32, dt: f32) -> f32 {
    2.0 * phase - 1.0 - blep(phase, dt)
}

fn square(phase: f32, dt: f32) -> f32 {
    let s = if phase < 0.5 { 1.0 } else { -1.0 };
    s + blep(phase, dt) - blep((phase + 0.5).fract(), dt)
}

fn blep(t: f32, dt: f32) -> f32 {
    if t < dt {
        let x = t / dt;
        x + x - x * x - 1.0
    } else if t > 1.0 - dt {
        let x = (t - 1.0) / dt;
        x * x + x + x + 1.0
    } else {
        0.0
    }
}

/// Toestandsvariabel filter (laagdoorlaat).
#[derive(Default)]
struct Svf {
    ic1: f32,
    ic2: f32,
}

impl Svf {
    fn lp(&mut self, x: f32, cutoff: f32, q: f32, sr: f32) -> f32 {
        let g = (PI * cutoff.clamp(20.0, sr * 0.45) / sr).tan();
        let k = 1.0 / q.max(0.5);
        let a1 = 1.0 / (1.0 + g * (g + k));
        let a2 = g * a1;
        let a3 = g * a2;
        let v3 = x - self.ic2;
        let v1 = a1 * self.ic1 + a2 * v3;
        let v2 = self.ic2 + a2 * self.ic1 + a3 * v3;
        self.ic1 = 2.0 * v1 - self.ic1;
        self.ic2 = 2.0 * v2 - self.ic2;
        v2
    }
}

#[derive(Default)]
struct OnePole(f32);

impl OnePole {
    fn lp(&mut self, x: f32, cutoff: f32, sr: f32) -> f32 {
        let a = (-TAU * cutoff / sr).exp();
        self.0 = x * (1.0 - a) + self.0 * a;
        self.0
    }
}

struct Noise(u32);

impl Noise {
    fn next(&mut self) -> f32 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.0 = x;
        (x as f32 / u32::MAX as f32) * 2.0 - 1.0
    }
}

// ---------------------------------------------------------------------------------------------
// SoundFonts
// ---------------------------------------------------------------------------------------------

/// Een instrument uit een SoundFont.
#[derive(Clone, Debug, PartialEq)]
pub struct FontPreset {
    pub name: String,
    pub bank: u16,
    pub patch: u8,
}

impl FontPreset {
    /// Bank 128 = drumstellen (General MIDI, kanaal 10).
    pub fn is_kit(&self) -> bool {
        self.bank >= 128
    }
}

/// Een geladen SoundFont (.sf2).
pub struct SoundBank {
    pub presets: Vec<FontPreset>,
    font: Arc<SoundFont>,
}

impl SoundBank {
    pub fn load(path: &Path) -> anyhow::Result<Self> {
        let mut f = std::io::BufReader::new(std::fs::File::open(path)?);
        let font = SoundFont::new(&mut f).map_err(|e| anyhow::anyhow!(tf!("geen geldige SoundFont ({e:?})", "not a valid SoundFont ({e:?})")))?;
        let mut presets: Vec<FontPreset> = font
            .get_presets()
            .iter()
            .filter(|p| (0..=128).contains(&p.get_bank_number()) && (0..128).contains(&p.get_patch_number()))
            .map(|p| FontPreset { name: p.get_name().trim().to_string(), bank: p.get_bank_number() as u16, patch: p.get_patch_number() as u8 })
            .collect();
        presets.sort_by_key(|p| (p.bank, p.patch));
        presets.dedup_by_key(|p| (p.bank, p.patch));
        // Sommige SoundFonts (zoals GeneralUser GS) hebben de drumstellen ook als bank 120 (XG);
        // die zijn dubbel en zouden tussen de gewone instrumenten verschijnen.
        if presets.iter().any(|p| p.is_kit()) {
            presets.retain(|p| p.bank != 120);
        }
        if presets.is_empty() {
            anyhow::bail!(t!("deze SoundFont bevat geen instrumenten", "this SoundFont has no instruments"));
        }
        Ok(Self { presets, font: Arc::new(font) })
    }

    /// Een synthesizer om live mee te spelen (galm doet de mixer).
    pub fn live_synth(&self, rate: u32) -> Option<Synthesizer> {
        let mut settings = SynthesizerSettings::new(rate.clamp(16000, 192000) as i32);
        settings.enable_reverb_and_chorus = false;
        settings.maximum_polyphony = 128;
        Synthesizer::new(&self.font, &settings).ok()
    }
}

/// Waarmee een spoor noten laat klinken.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Sound {
    Synth(Synth),
    /// Ingebouwd drumstel (noten zoals bij elk keyboard: 36 = kick, 38 = snare …).
    Drums,
    /// Instrument of drumstel uit de SoundFont.
    Font {
        bank: u16,
        patch: u8,
        name: String,
    },
    /// Een sampleboard (zie `samples`): de noot is het nummer van de pad.
    Board {
        id: String,
        name: String,
    },
    /// Het aangesloten keyboard speelt het zelf, met zijn eigen klanken.
    Keyboard,
    /// Geen noten: dit spoor neemt de microfoon of line-in op.
    Input,
}

impl Sound {
    pub fn name(&self) -> String {
        match self {
            Sound::Synth(s) => s.name().to_string(),
            Sound::Drums => "Drums".into(),
            Sound::Font { name, .. } | Sound::Board { name, .. } => name.clone(),
            Sound::Keyboard => t!("Je keyboard", "Your keyboard").into(),
            Sound::Input => t!("Microfoon of line-in", "Microphone or line in").into(),
        }
    }

    /// Losse slagen in plaats van tonen?
    pub fn is_drum(&self) -> bool {
        matches!(self, Sound::Drums | Sound::Board { .. }) || matches!(self, Sound::Font { bank, .. } if *bank >= 128)
    }

    pub fn needs_font(&self) -> bool {
        matches!(self, Sound::Font { .. })
    }

    /// Rekent PadPlay de noten van dit spoor zelf uit?
    pub fn renders(&self) -> bool {
        !matches!(self, Sound::Keyboard | Sound::Input)
    }

    pub fn key(&self) -> String {
        match self {
            Sound::Synth(s) => format!("s{s:?}"),
            Sound::Drums => "d".into(),
            Sound::Font { bank, patch, .. } => format!("f{bank}.{patch}"),
            Sound::Board { id, .. } => format!("b{id}"),
            Sound::Keyboard => "k".into(),
            Sound::Input => "i".into(),
        }
    }
}

/// Ingebouwde drumklank bij een noot (General MIDI).
pub fn drum_at(note: u8) -> Option<(DrumSound, f32)> {
    use DrumSound::*;
    Some(match note {
        35 => (Kick808, 0.0),
        36 => (Kick, 0.0),
        37 => (Rim, 0.0),
        38 => (Snare, 0.0),
        39 => (Clap, 0.0),
        40 => (SnareTight, 0.0),
        41 => (TomLow, -5.0),
        42 => (HatClosed, 0.0),
        43 => (TomLow, 0.0),
        44 => (HatPedal, 0.0),
        45 => (TomMid, -3.0),
        46 => (HatOpen, 0.0),
        47 => (TomMid, 0.0),
        48 => (TomHigh, -2.0),
        49 => (Crash, 0.0),
        50 => (TomHigh, 2.0),
        51 => (Ride, 0.0),
        52 => (Crash, -4.0),
        53 => (Ride, 5.0),
        54 => (Tambourine, 0.0),
        55 => (Crash, 4.0),
        56 => (Cowbell, 0.0),
        57 => (Crash, 2.0),
        58 => (Snap, 0.0),
        59 => (Ride, -2.0),
        60 => (Conga, 7.0),
        61 => (Conga, 3.0),
        62 => (Conga, 0.0),
        63 => (Conga, 2.0),
        64 => (Conga, -5.0),
        65 => (KickHard, 0.0),
        66 => (Zap, 0.0),
        69 | 70 => (Shaker, 0.0),
        75 => (Clave, 0.0),
        76 => (Clave, -4.0),
        77 => (Clave, -8.0),
        _ => return None,
    })
}

/// Naam van een drumnoot in een gewoon drumstel.
pub fn drum_name(note: u8) -> Option<&'static str> {
    drum_at(note).map(|(s, _)| s.name())
}

/// Een noot in een loop (seconden vanaf het begin).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PlayedNote {
    pub at: f64,
    pub len: f64,
    pub key: u8,
    /// 1..127
    pub vel: u8,
}

/// Hoe hard een aanslag klinkt.
pub fn velocity_gain(vel: u8) -> f32 {
    let v = f32::from(vel.clamp(1, 127)) / 127.0;
    0.25 + 0.75 * v * v
}

const FONT_GAIN: f32 = 1.6;
/// Langste uitklank na het einde van een loop (seconden).
pub const TAIL: f64 = 4.0;

/// Noten in één keer berekenen: `secs` seconden plus de uitklank.
pub fn render_notes(sound: &Sound, bank: Option<&SoundBank>, pads: &dyn Fn(u8) -> Option<(SongBuffer, f32, bool)>, rate: u32, notes: &[PlayedNote], secs: f64) -> Vec<f32> {
    if let Sound::Font { bank: b, patch, .. } = sound {
        return bank.map(|f| f.render_notes(rate, *b, *patch, notes, secs)).unwrap_or_default();
    }
    let frames = ((secs + TAIL) * f64::from(rate)) as usize;
    let mut out = vec![0.0f32; frames * 2];
    let mut cache: HashMap<(u8, u32), SongBuffer> = HashMap::new();
    for (i, n) in notes.iter().enumerate() {
        let (buf, gain, cut) = match sound {
            Sound::Synth(s) => {
                let gate = (n.len.max(0.03) * 100.0).round() as u32;
                let b = cache.entry((n.key, gate)).or_insert_with(|| Arc::new(s.render(rate, n.key, gate as f32 / 100.0)));
                (b.clone(), 1.0, None)
            }
            Sound::Drums => {
                let Some((d, tune)) = drum_at(n.key) else { continue };
                let b = cache.entry((n.key, 0)).or_insert_with(|| Arc::new(d.render(rate, tune, 1.0)));
                // Hi-hats kappen elkaar af.
                let cut = if d.chokes_hats() { notes[i + 1..].iter().find(|o| drum_at(o.key).is_some_and(|x| x.0.chokes_hats())).map(|o| o.at - n.at) } else { None };
                (b.clone(), 0.9, cut)
            }
            Sound::Board { .. } => {
                let Some((b, g, held)) = pads(n.key) else { continue };
                (b, g, held.then_some(n.len))
            }
            Sound::Font { .. } | Sound::Keyboard | Sound::Input => continue,
        };
        let at = (n.at.max(0.0) * f64::from(rate)) as usize;
        let g = gain * velocity_gain(n.vel);
        let fade = rate as usize / 200;
        let len = cut.map_or(buf.len() / 2, |c| ((c.max(0.0) * f64::from(rate)) as usize + fade).min(buf.len() / 2)).min(frames.saturating_sub(at));
        for k in 0..len {
            let e = if cut.is_some() && len - k < fade { (len - k) as f32 / fade as f32 } else { 1.0 };
            out[(at + k) * 2] += buf[k * 2] * g * e;
            out[(at + k) * 2 + 1] += buf[k * 2 + 1] * g * e;
        }
    }
    trim_tail(&mut out, (secs * f64::from(rate)) as usize);
    out
}

/// Stilte na `keep` frames weglaten en het einde zacht laten uitlopen.
fn trim_tail(out: &mut Vec<f32>, keep: usize) {
    let frames = out.len() / 2;
    let last = (keep.min(frames)..frames).rev().find(|i| out[i * 2].abs().max(out[i * 2 + 1].abs()) > 2e-4).map_or(keep.min(frames), |i| i + 1);
    out.truncate(last * 2);
    let n = (last - keep.min(last)).min(400);
    for k in 0..n {
        let g = k as f32 / n as f32;
        let i = (last - 1 - k) * 2;
        out[i] *= g;
        out[i + 1] *= g;
    }
}

impl SoundBank {
    fn render_notes(&self, rate: u32, bank: u16, patch: u8, notes: &[PlayedNote], secs: f64) -> Vec<f32> {
        let Some(mut syn) = self.live_synth(rate) else { return Vec::new() };
        let ch = choose(&mut syn, bank, patch);
        // (frame, aan?, toets, kracht), noot uit vóór noot aan.
        let mut ev: Vec<(usize, bool, u8, u8)> = Vec::with_capacity(notes.len() * 2);
        for n in notes {
            let on = (n.at.max(0.0) * f64::from(rate)) as usize;
            ev.push((on, true, n.key, n.vel));
            ev.push((on + ((n.len.max(0.03)) * f64::from(rate)) as usize, false, n.key, 0));
        }
        ev.sort_by_key(|e| (e.0, e.1));
        let frames = ((secs + TAIL) * f64::from(rate)) as usize;
        const N: usize = 64;
        let (mut l, mut r) = ([0.0f32; N], [0.0f32; N]);
        let mut out = Vec::with_capacity(frames * 2);
        let mut k = 0;
        for at in (0..frames).step_by(N) {
            while k < ev.len() && ev[k].0 < at + N {
                let (_, on, key, vel) = ev[k];
                if on {
                    syn.note_on(ch, i32::from(key), i32::from(vel.max(1)));
                } else {
                    syn.note_off(ch, i32::from(key));
                }
                k += 1;
            }
            syn.render(&mut l, &mut r);
            for i in 0..N {
                out.extend([l[i] * FONT_GAIN, r[i] * FONT_GAIN]);
            }
        }
        trim_tail(&mut out, (secs * f64::from(rate)) as usize);
        out
    }
}

/// Instrument kiezen; geeft het kanaal terug (drumstellen horen op kanaal 10).
pub fn choose(syn: &mut Synthesizer, bank: u16, patch: u8) -> i32 {
    if bank >= 128 {
        syn.process_midi_message(9, 0xC0, i32::from(patch), 0);
        9
    } else {
        syn.process_midi_message(0, 0xB0, 0, i32::from(bank));
        syn.process_midi_message(0, 0xC0, i32::from(patch), 0);
        0
    }
}

// ---------------------------------------------------------------------------------------------
// Live spelen zonder SoundFont
// ---------------------------------------------------------------------------------------------

/// Vooraf berekende lange noten van de ingebouwde klanken, zodat een toets meteen klinkt.
#[derive(Clone, Default)]
pub struct NoteCache {
    map: Arc<Mutex<HashMap<(String, u8), SongBuffer>>>,
}

impl NoteCache {
    /// Een noot om live te spelen (bij een synthesizer 6 seconden lang; loslaten laat hem uitklinken).
    pub fn get(&self, sound: &Sound, rate: u32, note: u8) -> Option<SongBuffer> {
        let key = (sound.key(), note);
        if let Some(b) = self.map.lock().ok()?.get(&key) {
            return Some(b.clone());
        }
        let buf: SongBuffer = Arc::new(match sound {
            Sound::Synth(s) => s.render(rate, note, 6.0),
            Sound::Drums => drum_at(note).map(|(d, tune)| d.render(rate, tune, 1.0))?,
            _ => return None,
        });
        self.map.lock().ok()?.insert(key, buf.clone());
        Some(buf)
    }

    /// De noten die je waarschijnlijk gaat spelen alvast klaarzetten.
    pub fn prepare(&self, sound: &Sound, rate: u32) {
        if !matches!(sound, Sound::Synth(_) | Sound::Drums) {
            return;
        }
        let (cache, sound) = (self.clone(), sound.clone());
        std::thread::spawn(move || {
            // Van het midden naar buiten: de meest gespeelde toetsen eerst.
            for d in 0..=36i32 {
                for n in [60 + d, 59 - d] {
                    cache.get(&sound, rate, n.clamp(0, 127) as u8);
                }
            }
        });
    }

    pub fn clear(&self) {
        if let Ok(mut m) = self.map.lock() {
            m.clear();
        }
    }
}

/// Uitklinktijd na het loslaten (s).
pub fn release_time(sound: &Sound) -> f32 {
    match sound {
        Sound::Synth(s) => s.release().max(0.08),
        _ => 0.0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_synth_renders_clean_audio() {
        for s in Synth::ALL {
            for note in [36u8, 60, 84] {
                let b = s.render(22_050, note, 0.4);
                assert!(b.iter().all(|v| v.is_finite()), "{s:?} {note} geeft NaN");
                let peak = b.iter().fold(0.0f32, |m, v| m.max(v.abs()));
                assert!(peak > 0.2 && peak <= 0.75, "{s:?} {note}: piek {peak}");
                assert!(b[b.len() - 2].abs() < 0.01, "{s:?} {note} eindigt met een klik");
            }
        }
    }

    #[test]
    fn notes_land_on_time_and_ring_out() {
        let rate = 22_050;
        let note = |at, key| PlayedNote { at, len: 0.2, key, vel: 100 };
        let none = |_: u8| None;
        let b = render_notes(&Sound::Drums, None, &none, rate, &[note(0.5, 36), note(1.0, 38)], 2.0);
        let peak = |from: f64, to: f64| b[(from * f64::from(rate)) as usize * 2..(to * f64::from(rate)) as usize * 2].iter().fold(0.0f32, |m, v| m.max(v.abs()));
        assert!(peak(0.0, 0.49) < 1e-4 && peak(0.5, 0.6) > 0.2 && peak(1.0, 1.1) > 0.2);
        assert!(b.len() / 2 >= 2 * rate as usize, "minstens zo lang als de loop");
        // Een noot vlak voor het einde klinkt door na het einde.
        let b = render_notes(&Sound::Synth(Synth::Bell), None, &none, rate, &[note(0.9, 72)], 1.0);
        assert!(b.len() / 2 > rate as usize + 2000);
        assert!(render_notes(&Sound::Font { bank: 0, patch: 0, name: String::new() }, None, &none, rate, &[note(0.0, 60)], 1.0).is_empty(), "zonder SoundFont niets, geen crash");
    }

    /// Met een echte SoundFont: `PADPLAY_SF2=… cargo test -- --ignored soundfont`.
    #[test]
    #[ignore]
    fn soundfont_renders_instruments_and_kits() {
        let bank = SoundBank::load(Path::new(&std::env::var("PADPLAY_SF2").unwrap())).expect("SoundFont laden");
        assert!(bank.presets.len() > 100 && bank.presets.iter().any(|p| p.is_kit()));
        let notes = [PlayedNote { at: 0.2, len: 0.5, key: 60, vel: 100 }];
        for (b, p) in [(0u16, 0u8), (0, 56), (128, 0)] {
            let out = bank.render_notes(44_100, b, p, &notes, 1.0);
            let peak = out.iter().fold(0.0f32, |m, v| m.max(v.abs()));
            assert!(peak > 0.05 && out[..15_000].iter().all(|x| x.abs() < 1e-3), "{b}.{p}: {peak}");
        }
    }
}
