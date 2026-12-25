//! Effecten zoals in de mixer van een DAW.
//!
//! Elk spoor heeft een eigen kanaal ("bus") met helderheid (laagdoorlaatfilter), lage tonen weg
//! (hoogdoorlaatfilter), vervorming en links/rechts. Daarnaast stuurt elk spoor een deel naar
//! twee gedeelde effecten: een echo die meeloopt met het tempo, en galm.

use serde::{Deserialize, Serialize};
use std::f32::consts::PI;

/// Aantal kanalen in de mixer. Kanaal 0 = zonder effecten, 1..=8 = sporen van "Beat maken".
pub const BUSES: usize = 16;
/// Kanaal voor de piano.
pub const BUS_PIANO: u8 = 9;
/// Kanaal voor geïmporteerde projecten (met hun eigen keten na het optellen, zie `mastering`).
pub const BUS_PROJECT: u8 = 10;

/// Effecten van één spoor.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TrackFx {
    /// −1 (links) .. 1 (rechts).
    pub pan: f32,
    /// Helderheid: 1 = open, lager = doffer.
    pub tone: f32,
    /// Lage tonen weghalen: 0 = uit.
    pub lowcut: f32,
    /// Vervorming 0..1.
    pub drive: f32,
    /// Hoeveel naar de echo (0..1).
    pub delay: f32,
    /// Hoeveel naar de galm (0..1).
    pub reverb: f32,
}

impl Default for TrackFx {
    fn default() -> Self {
        Self { pan: 0.0, tone: 1.0, lowcut: 0.0, drive: 0.0, delay: 0.0, reverb: 0.0 }
    }
}

impl TrackFx {
    /// Kant-en-klare instellingen: (naam, effecten). Gebruikt door het archief (Beat maken, piano).
    #[allow(dead_code)]
    pub fn presets() -> [(&'static str, TrackFx); 6] {
        let d = TrackFx::default();
        [
            (t!("Droog", "Dry"), d),
            (t!("Ruimte", "Room"), TrackFx { reverb: 0.35, ..d }),
            (t!("Grote zaal", "Large hall"), TrackFx { reverb: 0.75, tone: 0.85, ..d }),
            ("Echo", TrackFx { delay: 0.4, reverb: 0.15, ..d }),
            ("Lo-fi", TrackFx { tone: 0.45, drive: 0.35, lowcut: 0.15, reverb: 0.2, ..d }),
            (t!("Vervormd", "Distorted"), TrackFx { drive: 0.7, tone: 0.75, ..d }),
        ]
    }
}

/// De gedeelde echo en galm van een project.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MasterFx {
    /// Echotijd in tellen (0,5 = een achtste noot, 0,75 = een gepunte achtste).
    pub delay_beats: f32,
    /// Hoe vaak de echo terugkomt (0..0,9).
    pub feedback: f32,
    /// Grootte van de ruimte (0..1).
    pub room: f32,
}

impl Default for MasterFx {
    fn default() -> Self {
        Self { delay_beats: 0.75, feedback: 0.35, room: 0.6 }
    }
}

