//! A large library of ready-made light effects. Each preset is a complete `LightFx`;
//! most presets take the pad's own colour, some come with fixed colours (fire, ice…).

use super::fx::{Direction, LightFx, Palette, Shape};
use crate::device::Rgb;
use serde::{Deserialize, Serialize};
use std::sync::OnceLock;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Category {
    // De grote lijst (`library`)
    Waves,
    Turning,
    Strokes,
    Paths,
    Mosaic,
    Orbits,
    Falling,
    Beams,
    Flow,
    Rhythm,
    Pictures,
    Games,
    // Klassiek
    Patterns,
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
    OneButton,
    Icons,
    Text,
    Latch,
    Together,
    Sequence,
}

impl Category {
    /// De soorten van de grote lijst.
    pub const PATTERNS: [Category; 12] = [
        Category::Waves,
        Category::Turning,
        Category::Strokes,
        Category::Paths,
        Category::Mosaic,
        Category::Orbits,
        Category::Falling,
        Category::Beams,
        Category::Flow,
        Category::Rhythm,
        Category::Pictures,
        Category::Games,
    ];

    /// De klassieke soorten: vaste vormen in veel kleuren.
    pub const CLASSIC: [Category; 19] = [
        Category::Patterns,
        Category::Basic,
        Category::OneButton,
        Category::Rings,
        Category::Lines,
        Category::Sweeps,
        Category::Mirror,
        Category::Rainbow,
        Category::Particles,
        Category::Motion,
        Category::Shapes,
        Category::Icons,
        Category::Text,
        Category::Drums,
        Category::Full,
        Category::Latch,
        Category::Together,
        Category::Sequence,
        Category::Themes,
    ];

    /// De vaste naam (ook voor zoeken en de MCP-server); op het scherm staat `label`.
    pub fn name(self) -> &'static str {
        match self {
            Category::Waves => "Golven",
            Category::Turning => "Draaien",
            Category::Strokes => "Vegen",
            Category::Paths => "Paden",
            Category::Mosaic => "Mozaïek",
            Category::Orbits => "Banen",
            Category::Falling => "Vuurwerk en vallen",
            Category::Beams => "Laserlijnen",
            Category::Flow => "Stroming",
            Category::Rhythm => "Ritme",
            Category::Pictures => "Plaatjes",
            Category::Games => "Spelletjes",
            Category::Patterns => "Vormen & beweging",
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
            Category::OneButton => "Eén knop",
            Category::Icons => "Iconen",
            Category::Text => "Cijfers en letters",
            Category::Latch => "Blijven staan",
            Category::Together => "Combinaties",
            Category::Sequence => "Na elkaar",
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
    /// Extra lagen die tegelijk (of met een wachttijd: na elkaar) meespelen.
    pub extra: Vec<Preset>,
    /// Waar je op kunt zoeken, in kleine letters.
    search: String,
    /// Hetzelfde in het Engels, pas gemaakt als er in het Engels gezocht wordt.
    search_english: OnceLock<String>,
}

impl Preset {
    /// Een patroon uit de grote lijst.
    pub(super) fn pattern(name: String, category: Category, fx: LightFx, pad_color: bool, words: &str) -> Self {
        let search = format!("{name} {} {words}", category.name()).to_lowercase();
        Self { name, category, fx, pad_color, pad_color2: false, extra: Vec::new(), search, search_english: OnceLock::new() }
    }

    /// Komt elk woord van de (al klein geschreven) zoekvraag voor?
    pub fn matches(&self, query: &str) -> bool {
        query.split_whitespace().all(|w| self.search.contains(w))
    }

    /// Zoeken op het scherm: in een Engelse app vinden de Engelse én de Nederlandse woorden hem.
    pub fn matches_shown(&self, query: &str) -> bool {
        if !crate::i18n::english() {
            return self.matches(query);
        }
        let english = self.search_english.get_or_init(|| super::names::search_words(self, &self.search));
        query.split_whitespace().all(|w| english.contains(w) || self.search.contains(w))
    }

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

