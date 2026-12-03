//! Lichtengine: effecten bij het indrukken van pads en een automatische lichtshow op de muziek.
//! Alles wordt per beeldje (60×/s) opnieuw berekend in een `Frame`.

use crate::analysis::Analysis;
use crate::device::{Frame, Pad, Rgb};
use crate::song::Effect;
use crate::util::Rng;

/// Speelveld-coördinaten (kolom, rij-vanaf-boven) als f32.
fn pos(p: Pad) -> (f32, f32) {
    match p.grid_pos() {
        Some((c, r)) => (c as f32, r as f32),
        None => {
            // Rand-knoppen: projecteer net buiten het veld.
            let c = p.x as f32 - 1.0;
            let r = 8.0 - p.y as f32;
            (c, r)
        }
    }
}

#[derive(Clone, Debug)]
struct Active {
    kind: Effect,
    origin: (f32, f32),
    color: Rgb,
    start: f64,
    duration: f64,
    intensity: f32,
    seed: u64,
}

impl Active {
    fn sample(&self, col: f32, row: f32, now: f64) -> f32 {
        let age = ((now - self.start) / self.duration) as f32;
        if !(0.0..1.0).contains(&age) {
            return 0.0;
        }
        let (ox, oy) = self.origin;
        let dx = col - ox;
        let dy = row - oy;
        let d = (dx * dx + dy * dy).sqrt();
        let fade = 1.0 - age;
        let v = match self.kind {
            Effect::None => 0.0,
            Effect::Glow => {
                let core = if d < 0.5 { 1.0 } else { (-(d * d) / 1.2).exp() * 0.55 };
                core * fade.powf(1.5)
            }
            Effect::Ripple => {
                let r = age * 9.0;
                let ring = (-((d - r) * (d - r)) / 0.6).exp();
                let center = if d < 0.5 { (1.0 - age * 3.0).max(0.0) } else { 0.0 };
                (ring * fade + center).min(1.0)
            }
            Effect::Explosion => {
                let r = age * 7.0;
                let fill = if d <= r { (1.0 - d / (r + 0.01)) * 0.6 + 0.4 } else { (-((d - r) * (d - r)) / 0.3).exp() };
                fill * fade * fade
            }
            Effect::Cross => {
                let reach = age * 10.0;
                let on_line = (dx.abs() < 0.5 || dy.abs() < 0.5) && d <= reach;
                let diag = (dx.abs() - dy.abs()).abs() < 0.5 && d <= reach * 0.8;
                if on_line {
                    fade
                } else if diag {
                    fade * 0.45
                } else {
                    0.0
                }
            }
            Effect::Rain => {
                // Druppels die naar beneden vallen in kolommen rond de oorsprong.
                let colu = col as i32;
                if (col - ox).abs() > 3.5 {
                    return 0.0;
                }
                let mut rng = Rng::new(self.seed ^ (colu as u64 + 1).wrapping_mul(0x9E37));
                let delay = rng.float() * 0.4;
                let speed = 10.0 + rng.float() * 6.0;
                let t = (age - delay).max(0.0) * self.duration as f32;
                if age < delay {
                    return 0.0;
                }
                let head = t * speed - 1.0;
                let tail = row <= head && row >= head - 2.5;
                if tail { (1.0 - (head - row) / 2.5) * fade } else { 0.0 }
            }
            Effect::Sparkle => {
                let cell = (col as u64) * 8 + row as u64;
                let mut rng = Rng::new(self.seed ^ cell.wrapping_mul(0x51_7C_C1_B7));
                let near = (-(d * d) / 10.0).exp();
                let phase = rng.float();
                let freq = 3.0 + rng.float() * 5.0;
                let tw = ((age * freq + phase) * std::f32::consts::TAU).sin().max(0.0);
                if rng.float() < 0.55 { tw * near * fade } else { 0.0 }
            }
            Effect::Wave => {
                // Diagonale golf over het hele veld vanuit de oorsprong.
                let front = age * 14.0 - 2.0;
                let w = (-((d - front) * (d - front)) / 2.0).exp();
                w * (1.0 - age * 0.6)
            }
            Effect::Flash => {
                let base = if age < 0.15 { 1.0 } else { (1.0 - (age - 0.15) / 0.85).powi(2) };
                base * (0.55 + 0.45 * (-(d * d) / 12.0).exp())
            }
        };
        v * self.intensity
    }
}

/// Instellingen voor de automatische lichtshow.
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct ShowSettings {
    /// 0..1: hoeveel er gebeurt.
    pub intensity: f32,
    /// Achtergrondgloed in de kleur van het huidige deel.
    pub background: bool,
    /// VU-meter op de rechterkolom.
    pub vu_meter: bool,
    /// Logo pulseert mee op de tel.
    pub logo_pulse: bool,
    /// Effecten bij het indrukken van pads.
    pub press_effects: bool,
}

