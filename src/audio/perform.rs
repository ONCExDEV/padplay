//! Live effecten over alles wat je hoort: vasthouden = aan, loslaten = uit.
//!
//! Alles loopt op de audio-thread mee, met het tempo van wat er speelt. De laatste seconden geluid
//! worden steeds onthouden; stotteren, achteruit en de platenstop lezen daaruit.

use super::fx::{Delay, Reverb, Svf, coef};

/// Een live effect. De volgorde is die van de knoppen op de Launchpad, van boven naar beneden.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Effect {
    Echo,
    Reverb,
    Rise,
    Muffle,
    Stutter,
    Chop,
    Reverse,
    Stop,
}

pub const EFFECTS: usize = 8;

impl Effect {
    pub const ALL: [Effect; EFFECTS] = [Effect::Echo, Effect::Reverb, Effect::Rise, Effect::Muffle, Effect::Stutter, Effect::Chop, Effect::Reverse, Effect::Stop];

    pub fn name(self) -> &'static str {
        match self {
            Effect::Echo => "Echo",
            Effect::Reverb => t!("Galm", "Reverb"),
            Effect::Rise => t!("Opbouw", "Build-up"),
            Effect::Muffle => t!("Dof", "Muffle"),
            Effect::Stutter => t!("Stotter", "Stutter"),
            Effect::Chop => t!("Hakken", "Chop"),
            Effect::Reverse => t!("Achteruit", "Reverse"),
            Effect::Stop => t!("Platenstop", "Tape stop"),
        }
    }

    pub fn what(self) -> &'static str {
        match self {
            Effect::Echo => t!("Wat je nu hoort herhaalt zich en sterft weg", "What you hear now repeats and fades away"),
            Effect::Reverb => t!("Alsof het in een grote zaal speelt", "As if it plays in a big hall"),
            Effect::Rise => t!("Haalt de lage tonen steeds verder weg. Laat los voor de drop", "Takes away more and more of the bass. Let go for the drop"),
            Effect::Muffle => t!("Alsof het uit de kamer ernaast komt", "As if it comes from the room next door"),
            Effect::Stutter => t!("Herhaalt het laatste stukje", "Repeats the last bit"),
            Effect::Chop => t!("Hakt het geluid in stukjes op de maat", "Chops the sound into pieces on the beat"),
            Effect::Reverse => t!("Speelt achterstevoren", "Plays backwards"),
            Effect::Stop => t!("Remt af tot stilstand, als een platenspeler", "Slows down to a stop, like a record player"),
        }
    }

    pub fn color(self) -> crate::device::Rgb {
        use crate::device::Rgb;
        match self {
            Effect::Echo => Rgb::new(60, 130, 255),
            Effect::Reverb => Rgb::new(150, 80, 255),
            Effect::Rise => Rgb::new(30, 220, 230),
            Effect::Muffle => Rgb::new(30, 200, 110),
            Effect::Stutter => Rgb::new(255, 200, 20),
            Effect::Chop => Rgb::new(255, 130, 20),
            Effect::Reverse => Rgb::new(255, 70, 160),
            Effect::Stop => Rgb::new(255, 40, 40),
        }
    }
}

/// Zoveel seconden geluid blijft onthouden.
const MEMORY: f32 = 12.0;

/// Wat het gewone geluid vervangt.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Swap {
    /// Vanaf frame `from`, `len` lang, op plek `at`.
    Stutter {
        from: u64,
        at: u32,
        len: u32,
    },
    Reverse {
        from: u64,
        at: u32,
    },
    /// Leest steeds trager: plek en snelheid.
    Stop {
        at: f64,
        speed: f64,
    },
}

pub struct Perform {
    rate: f32,
    /// Seconden per tel.
    beat: f32,
    want: [f32; EFFECTS],
    now: [f32; EFFECTS],
    memory: Vec<(f32, f32)>,
    frame: u64,
    swap: Option<Swap>,
    /// Vloeiend over een sprong in het geluid heen: het verschil sterft snel weg.
    jump: bool,
    bump: (f32, f32),
    last: (f32, f32),
    delay: Delay,
    reverb: Reverb,
    lp: [Svf; 2],
    hp: [Svf; 2],
    chop: u32,
    gate: f32,
    /// Frames sinds er nog iets uit de echo of galm kwam.
    quiet: u32,
}

