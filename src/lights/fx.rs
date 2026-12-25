//! Parametric light effects. An effect is a combination of:
//! shape (what moves) × colour mode × direction × speed × size × brightness.
//! Every pad in the grid can get its own effect (or several stacked as layers).

use super::pattern::{self, Code};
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
    // Added in v5: één knop
    Dot,
    Blink,
    Breathe,
    Crosshair,
    Frame,
    // Figuren (plaatjes op de hele grid)
    Smiley,
    MusicNote,
    Check,
    Crown,
    Sun,
    Moon,
    Flower,
    Arrow,
    // Cijfers en letters
    Countdown,
    Counter,
    Letter,
    // Beweging
    Clock,
    Spinner,
    Propeller,
    Spotlight,
    Typewriter,
    Heartbeat,
    // Deeltjes
    Starfield,
    Snow,
    Bubbles,
    Noise,
    // Grid
    Curtain,
    Stack,
    Stripes,
    IncomingPlus,
    CrossIn,
    CenterSweep,
    CornerSweep,
    CornerReturn,
    Accordion,
    Zipper,
    Hourglass,
    Ricochet,
    TileCascade,
    /// Armen met een witte kop en een staart lopen vanaf de randen over de rij en kolom van de
    /// pad naar de pad toe; daarna dooft het kruis uit (zoals xenogenesis, opname 6 december).
    ArmsIn,
    /// Een van de vele patronen uit `pattern` (zie `LightFx::pattern`). Niet in `ALL`: je kiest ze bij
    /// de presets.
    Pattern,
    /// Zelf getekend (zie `LightFx::drawing`). Staat niet in `ALL`: je kiest hem via de teken-editor.
    Drawing,
    /// Randlicht als lichtlaag: een randlook (`LightFx::edge_anim`) op de bovenrij, de
    /// rechterkolom en het logo, gestart door een druk op de pad. Niet in `ALL`: je kiest hem bij
    /// de randpresets.
    Edge,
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
    Figures,
    Text,
}

impl ShapeGroup {
    pub const ALL: [ShapeGroup; 9] =
        [ShapeGroup::Pad, ShapeGroup::Rings, ShapeGroup::Lines, ShapeGroup::Sweeps, ShapeGroup::Particles, ShapeGroup::Motion, ShapeGroup::Full, ShapeGroup::Figures, ShapeGroup::Text];

    pub fn name(self) -> &'static str {
        match self {
            ShapeGroup::Pad => t!("Op de pad", "On the pad"),
            ShapeGroup::Rings => t!("Ringen", "Rings"),
            ShapeGroup::Lines => t!("Lijnen", "Lines"),
            ShapeGroup::Sweeps => "Sweeps",
            ShapeGroup::Particles => t!("Deeltjes", "Particles"),
            ShapeGroup::Motion => t!("Beweging", "Motion"),
            ShapeGroup::Full => t!("Hele grid", "Full grid"),
            ShapeGroup::Figures => t!("Figuren", "Shapes"),
            ShapeGroup::Text => t!("Cijfers en letters", "Numbers and letters"),
        }
    }
}

impl Shape {
    pub const ALL: [Shape; 92] = [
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
        Shape::Dot,
        Shape::Blink,
        Shape::Breathe,
        Shape::Crosshair,
        Shape::Frame,
        Shape::Smiley,
        Shape::MusicNote,
        Shape::Check,
        Shape::Crown,
        Shape::Sun,
        Shape::Moon,
        Shape::Flower,
        Shape::Arrow,
        Shape::Countdown,
        Shape::Counter,
        Shape::Letter,
        Shape::Clock,
        Shape::Spinner,
        Shape::Propeller,
        Shape::Spotlight,
        Shape::Typewriter,
        Shape::Heartbeat,
        Shape::Starfield,
        Shape::Snow,
        Shape::Bubbles,
        Shape::Noise,
        Shape::Curtain,
        Shape::Stack,
        Shape::Stripes,
        Shape::IncomingPlus,
        Shape::CrossIn,
        Shape::CenterSweep,
        Shape::CornerSweep,
        Shape::CornerReturn,
        Shape::Accordion,
        Shape::Zipper,
        Shape::Hourglass,
        Shape::Ricochet,
        Shape::TileCascade,
        Shape::ArmsIn,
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
            Shape::IncomingPlus => "Inkomende plus",
            Shape::CrossIn => "Kruis naar de pad",
            Shape::CenterSweep => "Sweep naar het midden",
            Shape::CornerSweep => "Sweep naar hoek",
            Shape::CornerReturn => "Sweep vanaf hoek",
            Shape::Accordion => "Accordeon",
            Shape::Zipper => "Ritssluiting",
            Shape::Hourglass => "Zandloper",
            Shape::Ricochet => "Stuiterstraal",
            Shape::TileCascade => "Tegelcascade",
            Shape::ArmsIn => "Armen naar de pad",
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
            Shape::Dot => "Stip",
            Shape::Blink => "Knipperen",
            Shape::Breathe => "Ademen",
            Shape::Crosshair => "Vizier",
            Shape::Frame => "Kader",
            Shape::Smiley => "Smiley",
            Shape::MusicNote => "Muzieknoot",
            Shape::Check => "Vinkje",
            Shape::Crown => "Kroon",
            Shape::Sun => "Zon",
            Shape::Moon => "Maan",
            Shape::Flower => "Bloem",
            Shape::Arrow => "Pijl",
            Shape::Countdown => "Aftellen",
            Shape::Counter => "Teller",
            Shape::Letter => "Letters",
            Shape::Clock => "Klok",
            Shape::Spinner => "Laden",
            Shape::Propeller => "Propeller",
            Shape::Spotlight => "Spot",
            Shape::Typewriter => "Typemachine",
            Shape::Heartbeat => "Hartslag",
            Shape::Starfield => "Sterrenveld",
            Shape::Snow => "Sneeuwvlokken",
            Shape::Bubbles => "Zeepbellen",
            Shape::Noise => "Ruis",
            Shape::Curtain => "Gordijn",
            Shape::Stack => "Stapelen",
            Shape::Stripes => "Strepen",
            Shape::Pattern => "Patroon",
            Shape::Drawing => "Tekening",
            Shape::Edge => "Randlicht",
        }
    }

    pub fn group(self) -> ShapeGroup {
        use Shape::*;
        match self {
            Glow | Pulse | Hold | Dot | Blink | Breathe => ShapeGroup::Pad,
            Ripple | Rings | Burst | Implode | Square | Diamond | Corners | Echo | Frame => ShapeGroup::Rings,
            Plus | XCross | Star | Row | Column | Laser | Comet | Lightning | Crosshair | IncomingPlus | CrossIn | Zipper => ShapeGroup::Lines,
            CenterSweep | ArmsIn => ShapeGroup::Sweeps,
            Sweep | Split | Wipe | Zigzag | Waves | Helix | Shutter | Curtain | Stripes | CornerSweep | CornerReturn | Accordion | Hourglass | TileCascade => ShapeGroup::Sweeps,
            Rain | Sparkle | Confetti | Fireworks | Meteors | Fountain | Matrix | Starfield | Snow | Bubbles | Noise => ShapeGroup::Particles,
            Radar | Spiral | Snake | Border | Pinwheel | Bounce | Orbit | Clock | Spinner | Propeller | Spotlight | Typewriter | Heartbeat | Ricochet => ShapeGroup::Motion,
            Flash | Strobe | Checker | Fill | Tunnel | Equalizer | Scanner | Plasma | Heart | Glitch | Fire | Dissolve | Stack => ShapeGroup::Full,
            Smiley | MusicNote | Check | Crown | Sun | Moon | Flower | Arrow | Pattern | Drawing | Edge => ShapeGroup::Figures,
            Countdown | Counter | Letter => ShapeGroup::Text,
        }
    }

    /// Does the direction setting change anything?
    pub fn uses_direction(self) -> bool {
        use Shape::*;
        matches!(
            self,
            Laser | Comet | Sweep | Split | Wipe | Rain | Meteors | Scanner | Fill | Zigzag | Waves | Bounce | Helix | Arrow | Stripes | IncomingPlus | CornerSweep | CornerReturn | Ricochet
        )
    }

    /// Hoe deze vorm doorgaat in een lang effect.
    pub fn sustain(self) -> Sustain {
        use Shape::*;
        match self {
            Glow | Pulse | Hold | Sparkle | Spiral | Strobe | Checker | Glitch | Flash | Shutter | Dot | Blink | Breathe | Crosshair | Curtain | Edge => Sustain::Hold(0.0),
            Echo => Sustain::Hold(0.1),
            Frame | Smiley | MusicNote | Check | Crown | Sun | Moon | Flower => Sustain::Hold(0.3),
            Heart => Sustain::Hold(0.4),
            Radar | Border | Tunnel | Equalizer | Scanner | Plasma | Pinwheel | Waves | Orbit | Fire | Helix | Fill | Clock | Spinner | Propeller | Spotlight | Noise | Stripes => Sustain::Hold(0.5),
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
            Dot => 0.6,
            Blink => 1.0,
            Breathe => 2.0,
            Crosshair => 0.7,
            Frame => 0.8,
            Smiley | MusicNote | Check | Crown | Sun | Moon | Flower => 1.2,
            Arrow => 1.2,
            Countdown => 2.4,
            Counter | Letter => 0.9,
            Clock => 2.0,
            Spinner => 1.2,
            Propeller => 1.6,
            Spotlight => 3.0,
            Typewriter => 2.4,
            Heartbeat => 1.4,
            Starfield => 1.6,
            Snow => 3.0,
            Bubbles => 2.4,
            Noise => 0.9,
            Curtain => 1.2,
            Stack => 3.0,
            Stripes => 1.6,
            IncomingPlus | CrossIn => 0.8,
            CenterSweep => 0.52,
            ArmsIn => 0.75,
            CornerSweep | CornerReturn | Accordion | Zipper | Hourglass | TileCascade => 1.0,
            Ricochet => 1.4,
            // De echte duur komt uit het patroon of de tekening (`LightFx::cycle`).
            Pattern => 1.2,
            Drawing => 1.0,
            // Randlicht loopt door; één keer = twee seconden.
            Edge => 2.0,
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
            Palette::Solid => t!("Eén kleur", "One colour"),
            Palette::Gradient => t!("Verloop (2 kleuren)", "Gradient (2 colours)"),
            Palette::Rainbow => t!("Regenboog", "Rainbow"),
            Palette::RainbowFlow => t!("Regenboog (stromend)", "Rainbow (flowing)"),
            Palette::Random => t!("Willekeurig per druk", "Random per press"),
            Palette::Cycle => t!("Volgende kleur per druk", "Next colour per press"),
            Palette::Multi => t!("Verloop (meer kleuren)", "Gradient (more colours)"),
            Palette::MultiFlow => t!("Meer kleuren, stromend", "More colours, flowing"),
            Palette::MultiFade => t!("Meer kleuren, na elkaar", "More colours, in turn"),
            Palette::MultiCycle => t!("Meer kleuren, één per druk", "More colours, one per press"),
        }
    }

    /// Korte uitleg voor de kleurkeuze.
    pub fn help(self) -> &'static str {
        match self {
            Palette::Solid => t!("Het hele effect in één kleur", "The whole effect in one colour"),
            Palette::Gradient => t!("Van de ene kleur naar de andere, over het effect", "From one colour to the other, across the effect"),
            Palette::Rainbow => t!("Alle kleuren van de regenboog over het effect", "Every colour of the rainbow across the effect"),
            Palette::RainbowFlow => t!("Regenboog die blijft stromen", "A rainbow that keeps flowing"),
            Palette::Random => t!("Elke druk een willekeurige kleur", "A random colour on every press"),
            Palette::Cycle => t!("Elke druk de volgende kleur van de regenboog", "The next colour of the rainbow on every press"),
            Palette::Multi => t!("Verloop over al je kleuren (kies ze hieronder, tot 16)", "Gradient across all your colours (pick them below, up to 16)"),
            Palette::MultiFlow => t!("Je kleuren stromen over het effect", "Your colours flow across the effect"),
            Palette::MultiFade => t!("Het effect gaat in de tijd van kleur naar kleur", "The effect moves from colour to colour over time"),
            Palette::MultiCycle => t!("Elke druk de volgende kleur uit je lijst", "The next colour from your list on every press"),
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
    /// Blijven tot de volgende: 0 = uit, 1..=8 = groep. Het licht blijft doorgaan tot een pad met
    /// een effect in dezelfde groep wordt ingedrukt; die neemt het dan over.
    pub latch: u8,
    /// Welk patroon (`pattern::Code`, alleen voor de vorm Patroon).
    #[serde(skip_serializing_if = "is_zero_u32")]
    pub pattern: u32,
    /// Nummer van de eigen tekening (alleen voor de vorm Tekening; 0 = geen).
    pub drawing: u32,
    /// Overschrijf de kleuren van brandende cellen in het 8×8-beeld van deze laag.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub drawing_grid_color: Option<Rgb>,
    /// Overschrijf de kleur van brandende randknoppen en het logo van deze laag.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub drawing_edge_color: Option<Rgb>,
    /// Tekening opnieuw kleuren met het kleurenpalet van de laag (verloop, regenboog, lijst…);
    /// de getekende vormen en helderheid blijven.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub drawing_recolor: bool,
    /// Vast middelpunt: 0 = de ingedrukte pad, 1..=64 = pad (rij vanaf boven × 8 + kolom) + 1.
    /// Het effect blijft hetzelfde, maar start altijd vanaf die pad.
    #[serde(skip_serializing_if = "is_zero_u8")]
    pub anchor: u8,
    /// Animatie van de vorm Randlicht.
    pub edge_anim: super::edge::EdgeAnim,
    /// Zwakste stand van de vorm Randlicht (0..1).
    pub edge_low: f32,
    /// Dit effect loopt door over de randknoppen (boven, rechts en het logo), zoals het over de
    /// pads loopt: een regenboog van linksonder naar rechtsboven gaat zo verder op de rand.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub spill: bool,
    /// Stilstaan: bij een licht dat blijft (tot de volgende pad of een aantal seconden) loopt de
    /// animatie tot dit punt (0..1 van één doorloop) en blijft dan op volle kleur staan, tot het
    /// licht uitdooft. 0 = uit (de animatie loopt door of herhaalt).
    #[serde(skip_serializing_if = "is_zero_f32")]
    pub freeze: f32,
    /// Blijven zolang de pad ingedrukt blijft (minstens één doorloop); bij loslaten dooft hij uit.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub held: bool,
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
            latch: 0,
            pattern: 0,
            drawing: 0,
            drawing_grid_color: None,
            drawing_edge_color: None,
            drawing_recolor: false,
            anchor: 0,
            edge_anim: super::edge::EdgeAnim::Steady,
            edge_low: 0.08,
            spill: false,
            freeze: 0.0,
            held: false,
        }
    }
}

