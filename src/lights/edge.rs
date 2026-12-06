//! Randlicht: eigen lichtjes voor de randknoppen (bovenrij, logo en rechterkolom).
//!
//! De 64 pads lichten op als je ze indrukt; de randknoppen zijn bediening en branden normaal in
//! de kleur van wat ze doen. Met een eigen "look" krijgt een randknop zijn eigen animatie, die
//! doorloopt op de maat van het liedje. De knop blijft gewoon werken.

use super::fx::Stops;
use crate::device::{Frame, Pad, PadKind, Rgb};
use serde::{Deserialize, Serialize};

/// Aantal randlichtjes: 8 boven, het logo en 8 rechts.
pub const EDGE_COUNT: usize = 17;

/// Het logo rechtsboven.
pub const LOGO: Pad = Pad::new(9, 9);

/// Plek van een randknop in de vaste volgorde: bovenrij links → rechts, logo, rechterkolom
/// boven → onder. Zo loopt een looplicht netjes rond de hoek.
pub fn slot(p: Pad) -> Option<usize> {
    match p.kind() {
        PadKind::Top => Some(p.x as usize - 1),
        PadKind::Logo => Some(8),
        PadKind::Right => p.right_index().map(|i| 9 + i as usize),
        _ => None,
    }
}

pub fn is_edge(p: Pad) -> bool {
    slot(p).is_some()
}

/// Alle randknoppen in de vaste volgorde.
pub fn all() -> [Pad; EDGE_COUNT] {
    std::array::from_fn(|i| match i {
        0..=7 => Pad::top(i as u8),
        8 => LOGO,
        _ => Pad::right((i - 9) as u8),
    })
}

/// Soort animatie van een randknop.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum EdgeAnim {
    #[default]
    Steady,
    Breathe,
    Beat,
    Bar,
    Blink,
    Cycle,
    Flow,
    Rainbow,
    Wave,
    Chase,
    Sparkle,
    Volume,
    Section,
    Press,
}

impl EdgeAnim {
    pub const ALL: [EdgeAnim; 14] = [
        EdgeAnim::Steady,
        EdgeAnim::Breathe,
        EdgeAnim::Beat,
        EdgeAnim::Bar,
        EdgeAnim::Blink,
        EdgeAnim::Cycle,
        EdgeAnim::Flow,
        EdgeAnim::Rainbow,
        EdgeAnim::Wave,
        EdgeAnim::Chase,
        EdgeAnim::Sparkle,
        EdgeAnim::Volume,
        EdgeAnim::Section,
        EdgeAnim::Press,
    ];

