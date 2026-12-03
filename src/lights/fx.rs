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
    pub const ALL: [Shape; 36] = [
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
        }
    }

    pub fn group(self) -> ShapeGroup {
        use Shape::*;
        match self {
            Glow | Pulse | Hold => ShapeGroup::Pad,
            Ripple | Rings | Burst | Implode | Square | Diamond => ShapeGroup::Rings,
            Plus | XCross | Star | Row | Column | Laser | Comet => ShapeGroup::Lines,
            Sweep | Split | Wipe => ShapeGroup::Sweeps,
            Rain | Sparkle | Confetti | Fireworks | Meteors => ShapeGroup::Particles,
            Radar | Spiral | Snake | Border => ShapeGroup::Motion,
            Flash | Strobe | Checker | Fill | Tunnel | Equalizer | Scanner | Plasma => ShapeGroup::Full,
        }
    }

    /// Does the direction setting change anything?
    pub fn uses_direction(self) -> bool {
        use Shape::*;
        matches!(self, Laser | Comet | Sweep | Split | Wipe | Rain | Meteors | Scanner | Fill)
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
        }
    }

    /// Direction that "Automatic" means for this shape.
    fn auto_dir(self, origin: (f32, f32)) -> (f32, f32) {
        match self {
            Shape::Rain | Shape::Scanner => (0.0, 1.0),
            Shape::Fill => (0.0, -1.0),
            _ => {
                // From the pad towards its mirror image across the grid:
                // top right → bottom left, right edge → left, and so on.
                let v = (7.0 - 2.0 * origin.0, 7.0 - 2.0 * origin.1);
                let len = (v.0 * v.0 + v.1 * v.1).sqrt();
                if len < 0.5 { (1.0, 0.0) } else { (v.0 / len, v.1 / len) }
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
}

impl Palette {
    pub const ALL: [Palette; 6] = [Palette::Solid, Palette::Gradient, Palette::Rainbow, Palette::RainbowFlow, Palette::Random, Palette::Cycle];

    pub fn name(self) -> &'static str {
        match self {
            Palette::Solid => "Eén kleur",
            Palette::Gradient => "Verloop",
            Palette::Rainbow => "Regenboog",
            Palette::RainbowFlow => "Regenboog (stromend)",
            Palette::Random => "Willekeurig per druk",
            Palette::Cycle => "Volgende kleur per druk",
        }
    }

    pub fn uses_second_color(self) -> bool {
        self == Palette::Gradient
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
}

impl Direction {
    pub const ALL: [Direction; 9] = [
        Direction::Auto,
        Direction::Up,
        Direction::Down,
        Direction::Left,
        Direction::Right,
        Direction::UpLeft,
        Direction::UpRight,
        Direction::DownLeft,
        Direction::DownRight,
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
        }
    }

    /// Unit vector in grid coordinates (x = column to the right, y = row downwards).
    pub fn vector(self, shape: Shape, origin: (f32, f32)) -> (f32, f32) {
        const D: f32 = std::f32::consts::FRAC_1_SQRT_2;
        match self {
            Direction::Auto => shape.auto_dir(origin),
            Direction::Up => (0.0, -1.0),
            Direction::Down => (0.0, 1.0),
            Direction::Left => (-1.0, 0.0),
            Direction::Right => (1.0, 0.0),
            Direction::UpLeft => (-D, -D),
            Direction::UpRight => (D, -D),
            Direction::DownLeft => (-D, D),
            Direction::DownRight => (D, D),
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
        }
    }
}

impl LightFx {
    pub fn new(shape: Shape, color: Rgb) -> Self {
        Self { shape, color, ..Default::default() }
    }

    pub fn duration(&self) -> f64 {
        self.shape.base_duration() / self.speed.clamp(0.2, 5.0) as f64
    }

    /// Short description, e.g. "Sweep · Regenboog · ↙".
    pub fn summary(&self) -> String {
        let mut s = format!("{} · {}", self.shape.name(), self.palette.name());
        if self.shape.uses_direction() && self.direction != Direction::Auto {
            s.push_str(" · ");
            s.push_str(self.direction.arrow());
        }
        s
    }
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

/// Rise at the start and fall at the end (0..1 over the lifetime).
fn envelope(a: f32, rise: f32, fall: f32) -> f32 {
    let up = if rise > 0.0 { smooth(a / rise) } else { 1.0 };
    let down = if fall > 0.0 { smooth((1.0 - a) / fall) } else { 1.0 };
    up.min(down)
}

/// Grid corners, used to project directional effects.
const CORNERS: [(f32, f32); 4] = [(0.0, 0.0), (7.0, 0.0), (0.0, 7.0), (7.0, 7.0)];

/// A running effect.
#[derive(Clone, Debug)]
pub struct Instance {
    pub fx: LightFx,
    pub origin: (f32, f32),
    pub dir: (f32, f32),
    pub start: f64,
    pub duration: f64,
    pub intensity: f32,
    pub seed: u64,
    /// Number of the press (for "next colour per press").
    pub n: u32,
    /// Random hue for "random per press".
    pub random_hue: f32,
}

impl Instance {
    pub fn new(fx: LightFx, origin: (f32, f32), start: f64, intensity: f32, seed: u64, n: u32) -> Self {
        let dir = fx.direction.vector(fx.shape, origin);
        Self {
            fx,
            origin,
            dir,
            start,
            duration: fx.duration(),
            intensity: intensity.clamp(0.0, 1.5),
            seed,
            n,
            random_hue: Rng::new(seed ^ 0xC0FFEE).float(),
        }
    }

    pub fn alive(&self, now: f64) -> bool {
        now - self.start < self.duration
    }

    /// Colour of this effect at grid position (column, row from the top).
    pub fn sample(&self, col: f32, row: f32, now: f64) -> Rgb {
        let a = ((now - self.start) / self.duration) as f32;
        if !(0.0..1.0).contains(&a) {
            return Rgb::BLACK;
        }
        let (v, u) = self.shape_value(col, row, a);
        let v = v * self.intensity * self.fx.brightness.clamp(0.0, 1.0);
        if v <= 0.004 {
            return Rgb::BLACK;
        }
        self.color_at(u, a).scale(v.min(1.0))
    }

    fn color_at(&self, u: f32, a: f32) -> Rgb {
        let fx = &self.fx;
        match fx.palette {
            Palette::Solid => fx.color,
            Palette::Gradient => fx.color.lerp(fx.color2, u),
            Palette::Rainbow => Rgb::hsv(hue_of(fx.color) + u, 1.0, 1.0),
            Palette::RainbowFlow => Rgb::hsv(hue_of(fx.color) + u - a * 1.2, 1.0, 1.0),
            Palette::Random => Rgb::hsv(self.random_hue + u * 0.15, 0.95, 1.0),
            Palette::Cycle => Rgb::hsv(hue_of(fx.color) + self.n as f32 * 0.137, 0.95, 1.0),
        }
    }

    /// (brightness 0..1, colour position 0..1) for one grid cell.
    fn shape_value(&self, col: f32, row: f32, a: f32) -> (f32, f32) {
        let (ox, oy) = self.origin;
        let dx = col - ox;
        let dy = row - oy;
        let d = (dx * dx + dy * dy).sqrt();
        let fade = 1.0 - a;
        let s = self.fx.size.clamp(0.3, 4.0);
        let w = 0.5 * s;
        let (ux, uy) = self.dir;
        // Projection along the direction (p) and across it (q).
        let p = dx * ux + dy * uy;
        let q = -dx * uy + dy * ux;
        let proj = |x: f32, y: f32| (x - ox) * ux + (y - oy) * uy;
        let pmax = CORNERS.iter().map(|c| proj(c.0, c.1)).fold(f32::MIN, f32::max);
        let pmin = CORNERS.iter().map(|c| proj(c.0, c.1)).fold(f32::MAX, f32::min);
        let span = (pmax - pmin).max(1.0);
        let base_t = a * self.fx.shape.base_duration() as f32;
        let core = |d: f32| -> f32 {
            let rc = 0.5 + (s - 1.0).max(0.0) * 0.6;
            if d < rc { 1.0 } else { gauss(d - rc, 0.9 * s) * 0.55 }
        };
        let line = |on: bool, along: f32, reach: f32| -> f32 {
            if on && along <= reach { fade * (0.35 + 0.65 * (-(reach - along) / 3.0).exp()) } else { 0.0 }
        };
        use Shape::*;
        match self.fx.shape {
            Glow => (core(d) * fade.powf(1.5), d / 6.0),
            Pulse => {
                let blink = 0.5 + 0.5 * (a * 3.0 * TAU).cos();
                (core(d) * blink * (1.0 - a * 0.4), d / 6.0)
            }
            Hold => (core(d) * if a < 0.7 { 1.0 } else { (1.0 - a) / 0.3 }, d / 6.0),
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
                let delay = hash(self.seed, lane, 1) * 0.45;
                if a < delay {
                    return (0.0, 0.0);
                }
                let k = (a - delay) / (1.0 - delay);
                let head = pmin - 1.0 + k * (span + 4.0) * (0.85 + 0.3 * hash(self.seed, lane, 2));
                let len = 2.5;
                let v = if p <= head && p >= head - len { 1.0 - (head - p) / len } else { 0.0 };
                (v, ((p - pmin) / span).clamp(0.0, 1.0))
            }
            Sparkle => {
                let (ci, ri) = (col as i32, row as i32);
                let near = (-(d * d) / (3.0 * s * s)).exp();
                let phase = hash(self.seed, ci, ri);
                let freq = 3.0 + hash(self.seed, ci + 17, ri) * 5.0;
                let tw = ((a * freq + phase) * TAU).sin().max(0.0);
                let on = hash(self.seed, ci, ri + 31) < 0.55;
                (if on { tw * near * fade } else { 0.0 }, hash(self.seed, ci + 5, ri + 7))
            }
            Confetti => {
                let (ci, ri) = (col as i32, row as i32);
                let density = 0.35 + 0.15 * s;
                if hash(self.seed, ci, ri + 3) > density {
                    return (0.0, 0.0);
                }
                let t0 = hash(self.seed, ci, ri) * 0.75;
                let local = (a - t0) / 0.25;
                let v = if (0.0..1.0).contains(&local) { (1.0 - local).powf(1.5) } else { 0.0 };
                (v, hash(self.seed, ci + 9, ri + 1))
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
                    if d < r && hash(self.seed, col as i32, row as i32) < 0.35 {
                        let tw = ((b * 9.0 + hash(self.seed, row as i32, col as i32)) * TAU).sin().max(0.0);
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
                    let off = (hash(self.seed, k, 11) - 0.5) * 8.0;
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
                let beam = a * TAU * 1.25;
                let diff = (beam - theta).rem_euclid(TAU);
                let mut v = (-diff * 1.6 / s).exp();
                if d < 0.5 {
                    v = 1.0;
                }
                if d > 9.0 {
                    v = 0.0;
                }
                (v * envelope(a, 0.08, 0.25), d / 9.0)
            }
            Spiral => {
                let theta = dy.atan2(dx);
                let arms = (1.0 + s).round();
                let phase = theta * arms + d * 0.9 - a * TAU * 2.0;
                let v = (phase.cos() * 0.5 + 0.5).powf(4.0);
                let reach = a * 14.0;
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
                let head = a * 42.0;
                let len = 8.0 * s;
                let mut v = 0.0f32;
                for lap in 0..2 {
                    let x = head - (di + lap as f32 * 28.0);
                    if (0.0..=len).contains(&x) {
                        v = v.max(1.0 - x / len);
                    }
                }
                (v * envelope(a, 0.0, 0.15), per(c, r) / 28.0)
            }
            Flash => {
                let base = if a < 0.12 { 1.0 } else { (1.0 - (a - 0.12) / 0.88).powi(2) };
                (base * (0.55 + 0.45 * (-(d * d) / 12.0).exp()), d / 10.0)
            }
            Strobe => {
                let count = 3.0 + s * 2.0;
                let on = (a * count).fract() < 0.45;
                (if on { 1.0 - a * 0.3 } else { 0.0 }, d / 10.0)
            }
            Checker => {
                let k = (a * 6.0).floor() as i32;
                let parity = (col as i32 + row as i32) % 2;
                (if parity == k % 2 { fade.powf(0.5) } else { 0.0 }, parity as f32 * 0.5)
            }
            Fill => {
                let x = (p - pmin) / span;
                ((PI * a).sin().powf(1.5), x)
            }
            Tunnel => {
                let dcc = (col - 3.5).abs().max((row - 3.5).abs());
                let phase = (dcc * 0.5 / s - a * 3.0).rem_euclid(1.0);
                let v = if phase < 0.4 { 1.0 - phase / 0.4 } else { 0.0 };
                (v * envelope(a, 0.1, 0.3), dcc / 3.5)
            }
            Equalizer => {
                let c = col as i32;
                let f = 5.0 + hash(self.seed, c, 3) * 7.0;
                let ph = hash(self.seed, c, 4) * TAU;
                let h = 8.0 * (0.12 + 0.88 * (0.5 + 0.5 * (base_t * f + ph).sin()).powf(1.3));
                let env = (PI * a).sin().powf(0.5);
                let height = 7.0 - row;
                (if height < h * env { 1.0 } else { 0.0 }, height / 7.0)
            }
            Scanner => {
                let horizontal = ux.abs() > uy.abs();
                let (coord, forward) = if horizontal { (col, ux > 0.0) } else { (row, uy > 0.0) };
                let ph = (a * 2.0).fract();
                let tri = 1.0 - ((ph * 2.0) - 1.0).abs();
                let pos = if forward { tri * 7.0 } else { 7.0 - tri * 7.0 };
                (gauss(coord - pos, 0.6 * s) * envelope(a, 0.05, 0.15), coord / 7.0)
            }
            Plasma => {
                let t = base_t;
                let (cx, cy) = (col - 3.5, row - 3.5);
                let vv = (col * 0.7 + t * 2.1).sin()
                    + (row * 0.6 - t * 1.7).sin()
                    + ((col + row) * 0.45 + t * 1.3).sin()
                    + ((cx * cx + cy * cy).sqrt() * 0.9 / s - t * 2.0).sin();
                let env = envelope(a, 0.15, 0.3);
                (env * (0.55 + 0.45 * vv / 4.0), vv / 8.0 + 0.5)
            }
        }
    }
}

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

    #[test]
    fn hue_roundtrip() {
        for h in [0.0, 0.2, 0.5, 0.8] {
            assert!((hue_of(Rgb::hsv(h, 1.0, 1.0)) - h).abs() < 0.01);
        }
    }
}
