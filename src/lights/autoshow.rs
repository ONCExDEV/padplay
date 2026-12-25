//! Een hele lichtshow in één keer, passend bij het liedje.
//!
//! Elk deel van het liedje krijgt zijn eigen kleuren en zijn eigen soort lichten, zodat een refrein
//! er elke keer hetzelfde uitziet en toch anders dan het couplet. Hoe groot een licht is volgt uit
//! wat er klinkt: de eerste tel van een maat krijgt iets groters, korte tikjes iets kleins, lange
//! klanken iets dat blijft bewegen. Waar het liedje losbarst komt een extra groot licht.

use super::edge::{self, EdgeAnim, EdgeLook};
use super::fx::{LightFx, Palette, Shape, Stops, hue_of};
use crate::analysis::Analysis;
use crate::device::Rgb;
use crate::song::map::{PressLight, SongMap};
use crate::util::Rng;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mood {
    Calm,
    Lively,
    Party,
}

impl Mood {
    pub const ALL: [Mood; 3] = [Mood::Calm, Mood::Lively, Mood::Party];

    pub fn name(self) -> &'static str {
        match self {
            Mood::Calm => t!("Rustig", "Calm"),
            Mood::Lively => t!("Levendig", "Lively"),
            Mood::Party => t!("Feest", "Party"),
        }
    }

    pub fn hint(self) -> &'static str {
        match self {
            Mood::Calm => t!("Zachte, trage lichten", "Soft, slow lights"),
            Mood::Lively => t!("Duidelijke lichten op de maat", "Clear lights in time with the music"),
            Mood::Party => t!("Veel beweging en veel kleur", "Lots of motion and lots of colour"),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Plan {
    pub mood: Mood,
    /// Plek in [`SCHEMES`].
    pub scheme: usize,
    /// De randknoppen doen mee.
    pub edge: bool,
    pub seed: u64,
}

impl Default for Plan {
    fn default() -> Self {
        Self { mood: Mood::Lively, scheme: 0, edge: true, seed: 1 }
    }
}

const fn c(r: u8, g: u8, b: u8) -> Rgb {
    Rgb::new(r, g, b)
}

/// Kleuren om uit te kiezen. De eerste houdt de kleuren van de cover.
pub const SCHEMES: [(&str, &[Rgb]); 7] = [
    ("Kleuren van de cover", &[]),
    ("Neon", &[c(255, 20, 147), c(0, 240, 255), c(150, 0, 255), c(57, 255, 20)]),
    ("Vuur", &[c(255, 40, 0), c(255, 140, 0), c(255, 0, 60), c(255, 210, 0)]),
    ("Oceaan", &[c(0, 90, 255), c(0, 220, 255), c(0, 255, 170), c(90, 60, 255)]),
    ("Zonsondergang", &[c(255, 90, 0), c(255, 0, 110), c(140, 0, 255), c(255, 180, 0)]),
    ("Noorderlicht", &[c(0, 255, 120), c(0, 170, 255), c(150, 0, 255), c(0, 255, 220)]),
    ("Regenboog", &[c(255, 0, 0), c(255, 140, 0), c(255, 230, 0), c(0, 255, 60), c(0, 180, 255), c(120, 0, 255), c(255, 0, 160)]),
];

/// Lichten die bij elkaar horen: eerste tel, gewone tel, kort tikje, lange klank.
type Family = [Shape; 4];

fn families(level: i32) -> &'static [Family] {
    use Shape::*;
    const CALM: &[Family] = &[[Ripple, Glow, Dot, Waves], [Diamond, Glow, Dot, Breathe], [Rings, Pulse, Glow, Orbit], [Sweep, Glow, Dot, Starfield], [Square, Pulse, Dot, Spiral]];
    const LIVELY: &[Family] = &[
        [Burst, Plus, Glow, Spiral],
        [Ripple, XCross, Dot, Tunnel],
        [Square, Star, Sparkle, Helix],
        [ArmsIn, Laser, Column, Radar],
        [CornerSweep, Row, Dot, Pinwheel],
        [Split, Comet, Glow, Waves],
        [Diamond, Crosshair, Dot, Orbit],
    ];
    const PARTY: &[Family] = &[
        [Fireworks, Star, Sparkle, Plasma],
        [CenterSweep, Laser, Plus, Equalizer],
        [Burst, XCross, Column, Pinwheel],
        [Tunnel, Comet, Glitch, Helix],
        [Rings, Star, Confetti, Fire],
        [Zipper, Plus, Row, Radar],
        [Echo, Laser, Sparkle, Waves],
    ];
    match level {
        i32::MIN..=0 => CALM,
        1 => LIVELY,
        _ => PARTY,
    }
}