    pub fn name(self) -> &'static str {
        match self {
            EdgeAnim::Steady => "Vast",
            EdgeAnim::Breathe => "Ademen",
            EdgeAnim::Beat => "Op de tel",
            EdgeAnim::Bar => "Op de maat",
            EdgeAnim::Blink => "Knipperen",
            EdgeAnim::Cycle => "Kleur per tel",
            EdgeAnim::Flow => "Kleurstroom",
            EdgeAnim::Rainbow => "Regenboog",
            EdgeAnim::Wave => "Golf",
            EdgeAnim::Chase => "Looplicht",
            EdgeAnim::Sparkle => "Twinkelen",
            EdgeAnim::Volume => "Volume",
            EdgeAnim::Section => "Kleur van het deel",
            EdgeAnim::Press => "Bij indrukken",
        }
    }

    pub fn hint(self) -> &'static str {
        match self {
            EdgeAnim::Steady => "Brandt steeds. Met meer kleuren krijgt elke knop een kleur uit de lijst.",
            EdgeAnim::Breathe => "Rustig feller en zwakker worden.",
            EdgeAnim::Beat => "Flitst op elke tel en dooft dan uit; elke tel de volgende kleur.",
            EdgeAnim::Bar => "Flitst op de eerste tel van elke maat.",
            EdgeAnim::Blink => "Aan en uit op de tel.",
            EdgeAnim::Cycle => "Springt elke tel naar de volgende kleur uit de lijst.",
            EdgeAnim::Flow => "Kleuren lopen langzaam in elkaar over, langs de rand.",
            EdgeAnim::Rainbow => "Alle kleuren van de regenboog lopen rond.",
            EdgeAnim::Wave => "Een golf van licht loopt rond over de randknoppen.",
            EdgeAnim::Chase => "Eén lichtje met een staart loopt rond over de randknoppen.",
            EdgeAnim::Sparkle => "Knoppen lichten willekeurig op.",
            EdgeAnim::Volume => "Feller naarmate de muziek harder is.",
            EdgeAnim::Section => "De kleur van het deel van het liedje (refrein, couplet...), kloppend op de tel.",
            EdgeAnim::Press => "Licht op als je de knop indrukt en dooft dan uit.",
        }
    }

    /// Gebruikt deze animatie de kleurenlijst?
    pub fn uses_colors(self) -> bool {
        !matches!(self, EdgeAnim::Rainbow | EdgeAnim::Section)
    }

    /// Heeft "zwakste stand" zin?
    pub fn uses_low(self) -> bool {
        matches!(
            self,
            EdgeAnim::Breathe | EdgeAnim::Beat | EdgeAnim::Bar | EdgeAnim::Blink | EdgeAnim::Wave | EdgeAnim::Chase | EdgeAnim::Sparkle | EdgeAnim::Volume | EdgeAnim::Press | EdgeAnim::Section
        )
    }
}

/// Hoe één randknop licht geeft.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct EdgeLook {
    pub anim: EdgeAnim,
    /// Eigen kleurenlijst (minstens één kleur).
    pub stops: Stops,
    /// Harde overgangen tussen de kleuren.
    pub hard: bool,
    /// Tempo: 1 = op de tel, 2 = twee keer zo snel, 0,5 = half zo snel.
    pub speed: f32,
    /// Helderheid 0..1.
    pub brightness: f32,
    /// Zwakste stand bij kloppende animaties, 0..1.
    pub low: f32,
    /// Verschuiving in de tijd (0..1 van een tel), zodat knoppen na elkaar komen.
    pub offset: f32,
}

impl Default for EdgeLook {
    fn default() -> Self {
        Self { anim: EdgeAnim::Steady, stops: Stops::from_slice(&[Rgb::WHITE]), hard: false, speed: 1.0, brightness: 1.0, low: 0.08, offset: 0.0 }
    }
}

/// Wat een randlichtje nodig heeft om zijn kleur te bepalen.
#[derive(Clone, Copy, Debug)]
pub struct EdgeCtx {
    /// Klok (s).
    pub now: f64,
    /// Positie in tellen (loopt door, ook als het liedje stilstaat).
    pub beat: f64,
    /// Luidheid 0..1.
    pub level: f32,
    /// Kleur van het deel van het liedje dat nu speelt.
    pub section: Rgb,
    /// Wanneer elke randknop het laatst ingedrukt is (klok, `f64::NEG_INFINITY` = nooit).
    pub presses: [f64; EDGE_COUNT],
}

impl EdgeCtx {
    /// Zonder liedje: een rustig tempo van 120 slagen per minuut.
    pub fn free(now: f64) -> Self {
        Self { now, beat: now * 2.0, level: 0.0, section: Rgb::CYAN, presses: [f64::NEG_INFINITY; EDGE_COUNT] }
    }
}

fn hash(a: u64, b: u64) -> f32 {
    let mut x = a.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ b.wrapping_mul(0xC2B2_AE3D_27D4_EB4F);
    x ^= x >> 31;
    x = x.wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x ^= x >> 29;
    (x >> 40) as f32 / (1u64 << 24) as f32
}

impl EdgeLook {
    #[cfg(test)]
    pub fn with(anim: EdgeAnim, colors: &[Rgb]) -> Self {
        Self { anim, stops: Stops::from_slice(colors), ..Self::default() }
    }

