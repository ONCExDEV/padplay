//! Apollo Studio-projecten (`.approj`, en losse sporen `.aptrk`) inlezen.
//!
//! Een eigen lezer, geschreven naar de beschrijving van het binaire formaat in Apollo Studio
//! (BSD-3-Clause, `Apollo/Binary/Decoder.cs`); er is geen code overgenomen.
//!
//! Opbouw: `"APOL"`, int32-versie (Apollo 1.8 schrijft 32), daarna één object. Elk object begint
//! met een typebyte (0 Preferences … 36 UndoManager). Getallen zijn little-endian, tekst is een
//! .NET-string (7-bits lengte + UTF-8). Veel velden bestaan pas vanaf een bepaalde versie.
//!
//! Het bestand komt van internet: elke lengte wordt gecontroleerd tegen wat er nog over is,
//! nesten is begrensd, en een fout geeft een melding in plaats van een paniek.

use anyhow::{Context, bail};

/// Nieuwste versie die deze lezer kent.
pub const MAX_VERSION: i32 = 32;
const MAX_DEPTH: usize = 64;

/// R, G, B in 0..=63 (zoals Apollo).
pub type Color = [u8; 3];

#[derive(Clone, Debug, Default)]
pub struct ApProject {
    pub version: i32,
    pub bpm: i32,
    /// Beginwaarden van de vier macro's (1..=100).
    pub macros: [i32; 4],
    pub tracks: Vec<Track>,
    pub author: String,
}

// Alles wordt volledig ingelezen, ook velden die de omzetting (nog) niet gebruikt: zo blijft het
// formaat compleet beschreven en kan een latere versie ze gebruiken.
#[allow(dead_code)]
#[derive(Clone, Debug)]
pub struct Track {
    pub chain: Chain,
    /// Naam van de Launchpad (MIDI-poort) waarop het spoor luistert; leeg = geen.
    pub launchpad: String,
    /// 0 = geen draaiing, 1..=3 = 90°, 180°, 270°.
    pub rotation: i32,
    pub name: String,
    pub enabled: bool,
}

#[allow(dead_code)]
#[derive(Clone, Debug, Default)]
pub struct Chain {
    pub devices: Vec<Device>,
    pub name: String,
    pub enabled: bool,
    /// 101 vlaggen per knop (vanaf versie 29; gebruikt door Multi in "Key"-stand).
    pub filter: Option<Vec<bool>>,
}

#[derive(Clone, Debug)]
pub struct Device {
    pub enabled: bool,
    pub kind: Kind,
}

/// Duur: `steps` = muzieklengte (`step` 0..=9 = 1/128 … 4/1), anders `free` milliseconden.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Time {
    pub steps: bool,
    pub step: i32,
    pub free: i32,
}

impl Time {
    pub fn ms(&self, bpm: f64) -> f64 {
        if self.steps { 2f64.powi(self.step.clamp(0, 9) - 7) * 240_000.0 / bpm.max(1.0) } else { self.free.max(0) as f64 }
    }
}