    /// Alle lagen voor een pad met kleur `pad` (de eerste is `apply`).
    pub fn apply_all(&self, pad: Rgb) -> Vec<LightFx> {
        std::iter::once(self.apply(pad)).chain(self.extra.iter().map(|e| e.apply(pad))).collect()
    }
}

/// A preset saved by the user.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct UserPreset {
    pub name: String,
    pub fx: LightFx,
}

/// Een exacte kopie van de instellingen, inclusief eventuele combinaties en vaste kleuren.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LightFavorite {
    pub name: String,
    pub layers: Vec<LightFx>,
    #[serde(default, skip_serializing_if = "super::LayerOrder::is_together")]
    pub order: super::LayerOrder,
}

struct B(Preset);

fn p(name: impl Into<String>, category: Category, shape: Shape) -> B {
    B(Preset { name: name.into(), category, fx: LightFx::new(shape, Rgb::CYAN), pad_color: true, pad_color2: false, extra: Vec::new(), search: String::new(), search_english: OnceLock::new() })
}

/// Een laag voor een combinatie (naam en categorie komen van de combinatie).
fn l(shape: Shape) -> B {
    p("", Category::Together, shape)
}

/// Meerdere lagen als één preset.
fn combo(name: impl Into<String>, category: Category, layers: Vec<B>) -> B {
    let mut it = layers.into_iter();
    let mut first = it.next().expect("minstens één laag").0;
    first.name = name.into();
    first.category = category;
    first.extra = it.map(|b| b.0).collect();
    B(first)
}