impl Default for ShowSettings {
    fn default() -> Self {
        Self { intensity: 0.8, background: true, vu_meter: true, logo_pulse: true, press_effects: true }
    }
}

pub struct LightEngine {
    effects: Vec<Active>,
    rng: Rng,
    last_beat: Option<usize>,
    last_section: Option<usize>,
    pub settings: ShowSettings,
}

impl Default for LightEngine {
    fn default() -> Self {
        Self::new()
    }
}

pub const MAX_EFFECTS: usize = 48;

impl LightEngine {
    pub fn new() -> Self {
        Self { effects: Vec::new(), rng: Rng::new(0x5EED), last_beat: None, last_section: None, settings: ShowSettings::default() }
    }

    pub fn clear(&mut self) {
        self.effects.clear();
        self.last_beat = None;
        self.last_section = None;
    }

    #[cfg_attr(not(test), allow(dead_code))]
    pub fn active_count(&self) -> usize {
        self.effects.len()
    }

    /// Start een effect op een pad.
    pub fn trigger(&mut self, kind: Effect, pad: Pad, color: Rgb, now: f64, intensity: f32) {
        if kind == Effect::None {
            return;
        }
        let duration = match kind {
            Effect::Glow => 0.45,
            Effect::Ripple => 0.9,
            Effect::Explosion => 0.7,
            Effect::Cross => 0.6,
            Effect::Rain => 1.1,
            Effect::Sparkle => 1.0,
            Effect::Wave => 1.2,
            Effect::Flash => 0.35,
            Effect::None => 0.0,
        };
        if self.effects.len() >= MAX_EFFECTS {
            self.effects.remove(0);
        }
        let seed = self.rng.next_u64();
        self.effects.push(Active { kind, origin: pos(pad), color, start: now, duration, intensity: intensity.clamp(0.0, 1.5), seed });
    }

    /// Automatische lichtshow: effecten op de tellen, maten en bij nieuwe delen.
    /// `t` is de positie in het liedje (s), `now` de klok van de lichtengine.
    pub fn auto_show(&mut self, a: &Analysis, colors: &[Rgb], t: f64, now: f64) {
        let beat = a.beat_at(t);
        if a.beats.is_empty() || t < a.beats[0] - 0.01 {
            return;
        }
        if self.last_beat == Some(beat) {
            return;
        }
        // Sprong (zoeken/terugspoelen)? Dan alleen bijwerken.
        let jumped = self.last_beat.is_none_or(|lb| beat < lb || beat > lb + 2);
        self.last_beat = Some(beat);
        if jumped && self.last_beat.is_some() && (t - a.beats[beat]) > 0.1 {
            return;
        }
        let bar = a.bar_at(t);
        let section = a.section_at_bar(bar);
        let sec = section.and_then(|s| a.sections.get(s));
        let label = sec.map(|s| s.label).unwrap_or(0);
        let energy = sec.map(|s| s.energy).unwrap_or(0.5);
        let color = colors.get(label).copied().unwrap_or(Rgb::CYAN);
        let strength = a.beat_strength.get(beat).copied().unwrap_or(0.5);
        let k = self.settings.intensity;
        if k <= 0.01 {
            return;
        }
        let is_downbeat = beat >= a.downbeat_phase && (beat - a.downbeat_phase).is_multiple_of(4);
        let new_section = section != self.last_section;
        self.last_section = section;
        let rp = |rng: &mut Rng| Pad::grid(rng.below(8) as u8, rng.below(8) as u8);

        if new_section && section.is_some() {
            let big = if energy > 0.7 { Effect::Flash } else { Effect::Wave };
            let origin = if big == Effect::Wave { Pad::grid(0, 7) } else { Pad::grid(3, 3) };
            self.trigger(big, origin, color, now, 0.9 * k);
            if energy > 0.7 {
                self.trigger(Effect::Wave, Pad::grid(7, 0), color.lerp(Rgb::WHITE, 0.3), now + 0.05, 0.8 * k);
            }
            return;
        }
        let hue_shift = |c: Rgb, rng: &mut Rng| c.lerp(Rgb::hsv(rng.float(), 0.9, 1.0), 0.25);
        if is_downbeat {
            let p = rp(&mut self.rng);
            let kind = if energy > 0.8 {
                Effect::Explosion
            } else if energy > 0.5 {
                Effect::Ripple
            } else {
                Effect::Glow
            };
            self.trigger(kind, p, color, now, (0.6 + 0.4 * strength) * k);
            if energy > 0.85 && self.rng.float() < 0.5 * k {
                let c = hue_shift(color, &mut self.rng);
                let p = rp(&mut self.rng);
                self.trigger(Effect::Rain, p, c, now, 0.7 * k);
            }
        } else {
            let n = if energy > 0.75 { 2 } else { 1 };
            for _ in 0..n {
                if self.rng.float() > 0.35 + 0.65 * k {
                    continue;
                }
                let p = rp(&mut self.rng);
                let kind = match self.rng.below(4) {
                    0 if energy > 0.6 => Effect::Cross,
                    1 => Effect::Sparkle,
                    _ => Effect::Glow,
                };
                let c = hue_shift(color, &mut self.rng);
                self.trigger(kind, p, c, now, (0.4 + 0.5 * strength) * k);
            }
        }
    }

