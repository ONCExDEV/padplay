//! Parametric light effects. An effect is a combination of:
//! shape (what moves) × colour mode × direction × speed × size × brightness.
//! Every pad in the grid can get its own effect (or several stacked as layers).

use crate::device::Rgb;
use crate::util::Rng;
use serde::{Deserialize, Serialize};
use std::f32::consts::{PI, TAU};

/// What the light does.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Shape {
    // On the pad itself
    Glow,
    Pulse,
    Hold,
    // Rings
    Ripple,
    Rings,
    Burst,
    Implode,
    Square,
    Diamond,
    // Lines
    Plus,
    XCross,
    Star,
    Row,
    Column,
    Laser,
    Comet,
    // Sweeps across the whole grid
    Sweep,
    Split,
    Wipe,
    // Particles
    Rain,
    Sparkle,
    Confetti,
    Fireworks,
    Meteors,
    // Rotating / moving
    Radar,
    Spiral,
    Snake,
    Border,
    // Whole grid
    Flash,
    Strobe,
    Checker,
    Fill,
    Tunnel,
    Equalizer,
    Scanner,
    Plasma,
    // Added in v2
    Heart,
    Lightning,
    Pinwheel,
    Corners,
    Zigzag,
    Bounce,
    Glitch,
    Waves,
    // Added in v4
    Orbit,
    Fountain,
    Helix,
    Matrix,
    Echo,
    Shutter,
    Fire,
    Dissolve,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ShapeGroup {
    Pad,
    Rings,
    Lines,
    Sweeps,
    Particles,
    Motion,
    Full,
}

impl ShapeGroup {
    pub fn name(self) -> &'static str {
        match self {
            ShapeGroup::Pad => "Op de pad",
            ShapeGroup::Rings => "Ringen",
            ShapeGroup::Lines => "Lijnen",
            ShapeGroup::Sweeps => "Sweeps",
            ShapeGroup::Particles => "Deeltjes",
            ShapeGroup::Motion => "Beweging",
            ShapeGroup::Full => "Hele grid",
        }
    }
}

impl Shape {
    pub const ALL: [Shape; 52] = [
        Shape::Glow,
        Shape::Pulse,
        Shape::Hold,
        Shape::Ripple,
        Shape::Rings,
        Shape::Burst,
        Shape::Implode,
        Shape::Square,
        Shape::Diamond,
        Shape::Plus,
        Shape::XCross,
        Shape::Star,
        Shape::Row,
        Shape::Column,
        Shape::Laser,
        Shape::Comet,
        Shape::Sweep,
        Shape::Split,
        Shape::Wipe,
        Shape::Rain,
        Shape::Sparkle,
        Shape::Confetti,
        Shape::Fireworks,
        Shape::Meteors,
        Shape::Radar,
        Shape::Spiral,
        Shape::Snake,
        Shape::Border,
        Shape::Flash,
        Shape::Strobe,
        Shape::Checker,
        Shape::Fill,
        Shape::Tunnel,
        Shape::Equalizer,
        Shape::Scanner,
        Shape::Plasma,
        Shape::Heart,
        Shape::Lightning,
        Shape::Pinwheel,
        Shape::Corners,
        Shape::Zigzag,
        Shape::Bounce,
        Shape::Glitch,
        Shape::Waves,
        Shape::Orbit,
        Shape::Fountain,
        Shape::Helix,
        Shape::Matrix,
        Shape::Echo,
        Shape::Shutter,
        Shape::Fire,
        Shape::Dissolve,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Shape::Glow => "Gloed",
            Shape::Pulse => "Puls",
            Shape::Hold => "Aanhouden",
            Shape::Ripple => "Rimpeling",
            Shape::Rings => "Ringen",
            Shape::Burst => "Explosie",
            Shape::Implode => "Implosie",
            Shape::Square => "Vierkant",
            Shape::Diamond => "Ruit",
            Shape::Plus => "Plus",
            Shape::XCross => "Kruis",
            Shape::Star => "Ster",
            Shape::Row => "Rij",
            Shape::Column => "Kolom",
            Shape::Laser => "Laser",
            Shape::Comet => "Komeet",
            Shape::Sweep => "Sweep",
            Shape::Split => "Splitsen",
            Shape::Wipe => "Wipe",
            Shape::Rain => "Regen",
            Shape::Sparkle => "Fonkelen",
            Shape::Confetti => "Confetti",
            Shape::Fireworks => "Vuurwerk",
            Shape::Meteors => "Meteoren",
            Shape::Radar => "Radar",
            Shape::Spiral => "Spiraal",
            Shape::Snake => "Slang",
            Shape::Border => "Randloop",
            Shape::Flash => "Flits",
            Shape::Strobe => "Stroboscoop",
            Shape::Checker => "Dambord",
            Shape::Fill => "Vullen",
            Shape::Tunnel => "Tunnel",
            Shape::Equalizer => "Equalizer",
            Shape::Scanner => "Scanner",
            Shape::Plasma => "Plasma",
            Shape::Heart => "Hart",
            Shape::Lightning => "Bliksem",
            Shape::Pinwheel => "Windmolen",
            Shape::Corners => "Hoeken",
            Shape::Zigzag => "Zigzag",
            Shape::Bounce => "Stuiterbal",
            Shape::Glitch => "Glitch",
            Shape::Waves => "Golven",
            Shape::Orbit => "Baan",
            Shape::Fountain => "Fontein",
            Shape::Helix => "Helix",
            Shape::Matrix => "Digitale regen",
            Shape::Echo => "Echo",
            Shape::Shutter => "Luiken",
            Shape::Fire => "Vlammen",
            Shape::Dissolve => "Oplossen",
        }
    }

    pub fn group(self) -> ShapeGroup {
        use Shape::*;
        match self {
            Glow | Pulse | Hold => ShapeGroup::Pad,
            Ripple | Rings | Burst | Implode | Square | Diamond | Corners | Echo => ShapeGroup::Rings,
            Plus | XCross | Star | Row | Column | Laser | Comet | Lightning => ShapeGroup::Lines,
            Sweep | Split | Wipe | Zigzag | Waves | Helix | Shutter => ShapeGroup::Sweeps,
            Rain | Sparkle | Confetti | Fireworks | Meteors | Fountain | Matrix => ShapeGroup::Particles,
            Radar | Spiral | Snake | Border | Pinwheel | Bounce | Orbit => ShapeGroup::Motion,
            Flash | Strobe | Checker | Fill | Tunnel | Equalizer | Scanner | Plasma | Heart | Glitch | Fire | Dissolve => ShapeGroup::Full,
        }
    }

    /// Does the direction setting change anything?
    pub fn uses_direction(self) -> bool {
        use Shape::*;
        matches!(self, Laser | Comet | Sweep | Split | Wipe | Rain | Meteors | Scanner | Fill | Zigzag | Waves | Bounce | Helix)
    }

    /// Hoe deze vorm doorgaat in een lang effect.
    pub fn sustain(self) -> Sustain {
        use Shape::*;
        match self {
            Glow | Pulse | Hold | Sparkle | Spiral | Strobe | Checker | Glitch | Flash | Shutter => Sustain::Hold(0.0),
            Echo => Sustain::Hold(0.1),
            Heart => Sustain::Hold(0.4),
            Radar | Border | Tunnel | Equalizer | Scanner | Plasma | Pinwheel | Waves | Orbit | Fire | Helix | Fill => Sustain::Hold(0.5),
            _ => Sustain::Repeat,
        }
    }

    /// Duration in seconds at speed 1.
    pub fn base_duration(self) -> f64 {
        use Shape::*;
        match self {
            Glow => 0.5,
            Pulse => 0.9,
            Hold => 0.8,
            Ripple => 0.9,
            Rings => 1.2,
            Burst => 0.75,
            Implode => 0.7,
            Square => 0.8,
            Diamond => 0.9,
            Plus | XCross | Star => 0.65,
            Row | Column => 0.55,
            Laser => 0.5,
            Comet => 0.75,
            Sweep => 1.0,
            Split => 0.9,
            Wipe => 1.1,
            Rain => 1.2,
            Sparkle => 1.1,
            Confetti => 1.2,
            Fireworks => 1.4,
            Meteors => 1.3,
            Radar => 1.4,
            Spiral => 1.3,
            Snake => 1.6,
            Border => 1.5,
            Flash => 0.4,
            Strobe => 0.8,
            Checker => 0.9,
            Fill => 0.9,
            Tunnel => 1.4,
            Equalizer => 1.8,
            Scanner => 1.4,
            Plasma => 2.2,
            Heart => 0.9,
            Lightning => 0.6,
            Pinwheel => 1.4,
            Corners => 1.0,
            Zigzag => 1.0,
            Bounce => 1.8,
            Glitch => 0.9,
            Waves => 1.4,
            Orbit => 1.4,
            Fountain => 1.4,
            Helix => 1.4,
            Matrix => 1.6,
            Echo => 1.2,
            Shutter => 0.9,
            Fire => 1.8,
            Dissolve => 1.2,
        }
    }

    /// What "from the pad" means for this shape: a travel direction plus, per axis, whether the
    /// effect spreads to both sides (mirror). A pad in the middle sends the effect left and right,
    /// a pad on an edge to the other side, a corner diagonally across.
    fn auto_motion(self, origin: (f32, f32)) -> ((f32, f32), (bool, bool)) {
        match self {
            Shape::Rain | Shape::Scanner => ((0.0, 1.0), (false, false)),
            Shape::Fill => ((0.0, -1.0), (false, false)),
            _ => {
                // -1..1: how far the pad sits from the centre on each axis (sign = towards which side).
                let cx = (7.0 - 2.0 * origin.0) / 7.0;
                let cy = (7.0 - 2.0 * origin.1) / 7.0;
                const CENTRAL: f32 = 0.3;
                let (mx, my) = (cx.abs() < CENTRAL, cy.abs() < CENTRAL);
                let (mut wx, mut wy) = (cx.abs(), cy.abs());
                if mx && my {
                    // Middle of the grid: spread horizontally, to the left and to the right.
                    wx = 1.0;
                    wy = 0.0;
                } else {
                    // A central axis still contributes a little, so the front bends (V-shape).
                    if mx {
                        wx = wx.max(0.12);
                    }
                    if my {
                        wy = wy.max(0.12);
                    }
                }
                let sx = if mx { 1.0 } else { cx.signum() };
                let sy = if my { 1.0 } else { cy.signum() };
                let len = (wx * wx + wy * wy).sqrt().max(1e-4);
                ((sx * wx / len, sy * wy / len), (mx, my))
            }
        }
    }
}