/// Wat er op een pad gebeurt, gemiddeld over alle keren dat hij aan de beurt is.
#[derive(Clone, Copy, Default)]
struct Use {
    n: usize,
    secs: f64,
    downbeats: usize,
}

/// Zet een nieuwe lichtshow op de hele cover. De indeling zelf verandert niet.
pub fn make(m: &mut SongMap, a: &Analysis, plan: Plan) {
    m.unfocus_press();
    let mut rng = Rng::new(plan.seed.wrapping_mul(0x9E37_79B9).wrapping_add(plan.mood as u64 + 1));
    let beat = 60.0 / a.bpm.clamp(40.0, 260.0);
    let colors = SCHEMES.get(plan.scheme).map_or(&[][..], |s| s.1);

    // De delen op volgorde van voorkomen, met hoe hard ze klinken.
    let mut labels: Vec<(usize, f32)> = Vec::new();
    for s in &a.sections {
        match labels.iter_mut().find(|l| l.0 == s.label) {
            Some(l) => l.1 = l.1.max(s.energy),
            None => labels.push((s.label, s.energy)),
        }
    }
    for g in m.groups.iter().filter(|g| g.placed()) {
        if !labels.iter().any(|l| l.0 == g.label) {
            labels.push((g.label, 0.5));
        }
    }

    let mut uses = vec![Use::default(); m.groups.len()];
    for s in &m.slices {
        for g in s.groups() {
            if let Some(u) = uses.get_mut(g) {
                u.n += 1;
                u.secs += s.duration();
                u.downbeats += usize::from(s.downbeat);
            }
        }
    }

    let turn = rng.below(colors.len().max(1));
    let shift = rng.below(97);
    let mut looks: Vec<(usize, Family, (Rgb, Rgb), f32)> = Vec::new();
    for (k, (label, energy)) in labels.iter().enumerate() {
        // Stille delen iets rustiger, harde delen iets drukker dan gekozen.
        let level = plan.mood as i32 + if *energy < 0.4 { -1 } else { i32::from(*energy > 0.85 && plan.mood != Mood::Calm) };
        let list = families(level);
        let family = list[(shift + k) % list.len()];
        let own = m.groups.iter().find(|g| g.placed() && g.label == *label).map_or(Rgb::CYAN, |g| g.color);
        let pair = match colors.len() {
            0 => (own, Rgb::hsv(hue_of(own) + 0.12, 1.0, 1.0)),
            n => (colors[(turn + k) % n], colors[(turn + k + 1) % n]),
        };
        looks.push((*label, family, pair, *energy));
        if !colors.is_empty()
            && let Some(x) = m.label_colors.get_mut(*label)
        {
            *x = pair.0;
        }
    }
    let of = |label: usize| looks.iter().find(|l| l.0 == label).copied();

    for (g, u) in uses.iter().enumerate() {
        if !m.groups[g].placed() {
            continue;
        }
        let Some((_, family, pair, energy)) = of(m.groups[g].label) else { continue };
        let secs = if u.n > 0 { u.secs / u.n as f64 } else { beat };
        let first = u.downbeats * 2 > u.n;
        if !colors.is_empty() {
            let color = if first { pair.0 } else { pair.0.lerp(pair.1, 0.55) };
            m.set_group_color(g, color);
        }
        let color = m.groups[g].color;
        let second = if colors.is_empty() { Rgb::hsv(hue_of(color) + 0.12, 1.0, 1.0) } else { pair.1 };
        let role = if secs > beat * 2.2 {
            3
        } else if first {
            0
        } else if secs < beat * 0.45 {
            2
        } else {
            1
        };
        let mut fx = timed(family[role], color, secs, plan.mood);
        fx.color2 = second;
        fx.palette = match (plan.mood, role) {
            (Mood::Party, 0 | 3) if energy > 0.6 && rng.below(3) == 0 => Palette::Rainbow,
            (Mood::Calm, 2) | (_, 2) => Palette::Solid,
            _ => Palette::Gradient,
        };
        if plan.mood == Mood::Calm {
            fx.brightness = 0.85;
        }
        fx.size = match role {
            0 if plan.mood != Mood::Calm => 1.4,
            2 => 0.9,
            _ => 1.1,
        };
        fx.spill = plan.edge && matches!(role, 0 | 3);
        m.groups[g].lights = vec![fx];
        m.groups[g].light_order = Default::default();
    }

    // Elke druk weer gewoon, behalve de momenten waarop het liedje losbarst.
    for s in &mut m.slices {
        s.own.clear();
    }
    for i in big_moments(m, a, plan.mood) {
        let g = m.slices[i].group;
        if !m.groups.get(g).is_some_and(|x| x.placed()) {
            continue;
        }
        let color = m.groups[g].color;
        let lights = big_light(color, m.groups[g].lights[0].color2, beat, plan);
        if uses[g].n > 1 {
            m.slices[i].own.push(PressLight { group: g, lights, order: Default::default() });
        } else {
            m.groups[g].lights = lights;
        }
    }

    if plan.edge {
        for p in edge::all() {
            m.edge.set(p, Some(edge_look(plan, &looks.iter().map(|l| l.2.0).collect::<Vec<_>>())));
        }
    }
    m.edited = true;
}