impl Perform {
    pub fn new(rate: u32) -> Self {
        let mut reverb = Reverb::new(rate);
        reverb.set_room(0.85);
        let mut p = Self {
            rate: rate.max(1) as f32,
            beat: 0.5,
            want: [0.0; EFFECTS],
            now: [0.0; EFFECTS],
            memory: vec![(0.0, 0.0); (MEMORY * rate.max(1) as f32) as usize],
            frame: 0,
            swap: None,
            jump: false,
            bump: (0.0, 0.0),
            last: (0.0, 0.0),
            delay: Delay::new(rate),
            reverb,
            lp: [Svf::default(); 2],
            hp: [Svf::default(); 2],
            chop: 0,
            gate: 1.0,
            quiet: u32::MAX,
        };
        p.set_beat(0.5);
        p
    }

    /// Seconden per tel van wat er speelt.
    pub fn set_beat(&mut self, secs: f32) {
        if secs.is_finite() && (0.2..=2.0).contains(&secs) {
            self.beat = secs;
            self.delay.set(secs * 0.75, 0.62);
        }
    }

    /// Een effect aan (0..1 = hoe sterk) of uit (0).
    pub fn set(&mut self, i: usize, amount: f32) {
        if i >= EFFECTS {
            return;
        }
        let a = if amount.is_finite() { amount.clamp(0.0, 1.0) } else { 0.0 };
        let was = std::mem::replace(&mut self.want[i], a);
        let e = Effect::ALL[i];
        if matches!(e, Effect::Stutter | Effect::Reverse | Effect::Stop) && a != was {
            // Het laatst ingedrukte effect telt; bij loslaten komt een ander dat nog vast is terug.
            let on = if a > 0.0 { Some(e) } else { [Effect::Stutter, Effect::Reverse, Effect::Stop].into_iter().find(|e| self.want[*e as usize] > 0.0) };
            self.swap = on.map(|e| self.begin(e));
            self.jump = true;
        }
        if e == Effect::Chop && was == 0.0 {
            self.chop = 0;
        }
    }

    fn begin(&self, e: Effect) -> Swap {
        match e {
            Effect::Stutter => {
                // Sterker = kortere stukjes: een halve, kwart of achtste tel.
                let a = self.want[Effect::Stutter as usize];
                let part = if a < 0.4 {
                    0.5
                } else if a < 0.8 {
                    0.25
                } else {
                    0.125
                };
                let len = ((self.beat * part * self.rate) as u32).max(64);
                Swap::Stutter { from: self.frame.saturating_sub(u64::from(len)), at: 0, len }
            }
            Effect::Reverse => Swap::Reverse { from: self.frame, at: 0 },
            _ => Swap::Stop { at: self.frame as f64, speed: 1.0 },
        }
    }

    pub fn off(&mut self) {
        for i in 0..EFFECTS {
            self.set(i, 0.0);
        }
    }

    /// Niets aan en niets dat nog naklinkt?
    pub fn idle(&self) -> bool {
        self.swap.is_none() && self.quiet > self.rate as u32 && self.bump == (0.0, 0.0) && self.want.iter().chain(&self.now).all(|x| *x == 0.0)
    }

    fn at(&self, frame: u64) -> (f32, f32) {
        let n = self.memory.len() as u64;
        // Wat nog niet of niet meer in het geheugen staat is stil.
        if frame >= self.frame || self.frame - frame > n - 1 { (0.0, 0.0) } else { self.memory[(frame % n) as usize] }
    }