    /// Teken achtergrond + alle actieve effecten op het speelveld (de rest van het frame blijft).
    pub fn render(&mut self, frame: &mut Frame, now: f64, background: Option<(Rgb, f32)>) {
        self.effects.retain(|e| now - e.start < e.duration);
        for pad in Pad::all_grid() {
            let (col, row) = pos(pad);
            let mut c = Rgb::BLACK;
            if self.settings.background
                && let Some((bg, level)) = background {
                    // Zachte verloop-gloed van onder naar boven, ademend met de luidheid.
                    let h = (8.0 - row) / 8.0;
                    let v = (0.05 + 0.12 * level) * (0.4 + 0.6 * h);
                    c = bg.scale(v);
                }
            for e in &self.effects {
                let v = e.sample(col, row, now);
                if v > 0.003 {
                    c = c.add(e.color.scale(v.min(1.0)));
                }
            }
            frame.add(pad, c);
        }
    }
}

/// VU-meter op de rechterkolom (8 knoppen, onder = zacht).
pub fn draw_vu(frame: &mut Frame, level: f32) {
    let lit = (level.clamp(0.0, 1.0) * 8.0).round() as u8;
    for i in 0..8u8 {
        // i = 0 bovenaan
        let from_bottom = 7 - i;
        let c = if from_bottom < lit {
            if from_bottom >= 6 {
                Rgb::RED
            } else if from_bottom >= 4 {
                Rgb::YELLOW
            } else {
                Rgb::GREEN
            }
        } else {
            Rgb::BLACK
        };
        frame.set(Pad::right(i), c.scale(0.8));
    }
}

/// Logo laten pulseren op de tel. `phase` = 0..1 binnen de huidige tel.
pub fn draw_logo(frame: &mut Frame, color: Rgb, phase: f32) {
    let v = (1.0 - phase.clamp(0.0, 1.0)).powi(2) * 0.9 + 0.1;
    frame.set(Pad::new(9, 9), color.scale(v));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_effect_lights_something_and_fades_out() {
        for kind in Effect::ALL {
            if kind == Effect::None {
                continue;
            }
            let mut le = LightEngine::new();
            le.settings.background = false;
            le.trigger(kind, Pad::grid(3, 4), Rgb::CYAN, 0.0, 1.0);
            let mut max_lit = 0;
            for step in 0..20 {
                let mut f = Frame::default();
                le.render(&mut f, step as f64 * 0.05, None);
                let lit = f.0.iter().filter(|c| !c.is_off()).count();
                max_lit = max_lit.max(lit);
            }
            assert!(max_lit > 0, "{kind:?} doet niets");
            let mut f = Frame::default();
            le.render(&mut f, 5.0, None);
            assert!(f.0.iter().all(|c| c.is_off()), "{kind:?} blijft branden");
            assert_eq!(le.active_count(), 0);
        }
    }

    #[test]
    fn auto_show_follows_the_beat() {
        let audio = crate::analysis::tests::synth_song(120.0, 16, 22050);
        let a = crate::analysis::analyze(&audio);
        let mut le = LightEngine::new();
        let colors = vec![Rgb::RED, Rgb::BLUE, Rgb::GREEN];
        let mut triggered = 0;
        let mut t = 0.0;
        while t < 8.0 {
            let before = le.active_count();
            le.auto_show(&a, &colors, t, t);
            if le.active_count() > before {
                triggered += 1;
            }
            let mut f = Frame::default();
            le.render(&mut f, t, Some((Rgb::RED, 0.5)));
            t += 1.0 / 60.0;
        }
        // 8 seconden bij 120 BPM = 16 tellen; de meeste tellen geven een effect.
        assert!(triggered >= 8 && triggered <= 17, "{triggered} effecten");
    }

    #[test]
    fn vu_meter() {
        let mut f = Frame::default();
        draw_vu(&mut f, 0.5);
        let lit = (0..8).filter(|i| !f.get(Pad::right(*i)).is_off()).count();
        assert_eq!(lit, 4);
        assert!(!f.get(Pad::right(7)).is_off(), "onderste knop moet aan zijn");
    }
}