/// Een licht dat ongeveer zo lang duurt als wat je hoort.
fn timed(shape: Shape, color: Rgb, secs: f64, mood: Mood) -> LightFx {
    let mut fx = LightFx::new(shape, color);
    let stretch = match mood {
        Mood::Calm => 1.6,
        Mood::Lively => 1.2,
        Mood::Party => 1.0,
    };
    let want = (secs * stretch).clamp(0.3, 2.6);
    fx.speed = ((fx.cycle() / want) as f32).clamp(0.45, 2.6);
    if secs > 2.6 {
        // Lange klank: blijven bewegen tot hij voorbij is.
        fx.length = secs.min(12.0) as f32;
        fx.fade_out = 0.5;
    }
    fx
}

fn big_light(color: Rgb, second: Rgb, beat: f64, plan: Plan) -> Vec<LightFx> {
    let wide = |shape: Shape| LightFx { size: 2.0, color2: second, palette: Palette::Gradient, spill: plan.edge, ..timed(shape, color, beat * 3.0, plan.mood) };
    let flash = LightFx { brightness: 0.8, ..timed(Shape::Flash, Rgb::WHITE, beat, plan.mood) };
    match plan.mood {
        Mood::Calm => vec![wide(Shape::Sweep)],
        Mood::Lively => vec![flash, wide(Shape::Burst)],
        Mood::Party => vec![flash, wide(Shape::Burst), LightFx { palette: Palette::Rainbow, delay: (beat * 0.5) as f32, ..wide(Shape::Fireworks) }],
    }
}