/// Langste instelbare duur (s).
pub const MAX_LENGTH: f32 = 60.0;
/// Aantal groepen voor "blijven tot de volgende".
pub const LATCH_GROUPS: u8 = 8;

fn is_zero_f32(v: &f32) -> bool {
    *v == 0.0
}

fn is_zero_u32(v: &u32) -> bool {
    *v == 0
}

fn is_zero_u8(v: &u8) -> bool {
    *v == 0
}
/// Langste wachttijd en in-/uitfaden (s).
pub const MAX_TIMING: f32 = 10.0;

impl LightFx {
    /// Laat deze laag de randknoppen (bovenrij, rechterkolom, logo) branden?
    pub fn lights_edges(&self) -> bool {
        self.shape == Shape::Edge || self.spill || (self.shape == Shape::Drawing && super::drawing::get(self.drawing).is_some_and(|d| d.may_light_edges()))
    }

    pub fn new(shape: Shape, color: Rgb) -> Self {
        Self { shape, color, ..Default::default() }
    }

    /// Eén keer de animatie (s).
    pub fn cycle(&self) -> f64 {
        let base = match self.shape {
            Shape::Drawing => super::drawing::get(self.drawing).map(|d| d.length()).unwrap_or(0.5),
            Shape::Pattern => Code::unpack(self.pattern).seconds(),
            s => s.base_duration(),
        };
        base / self.speed.clamp(0.2, 5.0) as f64
    }

    /// Hoe deze laag doorgaat in een lang effect.
    pub fn sustain(&self) -> Sustain {
        if self.shape == Shape::Pattern && Code::unpack(self.pattern).loops() { Sustain::Hold(0.5) } else { self.shape.sustain() }
    }