#[derive(Clone, Debug)]
pub struct Frame {
    pub time: Time,
    /// 101 kleuren, index = 10·rij + kolom (rij 0 onder, 9 boven); 100 = extra knop.
    pub screen: Vec<Color>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Offset {
    pub x: i32,
    pub y: i32,
    pub absolute: bool,
    pub ax: i32,
    pub ay: i32,
}

#[allow(dead_code)]
#[derive(Clone, Debug)]
pub enum Kind {
    Group { chains: Vec<Chain> },
    Copy { time: Time, gate: f64, mode: i32, grid: i32, wrap: bool, offsets: Vec<Offset> },
    Delay { time: Time, gate: f64 },
    Fade { time: Time, gate: f64, mode: i32, colors: Vec<Color>, positions: Vec<f64>, types: Vec<i32> },
    Flip { mode: i32, bypass: bool },
    Hold { time: Time, gate: f64, mode: i32, release: bool },
    KeyFilter { filter: Vec<bool> },
    Layer { target: i32, blending: i32 },
    LayerFilter { target: i32, range: i32 },
    Loop { rate: Time, gate: f64, repeats: i32, hold: bool },
    Move { offset: Offset, grid: i32, wrap: bool },
    Multi { pre: Chain, chains: Vec<Chain>, mode: i32 },
    Output { target: i32 },
    MacroFilter { target: i32, filter: Vec<bool> },
    Paint { color: Color },
    Pattern { repeats: i32, gate: f64, pinch: f64, frames: Vec<Frame>, mode: i32, infinite: bool, root: Option<i32>, wrap: bool },
    Preview,
    Rotate { mode: i32, bypass: bool },
    Refresh,
    Switch { target: i32, value: i32 },
    Tone { values: [f64; 5] },
    ColorFilter { values: [f64; 6] },
    Clear { mode: i32 },
    Choke { target: i32, chain: Chain },
}

impl Kind {
    pub fn name(&self) -> &'static str {
        match self {
            Kind::Group { .. } => "Group",
            Kind::Copy { .. } => "Copy",
            Kind::Delay { .. } => "Delay",
            Kind::Fade { .. } => "Fade",
            Kind::Flip { .. } => "Flip",
            Kind::Hold { .. } => "Hold",
            Kind::KeyFilter { .. } => "Key Filter",
            Kind::Layer { .. } => "Layer",
            Kind::LayerFilter { .. } => "Layer Filter",
            Kind::Loop { .. } => "Loop",
            Kind::Move { .. } => "Move",
            Kind::Multi { .. } => "Multi",
            Kind::Output { .. } => "Output",
            Kind::MacroFilter { .. } => "Macro Filter",
            Kind::Paint { .. } => "Paint",
            Kind::Pattern { .. } => "Pattern",
            Kind::Preview => "Preview",
            Kind::Rotate { .. } => "Rotate",
            Kind::Refresh => "Refresh",
            Kind::Switch { .. } => "Switch",
            Kind::Tone { .. } => "Tone",
            Kind::ColorFilter { .. } => "Color Filter",
            Kind::Clear { .. } => "Clear",
            Kind::Choke { .. } => "Choke",
        }
    }
}

// Typebytes (volgorde van Apollo's typelijst).
const T_PROJECT: u8 = 2;
const T_TRACK: u8 = 3;
const T_CHAIN: u8 = 4;
const T_DEVICE: u8 = 5;
const T_LAUNCHPAD: u8 = 6;
const T_COLOR: u8 = 25;
const T_FRAME: u8 = 26;
const T_LENGTH: u8 = 27;
const T_OFFSET: u8 = 28;
const T_TIME: u8 = 29;
const T_UNDO: u8 = 36;

