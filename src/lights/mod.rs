//! Light engine: effects when pads are pressed and an automatic light show on the music.
//! Everything is recalculated every frame (60×/s) into a `Frame`.

pub mod autoshow;
pub mod drawing;
pub mod edge;
pub mod fx;
pub mod library;
pub mod names;
// In de patronen is `i` steeds een lampje op het raster, in meer lijsten tegelijk.
#[allow(clippy::needless_range_loop)]
pub mod pattern;
pub mod presets;
mod sprites;

pub use fx::{Direction, Instance, LightFx, Palette, Shape};

use crate::analysis::Analysis;
use crate::device::{Frame, Pad, Rgb};
use crate::util::Rng;
use serde::{Deserialize, Serialize};

/// Hoe de lichtlagen van één pad op dezelfde druk reageren.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum LayerOrder {
    #[default]
    Together,
    Sequential,
}

impl LayerOrder {
    pub fn is_together(&self) -> bool {
        *self == Self::Together
    }

    pub fn schedule(self, layers: &[LightFx]) -> impl Iterator<Item = (f64, LightFx)> + '_ {
        let mut offset = 0.0;
        layers.iter().copied().enumerate().map(move |(i, mut fx)| {
            let start = offset;
            if self == Self::Sequential && i + 1 < layers.len() {
                // Een tussenlaag krijgt één begrensde doorloop. De laatste mag blijven staan.
                fx.latch = 0;
                fx.held = false;
                offset += fx.wait() + fx.duration();
            }
            (start, fx)
        })
    }
}

/// Grid coordinates (column, row from the top) as f32.
pub fn pos(p: Pad) -> (f32, f32) {
    match p.grid_pos() {
        Some((c, r)) => (c as f32, r as f32),
        None => {
            // Edge buttons: project just outside the grid.
            let c = p.x as f32 - 1.0;
            let r = 8.0 - p.y as f32;
            (c, r)
        }
    }
}

/// Settings for the automatic light show.
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct ShowSettings {
    /// 0..1: how much happens.
    pub intensity: f32,
    /// Background glow in the colour of the current section.
    pub background: bool,
    /// VU meter on the right-hand column.
    pub vu_meter: bool,
    /// Logo pulses on the beat.
    pub logo_pulse: bool,
    /// Effects when pads are pressed.
    pub press_effects: bool,
}

impl Default for ShowSettings {
    fn default() -> Self {
        Self { intensity: 0.8, background: true, vu_meter: true, logo_pulse: true, press_effects: true }
    }
}

pub struct LightEngine {
    effects: Vec<Instance>,
    rng: Rng,
    presses: u32,
    latch_batch: u64,
    pending_latches: [Option<(f64, u64)>; fx::LATCH_GROUPS as usize + 1],
    last_beat: Option<usize>,
    last_section: Option<usize>,
    pub settings: ShowSettings,
    /// Welke pads nu ingedrukt zijn (rij × 8 + kolom), voor lichten "zolang ingedrukt".
    held: [bool; 64],
}

impl Default for LightEngine {
    fn default() -> Self {
        Self::new()
    }
}

pub const MAX_EFFECTS: usize = 96;

impl LightEngine {
    pub fn new() -> Self {
        Self {
            effects: Vec::new(),
            rng: Rng::new(0x5EED),
            presses: 0,
            latch_batch: 0,
            pending_latches: [None; fx::LATCH_GROUPS as usize + 1],
            last_beat: None,
            last_section: None,
            settings: ShowSettings::default(),
            held: [false; 64],
        }
    }

    pub fn clear(&mut self) {
        self.effects.clear();
        self.pending_latches.fill(None);
        self.last_beat = None;
        self.last_section = None;
    }

    /// Alle lopende effecten dit nieuwe effect geven (live bijwerken in de licht-ontwerper).
    pub fn retune_all(&mut self, fx: &LightFx) {
        for e in &mut self.effects {
            e.retune(*fx);
        }
    }