    fn colors(&self) -> Stops {
        if self.stops.n == 0 { Stops::from_slice(&[Rgb::WHITE]) } else { self.stops }
    }

    /// Kleur van de randknop op plek `slot` (0..17).
    pub fn color(&self, slot: usize, c: &EdgeCtx) -> Rgb {
        let list = self.colors();
        let n = list.n.max(1) as usize;
        let speed = self.speed.clamp(0.05, 16.0) as f64;
        let pos = slot as f32 / EDGE_COUNT as f32;
        let beat = c.beat * speed + self.offset as f64;
        let ph = beat.rem_euclid(1.0) as f32;
        let beat_i = beat.floor() as i64;
        let low = self.low.clamp(0.0, 1.0);
        let lift = |v: f32| low + (1.0 - low) * v.clamp(0.0, 1.0);
        let nth = |i: i64| list.as_slice()[i.rem_euclid(n as i64) as usize];
        let (col, v) = match self.anim {
            EdgeAnim::Steady => (if n > 1 { list.sample(pos, self.hard) } else { nth(0) }, 1.0),
            EdgeAnim::Breathe => {
                let t = (c.now * speed * 0.5 + self.offset as f64) as f32;
                let v = 0.5 - 0.5 * (t * std::f32::consts::TAU).cos();
                (list.sample_loop((t / n as f32).rem_euclid(1.0), self.hard), lift(v))
            }
            EdgeAnim::Beat => (nth(beat_i), lift((1.0 - ph).powi(2))),
            EdgeAnim::Bar => {
                let bar = beat / 4.0;
                let bp = bar.rem_euclid(1.0) as f32;
                (nth(bar.floor() as i64), lift((1.0 - bp * 2.0).max(0.0).powi(2)))
            }
            EdgeAnim::Blink => (nth(beat_i), if ph < 0.5 { 1.0 } else { low }),
            EdgeAnim::Cycle => {
                if self.hard || n == 1 {
                    (nth(beat_i), 1.0)
                } else {
                    (list.sample_loop((beat as f32 / n as f32).rem_euclid(1.0), false), 1.0)
                }
            }
            EdgeAnim::Flow => {
                let u = (c.now * speed * 0.15 + self.offset as f64) as f32 + pos;
                (list.sample_loop(u.rem_euclid(1.0), self.hard), 1.0)
            }
            EdgeAnim::Rainbow => {
                let u = (c.now * speed * 0.15 + self.offset as f64) as f32 + pos;
                (Rgb::hsv(u.rem_euclid(1.0), 1.0, 1.0), 1.0)
            }
            EdgeAnim::Wave => {
                let t = (c.now * speed * 0.5 + self.offset as f64) as f32;
                let v = 0.5 + 0.5 * ((t - pos * 2.0) * std::f32::consts::TAU).sin();
                (list.sample_loop(pos, self.hard), lift(v * v))
            }
            EdgeAnim::Chase => {
                let head = ((c.now * speed * 0.6 + self.offset as f64).rem_euclid(1.0) * EDGE_COUNT as f64) as f32;
                let d = (head - slot as f32).rem_euclid(EDGE_COUNT as f32);
                let v = (1.0 - d / 3.0).max(0.0);
                (list.sample_loop((head / EDGE_COUNT as f32).rem_euclid(1.0), self.hard), lift(v * v))
            }
            EdgeAnim::Sparkle => {
                let step = (c.now * speed * 6.0 + self.offset as f64).floor() as u64;
                let r = hash(slot as u64 + 1, step);
                let pick = (hash(slot as u64 + 101, step) * n as f32) as i64;
                (nth(pick), if r > 0.72 { 1.0 } else { low })
            }
            EdgeAnim::Volume => {
                let lv = c.level.clamp(0.0, 1.0);
                (list.sample(lv, self.hard), lift(lv))
            }
            EdgeAnim::Section => (c.section, lift(0.55 + 0.45 * (1.0 - ph).powi(2))),
            EdgeAnim::Press => {
                let since = c.now - c.presses[slot.min(EDGE_COUNT - 1)];
                let fade = 0.6 / speed;
                let v = if since >= 0.0 && since < fade { 1.0 - (since / fade) as f32 } else { 0.0 };
                (nth(0), lift(v))
            }
        };
        col.scale((v * self.brightness.clamp(0.0, 1.0)).clamp(0.0, 1.0))
    }
}