impl MasterFx {
    /// Gebruikt door het archief (Beat maken, piano).
    #[allow(dead_code)]
    pub const DELAY_CHOICES: [(f32, &'static str); 5] = [(0.25, "1/16"), (0.5, "1/8"), (0.75, "1/8 ."), (1.0, "1/4"), (1.5, "1/4 .")];

    pub fn params(&self, bpm: f32) -> MasterParams {
        MasterParams { delay_secs: self.delay_beats * 60.0 / bpm.clamp(20.0, 300.0), feedback: self.feedback.clamp(0.0, 0.9), room: self.room.clamp(0.0, 1.0) }
    }
}

/// Wat de audio-thread van de gedeelde effecten nodig heeft.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MasterParams {
    pub delay_secs: f32,
    pub feedback: f32,
    pub room: f32,
}

impl Default for MasterParams {
    fn default() -> Self {
        MasterFx::default().params(120.0)
    }
}

// ---------------------------------------------------------------------------------------------
// Bouwstenen
// ---------------------------------------------------------------------------------------------

/// Toestandsvariabel filter (TPT), stabiel bij elke instelling.
#[derive(Clone, Copy, Default)]
pub(crate) struct Svf {
    ic1: f32,
    ic2: f32,
}

impl Svf {
    /// (laagdoorlaat, hoogdoorlaat)
    #[inline]
    pub fn run(&mut self, x: f32, g: f32, k: f32) -> (f32, f32) {
        let a1 = 1.0 / (1.0 + g * (g + k));
        let a2 = g * a1;
        let a3 = g * a2;
        let v3 = x - self.ic2;
        let v1 = a1 * self.ic1 + a2 * v3;
        let v2 = self.ic2 + a2 * self.ic1 + a3 * v3;
        self.ic1 = 2.0 * v1 - self.ic1;
        self.ic2 = 2.0 * v2 - self.ic2;
        (v2, x - k * v1 - v2)
    }
}

pub(crate) fn coef(freq: f32, rate: u32) -> f32 {
    let f = freq.clamp(10.0, rate as f32 * 0.45);
    (PI * f / rate as f32).tan()
}

/// Eén kanaal van de mixer.
#[derive(Clone, Copy)]
pub(crate) struct Bus {
    pub fx: TrackFx,
    lp: [Svf; 2],
    hp: [Svf; 2],
    g_lp: Option<f32>,
    g_hp: Option<f32>,
    drive: Option<(f32, f32)>,
    gl: f32,
    gr: f32,
}

impl Default for Bus {
    fn default() -> Self {
        Self { fx: TrackFx::default(), lp: [Svf::default(); 2], hp: [Svf::default(); 2], g_lp: None, g_hp: None, drive: None, gl: 1.0, gr: 1.0 }
    }
}

impl Bus {
    pub fn set(&mut self, fx: TrackFx, rate: u32) {
        self.fx = fx;
        let tone = fx.tone.clamp(0.0, 1.0);
        self.g_lp = (tone < 0.99).then(|| coef(150.0 * (18000.0f32 / 150.0).powf(tone), rate));
        let low = fx.lowcut.clamp(0.0, 1.0);
        self.g_hp = (low > 0.01).then(|| coef(30.0 * (1500.0f32 / 30.0).powf(low), rate));
        let d = fx.drive.clamp(0.0, 1.0);
        self.drive = (d > 0.01).then(|| {
            let g = 1.0 + 9.0 * d;
            (g, 1.0 / g.sqrt())
        });
        let pan = fx.pan.clamp(-1.0, 1.0);
        self.gl = (1.0 - pan).min(1.0);
        self.gr = (1.0 + pan).min(1.0);
    }

    pub fn clear(&mut self) {
        self.lp = Default::default();
        self.hp = Default::default();
    }

    /// Heeft dit kanaal iets te doen (anders gewoon doorgeven)?
    pub fn active(&self) -> bool {
        self.g_lp.is_some() || self.g_hp.is_some() || self.drive.is_some() || self.gl < 1.0 || self.gr < 1.0
    }

    #[inline]
    pub fn process(&mut self, l: f32, r: f32) -> (f32, f32) {
        let (mut l, mut r) = (l, r);
        if let Some((g, makeup)) = self.drive {
            l = (l * g).tanh() * makeup;
            r = (r * g).tanh() * makeup;
        }
        if let Some(g) = self.g_hp {
            l = self.hp[0].run(l, g, 1.4).1;
            r = self.hp[1].run(r, g, 1.4).1;
        }
        if let Some(g) = self.g_lp {
            l = self.lp[0].run(l, g, 1.1).0;
            r = self.lp[1].run(r, g, 1.1).0;
        }
        (l * self.gl, r * self.gr)
    }
}

/// Echo die heen en weer springt tussen links en rechts.
pub(crate) struct Delay {
    l: Vec<f32>,
    r: Vec<f32>,
    pos: usize,
    len: usize,
    fb: f32,
    damp: [f32; 2],
    rate: u32,
}

impl Delay {
    pub fn new(rate: u32) -> Self {
        let n = (rate as usize * 2).max(16);
        Self { l: vec![0.0; n], r: vec![0.0; n], pos: 0, len: rate as usize / 4, fb: 0.35, damp: [0.0; 2], rate }
    }