    #[cfg_attr(not(test), allow(dead_code))]
    pub fn active_count(&self) -> usize {
        self.effects.len()
    }

    /// Een pad ingedrukt of losgelaten: lichten "zolang ingedrukt" van die pad blijven of doven uit.
    pub fn set_held(&mut self, pad: Pad, down: bool) {
        if let Some((c, r)) = pad.grid_pos() {
            self.held[usize::from(r) * 8 + usize::from(c)] = down;
        }
    }

    fn let_go_unheld(&mut self, now: f64) {
        for e in &mut self.effects {
            if e.fx.held {
                let (c, r) = e.pressed;
                let i = (r.round().clamp(0.0, 7.0) as usize) * 8 + c.round().clamp(0.0, 7.0) as usize;
                if !((0.0..8.0).contains(&c) && (0.0..8.0).contains(&r) && self.held[i]) {
                    e.let_go(now);
                }
            }
        }
    }

    /// Start one effect on a pad.
    pub fn trigger(&mut self, fx: &LightFx, pad: Pad, now: f64, intensity: f32) {
        self.start_layers(std::slice::from_ref(fx), pad, now, intensity, LayerOrder::Together);
    }

    /// De oude groep blijft zichtbaar tot de vroegste laag van de nieuwe druk begint.
    fn advance_latches(&mut self, now: f64) {
        for (group, pending) in self.pending_latches.iter_mut().enumerate() {
            if let Some((at, batch)) = *pending
                && at <= now
            {
                self.effects.retain_mut(|e| {
                    if usize::from(e.fx.latch) != group || e.latch_batch == batch {
                        return true;
                    }
                    if e.start >= at {
                        return false;
                    }
                    e.release(at);
                    e.alive(now)
                });
                *pending = None;
            }
        }
    }

    /// Alle blijvende lichten stoppen (bv. bij een nieuwe pagina of het einde van een liedje).
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn release_latched(&mut self) {
        self.pending_latches.fill(None);
        self.effects.retain(|e| !e.fx.latched());
    }

    /// Start all layers of a pad at once (counts as one press).
    pub fn trigger_layers(&mut self, layers: &[LightFx], pad: Pad, now: f64, intensity: f32) {
        self.start_layers(layers, pad, now, intensity, LayerOrder::Together);
        self.presses = self.presses.wrapping_add(1);
    }

    /// Een druk op een drumpad: net als `trigger_layers`, met de volgorde van zijn lagen.
    pub fn start_drum(&mut self, layers: &[LightFx], pad: Pad, now: f64, intensity: f32, order: LayerOrder) {
        self.start_layers(layers, pad, now, intensity, order);
        self.presses = self.presses.wrapping_add(1);
    }

    /// Een druk op een pad van het liedje (ook zonder eigen licht). Een pad zonder blijvende lagen
    /// beëindigt de blijvende lichten van groep 1 ("Tot de volgende pad"), met hun uitfade. Groepen
    /// 2–8 blijven staan tot een pad met hetzelfde groepnummer: zo kan een achtergrondlicht blijven.
    pub fn trigger_ordered(&mut self, layers: &[LightFx], pad: Pad, now: f64, intensity: f32, order: LayerOrder) {
        if !layers.iter().any(LightFx::latched) {
            self.pending_latches[1] = None;
            for e in self.effects.iter_mut().filter(|e| e.fx.latch == 1) {
                e.release(now);
            }
            self.effects.retain(|e| e.fx.latch != 1 || e.alive(now));
        }
        self.start_layers(layers, pad, now, intensity, order);
        self.presses = self.presses.wrapping_add(1);
    }