/// Eigen randlichtjes van een indeling (per liedje en per versie bewaard).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct EdgeLights {
    /// Randknoppen met een eigen look. Knoppen die hier niet in staan, branden zoals hun functie.
    pub looks: Vec<(Pad, EdgeLook)>,
    /// Lichteffecten van de pads lopen door over de randknoppen.
    pub spill: bool,
}

impl EdgeLights {
    pub fn get(&self, p: Pad) -> Option<&EdgeLook> {
        self.looks.iter().find(|(q, _)| *q == p).map(|(_, l)| l)
    }

    pub fn set(&mut self, p: Pad, look: Option<EdgeLook>) {
        if !is_edge(p) {
            return;
        }
        self.looks.retain(|(q, _)| *q != p);
        if let Some(l) = look {
            self.looks.push((p, l));
            self.looks.sort_by_key(|(q, _)| slot(*q));
        }
    }

    pub fn is_empty(&self) -> bool {
        self.looks.is_empty() && !self.spill
    }

    /// Alle eigen looks in het beeld zetten (vervangt wat de knop zelf liet zien).
    pub fn draw(&self, f: &mut Frame, c: &EdgeCtx) {
        for (p, look) in &self.looks {
            if let Some(s) = slot(*p) {
                f.set(*p, look.color(s, c));
            }
        }
    }
}