/// How the effect is coloured.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Palette {
    /// One colour.
    Solid,
    /// From colour 1 to colour 2 (across the shape).
    Gradient,
    /// Rainbow across the shape, starting at colour 1.
    Rainbow,
    /// Rainbow that also flows over time.
    RainbowFlow,
    /// A random colour on every press.
    Random,
    /// The next colour on every press.
    Cycle,
    /// Eigen kleurenlijst, als verloop over de vorm.
    Multi,
    /// Eigen kleurenlijst die over de vorm stroomt.
    MultiFlow,
    /// De hele vorm loopt in de tijd van kleur naar kleur uit je lijst.
    MultiFade,
    /// Elke druk de volgende kleur uit je lijst.
    MultiCycle,
}

impl Palette {
    pub const ALL: [Palette; 10] =
        [Palette::Solid, Palette::Gradient, Palette::Rainbow, Palette::RainbowFlow, Palette::Random, Palette::Cycle, Palette::Multi, Palette::MultiFlow, Palette::MultiFade, Palette::MultiCycle];

    pub fn name(self) -> &'static str {
        match self {
            Palette::Solid => "Eén kleur",
            Palette::Gradient => "Verloop",
            Palette::Rainbow => "Regenboog",
            Palette::RainbowFlow => "Regenboog (stromend)",
            Palette::Random => "Willekeurig per druk",
            Palette::Cycle => "Volgende kleur per druk",
            Palette::Multi => "Eigen kleuren: verloop",
            Palette::MultiFlow => "Eigen kleuren: stromend",
            Palette::MultiFade => "Eigen kleuren: overlopen in de tijd",
            Palette::MultiCycle => "Eigen kleuren: volgende per druk",
        }
    }

    pub fn uses_second_color(self) -> bool {
        self == Palette::Gradient
    }

    /// Gebruikt de eigen kleurenlijst (`LightFx::stops`).
    pub fn uses_stops(self) -> bool {
        matches!(self, Palette::Multi | Palette::MultiFlow | Palette::MultiFade | Palette::MultiCycle)
    }
}

/// Hoeveel kleuren een eigen kleurenlijst mag hebben.
pub const MAX_STOPS: usize = 16;

/// Eigen kleurenlijst van een effect (vast aantal plekken, zodat een effect `Copy` blijft).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Stops {
    pub n: u8,
    pub colors: [Rgb; MAX_STOPS],
}

impl Default for Stops {
    fn default() -> Self {
        Self { n: 0, colors: [Rgb::BLACK; MAX_STOPS] }
    }
}

impl Stops {
    pub fn from_slice(c: &[Rgb]) -> Self {
        let mut s = Self::default();
        for (i, col) in c.iter().take(MAX_STOPS).enumerate() {
            s.colors[i] = *col;
        }
        s.n = c.len().min(MAX_STOPS) as u8;
        s
    }

    pub fn as_slice(&self) -> &[Rgb] {
        &self.colors[..(self.n as usize).min(MAX_STOPS)]
    }

    pub fn push(&mut self, c: Rgb) -> bool {
        let n = self.n as usize;
        if n >= MAX_STOPS {
            return false;
        }
        self.colors[n] = c;
        self.n += 1;
        true
    }

    pub fn remove(&mut self, i: usize) {
        let n = self.n as usize;
        if i >= n {
            return;
        }
        for k in i..n - 1 {
            self.colors[k] = self.colors[k + 1];
        }
        self.colors[n - 1] = Rgb::BLACK;
        self.n -= 1;
    }

    pub fn swap(&mut self, a: usize, b: usize) {
        let n = self.n as usize;
        if a < n && b < n {
            self.colors.swap(a, b);
        }
    }

    /// Kleur op plek `u` (0..1) langs de lijst; `hard` = geen overloop, maar vlakken.
    pub fn sample(&self, u: f32, hard: bool) -> Rgb {
        let c = self.as_slice();
        match c.len() {
            0 => Rgb::WHITE,
            1 => c[0],
            n => {
                let x = u.clamp(0.0, 1.0) * (n - 1) as f32;
                if hard {
                    return c[((u.clamp(0.0, 0.9999)) * n as f32) as usize];
                }
                let i = (x.floor() as usize).min(n - 2);
                c[i].lerp(c[i + 1], x - i as f32)
            }
        }
    }

    /// Kleur op plek `u` als de lijst rondloopt (laatste kleur loopt over in de eerste).
    pub fn sample_loop(&self, u: f32, hard: bool) -> Rgb {
        let c = self.as_slice();
        match c.len() {
            0 => Rgb::WHITE,
            1 => c[0],
            n => {
                let x = u.rem_euclid(1.0) * n as f32;
                let i = (x.floor() as usize).min(n - 1);
                if hard {
                    return c[i];
                }
                c[i].lerp(c[(i + 1) % n], x - i as f32)
            }
        }
    }
}

/// The direction in which an effect moves.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Direction {
    /// Away from the pad, across the whole grid.
    Auto,
    Up,
    Down,
    Left,
    Right,
    UpLeft,
    UpRight,
    DownLeft,
    DownRight,
    /// From the pad to the left and the right at the same time.
    Horizontal,
    /// From the pad up and down at the same time.
    Vertical,
    /// From the pad to every side.
    Outward,
}

impl Direction {
    pub const ALL: [Direction; 12] = [
        Direction::Auto,
        Direction::Up,
        Direction::Down,
        Direction::Left,
        Direction::Right,
        Direction::UpLeft,
        Direction::UpRight,
        Direction::DownLeft,
        Direction::DownRight,
        Direction::Horizontal,
        Direction::Vertical,
        Direction::Outward,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Direction::Auto => "Vanaf de pad",
            Direction::Up => "Omhoog",
            Direction::Down => "Omlaag",
            Direction::Left => "Naar links",
            Direction::Right => "Naar rechts",
            Direction::UpLeft => "Linksboven",
            Direction::UpRight => "Rechtsboven",
            Direction::DownLeft => "Linksonder",
            Direction::DownRight => "Rechtsonder",
            Direction::Horizontal => "Links en rechts",
            Direction::Vertical => "Omhoog en omlaag",
            Direction::Outward => "Alle kanten",
        }
    }

    /// Arrow for compact buttons.
    pub fn arrow(self) -> &'static str {
        match self {
            Direction::Auto => "•",
            Direction::Up => "↑",
            Direction::Down => "↓",
            Direction::Left => "←",
            Direction::Right => "→",
            Direction::UpLeft => "↖",
            Direction::UpRight => "↗",
            Direction::DownLeft => "↙",
            Direction::DownRight => "↘",
            Direction::Horizontal => "↔",
            Direction::Vertical => "↕",
            Direction::Outward => "✶",
        }
    }

    /// Unit vector in grid coordinates (x = column to the right, y = row downwards) plus,
    /// per axis, whether the effect spreads to both sides of the pad.
    pub fn motion(self, shape: Shape, origin: (f32, f32)) -> ((f32, f32), (bool, bool)) {
        const D: f32 = std::f32::consts::FRAC_1_SQRT_2;
        let fixed = |v: (f32, f32)| (v, (false, false));
        match self {
            Direction::Auto => shape.auto_motion(origin),
            Direction::Up => fixed((0.0, -1.0)),
            Direction::Down => fixed((0.0, 1.0)),
            Direction::Left => fixed((-1.0, 0.0)),
            Direction::Right => fixed((1.0, 0.0)),
            Direction::UpLeft => fixed((-D, -D)),
            Direction::UpRight => fixed((D, -D)),
            Direction::DownLeft => fixed((-D, D)),
            Direction::DownRight => fixed((D, D)),
            Direction::Horizontal => ((1.0, 0.0), (true, false)),
            Direction::Vertical => ((0.0, 1.0), (false, true)),
            Direction::Outward => ((D, D), (true, true)),
        }
    }
}