impl B {
    fn neon(mut self) -> Self {
        self.0.fx.neon = true;
        self
    }
    fn latch(mut self, g: u8) -> Self {
        self.0.fx.latch = g;
        self
    }
    fn wait(mut self, s: f32) -> Self {
        self.0.fx.delay = s;
        self
    }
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

fn movement_presets() -> Vec<Preset> {
    use Direction::*;
    use Shape::*;
    let c = Category::Patterns;
    let starters = [
        ("Inkomende plus", IncomingPlus, Auto),
        ("Sweep naar hoek linksboven", CornerSweep, UpLeft),
        ("Sweep naar hoek rechtsboven", CornerSweep, UpRight),
        ("Sweep naar hoek linksonder", CornerSweep, DownLeft),
        ("Sweep naar hoek rechtsonder", CornerSweep, DownRight),
        ("Sweep vanaf hoek linksboven", CornerReturn, UpLeft),
        ("Sweep vanaf hoek rechtsboven", CornerReturn, UpRight),
        ("Sweep vanaf hoek linksonder", CornerReturn, DownLeft),
        ("Sweep vanaf hoek rechtsonder", CornerReturn, DownRight),
        ("Plus van links", IncomingPlus, Right),
        ("Plus van rechts", IncomingPlus, Left),
        ("Plus van boven", IncomingPlus, Down),
        ("Plus van onder", IncomingPlus, Up),
        ("Kruis naar de pad", CrossIn, Auto),
        ("Accordeon", Accordion, Auto),
        ("Ritssluiting", Zipper, Auto),
        ("Zandloper", Hourglass, Auto),
        ("Stuiterstraal", Ricochet, DownRight),
        ("Tegelcascade", TileCascade, Auto),
    ];
    let mut out: Vec<_> = starters.iter().map(|&(name, shape, dir)| p(name, c, shape).dir(dir).0).collect();
    out.insert(0, p("Sweep naar het midden", c, CenterSweep).0);
    // Het effect uit de xenogenesis-opname van 6 december: armen met een witte kop en een staart in
    // de padkleur komen over de rij en kolom van de pad binnen, daarna dooft het kruis uit.
    let arms = || l(ArmsIn).fade_to_pad(Rgb::WHITE).pal(Palette::Gradient).size(2.0);
    let arm_presets: Vec<(&str, B)> = vec![
        ("Armen naar de pad", arms()),
        ("Armen naar de pad · links en rechts", arms().dir(Horizontal)),
        ("Armen naar de pad · boven en onder", arms().dir(Vertical)),
        ("Armen naar de pad · diagonaal", arms().dir(UpLeft)),
        ("Armen naar de pad · snel", arms().speed(1.6)),
        ("Armen naar de pad · rustig", arms().speed(0.6)),
        ("Armen naar de pad · lange staart", arms().size(3.5)),
        ("Armen naar de pad · korte staart", arms().size(0.8)),
        ("Armen naar de pad · ijs", l(ArmsIn).cols(Rgb::WHITE, ICE_A).pal(Palette::Gradient).size(2.0)),
        ("Armen naar de pad · vuur", l(ArmsIn).cols(FIRE_B, FIRE_A).pal(Palette::Gradient).size(2.0)),
    ];
    for (i, (name, b)) in arm_presets.into_iter().enumerate() {
        let mut preset = b.0;
        preset.name = name.into();
        preset.category = c;
        out.insert(1 + i, preset);
    }
    let end = ArmsIn.base_duration() as f32;
    out.push(combo("Armen naar de pad · twee keer", c, vec![arms(), arms().wait(end)]).0);
    out.push(combo("Armen naar de pad · daarna uit elkaar", c, vec![arms(), l(Plus).wait(end * 0.6).bright(0.8)]).0);
    out.push(combo("Armen naar de pad · recht en diagonaal", c, vec![arms(), arms().dir(UpLeft).wait(end * 0.5)]).0);
    let corners = [UpLeft, UpRight, DownRight, DownLeft];
    out.push(combo("Sweep naar alle vier hoeken", c, corners.map(|dir| l(CornerSweep).dir(dir)).into()).0);
    out.push(combo("Sweep vanaf alle vier hoeken", c, corners.map(|dir| l(CornerReturn).dir(dir)).into()).0);
    out.push(combo("Hoeksweep met de klok mee", c, corners.into_iter().enumerate().map(|(i, dir)| l(CornerSweep).dir(dir).wait(i as f32 * 0.35)).collect()).0);
    let followers = [Ripple, Diamond, XCross, Laser, Spiral, Sparkle, Shutter, Frame, Orbit, Star, Stack, Border];
    for (name, shape, dir) in starters {
        let lead = || l(shape).dir(dir);
        for follow in followers {
            let second = || l(follow).bright(0.7);
            let end = shape.base_duration() as f32;
            let follow_name = follow.name().to_lowercase();
            out.push(combo(format!("{name} + {follow_name}"), c, vec![lead(), second()]).0);
            out.push(combo(format!("{name}, dan {follow_name}"), c, vec![lead(), second().wait(end)]).0);
            out.push(combo(format!("{name}, {follow_name}, terug"), c, vec![lead(), second().wait(end * 0.6), lead().wait(end * 1.4)]).0);
        }
    }
    out
}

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
        // ---- Cijfers en letters ----
        p("Aftellen", C::Text, Countdown),
        p("Snel aftellen", C::Text, Countdown).speed(1.8),
        p("Langzaam aftellen", C::Text, Countdown).speed(0.6),
        p("Aftellen · wit", C::Text, Countdown).cols(w, w),
        p("Aftellen · kleurwissel", C::Text, Countdown).pal(Cycle),
        p("Aftellen · regenboog", C::Text, Countdown).pal(Rainbow),
        p("Aftellen · neon", C::Text, Countdown).neon(),
        p("Teller", C::Text, Counter),
        p("Teller · wit", C::Text, Counter).cols(w, w),
        p("Teller · kleurwissel", C::Text, Counter).pal(Cycle),
        p("Teller · regenboog", C::Text, Counter).pal(Rainbow),
        p("Teller · neon", C::Text, Counter).neon(),
        p("Snelle teller", C::Text, Counter).speed(2.0),
        p("Letters", C::Text, Letter),
        p("Letters · wit", C::Text, Letter).cols(w, w),
        p("Letters · kleurwissel", C::Text, Letter).pal(Cycle),
        p("Letters · regenboog", C::Text, Letter).pal(Rainbow),
        p("Letters · willekeurig", C::Text, Letter).pal(Random),
        p("Letters · neon", C::Text, Letter).neon(),
        p("Snelle letters", C::Text, Letter).speed(2.0),
        // ---- Nieuwe bewegingen ----
        p("Klok", C::Motion, Clock),
        p("Snelle klok", C::Motion, Clock).speed(2.0),
        p("Lange wijzer", C::Motion, Clock).size(2.0),
        p("Klok · regenboog", C::Motion, Clock).pal(Rainbow),
        p("Laden", C::Motion, Spinner),
        p("Grote laadring", C::Motion, Spinner).size(2.0),
        p("Snel laden", C::Motion, Spinner).speed(2.0),
        p("Laden · regenboog", C::Motion, Spinner).pal(RainbowFlow),
        p("Propeller", C::Motion, Propeller),
        p("Dikke propeller", C::Motion, Propeller).size(1.8),
        p("Snelle propeller", C::Motion, Propeller).speed(2.0),
        p("Propeller · regenboog", C::Motion, Propeller).pal(Rainbow),
        p("Spot", C::Motion, Spotlight),
        p("Grote spot", C::Motion, Spotlight).size(1.8),
        p("Snelle spot", C::Motion, Spotlight).speed(1.8),
        p("Witte spot", C::Motion, Spotlight).pal(Gradient).fade_to_pad(w),
        p("Typemachine", C::Motion, Typewriter),
        p("Snelle typemachine", C::Motion, Typewriter).speed(2.0),
        p("Typemachine · regenboog", C::Motion, Typewriter).pal(Rainbow),
        p("Hartslag", C::Motion, Heartbeat),
        p("Snelle hartslag", C::Motion, Heartbeat).speed(1.8),
        p("Hartslag · groen", C::Motion, Heartbeat).cols(Rgb::new(0, 255, 60), w),
        p("Hartslag · rood", C::Motion, Heartbeat).cols(Rgb::RED, w),
        // ---- Nieuwe deeltjes ----
        p("Sterrenveld", C::Particles, Starfield),
        p("Warp", C::Particles, Starfield).speed(1.8).pal(Gradient).fade_to_pad(w),
        p("Sterrenveld · wit", C::Particles, Starfield).cols(w, w),
        p("Sterrenveld · regenboog", C::Particles, Starfield).pal(Rainbow),
        p("Sneeuwvlokken", C::Particles, Snow).cols(w, w),
        p("Sneeuwvlokken (kleur)", C::Particles, Snow),
        p("Sneeuwstorm", C::Particles, Snow).cols(w, w).size(1.8).speed(1.6),
        p("Zeepbellen", C::Particles, Bubbles),
        p("Grote zeepbellen", C::Particles, Bubbles).size(2.0),
        p("Zeepbellen · regenboog", C::Particles, Bubbles).pal(Random),
        p("Ruis", C::Particles, Noise).cols(w, w),
        p("Ruis (kleur)", C::Particles, Noise),
        p("Gekleurde ruis", C::Particles, Noise).pal(Rainbow),
        // ---- Nieuw op de grid ----
        p("Gordijn dicht", C::Sweeps, Curtain),
        p("Snel gordijn", C::Sweeps, Curtain).speed(1.8),
        p("Gordijn · verloop", C::Sweeps, Curtain).pal(Gradient).to(w),
        p("Strepen", C::Sweeps, Stripes),
        p("Brede strepen", C::Sweeps, Stripes).size(2.0),
        p("Strepen omhoog", C::Sweeps, Stripes).dir(Up),
        p("Strepen naar rechts", C::Sweeps, Stripes).dir(Right),
        p("Strepen · regenboog", C::Sweeps, Stripes).pal(Rainbow),
        p("Snoepstok", C::Sweeps, Stripes).cols(Rgb::RED, w).pal(Gradient).dir(DownRight),
        p("Stapelen", C::Full, Stack),
        p("Hoge stapel", C::Full, Stack).size(2.0),
        p("Lage stapel", C::Full, Stack).size(0.5),
        p("Stapelen · regenboog", C::Full, Stack).pal(Rainbow),
        p("Stapelen · verloop", C::Full, Stack).pal(Gradient).to(w),
    ];
    let mut out: Vec<Preset> = movement_presets();
    out.extend(list.into_iter().map(|b| b.0));

    // ---- Eén knop: alleen (of rond) de pad zelf, in veel uitvoeringen ----
    let one = [(Dot, ""), (Blink, ""), (Breathe, ""), (Crosshair, ""), (Frame, ""), (Hold, " (zacht)"), (Glow, " (kort)")];
    for (s, extra) in one {
        let base = format!("{}{extra}", s.name());
        let variants: [(&str, B); 9] = [
            ("", p("", C::OneButton, s)),
            (" · wit", p("", C::OneButton, s).cols(w, w)),
            (" · willekeurig", p("", C::OneButton, s).pal(Random)),
            (" · kleurwissel", p("", C::OneButton, s).pal(Cycle)),
            (" · neon", p("", C::OneButton, s).neon()),
            (" · groot", p("", C::OneButton, s).size(2.0)),
            (" · snel", p("", C::OneButton, s).speed(2.0)),
            (" · langzaam", p("", C::OneButton, s).speed(0.5)),
            (" · zacht", p("", C::OneButton, s).bright(0.45)),
        ];
        for (suffix, mut b) in variants {
            b.0.name = format!("{base}{suffix}");
            if !out.iter().any(|x| x.name == b.0.name) {
                out.push(b.0);
            }
        }
    }

    // ---- Iconen: plaatjes op de hele grid ----
    let icons: [(Shape, Rgb, Rgb); 7] = [
        (Smiley, Rgb::new(255, 220, 0), Rgb::new(255, 140, 0)),
        (MusicNote, Rgb::new(0, 200, 255), Rgb::new(170, 0, 255)),
        (Check, Rgb::new(0, 255, 60), Rgb::new(0, 160, 40)),
        (Crown, Rgb::new(255, 200, 0), Rgb::new(255, 120, 0)),
        (Sun, Rgb::new(255, 220, 0), Rgb::new(255, 80, 0)),
        (Moon, Rgb::new(200, 220, 255), Rgb::new(60, 80, 255)),
        (Flower, Rgb::new(255, 60, 160), Rgb::new(40, 200, 40)),
    ];
    for (s, a, b) in icons {
        let n = s.name();
        out.push(p(n, C::Icons, s).cols(a, b).0);
        out.push(p(format!("{n} · verloop"), C::Icons, s).pal(Gradient).cols(a, b).0);
        out.push(p(format!("{n} · padkleur"), C::Icons, s).0);
        out.push(p(format!("{n} · regenboog"), C::Icons, s).pal(Rainbow).0);
        out.push(p(format!("{n} · kleurwissel"), C::Icons, s).pal(Cycle).0);
        out.push(p(format!("{n} · neon"), C::Icons, s).cols(a, b).neon().0);
        out.push(p(format!("{n} · wit"), C::Icons, s).cols(w, w).0);
        out.push(p(format!("{n} · kort"), C::Icons, s).cols(a, b).speed(2.0).0);
    }
    for d in [Up, Down, Left, Right, UpLeft, UpRight, DownLeft, DownRight] {
        let dn = d.name().to_lowercase();
        out.push(p(format!("Pijl {dn}"), C::Icons, Arrow).dir(d).0);
        out.push(p(format!("Pijl {dn} · regenboog"), C::Icons, Arrow).dir(d).pal(Rainbow).0);
        out.push(p(format!("Dikke pijl {dn}"), C::Icons, Arrow).dir(d).size(2.0).0);
    }
    out.push(p("Pijl vanaf de pad", C::Icons, Arrow).0);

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
        Glow, Pulse, Ripple, Rings, Burst, Implode, Diamond, Plus, XCross, Star, Laser, Comet, Lightning, Sweep, Split, Wipe, Zigzag, Waves, Rain, Sparkle, Confetti, Fireworks, Meteors, Radar,
        Spiral, Snake, Border, Pinwheel, Bounce, Corners, Heart, Tunnel, Fill, Plasma, Checker, Equalizer, Orbit, Fountain, Helix, Echo, Shutter, Fire, Dissolve, Dot, Blink, Breathe, Crosshair,
        Frame, Smiley, MusicNote, Check, Crown, Sun, Moon, Flower, Arrow, Countdown, Counter, Letter, Clock, Spinner, Propeller, Spotlight, Typewriter, Heartbeat, Starfield, Snow, Bubbles, Noise,
        Curtain, Stack, Stripes,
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

    // ---- Blijven staan: het licht blijft tot een pad in dezelfde groep het overneemt ----
    let latch_shapes = [
        Dot, Glow, Hold, Breathe, Blink, Pulse, Crosshair, Frame, Radar, Spinner, Clock, Propeller, Spotlight, Pinwheel, Orbit, Border, Tunnel, Plasma, Equalizer, Fire, Waves, Stripes, Noise,
        Sparkle, Matrix, Rain, Snow, Starfield, Bubbles, Heart, Smiley, MusicNote, Check, Crown, Sun, Moon, Flower, Spiral, Scanner, Strobe, Checker, Glitch, Curtain, Shutter,
    ];
    for s in latch_shapes {
        let n = s.name();
        out.push(p(format!("{n} · blijft"), C::Latch, s).latch(1).0);
        out.push(p(format!("{n} · blijft · regenboog"), C::Latch, s).pal(RainbowFlow).latch(1).0);
        out.push(p(format!("{n} · blijft · neon"), C::Latch, s).neon().latch(1).0);
        out.push(p(format!("{n} · blijft · zacht"), C::Latch, s).bright(0.4).latch(1).0);
    }

    // ---- Combinaties: meerdere effecten tegelijk ----
    let together = vec![
        combo("Kick + flits", C::Together, vec![l(Ripple).size(1.4), l(Flash).bright(0.45)]),
        combo("Explosie + vonken", C::Together, vec![l(Burst), l(Sparkle).pal(Gradient).cols(FIRE_A, FIRE_B).size(2.0)]),
        combo("Vuurwerkshow", C::Together, vec![l(Fireworks).pal(Rainbow), l(Confetti).pal(Rainbow).bright(0.6)]),
        combo("Bliksem + flits", C::Together, vec![l(Lightning).pal(Gradient).fade_to_pad(w), l(Flash).cols(w, w).bright(0.5)]),
        combo("Hart + ringen", C::Together, vec![l(Heart), l(Rings).bright(0.6)]),
        combo("Kader + kruis", C::Together, vec![l(Frame), l(XCross)]),
        combo("Radar + stip", C::Together, vec![l(Radar), l(Dot).cols(w, w)]),
        combo("Smiley + confetti", C::Together, vec![l(Smiley).cols(Rgb::new(255, 220, 0), w), l(Confetti).pal(Rainbow).bright(0.5)]),
        combo("Sterrenveld + flits", C::Together, vec![l(Starfield).pal(Gradient).fade_to_pad(w), l(Flash).bright(0.35)]),
        combo("Laserkruis", C::Together, vec![l(Laser).dir(Horizontal), l(Laser).dir(Vertical)]),
        combo("Vier lasers", C::Together, vec![l(Laser).dir(Up), l(Laser).dir(Down), l(Laser).dir(Left), l(Laser).dir(Right)]),
        combo("Onweer", C::Together, vec![l(Rain).cols(Rgb::new(60, 120, 255), w), l(Lightning).cols(w, w)]),
        combo("Spiraal + fonkelen", C::Together, vec![l(Spiral), l(Sparkle).cols(w, w).bright(0.6)]),
        combo("Tunnel + strobe", C::Together, vec![l(Tunnel), l(Strobe).bright(0.35)]),
        combo("Winternacht", C::Together, vec![l(Snow).cols(w, w), l(Moon).cols(Rgb::new(200, 220, 255), Rgb::new(60, 80, 255)).bright(0.6)]),
        combo("Zonnestralen", C::Together, vec![l(Sun).cols(Rgb::new(255, 220, 0), Rgb::new(255, 80, 0)), l(Star).cols(Rgb::new(255, 160, 0), w)]),
        combo("Bloemenwei", C::Together, vec![l(Flower).cols(Rgb::new(255, 60, 160), Rgb::new(40, 200, 40)), l(Bubbles).pal(Random).bright(0.5)]),
        combo("Kroning", C::Together, vec![l(Crown).cols(Rgb::new(255, 200, 0), w), l(Sparkle).cols(Rgb::new(255, 230, 120), w)]),
        combo("Goed zo", C::Together, vec![l(Check).cols(Rgb::new(0, 255, 60), w), l(Flash).cols(Rgb::new(0, 255, 60), w).bright(0.35)]),
        combo("Echo + stip", C::Together, vec![l(Echo), l(Dot).cols(w, w)]),
        combo("Hartslag + puls", C::Together, vec![l(Heartbeat).cols(Rgb::RED, w), l(Pulse).cols(Rgb::RED, w).bright(0.5)]),
        combo("Vuur en vonken", C::Together, vec![l(Fire).pal(Gradient).cols(FIRE_A, FIRE_B), l(Sparkle).cols(FIRE_B, w).bright(0.6)]),
        combo("Disco", C::Together, vec![l(Spotlight).pal(RainbowFlow), l(Checker).pal(Cycle).bright(0.35), l(Sparkle).cols(w, w).bright(0.5)]),
        combo("Neon-explosie", C::Together, vec![l(Burst).neon(), l(Rings).neon().bright(0.7)]),
        combo("Muziek", C::Together, vec![l(MusicNote), l(Equalizer).bright(0.35)]),
    ];
    out.extend(together.into_iter().map(|b| b.0));
    // Elk paar uit deze vormen, tegelijk.
    let pairs = [Ripple, Plus, XCross, Sparkle, Dot, Frame, Radar, Diamond, Square, Star];
    for (i, a) in pairs.iter().enumerate() {
        for b in &pairs[i + 1..] {
            out.push(combo(format!("{} + {}", a.name(), b.name().to_lowercase()), C::Together, vec![l(*a), l(*b)]).0);
        }
    }

    // ---- Na elkaar: het tweede effect begint als het eerste bijna klaar is ----
    let sequence = vec![
        combo("Golf na golf", C::Sequence, vec![l(Ripple), l(Ripple).wait(0.3), l(Ripple).wait(0.6)]),
        combo("Drie flitsen", C::Sequence, vec![l(Flash), l(Flash).wait(0.25), l(Flash).wait(0.5)]),
        combo("Aftellen + vuurwerk", C::Sequence, vec![l(Countdown).cols(w, w), l(Fireworks).pal(Rainbow).wait(2.4)]),
        combo("Sweep heen en terug", C::Sequence, vec![l(Sweep).dir(Right).size(2.0), l(Sweep).dir(Left).size(2.0).wait(0.8)]),
        combo("Rondje lasers", C::Sequence, vec![l(Laser).dir(Up), l(Laser).dir(Right).wait(0.15), l(Laser).dir(Down).wait(0.3), l(Laser).dir(Left).wait(0.45)]),
        combo("Stapel en flits", C::Sequence, vec![l(Stack), l(Flash).cols(w, w).wait(2.2)]),
        combo("Typen en wissen", C::Sequence, vec![l(Typewriter), l(Dissolve).wait(1.9)]),
        combo("Vinkje na laden", C::Sequence, vec![l(Spinner), l(Check).cols(Rgb::new(0, 255, 60), w).wait(1.1)]),
        combo("Echo-trap", C::Sequence, vec![l(Square), l(Diamond).wait(0.4), l(Ripple).wait(0.8)]),
    ];
    out.extend(sequence.into_iter().map(|b| b.0));
    let openers = [Plus, XCross, Implode, Glow, Flash, Laser, Diamond, Square, Lightning, Dot];
    let followers = [Ripple, Burst, Sparkle, Confetti, Rings, Star, Fireworks, Diamond];
    for a in openers {
        for b in followers {
            if a == b {
                continue;
            }
            let delay = (a.base_duration() * 0.6) as f32;
            out.push(combo(format!("{}, dan {}", a.name(), b.name().to_lowercase()), C::Sequence, vec![l(a), l(b).wait(delay)]).0);
        }
    }
    out
}

