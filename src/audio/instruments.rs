//! Instrumenten voor "Beat maken": ingebouwde synthesizers (geen download nodig) en SoundFonts
//! (.sf2, bijvoorbeeld GeneralUser GS) via de bibliotheek `rustysynth`.
//!
//! Elke noot wordt vooraf berekend tot een stereobuffer (met de lengte die je speelt) en daarna
//! door de gewone mixer afgespeeld. Zo is er geen extra audiothread nodig en blijft het strak.

use super::SongBuffer;
use super::drums::DrumSound;
use rustysynth::{SoundFont, Synthesizer, SynthesizerSettings};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::f32::consts::{PI, TAU};
use std::path::{Path, PathBuf};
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
    pub const ALL: [Synth; 11] = [
        Synth::Piano,
        Synth::EPiano,
        Synth::Organ,
        Synth::Bell,
        Synth::Pluck,
        Synth::Bass,
        Synth::Bass808,
        Synth::Lead,
        Synth::Pad,
        Synth::Strings,
        Synth::Brass,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Synth::Piano => "Piano",
            Synth::EPiano => "Elektrische piano",
            Synth::Organ => "Orgel",
            Synth::Bell => "Klokjes",
            Synth::Pluck => "Tokkel",
            Synth::Bass => "Synth-bas",
            Synth::Bass808 => "808-bas",
            Synth::Lead => "Synth-lead",
            Synth::Pad => "Synth-pad",
            Synth::Strings => "Strijkers",
            Synth::Brass => "Trompet",
        }
    }

    /// Het dichtstbijzijnde General-MIDI-instrument (voor MIDI-export).
    pub fn gm_program(self) -> u8 {
        match self {
            Synth::Piano => 0,
            Synth::EPiano => 4,
            Synth::Organ => 16,
            Synth::Bell => 8,
            Synth::Pluck => 25,
            Synth::Bass | Synth::Bass808 => 38,
            Synth::Lead => 81,
            Synth::Pad => 89,
            Synth::Strings => 48,
            Synth::Brass => 56,
        }
    }

    /// Laagste C van het toetsenbord voor dit instrument.
    pub fn base_note(self) -> u8 {
        match self {
            Synth::Bass | Synth::Bass808 => 36,
            Synth::Lead | Synth::Bell | Synth::Brass => 60,
            _ => 48,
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
    pub path: PathBuf,
    pub name: String,
    pub presets: Vec<FontPreset>,
    font: Arc<SoundFont>,
}

impl SoundBank {
    pub fn load(path: &Path) -> anyhow::Result<Self> {
        let mut f = std::io::BufReader::new(std::fs::File::open(path)?);
        let font = SoundFont::new(&mut f).map_err(|e| anyhow::anyhow!("geen geldige SoundFont ({e:?})"))?;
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
            anyhow::bail!("deze SoundFont bevat geen instrumenten");
        }
        let name = path.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| "SoundFont".into());
        Ok(Self { path: path.to_path_buf(), name, presets, font: Arc::new(font) })
    }

    pub fn preset(&self, bank: u16, patch: u8) -> Option<&FontPreset> {
        self.presets.iter().find(|p| p.bank == bank && p.patch == patch)
    }

    /// Een synthesizer om live mee te spelen (galm doet de mixer).
    pub fn live_synth(&self, rate: u32) -> Option<Synthesizer> {
        let mut settings = SynthesizerSettings::new(rate.clamp(16000, 192000) as i32);
        settings.enable_reverb_and_chorus = false;
        settings.maximum_polyphony = 128;
        Synthesizer::new(&self.font, &settings).ok()
    }

    /// Eén noot als stereobuffer (met galm), `gate` = hoe lang de toets ingedrukt is.
    pub fn render(&self, rate: u32, bank: u16, patch: u8, note: u8, gate: f32) -> Vec<f32> {
        let mut settings = SynthesizerSettings::new(rate as i32);
        settings.enable_reverb_and_chorus = true;
        let Ok(mut syn) = Synthesizer::new(&self.font, &settings) else { return Vec::new() };
        let kit = bank >= 128;
        let ch = if kit { 9 } else { 0 };
        if !kit {
            syn.process_midi_message(ch, 0xB0, 0x00, bank as i32);
        }
        syn.process_midi_message(ch, 0xC0, patch as i32, 0);
        syn.note_on(ch, note as i32, 100);
        let block = 512usize;
        let (mut l, mut r) = (vec![0.0f32; block], vec![0.0f32; block]);
        let mut out_l: Vec<f32> = Vec::new();
        let mut out_r: Vec<f32> = Vec::new();
        let gate_frames = (gate.clamp(0.02, 12.0) * rate as f32) as usize;
        while out_l.len() < gate_frames {
            syn.render(&mut l, &mut r);
            let take = block.min(gate_frames - out_l.len());
            out_l.extend_from_slice(&l[..take]);
            out_r.extend_from_slice(&r[..take]);
        }
        syn.note_off(ch, note as i32);
        // Uitklinken tot het stil is (hooguit 4 s, met galm).
        let max_tail = 4 * rate as usize;
        let mut quiet = 0usize;
        let mut tail = 0usize;
        while tail < max_tail {
            syn.render(&mut l, &mut r);
            let peak = l.iter().chain(r.iter()).fold(0.0f32, |m, v| m.max(v.abs()));
            out_l.extend_from_slice(&l);
            out_r.extend_from_slice(&r);
            tail += block;
            quiet = if peak < 2e-4 { quiet + block } else { 0 };
            if quiet > rate as usize / 5 {
                break;
            }
        }
        let n = out_l.len();
        let fade = ((0.01 * rate as f32) as usize).min(n);
        let mut out = Vec::with_capacity(n * 2);
        for i in 0..n {
            let k = if i + fade >= n { (n - i) as f32 / fade.max(1) as f32 } else { 1.0 };
            out.push(out_l[i] * 1.6 * k);
            out.push(out_r[i] * 1.6 * k);
        }
        out
    }
}