    /// De naam van de vorm; bij een patroon welk patroon het is.
    pub fn shape_name(&self) -> &'static str {
        if self.shape == Shape::Pattern { pattern::kind_name(self.pattern as u8) } else { self.shape.name() }
    }

    /// Een effect met een eigen tekening.
    pub fn drawn(id: u32) -> Self {
        Self { shape: Shape::Drawing, drawing: id, color: Rgb::WHITE, ..Default::default() }
    }

    /// Een randlook als lichtlaag van een pad. Een getekende randanimatie wordt een tekening-laag
    /// (die laat de rand al branden), met de eigen kleur op de rand.
    pub fn edge(look: &super::edge::EdgeLook) -> Self {
        use super::edge::EdgeAnim;
        if look.anim == EdgeAnim::Drawn {
            let base = Self { speed: look.speed.clamp(0.25, 4.0), brightness: look.brightness.clamp(0.1, 1.0), drawing_edge_color: look.tint, ..Self::drawn(look.drawing) };
            if look.recolor {
                // Eigen kleurenlijst over de rand: als palet van de tekening.
                return Self { drawing_recolor: true, drawing_edge_color: None, palette: Palette::Multi, stops: look.stops, hard: look.hard, color: look.stops.colors[0], ..base };
            }
            return base;
        }
        let first = look.stops.as_slice().first().copied().unwrap_or(Rgb::WHITE);
        Self {
            shape: Shape::Edge,
            edge_anim: look.anim,
            edge_low: look.low,
            color: first,
            stops: look.stops,
            hard: look.hard,
            speed: look.speed.clamp(0.25, 4.0),
            brightness: look.brightness.clamp(0.1, 1.0),
            ..Default::default()
        }
    }

    /// De randlook van de vorm Randlicht.
    pub fn edge_look(&self) -> super::edge::EdgeLook {
        let stops = if self.stops.n >= 1 { self.stops } else { Stops::from_slice(&[self.color]) };
        super::edge::EdgeLook { anim: self.edge_anim, stops, hard: self.hard, speed: self.speed, brightness: self.brightness, low: self.edge_low, ..Default::default() }
    }

    /// Het vaste middelpunt (kolom, rij vanaf boven), als de laag aan een pad geankerd is.
    pub fn anchor_pos(&self) -> Option<(f32, f32)> {
        (1..=64).contains(&self.anchor).then(|| {
            let i = self.anchor - 1;
            (f32::from(i % 8), f32::from(i / 8))
        })
    }

    /// Ankeren aan pad (kolom, rij vanaf boven); `None` = vanaf de ingedrukte pad.
    pub fn set_anchor(&mut self, at: Option<(u8, u8)>) {
        self.anchor = at.filter(|&(c, r)| c < 8 && r < 8).map_or(0, |(c, r)| r * 8 + c + 1);
    }

    /// Blijft dit licht staan tot een ander in dezelfde groep het overneemt?
    pub fn latched(&self) -> bool {
        (1..=LATCH_GROUPS).contains(&self.latch)
    }

    /// De kleuren die deze laag laat zien: van een tekening de getekende kleuren (of de
    /// overschreven kleur), anders kleur 1, kleur 2 of de eigen kleurenlijst.
    pub fn colors(&self) -> Vec<Rgb> {
        let list = |s: Stops| s.colors[..usize::from(s.n.min(MAX_STOPS as u8))].to_vec();
        let mut out = if self.shape == Shape::Drawing && !self.drawing_recolor {
            match self.drawing_grid_color {
                Some(c) => vec![c],
                None => super::drawing::colors_of(self.drawing),
            }
        } else if self.palette.uses_stops() && self.stops.n >= 2 {
            list(self.stops)
        } else if self.palette.uses_stops() || self.palette == Palette::Gradient {
            vec![self.color, self.color2]
        } else {
            vec![self.color]
        };
        out.dedup();
        out
    }

    /// Dezelfde laag met andere kleuren (vorm, timing en beweging blijven). Eén kleur: alles in
    /// die kleur. Meer kleuren: een verloop of kleurenlijst; een tekening houdt haar vormen en
    /// helderheid en krijgt de kleuren als verloop over de tekening.
    pub fn with_colors(self, colors: &[Rgb]) -> LightFx {
        let Some(&first) = colors.first() else { return self };
        let second = colors.get(1).copied().unwrap_or(first);
        let mut fx = LightFx { color: first, color2: second, ..self };
        if self.shape == Shape::Drawing {
            if colors.len() == 1 {
                fx.drawing_recolor = false;
                fx.drawing_grid_color = Some(first);
                fx.drawing_edge_color = Some(first);
            } else {
                fx.drawing_recolor = true;
                fx.drawing_grid_color = None;
                fx.drawing_edge_color = None;
                fx.palette = if self.palette.uses_stops() { self.palette } else { Palette::Multi };
                fx.stops = Stops::from_slice(colors);
            }
            return fx;
        }
        if colors.len() == 1 {
            fx.palette = match self.palette {
                Palette::Cycle | Palette::Random | Palette::MultiCycle => Palette::Solid,
                p if p.uses_stops() || p == Palette::Gradient => Palette::Solid,
                p => p,
            };
            fx.stops = Stops::default();
        } else {
            fx.palette = match self.palette {
                Palette::Random | Palette::Cycle | Palette::MultiCycle => Palette::MultiCycle,
                p if p.uses_stops() => p,
                _ if colors.len() == 2 => Palette::Gradient,
                _ => Palette::Multi,
            };
            fx.stops = if fx.palette.uses_stops() { Stops::from_slice(colors) } else { Stops::default() };
        }
        fx
    }

    /// Staat de animatie stil op een punt (alleen bij een licht dat blijft)?
    pub fn freezes(&self) -> bool {
        self.freeze > 0.0 && (self.latched() || self.held || self.length > 0.0)
    }

    /// Het punt in de animatie (0..1) waar het meeste licht brandt, vanaf `origin` (kolom, rij):
    /// waar stilstaan "het volle beeld" geeft. Bij gelijkspel het latere punt (een lijn die
    /// helemaal is doorgelopen, niet een die net begint).
    pub fn fullest_point(&self, origin: (f32, f32)) -> f32 {
        const STEPS: u32 = 40;
        let mut best = (1.0f32, -1.0f32);
        for k in 1..=STEPS {
            let at = k as f32 / STEPS as f32;
            let inst = Instance::new(LightFx { latch: 1, freeze: at, fade_in: 0.0, delay: 0.0, ..*self }, origin, 0.0, 1.0, 1, 0);
            let t = self.cycle() * 2.0 + 1.0;
            let total: f32 = (0..64).map(|i| inst.sample((i % 8) as f32, (i / 8) as f32, t)).map(|c| f32::from(c.r) + f32::from(c.g) + f32::from(c.b)).sum();
            if total >= best.1 * 0.999 {
                best = (at, total.max(best.1));
            }
        }
        best.0
    }

    /// Duurt het effect langer dan één keer de animatie?
    pub fn is_long(&self) -> bool {
        self.duration() > self.cycle() + 1e-3
    }

    /// Totale duur (s), zonder de wachttijd vooraf. Lang genoeg voor het in- en uitfaden.
    pub fn duration(&self) -> f64 {
        if self.latched() || self.held {
            return f64::INFINITY;
        }
        self.preview_duration()
    }

    /// Een begrensde doorloop voor de miniatuur en het herhalende voorbeeld.
    pub fn preview_duration(&self) -> f64 {
        if self.length > 0.0 {
            return f64::from(self.length.clamp(0.01, MAX_LENGTH));
        }
        self.cycle().max(f64::from(self.fade_in.clamp(0.0, MAX_TIMING) + self.fade_out.clamp(0.0, MAX_TIMING)))
    }

    fn playback_cycle(&self) -> f64 {
        let cycle = self.cycle();
        let duration = self.duration();
        if self.latched() || self.length <= 0.0 || duration <= cycle || self.sustain() != Sustain::Repeat {
            return cycle;
        }
        // Verdeel de herhalingen over de gekozen duur zodat ook de laatste animatie afloopt.
        duration / (duration / cycle).round().max(1.0)
    }

    /// Wachttijd voor het licht begint (s).
    pub fn wait(&self) -> f64 {
        self.delay.clamp(0.0, MAX_TIMING) as f64
    }

    /// Kleurenlijst voor de "Eigen kleuren"-paletten: je eigen lijst, of kleur 1 en 2.
    pub fn color_list(&self) -> Stops {
        if self.stops.n >= 2 { self.stops } else { Stops::from_slice(&[self.color, self.color2]) }
    }

    /// Korte omschrijving in de taal van de app, zoals "Sweep · Regenboog · ↙".
    pub fn summary(&self) -> String {
        let mut s = if self.shape == Shape::Drawing {
            let name = super::drawing::get(self.drawing).map_or_else(|| t!("ontbreekt", "missing").into(), |d| d.name.clone());
            tf!("Tekening · {name}", "Drawing · {name}")
        } else if self.shape == Shape::Edge {
            tf!("Randlicht · {}", "Edge lights · {}", self.edge_anim.name())
        } else {
            format!("{} · {}", super::names::shape(self), self.palette.name())
        };
        if self.shape.uses_direction() && self.direction != Direction::Auto {
            s.push_str(" · ");
            s.push_str(self.direction.arrow());
        }
        if self.latched() {
            s.push_str(&tf!(" · blijft (groep {})", " · stays on (group {})", self.latch));
        } else if self.held {
            s.push_str(t!(" · zolang ingedrukt", " · while held"));
        } else if self.length > 0.0 {
            s.push_str(&format!(" · {} s", self.length));
        }
        if self.freezes() {
            s.push_str(&tf!(" · staat stil op {} %", " · freezes at {}%", (self.freeze * 100.0).round()));
        }
        if self.neon {
            s.push_str(" · neon");
        }
        if self.palette.uses_stops() {
            s.push_str(&tf!(" · {} kleuren", " · {} colours", self.color_list().n));
        }
        if self.delay > 0.0 {
            let delay = format!("{:.1}", self.delay);
            s.push_str(&tf!(" · na {} s", " · after {} s", if crate::i18n::english() { delay } else { delay.replace('.', ",") }));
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
    /// De eigen tekening (vorm Tekening), opgezocht bij het starten.
    drawn: Option<std::sync::Arc<super::drawing::Drawing>>,
    /// Het patroon (vorm Patroon), uitgerekend bij het starten.
    movie: Option<std::sync::Arc<pattern::Movie>>,
    /// Spiegeling van de tekening voor deze druk (naar de vrije kant, zie `Drawing::flip_for`).
    drawn_flip: (bool, bool),
    corner: (f32, f32),
    pub(super) latch_batch: u64,
    released_at: Option<f64>,
    /// De ingedrukte pad (kolom, rij), ook als het effect vanaf een vaste pad start.
    pub(super) pressed: (f32, f32),
}

impl Instance {
    pub fn new(fx: LightFx, origin: (f32, f32), start: f64, intensity: f32, seed: u64, n: u32) -> Self {
        let pressed = origin;
        // Geankerd: hetzelfde effect, maar altijd vanaf de gekozen pad.
        let origin = fx.anchor_pos().unwrap_or(origin);
        let (dir, mirror) = fx.direction.motion(fx.shape, origin);
        let corner = (if dir.0 < 0.0 || dir.0 == 0.0 && origin.0 >= 3.5 { 0.0 } else { 7.0 }, if dir.1 < 0.0 || dir.1 == 0.0 && origin.1 >= 3.5 { 0.0 } else { 7.0 });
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
        let drawn = Self::lookup(&fx);
        let drawn_flip = drawn.as_ref().map_or((false, false), |d| d.flip_for(origin));
        Self {
            fx,
            origin,
            dir,
            mirror,
            prange,
            start,
            duration: fx.duration(),
            cycle: fx.playback_cycle(),
            intensity: intensity.clamp(0.0, 1.5),
            seed,
            n,
            random_hue: Rng::new(seed ^ 0xC0FFEE).float(),
            movie: Self::film(&fx, origin),
            drawn,
            drawn_flip,
            corner,
            latch_batch: 0,
            released_at: None,
            pressed,
        }
    }

    fn film(fx: &LightFx, origin: (f32, f32)) -> Option<std::sync::Arc<pattern::Movie>> {
        (fx.shape == Shape::Pattern).then(|| pattern::movie(fx.pattern, origin))
    }

    fn lookup(fx: &LightFx) -> Option<std::sync::Arc<super::drawing::Drawing>> {
        if fx.shape == Shape::Drawing { super::drawing::get(fx.drawing) } else { None }
    }

    /// Extra helderheid uit de licht-ontwerper: opkomen, uitdoven, kloppen en flikkeren.
    fn timing_gain(&self, e: f64, col: f32, row: f32) -> f32 {
        let fx = &self.fx;
        let mut g = 1.0f32;
        let fade_in = f64::from(fx.fade_in.clamp(0.0, MAX_TIMING));
        let fade_out = f64::from(fx.fade_out.clamp(0.0, MAX_TIMING));
        let fit = if fade_in + fade_out > self.duration { self.duration / (fade_in + fade_out) } else { 1.0 };
        let fin = fade_in * fit;
        if fin > 0.0 {
            g *= smooth((e / fin) as f32);
        }
        let fout = fade_out * fit;
        if fout > 0.0 {
            let left = self.released_at.map_or(self.duration - e, |at| at + fout - (self.start + e));
            g *= smooth((left / fout) as f32);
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
        self.drawn = Self::lookup(&fx);
        self.movie = Self::film(&fx, self.origin);
        self.drawn_flip = self.drawn.as_ref().map_or((false, false), |d| d.flip_for(self.origin));
        self.duration = fx.duration();
        self.cycle = fx.playback_cycle();
    }

    /// Een tekening die zelf randknoppen of het logo laat branden (ook zonder "doorlopen over de rand").
    pub fn draws_edges(&self) -> bool {
        self.fx.shape == Shape::Edge || self.fx.spill || self.drawn.as_ref().is_some_and(|d| d.may_light_edges())
    }

    pub fn alive(&self, now: f64) -> bool {
        now - self.start < self.duration && self.released_at.is_none_or(|at| now < at + f64::from(self.fx.fade_out.clamp(0.0, MAX_TIMING)))
    }

    pub(super) fn release(&mut self, now: f64) {
        self.released_at.get_or_insert(now);
    }

    /// Een licht "zolang ingedrukt" waarvan de pad niet (meer) ingedrukt is: na minstens één
    /// doorloop (of tot het stilstaanpunt) uitdoven.
    pub(super) fn let_go(&mut self, now: f64) {
        if !self.fx.held || self.releasing() {
            return;
        }
        let least = if self.fx.freezes() { self.cycle * f64::from(self.fx.freeze.clamp(0.01, 1.0)) } else { self.cycle };
        if now - self.start >= least {
            self.release(now);
        }
    }

    pub(super) fn releasing(&self) -> bool {
        self.released_at.is_some()
    }

    pub fn is_long(&self) -> bool {
        self.duration > self.cycle + 1e-3
    }

    /// Een lang effect opnieuw ingedrukt: niet stapelen of opnieuw beginnen, maar vanaf nu weer
    /// de hele duur laten doorgaan (zonder hapering).
    pub fn extend(&mut self, now: f64) {
        let elapsed = (now - self.start).max(0.0);
        self.duration = self.duration.max(elapsed + self.fx.duration());
    }

    fn phase(&self, now: f64) -> Option<Phase> {
        let e = now - self.start;
        if e < 0.0 || !self.alive(now) {
            return None;
        }
        let c = self.cycle.max(1e-3);
        if self.fx.freezes() {
            // Tot het stilstaanpunt loopt de animatie op volle kleur; daarna blijft dat beeld staan.
            let stop = f64::from(self.fx.freeze.clamp(0.01, 1.0));
            let a = (e / c).min(stop) as f32;
            return Some(Phase { a, t: a, fa: 0.0, seed: self.seed, n: self.n, tail: 1.0 });
        }
        if !self.is_long() {
            let a = (e / self.duration) as f32;
            return Some(Phase { a, t: a, fa: a, seed: self.seed, n: self.n, tail: 1.0 });
        }
        Some(match self.fx.sustain() {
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

    /// Tekening: op welk moment (klok) deze druk het lampje op (`col`, `row`) voor het laatst
    /// veranderde. `None` bij geen tekening, of als hij het lampje (nog) niet aanraakte.
    pub fn drawn_write(&self, col: f32, row: f32, now: f64) -> Option<f64> {
        if self.fx.shape != Shape::Drawing {
            return None;
        }
        let d = self.drawn.as_ref()?;
        let ph = self.phase(now)?;
        let len = d.length().max(1e-3);
        let secs = ph.a as f64 * len;
        let changed = d.last_change(col, row, secs, self.origin, self.drawn_flip)?;
        // Tijd in de tekening terug naar de klok: één doorloop duurt `duration` (of een cyclus).
        let period = if self.is_long() { self.cycle.max(1e-3) } else { self.duration.max(1e-3) };
        Some(now - (secs - changed) / len * period)
    }

    /// Colour of this effect at grid position (column, row from the top).
    pub fn sample(&self, col: f32, row: f32, now: f64) -> Rgb {
        let Some(ph) = self.phase(now) else { return Rgb::BLACK };
        let e = now - self.start;
        if self.fx.shape == Shape::Edge {
            // Alleen op de randknoppen en het logo; de animatie begint bij de druk.
            let Some(slot) = super::drawing::edge_slot_at(col.round() as i32, row.round() as i32) else { return Rgb::BLACK };
            let mut ctx = super::edge::EdgeCtx::free(e.max(0.0));
            ctx.presses = [0.0; super::edge::EDGE_COUNT];
            let c = self.fx.edge_look().color(slot, &ctx);
            let v = ph.tail * self.timing_gain(e, col, row);
            if c.is_off() || v <= 0.004 {
                return Rgb::BLACK;
            }
            let c = self.grade(c, e);
            if self.fx.neon {
                let (c, v) = neon(c, v.min(1.0));
                return c.scale(v);
            }
            return c.scale(v.min(1.0));
        }
        if self.fx.shape == Shape::Drawing {
            // Eigen kleuren uit de tekening; helderheid, timing, kleurtoon en neon gelden wel.
            let Some(d) = &self.drawn else { return Rgb::BLACK };
            let c = d.color_flipped(col, row, ph.a as f64 * d.length(), self.origin, self.drawn_flip);
            // Geen aanslagsterkte: een tekening toont de getekende helderheid, ook bij een zachte
            // druk in Spelen (daar is de sterkte 0,5 + 0,5 × aanslag).
            let v = ph.tail * self.fx.brightness.clamp(0.0, 1.0) * self.timing_gain(e, col, row);
            if c.is_off() || v <= 0.004 {
                return Rgb::BLACK;
            }
            let level = f32::from(c.max_channel()) / 255.0;
            let c = if self.fx.drawing_recolor {
                // Eigen palet over de tekening: vorm en helderheid uit de tekening, kleur van de laag.
                // Regenboog over de tekening: niet helemaal rond, anders krijgen begin en eind
                // (bijvoorbeeld de pads en de verre rand) allebei de startkleur.
                let u = self.recolor_u(col, row);
                let u = if self.fx.palette == Palette::Rainbow { u * 0.85 } else { u };
                self.color_at(u, ph.t, ph.n, e).scale(level)
            } else {
                let override_color = if super::drawing::edge_slot_at(col.round() as i32, row.round() as i32).is_some() { self.fx.drawing_edge_color } else { self.fx.drawing_grid_color };
                override_color.map_or(c, |color| color.scale(level))
            };
            let c = self.grade(c, e);
            if self.fx.neon {
                let (c, v) = neon(c, v.min(1.0));
                return c.scale(v);
            }
            return c.scale(v.min(1.0));
        }
        let (v, u) = self.shape_value(col, row, &ph);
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

    /// Plek 0..1 in het kleurenpalet voor een herkleurde tekening, volgens de richting van de laag.
    /// Kolom 0..8 (8 = rechterkolom), rij -1..7 (-1 = bovenrij).
    fn recolor_u(&self, col: f32, row: f32) -> f32 {
        let x = col / 8.0;
        let y = (row + 1.0) / 8.0;
        let u = match self.fx.direction {
            Direction::Right => x,
            Direction::Left => 1.0 - x,
            Direction::Down => y,
            Direction::Up => 1.0 - y,
            Direction::DownRight => (x + y) / 2.0,
            Direction::UpLeft => 1.0 - (x + y) / 2.0,
            Direction::UpRight => (x + 1.0 - y) / 2.0,
            Direction::DownLeft => (1.0 - x + y) / 2.0,
            Direction::Horizontal => (col - 3.5).abs() / 4.5,
            Direction::Vertical => (row - 3.5).abs() / 4.5,
            Direction::Auto | Direction::Outward => {
                // Tot de verste hoek van de hele Launchpad (met de rand), zodat de randknoppen
                // niet allemaal op het einde van het palet vallen.
                let (ox, oy) = self.origin;
                let far = [(0.0f32, -1.0f32), (8.0, -1.0), (0.0, 7.0), (8.0, 7.0)].iter().map(|&(x, y)| (x - ox).hypot(y - oy)).fold(1.0f32, f32::max);
                (col - ox).hypot(row - oy) / far
            }
        };
        u.clamp(0.0, 1.0)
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
            IncomingPlus => {
                let edge = |value: f32, direction: f32| {
                    if direction > 0.0 {
                        0.0
                    } else if direction < 0.0 {
                        7.0
                    } else {
                        value
                    }
                };
                let (sx, sy) = if self.fx.direction == Direction::Auto { (if ox < 3.5 { 7.0 } else { 0.0 }, if oy < 3.5 { 7.0 } else { 0.0 }) } else { (edge(ox, ux), edge(oy, uy)) };
                let progress = (a / 0.8).min(1.0);
                let (x, y) = (sx + (ox - sx) * progress, sy + (oy - sy) * progress);
                let (x, y) = ((col - x.round()).abs(), (row - y.round()).abs());
                let arm = x.max(y);
                let visible = x.min(y) <= (s * 0.5).floor() && arm <= (s * 2.0).ceil();
                (if visible { 1.0 - 0.55 * smooth((a - 0.8) * 5.0) } else { 0.0 }, arm / 8.0)
            }
            CrossIn => {
                let arm = dx.abs().min(dy.abs());
                let outer = if dx * dy >= 0.0 { ox.min(oy).max((7.0 - ox).min(7.0 - oy)) } else { ox.min(7.0 - oy).max((7.0 - ox).min(oy)) };
                let front = outer * (1.0 - a);
                (if (dx.abs() - dy.abs()).abs() < s { gauss(arm - front, w) } else { 0.0 }, arm / 7.0)
            }
            CenterSweep => {
                // De vier armen komen tegelijk binnen en eindigen op de centrale 2×2.
                let step = (a * 4.0).floor().min(3.0);
                let opposite = 7.0 - step;
                let distance = [(step, 3.0), (opposite, 4.0), (4.0, step), (3.0, opposite)].into_iter().map(|(x, y)| (col - x).hypot(row - y)).fold(f32::INFINITY, f32::min);
                (gauss(distance, w.max(0.25)) * (1.0 - 0.65 * smooth((a - 0.82) / 0.18)), a)
            }
            ArmsIn => {
                // Welke armen: links/rechts, omhoog/omlaag, de diagonalen of (Auto) alle vier.
                let (h, v, diag) = match self.fx.direction {
                    Direction::Left | Direction::Right | Direction::Horizontal => (true, false, false),
                    Direction::Up | Direction::Down | Direction::Vertical => (false, true, false),
                    Direction::UpLeft | Direction::UpRight | Direction::DownLeft | Direction::DownRight => (false, false, true),
                    _ => (true, true, false),
                };
                let (cx, cy) = (dx.round() as i32, dy.round() as i32);
                // Afstand van deze pad tot de ingedrukte pad langs de arm, en de armlengte tot de rand.
                let along = if cx == 0 && cy == 0 {
                    Some((0.0, 0.0))
                } else if h && cy == 0 {
                    Some((cx.abs() as f32, if cx < 0 { ox } else { 7.0 - ox }))
                } else if v && cx == 0 {
                    Some((cy.abs() as f32, if cy < 0 { oy } else { 7.0 - oy }))
                } else if diag && cx.abs() == cy.abs() {
                    let rx = if cx < 0 { ox } else { 7.0 - ox };
                    let ry = if cy < 0 { oy } else { 7.0 - oy };
                    Some((cx.abs() as f32, rx.min(ry)))
                } else {
                    None
                };
                let Some((k, reach)) = along else { return (0.0, 0.0) };
                let tail = (s * 2.0).round().clamp(1.0, 7.0);
                const IN: f32 = 0.6;
                if a < IN {
                    // Binnenkomen: de kop (wit) staat op `head` pads van de pad, de staart erachter
                    // richting de rand, steeds donkerder.
                    // Elke arm begint op zijn eigen rand; alle koppen komen tegelijk aan.
                    let head = (reach * (1.0 - a / IN)).round();
                    if k == 0.0 {
                        // De pad zelf licht pas op als de koppen er (bijna) zijn.
                        return if a >= IN * 0.92 { (1.0, 0.0) } else { (0.0, 0.0) };
                    }
                    let rel = k - head;
                    if k > reach || !(0.0..=tail).contains(&rel) {
                        return (0.0, 0.0);
                    }
                    let u = rel / tail.max(1.0);
                    (1.0 - 0.7 * u, u)
                } else {
                    // Aangekomen: het hele kruis staat, het midden het felst, en dooft uit.
                    let q = (a - IN) / (1.0 - IN);
                    if k > reach {
                        return (0.0, 0.0);
                    }
                    let near = 1.0 - k / reach.max(1.0);
                    ((1.0 - q) * (0.3 + 0.7 * near), if k == 0.0 { 0.0 } else { 0.4 + 0.6 * (1.0 - near) })
                }
            }
            CornerSweep | CornerReturn => {
                let (vx, vy) = (self.corner.0 - ox, self.corner.1 - oy);
                let length = vx.hypot(vy);
                if length < 0.01 {
                    return (core(d) * fade, 0.0);
                }
                let along = (dx * vx + dy * vy) / length;
                let progress = if self.fx.shape == CornerReturn { 1.0 - a } else { a };
                let width = s.max(0.65);
                let distance = (along - length * progress).abs();
                let v = if (-0.01..=length + 0.01).contains(&along) { smooth(1.0 - distance / width) } else { 0.0 };
                (v, along / length)
            }
            Accordion => {
                let radius = (a * TAU).sin().abs() * 7.0;
                let x = dx.abs().min(dy.abs());
                (gauss(x - radius, w) * envelope(fa, 0.05, 0.15), d / 10.0)
            }
            Zipper => {
                let row_offset = dy.abs();
                let tooth = if (row_offset as i32).rem_euclid(2) == 0 { dx } else { -dx };
                let front = a * 11.0;
                let order = row_offset + tooth.max(0.0);
                (if tooth >= 0.0 { gauss(order - front, w) } else { 0.0 }, row_offset / 7.0)
            }
            Hourglass => {
                let pinch = (a * 2.0 - 1.0).abs();
                let side = (dx.abs() - dy.abs() * pinch).abs();
                (gauss(side, w) * envelope(fa, 0.05, 0.12), dy.abs() / 7.0)
            }
            Ricochet => {
                let head = (reflect(ox + ux * a * 19.0), reflect(oy + uy * a * 19.0));
                let distance = (col - head.0).hypot(row - head.1);
                (gauss(distance, s * 0.75) * envelope(fa, 0.03, 0.08), distance / 4.0)
            }
            TileCascade => {
                let tile = ((dx.abs() / 2.0).floor(), (dy.abs() / 2.0).floor());
                let order = tile.0 + tile.1 + (tile.0 - tile.1).abs() * 0.25;
                (gauss(order - a * 7.2, w), order / 7.0)
            }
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
            // Wordt in `sample` zelf getekend.
            Pattern => {
                let Some(m) = &self.movie else { return (0.0, 0.0) };
                let looped = Code::unpack(self.fx.pattern).loops();
                let (v, u) = m.at(col, row, if looped { t } else { a });
                // Groter = een dikkere, langere gloed; kleiner = strakker.
                let v = if s == 1.0 { v } else { v.powf(1.0 / s) };
                (if looped { v * envelope(fa, 0.08, 0.2) } else { v }, u)
            }
            Drawing | Edge => (0.0, 0.0),
            // ---- Eén knop ----
            Dot => {
                // Precies de pad (groter = ook de buren), hard aan en aan het eind uit.
                let v = if d < hard_radius(s) { 1.0 } else { 0.0 };
                (v * if fa < 0.8 { 1.0 } else { (1.0 - fa) / 0.2 }, d / 6.0)
            }
            Blink => {
                let on = (t * 4.0).fract() < 0.5;
                (if on && d < hard_radius(s) { 1.0 - fa * 0.3 } else { 0.0 }, d / 6.0)
            }
            Breathe => {
                let v = 0.5 - 0.5 * (t * TAU).cos();
                (if d < hard_radius(s) { v } else { 0.0 }, d / 6.0)
            }
            Crosshair => {
                let on = dx.abs() < w || dy.abs() < w;
                (if on { if fa < 0.6 { 1.0 } else { (1.0 - fa) / 0.4 } } else { 0.0 }, d / 8.0)
            }
            Frame => {
                let dc = dx.abs().max(dy.abs());
                let r = s.round().max(1.0);
                let mut v = if (dc - r).abs() < 0.5 { 1.0 } else { 0.0 };
                if d < 0.5 {
                    v = 0.45;
                }
                (v * envelope(fa, 0.05, 0.4), dc / 4.0)
            }
            // ---- Figuren ----
            Smiley | MusicNote | Check | Crown | Sun | Moon | Flower => {
                let bits = match self.fx.shape {
                    Smiley => &ICON_SMILEY,
                    MusicNote => &ICON_NOTE,
                    Check => &ICON_CHECK,
                    Crown => &ICON_CROWN,
                    Sun => &ICON_SUN,
                    Moon => &ICON_MOON,
                    _ => &ICON_FLOWER,
                };
                let on = bitmap8(bits, col, row);
                // Verschijnt vanaf de pad, ademt zachtjes en dooft uit.
                let reveal = smooth(((fa / 0.15) * 12.0 - d) / 1.5);
                let breathe = 0.85 + 0.15 * (t * TAU).cos();
                (if on { reveal * breathe * envelope(fa, 0.0, 0.35) } else { 0.0 }, row / 7.0)
            }
            Arrow => {
                // Een pijl die in de gekozen richting over de grid schuift.
                let (cx, cy) = (col - 3.5, row - 3.5);
                let along = cx * ux + cy * uy - (-6.5 + a * 13.0);
                let across = (-cx * uy + cy * ux).abs();
                let thick = 0.55 * s.clamp(1.0, 2.0);
                let shaft = (-3.5..=0.6).contains(&along) && across < thick;
                let head = (0.0..=3.0).contains(&along) && across <= (3.0 - along) + 0.3;
                (if shaft || head { 1.0 } else { 0.0 }, ((along + 3.5) / 6.5).clamp(0.0, 1.0))
            }
            // ---- Cijfers en letters ----
            Countdown => {
                // 3, 2, 1: elk cijfer springt op en dooft weer.
                let k = (a * 3.0).floor().min(2.0);
                let digit = 3 - k as usize;
                let local = a * 3.0 - k;
                let on = glyph(&FONT5X7[digit], 5, 1, 0, col, row);
                (if on { envelope(local, 0.05, 0.3) } else { 0.0 }, k / 2.0)
            }
            Counter => {
                // Telt bij elke druk één verder (1..99); in een lang effect telt hij zelf door.
                let n = ph.n % 99 + 1;
                let on = if n < 10 {
                    glyph(&FONT5X7[n as usize], 5, 1, 0, col, row)
                } else {
                    glyph(&DIGITS3X5[(n / 10) as usize], 3, 0, 1, col, row) || glyph(&DIGITS3X5[(n % 10) as usize], 3, 4, 1, col, row)
                };
                (if on { envelope(a, 0.05, 0.3) } else { 0.0 }, row / 7.0)
            }
            Letter => {
                // Elke druk de volgende letter: A, B, C…
                let k = 10 + (ph.n % 26) as usize;
                let on = glyph(&FONT5X7[k], 5, 1, 0, col, row);
                (if on { envelope(a, 0.05, 0.3) } else { 0.0 }, row / 7.0)
            }
            // ---- Beweging ----
            Clock => {
                // Een wijzer die vanaf twaalf uur rond de pad draait.
                let hand = -PI / 2.0 + t * TAU;
                let diff = angle_diff(dy.atan2(dx), hand);
                let len = 3.0 * s.clamp(0.6, 2.0);
                let mut v = if d <= len + 0.3 && diff * d.max(0.5) < 0.55 { 1.0 } else { 0.0 };
                if d < 0.5 {
                    v = 1.0;
                }
                (v * envelope(fa, 0.05, 0.2), (d / len).min(1.0))
            }
            Spinner => {
                // Een laadrondje om de pad: één fel puntje met een staart.
                let r = 1.5 * s.clamp(0.7, 2.5);
                if (d - r).abs() >= 0.75 {
                    return (0.0, 0.0);
                }
                let diff = (t * TAU * 1.5 - dy.atan2(dx)).rem_euclid(TAU);
                let v = (-diff * 1.2).exp().max(0.08);
                (v * envelope(fa, 0.05, 0.2), diff / TAU)
            }
            Propeller => {
                // Een lange lijn door de pad die rondjes draait.
                let ang = t * TAU * 0.75;
                let perp = (dx * ang.sin() - dy * ang.cos()).abs();
                let mut v = gauss(perp, 0.55 * s);
                if d < 0.5 {
                    v = 1.0;
                }
                (v * envelope(fa, 0.05, 0.2), d / 8.0)
            }
            Spotlight => {
                // Een zachte lichtvlek die vanaf de pad over de grid zwerft.
                let ph0 = hash(seed, 4, 4) * TAU;
                let k = smooth(t * 3.0);
                let tx = 3.5 + 3.0 * (t * TAU * 0.37 + ph0).sin();
                let ty = 3.5 + 3.0 * (t * TAU * 0.29 + ph0 * 1.3).cos();
                let (sx, sy) = (ox + (tx - ox) * k, oy + (ty - oy) * k);
                let dd = ((col - sx).powi(2) + (row - sy).powi(2)).sqrt();
                (gauss(dd, 1.3 * s) * envelope(fa, 0.05, 0.2), (dd / 4.0).min(1.0))
            }
            Typewriter => {
                // Pads gaan één voor één aan in leesvolgorde, vanaf de pad.
                let start = oy.round().clamp(0.0, 7.0) * 8.0 + ox.round().clamp(0.0, 7.0);
                let idx = (row.round() * 8.0 + col.round() - start).rem_euclid(64.0);
                let typed = a * 80.0;
                let v = if idx < typed { if typed - idx < 1.0 { 1.0 } else { 0.75 } } else { 0.0 };
                (v * envelope(a, 0.0, 0.2), idx / 64.0)
            }
            Heartbeat => {
                // Een hartslaglijn (ECG) die van links naar rechts door de rij van de pad loopt.
                let (oxc, oyc) = (ox.round().clamp(0.0, 7.0), oy.round().clamp(0.0, 7.0));
                let head = -1.0 + a * 14.0;
                let tail = 5.0;
                let x = head - col;
                if !(0.0..=tail).contains(&x) {
                    return (0.0, 0.0);
                }
                let k = (col.round() - oxc) as i32;
                let peak = match k {
                    0 => -2.5 * s.clamp(0.6, 1.4),
                    1 => 1.5,
                    _ => 0.0,
                };
                let target = oyc + peak;
                let (lo, hi) = (oyc.min(target).round(), oyc.max(target).round());
                let on = if k == 0 || k == 1 { row >= lo - 0.5 && row <= hi + 0.5 } else { (row - oyc).abs() < 0.5 };
                (if on { 1.0 - x / tail } else { 0.0 }, col / 7.0)
            }
            // ---- Deeltjes ----
            Starfield => {
                // Sterren die vanaf de pad naar buiten vliegen en steeds sneller gaan.
                let mut best = (0.0f32, 0.0f32);
                for k in 0..16 {
                    let t0 = hash(seed, k, 51) * 0.6;
                    if a < t0 {
                        continue;
                    }
                    let tt = (a - t0) / (1.0 - t0);
                    let ang = hash(seed, k, 50) * TAU;
                    let r = 0.3 + tt * tt * 11.0;
                    let (px, py) = (ox + r * ang.cos(), oy + r * ang.sin());
                    let dd = ((col - px).powi(2) + (row - py).powi(2)).sqrt();
                    let v = gauss(dd, 0.55) * (0.3 + 0.7 * tt);
                    if v > best.0 {
                        best = (v, k as f32 / 16.0);
                    }
                }
                best
            }
            Snow => {
                // Rustig vallende vlokken.
                let c = col.round() as i32;
                if c != ox.round() as i32 && hash(seed, c, 60) > 0.55 * s.clamp(0.5, 1.8) {
                    return (0.0, 0.0);
                }
                let mut v = 0.0f32;
                for k in 0..2 {
                    let t0 = hash(seed, c, 61 + k) * 0.3 + k as f32 * 0.3;
                    let y = -1.0 + (a - t0) * 11.0 * (0.8 + 0.4 * hash(seed, c, 63 + k));
                    if a >= t0 {
                        v = v.max(gauss(row - y, 0.45));
                    }
                }
                (v, hash(seed, c, 65))
            }
            Bubbles => {
                // Bellen (ringetjes) die van onder naar boven stijgen.
                let mut best = (0.0f32, 0.0f32);
                for k in 0..6 {
                    let t0 = if k == 0 { 0.0 } else { hash(seed, k, 71) * 0.5 };
                    if a < t0 {
                        continue;
                    }
                    let tt = (a - t0) / (1.0 - t0);
                    let x0 = if k == 0 { ox } else { hash(seed, k, 70) * 7.0 };
                    let bx = x0 + 0.5 * (tt * 9.0).sin();
                    let by = 8.5 - tt * 11.0;
                    let r = 0.7 + hash(seed, k, 72) * 0.7 * s.clamp(0.5, 2.0);
                    let dd = ((col - bx).powi(2) + (row - by).powi(2)).sqrt();
                    let v = gauss(dd - r, 0.35);
                    if v > best.0 {
                        best = (v, k as f32 / 6.0);
                    }
                }
                best
            }
            Noise => {
                // Ruis zoals een oude tv: elke pad een willekeurige helderheid.
                let frame = (t * 24.0) as i32;
                let (ci, ri) = (col as i32, row as i32);
                let v = hash(seed, ci + frame * 31, ri + frame * 17).powf(1.5 / s.clamp(0.5, 3.0));
                (v * envelope(fa, 0.05, 0.3), hash(seed, ci + frame, ri + 5))
            }
            // ---- Grid ----
            Curtain => {
                // Gordijnen die van links en rechts naar de kolom van de pad dichtgaan, en weer open.
                let close = (PI * t).sin().abs();
                let far = ox.max(7.0 - ox) + 0.5;
                let edge = far * (1.0 - close);
                let dist = dx.abs();
                let v = if dist >= edge - 0.5 { 1.0 } else { gauss(dist - edge + 0.5, 0.5) };
                (v * (0.35 + 0.65 * close), (dist / 7.0).clamp(0.0, 1.0))
            }
            Stack => {
                // Blokjes vallen één voor één en stapelen op vanaf de bodem (zoals een puzzelspel).
                let rows = (4.0 * s).round().clamp(1.0, 8.0) as i32;
                let blocks = rows * 8;
                let (c, r) = (col.round() as i32, row.round() as i32);
                let mut v = 0.0f32;
                for i in 0..blocks {
                    let level = i / 8;
                    if ((i % 8) * 3 + level * 5) % 8 != c {
                        continue;
                    }
                    let target = 7 - level;
                    let t_i = i as f32 / blocks as f32 * 0.7;
                    if a < t_i {
                        break;
                    }
                    let y = -1.0 + (a - t_i) * 45.0;
                    if y >= target as f32 {
                        if r == target {
                            v = 1.0;
                        }
                    } else if (row - y).abs() < 0.5 {
                        v = 1.0;
                    }
                }
                (v * envelope(a, 0.0, 0.15), (7.0 - row) / 7.0)
            }
            Stripes => {
                // Schuine strepen die over de hele grid schuiven.
                let band = ((p + q * 0.6) / (2.0 * s) - t * 2.5).rem_euclid(1.0);
                (if band < 0.45 { envelope(fa, 0.05, 0.25) } else { 0.0 }, ((p - pmin) / span).clamp(0.0, 1.0))
            }
        }
    }
}

/// Straal van "precies de pad" (groter = ook de buren).
fn hard_radius(s: f32) -> f32 {
    0.5 + (s - 1.0).max(0.0) * 0.9
}

/// Kleinste hoek tussen twee richtingen (0..PI).
fn angle_diff(a: f32, b: f32) -> f32 {
    let d = (a - b).rem_euclid(TAU);
    d.min(TAU - d)
}

/// Staat de pad (col, row) aan in een plaatje van 8×8 (bit 7 = kolom 0)?
fn bitmap8(bits: &[u8; 8], col: f32, row: f32) -> bool {
    let (c, r) = (col.round() as i32, row.round() as i32);
    if !(0..8).contains(&c) || !(0..8).contains(&r) {
        return false;
    }
    bits[r as usize] >> (7 - c) & 1 == 1
}

/// Staat de pad aan in een teken van `width` breed (bovenste bit = linkerkolom), geplaatst op (x0, y0)?
fn glyph(rows: &[u8], width: i32, x0: i32, y0: i32, col: f32, row: f32) -> bool {
    let (c, r) = (col.round() as i32 - x0, row.round() as i32 - y0);
    if c < 0 || c >= width || r < 0 || r >= rows.len() as i32 {
        return false;
    }
    rows[r as usize] >> (width - 1 - c) & 1 == 1
}

const ICON_SMILEY: [u8; 8] = [0x3C, 0x42, 0xA5, 0x81, 0xA5, 0x99, 0x42, 0x3C];
const ICON_NOTE: [u8; 8] = [0x1F, 0x1F, 0x11, 0x11, 0x11, 0x77, 0x66, 0x00];
const ICON_CHECK: [u8; 8] = [0x00, 0x01, 0x03, 0x06, 0xCC, 0x78, 0x30, 0x00];
const ICON_CROWN: [u8; 8] = [0x00, 0x99, 0xDB, 0xFF, 0xFF, 0x7E, 0x7E, 0x00];
const ICON_SUN: [u8; 8] = [0x99, 0x42, 0x3C, 0xBD, 0xBD, 0x3C, 0x42, 0x99];
const ICON_MOON: [u8; 8] = [0x38, 0x70, 0xE0, 0xE0, 0xE0, 0xF1, 0x7E, 0x3C];
const ICON_FLOWER: [u8; 8] = [0x18, 0x24, 0x5A, 0x24, 0x18, 0x08, 0x1C, 0x08];

/// Cijfers 0-9 en letters A-Z, 5 breed en 7 hoog.
const FONT5X7: [[u8; 7]; 36] = [
    [0x0E, 0x11, 0x13, 0x15, 0x19, 0x11, 0x0E],
    [0x04, 0x0C, 0x04, 0x04, 0x04, 0x04, 0x0E],
    [0x0E, 0x11, 0x01, 0x02, 0x04, 0x08, 0x1F],
    [0x1F, 0x02, 0x04, 0x02, 0x01, 0x11, 0x0E],
    [0x02, 0x06, 0x0A, 0x12, 0x1F, 0x02, 0x02],
    [0x1F, 0x10, 0x1E, 0x01, 0x01, 0x11, 0x0E],
    [0x06, 0x08, 0x10, 0x1E, 0x11, 0x11, 0x0E],
    [0x1F, 0x01, 0x02, 0x04, 0x08, 0x08, 0x08],
    [0x0E, 0x11, 0x11, 0x0E, 0x11, 0x11, 0x0E],
    [0x0E, 0x11, 0x11, 0x0F, 0x01, 0x02, 0x0C],
    [0x0E, 0x11, 0x11, 0x11, 0x1F, 0x11, 0x11],
    [0x1E, 0x11, 0x11, 0x1E, 0x11, 0x11, 0x1E],
    [0x0E, 0x11, 0x10, 0x10, 0x10, 0x11, 0x0E],
    [0x1C, 0x12, 0x11, 0x11, 0x11, 0x12, 0x1C],
    [0x1F, 0x10, 0x10, 0x1E, 0x10, 0x10, 0x1F],
    [0x1F, 0x10, 0x10, 0x1E, 0x10, 0x10, 0x10],
    [0x0E, 0x11, 0x10, 0x17, 0x11, 0x11, 0x0F],
    [0x11, 0x11, 0x11, 0x1F, 0x11, 0x11, 0x11],
    [0x0E, 0x04, 0x04, 0x04, 0x04, 0x04, 0x0E],
    [0x07, 0x02, 0x02, 0x02, 0x02, 0x12, 0x0C],
    [0x11, 0x12, 0x14, 0x18, 0x14, 0x12, 0x11],
    [0x10, 0x10, 0x10, 0x10, 0x10, 0x10, 0x1F],
    [0x11, 0x1B, 0x15, 0x15, 0x11, 0x11, 0x11],
    [0x11, 0x11, 0x19, 0x15, 0x13, 0x11, 0x11],
    [0x0E, 0x11, 0x11, 0x11, 0x11, 0x11, 0x0E],
    [0x1E, 0x11, 0x11, 0x1E, 0x10, 0x10, 0x10],
    [0x0E, 0x11, 0x11, 0x11, 0x15, 0x12, 0x0D],
    [0x1E, 0x11, 0x11, 0x1E, 0x14, 0x12, 0x11],
    [0x0F, 0x10, 0x10, 0x0E, 0x01, 0x01, 0x1E],
    [0x1F, 0x04, 0x04, 0x04, 0x04, 0x04, 0x04],
    [0x11, 0x11, 0x11, 0x11, 0x11, 0x11, 0x0E],
    [0x11, 0x11, 0x11, 0x11, 0x11, 0x0A, 0x04],
    [0x11, 0x11, 0x11, 0x15, 0x15, 0x15, 0x0A],
    [0x11, 0x11, 0x0A, 0x04, 0x0A, 0x11, 0x11],
    [0x11, 0x11, 0x11, 0x0A, 0x04, 0x04, 0x04],
    [0x1F, 0x01, 0x02, 0x04, 0x08, 0x10, 0x1F],
];

/// Kleine cijfers 0-9, 3 breed en 5 hoog (voor twee cijfers naast elkaar).
const DIGITS3X5: [[u8; 5]; 10] =
    [[7, 5, 5, 5, 7], [2, 6, 2, 2, 7], [7, 1, 7, 4, 7], [7, 1, 7, 1, 7], [5, 5, 7, 1, 1], [7, 4, 7, 1, 7], [7, 4, 7, 5, 7], [7, 1, 1, 1, 1], [7, 5, 7, 5, 7], [7, 5, 7, 1, 7]];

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
        let inst = Instance::new(fx, (3.0, 3.0), 0.0, 1.0, 3, 0);
        assert_eq!(inst.duration, 10.0);
        let reps = inst.duration / inst.cycle;
        assert!((reps - reps.round()).abs() < 1e-9 && reps >= 10.0, "{reps}");
        // Elke herhaling begint opnieuw bij de pad.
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
        assert!(!fx.is_long());
        assert_eq!(fx.duration(), 0.5);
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

    /// Welke pads branden op tijd `t` (8 rijen als tekst, '#' = aan).
    fn picture(fx: LightFx, origin: (f32, f32), n: u32, t: f64) -> Vec<String> {
        let inst = Instance::new(fx, origin, 0.0, 1.0, 3, n);
        (0..8).map(|r| (0..8).map(|c| if inst.sample(c as f32, r as f32, t).is_off() { '.' } else { '#' }).collect()).collect()
    }

    #[test]
    fn letters_and_numbers_are_readable() {
        let mid = |fx: LightFx| fx.duration() * 0.5;
        let letter = LightFx::new(Shape::Letter, Rgb::WHITE);
        let a = picture(letter, (3.0, 3.0), 0, mid(letter));
        assert_eq!(a[0], "..###...", "{a:#?}");
        assert_eq!(a[4], ".#####..", "A heeft een dwarsstreep: {a:#?}");
        let b = picture(letter, (3.0, 3.0), 1, mid(letter));
        assert_eq!(b[0], ".####...", "tweede druk = B: {b:#?}");
        // De teller laat bij de 12e druk "12" zien met twee kleine cijfers.
        let counter = LightFx::new(Shape::Counter, Rgb::WHITE);
        let twelve = picture(counter, (0.0, 0.0), 11, mid(counter));
        assert_eq!(twelve[1], ".#..###.", "{twelve:#?}");
        assert_eq!(twelve[5], "###.###.", "{twelve:#?}");
        // Aftellen: eerst een 3, aan het eind een 1.
        let cd = LightFx::new(Shape::Countdown, Rgb::WHITE);
        let three = picture(cd, (3.0, 3.0), 0, cd.duration() * 0.15);
        assert_eq!(three[0], ".#####..", "{three:#?}");
        let one = picture(cd, (3.0, 3.0), 0, cd.duration() * 0.85);
        assert_eq!(one[6], "..###...", "{one:#?}");
    }

    #[test]
    fn icons_cover_the_grid_and_dot_stays_on_the_pad() {
        let smiley = LightFx::new(Shape::Smiley, Rgb::YELLOW);
        let pic = picture(smiley, (0.0, 0.0), 0, smiley.duration() * 0.4);
        assert_eq!(pic[2], "#.#..#.#", "{pic:#?}");
        let dot = LightFx::new(Shape::Dot, Rgb::RED);
        let pic = picture(dot, (5.0, 2.0), 0, 0.1);
        let lit: usize = pic.iter().map(|r| r.matches('#').count()).sum();
        assert_eq!(lit, 1, "alleen de pad zelf: {pic:#?}");
        assert_eq!(&pic[2][5..6], "#");
    }

    #[test]
    fn drawn_light_plays_its_frames_and_can_repeat() {
        use super::super::drawing::{self, DrawFrame, Drawing};
        let mut d = Drawing::new("pijltje");
        d.frames[0].set(2, 2, Rgb::RED);
        d.frames[0].ms = 200;
        let mut f = DrawFrame { ms: 200, ..Default::default() };
        f.set(5, 5, Rgb::GREEN);
        d.frames.push(f);
        drawing::register(&d);
        let fx = LightFx::drawn(d.id);
        assert!((fx.cycle() - 0.4).abs() < 1e-6, "duur = alle beeldjes samen");
        assert!(fx.summary().contains("pijltje"));
        let inst = Instance::new(fx, (0.0, 0.0), 0.0, 1.0, 1, 0);
        assert_eq!(inst.sample(2.0, 2.0, 0.1), Rgb::RED);
        assert!(inst.sample(5.0, 5.0, 0.1).is_off());
        assert_eq!(inst.sample(5.0, 5.0, 0.3), Rgb::GREEN);
        assert!(inst.sample(5.0, 5.0, 0.45).is_off(), "daarna klaar");
        // Langer = opnieuw vanaf het eerste beeldje; zachter = minder fel.
        let long = LightFx { length: 2.0, brightness: 0.5, ..fx };
        let inst = Instance::new(long, (0.0, 0.0), 0.0, 1.0, 1, 0);
        let c = inst.sample(2.0, 2.0, 0.9);
        assert!(c.r > 100 && c.r < 140 && c.g == 0, "{c:?}");
        // Onbekende tekening: niets, maar ook geen fout.
        let missing = Instance::new(LightFx::drawn(12345), (0.0, 0.0), 0.0, 1.0, 1, 0);
        assert!(missing.sample(0.0, 0.0, 0.1).is_off());
    }

    #[test]
    fn edge_layer_lights_only_the_edge_and_stays_as_long_as_chosen() {
        use crate::lights::edge::{EdgeAnim, EdgeLook};
        let look = EdgeLook { anim: EdgeAnim::Steady, stops: Stops::from_slice(&[Rgb::RED]), ..Default::default() };
        let fx = LightFx::edge(&look);
        assert_eq!(fx.shape, Shape::Edge);
        assert!(fx.summary().starts_with("Randlicht"));
        let back = fx.edge_look();
        assert_eq!(back.anim, EdgeAnim::Steady);
        assert_eq!(back.stops.colors[0], Rgb::RED);
        // Twee seconden blijven: rand aan, speelveld niet.
        let fx = LightFx { length: 2.0, ..fx };
        let inst = Instance::new(fx, (3.0, 3.0), 0.0, 1.0, 1, 0);
        assert!(inst.draws_edges());
        let top = inst.sample(3.0, -1.0, 0.5);
        assert!(top.r > 100 && top.g == 0, "{top:?}");
        assert!(inst.sample(8.0, 4.0, 1.5).r > 100, "rechterkolom ook");
        assert!(inst.sample(3.0, 3.0, 0.5).is_off(), "geen licht op de pads zelf");
        assert!(inst.sample(3.0, -1.0, 3.0).is_off(), "na de gekozen tijd uit");
        // Tot de volgende pad: blijft na de tijd gewoon branden.
        let held = Instance::new(LightFx { length: 0.0, latch: 1, ..fx }, (3.0, 3.0), 0.0, 1.0, 1, 0);
        assert!(held.sample(3.0, -1.0, 30.0).r > 100);
    }

    #[test]
    fn drawing_layer_colors_are_independent_and_survive_saving() {
        use super::super::drawing::{self, Drawing};
        let mut d = Drawing::new("eigen randkleuren");
        d.frames[0].set(1, 1, Rgb::WHITE);
        d.frames[0].set_at(0, -1, Rgb::new(0, 100, 0));
        d.frames[0].set_at(8, 0, Rgb::RED);
        d.frames[0].set_at(8, -1, Rgb::RED);
        drawing::register(&d);
        let original = LightFx::drawn(d.id);
        let variant = LightFx { drawing_grid_color: Some(Rgb::GREEN), drawing_edge_color: Some(Rgb::BLUE), ..original };
        let saved: LightFx = serde_json::from_slice(&serde_json::to_vec(&variant).unwrap()).unwrap();
        let sample = |fx| Instance::new(fx, (0.0, 0.0), 0.0, 1.0, 1, 0);
        let recolored = sample(saved);
        assert_eq!(recolored.sample(1.0, 1.0, 0.0), Rgb::GREEN);
        assert_eq!(recolored.sample(0.0, -1.0, 0.0), Rgb::new(0, 0, 100));
        assert_eq!(recolored.sample(8.0, 0.0, 0.0), Rgb::BLUE);
        assert_eq!(recolored.sample(8.0, -1.0, 0.0), Rgb::BLUE);
        assert!(recolored.sample(7.0, -1.0, 0.0).is_off());
        assert_eq!(sample(original).sample(8.0, 0.0, 0.0), Rgb::RED);
        assert_eq!(sample(original).sample(1.0, 1.0, 0.0), Rgb::WHITE);
        // Kleurenpalet over de tekening: verloop van links (rood) naar rechts (blauw), met de
        // getekende helderheid; niet-getekende cellen blijven uit.
        let palette = LightFx { drawing_recolor: true, palette: Palette::Gradient, color: Rgb::RED, color2: Rgb::BLUE, direction: Direction::Right, ..original };
        let saved: LightFx = serde_json::from_slice(&serde_json::to_vec(&palette).unwrap()).unwrap();
        assert!(saved.drawing_recolor);
        let p = sample(saved);
        let left = p.sample(1.0, 1.0, 0.0);
        assert!(left.r > left.b, "links vooral rood: {left:?}");
        let right = p.sample(8.0, 0.0, 0.0);
        assert!(right.b > 200 && right.r < 40, "rechts blauw: {right:?}");
        let dim = p.sample(0.0, -1.0, 0.0);
        assert!(dim.max_channel() <= 100 && !dim.is_off(), "getekende helderheid blijft: {dim:?}");
        assert!(p.sample(7.0, -1.0, 0.0).is_off());
        // Een getekende randlook met kleurenlijst wordt zo'n laag.
        let look = crate::lights::edge::EdgeLook { recolor: true, stops: Stops::from_slice(&[Rgb::GREEN, Rgb::BLUE]), ..crate::lights::edge::EdgeLook::drawn(d.id) };
        let layer = LightFx::edge(&look);
        assert!(layer.drawing_recolor && layer.shape == Shape::Drawing && layer.palette == Palette::Multi);
    }

    #[test]
    fn a_rainbow_over_a_drawing_gives_the_edge_buttons_their_own_colors() {
        use super::super::drawing::{self, Drawing};
        // Rand en pads helemaal aan, zoals veel randtekeningen.
        let mut d = Drawing::new("regenboogrand");
        for r in -1..8 {
            for c in 0..9 {
                d.frames[0].set_at(c, r, Rgb::WHITE);
            }
        }
        drawing::register(&d);
        // Zo zet de Studio "Kleurenpalet" + "Regenboog" (kleur wit = start bij rood, richting Auto).
        let fx = LightFx { drawing_recolor: true, palette: Palette::Rainbow, ..LightFx::drawn(d.id) };
        let edges: Vec<(f32, f32)> = crate::lights::edge::all().iter().map(|&p| crate::lights::pos(p)).collect();
        for origin in [(0.0, 7.0), (3.0, 4.0), (7.0, 0.0)] {
            let inst = Instance::new(fx, origin, 0.0, 1.0, 1, 0);
            let mut hues: Vec<i32> = edges.iter().map(|&(c, r)| (hue_of(inst.sample(c, r, 0.0)) * 36.0).round() as i32).collect();
            hues.sort_unstable();
            hues.dedup();
            assert!(hues.len() >= 4, "vanaf {origin:?}: de rand heeft meer kleuren dan alleen rood: {hues:?}");
            let red = edges.iter().filter(|&&(c, r)| inst.sample(c, r, 0.0) == Rgb::RED).count();
            assert!(red <= 2, "vanaf {origin:?}: {red} randknoppen rood");
        }
    }

    #[test]
    fn an_anchored_layer_starts_from_its_own_pad_whichever_pad_is_pressed() {
        let free = LightFx::new(Shape::Dot, Rgb::RED);
        let mut anchored = free;
        anchored.set_anchor(Some((6, 1)));
        assert_eq!(anchored.anchor_pos(), Some((6.0, 1.0)));
        let saved: LightFx = serde_json::from_slice(&serde_json::to_vec(&anchored).unwrap()).unwrap();
        assert_eq!(saved.anchor, anchored.anchor);
        // Druk op pad (1, 5): het vrije effect brandt daar, het geankerde op (6, 1).
        let a = Instance::new(free, (1.0, 5.0), 0.0, 1.0, 1, 0);
        let b = Instance::new(saved, (1.0, 5.0), 0.0, 1.0, 1, 0);
        assert!(!a.sample(1.0, 5.0, 0.05).is_off());
        assert!(!b.sample(6.0, 1.0, 0.05).is_off());
        assert!(b.sample(1.0, 5.0, 0.05).is_off());
        // Hetzelfde effect: op de ankerpad precies dezelfde kleur als vrij op de ingedrukte pad.
        assert_eq!(a.sample(1.0, 5.0, 0.05), b.sample(6.0, 1.0, 0.05));
        anchored.set_anchor(None);
        assert_eq!(anchored.anchor, 0);
        assert!(!serde_json::to_string(&anchored).unwrap().contains("anchor"));
    }

    #[test]
    fn colors_can_be_read_from_a_layer_and_put_on_another() {
        let red = LightFx::new(Shape::Ripple, Rgb::RED);
        assert_eq!(red.colors(), vec![Rgb::RED]);
        // Twee kleuren op een gewone laag: een verloop, de vorm blijft.
        let two = red.with_colors(&[Rgb::GREEN, Rgb::BLUE]);
        assert_eq!((two.shape, two.palette), (Shape::Ripple, Palette::Gradient));
        assert_eq!(two.colors(), vec![Rgb::GREEN, Rgb::BLUE]);
        // Drie of meer: een kleurenlijst.
        let three = red.with_colors(&[Rgb::GREEN, Rgb::BLUE, Rgb::WHITE]);
        assert!(three.palette.uses_stops());
        assert_eq!(three.colors(), vec![Rgb::GREEN, Rgb::BLUE, Rgb::WHITE]);
        // Eén kleur maakt een verloop weer effen.
        assert_eq!(three.with_colors(&[Rgb::RED]).palette, Palette::Solid);
        // Een tekening: de getekende kleuren, meest gebruikt eerst.
        let mut d = crate::lights::drawing::Drawing::new("kleuren");
        d.id = 0x7123_9001;
        d.frames[0].set(0, 0, Rgb::BLUE);
        d.frames[0].set(1, 0, Rgb::RED);
        d.frames[0].set(2, 0, Rgb::RED);
        crate::lights::drawing::register(&d);
        let drawn = LightFx::drawn(d.id);
        assert_eq!(drawn.colors(), vec![Rgb::RED, Rgb::BLUE]);
        // Nieuwe kleuren op een tekening: vormen blijven, kleuren als verloop; één kleur = effen.
        let recolored = drawn.with_colors(&[Rgb::GREEN, Rgb::WHITE]);
        assert!(recolored.drawing_recolor && recolored.drawing == d.id);
        assert_eq!(recolored.colors(), vec![Rgb::GREEN, Rgb::WHITE]);
        let plain = recolored.with_colors(&[Rgb::GREEN]);
        assert_eq!((plain.drawing_recolor, plain.drawing_grid_color), (false, Some(Rgb::GREEN)));
        assert_eq!(plain.colors(), vec![Rgb::GREEN]);
    }

    #[test]
    fn a_frozen_light_stops_on_its_full_frame_until_the_next_pad() {
        // Een sweep naar links die blijft tot de volgende pad en op het eindbeeld stilstaat.
        let fx = LightFx { latch: 1, freeze: 1.0, direction: Direction::Left, ..LightFx::new(Shape::Sweep, Rgb::RED) };
        assert!(fx.freezes());
        let c = fx.cycle();
        let frame = |i: &Instance, t: f64| (0..64).map(|k| i.sample((k % 8) as f32, (k / 8) as f32, t)).collect::<Vec<_>>();
        // 100 % is bij een sweep leeg (de lijn is van het raster af): het volste punt ligt eerder.
        let full = fx.fullest_point((7.0, 3.0));
        assert!(full > 0.0 && full < 1.0, "{full}");
        let fx = LightFx { freeze: full, ..fx };
        let mut inst = Instance::new(fx, (7.0, 3.0), 0.0, 1.0, 1, 0);
        let end = frame(&inst, c * f64::from(full));
        assert!(end.iter().any(|p| !p.is_off()), "het volle beeld is zichtbaar");
        // Lang daarna: precies hetzelfde beeld, niet uitgedoofd en niet opnieuw begonnen.
        assert_eq!(frame(&inst, c * f64::from(full) + 0.01), frame(&inst, c * 40.0));
        let lit = |f: &[Rgb]| f.iter().filter(|p| !p.is_off()).count();
        assert!(lit(&frame(&inst, c * 40.0)) >= lit(&end));
        // Na de volgende pad dooft hij uit.
        inst.release(c * 40.0);
        assert!(frame(&inst, c * 40.0 + f64::from(fx.fade_out) + 0.5).iter().all(|p| p.is_off()));
        // Zonder blijven doet stilstaan niets.
        assert!(!LightFx { latch: 0, length: 0.0, ..fx }.freezes());
    }

    #[test]
    fn latched_light_keeps_going() {
        let fx = LightFx { latch: 2, ..LightFx::new(Shape::Dot, Rgb::RED) };
        assert!(fx.latched() && fx.is_long());
        let inst = Instance::new(fx, (3.0, 3.0), 0.0, 1.0, 1, 0);
        assert!(!inst.sample(3.0, 3.0, 7200.0).is_off(), "na twee uur nog aan");
        assert!(fx.summary().contains("blijft"));
        assert!(!LightFx::new(Shape::Dot, Rgb::RED).latched());
    }

    #[test]
    fn incoming_plus_arrives_on_the_pressed_pad() {
        let inst = Instance::new(LightFx::new(Shape::IncomingPlus, Rgb::RED), (2.0, 3.0), 0.0, 1.0, 1, 0);
        assert!(!inst.sample(7.0, 7.0, 0.0).is_off());
        assert!(inst.sample(2.0, 3.0, 0.0).is_off());
        let arrival = inst.duration * 0.85;
        for (x, y) in [(2.0, 3.0), (1.0, 3.0), (3.0, 3.0), (2.0, 2.0), (2.0, 4.0)] {
            assert!(!inst.sample(x, y, arrival).is_off());
        }
        assert!(inst.sample(3.0, 4.0, arrival).is_off());
    }

    #[test]
    fn center_sweep_moves_horizontally_and_vertically_at_the_same_time() {
        let fx = LightFx { delay: 0.1, ..LightFx::new(Shape::CenterSweep, Rgb::RED) };
        let inst = Instance::new(fx, (1.0, 6.0), 0.0, 1.0, 1, 0);
        assert!(inst.sample(0.0, 3.0, 0.05).is_off());
        for (t, step) in [(0.01, 0.0), (0.32, 1.0), (0.57, 2.0), (0.8, 3.0)] {
            let now = inst.start + inst.cycle * t;
            let other = 7.0 - step;
            for (x, y) in [(step, 3.0), (other, 4.0), (4.0, step), (3.0, other)] {
                assert!(inst.sample(x, y, now).r > 200);
            }
            assert!(inst.sample(0.0, 0.0, now).is_off());
        }
        assert!(inst.sample(3.0, 3.0, inst.start + inst.duration + 0.01).is_off());
    }

    #[test]
    fn arms_come_in_along_the_row_and_column_then_fade() {
        let fx = LightFx { palette: Palette::Gradient, color: Rgb::WHITE, color2: Rgb::CYAN, size: 2.0, ..LightFx::new(Shape::ArmsIn, Rgb::WHITE) };
        let origin = (2.0, 5.0);
        let inst = Instance::new(fx, origin, 0.0, 1.0, 1, 0);
        let at = |a: f64| inst.start + inst.cycle * a;
        let lit = |c: f32, r: f32, now: f64| !inst.sample(c, r, now).is_off();
        // Begin: alleen koppen ver weg op de rij en kolom van de pad, nooit ernaast.
        let early = at(0.12);
        assert!(lit(7.0, 5.0, early) || lit(6.0, 5.0, early), "rechterarm komt van de rand");
        assert!(!lit(2.0, 5.0, early), "de pad zelf nog uit");
        for r in 0..8 {
            for c in 0..8 {
                if c != 2 && r != 5 {
                    assert!(!lit(c as f32, r as f32, early), "buiten de armen: {c},{r}");
                }
            }
        }
        // De kop is wit, de staart (richting de rand) gaat naar de padkleur.
        let mid = at(0.36);
        let head = (0..8).filter(|&c| c > 2).find(|&c| lit(c as f32, 5.0, mid)).unwrap() as f32;
        let h = inst.sample(head, 5.0, mid);
        let t = inst.sample(head + 1.0, 5.0, mid);
        assert!(h.r > t.r, "kop witter dan de staart: {h:?} {t:?}");
        // Aangekomen: de pad brandt, daarna dooft alles uit.
        assert!(lit(2.0, 5.0, at(0.62)));
        assert!(!lit(2.0, 5.0, inst.start + inst.duration + 0.01));
        // Alleen links en rechts: de kolom blijft donker.
        let only_h = Instance::new(LightFx { direction: Direction::Horizontal, ..fx }, origin, 0.0, 1.0, 1, 0);
        assert!((0..8).all(|r| r == 5 || only_h.sample(2.0, r as f32, at(0.62)).is_off()));
    }

    #[test]
    fn sweeps_follow_all_four_corners_in_both_directions() {
        let origin = (3.0, 4.0);
        for (direction, corner) in [(Direction::UpLeft, (0.0, 0.0)), (Direction::UpRight, (7.0, 0.0)), (Direction::DownLeft, (0.0, 7.0)), (Direction::DownRight, (7.0, 7.0))] {
            for (shape, first, last) in [(Shape::CornerSweep, origin, corner), (Shape::CornerReturn, corner, origin)] {
                let fx = LightFx { direction, ..LightFx::new(shape, Rgb::GREEN) };
                let inst = Instance::new(fx, origin, 0.0, 1.0, 1, 0);
                assert!(!inst.sample(first.0, first.1, 0.0).is_off());
                assert!(inst.sample(last.0, last.1, 0.0).is_off());
                assert!(!inst.sample(last.0, last.1, inst.duration * 0.98).is_off());
                assert!(inst.sample(first.0, first.1, inst.duration * 0.98).is_off());
            }
        }
    }

    #[test]
    fn explicit_duration_starts_after_delay_and_fades_fit_inside_it() {
        let fx = LightFx { length: 0.4, delay: 0.25, fade_in: 1.0, fade_out: 1.0, ..LightFx::new(Shape::Dot, Rgb::RED) };
        let inst = Instance::new(fx, (3.0, 3.0), 1.0, 1.0, 1, 0);
        assert!(inst.sample(3.0, 3.0, 1.24).is_off());
        assert_eq!(inst.sample(3.0, 3.0, 1.45), Rgb::RED);
        assert!(inst.alive(1.64));
        assert!(!inst.alive(1.66));
    }
}