/// Kant-en-klare looks voor de randknoppen.
pub fn presets() -> Vec<(&'static str, EdgeLook)> {
    let rgb = Rgb::new;
    let mk = |anim, cols: &[Rgb], speed: f32, low: f32| EdgeLook { anim, stops: Stops::from_slice(cols), speed, low, ..EdgeLook::default() };
    vec![
        ("Wit", mk(EdgeAnim::Steady, &[Rgb::WHITE], 1.0, 0.08)),
        ("Ademend blauw", mk(EdgeAnim::Breathe, &[rgb(0, 70, 255)], 0.5, 0.1)),
        ("Op de tel", mk(EdgeAnim::Beat, &[Rgb::WHITE], 1.0, 0.06)),
        ("Hartslag", mk(EdgeAnim::Beat, &[rgb(255, 0, 30)], 1.0, 0.04)),
        ("Op de maat", mk(EdgeAnim::Bar, &[rgb(255, 120, 0)], 1.0, 0.05)),
        ("Disco", EdgeLook { hard: true, ..mk(EdgeAnim::Cycle, &[rgb(255, 20, 147), rgb(0, 255, 255), rgb(57, 255, 20), rgb(170, 0, 255)], 1.0, 0.0) }),
        ("Politie", EdgeLook { hard: true, ..mk(EdgeAnim::Cycle, &[rgb(255, 0, 0), rgb(0, 40, 255)], 2.0, 0.0) }),
        ("Regenboog", mk(EdgeAnim::Rainbow, &[], 1.0, 0.0)),
        ("Regenboog-golf", mk(EdgeAnim::Wave, &[rgb(255, 0, 0), rgb(255, 200, 0), rgb(0, 255, 60), rgb(0, 160, 255), rgb(170, 0, 255)], 0.6, 0.05)),
        ("Looplicht", mk(EdgeAnim::Chase, &[rgb(0, 220, 255)], 1.0, 0.0)),
        ("Neon-looplicht", mk(EdgeAnim::Chase, &[rgb(255, 20, 147), rgb(0, 255, 255)], 1.5, 0.03)),
        ("Oceaan", mk(EdgeAnim::Flow, &[rgb(0, 40, 255), rgb(0, 200, 255), rgb(0, 255, 170)], 1.0, 0.0)),
        ("Zonsondergang", mk(EdgeAnim::Flow, &[rgb(255, 60, 0), rgb(255, 0, 90), rgb(140, 0, 255)], 1.0, 0.0)),
        ("Vuur", mk(EdgeAnim::Sparkle, &[rgb(255, 0, 0), rgb(255, 90, 0), rgb(255, 200, 0)], 1.5, 0.2)),
        ("Sterren", mk(EdgeAnim::Sparkle, &[Rgb::WHITE, rgb(150, 210, 255)], 0.8, 0.03)),
        ("Volume", mk(EdgeAnim::Volume, &[rgb(0, 255, 60), rgb(255, 220, 0), rgb(255, 0, 0)], 1.0, 0.04)),
        ("Kleur van het deel", mk(EdgeAnim::Section, &[], 1.0, 0.2)),
        ("Bij indrukken", mk(EdgeAnim::Press, &[Rgb::WHITE], 1.0, 0.0)),
        // ---- Rustig ----
        ("Zacht wit", EdgeLook { brightness: 0.35, ..mk(EdgeAnim::Steady, &[Rgb::WHITE], 1.0, 0.0) }),
        ("Warm wit", mk(EdgeAnim::Steady, &[rgb(255, 190, 120)], 1.0, 0.0)),
        ("IJsblauw", mk(EdgeAnim::Steady, &[rgb(120, 220, 255)], 1.0, 0.0)),
        ("Rood", mk(EdgeAnim::Steady, &[rgb(255, 0, 0)], 1.0, 0.0)),
        ("Groen", mk(EdgeAnim::Steady, &[rgb(0, 255, 40)], 1.0, 0.0)),
        ("Paars", mk(EdgeAnim::Steady, &[rgb(150, 0, 255)], 1.0, 0.0)),
        ("Roze", mk(EdgeAnim::Steady, &[rgb(255, 40, 160)], 1.0, 0.0)),
        ("Goud", mk(EdgeAnim::Steady, &[rgb(255, 170, 0)], 1.0, 0.0)),
        ("Verloop blauw-roze", mk(EdgeAnim::Steady, &[rgb(0, 80, 255), rgb(255, 0, 150)], 1.0, 0.0)),
        ("Verloop groen-blauw", mk(EdgeAnim::Steady, &[rgb(0, 255, 80), rgb(0, 100, 255)], 1.0, 0.0)),
        ("Verloop vuur", mk(EdgeAnim::Steady, &[rgb(255, 0, 0), rgb(255, 120, 0), rgb(255, 220, 0)], 1.0, 0.0)),
        ("Blokken", EdgeLook { hard: true, ..mk(EdgeAnim::Steady, &[rgb(255, 0, 80), rgb(0, 200, 255), rgb(255, 200, 0), rgb(120, 0, 255)], 1.0, 0.0) }),
        ("Ademend wit", mk(EdgeAnim::Breathe, &[Rgb::WHITE], 0.5, 0.05)),
        ("Ademend rood", mk(EdgeAnim::Breathe, &[rgb(255, 0, 20)], 0.4, 0.08)),
        ("Ademend paars", mk(EdgeAnim::Breathe, &[rgb(140, 0, 255)], 0.5, 0.1)),
        ("Ademend groen", mk(EdgeAnim::Breathe, &[rgb(0, 255, 90)], 0.5, 0.1)),
        ("Ademend wisselend", mk(EdgeAnim::Breathe, &[rgb(0, 120, 255), rgb(255, 0, 140), rgb(0, 255, 160)], 0.5, 0.0)),
        ("Langzaam ademen", mk(EdgeAnim::Breathe, &[rgb(0, 180, 255)], 0.2, 0.15)),
        ("Aurora", mk(EdgeAnim::Flow, &[rgb(0, 255, 120), rgb(0, 160, 255), rgb(140, 0, 255)], 0.6, 0.0)),
        ("Lava", mk(EdgeAnim::Flow, &[rgb(255, 0, 0), rgb(255, 80, 0), rgb(160, 0, 0)], 0.8, 0.0)),
        ("Bos", mk(EdgeAnim::Flow, &[rgb(0, 120, 0), rgb(80, 255, 0), rgb(0, 200, 90)], 0.7, 0.0)),
        ("Snoep", mk(EdgeAnim::Flow, &[rgb(255, 80, 200), rgb(120, 200, 255), rgb(255, 240, 120)], 1.2, 0.0)),
        ("IJs", mk(EdgeAnim::Flow, &[Rgb::WHITE, rgb(80, 200, 255), rgb(0, 60, 255)], 0.8, 0.0)),
        ("Neon-stroom", EdgeLook { hard: true, ..mk(EdgeAnim::Flow, &[rgb(255, 20, 147), rgb(0, 255, 255), rgb(57, 255, 20)], 1.5, 0.0) }),
        ("Snelle regenboog", mk(EdgeAnim::Rainbow, &[], 3.0, 0.0)),
        ("Trage regenboog", mk(EdgeAnim::Rainbow, &[], 0.3, 0.0)),
        ("Zachte regenboog", EdgeLook { brightness: 0.4, ..mk(EdgeAnim::Rainbow, &[], 1.0, 0.0) }),
        // ---- Op de muziek ----
        ("Op de tel blauw", mk(EdgeAnim::Beat, &[rgb(0, 90, 255)], 1.0, 0.05)),
        ("Op de tel wisselend", mk(EdgeAnim::Beat, &[rgb(255, 0, 80), rgb(0, 200, 255), rgb(255, 200, 0), rgb(0, 255, 90)], 1.0, 0.03)),
        ("Dubbel tempo", mk(EdgeAnim::Beat, &[Rgb::WHITE], 2.0, 0.0)),
        ("Halve tel", mk(EdgeAnim::Beat, &[rgb(170, 0, 255)], 0.5, 0.06)),
        ("Stroboscoop", mk(EdgeAnim::Blink, &[Rgb::WHITE], 4.0, 0.0)),
        ("Knipper rood", mk(EdgeAnim::Blink, &[rgb(255, 0, 0)], 1.0, 0.0)),
        ("Knipper wisselend", mk(EdgeAnim::Blink, &[rgb(0, 255, 255), rgb(255, 0, 200)], 1.0, 0.05)),
        ("Op de maat wit", mk(EdgeAnim::Bar, &[Rgb::WHITE], 1.0, 0.04)),
        ("Op de maat wisselend", mk(EdgeAnim::Bar, &[rgb(0, 160, 255), rgb(255, 0, 120), rgb(255, 180, 0)], 1.0, 0.04)),
        ("Verkeerslicht", EdgeLook { hard: true, ..mk(EdgeAnim::Cycle, &[rgb(255, 0, 0), rgb(255, 170, 0), rgb(0, 255, 0)], 1.0, 0.0) }),
        ("Kleur per tel zacht", mk(EdgeAnim::Cycle, &[rgb(0, 120, 255), rgb(150, 0, 255), rgb(255, 0, 120)], 1.0, 0.0)),
        ("Feest", EdgeLook { hard: true, ..mk(EdgeAnim::Cycle, &[rgb(255, 0, 0), rgb(255, 200, 0), rgb(0, 255, 0), rgb(0, 200, 255), rgb(170, 0, 255)], 2.0, 0.0) }),
        ("Ambulance", EdgeLook { hard: true, ..mk(EdgeAnim::Cycle, &[rgb(0, 60, 255), Rgb::WHITE], 4.0, 0.0) }),
        ("Volume blauw", mk(EdgeAnim::Volume, &[rgb(0, 40, 255), rgb(0, 220, 255)], 1.0, 0.03)),
        ("Volume vuur", mk(EdgeAnim::Volume, &[rgb(255, 0, 0), rgb(255, 200, 0)], 1.0, 0.05)),
        ("Deel, rustig", mk(EdgeAnim::Section, &[], 1.0, 0.6)),
        ("Deel, hard kloppend", mk(EdgeAnim::Section, &[], 1.0, 0.0)),
        // ---- Bewegend ----
        ("Golf blauw", mk(EdgeAnim::Wave, &[rgb(0, 80, 255), rgb(0, 220, 255)], 0.6, 0.02)),
        ("Golf vuur", mk(EdgeAnim::Wave, &[rgb(255, 0, 0), rgb(255, 140, 0)], 0.8, 0.03)),
        ("Snelle golf", mk(EdgeAnim::Wave, &[Rgb::WHITE], 1.6, 0.0)),
        ("Looplicht rood", mk(EdgeAnim::Chase, &[rgb(255, 0, 0)], 1.0, 0.0)),
        ("Looplicht wit", mk(EdgeAnim::Chase, &[Rgb::WHITE], 1.0, 0.0)),
        ("Snel looplicht", mk(EdgeAnim::Chase, &[rgb(0, 255, 120)], 2.5, 0.0)),
        ("Komeet", mk(EdgeAnim::Chase, &[rgb(255, 255, 255), rgb(0, 120, 255), rgb(120, 0, 255)], 0.8, 0.02)),
        ("Regenboog-looplicht", mk(EdgeAnim::Chase, &[rgb(255, 0, 0), rgb(255, 200, 0), rgb(0, 255, 60), rgb(0, 160, 255), rgb(170, 0, 255)], 1.0, 0.0)),
        ("Twinkel wit", mk(EdgeAnim::Sparkle, &[Rgb::WHITE], 1.0, 0.0)),
        ("Twinkel kleur", mk(EdgeAnim::Sparkle, &[rgb(255, 0, 120), rgb(0, 200, 255), rgb(255, 220, 0), rgb(0, 255, 90)], 1.0, 0.02)),
        ("Vuurvliegjes", mk(EdgeAnim::Sparkle, &[rgb(200, 255, 0), rgb(255, 200, 0)], 0.5, 0.0)),
        ("Onweer", mk(EdgeAnim::Sparkle, &[Rgb::WHITE, rgb(120, 120, 255)], 2.5, 0.02)),
        ("Matrix", mk(EdgeAnim::Sparkle, &[rgb(0, 255, 40), rgb(0, 120, 20)], 1.5, 0.04)),
        // ---- Bij indrukken ----
        ("Indrukken blauw", mk(EdgeAnim::Press, &[rgb(0, 120, 255)], 1.0, 0.0)),
        ("Indrukken rood", mk(EdgeAnim::Press, &[rgb(255, 0, 30)], 1.0, 0.0)),
        ("Indrukken lang", mk(EdgeAnim::Press, &[Rgb::WHITE], 0.3, 0.0)),
        ("Indrukken met gloed", mk(EdgeAnim::Press, &[rgb(255, 120, 0)], 1.0, 0.12)),
    ]
}