/// GeneralUser GS van S. Christian Collins: 128 General-MIDI-instrumenten plus drumstellen (± 32 MB).
pub const GENERALUSER_URL: &str = "https://github.com/mrbumpy409/GeneralUser-GS/raw/main/GeneralUser-GS.sf2";
pub const GENERALUSER_SIZE: u64 = 32_319_396;

pub fn generaluser_path() -> PathBuf {
    crate::util::sub_dir("soundfonts").join("GeneralUser-GS.sf2")
}

/// Tijdelijk bestand tijdens het downloaden (de grootte ervan is de voortgang).
pub fn generaluser_partial() -> PathBuf {
    generaluser_path().with_extension("sf2.part")
}

/// GeneralUser GS downloaden (met curl van Windows) en controleren. Blokkeert; draai op een thread.
pub fn download_generaluser() -> anyhow::Result<PathBuf> {
    let dest = generaluser_path();
    let part = generaluser_partial();
    let _ = std::fs::remove_file(&part);
    let mut cmd = std::process::Command::new("curl.exe");
    cmd.args(["-L", "--fail", "--silent", "--show-error", "--retry", "2", "-o"]).arg(&part).arg(GENERALUSER_URL);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // geen consolevenster
    }
    let out = cmd.output().map_err(|e| anyhow::anyhow!("kon curl niet starten ({e})"))?;
    if !out.status.success() {
        let _ = std::fs::remove_file(&part);
        let msg = String::from_utf8_lossy(&out.stderr).trim().to_string();
        anyhow::bail!("download mislukt{}", if msg.is_empty() { String::new() } else { format!(": {msg}") });
    }
    // Eerst controleren of het echt een SoundFont is, dan pas op zijn plek zetten.
    SoundBank::load(&part).inspect_err(|_| {
        let _ = std::fs::remove_file(&part);
    })?;
    let _ = std::fs::remove_file(&dest);
    std::fs::rename(&part, &dest)?;
    Ok(dest)
}

// ---------------------------------------------------------------------------------------------
// Klank van een spoor + voorraad berekende noten
// ---------------------------------------------------------------------------------------------

fn one() -> f32 {
    1.0
}

/// Waar een spoor zijn geluid vandaan haalt.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Sound {
    /// Ingebouwde drumklank.
    Drum {
        sound: DrumSound,
        #[serde(default)]
        tune: f32,
        #[serde(default = "one")]
        decay: f32,
    },
    /// Ingebouwde synthesizer.
    Synth(Synth),
    /// Instrument uit de SoundFont.
    Font { bank: u16, patch: u8, name: String },
}

impl Sound {
    pub fn drum(sound: DrumSound) -> Self {
        Sound::Drum { sound, tune: 0.0, decay: 1.0 }
    }

    pub fn name(&self) -> String {
        match self {
            Sound::Drum { sound, .. } => sound.name().to_string(),
            Sound::Synth(s) => s.name().to_string(),
            Sound::Font { name, .. } => name.clone(),
        }
    }

    /// Heeft de toonhoogte (noot) betekenis? Bij een drumstel uit een SoundFont kiest de noot de drum.
    pub fn pitched(&self) -> bool {
        !matches!(self, Sound::Drum { .. })
    }

    /// Drum (geen toetsenbord, wel een vaste klank per stap).
    pub fn is_drum(&self) -> bool {
        match self {
            Sound::Drum { .. } => true,
            Sound::Font { bank, .. } => *bank >= 128,
            _ => false,
        }
    }