/// A complete light effect, as stored for each pad.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LightFx {
    pub shape: Shape,
    pub palette: Palette,
    pub color: Rgb,
    pub color2: Rgb,
    pub direction: Direction,
    /// 0.25..4 (1 = normal).
    pub speed: f32,
    /// 0.5..4 (1 = normal): thickness, radius or amount.
    pub size: f32,
    /// 0.1..1.
    pub brightness: f32,
    /// Hoe lang het effect duurt in seconden (0 = automatisch: één keer de animatie).
    /// Langer = de animatie blijft doorgaan (equalizer, plasma, vuur…) of herhaalt zich
    /// (rimpeling, sweep…) tot de tijd om is, en dooft dan rustig uit.
    pub length: f32,
    /// Neon: felle, verzadigde kleur met een witte kern en een bredere gloed.
    pub neon: bool,
    // ---- Licht-ontwerper (alle standaardwaarden doen niets) ----
    /// Eigen kleurenlijst voor de "Eigen kleuren"-paletten.
    pub stops: Stops,
    /// Harde overgangen tussen de kleuren (vlakken) in plaats van zacht overlopen.
    pub hard: bool,
    /// Hoe snel de kleuren stromen of overlopen (1 = normaal).
    pub color_speed: f32,
    /// Wachten voor het licht begint (s).
    pub delay: f32,
    /// Rustig opkomen (s).
    pub fade_in: f32,
    /// Rustig uitdoven aan het eind (s).
    pub fade_out: f32,
    /// Helderheid laten kloppen: keer per seconde (0 = uit).
    pub pulse_rate: f32,
    /// Hoe diep het kloppen gaat (0..1).
    pub pulse_depth: f32,
    /// Flikkeren (0..1).
    pub flicker: f32,
    /// Verzadiging (0 = grijs, 1 = volle kleur).
    pub saturation: f32,
    /// Kleur laten verschuiven: graden van de kleurencirkel per seconde.
    pub hue_drift: f32,
}

impl Default for LightFx {
    fn default() -> Self {
        Self {
            shape: Shape::Glow,
            palette: Palette::Solid,
            color: Rgb::CYAN,
            color2: Rgb::WHITE,
            direction: Direction::Auto,
            speed: 1.0,
            size: 1.0,
            brightness: 1.0,
            length: 0.0,
            neon: false,
            stops: Stops::default(),
            hard: false,
            color_speed: 1.0,
            delay: 0.0,
            fade_in: 0.0,
            fade_out: 0.0,
            pulse_rate: 0.0,
            pulse_depth: 0.6,
            flicker: 0.0,
            saturation: 1.0,
            hue_drift: 0.0,
        }
    }
}

/// Langste instelbare duur (s).
pub const MAX_LENGTH: f32 = 60.0;
/// Langste wachttijd en in-/uitfaden (s).
pub const MAX_TIMING: f32 = 10.0;

impl LightFx {
    pub fn new(shape: Shape, color: Rgb) -> Self {
        Self { shape, color, ..Default::default() }
    }

    /// Eén keer de animatie (s).
    pub fn cycle(&self) -> f64 {
        self.shape.base_duration() / self.speed.clamp(0.2, 5.0) as f64
    }

    /// Duurt het effect langer dan één keer de animatie?
    pub fn is_long(&self) -> bool {
        self.length as f64 > self.cycle() + 1e-3
    }

    /// Totale duur (s), zonder de wachttijd vooraf. Lang genoeg voor het in- en uitfaden.
    pub fn duration(&self) -> f64 {
        let cycle = self.cycle();
        let fades = (self.fade_in.clamp(0.0, MAX_TIMING) + self.fade_out.clamp(0.0, MAX_TIMING)) as f64;
        if !self.is_long() {
            return cycle.max(fades);
        }
        let len = self.length.min(MAX_LENGTH) as f64;
        let d = match self.shape.sustain() {
            // Hele herhalingen, zodat het netjes eindigt.
            Sustain::Repeat => (len / cycle).round().max(1.0) * cycle,
            Sustain::Hold(_) => len,
        };
        d.max(fades)
    }

    /// Wachttijd voor het licht begint (s).
    pub fn wait(&self) -> f64 {
        self.delay.clamp(0.0, MAX_TIMING) as f64
    }

    /// Kleurenlijst voor de "Eigen kleuren"-paletten: je eigen lijst, of kleur 1 en 2.
    pub fn color_list(&self) -> Stops {
        if self.stops.n >= 2 { self.stops } else { Stops::from_slice(&[self.color, self.color2]) }
    }

    /// Short description, e.g. "Sweep · Regenboog · ↙".
    pub fn summary(&self) -> String {
        let mut s = format!("{} · {}", self.shape.name(), self.palette.name());
        if self.shape.uses_direction() && self.direction != Direction::Auto {
            s.push_str(" · ");
            s.push_str(self.direction.arrow());
        }
        if self.is_long() {
            s.push_str(&format!(" · {:.0} s", self.duration()));
        }
        if self.neon {
            s.push_str(" · neon");
        }
        if self.palette.uses_stops() {
            s.push_str(&format!(" · {} kleuren", self.color_list().n));
        }
        if self.delay > 0.0 {
            s.push_str(&format!(" · na {:.1} s", self.delay).replace('.', ","));
        }
        s
    }
}

/// Hoe een vorm doorgaat als het effect langer duurt dan één animatie.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Sustain {
    /// De animatie begint telkens opnieuw (een rimpeling, sweep of regenbui na elkaar).
    Repeat,
    /// De animatie loopt gewoon door; de helderheid blijft staan op het punt `0..1` van de
    /// gewone levensduur (bv. 0,5 = midden: de equalizer op volle hoogte) en dooft aan het eind uit.
    Hold(f32),
}

/// Waar een effect is: `a` = plek in de huidige animatie (0..1), `t` = doorlopende tijd in
/// animaties (voor ronddraaien en golven), `fa` = plek in het in- en uitfaden (0..1).
/// Voor een gewoon (kort) effect zijn ze alle drie gelijk.
#[derive(Clone, Copy, Debug)]
struct Phase {
    a: f32,
    t: f32,
    fa: f32,
    seed: u64,
    n: u32,
    /// Extra uitfaden aan het eind (lange effecten die zelf niet uitfaden).
    tail: f32,
}

/// Neon-kleur: volle verzadiging, witte kern bij de felste plekken, bredere gloed.
pub fn neon(c: Rgb, v: f32) -> (Rgb, f32) {
    let [r, g, b] = c.to_f32();
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let sat = if max > 1e-4 { (max - min) / max } else { 0.0 };
    let base = if sat < 0.15 { Rgb::new(190, 225, 255) } else { Rgb::hsv(hue_of(c), 1.0, 1.0) };
    let v = v.clamp(0.0, 1.0).powf(0.55);
    let core = ((v - 0.82) / 0.18).clamp(0.0, 1.0) * 0.3;
    (base.lerp(Rgb::WHITE, core), v)
}

/// Hue (0..1) of a colour; grey counts as red.
pub fn hue_of(c: Rgb) -> f32 {
    let [r, g, b] = c.to_f32();
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let d = max - min;
    if d < 1e-4 {
        return 0.0;
    }
    let h = if max == r {
        ((g - b) / d).rem_euclid(6.0)
    } else if max == g {
        (b - r) / d + 2.0
    } else {
        (r - g) / d + 4.0
    };
    h / 6.0
}

fn gauss(x: f32, w: f32) -> f32 {
    let w = w.max(0.05);
    (-(x * x) / (w * w)).exp()
}