struct Reader<'a> {
    b: &'a [u8],
    pos: usize,
    version: i32,
    depth: usize,
}

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> anyhow::Result<&'a [u8]> {
        if n > self.b.len() - self.pos {
            bail!(tf!("het bestand houdt te vroeg op (positie {})", "the file ends too early (position {})", self.pos));
        }
        let s = &self.b[self.pos..self.pos + n];
        self.pos += n;
        Ok(s)
    }
    fn u8(&mut self) -> anyhow::Result<u8> {
        Ok(self.take(1)?[0])
    }
    fn bool(&mut self) -> anyhow::Result<bool> {
        Ok(self.u8()? != 0)
    }
    fn i32(&mut self) -> anyhow::Result<i32> {
        Ok(i32::from_le_bytes(self.take(4)?.try_into().expect("4 bytes")))
    }
    fn i64(&mut self) -> anyhow::Result<i64> {
        Ok(i64::from_le_bytes(self.take(8)?.try_into().expect("8 bytes")))
    }
    fn f64(&mut self) -> anyhow::Result<f64> {
        let v = f64::from_le_bytes(self.take(8)?.try_into().expect("8 bytes"));
        Ok(if v.is_finite() { v } else { 0.0 })
    }
    /// .NET `decimal` (16 bytes): 96-bits geheel getal, schaal en teken in het laatste woord.
    fn decimal(&mut self) -> anyhow::Result<f64> {
        let b = self.take(16)?;
        let w = |i: usize| u32::from_le_bytes(b[i * 4..i * 4 + 4].try_into().expect("4 bytes"));
        let (lo, mid, hi, flags) = (w(0), w(1), w(2), w(3));
        let int = ((hi as u128) << 64) | ((mid as u128) << 32) | lo as u128;
        let scale = ((flags >> 16) & 0xFF).min(28) as i32;
        let v = int as f64 / 10f64.powi(scale);
        Ok(if flags >> 31 == 1 { -v } else { v })
    }
    fn string(&mut self) -> anyhow::Result<String> {
        let mut len: usize = 0;
        for i in 0..5 {
            let byte = self.u8()?;
            len |= ((byte & 0x7F) as usize) << (7 * i);
            if byte & 0x80 == 0 {
                let s = self.take(len)?;
                return Ok(String::from_utf8_lossy(s).into_owned());
            }
        }
        bail!(t!("ongeldige tekstlengte", "invalid text length"))
    }
    /// Een aantal, gecontroleerd tegen de resterende bytes (`min` bytes per element).
    fn count(&mut self, min: usize) -> anyhow::Result<usize> {
        let n = self.i32()?;
        if n < 0 || (n as usize).saturating_mul(min.max(1)) > self.b.len() - self.pos {
            bail!(tf!("ongeldig aantal ({n}) op positie {}", "invalid count ({n}) at position {}", self.pos));
        }
        Ok(n as usize)
    }
    fn expect(&mut self, tag: u8) -> anyhow::Result<()> {
        let t = self.u8()?;
        if t != tag {
            bail!(tf!("verwacht objecttype {tag}, gevonden {t} (positie {})", "expected object type {tag}, found {t} (position {})", self.pos - 1));
        }
        Ok(())
    }
    fn bools(&mut self, n: usize) -> anyhow::Result<Vec<bool>> {
        (0..n).map(|_| self.bool()).collect()
    }
    fn enter(&mut self) -> anyhow::Result<()> {
        self.depth += 1;
        if self.depth > MAX_DEPTH {
            bail!(t!("te diep genest", "nested too deeply"));
        }
        Ok(())
    }

    fn color(&mut self) -> anyhow::Result<Color> {
        self.expect(T_COLOR)?;
        let mut c = [self.u8()?, self.u8()?, self.u8()?];
        if self.version == 24 {
            for v in &mut c {
                if *v > 0 {
                    *v = ((*v as f64 - 1.0) * 62.0 / 126.0 + 1.0) as u8;
                }
            }
        }
        // Apollo laat een ongeldig kanaal op 63 staan.
        Ok(c.map(|v| if v > 63 { 63 } else { v }))
    }
    fn length(&mut self) -> anyhow::Result<i32> {
        self.expect(T_LENGTH)?;
        self.i32()
    }
    fn time_body(&mut self) -> anyhow::Result<Time> {
        let steps = self.bool()?;
        let step = self.length()?;
        let free = self.i32()?;
        Ok(Time { steps, step, free })
    }
    /// Duur van een device: tot versie 2 los, daarna als Time-object.
    fn time(&mut self) -> anyhow::Result<Time> {
        if self.version <= 2 {
            self.time_body()
        } else {
            self.expect(T_TIME)?;
            self.time_body()
        }
    }
    fn gate(&mut self) -> anyhow::Result<f64> {
        if self.version <= 13 { self.decimal() } else { self.f64() }
    }
    fn offset(&mut self) -> anyhow::Result<Offset> {
        self.expect(T_OFFSET)?;
        let (x, y) = (self.i32()?, self.i32()?);
        let (absolute, ax, ay) = if self.version >= 25 { (self.bool()?, self.i32()?, self.i32()?) } else { (false, 5, 5) };
        Ok(Offset { x, y, absolute, ax, ay })
    }
    fn frame(&mut self) -> anyhow::Result<Frame> {
        self.expect(T_FRAME)?;
        let time = self.time()?;
        let mut screen = Vec::with_capacity(101);
        if self.version <= 19 {
            for _ in 0..100 {
                screen.push(self.color()?);
            }
            screen.insert(99, [0, 0, 0]);
        } else {
            for _ in 0..101 {
                screen.push(self.color()?);
            }
        }
        Ok(Frame { time, screen })
    }
    fn optional_int(&mut self) -> anyhow::Result<Option<i32>> {
        Ok(if self.bool()? { Some(self.i32()?) } else { None })
    }

    fn launchpad(&mut self) -> anyhow::Result<(String, i32)> {
        self.expect(T_LAUNCHPAD)?;
        let name = self.string()?;
        if name.is_empty() {
            return Ok((name, 0));
        }
        if self.version >= 2 {
            self.i32()?; // invoerindeling (XY of Drum Rack); alleen voor echte MIDI-invoer
        }
        let rotation = if self.version >= 9 { self.i32()? } else { 0 };
        Ok((name, rotation))
    }

    fn chain(&mut self) -> anyhow::Result<Chain> {
        self.expect(T_CHAIN)?;
        self.enter()?;
        let n = self.count(2)?;
        let mut devices = Vec::with_capacity(n);
        for _ in 0..n {
            devices.push(self.device()?);
        }
        let name = self.string()?;
        let enabled = if self.version >= 6 { self.bool()? } else { true };
        let filter = if self.version >= 29 { Some(self.bools(101)?) } else { None };
        self.depth -= 1;
        Ok(Chain { devices, name, enabled, filter })
    }

    fn device(&mut self) -> anyhow::Result<Device> {
        self.expect(T_DEVICE)?;
        let (_collapsed, enabled) = if self.version >= 5 { (self.bool()?, self.bool()?) } else { (false, true) };
        let tag = self.u8()?;
        let kind = self.kind(tag)?;
        Ok(Device { enabled, kind })
    }

    fn kind(&mut self, tag: u8) -> anyhow::Result<Kind> {
        let v = self.version;
        Ok(match tag {
            7 => {
                let n = self.count(1)?;
                let chains = (0..n).map(|_| self.chain()).collect::<anyhow::Result<_>>()?;
                self.optional_int()?; // uitgeklapte keten in de editor
                Kind::Group { chains }
            }
            8 => {
                let time = self.time()?;
                let gate = self.gate()?;
                if v >= 26 {
                    self.f64()?; // pinch
                }
                if v >= 28 {
                    self.bool()?; // bilateral
                }
                if v >= 26 {
                    self.bool()?; // reverse
                }
                if v >= 27 {
                    self.bool()?; // infinite
                }
                let mode = self.i32()?;
                let grid = self.i32()?;
                let wrap = self.bool()?;
                let n = self.count(9)?;
                let offsets = (0..n).map(|_| self.offset()).collect::<anyhow::Result<_>>()?;
                if v >= 25 {
                    for _ in 0..n {
                        self.i32()?; // hoek (Interpolate)
                    }
                }
                Kind::Copy { time, gate, mode, grid, wrap, offsets }
            }
            9 => Kind::Delay { time: self.time()?, gate: self.gate()? },
            10 => {
                let time = self.time()?;
                let gate = self.gate()?;
                let mode = self.i32()?;
                let n = self.count(4)?;
                if n == 0 {
                    bail!(t!("Fade zonder kleuren", "Fade without colours"));
                }
                let colors = (0..n).map(|_| self.color()).collect::<anyhow::Result<_>>()?;
                let positions = (0..n).map(|_| if v <= 13 { self.decimal() } else { self.f64() }).collect::<anyhow::Result<_>>()?;
                let types = (0..n - 1).map(|_| if v <= 24 { Ok(0) } else { self.i32() }).collect::<anyhow::Result<_>>()?;
                if v >= 23 {
                    self.optional_int()?;
                }
                Kind::Fade { time, gate, mode, colors, positions, types }
            }
            11 => Kind::Flip { mode: self.i32()?, bypass: self.bool()? },
            12 => {
                let time = self.time()?;
                let gate = self.gate()?;
                let mode = if v <= 31 { if self.bool()? { 2 } else { 0 } } else { self.i32()? };
                let release = self.bool()?;
                Kind::Hold { time, gate, mode, release }
            }
            13 => {
                let filter = if v <= 18 {
                    let mut f = self.bools(100)?;
                    f.insert(99, false);
                    f
                } else {
                    self.bools(101)?
                };
                Kind::KeyFilter { filter }
            }
            14 => {
                let target = self.i32()?;
                let blending = if v >= 5 {
                    let b = self.i32()?;
                    if v == 5 && b == 2 { 3 } else { b }
                } else {
                    0
                };
                if v >= 21 {
                    self.i32()?; // bereik voor mengen
                }
                Kind::Layer { target, blending }
            }
            15 => Kind::Move { offset: self.offset()?, grid: self.i32()?, wrap: self.bool()? },
            16 => {
                let pre = self.chain()?;
                let n = self.count(1)?;
                let mut chains: Vec<Chain> = (0..n).map(|_| self.chain()).collect::<anyhow::Result<_>>()?;
                if v == 28 {
                    for c in &mut chains {
                        c.filter = Some(self.bools(101)?);
                    }
                }
                self.optional_int()?;
                let mode = self.i32()?;
                Kind::Multi { pre, chains, mode }
            }
            17 => Kind::Output { target: self.i32()? },
            18 => {
                let target = if v >= 25 { self.i32()? } else { 1 };
                Kind::MacroFilter { target, filter: self.bools(100)? }
            }
            19 => {
                let target = if v >= 25 { self.i32()? } else { 1 };
                let value = self.i32()?;
                if (18..=21).contains(&v) && self.bool()? {
                    // Oude "Switch met reset": Group { Switch(1, value), Clear(Multi) }.
                    let chain = Chain {
                        devices: vec![Device { enabled: true, kind: Kind::Switch { target: 1, value } }, Device { enabled: true, kind: Kind::Clear { mode: 1 } }],
                        name: "Switch Reset".into(),
                        enabled: true,
                        filter: None,
                    };
                    return Ok(Kind::Group { chains: vec![chain] });
                }
                Kind::Switch { target, value }
            }
            20 => Kind::Paint { color: self.color()? },
            21 => {
                let repeats = if v >= 11 { self.i32()? } else { 1 };
                let gate = self.gate()?;
                let pinch = if v >= 24 { self.f64()? } else { 0.0 };
                if v >= 28 {
                    self.bool()?; // bilateral
                }
                let n = self.count(10)?;
                let frames = (0..n).map(|_| self.frame()).collect::<anyhow::Result<Vec<_>>>()?;
                let mode = self.i32()?;
                let mut choke = None;
                if v <= 10 {
                    let enabled = self.bool()?;
                    let target = if v <= 0 { if enabled { self.i32()? } else { 8 } } else { self.i32()? };
                    if enabled {
                        choke = Some(target);
                    }
                }
                let infinite = if v >= 4 { self.bool()? } else { false };
                let root = if v >= 12 { self.optional_int()? } else { None };
                let wrap = if v >= 13 { self.bool()? } else { false };
                self.i32()?; // uitgeklapt frame in de editor
                let pattern = Kind::Pattern { repeats, gate, pinch, frames, mode, infinite, root, wrap };
                if let Some(target) = choke {
                    let chain = Chain { devices: vec![Device { enabled: true, kind: pattern }], name: String::new(), enabled: true, filter: None };
                    return Ok(Kind::Choke { target, chain });
                }
                pattern
            }
            22 => Kind::Preview,
            23 => Kind::Rotate { mode: self.i32()?, bypass: self.bool()? },
            24 => Kind::Tone { values: [self.f64()?, self.f64()?, self.f64()?, self.f64()?, self.f64()?] },
            30 => Kind::Choke { target: self.i32()?, chain: self.chain()? },
            31 => Kind::ColorFilter { values: [self.f64()?, self.f64()?, self.f64()?, self.f64()?, self.f64()?, self.f64()?] },
            32 => Kind::Clear { mode: self.i32()? },
            33 => Kind::LayerFilter { target: self.i32()?, range: self.i32()? },
            34 => {
                self.expect(T_TIME)?;
                let rate = self.time_body()?;
                Kind::Loop { rate, gate: self.f64()?, repeats: self.i32()?, hold: self.bool()? }
            }
            35 => {
                self.bools(4)?;
                Kind::Refresh
            }
            t => bail!(tf!("onbekend Apollo-device (type {t})", "unknown Apollo device (type {t})")),
        })
    }

    fn track(&mut self) -> anyhow::Result<Track> {
        let chain = self.chain()?;
        let (launchpad, rotation) = self.launchpad()?;
        let name = self.string()?;
        let enabled = if self.version >= 8 { self.bool()? } else { true };
        Ok(Track { chain, launchpad, rotation, name, enabled })
    }
}