    /// Kappen hi-hats van verschillende sporen elkaar af?
    pub fn chokes_hats(&self) -> bool {
        matches!(self, Sound::Drum { sound, .. } if sound.chokes_hats())
    }

    /// Standaardnoot voor een nieuwe stap.
    pub fn default_note(&self) -> u8 {
        match self {
            Sound::Drum { .. } => 60,
            Sound::Synth(s) => s.base_note(),
            Sound::Font { bank, .. } if *bank >= 128 => 36,
            Sound::Font { .. } => 48,
        }
    }

    /// Hoe snel een losgelaten toets uitklinkt (s); 0 = drum, speelt gewoon uit.
    pub fn release_time(&self) -> f32 {
        match self {
            Sound::Drum { .. } => 0.0,
            Sound::Synth(s) => s.release().max(0.08),
            Sound::Font { bank, .. } if *bank >= 128 => 0.0,
            Sound::Font { .. } => 0.25,
        }
    }

    /// Heeft deze klank de SoundFont nodig?
    pub fn needs_font(&self) -> bool {
        matches!(self, Sound::Font { .. })
    }

    /// Bereken één noot. None als de SoundFont ontbreekt.
    pub fn render(&self, bank: Option<&SoundBank>, rate: u32, note: u8, gate: f32) -> Option<Vec<f32>> {
        match self {
            Sound::Drum { sound, tune, decay } => Some(sound.render(rate, *tune, *decay)),
            Sound::Synth(s) => Some(s.render(rate, note, gate)),
            Sound::Font { bank: b, patch, .. } => bank.map(|sb| sb.render(rate, *b, *patch, note, gate)),
        }
    }

    fn key(&self) -> u64 {
        let s = match self {
            Sound::Drum { sound, tune, decay } => format!("d{sound:?}{:.2}{:.3}", tune, decay),
            Sound::Synth(s) => format!("s{s:?}"),
            Sound::Font { bank, patch, .. } => format!("f{bank}.{patch}"),
        };
        crate::util::fnv1a(s.as_bytes())
    }
}

type NoteKey = (u64, u8, u16);

#[derive(Default)]
struct CacheInner {
    map: HashMap<NoteKey, SongBuffer>,
    floats: usize,
}

/// Voorraad berekende noten, zodat elke noot maar één keer berekend wordt.
/// Te delen met een achtergrondthread die alvast vooruit rekent.
#[derive(Clone, Default)]
pub struct NoteCache {
    inner: Arc<Mutex<CacheInner>>,
}

/// Grootte van de voorraad voordat hij geleegd wordt (± 200 MB).
const MAX_FLOATS: usize = 50_000_000;

impl NoteCache {
    fn key(sound: &Sound, note: u8, gate: f32) -> NoteKey {
        // Drums hangen niet af van noot of lengte; de rest per 10 ms.
        match sound {
            Sound::Drum { .. } => (sound.key(), 0, 0),
            _ => (sound.key(), note, (gate.clamp(0.0, 12.0) * 100.0).round() as u16),
        }
    }

    pub fn get(&self, sound: &Sound, bank: Option<&SoundBank>, rate: u32, note: u8, gate: f32) -> Option<SongBuffer> {
        let key = Self::key(sound, note, gate);
        if let Some(b) = self.inner.lock().ok()?.map.get(&key) {
            return Some(b.clone());
        }
        let buf: SongBuffer = Arc::new(sound.render(bank, rate, note, gate)?);
        let mut inner = self.inner.lock().ok()?;
        if inner.floats + buf.len() > MAX_FLOATS {
            inner.map.clear();
            inner.floats = 0;
        }
        inner.floats += buf.len();
        inner.map.insert(key, buf.clone());
        Some(buf)
    }

    pub fn contains(&self, sound: &Sound, note: u8, gate: f32) -> bool {
        self.inner.lock().map(|i| i.map.contains_key(&Self::key(sound, note, gate))).unwrap_or(false)
    }

    /// Alles vergeten (andere samplefrequentie of SoundFont).
    pub fn clear(&self) {
        if let Ok(mut i) = self.inner.lock() {
            i.map.clear();
            i.floats = 0;
        }
    }

