//! A large library of ready-made light effects. Each preset is a complete `LightFx`;
//! most presets take the pad's own colour, some come with fixed colours (fire, ice…).

use super::fx::{Direction, LightFx, Palette, Shape};
use crate::device::Rgb;
use serde::{Deserialize, Serialize};
use std::sync::OnceLock;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Category {
    Basic,
    Rings,
    Lines,
    Sweeps,
    Rainbow,
    Particles,
    Motion,
    Full,
    Shapes,
    Mirror,
    Drums,
    Themes,
}

impl Category {
    pub const ALL: [Category; 12] = [
        Category::Basic,
        Category::Rings,
        Category::Lines,
        Category::Sweeps,
        Category::Mirror,
        Category::Rainbow,
        Category::Particles,
        Category::Motion,
        Category::Shapes,
        Category::Drums,
        Category::Full,
        Category::Themes,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Category::Basic => "Basis",
            Category::Rings => "Ringen",
            Category::Lines => "Lijnen",
            Category::Sweeps => "Sweeps",
            Category::Rainbow => "Regenboog",
            Category::Particles => "Deeltjes",
            Category::Motion => "Beweging",
            Category::Full => "Hele grid",
            Category::Shapes => "Figuren",
            Category::Mirror => "Beide kanten",
            Category::Drums => "Drums",
            Category::Themes => "Thema's",
        }
    }
}

#[derive(Clone, Debug)]
pub struct Preset {
    pub name: String,
    pub category: Category,
    pub fx: LightFx,
    /// Colour 1 comes from the pad (otherwise the preset's own colour).
    pub pad_color: bool,
    /// Colour 2 comes from the pad (e.g. "white → pad colour").
    pub pad_color2: bool,
}

impl Preset {
    /// The effect for a pad with colour `pad`.
    pub fn apply(&self, pad: Rgb) -> LightFx {
        let mut fx = self.fx;
        if self.pad_color {
            fx.color = pad;
        }
        if self.pad_color2 {
            fx.color2 = pad;
        }
        fx
    }
}

/// A preset saved by the user.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct UserPreset {
    pub name: String,
    pub fx: LightFx,
}

struct B(Preset);

fn p(name: impl Into<String>, category: Category, shape: Shape) -> B {
    B(Preset { name: name.into(), category, fx: LightFx::new(shape, Rgb::CYAN), pad_color: true, pad_color2: false })
}

impl B {
    fn pal(mut self, p: Palette) -> Self {
        self.0.fx.palette = p;
        self
    }
    /// Fixed colours (not the pad colour).
    fn cols(mut self, a: Rgb, b: Rgb) -> Self {
        self.0.fx.color = a;
        self.0.fx.color2 = b;
        self.0.pad_color = false;
        self
    }
    /// Colour 1 fixed, colour 2 = pad colour.
    fn fade_to_pad(mut self, a: Rgb) -> Self {
        self.0.fx.color = a;
        self.0.pad_color = false;
        self.0.pad_color2 = true;
        self
    }
    /// Colour 1 = pad colour, colour 2 fixed.
    fn to(mut self, b: Rgb) -> Self {
        self.0.fx.color2 = b;
        self
    }
    fn dir(mut self, d: Direction) -> Self {
        self.0.fx.direction = d;
        self
    }
    fn speed(mut self, s: f32) -> Self {
        self.0.fx.speed = s;
        self
    }
    fn size(mut self, s: f32) -> Self {
        self.0.fx.size = s;
        self
    }
    fn bright(mut self, b: f32) -> Self {
        self.0.fx.brightness = b;
        self
    }
}