    fn start_layers(&mut self, layers: &[LightFx], pad: Pad, now: f64, intensity: f32, order: LayerOrder) {
        if layers.iter().any(LightFx::latched) {
            self.advance_latches(now);
            self.latch_batch = self.latch_batch.wrapping_add(1);
            let mut first = [f64::INFINITY; fx::LATCH_GROUPS as usize + 1];
            for (offset, fx) in order.schedule(layers).filter(|(_, f)| f.latched()) {
                let at = &mut first[usize::from(fx.latch)];
                *at = at.min(now + offset + fx.wait());
            }
            for (group, at) in first.into_iter().enumerate().filter(|(_, at)| at.is_finite()) {
                if let Some((_, replaced)) = self.pending_latches[group] {
                    self.effects.retain(|e| usize::from(e.fx.latch) != group || e.latch_batch != replaced);
                }
                self.pending_latches[group] = Some((at, self.latch_batch));
            }
        }
        for (offset, fx) in order.schedule(layers) {
            self.trigger_at(&fx, pos(pad), now, offset, intensity, order);
        }
    }

    fn trigger_at(&mut self, fx: &LightFx, origin: (f32, f32), now: f64, offset: f64, intensity: f32, order: LayerOrder) {
        // Een lang effect dat op deze pad al loopt: verlengen in plaats van stapelen,
        // zodat het rustig doorgaat als je de pad nog eens indrukt.
        if order.is_together()
            && !fx.latched()
            && !fx.held
            && fx.is_long()
            && fx.wait() == 0.0
            && let Some(e) = self.effects.iter_mut().find(|e| e.fx == *fx && e.origin == origin && e.start <= now && e.alive(now))
        {
            e.extend(now);
            e.intensity = e.intensity.max(intensity.clamp(0.0, 1.5));
            return;
        }
        if self.effects.len() >= MAX_EFFECTS {
            // Vol: het effect dat het eerst klaar is, maakt plaats (lange effecten blijven staan).
            if let Some(i) = self.effects.iter().position(|e| !e.alive(now)) {
                self.effects.remove(i);
            } else if let Some((i, _)) = self.effects.iter().enumerate().filter(|(_, e)| !e.fx.latched()).min_by(|a, b| (a.1.start + a.1.duration).total_cmp(&(b.1.start + b.1.duration))) {
                self.effects.remove(i);
            } else if let Some(i) = self.effects.iter().position(Instance::releasing) {
                self.effects.remove(i);
            } else {
                return;
            }
        }
        let seed = self.rng.next_u64();
        let mut effect = Instance::new(*fx, origin, now + offset, intensity, seed, self.presses);
        effect.latch_batch = self.latch_batch;
        self.effects.push(effect);
    }

    /// Automatic light show: effects on beats, bars and new sections.
    /// `t` is the position in the song (s), `now` the light engine's clock.
    pub fn auto_show(&mut self, a: &Analysis, colors: &[Rgb], t: f64, now: f64) {
        let beat = a.beat_at(t);
        if a.beats.is_empty() || t < a.beats[0] - 0.01 {
            return;
        }
        if self.last_beat == Some(beat) {
            return;
        }
        // Jump (seek/rewind)? Then only update.
        let jumped = self.last_beat.is_none_or(|lb| beat < lb || beat > lb + 2);
        self.last_beat = Some(beat);
        if jumped && (t - a.beats[beat]) > 0.1 {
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
            if energy > 0.7 {
                self.trigger(&LightFx::new(Shape::Flash, color), Pad::grid(3, 3), now, 0.9 * k);
                let fx = LightFx { size: 2.0, ..LightFx::new(Shape::Sweep, color.lerp(Rgb::WHITE, 0.3)) };
                self.trigger(&fx, Pad::grid(7, 0), now + 0.05, 0.8 * k);
            } else {
                let fx = LightFx { size: 2.0, ..LightFx::new(Shape::Sweep, color) };
                self.trigger(&fx, Pad::grid(0, 7), now, 0.9 * k);
            }
            return;
        }
        let hue_shift = |c: Rgb, rng: &mut Rng| c.lerp(Rgb::hsv(rng.float(), 0.9, 1.0), 0.25);
        if is_downbeat {
            let p = rp(&mut self.rng);
            let shape = if energy > 0.8 {
                Shape::Burst
            } else if energy > 0.5 {
                Shape::Ripple
            } else {
                Shape::Glow
            };
            self.trigger(&LightFx::new(shape, color), p, now, (0.6 + 0.4 * strength) * k);
            if energy > 0.85 && self.rng.float() < 0.5 * k {
                let c = hue_shift(color, &mut self.rng);
                let p = rp(&mut self.rng);
                self.trigger(&LightFx::new(Shape::Rain, c), p, now, 0.7 * k);
            }
        } else {
            let n = if energy > 0.75 { 2 } else { 1 };
            for _ in 0..n {
                if self.rng.float() > 0.35 + 0.65 * k {
                    continue;
                }
                let p = rp(&mut self.rng);
                let shape = match self.rng.below(4) {
                    0 if energy > 0.6 => Shape::Plus,
                    1 => Shape::Sparkle,
                    _ => Shape::Glow,
                };
                let c = hue_shift(color, &mut self.rng);
                self.trigger(&LightFx::new(shape, c), p, now, (0.4 + 0.5 * strength) * k);
            }
        }
    }