/// Het eerste stukje van elk deel dat duidelijk harder is dan wat ervoor kwam.
fn big_moments(m: &SongMap, a: &Analysis, mood: Mood) -> Vec<usize> {
    let jump = if mood == Mood::Party { 0.08 } else { 0.15 };
    let mut out = Vec::new();
    for (k, pair) in a.sections.windows(2).enumerate() {
        if pair[1].energy - pair[0].energy >= jump
            && let Some(i) = m.first_slice_of_section(k + 1)
        {
            out.push(i);
        }
    }
    out
}

fn edge_look(plan: Plan, colors: &[Rgb]) -> EdgeLook {
    let mut list: Vec<Rgb> = Vec::new();
    for c in colors {
        if !list.contains(c) && list.len() < 5 {
            list.push(*c);
        }
    }
    let stops = Stops::from_slice(&list);
    match plan.mood {
        Mood::Calm => EdgeLook { anim: EdgeAnim::Breathe, stops, speed: 0.25, low: 0.08, brightness: 0.6, ..Default::default() },
        Mood::Lively => EdgeLook { anim: EdgeAnim::Beat, stops, speed: 1.0, low: 0.06, brightness: 0.9, ..Default::default() },
        Mood::Party => EdgeLook { anim: EdgeAnim::Wave, stops, speed: 1.0, low: 0.04, ..Default::default() },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::analysis::Section;
    use crate::song::map::{self, Difficulty};

    fn song() -> (SongMap, Analysis) {
        let bars = 24usize;
        let mut a = Analysis { bpm: 120.0, duration: bars as f64 * 2.0, ..Default::default() };
        a.bars = (0..bars).map(|i| i as f64 * 2.0).collect();
        a.beats = (0..bars * 4).map(|i| i as f64 * 0.5).collect();
        a.beat_strength = vec![0.5; bars * 4];
        let s = |start, end, label, energy| Section { start_bar: start, end_bar: end, label, energy, name: String::new() };
        a.sections = vec![s(0, 8, 0, 0.3), s(8, 16, 1, 0.9), s(16, 20, 0, 0.3), s(20, 24, 1, 0.9)];
        (map::generate(&a, Difficulty::Normal), a)
    }

    #[test]
    fn every_pad_gets_a_light_and_the_layout_stays() {
        let (base, a) = song();
        for mood in Mood::ALL {
            for scheme in 0..SCHEMES.len() {
                let mut m = base.clone();
                make(&mut m, &a, Plan { mood, scheme, edge: true, seed: 3 });
                assert!(m.groups.iter().filter(|g| g.placed()).all(|g| !g.lights.is_empty()));
                assert_eq!(m.groups.len(), base.groups.len());
                for (x, y) in m.groups.iter().zip(&base.groups) {
                    assert_eq!((x.page, x.pad, x.label), (y.page, y.pad, y.label));
                    assert!(scheme > 0 || x.color == y.color);
                }
                assert!(m.slices.iter().zip(&base.slices).all(|(x, y)| (x.start, x.end, x.group) == (y.start, y.end, y.group)));
            }
        }
    }

    #[test]
    fn the_same_plan_gives_the_same_show_and_another_seed_a_new_one() {
        let (base, a) = song();
        let show = |seed| {
            let mut m = base.clone();
            make(&mut m, &a, Plan { seed, ..Default::default() });
            m
        };
        assert!(show(5) == show(5));
        assert!((6..12).any(|s| show(s) != show(5)));
    }

    #[test]
    fn the_drop_gets_something_big() {
        let (mut m, a) = song();
        make(&mut m, &a, Plan::default());
        let i = m.first_slice_of_section(1).unwrap();
        let g = m.slices[i].group;
        assert!(m.press_lights(i, g).0.len() >= 2);
    }

    #[test]
    fn edges_stay_untouched_when_they_do_not_take_part() {
        let (mut m, a) = song();
        let before = m.edge.clone();
        make(&mut m, &a, Plan { edge: false, ..Default::default() });
        assert_eq!(m.edge, before);
        assert!(m.groups.iter().all(|g| g.lights.iter().all(|f| !f.spill)));
    }
}