/// Lees een `.approj` (project) of `.aptrk` (één spoor).
pub fn decode(bytes: &[u8]) -> anyhow::Result<ApProject> {
    if bytes.len() < 9 || &bytes[..4] != b"APOL" {
        bail!(t!("geen Apollo-bestand (de kop \"APOL\" ontbreekt)", "not an Apollo file (the \"APOL\" header is missing)"));
    }
    let version = i32::from_le_bytes(bytes[4..8].try_into().expect("4 bytes"));
    if !(0..=1000).contains(&version) {
        bail!(tf!("ongeldige Apollo-versie {version}", "invalid Apollo version {version}"));
    }
    let mut r = Reader { b: bytes, pos: 8, version, depth: 0 };
    let tag = r.u8()?;
    match tag {
        T_PROJECT => {
            let bpm = r.i32()?;
            let macros = if version >= 25 { [r.i32()?, r.i32()?, r.i32()?, r.i32()?] } else { [r.i32()?, 1, 1, 1] };
            let n = r.count(10)?;
            let mut tracks = Vec::with_capacity(n);
            for i in 0..n {
                r.expect(T_TRACK)?;
                tracks.push(r.track().with_context(|| tf!("spoor {}", "track {}", i + 1))?);
            }
            let author = if version >= 17 {
                let a = r.string()?;
                r.i64()?; // tijd besteed
                r.i64()?; // begonnen
                a
            } else {
                String::new()
            };
            // De undo-geschiedenis (vanaf versie 30) staat achteraan en is niet nodig.
            if version >= 30 && r.pos < bytes.len() {
                let _ = r.expect(T_UNDO);
            }
            Ok(ApProject { version, bpm, macros, tracks, author })
        }
        T_TRACK => {
            let t = r.track()?;
            Ok(ApProject { version, bpm: 120, macros: [1; 4], tracks: vec![t], author: String::new() })
        }
        t => bail!(tf!("dit Apollo-bestand bevat geen project of spoor (type {t})", "this Apollo file has no project or track (type {t})")),
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// Een eenvoudige schrijver voor testbestanden (zelfde opbouw als Apollo).
    #[derive(Default)]
    pub struct W(pub Vec<u8>);
    impl W {
        pub fn u8(&mut self, v: u8) -> &mut Self {
            self.0.push(v);
            self
        }
        pub fn b(&mut self, v: bool) -> &mut Self {
            self.u8(v as u8)
        }
        pub fn i32(&mut self, v: i32) -> &mut Self {
            self.0.extend_from_slice(&v.to_le_bytes());
            self
        }
        pub fn i64(&mut self, v: i64) -> &mut Self {
            self.0.extend_from_slice(&v.to_le_bytes());
            self
        }
        pub fn f64(&mut self, v: f64) -> &mut Self {
            self.0.extend_from_slice(&v.to_le_bytes());
            self
        }
        pub fn s(&mut self, v: &str) -> &mut Self {
            assert!(v.len() < 128);
            self.u8(v.len() as u8);
            self.0.extend_from_slice(v.as_bytes());
            self
        }
        pub fn color(&mut self, c: Color) -> &mut Self {
            self.u8(T_COLOR).u8(c[0]).u8(c[1]).u8(c[2])
        }
        /// Tijd in muzieklengte (`step` 0..=9) of vrije milliseconden.
        pub fn time(&mut self, steps: bool, step: i32, free: i32) -> &mut Self {
            self.u8(T_TIME).b(steps).u8(T_LENGTH).i32(step).i32(free)
        }
        pub fn frame(&mut self, ms: i32, lit: &[(usize, Color)]) -> &mut Self {
            self.u8(T_FRAME).time(false, 5, ms);
            for i in 0..101 {
                let c = lit.iter().find(|(j, _)| *j == i).map(|x| x.1).unwrap_or([0, 0, 0]);
                self.color(c);
            }
            self
        }
        /// Keten met devices die de aanroeper al als bytes schreef.
        pub fn chain(&mut self, devices: &[Vec<u8>]) -> &mut Self {
            self.u8(T_CHAIN).i32(devices.len() as i32);
            for d in devices {
                self.u8(T_DEVICE).b(false).b(true);
                self.0.extend_from_slice(d);
            }
            self.s("").b(true);
            for _ in 0..101 {
                self.b(true);
            }
            self
        }
    }

    pub fn key_filter(keys: &[usize]) -> Vec<u8> {
        let mut w = W::default();
        w.u8(13);
        for i in 0..101 {
            w.b(keys.contains(&i));
        }
        w.0
    }

    /// Pattern (Mono) met frames van `ms` milliseconden.
    pub fn pattern(frames: &[(i32, Vec<(usize, Color)>)], infinite: bool) -> Vec<u8> {
        let mut w = W::default();
        w.u8(21).i32(1).f64(1.0).f64(0.0).b(false).i32(frames.len() as i32);
        for (ms, lit) in frames {
            w.frame(*ms, lit);
        }
        w.i32(0).b(infinite).b(false).b(false).i32(0);
        w.0
    }

    pub fn group(chains: &[Vec<Vec<u8>>]) -> Vec<u8> {
        let mut w = W::default();
        w.u8(7).i32(chains.len() as i32);
        for c in chains {
            w.chain(c);
        }
        w.b(false);
        w.0
    }

    pub fn multi(chains: &[Vec<Vec<u8>>], mode: i32) -> Vec<u8> {
        let mut w = W::default();
        w.u8(16).chain(&[]).i32(chains.len() as i32);
        for c in chains {
            w.chain(c);
        }
        w.b(false).i32(mode);
        w.0
    }

    /// Macro Filter (versie 32): laat door bij deze waarden (1..=100) van macro `target`.
    pub fn macro_filter(target: i32, values: &[i32]) -> Vec<u8> {
        let mut w = W::default();
        w.u8(18).i32(target);
        for i in 1..=100 {
            w.b(values.contains(&i));
        }
        w.0
    }

    /// Switch (versie 32): zet macro `target` op `value`.
    pub fn switch(target: i32, value: i32) -> Vec<u8> {
        let mut w = W::default();
        w.u8(19).i32(target).i32(value);
        w.0
    }

    pub fn delay(ms: i32) -> Vec<u8> {
        let mut w = W::default();
        w.u8(9).time(false, 5, ms).f64(1.0);
        w.0
    }

    /// Volledig project (versie 32) met één spoor.
    pub fn project(bpm: i32, devices: &[Vec<u8>]) -> Vec<u8> {
        let mut w = W::default();
        w.0.extend_from_slice(b"APOL");
        w.i32(32).u8(T_PROJECT).i32(bpm).i32(1).i32(1).i32(1).i32(1).i32(1);
        w.u8(T_TRACK).chain(devices).u8(T_LAUNCHPAD).s("Launchpad Mini MK3").i32(0).i32(0).s("Track 1").b(true);
        w.s("Maker").i64(0).i64(0);
        // Undo: versie, grootte, inhoud overslaan.
        w.u8(T_UNDO).i32(2).i32(0);
        w.0
    }

    #[test]
    fn decodes_a_project() {
        let red = [63, 0, 0];
        let bytes = project(120, &[key_filter(&[11]), pattern(&[(100, vec![(11, red)]), (50, vec![(12, red)])], false)]);
        let p = decode(&bytes).unwrap();
        assert_eq!((p.version, p.bpm, p.author.as_str()), (32, 120, "Maker"));
        assert_eq!(p.tracks.len(), 1);
        assert_eq!(p.tracks[0].launchpad, "Launchpad Mini MK3");
        let devs = &p.tracks[0].chain.devices;
        assert!(matches!(&devs[0].kind, Kind::KeyFilter { filter } if filter[11] && !filter[12] && filter.len() == 101));
        let Kind::Pattern { frames, .. } = &devs[1].kind else { panic!("pattern") };
        assert_eq!(frames.len(), 2);
        assert_eq!(frames[0].screen[11], red);
        assert_eq!(frames[1].time.ms(120.0), 50.0);
    }

    #[test]
    fn step_lengths_follow_tempo() {
        let quarter = Time { steps: true, step: 5, free: 0 };
        assert_eq!(quarter.ms(120.0), 500.0);
        assert_eq!(Time { steps: true, step: 7, free: 0 }.ms(120.0), 2000.0);
        assert_eq!(Time { steps: false, step: 5, free: 250 }.ms(120.0), 250.0);
    }

    #[test]
    fn rejects_garbage_without_panicking() {
        assert!(decode(b"nope").is_err());
        let good = project(120, &[key_filter(&[11]), pattern(&[(100, vec![(11, [63, 0, 0])])], false)]);
        // Elk afgekapt stuk moet netjes een fout geven (of, na de verplichte delen, slagen).
        for n in 0..good.len() {
            let _ = decode(&good[..n]);
        }
        // Een absurd aantal sporen wordt geweigerd zonder geheugen te reserveren.
        let mut w = W::default();
        w.0.extend_from_slice(b"APOL");
        w.i32(32).u8(T_PROJECT).i32(120).i32(1).i32(1).i32(1).i32(1).i32(i32::MAX);
        assert!(decode(&w.0).is_err());
    }

    #[test]
    fn old_versions_use_their_own_layout() {
        // Versie 19: frames met 100 kleuren (99 wordt ingevoegd), Key Filter met 100 vlaggen.
        let mut w = W::default();
        w.0.extend_from_slice(b"APOL");
        w.i32(19).u8(T_PROJECT).i32(100).i32(1).i32(1);
        w.u8(T_TRACK).u8(T_CHAIN).i32(1);
        w.u8(T_DEVICE).b(false).b(true).u8(21).i32(1).f64(1.0).i32(1);
        w.u8(T_FRAME).u8(T_TIME).b(false).u8(T_LENGTH).i32(5).i32(200);
        for i in 0..100 {
            w.color(if i == 99 { [10, 20, 30] } else { [0, 0, 0] });
        }
        w.i32(0).b(false).b(false).b(false).i32(0); // mode, infinite, rootkey, wrap, expanded
        w.s("").b(true); // keten: naam, aan
        w.u8(T_LAUNCHPAD).s("").s("Track").b(true);
        w.s("").i64(0).i64(0);
        let p = decode(&w.0).unwrap();
        let Kind::Pattern { frames, .. } = &p.tracks[0].chain.devices[0].kind else { panic!() };
        assert_eq!(frames[0].screen.len(), 101);
        assert_eq!(frames[0].screen[99], [0, 0, 0]);
        assert_eq!(frames[0].screen[100], [10, 20, 30]);
    }
}