    /// Draw the background plus all active effects on the grid (the rest of the frame is kept).
    pub fn render(&mut self, frame: &mut Frame, now: f64, background: Option<(Rgb, f32)>) {
        self.advance_latches(now);
        self.let_go_unheld(now);
        self.effects.retain(|e| e.alive(now));
        for pad in Pad::all_grid() {
            let (col, row) = pos(pad);
            let mut c = Rgb::BLACK;
            if self.settings.background
                && let Some((bg, level)) = background
            {
                // Soft gradient glow from bottom to top, breathing with the loudness.
                let h = (8.0 - row) / 8.0;
                let v = (0.05 + 0.12 * level) * (0.4 + 0.6 * h);
                c = bg.scale(v);
            }
            // Getekende lichten liggen bovenop met hun eigen kleur. Net als op een echte Launchpad
            // wint per lampje de tekening die het het laatst veranderde, ook als ze het uitzette:
            // anders bleven resten van oudere lichtclips staan waar de nieuwe ze al had uitgezet.
            let mut drawn: Option<(f64, Rgb)> = None;
            for e in &self.effects {
                if e.fx.shape == Shape::Drawing {
                    if let Some(at) = e.drawn_write(col, row, now)
                        && drawn.is_none_or(|(t, _)| at >= t)
                    {
                        drawn = Some((at, e.sample(col, row, now)));
                    }
                    continue;
                }
                let s = e.sample(col, row, now);
                if !s.is_off() {
                    c = c.add(s);
                }
            }
            frame.add(pad, drawn.map(|(_, s)| s).filter(|s| !s.is_off()).unwrap_or(c));
        }
    }

    /// Alleen het licht dat de lopende effecten op de randknoppen geven (`all` = ook doorlopend
    /// licht van gewone effecten, anders alleen randlagen en getekend randlicht).
    pub fn edge_light(&self, now: f64, all: bool) -> Frame {
        let mut f = Frame::default();
        self.render_edges_of(&mut f, now, !all);
        f
    }

    /// `edge_light` bij het beeld optellen.
    pub fn add_edge_light(frame: &mut Frame, light: &Frame) {
        for pad in edge::all() {
            let c = light.get(pad);
            if !c.is_off() {
                frame.add(pad, c);
            }
        }
    }

    fn render_edges_of(&self, frame: &mut Frame, now: f64, drawn_only: bool) {
        if drawn_only && !self.effects.iter().any(|e| e.draws_edges()) {
            return;
        }
        for pad in edge::all() {
            let (col, row) = pos(pad);
            let mut c = Rgb::BLACK;
            // Tekeningen: de laatste die dit lampje veranderde wint (zoals bij de pads).
            let mut drawn: Option<(f64, Rgb)> = None;
            for e in self.effects.iter().filter(|e| !drawn_only || e.draws_edges()) {
                if e.fx.shape == Shape::Drawing {
                    if let Some(at) = e.drawn_write(col, row, now)
                        && drawn.is_none_or(|(t, _)| at >= t)
                    {
                        drawn = Some((at, e.sample(col, row, now)));
                    }
                    continue;
                }
                let s = e.sample(col, row, now);
                if !s.is_off() {
                    c = c.add(s);
                }
            }
            let c = drawn.map(|(_, s)| s).filter(|s| !s.is_off()).unwrap_or(c);
            if !c.is_off() {
                frame.add(pad, c);
            }
        }
    }
}