const FIRE_A: Rgb = Rgb::new(255, 20, 0);
const FIRE_B: Rgb = Rgb::new(255, 210, 0);
const ICE_A: Rgb = Rgb::new(0, 60, 255);
const OCEAN_A: Rgb = Rgb::new(0, 30, 200);
const OCEAN_B: Rgb = Rgb::new(0, 255, 200);
const SUNSET_A: Rgb = Rgb::new(255, 0, 120);
const SUNSET_B: Rgb = Rgb::new(255, 160, 0);
const NEON_A: Rgb = Rgb::new(255, 0, 200);
const NEON_B: Rgb = Rgb::new(0, 220, 255);
const FOREST_A: Rgb = Rgb::new(0, 120, 20);
const FOREST_B: Rgb = Rgb::new(180, 255, 0);
const LAVA_A: Rgb = Rgb::new(120, 0, 0);
const LAVA_B: Rgb = Rgb::new(255, 90, 0);

fn build() -> Vec<Preset> {
    use Category as C;
    use Direction::*;
    use Palette::*;
    use Shape::*;
    let w = Rgb::WHITE;
    let list = vec![
        // ---- Basis ----
        p("Gloed", C::Basic, Glow),
        p("Zachte gloed", C::Basic, Glow).size(2.0).speed(0.6),
        p("Korte tik", C::Basic, Glow).size(0.6).speed(2.2),
        p("Wit naar kleur", C::Basic, Glow).pal(Gradient).fade_to_pad(w).size(1.6),
        p("Puls", C::Basic, Pulse),
        p("Snelle puls", C::Basic, Pulse).speed(2.0),
        p("Grote puls", C::Basic, Pulse).size(2.2),
        p("Aanhouden", C::Basic, Hold),
        p("Lang aanhouden", C::Basic, Hold).speed(0.4),
        p("Willekeurige kleur", C::Basic, Glow).pal(Random).size(1.4),
        p("Kleurwissel", C::Basic, Glow).pal(Cycle).size(1.4),
        // ---- Ringen ----
        p("Rimpeling", C::Rings, Ripple),
        p("Dikke rimpeling", C::Rings, Ripple).size(2.0),
        p("Snelle rimpeling", C::Rings, Ripple).speed(1.8),
        p("Trage rimpeling", C::Rings, Ripple).speed(0.55),
        p("Schokgolf", C::Rings, Ripple).pal(Gradient).fade_to_pad(w).size(1.5),
        p("Dubbele ringen", C::Rings, Rings),
        p("Explosie", C::Rings, Burst),
        p("Grote explosie", C::Rings, Burst).size(1.8).speed(0.7),
        p("Implosie", C::Rings, Implode),
        p("Vierkant", C::Rings, Square),
        p("Ruit", C::Rings, Diamond),
        p("Neon-ruit", C::Rings, Diamond).pal(Gradient).cols(NEON_A, NEON_B),
        p("Zonsondergang-ringen", C::Rings, Rings).pal(Gradient).cols(SUNSET_A, SUNSET_B),
        // ---- Lijnen ----
        p("Plus", C::Lines, Plus),
        p("Dikke plus", C::Lines, Plus).size(2.0),
        p("Snelle plus", C::Lines, Plus).speed(2.0),
        p("Kruis", C::Lines, XCross),
        p("Ster", C::Lines, Star),
        p("Rij", C::Lines, Row),
        p("Kolom", C::Lines, Column),
        p("Laser", C::Lines, Laser),
        p("Laser omhoog", C::Lines, Laser).dir(Up),
        p("Laser omlaag", C::Lines, Laser).dir(Down),
        p("Laser naar links", C::Lines, Laser).dir(Left),
        p("Laser naar rechts", C::Lines, Laser).dir(Right),
        p("Komeet", C::Lines, Comet),
        p("Brede komeet", C::Lines, Comet).size(2.2),
        p("Witte komeet", C::Lines, Comet).pal(Gradient).fade_to_pad(w),
        // ---- Sweeps ----
        p("Sweep vanaf pad", C::Sweeps, Sweep),
        p("Brede sweep", C::Sweeps, Sweep).size(2.5),
        p("Sweep omhoog", C::Sweeps, Sweep).dir(Up),
        p("Sweep omlaag", C::Sweeps, Sweep).dir(Down),
        p("Sweep naar links", C::Sweeps, Sweep).dir(Left),
        p("Sweep naar rechts", C::Sweeps, Sweep).dir(Right),
        p("Diagonaal ↙", C::Sweeps, Sweep).dir(DownLeft).size(1.6),
        p("Diagonaal ↘", C::Sweeps, Sweep).dir(DownRight).size(1.6),
        p("Diagonaal ↗", C::Sweeps, Sweep).dir(UpRight).size(1.6),
        p("Diagonaal ↖", C::Sweeps, Sweep).dir(UpLeft).size(1.6),
        p("Verloop-sweep", C::Sweeps, Sweep).pal(Gradient).to(w).size(2.0),
        p("Splitsen", C::Sweeps, Split),
        p("Splitsen verticaal", C::Sweeps, Split).dir(Up),
        p("Wipe", C::Sweeps, Wipe),
        p("Wipe omlaag", C::Sweeps, Wipe).dir(Down),
        p("Gordijn", C::Sweeps, Wipe).dir(Right).pal(Gradient).to(w),
        p("Oceaangolf", C::Sweeps, Sweep).pal(Gradient).cols(OCEAN_A, OCEAN_B).size(2.5),
        // ---- Regenboog ----
        p("Regenboog-sweep", C::Rainbow, Sweep).pal(Rainbow).size(2.5),
        p("Regenboog-diagonaal", C::Rainbow, Sweep).pal(Rainbow).size(3.5).speed(0.8),
        p("Regenboog-wipe", C::Rainbow, Wipe).pal(Rainbow),
        p("Regenboog-split", C::Rainbow, Split).pal(Rainbow).size(2.0),
        p("Regenboog-rimpeling", C::Rainbow, Ripple).pal(Rainbow).size(1.5),
        p("Regenboog-ringen", C::Rainbow, Rings).pal(Rainbow),
        p("Regenboog-explosie", C::Rainbow, Burst).pal(Rainbow).size(1.5),
        p("Regenboog-plus", C::Rainbow, Plus).pal(Rainbow),
        p("Regenboog-ster", C::Rainbow, Star).pal(Rainbow),
        p("Regenboog-komeet", C::Rainbow, Comet).pal(Rainbow).size(1.5),
        p("Regenboog-spiraal", C::Rainbow, Spiral).pal(Rainbow),
        p("Regenboog-radar", C::Rainbow, Radar).pal(Rainbow),
        p("Regenboog-slang", C::Rainbow, Snake).pal(Rainbow).size(1.4),
        p("Regenboog-tunnel", C::Rainbow, Tunnel).pal(RainbowFlow),
        p("Regenboog-rand", C::Rainbow, Border).pal(Rainbow),
        p("Regenboogvloed", C::Rainbow, Fill).pal(RainbowFlow),
        p("Plasma", C::Rainbow, Plasma).pal(RainbowFlow),
        // ---- Deeltjes ----
        p("Regen", C::Particles, Rain),
        p("Zware regen", C::Particles, Rain).size(4.0),
        p("Bellen omhoog", C::Particles, Rain).dir(Up).size(2.0),
        p("Sneeuw", C::Particles, Rain).cols(w, w).speed(0.45).size(4.0).bright(0.7),
        p("Fonkelen", C::Particles, Sparkle),
        p("Sterrenhemel", C::Particles, Sparkle).size(4.0).speed(0.5),
        p("Vonken", C::Particles, Sparkle).pal(Gradient).cols(FIRE_A, FIRE_B).size(2.0),
        p("Confetti", C::Particles, Confetti).pal(Rainbow),
        p("Confetti (kleur)", C::Particles, Confetti),
        p("Vuurwerk", C::Particles, Fireworks).pal(Rainbow),
        p("Vuurwerk (kleur)", C::Particles, Fireworks),
        p("Meteoren", C::Particles, Meteors),
        p("Meteorenregen", C::Particles, Meteors).dir(DownLeft).pal(Gradient).fade_to_pad(w),
        // ---- Beweging ----
        p("Radar", C::Motion, Radar),
        p("Brede radar", C::Motion, Radar).size(2.5),
        p("Spiraal", C::Motion, Spiral),
        p("Draaikolk", C::Motion, Spiral).size(2.0).speed(1.4),
        p("Slang", C::Motion, Snake),
        p("Lange slang", C::Motion, Snake).size(2.2),
        p("Randloop", C::Motion, Border),
        p("Scanner", C::Motion, Scanner),
        p("Scanner horizontaal", C::Motion, Scanner).dir(Right),
        // ---- Hele grid ----
        p("Flits", C::Full, Flash),
        p("Witte flits", C::Full, Flash).cols(w, w),
        p("Stroboscoop", C::Full, Strobe),
        p("Snelle strobe", C::Full, Strobe).size(3.0).speed(1.5),
        p("Dambord", C::Full, Checker),
        p("Vullen", C::Full, Fill),
        p("Verloop van onder", C::Full, Fill).pal(Gradient).to(w),
        p("Tunnel", C::Full, Tunnel),
        p("Equalizer", C::Full, Equalizer).pal(Gradient).cols(Rgb::new(0, 255, 60), Rgb::new(255, 20, 0)),
        p("Equalizer (kleur)", C::Full, Equalizer),
        p("Plasma (kleur)", C::Full, Plasma),
        p("Vuur", C::Full, Plasma).pal(Gradient).cols(FIRE_A, FIRE_B),
        p("Lava", C::Full, Plasma).pal(Gradient).cols(LAVA_A, LAVA_B).speed(0.6),
        p("IJs", C::Full, Plasma).pal(Gradient).cols(ICE_A, w),
        p("Oceaan", C::Full, Plasma).pal(Gradient).cols(OCEAN_A, OCEAN_B),
        p("Bos", C::Full, Plasma).pal(Gradient).cols(FOREST_A, FOREST_B),
        p("Neon", C::Full, Plasma).pal(Gradient).cols(NEON_A, NEON_B),
        p("Zonsondergang", C::Full, Fill).pal(Gradient).cols(SUNSET_A, SUNSET_B),
        p("Hart vullen", C::Full, Heart).size(1.2),
        p("Glitch", C::Full, Glitch),
        p("Regenboog-glitch", C::Full, Glitch).pal(Rainbow),
        // ---- Figuren ----
        p("Hart", C::Shapes, Heart),
        p("Kloppend hart", C::Shapes, Heart).speed(1.6),
        p("Roze hart", C::Shapes, Heart).cols(Rgb::new(255, 30, 120), Rgb::new(255, 160, 200)).pal(Gradient),
        p("Bliksem", C::Shapes, Lightning),
        p("Witte bliksem", C::Shapes, Lightning).pal(Gradient).fade_to_pad(w),
        p("Snelle bliksem", C::Shapes, Lightning).speed(1.8),
        p("Windmolen", C::Shapes, Pinwheel),
        p("Snelle windmolen", C::Shapes, Pinwheel).speed(1.7),
        p("Regenboog-windmolen", C::Shapes, Pinwheel).pal(Rainbow),
        p("Hoeken", C::Shapes, Corners),
        p("Hoeken (verloop)", C::Shapes, Corners).pal(Gradient).to(w),
        p("Zigzag", C::Shapes, Zigzag),
        p("Brede zigzag", C::Shapes, Zigzag).size(2.0),
        p("Stuiterbal", C::Shapes, Bounce),
        p("Grote stuiterbal", C::Shapes, Bounce).size(1.8),
        p("Golven", C::Shapes, Waves),
        p("Hoge golven", C::Shapes, Waves).size(2.0),
        p("Regenboog-golven", C::Shapes, Waves).pal(RainbowFlow),
        p("Baan", C::Shapes, Orbit),
        p("Wijde baan", C::Shapes, Orbit).size(1.6),
        p("Regenboog-baan", C::Shapes, Orbit).pal(RainbowFlow),
        p("Fontein", C::Shapes, Fountain),
        p("Witte fontein", C::Shapes, Fountain).pal(Gradient).fade_to_pad(w),
        p("Regenboog-fontein", C::Shapes, Fountain).pal(Random),
        p("Helix", C::Shapes, Helix),
        p("Brede helix", C::Shapes, Helix).size(1.8),
        p("Helix · beide kanten", C::Shapes, Helix).dir(Horizontal),
        p("Echo", C::Shapes, Echo),
        p("Grote echo", C::Shapes, Echo).size(1.5),
        p("Luiken", C::Shapes, Shutter),
        p("Snelle luiken", C::Shapes, Shutter).speed(1.7),
        p("Digitale regen", C::Full, Matrix).pal(Gradient).cols(Rgb::new(0, 255, 60), Rgb::new(0, 80, 10)),
        p("Digitale regen (kleur)", C::Full, Matrix),
        p("Vlammen", C::Full, Fire).pal(Gradient).cols(FIRE_A, FIRE_B),
        p("Blauwe vlammen", C::Full, Fire).pal(Gradient).cols(Rgb::new(0, 60, 255), Rgb::new(120, 240, 255)),
        p("Vlammen (kleur)", C::Full, Fire),
        p("Oplossen", C::Full, Dissolve),
        p("Oplossen · regenboog", C::Full, Dissolve).pal(Rainbow),
        // ---- Drums: kort en krachtig ----
        p("Kick", C::Drums, Ripple).size(1.4).speed(1.3),
        p("Kick (wit)", C::Drums, Ripple).pal(Gradient).fade_to_pad(w).size(1.2).speed(1.4),
        p("Diepe kick", C::Drums, Burst).size(1.6).speed(0.9),
        p("Snare", C::Drums, Plus).speed(1.5),
        p("Snare-kruis", C::Drums, XCross).speed(1.5),
        p("Clap", C::Drums, Star).speed(1.6),
        p("Hi-hat", C::Drums, Glow).size(0.6).speed(1.8),
        p("Open hi-hat", C::Drums, Glow).size(1.2).speed(1.1),
        p("Crash", C::Drums, Flash).speed(1.2).bright(0.8),
        p("Ride", C::Drums, Sparkle).size(0.8).speed(1.6),
        p("Tom", C::Drums, Square).speed(1.4),
        p("Rimshot", C::Drums, Diamond).speed(1.8),
        p("Shaker", C::Drums, Sparkle).size(0.5).speed(2.0),
        p("808", C::Drums, Tunnel).speed(1.2),
    ];
    let mut out: Vec<Preset> = list.into_iter().map(|b| b.0).collect();

    // ---- Beide kanten: elke vorm met richting ook naar twee/alle kanten ----
    let mirror_shapes = [Sweep, Laser, Comet, Wipe, Split, Zigzag, Waves, Bounce, Rain, Meteors, Scanner, Fill];
    for s in mirror_shapes {
        for d in [Horizontal, Vertical, Outward] {
            for (suffix, pal) in [("", Solid), (" · regenboog", Rainbow)] {
                let mut b = p(format!("{} · {}{suffix}", s.name(), d.name().to_lowercase()), C::Mirror, s).dir(d).pal(pal);
                if s == Sweep || s == Wipe {
                    b = b.size(2.0);
                }
                out.push(b.0);
            }
        }
    }

    // ---- Thema's: vaste kleuren op veel vormen ----
    let themes: [(&str, Palette, Rgb, Rgb); 16] = [
        ("Vuur", Gradient, FIRE_A, FIRE_B),
        ("IJs", Gradient, ICE_A, w),
        ("Neon", Gradient, NEON_A, NEON_B),
        ("Zonsondergang", Gradient, SUNSET_A, SUNSET_B),
        ("Oceaan", Gradient, OCEAN_A, OCEAN_B),
        ("Bos", Gradient, FOREST_A, FOREST_B),
        ("Lava", Gradient, LAVA_A, LAVA_B),
        ("Goud", Gradient, Rgb::new(255, 120, 0), Rgb::new(255, 230, 120)),
        ("Snoep", Gradient, Rgb::new(255, 80, 200), Rgb::new(120, 220, 255)),
        ("Mint", Gradient, Rgb::new(0, 200, 120), Rgb::new(200, 255, 230)),
        ("Paars", Gradient, Rgb::new(90, 0, 255), Rgb::new(255, 0, 255)),
        ("Cyber", Gradient, Rgb::new(255, 230, 0), Rgb::new(0, 255, 255)),
        ("Kers", Gradient, Rgb::new(160, 0, 30), Rgb::new(255, 100, 120)),
        ("Wit", Solid, w, w),
        ("Regenboog", Rainbow, Rgb::RED, w),
        ("Regenboogstroom", RainbowFlow, Rgb::RED, w),
    ];
    let theme_shapes = [
        Glow, Pulse, Ripple, Rings, Burst, Implode, Diamond, Plus, XCross, Star, Laser, Comet, Lightning, Sweep, Split, Wipe, Zigzag, Waves, Rain, Sparkle,
        Confetti, Fireworks, Meteors, Radar, Spiral, Snake, Border, Pinwheel, Bounce, Corners, Heart, Tunnel, Fill, Plasma, Checker, Equalizer, Orbit,
        Fountain, Helix, Echo, Shutter, Fire, Dissolve,
    ];
    for (theme, pal, a, b) in themes {
        for s in theme_shapes {
            let name = format!("{theme} · {}", s.name().to_lowercase());
            if out.iter().any(|x| x.name == name) {
                continue;
            }
            let mut bp = p(name, C::Themes, s).pal(pal).cols(a, b);
            if matches!(s, Sweep | Wipe | Waves) {
                bp = bp.size(2.0);
            }
            out.push(bp.0);
        }
    }
    out
}