    pub fn set(&mut self, secs: f32, fb: f32) {
        let n = self.l.len();
        self.len = ((secs.max(0.01) * self.rate as f32) as usize).clamp(1, n - 1);
        self.fb = fb.clamp(0.0, 0.9);
    }

    #[inline]
    pub fn process(&mut self, l: f32, r: f32) -> (f32, f32) {
        let n = self.l.len();
        let rd = (self.pos + n - self.len) % n;
        let (dl, dr) = (self.l[rd], self.r[rd]);
        // Elke herhaling iets doffer, zoals een echte bandecho.
        self.damp[0] += 0.4 * (dl - self.damp[0]);
        self.damp[1] += 0.4 * (dr - self.damp[1]);
        self.l[self.pos] = 0.5 * (l + r) + self.damp[1] * self.fb;
        self.r[self.pos] = self.damp[0] * self.fb;
        self.pos = (self.pos + 1) % n;
        (dl, dr)
    }

    pub fn clear(&mut self) {
        self.l.iter_mut().for_each(|x| *x = 0.0);
        self.r.iter_mut().for_each(|x| *x = 0.0);
        self.damp = [0.0; 2];
    }
}

struct Comb {
    buf: Vec<f32>,
    pos: usize,
    store: f32,
}

impl Comb {
    #[inline]
    fn process(&mut self, x: f32, fb: f32, damp: f32) -> f32 {
        let out = self.buf[self.pos];
        self.store = out * (1.0 - damp) + self.store * damp;
        self.buf[self.pos] = x + self.store * fb;
        self.pos += 1;
        if self.pos >= self.buf.len() {
            self.pos = 0;
        }
        out
    }
}

struct Allpass {
    buf: Vec<f32>,
    pos: usize,
}

impl Allpass {
    #[inline]
    fn process(&mut self, x: f32) -> f32 {
        let b = self.buf[self.pos];
        self.buf[self.pos] = x + b * 0.5;
        self.pos += 1;
        if self.pos >= self.buf.len() {
            self.pos = 0;
        }
        b - x
    }
}

/// Galm (het bekende Freeverb-ontwerp: 8 kamfilters en 4 allesdoorlaatfilters per kant).
pub(crate) struct Reverb {
    combs: [Vec<Comb>; 2],
    alls: [Vec<Allpass>; 2],
    fb: f32,
    damp: f32,
}

const COMBS: [usize; 8] = [1116, 1188, 1277, 1356, 1422, 1491, 1557, 1617];
const ALLPASSES: [usize; 4] = [556, 441, 341, 225];
const SPREAD: usize = 23;

impl Reverb {
    pub fn new(rate: u32) -> Self {
        let scale = rate as f32 / 44100.0;
        let size = |n: usize| ((n as f32 * scale) as usize).max(2);
        let mk = |extra: usize| -> (Vec<Comb>, Vec<Allpass>) {
            (COMBS.iter().map(|&n| Comb { buf: vec![0.0; size(n + extra)], pos: 0, store: 0.0 }).collect(), ALLPASSES.iter().map(|&n| Allpass { buf: vec![0.0; size(n + extra)], pos: 0 }).collect())
        };
        let (cl, al) = mk(0);
        let (cr, ar) = mk(SPREAD);
        let mut r = Self { combs: [cl, cr], alls: [al, ar], fb: 0.84, damp: 0.3 };
        r.set_room(0.6);
        r
    }