/// VU meter on the right-hand column (8 buttons, bottom = quiet).
pub fn draw_vu(frame: &mut Frame, level: f32) {
    let lit = (level.clamp(0.0, 1.0) * 8.0).round() as u8;
    for i in 0..8u8 {
        // i = 0 at the top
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

/// Pulse the logo on the beat. `phase` = 0..1 within the current beat.
pub fn draw_logo(frame: &mut Frame, color: Rgb, phase: f32) {
    let v = (1.0 - phase.clamp(0.0, 1.0)).powi(2) * 0.9 + 0.1;
    frame.set(Pad::new(9, 9), color.scale(v));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_light_while_held_stays_on_its_colour_until_the_pad_is_let_go() {
        let pad = Pad::grid(3, 3);
        let fx = LightFx { held: true, freeze: 1.0, fade_out: 0.2, ..LightFx::new(fx::Shape::Hold, Rgb::RED) };
        assert!(fx.freezes() && fx.duration().is_infinite());
        let lit = |e: &mut LightEngine, t: f64| {
            let mut f = Frame::default();
            e.render(&mut f, t, None);
            f.get(pad)
        };
        // Vastgehouden: ver na één doorloop nog steeds op volle kleur.
        let mut e = LightEngine::new();
        e.set_held(pad, true);
        e.trigger(&fx, pad, 0.0, 1.0);
        let c = fx.cycle();
        let full = lit(&mut e, c + 0.01);
        assert!(full.r > 100, "brandt na een doorloop: {full:?}");
        assert_eq!(lit(&mut e, c * 10.0 + 5.0), full, "blijft op dezelfde kleur zolang je vasthoudt");
        assert_eq!(e.active_count(), 1);
        // Loslaten: dooft uit met de uitdoof-tijd en is dan weg.
        e.set_held(pad, false);
        let t = c * 10.0 + 6.0;
        lit(&mut e, t);
        assert!(lit(&mut e, t + 0.1).r < full.r, "dooft uit na loslaten");
        lit(&mut e, t + 0.5);
        assert_eq!(e.active_count(), 0);
        // Zonder vasthouden (afspelen, voorbeeld): één doorloop, dan uit.
        let mut e = LightEngine::new();
        e.trigger(&fx, pad, 0.0, 1.0);
        lit(&mut e, c + 0.01);
        lit(&mut e, c + 0.5);
        assert_eq!(e.active_count(), 0);
        // Opnieuw drukken stapelt niet op een licht dat al uitdooft, maar begint een nieuw.
        let mut e = LightEngine::new();
        e.set_held(pad, true);
        e.trigger(&fx, pad, 0.0, 1.0);
        lit(&mut e, c + 1.0);
        e.set_held(pad, false);
        lit(&mut e, c + 1.05);
        e.set_held(pad, true);
        e.trigger(&fx, pad, c + 1.1, 1.0);
        lit(&mut e, c + 3.0);
        assert_eq!(e.active_count(), 1, "het oude is uitgedoofd, het nieuwe blijft");
    }

    #[test]
    fn a_newer_drawing_that_turns_a_light_off_wins_like_on_a_launchpad() {
        use super::drawing::{DrawFrame, Drawing};
        // A: pad (0,0) rood, 1 s lang. B: pad (0,0) eerst groen, dan uit.
        let mut a = Drawing { id: 0x6100_0001, ..Drawing::new("a") };
        a.frames = vec![DrawFrame { ms: 1000, ..Default::default() }];
        a.frames[0].set(0, 0, Rgb::RED);
        let mut b = Drawing { id: 0x6100_0002, ..Drawing::new("b") };
        b.frames = vec![DrawFrame { ms: 100, ..Default::default() }, DrawFrame { ms: 400, ..Default::default() }];
        b.frames[0].set(0, 0, Rgb::GREEN);
        drawing::register(&a);
        drawing::register(&b);
        let mut eng = LightEngine::default();
        let pad = Pad::grid(0, 0);
        eng.trigger_layers(&[LightFx::drawn(a.id)], pad, 0.0, 1.0);
        eng.trigger_layers(&[LightFx::drawn(b.id)], Pad::grid(5, 5), 0.2, 1.0);
        let at = |eng: &mut LightEngine, t: f64| {
            let mut f = Frame::default();
            eng.render(&mut f, t, None);
            f.get(pad)
        };
        assert!(at(&mut eng, 0.1).r > 100, "eerst rood van A");
        assert!(at(&mut eng, 0.25).g > 100, "B zet hem groen");
        assert!(at(&mut eng, 0.45).is_off(), "B zet hem uit: geen rest van A meer");
    }

    #[test]
    fn a_drawing_shows_its_own_colour_on_top() {
        let mut d = drawing::Drawing::new("vast");
        let teal = Rgb::new(0, 60, 70);
        d.frames[0].set(2, 2, teal);
        d.frames[0].ms = 1000;
        drawing::register(&d);
        let mut le = LightEngine::new();
        // Zachte druk zoals in Spelen, met een ander effect en achtergrond eronder.
        le.trigger(&LightFx::new(Shape::Glow, Rgb::RED), Pad::grid(2, 2), 0.0, 1.0);
        le.trigger(&LightFx::drawn(d.id), Pad::grid(2, 2), 0.0, 0.55);
        let mut f = Frame::default();
        le.render(&mut f, 0.1, Some((Rgb::WHITE, 1.0)));
        assert_eq!(f.get(Pad::grid(2, 2)), teal, "precies de getekende kleur");
    }

    #[test]
    fn every_shape_lights_something_and_fades_out() {
        for shape in Shape::ALL {
            let mut le = LightEngine::new();
            le.settings.background = false;
            le.trigger(&LightFx::new(shape, Rgb::CYAN), Pad::grid(3, 4), 0.0, 1.0);
            let mut max_lit = 0;
            for step in 0..60 {
                let mut f = Frame::default();
                le.render(&mut f, step as f64 * 0.04, None);
                let lit = f.0.iter().filter(|c| !c.is_off()).count();
                max_lit = max_lit.max(lit);
            }
            assert!(max_lit > 0, "{shape:?} doet niets");
            let mut f = Frame::default();
            le.render(&mut f, 10.0, None);
            assert!(f.0.iter().all(|c| c.is_off()), "{shape:?} blijft branden");
            assert_eq!(le.active_count(), 0);
        }
    }

    #[test]
    fn layers_stack() {
        let mut le = LightEngine::new();
        let layers = [LightFx::new(Shape::Glow, Rgb::RED), LightFx::new(Shape::Flash, Rgb::BLUE)];
        le.trigger_layers(&layers, Pad::grid(0, 0), 0.0, 1.0);
        assert_eq!(le.active_count(), 2);
        let mut f = Frame::default();
        le.render(&mut f, 0.02, None);
        let c = f.get(Pad::grid(0, 0));
        assert!(c.r > 0 && c.b > 0, "beide lagen zichtbaar: {c:?}");
    }

    #[test]
    fn sequential_layers_respect_duration_wait_and_last_latch() {
        let mut engine = LightEngine::new();
        let pad = Pad::grid(3, 3);
        let first = LightFx { length: 0.5, delay: 0.125, latch: 1, ..LightFx::new(Shape::Dot, Rgb::RED) };
        let last = LightFx { delay: 0.25, latch: 1, ..LightFx::new(Shape::Dot, Rgb::BLUE) };
        engine.trigger_ordered(&[first, last], pad, 0.0, 1.0, LayerOrder::Sequential);
        for (t, expected) in [(0.01, Rgb::BLACK), (0.25, Rgb::RED), (0.70, Rgb::BLACK), (0.9, Rgb::BLUE), (90.0, Rgb::BLUE)] {
            let mut frame = Frame::default();
            engine.render(&mut frame, t, None);
            assert_eq!(frame.get(pad), expected, "tijd {t}");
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
        // 8 seconds at 120 BPM = 16 beats; most beats give an effect.
        assert!((8..=17).contains(&triggered), "{triggered} effecten");
    }

    #[test]
    fn long_effects_are_extended_and_survive_many_presses() {
        let mut le = LightEngine::new();
        let eq = LightFx { length: 10.0, ..LightFx::new(Shape::Equalizer, Rgb::GREEN) };
        le.trigger(&eq, Pad::grid(0, 0), 0.0, 1.0);
        le.trigger(&eq, Pad::grid(0, 0), 4.0, 1.0);
        assert_eq!(le.active_count(), 1, "zelfde pad = verlengen, niet stapelen");
        // Heel veel korte effecten op andere pads mogen het lange effect niet wegduwen.
        for i in 0..300 {
            le.trigger(&LightFx::new(Shape::Glow, Rgb::RED), Pad::grid((i % 8) as u8, 3), 5.0 + i as f64 * 0.01, 1.0);
        }
        let mut f = Frame::default();
        le.render(&mut f, 13.0, None);
        assert!((0..8).all(|c| !f.get(Pad::grid(c, 7)).is_off()), "de equalizer loopt nog op 13 s");
        assert!(le.effects.iter().any(|e| e.fx.shape == Shape::Equalizer));
    }

    #[test]
    fn until_the_next_pad_also_ends_on_a_pad_without_lights_with_its_fade() {
        let mut le = LightEngine::new();
        le.settings.background = false;
        let red = LightFx { latch: 1, fade_out: 1.0, ..LightFx::new(Shape::Dot, Rgb::RED) };
        let bg = LightFx { latch: 2, ..LightFx::new(Shape::Dot, Rgb::GREEN) };
        le.trigger_ordered(&[red], Pad::grid(0, 0), 0.0, 1.0, LayerOrder::Together);
        le.trigger_ordered(&[bg], Pad::grid(7, 7), 0.0, 1.0, LayerOrder::Together);
        // Volgende pad zonder licht (of zonder 'blijven'): rood dooft uit, groen (groep 2) blijft.
        le.trigger_ordered(&[], Pad::grid(3, 3), 10.0, 1.0, LayerOrder::Together);
        let mut f = Frame::default();
        le.render(&mut f, 10.5, None);
        let r = f.get(Pad::grid(0, 0));
        assert!(!r.is_off() && r.r < 250, "halverwege de uitfade: {r:?}");
        let mut f = Frame::default();
        le.render(&mut f, 11.2, None);
        assert!(f.get(Pad::grid(0, 0)).is_off(), "na de uitfade uit");
        assert!(!f.get(Pad::grid(7, 7)).is_off(), "groep 2 blijft staan");
        // Drumpads (trigger_layers) laten het licht staan.
        let mut le = LightEngine::new();
        le.settings.background = false;
        le.trigger_ordered(&[red], Pad::grid(0, 0), 0.0, 1.0, LayerOrder::Together);
        le.trigger_layers(&[], Pad::grid(3, 3), 5.0, 1.0);
        let mut f = Frame::default();
        le.render(&mut f, 9.0, None);
        assert!(!f.get(Pad::grid(0, 0)).is_off());
    }

    #[test]
    fn a_layer_can_spill_onto_the_edge_buttons_on_its_own() {
        let mut le = LightEngine::new();
        le.settings.background = false;
        // Grote gloed in de hoek rechtsboven: zonder doorlopen blijft de rand donker.
        let glow = LightFx { size: 4.0, ..LightFx::new(Shape::Glow, Rgb::RED) };
        le.trigger_layers(&[glow], Pad::grid(7, 7), 0.0, 1.0);
        let lit = |le: &LightEngine| {
            let f = le.edge_light(0.05, false);
            edge::all().iter().any(|p| !f.get(*p).is_off())
        };
        assert!(!lit(&le));
        let mut le2 = LightEngine::new();
        le2.settings.background = false;
        le2.trigger_layers(&[LightFx { spill: true, ..glow }], Pad::grid(7, 7), 0.0, 1.0);
        assert!(lit(&le2), "met 'Ook op de randknoppen' loopt de gloed door op de rand");
        // Bewaard alleen als het aan staat.
        assert!(!serde_json::to_string(&glow).unwrap().contains("spill"));
    }

    #[test]
    fn latched_lights_stay_until_the_next_pad_in_the_group_takes_over() {
        let mut le = LightEngine::new();
        le.settings.background = false;
        let red = LightFx { latch: 1, ..LightFx::new(Shape::Dot, Rgb::RED) };
        let blue = LightFx { latch: 1, ..LightFx::new(Shape::Dot, Rgb::BLUE) };
        let other = LightFx { latch: 2, ..LightFx::new(Shape::Dot, Rgb::GREEN) };
        le.trigger_layers(&[red], Pad::grid(0, 0), 0.0, 1.0);
        le.trigger_layers(&[other], Pad::grid(7, 7), 0.0, 1.0);
        let mut f = Frame::default();
        le.render(&mut f, 30.0, None);
        assert!(!f.get(Pad::grid(0, 0)).is_off(), "rood blijft staan");
        le.trigger_layers(&[blue], Pad::grid(5, 5), 31.0, 1.0);
        let mut f = Frame::default();
        le.render(&mut f, 31.1, None);
        assert!(f.get(Pad::grid(0, 0)).is_off(), "blauw neemt het over van rood");
        assert!(!f.get(Pad::grid(5, 5)).is_off());
        assert!(!f.get(Pad::grid(7, 7)).is_off(), "groep 2 blijft staan");
        // Een pad met twee blijvende lagen in dezelfde groep houdt beide lagen.
        let two = [LightFx { latch: 3, ..LightFx::new(Shape::Dot, Rgb::RED) }, LightFx { latch: 3, ..LightFx::new(Shape::Frame, Rgb::BLUE) }];
        le.trigger_layers(&two, Pad::grid(3, 3), 32.0, 1.0);
        assert_eq!(le.effects.iter().filter(|e| e.fx.latch == 3).count(), 2);
        le.release_latched();
        assert_eq!(le.active_count(), 0);
    }

    #[test]
    fn delayed_latch_keeps_the_old_lights_and_cancels_superseded_presses() {
        let mut engine = LightEngine::new();
        let a = Pad::grid(0, 0);
        let b = Pad::grid(2, 2);
        let c = Pad::grid(7, 7);
        let dot = LightFx { latch: 1, fade_out: 0.25, ..LightFx::new(Shape::Dot, Rgb::RED) };
        engine.trigger_layers(&[dot], a, 0.0, 1.0);
        let delayed = LightFx { delay: 1.0, ..dot };
        engine.trigger_layers(&[delayed], b, 1.0, 1.0);
        engine.trigger_layers(&[delayed, LightFx { delay: 1.5, ..dot }], c, 1.5, 1.0);
        let mut render = |now| {
            let mut frame = Frame::default();
            engine.render(&mut frame, now, None);
            (frame.get(a), frame.get(b), frame.get(c))
        };
        assert_eq!(render(2.1), (Rgb::RED, Rgb::BLACK, Rgb::BLACK));
        let (old, canceled, current) = render(2.6);
        assert!(!old.is_off() && old != Rgb::RED);
        assert!(canceled.is_off() && !current.is_off());
        assert_eq!(render(3.4), (Rgb::BLACK, Rgb::BLACK, Rgb::RED));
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