    #[inline]
    pub fn process(&mut self, l: f32, r: f32) -> (f32, f32) {
        let n = self.memory.len() as u64;
        self.memory[(self.frame % n) as usize] = (l, r);
        self.frame += 1;
        if self.idle() {
            self.last = (l, r);
            return (l, r);
        }
        let (mut l, mut r) = self.swapped(l, r);

        // Sprongen glad maken.
        if std::mem::take(&mut self.jump) {
            self.bump = (self.last.0 - l, self.last.1 - r);
        }
        self.last = (l + self.bump.0, r + self.bump.1);
        (l, r) = self.last;
        let keep = 1.0 - 400.0 / self.rate;
        self.bump = (self.bump.0 * keep, self.bump.1 * keep);
        if self.bump.0.abs() + self.bump.1.abs() < 1e-5 {
            self.bump = (0.0, 0.0);
        }

        // Filters glijden, de rest is er vrijwel meteen.
        let slow = 1.0 / (0.12 * self.rate);
        let fast = 1.0 / (0.004 * self.rate);
        for i in 0..EFFECTS {
            let slide = i == Effect::Rise as usize || i == Effect::Muffle as usize;
            // Loslaten van de opbouw is de drop: die komt direct terug.
            let k = if slide && self.want[i] > 0.0 { slow } else { fast };
            let d = self.want[i] - self.now[i];
            self.now[i] = if d.abs() < 1e-4 { self.want[i] } else { self.now[i] + d * k };
        }

        let a = self.now[Effect::Chop as usize];
        if a > 0.0 || self.gate < 1.0 {
            let len = (self.beat * 0.25 * self.rate).max(32.0);
            let open = (self.chop as f32 % len) < len * (0.75 - 0.4 * a);
            self.chop = self.chop.wrapping_add(1);
            let to = if open || self.want[Effect::Chop as usize] == 0.0 { 1.0 } else { 0.0 };
            self.gate += (to - self.gate) * (1.0 / (0.0015 * self.rate)).min(1.0);
            if (to - self.gate).abs() < 1e-4 {
                self.gate = to;
            }
            (l, r) = (l * self.gate, r * self.gate);
        }
        let a = self.now[Effect::Rise as usize];
        if a > 0.0 {
            let g = coef(25.0 * 120f32.powf(a), self.rate as u32);
            let wet = (a * 8.0).min(1.0);
            let (hl, hr) = (self.hp[0].run(l, g, 0.9).1, self.hp[1].run(r, g, 0.9).1);
            (l, r) = (l + (hl - l) * wet, r + (hr - r) * wet);
        }
        let a = self.now[Effect::Muffle as usize];
        if a > 0.0 {
            let g = coef(6_000.0 * (1.0f32 / 25.0).powf(a), self.rate as u32);
            let wet = (a * 8.0).min(1.0);
            let (dl, dr) = (self.lp[0].run(l, g, 0.9).0, self.lp[1].run(r, g, 0.9).0);
            (l, r) = (l + (dl - l) * wet, r + (dr - r) * wet);
        }
        let (e, v) = (self.now[Effect::Echo as usize], self.now[Effect::Reverb as usize]);
        if e > 0.0 || v > 0.0 {
            self.quiet = 0;
        }
        if self.quiet <= self.rate as u32 {
            let (el, er) = self.delay.process(l * e, r * e);
            let (vl, vr) = self.reverb.process(l * v + el * 0.15, r * v + er * 0.15);
            // Met veel galm zakt het droge geluid iets weg, anders wordt het alleen maar harder.
            let dry = 1.0 - 0.4 * v;
            let (wl, wr) = (el * 0.8 + vl * 0.65, er * 0.8 + vr * 0.65);
            if wl.abs() + wr.abs() > 1e-4 {
                self.quiet = 0;
            } else {
                self.quiet += 1;
            }
            (l, r) = (l * dry + wl, r * dry + wr);
        }
        (l, r)
    }