    pub fn set_room(&mut self, room: f32) {
        let room = room.clamp(0.0, 1.0);
        self.fb = 0.7 + 0.28 * room;
        self.damp = 0.45 - 0.25 * room;
    }

    #[inline]
    pub fn process(&mut self, l: f32, r: f32) -> (f32, f32) {
        let input = (l + r) * 0.015;
        let mut out = [0.0f32; 2];
        for (side, o) in out.iter_mut().enumerate() {
            let mut acc = 0.0;
            for c in &mut self.combs[side] {
                acc += c.process(input, self.fb, self.damp);
            }
            for a in &mut self.alls[side] {
                acc = a.process(acc);
            }
            // Zelfde niveau als Freeverb met de "wet"-knop helemaal open.
            *o = acc * 3.0;
        }
        (out[0], out[1])
    }

    pub fn clear(&mut self) {
        for side in 0..2 {
            for c in &mut self.combs[side] {
                c.buf.iter_mut().for_each(|x| *x = 0.0);
                c.store = 0.0;
            }
            for a in &mut self.alls[side] {
                a.buf.iter_mut().for_each(|x| *x = 0.0);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn energy(v: &[f32]) -> f32 {
        v.iter().map(|x| x * x).sum()
    }

    #[test]
    fn lowpass_takes_away_high_tones_and_lowcut_low_tones() {
        let rate = 48000;
        let sine = |f: f32| -> Vec<f32> { (0..4800).map(|i| (std::f32::consts::TAU * f * i as f32 / rate as f32).sin()).collect() };
        let run = |fx: TrackFx, sig: &[f32]| -> f32 {
            let mut b = Bus::default();
            b.set(fx, rate);
            let out: Vec<f32> = sig.iter().map(|x| b.process(*x, *x).0).collect();
            energy(&out[1000..])
        };
        let high = sine(8000.0);
        let low = sine(60.0);
        let open = run(TrackFx::default(), &high);
        let dull = run(TrackFx { tone: 0.2, ..TrackFx::default() }, &high);
        assert!(dull < open * 0.05, "{dull} vs {open}");
        let thin = run(TrackFx { lowcut: 0.8, ..TrackFx::default() }, &low);
        assert!(thin < run(TrackFx::default(), &low) * 0.1);
    }

    #[test]
    fn pan_and_drive_behave() {
        let mut b = Bus::default();
        b.set(TrackFx { pan: -1.0, ..TrackFx::default() }, 48000);
        let (l, r) = b.process(0.5, 0.5);
        assert!((l - 0.5).abs() < 1e-6 && r.abs() < 1e-6);
        b.set(TrackFx { drive: 1.0, ..TrackFx::default() }, 48000);
        let (l, _) = b.process(2.0, 2.0);
        assert!(l.abs() < 0.4, "vervorming begrenst: {l}");
        assert!(!Bus::default().active());
    }

    #[test]
    fn delay_repeats_and_reverb_rings_out() {
        let rate = 1000;
        let mut d = Delay::new(rate);
        d.set(0.1, 0.5);
        let mut out = Vec::new();
        for i in 0..400 {
            let x = if i == 0 { 1.0 } else { 0.0 };
            out.push(d.process(x, x));
        }
        // Eerste echo links na 100 frames, de tweede rechts na 200.
        assert!(out[100].0 > 0.5 && out[100].1.abs() < 1e-6, "{:?}", out[100]);
        assert!(out[200].1 > 0.05, "{:?}", out[200]);
        let mut rv = Reverb::new(44100);
        let mut tail = Vec::new();
        for i in 0..44100 {
            let x = if i < 10 { 1.0 } else { 0.0 };
            tail.push(rv.process(x, x).0);
        }
        assert!(energy(&tail[4000..8000]) > 1e-6, "galm klinkt na");
        assert!(energy(&tail[40000..]) < energy(&tail[4000..8000]), "en sterft uit");
        assert!(tail.iter().all(|x| x.is_finite() && x.abs() < 2.0));
    }
}