/// Alle ingebouwde presets: eerst de grote lijst, dan de klassieke.
pub fn all() -> &'static [Preset] {
    static PRESETS: OnceLock<Vec<Preset>> = OnceLock::new();
    PRESETS.get_or_init(|| {
        let mut list = super::library::build();
        let mut classic = build();
        for p in &mut classic {
            let corner = if matches!(p.fx.shape, Shape::CornerSweep | Shape::CornerReturn) { "hoeksweep" } else { "" };
            p.search = format!("{} {} {} {corner} klassiek", p.name, p.fx.shape.name(), p.category.name()).to_lowercase();
        }
        list.extend(classic);
        list
    })
}

/// De grote lijst, zonder de klassieke.
pub fn patterns() -> &'static [Preset] {
    let list = all();
    &list[..list.partition_point(|p| p.fx.shape == Shape::Pattern)]
}

#[cfg_attr(not(test), allow(dead_code))]
pub fn find(name: &str) -> Option<&'static Preset> {
    all().iter().find(|p| p.name == name)
}

/// Which preset matches this effect exactly (for showing the name).
pub fn matching(fx: &LightFx) -> Option<&'static Preset> {
    all().iter().filter(|p| p.fx.shape == fx.shape && p.fx.pattern == fx.pattern).find(|p| {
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
        let mut names = std::collections::HashSet::new();
        for a in list {
            assert!(names.insert(&a.name), "dubbele naam {}", a.name);
            // De patronen hebben een eigen test in `library`.
            if a.fx.shape == Shape::Pattern {
                continue;
            }
            for fx in a.apply_all(Rgb::new(255, 0, 140)) {
                let inst = Instance::new(fx, (7.0, 0.0), 0.0, 1.0, 9, 0);
                // Een blijvend licht duurt een uur: kijk naar de eerste twee animaties.
                let span = if fx.latched() { inst.cycle * 2.0 } else { inst.duration };
                let lit = (0..30).any(|s| {
                    let t = inst.start + span * s as f64 / 30.0;
                    (0..64).any(|k| !inst.sample((k % 8) as f32, (k / 8) as f32, t).is_off())
                });
                assert!(lit, "preset {} geeft geen licht", a.name);
            }
        }
        for c in Category::PATTERNS.into_iter().chain(Category::CLASSIC) {
            assert!(list.iter().filter(|p| p.category == c).count() >= 6, "{c:?} te klein");
        }
    }

    #[test]
    fn far_more_presets_with_latches_and_combinations() {
        let list = all();
        assert!(list.len() >= 12_000, "{} presets", list.len());
        eprintln!("{} presets, {} vormen", list.len(), Shape::ALL.len());
        let latch = find("Stip · blijft").unwrap();
        assert!(latch.fx.latched());
        let seq = find("Plus, dan rimpeling").unwrap().apply_all(Rgb::RED);
        assert_eq!(seq.len(), 2);
        assert!(seq[1].delay > 0.0, "de rimpeling komt na de plus");
        assert_eq!(seq[0].color, Rgb::RED, "neemt de padkleur aan");
        let four = find("Vier lasers").unwrap().apply_all(Rgb::BLUE);
        assert_eq!(four.len(), 4);
        // Elke vorm komt in minstens één preset voor.
        for s in Shape::ALL {
            assert!(list.iter().any(|p| p.fx.shape == s || p.extra.iter().any(|e| e.fx.shape == s)), "{s:?} zit in geen enkele preset");
        }
    }

    #[test]
    fn search_finds_shape_color_and_movement() {
        let n = |q: &str| all().iter().filter(|p| p.matches(q)).count();
        assert_eq!(n(""), all().len());
        assert!(n("spiraal blauw") > 10 && n("spiraal blauw") < n("spiraal"));
        assert!(n("plaatje kat") > 0 && n("snel") > 500 && n("hoeksweep") > 4);
        assert_eq!(n("bestaatniet"), 0);
    }

    #[test]
    fn presets_are_recognised() {
        let p = find("Regenboog-sweep").unwrap();
        let fx = p.apply(Rgb::RED);
        assert_eq!(matching(&fx).map(|m| m.name.as_str()), Some("Regenboog-sweep"));
        // Ook elk patroon, met zijn eigen kleuren en met de kleur van de pad.
        assert_eq!(patterns().len(), 10_000);
        for p in patterns().iter().step_by(37) {
            assert_eq!(matching(&p.apply(Rgb::RED)).map(|m| &m.name), Some(&p.name));
        }
    }
}