    /// Noten alvast op de achtergrond berekenen.
    pub fn prewarm(&self, jobs: Vec<(Sound, u8, f32)>, bank: Option<Arc<SoundBank>>, rate: u32) {
        let todo: Vec<(Sound, u8, f32)> = jobs.into_iter().filter(|(s, n, g)| !self.contains(s, *n, *g) && (!s.needs_font() || bank.is_some())).collect();
        if todo.is_empty() {
            return;
        }
        let cache = self.clone();
        std::thread::spawn(move || {
            for (s, n, g) in todo {
                let _ = cache.get(&s, bank.as_deref(), rate, n, g);
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Grondtoon schatten via nuldoorgangen (genoeg om octaven te onderscheiden).
    fn crossings_per_second(buf: &[f32], rate: u32, from: f32, to: f32) -> f32 {
        let a = (from * rate as f32) as usize;
        let b = ((to * rate as f32) as usize).min(buf.len() / 2);
        let mut n = 0;
        for i in a + 1..b {
            if (buf[(i - 1) * 2] < 0.0) != (buf[i * 2] < 0.0) {
                n += 1;
            }
        }
        n as f32 / 2.0 / (to - from)
    }

    #[test]
    fn every_synth_renders_clean_audio() {
        let rate = 22050;
        for s in Synth::ALL {
            for note in [36u8, 60, 84] {
                let b = s.render(rate, note, 0.4);
                assert!(b.len() >= (0.4 * rate as f32) as usize * 2, "{s:?} {note} te kort");
                assert!(b.iter().all(|v| v.is_finite()), "{s:?} {note} geeft NaN");
                let peak = b.iter().fold(0.0f32, |m, v| m.max(v.abs()));
                assert!(peak > 0.2 && peak <= 0.75, "{s:?} {note}: piek {peak}");
                // Netjes stil aan het einde.
                assert!(b[b.len() - 2].abs() < 0.01, "{s:?} {note} eindigt met een klik");
            }
        }
    }

    #[test]
    fn notes_have_the_right_pitch_and_length() {
        let rate = 44100;
        let low = Synth::Organ.render(rate, 57, 0.5); // A3 = 220 Hz
        let high = Synth::Organ.render(rate, 69, 0.5); // A4 = 440 Hz
        let fl = crossings_per_second(&low, rate, 0.05, 0.45);
        let fh = crossings_per_second(&high, rate, 0.05, 0.45);
        assert!(fh > fl * 1.6, "{fl} {fh}");
        // Langer vasthouden = langere noot (bij instrumenten die blijven klinken).
        let short = Synth::Strings.render(rate, 60, 0.2).len();
        let long = Synth::Strings.render(rate, 60, 1.0).len();
        assert!(long > short + rate as usize, "{short} {long}");
    }

    #[test]
    fn cache_renders_each_note_once() {
        let c = NoteCache::default();
        let s = Sound::Synth(Synth::Pluck);
        let a = c.get(&s, None, 22050, 60, 0.25).unwrap();
        let b = c.get(&s, None, 22050, 60, 0.25).unwrap();
        assert!(Arc::ptr_eq(&a, &b));
        let other = c.get(&s, None, 22050, 62, 0.25).unwrap();
        assert!(!Arc::ptr_eq(&a, &other));
        // SoundFont-klank zonder SoundFont: niets (geen crash).
        let f = Sound::Font { bank: 0, patch: 0, name: "Piano".into() };
        assert!(c.get(&f, None, 22050, 60, 0.25).is_none());
        let d = Sound::drum(DrumSound::Kick);
        assert!(d.is_drum() && !d.pitched());
        assert!(c.get(&d, None, 22050, 10, 0.1).is_some());
    }

    /// Downloadt echt (± 32 MB): `PADPLAY_DATA_DIR=… cargo test -- --ignored download`.
    #[test]
    #[ignore]
    fn download_generaluser_and_load_it() {
        let p = download_generaluser().expect("download");
        assert_eq!(std::fs::metadata(&p).unwrap().len(), GENERALUSER_SIZE);
        assert!(!generaluser_partial().exists());
    }

    /// Met een echte SoundFont: `PADPLAY_SF2=pad\naar.sf2 cargo test -- --ignored soundfont`.
    #[test]
    #[ignore]
    fn soundfont_renders_instruments_and_kits() {
        let path = std::env::var("PADPLAY_SF2").map(PathBuf::from).unwrap_or_else(|_| generaluser_path());
        let bank = SoundBank::load(&path).expect("SoundFont laden");
        assert!(bank.presets.len() > 100, "{}", bank.presets.len());
        assert!(bank.presets.iter().any(|p| p.is_kit()));
        let piano = bank.render(44100, 0, 0, 60, 0.5);
        let peak = piano.iter().fold(0.0f32, |m, v| m.max(v.abs()));
        assert!(peak > 0.05, "piano te zacht: {peak}");
        let trumpet = bank.render(44100, 0, 56, 67, 0.5);
        assert!(trumpet.iter().any(|v| v.abs() > 0.05));
        let kick = bank.render(44100, 128, 0, 36, 0.1);
        assert!(kick.iter().any(|v| v.abs() > 0.05));
        // Drumstellen staan maar één keer in de lijst (bank 128), niet nog eens als bank 120.
        assert!(!bank.presets.iter().any(|p| p.bank == 120));
    }
}