/// Indeling van de presets in het randlicht-paneel.
pub fn preset_group(anim: EdgeAnim) -> &'static str {
    match anim {
        EdgeAnim::Steady | EdgeAnim::Breathe | EdgeAnim::Flow | EdgeAnim::Rainbow => "Rustig",
        EdgeAnim::Beat | EdgeAnim::Bar | EdgeAnim::Blink | EdgeAnim::Cycle | EdgeAnim::Volume | EdgeAnim::Section => "Op de muziek",
        EdgeAnim::Wave | EdgeAnim::Chase | EdgeAnim::Sparkle => "Bewegend",
        EdgeAnim::Press => "Bij indrukken",
    }
}

/// Volgorde van de groepen in `preset_group`.
pub const PRESET_GROUPS: [&str; 4] = ["Rustig", "Op de muziek", "Bewegend", "Bij indrukken"];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slots_cover_all_edges_in_order() {
        let pads = all();
        for (i, p) in pads.iter().enumerate() {
            assert_eq!(slot(*p), Some(i));
        }
        assert_eq!(slot(Pad::grid(0, 0)), None);
        assert_eq!(slot(Pad::top(0)), Some(0));
        assert_eq!(slot(LOGO), Some(8));
        assert_eq!(slot(Pad::right(7)), Some(16));
    }

    #[test]
    fn every_anim_gives_light_sometime_and_respects_brightness() {
        for anim in EdgeAnim::ALL {
            let look = EdgeLook::with(anim, &[Rgb::RED, Rgb::BLUE]);
            let mut lit = false;
            for i in 0..200 {
                let mut c = EdgeCtx::free(i as f64 * 0.05);
                c.level = 0.8;
                c.presses[3] = 4.0;
                for s in 0..EDGE_COUNT {
                    if !look.color(s, &c).is_off() {
                        lit = true;
                    }
                }
            }
            assert!(lit, "{anim:?} geeft nooit licht");
            let dark = EdgeLook { brightness: 0.0, ..look };
            assert!(dark.color(3, &EdgeCtx::free(1.0)).is_off(), "{anim:?} negeert helderheid");
        }
    }

    #[test]
    fn many_presets_with_unique_names_in_every_group() {
        let p = presets();
        assert!(p.len() >= 70, "veel presets ({})", p.len());
        let names: std::collections::HashSet<_> = p.iter().map(|(n, _)| *n).collect();
        assert_eq!(names.len(), p.len(), "geen dubbele namen");
        for g in PRESET_GROUPS {
            assert!(p.iter().any(|(_, l)| preset_group(l.anim) == g), "groep {g} is leeg");
        }
    }

    #[test]
    fn beat_follows_the_beat_and_press_fades() {
        let look = EdgeLook::with(EdgeAnim::Beat, &[Rgb::WHITE]);
        let mut c = EdgeCtx::free(0.0);
        c.beat = 3.0;
        let on = look.color(0, &c).max_channel();
        c.beat = 3.9;
        let late = look.color(0, &c).max_channel();
        assert!(on > late, "flits op de tel, daarna uitdoven");

        let press = EdgeLook { low: 0.0, ..EdgeLook::with(EdgeAnim::Press, &[Rgb::WHITE]) };
        let mut c = EdgeCtx::free(10.0);
        assert!(press.color(2, &c).is_off(), "niet ingedrukt = uit");
        c.presses[2] = 9.9;
        assert!(!press.color(2, &c).is_off());
        c.presses[2] = 5.0;
        assert!(press.color(2, &c).is_off());
    }

    #[test]
    fn edge_lights_set_get_and_old_json() {
        let mut e = EdgeLights::default();
        e.set(Pad::grid(1, 1), Some(EdgeLook::default()));
        assert!(e.looks.is_empty(), "geen pads uit het speelveld");
        e.set(Pad::right(2), Some(EdgeLook::with(EdgeAnim::Blink, &[Rgb::RED])));
        e.set(Pad::top(1), Some(EdgeLook::default()));
        assert_eq!(e.looks[0].0, Pad::top(1), "op volgorde");
        assert_eq!(e.get(Pad::right(2)).unwrap().anim, EdgeAnim::Blink);
        e.set(Pad::right(2), None);
        assert!(e.get(Pad::right(2)).is_none());
        let back: EdgeLights = serde_json::from_str(&serde_json::to_string(&e).unwrap()).unwrap();
        assert_eq!(back, e);
        let old: EdgeLook = serde_json::from_str(r#"{"anim":"Beat"}"#).unwrap();
        assert_eq!(old.speed, 1.0);
        assert_eq!(old.stops.n, 1);
        let mut f = Frame::default();
        e.draw(&mut f, &EdgeCtx::free(0.0));
        assert!(!f.get(Pad::top(1)).is_off());
    }
}