fn smooth(x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

fn hash(seed: u64, a: i32, b: i32) -> f32 {
    let k = seed ^ ((a as i64 as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15)) ^ ((b as i64 as u64).wrapping_mul(0xC2B2_AE3D_27D4_EB4F));
    Rng::new(k).float()
}

/// Position of a cell along the travel direction (p) and across it (q), seen from `origin`.
/// Mirrored axes use the distance instead of the signed offset, so the effect goes both ways.
fn project(origin: (f32, f32), dir: (f32, f32), mirror: (bool, bool), col: f32, row: f32) -> (f32, f32) {
    let mut dx = col - origin.0;
    let mut dy = row - origin.1;
    if mirror.0 {
        dx = dx.abs();
    }
    if mirror.1 {
        dy = dy.abs();
    }
    let (ux, uy) = dir;
    (dx * ux + dy * uy, -dx * uy + dy * ux)
}

/// Mirror a coordinate back into 0..=7 (bouncing off the edges).
fn reflect(x: f32) -> f32 {
    let m = x.rem_euclid(14.0);
    if m > 7.0 { 14.0 - m } else { m }
}

/// Rise at the start and fall at the end (0..1 over the lifetime).
fn envelope(a: f32, rise: f32, fall: f32) -> f32 {
    let up = if rise > 0.0 { smooth(a / rise) } else { 1.0 };
    let down = if fall > 0.0 { smooth((1.0 - a) / fall) } else { 1.0 };
    up.min(down)
}

/// A running effect.
#[derive(Clone, Debug)]
pub struct Instance {
    pub fx: LightFx,
    pub origin: (f32, f32),
    pub dir: (f32, f32),
    /// Spread to both sides on the x / y axis.
    pub mirror: (bool, bool),
    /// Range of the projection along `dir` over the whole grid.
    prange: (f32, f32),
    pub start: f64,
    pub duration: f64,
    /// Eén keer de animatie (s); kleiner dan `duration` bij een lang effect.
    pub cycle: f64,
    pub intensity: f32,
    pub seed: u64,
    /// Number of the press (for "next colour per press").
    pub n: u32,
    /// Random hue for "random per press".
    pub random_hue: f32,
}

impl Instance {
    pub fn new(fx: LightFx, origin: (f32, f32), start: f64, intensity: f32, seed: u64, n: u32) -> Self {
        let (dir, mirror) = fx.direction.motion(fx.shape, origin);
        let mut prange = (f32::MAX, f32::MIN);
        for r in 0..8 {
            for c in 0..8 {
                let (p, _) = project(origin, dir, mirror, c as f32, r as f32);
                prange.0 = prange.0.min(p);
                prange.1 = prange.1.max(p);
            }
        }
        // Met een wachttijd begint het effect later (tot dan is het er wel, maar nog donker).
        let start = start + fx.wait();
        Self { fx, origin, dir, mirror, prange, start, duration: fx.duration(), cycle: fx.cycle(), intensity: intensity.clamp(0.0, 1.5), seed, n, random_hue: Rng::new(seed ^ 0xC0FFEE).float() }
    }

    /// Extra helderheid uit de licht-ontwerper: opkomen, uitdoven, kloppen en flikkeren.
    fn timing_gain(&self, e: f64, col: f32, row: f32) -> f32 {
        let fx = &self.fx;
        let mut g = 1.0f32;
        let fin = fx.fade_in.clamp(0.0, MAX_TIMING) as f64;
        if fin > 0.0 {
            g *= smooth((e / fin) as f32);
        }
        let fout = fx.fade_out.clamp(0.0, MAX_TIMING) as f64;
        if fout > 0.0 {
            g *= smooth(((self.duration - e) / fout) as f32);
        }
        if fx.pulse_rate > 0.0 {
            let depth = fx.pulse_depth.clamp(0.0, 1.0);
            let w = 0.5 - 0.5 * ((e as f32) * fx.pulse_rate.min(30.0) * TAU).cos();
            g *= 1.0 - depth * w;
        }
        if fx.flicker > 0.0 {
            // 30 keer per seconde een nieuwe willekeurige waarde per pad.
            let frame = (e * 30.0).floor() as i32;
            let r = hash(self.seed ^ 0xF11C, frame.wrapping_mul(64) + col as i32, row as i32);
            g *= 1.0 - fx.flicker.clamp(0.0, 1.0) * r;
        }
        g
    }

    /// Verzadiging en verschuiven over de kleurencirkel.
    fn grade(&self, c: Rgb, e: f64) -> Rgb {
        let fx = &self.fx;
        let sat = fx.saturation.clamp(0.0, 1.0);
        if sat >= 0.999 && fx.hue_drift == 0.0 {
            return c;
        }
        let [r, g, b] = c.to_f32();
        let max = r.max(g).max(b);
        let min = r.min(g).min(b);
        let s = if max > 1e-4 { (max - min) / max } else { 0.0 };
        let h = hue_of(c) + fx.hue_drift * e as f32 / 360.0;
        Rgb::hsv(h, s * sat, max)
    }

    /// Een lopend effect meteen aanpassen (licht-ontwerper: schuifjes werken live).
    pub fn retune(&mut self, fx: LightFx) {
        self.fx = fx;
        self.duration = fx.duration();
        self.cycle = fx.cycle();
    }

    pub fn alive(&self, now: f64) -> bool {
        now - self.start < self.duration
    }

    pub fn is_long(&self) -> bool {
        self.duration > self.cycle + 1e-3
    }

    /// Een lang effect opnieuw ingedrukt: niet stapelen of opnieuw beginnen, maar vanaf nu weer
    /// de hele duur laten doorgaan (zonder hapering).
    pub fn extend(&mut self, now: f64) {
        let elapsed = (now - self.start).max(0.0);
        let len = self.fx.duration();
        let mut total = elapsed + len;
        if self.fx.shape.sustain() == Sustain::Repeat {
            total = (total / self.cycle).ceil() * self.cycle;
        }
        self.duration = self.duration.max(total);
    }

    fn phase(&self, now: f64) -> Option<Phase> {
        let e = now - self.start;
        if e < 0.0 || e >= self.duration {
            return None;
        }
        let c = self.cycle.max(1e-3);
        if !self.is_long() {
            let a = (e / self.duration) as f32;
            return Some(Phase { a, t: a, fa: a, seed: self.seed, n: self.n, tail: 1.0 });
        }
        Some(match self.fx.shape.sustain() {
            Sustain::Repeat => {
                let k = (e / c).floor();
                let a = ((e - k * c) / c) as f32;
                let k = k as u64;
                Phase { a, t: a, fa: a, seed: self.seed ^ k.wrapping_mul(0x9E37_79B9_7F4A_7C15), n: self.n.wrapping_add(k as u32), tail: 1.0 }
            }
            Sustain::Hold(h) => {
                let h = h as f64;
                let left = self.duration - e;
                let fa = if e < h * c {
                    e / c
                } else if left < (1.0 - h) * c {
                    1.0 - left / c
                } else {
                    h
                };
                let tail = smooth((left / 0.3) as f32);
                Phase { a: (e / c).fract() as f32, t: (e / c) as f32, fa: fa as f32, seed: self.seed, n: self.n, tail }
            }
        })
    }

    /// Colour of this effect at grid position (column, row from the top).
    pub fn sample(&self, col: f32, row: f32, now: f64) -> Rgb {
        let Some(ph) = self.phase(now) else { return Rgb::BLACK };
        let (v, u) = self.shape_value(col, row, &ph);
        let e = now - self.start;
        let v = v * ph.tail * self.intensity * self.fx.brightness.clamp(0.0, 1.0) * self.timing_gain(e, col, row);
        if v <= 0.004 {
            return Rgb::BLACK;
        }
        let c = self.grade(self.color_at(u, ph.t, ph.n, e), e);
        if self.fx.neon {
            let (c, v) = neon(c, v.min(1.0));
            return c.scale(v);
        }
        c.scale(v.min(1.0))
    }

    fn color_at(&self, u: f32, t: f32, n: u32, e: f64) -> Rgb {
        let fx = &self.fx;
        let cs = fx.color_speed.clamp(0.0, 20.0);
        match fx.palette {
            Palette::Solid => fx.color,
            Palette::Gradient => fx.color.lerp(fx.color2, u),
            Palette::Rainbow => Rgb::hsv(hue_of(fx.color) + u, 1.0, 1.0),
            Palette::RainbowFlow => Rgb::hsv(hue_of(fx.color) + u - t * 1.2 * cs, 1.0, 1.0),
            Palette::Random => Rgb::hsv(self.random_hue + u * 0.15, 0.95, 1.0),
            Palette::Cycle => Rgb::hsv(hue_of(fx.color) + n as f32 * 0.137, 0.95, 1.0),
            Palette::Multi => fx.color_list().sample(u, fx.hard),
            Palette::MultiFlow => fx.color_list().sample_loop(u - t * 0.8 * cs, fx.hard),
            Palette::MultiFade => {
                // Eén kleur per seconde (bij snelheid 1), zacht overlopend naar de volgende.
                let list = fx.color_list();
                let k = list.n.max(1) as f32;
                list.sample_loop((e as f32 * cs) / k, fx.hard)
            }
            Palette::MultiCycle => {
                let list = fx.color_list();
                let k = list.n.max(1) as u32;
                list.colors[(n % k) as usize]
            }
        }
    }

    /// (brightness 0..1, colour position 0..1) for one grid cell.
    fn shape_value(&self, col: f32, row: f32, ph: &Phase) -> (f32, f32) {
        // a = plek in de animatie, t = doorlopend (draaien, golven), fa = in- en uitfaden.
        let (a, t, fa, seed) = (ph.a, ph.t, ph.fa, ph.seed);
        let (ox, oy) = self.origin;
        let dx = col - ox;
        let dy = row - oy;
        let d = (dx * dx + dy * dy).sqrt();
        let fade = 1.0 - fa;
        let s = self.fx.size.clamp(0.3, 4.0);
        let w = 0.5 * s;
        let (ux, uy) = self.dir;
        // Projection along the direction (p) and across it (q).
        let (p, q) = project(self.origin, self.dir, self.mirror, col, row);
        let (pmin, pmax) = self.prange;
        let span = (pmax - pmin).max(1.0);
        let base_t = t * self.fx.shape.base_duration() as f32;
        let core = |d: f32| -> f32 {
            let rc = 0.5 + (s - 1.0).max(0.0) * 0.6;
            if d < rc { 1.0 } else { gauss(d - rc, 0.9 * s) * 0.55 }
        };
        let line = |on: bool, along: f32, reach: f32| -> f32 { if on && along <= reach { fade * (0.35 + 0.65 * (-(reach - along) / 3.0).exp()) } else { 0.0 } };
        use Shape::*;
        match self.fx.shape {
            Glow => (core(d) * fade.powf(1.5), d / 6.0),
            Pulse => {
                let blink = 0.5 + 0.5 * (t * 3.0 * TAU).cos();
                (core(d) * blink * (1.0 - fa * 0.4), d / 6.0)
            }
            Hold => (core(d) * if fa < 0.7 { 1.0 } else { (1.0 - fa) / 0.3 }, d / 6.0),
            Ripple => {
                let r = a * 9.5;
                let mut v = gauss(d - r, 0.55 * s) * fade;
                if d < 0.5 {
                    v = v.max(1.0 - a * 3.0);
                }
                (v, d / 10.0)
            }
            Rings => {
                let mut v = 0.0f32;
                for k in 0..3 {
                    let r = a * 12.0 - k as f32 * 2.4;
                    if r >= -0.3 {
                        v = v.max(gauss(d - r, 0.5 * s));
                    }
                }
                (v * fade.powf(0.6), d / 10.0)
            }
            Burst => {
                let r = a * 7.0 * s.max(0.6);
                let fill = if d <= r { (1.0 - d / (r + 0.01)) * 0.6 + 0.4 } else { gauss(d - r, 0.55) };
                (fill * fade * fade, d / 8.0)
            }
            Implode => {
                let r = (1.0 - a) * 10.0;
                let mut v = gauss(d - r, 0.55 * s);
                if a > 0.85 && d < 1.0 {
                    v = v.max((a - 0.85) / 0.15);
                }
                (v, d / 10.0)
            }
            Square => {
                let dc = dx.abs().max(dy.abs());
                (gauss(dc - a * 8.5, 0.5 * s) * fade.powf(0.7), dc / 8.0)
            }
            Diamond => {
                let dm = dx.abs() + dy.abs();
                (gauss(dm - a * 14.0, 0.6 * s) * fade.powf(0.7), dm / 14.0)
            }
            Plus => (line(dx.abs() < w || dy.abs() < w, d, a * 11.0), d / 8.0),
            XCross => (line((dx.abs() - dy.abs()).abs() < w * 1.1, d, a * 11.0), d / 8.0),
            Star => (line(dx.abs() < w || dy.abs() < w || (dx.abs() - dy.abs()).abs() < w * 1.1, d, a * 11.0), d / 8.0),
            Row => (line(dy.abs() < w, dx.abs(), a * 12.0), dx.abs() / 8.0),
            Column => (line(dx.abs() < w, dy.abs(), a * 12.0), dy.abs() / 8.0),
            Laser => {
                let head = a * 18.0;
                let on = p >= -0.5 && q.abs() < w && p <= head;
                let v = if on { (0.3 + 0.7 * (-(head - p).max(0.0) / 2.5).exp()) * fade.powf(0.5) } else { 0.0 };
                (v, (p / pmax.max(1.0)).clamp(0.0, 1.0))
            }
            Comet => {
                let len = 3.0 * s;
                let head = a * (pmax + len) - 0.5;
                let on = q.abs() < w && p <= head && p >= head - len && p >= -0.5;
                let v = if on { 1.0 - (head - p) / len } else { 0.0 };
                (v, (p / pmax.max(1.0)).clamp(0.0, 1.0))
            }
            Sweep => {
                let half = 1.2 * s;
                let front = -half + a * (pmax + 2.0 * half);
                let x = p - front;
                let v = if x.abs() < half && p >= -half { smooth(1.0 - x.abs() / half).max(0.0) } else { 0.0 };
                (v, 0.5 - x / (2.0 * half))
            }
            Split => {
                let half = 1.2 * s;
                let far = pmax.max(-pmin);
                let front = -half + a * (far + 2.0 * half);
                let x = p.abs() - front;
                let v = if x.abs() < half { smooth(1.0 - x.abs() / half) } else { 0.0 };
                (v, 0.5 - x / (2.0 * half))
            }
            Wipe => {
                let x = (p - pmin) / span;
                let filled = a / 0.6;
                let mut v = if x <= filled { 1.0 } else { gauss(x - filled, 0.08) };
                if a > 0.6 {
                    v *= 1.0 - (a - 0.6) / 0.4;
                }
                (v, x)
            }
            Rain => {
                let lane = q.round() as i32;
                if (lane as f32).abs() > 2.0 * s + 0.5 {
                    return (0.0, 0.0);
                }
                let delay = hash(seed, lane, 1) * 0.45;
                if a < delay {
                    return (0.0, 0.0);
                }
                let k = (a - delay) / (1.0 - delay);
                let head = pmin - 1.0 + k * (span + 4.0) * (0.85 + 0.3 * hash(seed, lane, 2));
                let len = 2.5;
                let v = if p <= head && p >= head - len { 1.0 - (head - p) / len } else { 0.0 };
                (v, ((p - pmin) / span).clamp(0.0, 1.0))
            }
            Sparkle => {
                let (ci, ri) = (col as i32, row as i32);
                let near = (-(d * d) / (3.0 * s * s)).exp();
                let phase = hash(seed, ci, ri);
                let freq = 3.0 + hash(seed, ci + 17, ri) * 5.0;
                let tw = ((t * freq + phase) * TAU).sin().max(0.0);
                let on = hash(seed, ci, ri + 31) < 0.55;
                (if on { tw * near * fade } else { 0.0 }, hash(seed, ci + 5, ri + 7))
            }
            Confetti => {
                let (ci, ri) = (col as i32, row as i32);
                let density = 0.35 + 0.15 * s;
                if hash(seed, ci, ri + 3) > density {
                    return (0.0, 0.0);
                }
                let t0 = hash(seed, ci, ri) * 0.75;
                let local = (a - t0) / 0.25;
                let v = if (0.0..1.0).contains(&local) { (1.0 - local).powf(1.5) } else { 0.0 };
                (v, hash(seed, ci + 9, ri + 1))
            }
            Fireworks => {
                if a < 0.3 {
                    let head = 7.5 - (7.5 - oy) * (a / 0.3);
                    let v = if dx.abs() < 0.5 && row >= head - 0.5 && row <= head + 2.0 { 1.0 - ((row - head).max(0.0) / 2.0) } else { 0.0 };
                    (v * 0.8, 0.0)
                } else {
                    let b = (a - 0.3) / 0.7;
                    let r = b * 4.5 * s.clamp(0.7, 2.0);
                    let mut v = gauss(d - r, 0.7) * (1.0 - b);
                    if d < r && hash(seed, col as i32, row as i32) < 0.35 {
                        let tw = ((b * 9.0 + hash(seed, row as i32, col as i32)) * TAU).sin().max(0.0);
                        v = v.max(0.6 * tw * (1.0 - b));
                    }
                    if b < 0.12 && d < 1.0 {
                        v = 1.0;
                    }
                    (v, d / 6.0)
                }
            }
            Meteors => {
                let mut best = (0.0f32, 0.0f32);
                for k in 0..3 {
                    let off = (hash(seed, k, 11) - 0.5) * 8.0;
                    let delay = k as f32 * 0.18;
                    if a < delay {
                        continue;
                    }
                    let kk = (a - delay) / (1.0 - 0.36);
                    let head = pmin - 3.0 + kk * (span + 6.0);
                    let len = 3.0;
                    // Meteors always cross the whole grid, measured from the grid's back edge.
                    if (q - off).abs() < 0.55 && p <= head && p >= head - len {
                        let v = 1.0 - (head - p) / len;
                        if v > best.0 {
                            best = (v, k as f32 / 3.0);
                        }
                    }
                }
                best
            }
            Radar => {
                let theta = dy.atan2(dx);
                let beam = t * TAU * 1.25;
                let diff = (beam - theta).rem_euclid(TAU);
                let mut v = (-diff * 1.6 / s).exp();
                if d < 0.5 {
                    v = 1.0;
                }
                if d > 9.0 {
                    v = 0.0;
                }
                (v * envelope(fa, 0.08, 0.25), d / 9.0)
            }
            Spiral => {
                let theta = dy.atan2(dx);
                let arms = (1.0 + s).round();
                let phase = theta * arms + d * 0.9 - t * TAU * 2.0;
                let v = (phase.cos() * 0.5 + 0.5).powf(4.0);
                let reach = t * 14.0;
                (if d <= reach { v * fade.powf(0.5) } else { 0.0 }, d / 9.0)
            }
            Snake => {
                let idx = |c: f32, r: f32| -> f32 {
                    let (c, r) = (c.round().clamp(0.0, 7.0), r.round().clamp(0.0, 7.0));
                    r * 8.0 + if (r as i32) % 2 == 0 { c } else { 7.0 - c }
                };
                let len = 7.0 * s;
                let di = (idx(col, row) - idx(ox, oy)).rem_euclid(64.0);
                let head = a * (64.0 + len);
                let v = if di <= head && di >= head - len { 1.0 - (head - di) / len } else { 0.0 };
                (v, di / 64.0)
            }
            Border => {
                let (c, r) = (col.round() as i32, row.round() as i32);
                if !(r == 0 || r == 7 || c == 0 || c == 7) {
                    return (0.0, 0.0);
                }
                let per = |c: i32, r: i32| -> f32 {
                    if r == 0 {
                        c as f32
                    } else if c == 7 {
                        7.0 + r as f32
                    } else if r == 7 {
                        14.0 + (7 - c) as f32
                    } else {
                        21.0 + (7 - r) as f32
                    }
                };
                // Start on the edge closest to the pad.
                let (pc, pr) = (ox.round() as i32, oy.round() as i32);
                let dist_edges = [pr, 7 - pc, 7 - pr, pc];
                let edge = (0..4).min_by_key(|i| dist_edges[*i]).unwrap_or(0);
                let start = match edge {
                    0 => per(pc, 0),
                    1 => per(7, pr),
                    2 => per(pc, 7),
                    _ => per(0, pr),
                };
                let di = (per(c, r) - start).rem_euclid(28.0);
                let head = t * 42.0;
                let len = 8.0 * s;
                let mut v = 0.0f32;
                for lap in 0..(head / 28.0) as i32 + 2 {
                    let x = head - (di + lap as f32 * 28.0);
                    if (0.0..=len).contains(&x) {
                        v = v.max(1.0 - x / len);
                    }
                }
                (v * envelope(fa, 0.0, 0.15), per(c, r) / 28.0)
            }
            Flash => {
                let base = if fa < 0.12 { 1.0 } else { (1.0 - (fa - 0.12) / 0.88).powi(2) };
                (base * (0.55 + 0.45 * (-(d * d) / 12.0).exp()), d / 10.0)
            }
            Strobe => {
                let count = 3.0 + s * 2.0;
                let on = (t * count).fract() < 0.45;
                (if on { 1.0 - fa * 0.3 } else { 0.0 }, d / 10.0)
            }
            Checker => {
                let k = (t * 6.0).floor() as i32;
                let parity = (col as i32 + row as i32) % 2;
                (if parity == k % 2 { fade.powf(0.5) } else { 0.0 }, parity as f32 * 0.5)
            }
            Fill => {
                let x = (p - pmin) / span;
                ((PI * fa).sin().powf(1.5), x)
            }
            Tunnel => {
                let dcc = (col - 3.5).abs().max((row - 3.5).abs());
                let phase = (dcc * 0.5 / s - t * 3.0).rem_euclid(1.0);
                let v = if phase < 0.4 { 1.0 - phase / 0.4 } else { 0.0 };
                (v * envelope(fa, 0.1, 0.3), dcc / 3.5)
            }
            Equalizer => {
                let c = col as i32;
                let f = 5.0 + hash(seed, c, 3) * 7.0;
                let ph = hash(seed, c, 4) * TAU;
                let h = 8.0 * (0.12 + 0.88 * (0.5 + 0.5 * (base_t * f + ph).sin()).powf(1.3));
                let env = (PI * fa).sin().powf(0.5);
                let height = 7.0 - row;
                (if height < h * env { 1.0 } else { 0.0 }, height / 7.0)
            }
            Scanner => {
                let horizontal = ux.abs() > uy.abs();
                let (coord, forward) = if horizontal { (col, ux > 0.0) } else { (row, uy > 0.0) };
                let ph = (t * 2.0).fract();
                let tri = 1.0 - ((ph * 2.0) - 1.0).abs();
                let pos = if forward { tri * 7.0 } else { 7.0 - tri * 7.0 };
                (gauss(coord - pos, 0.6 * s) * envelope(fa, 0.05, 0.15), coord / 7.0)
            }
            Plasma => {
                let t = base_t;
                let (cx, cy) = (col - 3.5, row - 3.5);
                let vv = (col * 0.7 + t * 2.1).sin() + (row * 0.6 - t * 1.7).sin() + ((col + row) * 0.45 + t * 1.3).sin() + ((cx * cx + cy * cy).sqrt() * 0.9 / s - t * 2.0).sin();
                let env = envelope(fa, 0.15, 0.3);
                (env * (0.55 + 0.45 * vv / 4.0), vv / 8.0 + 0.5)
            }
            Heart => {
                // A heart in the middle of the grid that pops up and fades away.
                let pop = 0.75 + 0.35 * smooth(fa / 0.25) - 0.1 * smooth((fa - 0.25) / 0.3);
                let sc = 3.4 * pop * s.clamp(0.6, 1.4);
                let x = (col - 3.5) / sc;
                let y = -(row - 3.6) / sc;
                let f = (x * x + y * y - 1.0).powi(3) - x * x * y * y * y;
                let v = if f <= 0.0 { 1.0 } else { (1.0 - f * 6.0).max(0.0) * 0.4 };
                (v * envelope(fa, 0.08, 0.35), ((x * x + y * y).sqrt() * 0.7).min(1.0))
            }
            Lightning => {
                // A jagged bolt from top to bottom through the pad's column, then flickering.
                let mut x = ox.round();
                let target_row = row.round() as i32;
                for r in 0..target_row.max(0) {
                    let step = (hash(seed, r, 77) * 3.0).floor() - 1.0;
                    x = (x + step).clamp(0.0, 7.0);
                }
                let reach = (a / 0.22).min(1.0) * 8.0;
                if row > reach {
                    return (0.0, 0.0);
                }
                let off = (col - x).abs();
                let flicker = if a < 0.22 {
                    1.0
                } else if ((a * 14.0) as i32) % 3 == 0 {
                    0.25
                } else {
                    1.0
                };
                let v = if off < 0.5 {
                    1.0
                } else if off < 1.5 {
                    0.22 * s.min(2.0)
                } else {
                    0.0
                };
                (v * flicker * fade.powf(0.8), row / 7.0)
            }
            Pinwheel => {
                let theta = dy.atan2(dx);
                let arms = (3.0 + s).round();
                let v = ((theta * arms - t * TAU * 1.5).cos() * 0.5 + 0.5).powf(5.0);
                let v = if d < 0.6 { 1.0 } else { v * (1.0 - d / 11.0).max(0.0) };
                (v * envelope(fa, 0.1, 0.25), (theta / TAU + 0.5).fract())
            }
            Corners => {
                let dmin = CORNER_POINTS.iter().map(|c| ((col - c.0).powi(2) + (row - c.1).powi(2)).sqrt()).fold(f32::MAX, f32::min);
                let r = a * 7.5;
                (gauss(dmin - r, 0.55 * s) * fade.powf(0.6), dmin / 6.0)
            }
            Zigzag => {
                let tri = |x: f32| ((x.rem_euclid(4.0)) - 2.0).abs();
                let front = -2.0 + a * (pmax + 5.0);
                let line = p - tri(q) * 0.8 * s.clamp(0.5, 2.0);
                let v = gauss(line - front, 0.45 * s.max(0.6));
                (v * envelope(a, 0.0, 0.2), ((p - pmin) / span).clamp(0.0, 1.0))
            }
            Bounce => {
                // A ball that leaves the pad and bounces off the edges, with a short tail.
                let side = (hash(seed, 3, 9) - 0.5) * 1.2;
                let (vx, vy) = (ux - uy * side, uy + ux * side);
                let speed = 16.0;
                let mut v = 0.0f32;
                for k in 0..4 {
                    let tt = (a - k as f32 * 0.025).max(0.0);
                    let bx = reflect(ox + vx * speed * tt);
                    let by = reflect(oy + vy * speed * tt);
                    let dd = ((col - bx).powi(2) + (row - by).powi(2)).sqrt();
                    v = v.max(gauss(dd, 0.6 * s) * (1.0 - k as f32 * 0.28));
                }
                (v * envelope(a, 0.0, 0.2), a)
            }
            Glitch => {
                let k = (t * 14.0) as i32;
                let (ci, ri) = (col as i32, row as i32);
                let block = hash(seed, ci / 2 + k * 13, ri + k * 7);
                let on = block < 0.12 * s.clamp(0.5, 3.0) || hash(seed, ci + k * 3, ri / 2 + k) < 0.06;
                (if on { fade.powf(0.5) } else { 0.0 }, hash(seed, ci + k, ri))
            }
            Waves => {
                let reach = t * (pmax + 6.0);
                if p > reach {
                    return (0.0, 0.0);
                }
                let wave = (0.5 + 0.5 * (p * 1.1 / s - t * TAU * 2.5).sin()).powf(2.5);
                (wave * envelope(fa, 0.05, 0.3), ((p - pmin) / span).clamp(0.0, 1.0))
            }
            Orbit => {
                // Een lichtje dat rondjes draait om de pad, met een staartje.
                let r = 2.4 * s.clamp(0.5, 1.6);
                let start = hash(seed, 1, 2) * TAU;
                let mut v = 0.0f32;
                for k in 0..5 {
                    let ang = start + (t - k as f32 * 0.02).max(0.0) * TAU * 1.6;
                    let (bx, by) = (ox + r * ang.cos(), oy + r * ang.sin());
                    let dd = ((col - bx).powi(2) + (row - by).powi(2)).sqrt();
                    v = v.max(gauss(dd, 0.6) * (1.0 - k as f32 * 0.18));
                }
                if d < 0.5 {
                    v = v.max(0.45 * fade);
                }
                (v * envelope(fa, 0.05, 0.2), a)
            }
            Fountain => {
                // Druppels die omhoog spuiten en weer naar beneden vallen.
                let mut best = (0.0f32, 0.0f32);
                for k in 0..10 {
                    let t0 = hash(seed, k, 5) * 0.35;
                    if a < t0 {
                        continue;
                    }
                    let tt = (a - t0) * 1.6;
                    let vx = (hash(seed, k, 6) - 0.5) * 5.0 * s.clamp(0.5, 2.0);
                    let vy = -(8.0 + hash(seed, k, 7) * 5.0);
                    let (px, py) = (ox + vx * tt, oy + vy * tt + 7.0 * tt * tt);
                    let dd = ((col - px).powi(2) + (row - py).powi(2)).sqrt();
                    let val = gauss(dd, 0.6) * (1.0 - (a - t0) / (1.0 - t0)).max(0.0).sqrt();
                    if val > best.0 {
                        best = (val, k as f32 / 10.0);
                    }
                }
                if d < 0.5 && a < 0.4 {
                    best.0 = best.0.max(1.0 - a / 0.4);
                }
                best
            }
            Helix => {
                // Twee lijnen die om elkaar heen draaien terwijl ze wegschieten.
                let reach = t * (pmax + 4.0);
                if p > reach || p < -0.5 {
                    return (0.0, 0.0);
                }
                let amp = 1.6 * s.clamp(0.5, 2.0);
                let q1 = amp * (p * 0.9 - t * TAU * 2.0).sin();
                let v = gauss(q - q1, 0.5).max(gauss(q + q1, 0.5) * 0.75);
                (v * envelope(fa, 0.0, 0.25), ((p - pmin) / span).clamp(0.0, 1.0))
            }
            Matrix => {
                // Kolommen met vallende "code": felle kop, vervagende staart.
                let c = col.round() as i32;
                if hash(seed, c, 21) > 0.7 * s.clamp(0.5, 1.4) {
                    return (0.0, 0.0);
                }
                let delay = hash(seed, c, 22) * 0.4;
                if a < delay {
                    return (0.0, 0.0);
                }
                let k = (a - delay) / (1.0 - delay);
                let head = -1.0 + k * 13.0 * (0.8 + 0.4 * hash(seed, c, 23));
                let len = 4.0;
                let x = head - row;
                let v = if (0.0..=len).contains(&x) { if x < 0.6 { 1.0 } else { 0.7 * (1.0 - x / len) } } else { 0.0 };
                (v * envelope(a, 0.0, 0.15), (x / len).clamp(0.0, 1.0))
            }
            Echo => {
                // Een ring die uitdijt, terugkomt en nog een keer (zachter) uitdijt.
                let r = 5.5 * s.clamp(0.6, 1.6) * (PI * t * 2.0).sin().abs();
                let mut v = gauss(d - r, 0.5 * s.max(0.6)) * (1.0 - fa * 0.6);
                if d < 0.5 {
                    v = v.max(0.5 * (1.0 - fa));
                }
                (v * envelope(fa, 0.02, 0.15), d / 8.0)
            }
            Shutter => {
                // Luiken die van boven en onder dichtgaan naar de rij van de pad, en weer open.
                let close = (PI * t).sin().abs();
                let edge = 8.0 * (1.0 - close);
                let dist = dy.abs();
                let v = if dist >= edge - 0.5 { 1.0 } else { gauss(dist - edge + 0.5, 0.5) };
                (v * (0.35 + 0.65 * close), (dist / 7.0).clamp(0.0, 1.0))
            }
            Fire => {
                // Vlammen die vanaf de onderkant opflakkeren (kleur 1 = onder, kleur 2 = top).
                let h = 7.0 - row;
                let c = col.round() as i32;
                let flicker = ((base_t * 6.0 + hash(seed, c, 31) * TAU).sin() * 0.5 + 0.5) * 0.6 + 0.4;
                let jump = hash(seed, c, (base_t * 9.0) as i32 + 40);
                let flame = 3.2 * s.clamp(0.6, 1.8) * flicker + 1.6 * jump;
                let v = if h <= flame { 1.0 - 0.65 * h / (flame + 0.01) } else { gauss(h - flame, 0.6) * 0.45 };
                (v * envelope(fa, 0.12, 0.3), (h / (flame + 0.01)).clamp(0.0, 1.0))
            }
            Dissolve => {
                // Pads gaan in willekeurige volgorde aan en daarna weer uit.
                let (ci, ri) = (col as i32, row as i32);
                let t_on = hash(seed, ci, ri + 41) * 0.45;
                let t_off = 0.5 + hash(seed, ci + 13, ri) * 0.45;
                let v = smooth((a - t_on) / 0.06).min(smooth((t_off - a) / 0.06));
                (v, hash(seed, ci + 3, ri + 3))
            }
        }
    }
}

/// The four corners of the grid.
const CORNER_POINTS: [(f32, f32); 4] = [(0.0, 0.0), (7.0, 0.0), (0.0, 7.0), (7.0, 7.0)];

#[cfg(test)]
mod tests {
    use super::*;

    fn lit_cells(fx: LightFx, origin: (f32, f32)) -> usize {
        let inst = Instance::new(fx, origin, 0.0, 1.0, 42, 0);
        let mut best = 0;
        for step in 0..40 {
            let t = inst.duration * step as f64 / 40.0;
            let mut n = 0;
            for r in 0..8 {
                for c in 0..8 {
                    if !inst.sample(c as f32, r as f32, t).is_off() {
                        n += 1;
                    }
                }
            }
            best = best.max(n);
        }
        best
    }

    #[test]
    fn every_shape_lights_up_from_every_corner() {
        for shape in Shape::ALL {
            for origin in [(0.0, 0.0), (7.0, 0.0), (3.0, 4.0), (7.0, 7.0)] {
                let n = lit_cells(LightFx::new(shape, Rgb::CYAN), origin);
                assert!(n > 0, "{shape:?} vanaf {origin:?} doet niets");
            }
        }
    }

    #[test]
    fn effects_end() {
        for shape in Shape::ALL {
            let inst = Instance::new(LightFx::new(shape, Rgb::WHITE), (3.0, 3.0), 0.0, 1.0, 1, 0);
            assert!(!inst.alive(inst.duration + 0.01));
            assert!(inst.sample(3.0, 3.0, inst.duration + 0.01).is_off());
        }
    }

    #[test]
    fn sweep_from_top_right_travels_to_bottom_left() {
        let fx = LightFx { shape: Shape::Sweep, palette: Palette::Rainbow, ..LightFx::new(Shape::Sweep, Rgb::RED) };
        let inst = Instance::new(fx, (7.0, 0.0), 0.0, 1.0, 1, 0);
        let early = inst.duration * 0.12;
        let late = inst.duration * 0.88;
        assert!(!inst.sample(7.0, 0.0, early).is_off(), "begint bij de pad");
        assert!(inst.sample(0.0, 7.0, early).is_off());
        assert!(!inst.sample(0.0, 7.0, late).is_off(), "eindigt linksonder");
        assert!(inst.sample(7.0, 0.0, late).is_off());
    }

    #[test]
    fn sweep_from_the_middle_goes_both_ways() {
        let fx = LightFx { palette: Palette::Rainbow, ..LightFx::new(Shape::Sweep, Rgb::RED) };
        for origin in [(3.0, 3.0), (4.0, 4.0), (3.0, 4.0)] {
            let inst = Instance::new(fx, origin, 0.0, 1.0, 1, 0);
            let lit = |c: f32, r: f32| (0..40).any(|k| !inst.sample(c, r, inst.duration * k as f64 / 40.0).is_off());
            assert!(lit(0.0, origin.1), "links bereikt vanaf {origin:?}");
            assert!(lit(7.0, origin.1), "rechts bereikt vanaf {origin:?}");
            // Halverwege zijn beide kanten tegelijk aan (spiegelbeeld).
            let t = inst.duration * 0.55;
            let l = inst.sample(origin.0 - 2.0, origin.1, t);
            let r = inst.sample(origin.0 + 2.0, origin.1, t);
            assert_eq!(l.is_off(), r.is_off(), "symmetrisch vanaf {origin:?}");
        }
    }

    #[test]
    fn edge_pad_sweeps_to_the_other_side() {
        let fx = LightFx::new(Shape::Sweep, Rgb::GREEN);
        // Midden van de rechterrand → naar links.
        let inst = Instance::new(fx, (7.0, 3.0), 0.0, 1.0, 1, 0);
        let early = inst.duration * 0.12;
        assert!(!inst.sample(7.0, 3.0, early).is_off());
        assert!(inst.sample(0.0, 3.0, early).is_off());
        assert!((0..40).any(|k| !inst.sample(0.0, 3.0, inst.duration * k as f64 / 40.0).is_off()));
        // Bovenrand midden → omlaag.
        let inst = Instance::new(fx, (3.0, 0.0), 0.0, 1.0, 1, 0);
        assert!((0..40).any(|k| !inst.sample(3.0, 7.0, inst.duration * k as f64 / 40.0).is_off()));
    }

    #[test]
    fn explicit_both_sides_directions() {
        for (dir, a, b) in [(Direction::Horizontal, (0.0, 2.0), (7.0, 2.0)), (Direction::Vertical, (5.0, 0.0), (5.0, 7.0))] {
            let fx = LightFx { direction: dir, ..LightFx::new(Shape::Wipe, Rgb::BLUE) };
            let inst = Instance::new(fx, (5.0, 2.0), 0.0, 1.0, 1, 0);
            let t = inst.duration * 0.58;
            assert!(!inst.sample(a.0, a.1, t).is_off() && !inst.sample(b.0, b.1, t).is_off(), "{dir:?}");
        }
    }

    #[test]
    fn plus_is_a_plus() {
        let inst = Instance::new(LightFx::new(Shape::Plus, Rgb::GREEN), (3.0, 3.0), 0.0, 1.0, 1, 0);
        let t = inst.duration * 0.5;
        assert!(!inst.sample(3.0, 0.0, t).is_off());
        assert!(!inst.sample(0.0, 3.0, t).is_off());
        assert!(inst.sample(0.0, 0.0, t).is_off(), "hoeken blijven uit");
    }

    #[test]
    fn rainbow_has_many_colours() {
        let fx = LightFx { palette: Palette::Rainbow, size: 3.0, ..LightFx::new(Shape::Wipe, Rgb::RED) };
        let inst = Instance::new(fx, (0.0, 0.0), 0.0, 1.0, 1, 0);
        let t = inst.duration * 0.6;
        let mut hues: Vec<i32> = Vec::new();
        for c in 0..8 {
            let col = inst.sample(c as f32, 0.0, t);
            if !col.is_off() {
                hues.push((hue_of(col) * 12.0) as i32);
            }
        }
        hues.dedup();
        assert!(hues.len() >= 4, "{hues:?}");
    }

    fn lit_at(inst: &Instance, t: f64) -> usize {
        (0..64).filter(|i| !inst.sample((i % 8) as f32, (i / 8) as f32, t).is_off()).count()
    }

    #[test]
    fn long_effects_keep_going_and_end_cleanly() {
        for shape in Shape::ALL {
            let fx = LightFx { length: 10.0, ..LightFx::new(shape, Rgb::CYAN) };
            let inst = Instance::new(fx, (3.0, 4.0), 0.0, 1.0, 7, 0);
            assert!((8.5..=11.5).contains(&inst.duration), "{shape:?}: {}", inst.duration);
            // Ergens rond de 6 seconden is er nog licht (binnen één animatie).
            let busy = (0..40).any(|k| lit_at(&inst, 6.0 + inst.cycle * k as f64 / 40.0) > 0);
            assert!(busy, "{shape:?} is na 6 s al uit");
            assert!(!inst.alive(inst.duration + 0.01));
            assert_eq!(lit_at(&inst, inst.duration + 0.01), 0, "{shape:?} blijft branden");
        }
    }

    #[test]
    fn a_long_equalizer_stays_up_without_dropping_out() {
        let fx = LightFx { length: 10.0, ..LightFx::new(Shape::Equalizer, Rgb::GREEN) };
        let inst = Instance::new(fx, (3.0, 3.0), 0.0, 1.0, 3, 0);
        assert!((inst.duration - 10.0).abs() < 1e-6);
        let mut t = 1.5;
        while t < 8.5 {
            assert!(lit_at(&inst, t) >= 8, "equalizer zakt in op {t:.2} s");
            t += 0.05;
        }
    }

    #[test]
    fn repeating_shapes_end_on_a_whole_animation() {
        let fx = LightFx { length: 10.0, ..LightFx::new(Shape::Ripple, Rgb::BLUE) };
        let reps = fx.duration() / fx.cycle();
        assert!((reps - reps.round()).abs() < 1e-9 && reps >= 10.0, "{reps}");
        // Elke herhaling begint opnieuw bij de pad.
        let inst = Instance::new(fx, (3.0, 3.0), 0.0, 1.0, 3, 0);
        assert!(!inst.sample(3.0, 3.0, inst.cycle * 4.02).is_off());
    }

    #[test]
    fn pressing_a_long_effect_again_extends_it() {
        let fx = LightFx { length: 6.0, ..LightFx::new(Shape::Plasma, Rgb::RED) };
        let mut inst = Instance::new(fx, (3.0, 3.0), 0.0, 1.0, 3, 0);
        let mid = lit_at(&inst, 5.0);
        inst.extend(5.0);
        assert!(inst.alive(10.5));
        // Geen hapering: op hetzelfde moment ziet het er hetzelfde uit.
        assert_eq!(lit_at(&inst, 5.0), mid);
        assert!(lit_at(&inst, 8.0) > 0);
    }

    #[test]
    fn short_effects_are_unchanged() {
        let fx = LightFx::new(Shape::Equalizer, Rgb::GREEN);
        assert!(!fx.is_long());
        assert_eq!(fx.duration(), fx.cycle());
        let fx = LightFx { length: 0.5, ..fx };
        assert!(!fx.is_long(), "korter dan één animatie = gewoon");
    }

    #[test]
    fn neon_is_saturated_with_a_white_core() {
        let (c, v) = neon(Rgb::new(200, 60, 120), 1.0);
        assert!(v > 0.99);
        assert!(c.r > 240 && c.g > 60 && c.b > 120, "witte kern: {c:?}");
        let (c, v) = neon(Rgb::new(200, 60, 120), 0.3);
        assert!(v > 0.45, "bredere gloed: {v}");
        assert!(c.g < 10, "volle verzadiging: {c:?}");
        let (c, _) = neon(Rgb::new(128, 128, 128), 0.5);
        assert!(c.b > c.r, "grijs wordt koel neonwit: {c:?}");
    }

    #[test]
    fn hue_roundtrip() {
        for h in [0.0, 0.2, 0.5, 0.8] {
            assert!((hue_of(Rgb::hsv(h, 1.0, 1.0)) - h).abs() < 0.01);
        }
    }

    #[test]
    fn old_effects_load_with_designer_fields_off() {
        let old = r#"{"shape":"Ripple","palette":"Solid","color":{"r":255,"g":0,"b":0},"color2":{"r":255,"g":255,"b":255},"direction":"Auto","speed":1.0,"size":1.0,"brightness":1.0,"length":0.0,"neon":false}"#;
        let fx: LightFx = serde_json::from_str(old).unwrap();
        assert_eq!(fx.delay, 0.0);
        assert_eq!(fx.saturation, 1.0);
        assert_eq!(fx.color_speed, 1.0);
        assert_eq!(fx.stops.n, 0);
        // Zonder ontwerper-instellingen ziet het effect er precies hetzelfde uit.
        let plain = LightFx::new(Shape::Ripple, Rgb::RED);
        let a = Instance::new(fx, (3.0, 3.0), 0.0, 1.0, 7, 0);
        let b = Instance::new(plain, (3.0, 3.0), 0.0, 1.0, 7, 0);
        assert_eq!(a.sample(4.0, 3.0, 0.2), b.sample(4.0, 3.0, 0.2));
    }

    #[test]
    fn delay_waits_and_fade_in_starts_dark() {
        let fx = LightFx { delay: 1.0, ..LightFx::new(Shape::Glow, Rgb::WHITE) };
        let i = Instance::new(fx, (3.0, 3.0), 0.0, 1.0, 1, 0);
        assert!(i.alive(0.5), "tijdens het wachten is het effect er al");
        assert!(i.sample(3.0, 3.0, 0.5).is_off(), "maar nog donker");
        assert!(!i.sample(3.0, 3.0, 1.05).is_off(), "daarna gaat het aan");
        let fx = LightFx { fade_in: 2.0, length: 4.0, ..LightFx::new(Shape::Hold, Rgb::WHITE) };
        let i = Instance::new(fx, (3.0, 3.0), 0.0, 1.0, 1, 0);
        let early = i.sample(3.0, 3.0, 0.1).r;
        let later = i.sample(3.0, 3.0, 1.9).r;
        assert!(early < later, "opkomen: {early} < {later}");
        assert!(fx.duration() >= 2.0);
    }

    #[test]
    fn own_color_list_blends_and_cycles() {
        let s = Stops::from_slice(&[Rgb::RED, Rgb::GREEN, Rgb::BLUE]);
        assert_eq!(s.sample(0.0, false), Rgb::RED);
        assert_eq!(s.sample(0.5, false), Rgb::GREEN);
        assert_eq!(s.sample(1.0, false), Rgb::BLUE);
        assert_eq!(s.sample(0.2, true), Rgb::RED, "hard = vlakken");
        let mid = s.sample(0.25, false);
        assert!(mid.r > 100 && mid.g > 100, "zacht overlopen: {mid:?}");
        // Elke druk de volgende kleur.
        let fx = LightFx { palette: Palette::MultiCycle, stops: s, ..LightFx::new(Shape::Hold, Rgb::WHITE) };
        let cols: Vec<Rgb> = (0..4).map(|n| Instance::new(fx, (3.0, 3.0), 0.0, 1.0, 1, n).sample(3.0, 3.0, 0.1)).collect();
        assert!(cols[0].r > cols[0].g && cols[1].g > cols[1].r && cols[2].b > cols[2].r, "{cols:?}");
        assert_eq!(cols[3], cols[0]);
        let mut s = Stops::from_slice(&[Rgb::RED, Rgb::GREEN, Rgb::BLUE]);
        s.remove(0);
        assert_eq!(s.as_slice(), &[Rgb::GREEN, Rgb::BLUE]);
        for _ in 0..40 {
            s.push(Rgb::WHITE);
        }
        assert_eq!(s.n as usize, MAX_STOPS);
    }

    #[test]
    fn saturation_zero_is_grey() {
        let fx = LightFx { saturation: 0.0, ..LightFx::new(Shape::Hold, Rgb::new(255, 0, 0)) };
        let c = Instance::new(fx, (3.0, 3.0), 0.0, 1.0, 1, 0).sample(3.0, 3.0, 0.1);
        assert!(c.r == c.g && c.g == c.b && c.r > 0, "{c:?}");
    }
}