    /// Het gewone geluid, of wat er voor in de plaats komt.
    fn swapped(&mut self, l: f32, r: f32) -> (f32, f32) {
        match self.swap {
            None => (l, r),
            Some(Swap::Stutter { from, at, len }) => {
                let out = self.at(from + u64::from(at));
                let mut next = at + 1;
                if next >= len {
                    next = 0;
                    self.jump = true;
                }
                self.swap = Some(Swap::Stutter { from, at: next, len });
                out
            }
            Some(Swap::Reverse { from, at }) => {
                let out = self.at(from.saturating_sub(u64::from(at) + 1));
                // Het geheugen is eindig: op tijd opnieuw vanaf nu.
                self.swap = Some(if f64::from(at) * 2.0 > self.memory.len() as f64 * 0.95 {
                    self.jump = true;
                    Swap::Reverse { from: self.frame, at: 0 }
                } else {
                    Swap::Reverse { from, at: at + 1 }
                });
                out
            }
            Some(Swap::Stop { at, speed }) => {
                let (a, b) = (self.at(at as u64), self.at(at as u64 + 1));
                let t = at.fract() as f32;
                let secs = f64::from(1.5 - 1.1 * self.want[Effect::Stop as usize]);
                let next = (speed - 1.0 / (secs * f64::from(self.rate))).max(0.0);
                self.swap = Some(Swap::Stop { at: at + speed, speed: next });
                // De laatste trage draaien zijn alleen nog gerommel.
                let g = (speed * 6.0).min(1.0) as f32;
                ((a.0 + (b.0 - a.0) * t) * g, (a.1 + (b.1 - a.1) * t) * g)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: u32 = 24_000;

    fn sine(n: usize, hz: f32) -> Vec<f32> {
        (0..n).map(|i| (i as f32 * hz * std::f32::consts::TAU / RATE as f32).sin() * 0.5).collect()
    }

    fn run(p: &mut Perform, x: &[f32]) -> Vec<f32> {
        x.iter().map(|s| p.process(*s, *s).0).collect()
    }

    fn loud(x: &[f32]) -> f32 {
        (x.iter().map(|v| v * v).sum::<f32>() / x.len() as f32).sqrt()
    }

    #[test]
    fn nothing_pressed_changes_nothing() {
        let mut p = Perform::new(RATE);
        let x = sine(5000, 300.0);
        assert_eq!(run(&mut p, &x), x);
        p.set(0, 1.0);
        run(&mut p, &x);
        p.off();
        // De echo sterft weg en daarna is het geluid weer onaangeraakt.
        run(&mut p, &vec![0.0; RATE as usize * 25]);
        assert!(p.idle());
        assert_eq!(run(&mut p, &x), x);
    }

    #[test]
    fn every_effect_is_heard_and_stays_clean() {
        let x = sine(RATE as usize, 220.0);
        for (i, e) in Effect::ALL.into_iter().enumerate() {
            for amount in [0.2, 0.6, 1.0] {
                let mut p = Perform::new(RATE);
                run(&mut p, &x);
                p.set(i, amount);
                let y = run(&mut p, &x);
                let diff = x.iter().zip(&y).map(|(a, b)| (a - b).abs()).fold(0.0, f32::max);
                assert!(diff > 0.01, "{e:?} {amount} doet niets");
                assert!(y.iter().all(|v| v.is_finite() && v.abs() < 1.6), "{e:?} {amount} loopt uit de hand");
                p.set(i, 0.0);
                let z = run(&mut p, &x);
                // Geen tik bij het loslaten: nergens een grotere sprong dan het geluid zelf maakt.
                let step = z.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0, f32::max);
                assert!(step < 0.14, "{e:?} {amount} tikt bij het loslaten: {step}");
            }
        }
    }

    #[test]
    fn filters_take_the_right_side_away() {
        let (low, high) = (sine(RATE as usize, 80.0), sine(RATE as usize, 6000.0));
        let after = |e: Effect, x: &[f32]| {
            let mut p = Perform::new(RATE);
            p.set(e as usize, 1.0);
            let y = run(&mut p, x);
            loud(&y[y.len() / 2..]) / loud(x)
        };
        assert!(after(Effect::Rise, &low) < 0.1 && after(Effect::Rise, &high) > 0.7);
        assert!(after(Effect::Muffle, &low) > 0.7 && after(Effect::Muffle, &high) < 0.1);
    }

    #[test]
    fn stutter_repeats_and_stop_ends_in_silence() {
        let mut p = Perform::new(RATE);
        p.set_beat(0.5);
        let x: Vec<f32> = (0..RATE as usize).map(|i| ((i as f32) * 0.003).sin() * 0.4).collect();
        run(&mut p, &x);
        p.set(Effect::Stutter as usize, 0.6);
        let y = run(&mut p, &vec![0.0; RATE as usize / 2]);
        let len = (0.5 * 0.25 * RATE as f32) as usize;
        // Na de eerste keer klinkt steeds hetzelfde stukje, ook al komt er niets nieuws binnen.
        for i in 600..len - 1 {
            assert!((y[i] - y[i + len]).abs() < 0.02, "{i}: {} {}", y[i], y[i + len]);
        }
        p.off();
        run(&mut p, &x);
        p.set(Effect::Stop as usize, 1.0);
        let y = run(&mut p, &x);
        assert!(loud(&y[y.len() / 2 + 2000..]) < 0.005);
    }

    #[test]
    fn reverse_plays_what_just_happened_backwards() {
        let mut p = Perform::new(RATE);
        let x: Vec<f32> = (0..RATE as usize).map(|i| i as f32 / RATE as f32 * 0.5).collect();
        run(&mut p, &x);
        p.set(Effect::Reverse as usize, 1.0);
        let y = run(&mut p, &vec![0.0; 5000]);
        assert!((y[3000] - x[x.len() - 1 - 3000]).abs() < 0.01);
    }
}