/// All built-in presets.
pub fn all() -> &'static [Preset] {
    static PRESETS: OnceLock<Vec<Preset>> = OnceLock::new();
    PRESETS.get_or_init(build)
}

#[cfg_attr(not(test), allow(dead_code))]
pub fn find(name: &str) -> Option<&'static Preset> {
    all().iter().find(|p| p.name == name)
}

/// Which preset matches this effect exactly (for showing the name).
pub fn matching(fx: &LightFx) -> Option<&'static Preset> {
    all().iter().find(|p| {
        let mut a = p.fx;
        let mut b = *fx;
        if p.pad_color {
            a.color = Rgb::BLACK;
            b.color = Rgb::BLACK;
        }
        if p.pad_color2 || !p.fx.palette.uses_second_color() {
            a.color2 = Rgb::BLACK;
            b.color2 = Rgb::BLACK;
        }
        a == b
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lights::fx::Instance;

    #[test]
    fn many_unique_presets_that_all_light_up() {
        let list = all();
        assert!(list.len() >= 600, "{} presets", list.len());
        for (i, a) in list.iter().enumerate() {
            assert!(list[i + 1..].iter().all(|b| b.name != a.name), "dubbele naam {}", a.name);
            let fx = a.apply(Rgb::new(255, 0, 140));
            let inst = Instance::new(fx, (7.0, 0.0), 0.0, 1.0, 9, 0);
            let lit = (0..30).any(|s| {
                let t = inst.duration * s as f64 / 30.0;
                (0..64).any(|k| !inst.sample((k % 8) as f32, (k / 8) as f32, t).is_off())
            });
            assert!(lit, "preset {} geeft geen licht", a.name);
        }
        for c in Category::ALL {
            assert!(list.iter().filter(|p| p.category == c).count() >= 6, "{c:?} te klein");
        }
    }

    #[test]
    fn presets_are_recognised() {
        let p = find("Regenboog-sweep").unwrap();
        let fx = p.apply(Rgb::RED);
        assert_eq!(matching(&fx).map(|m| m.name.as_str()), Some("Regenboog-sweep"));
    }
}
