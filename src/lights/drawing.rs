//! Zelf getekende lichten: een reeks beeldjes (frames) van 8×8 pads met elk een eigen duur.
//!
//! Een `LightFx` blijft `Copy`: die bewaart alleen het nummer van de tekening (`LightFx::drawing`).
//! De tekeningen zelf staan in een gedeeld register dat de app vult vanuit de eigen bibliotheek
//! (instellingen) en vanuit het geladen liedje, zodat een opgeslagen cover zijn tekeningen meeneemt.

use crate::device::Rgb;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::{Arc, OnceLock, RwLock};

/// Kortste en langste duur van één beeldje (ms).
pub const MIN_FRAME_MS: u32 = 20;
pub const MAX_FRAME_MS: u32 = 10_000;
/// Hoeveel beeldjes een tekening mag hebben.
pub const MAX_FRAMES: usize = 256;

/// Eén beeldje: 64 pads (rij voor rij van boven, zwart = uit) en hoe lang het blijft staan.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DrawFrame {
    pub cells: Vec<Rgb>,
    pub ms: u32,
}

impl Default for DrawFrame {
    fn default() -> Self {
        Self { cells: vec![Rgb::BLACK; 64], ms: 150 }
    }
}

impl DrawFrame {
    pub fn get(&self, col: i32, row: i32) -> Rgb {
        if !(0..8).contains(&col) || !(0..8).contains(&row) {
            return Rgb::BLACK;
        }
        self.cells.get((row * 8 + col) as usize).copied().unwrap_or(Rgb::BLACK)
    }

    pub fn set(&mut self, col: i32, row: i32, c: Rgb) {
        if (0..8).contains(&col) && (0..8).contains(&row) {
            self.cells.resize(64, Rgb::BLACK);
            self.cells[(row * 8 + col) as usize] = c;
        }
    }

    pub fn is_empty(&self) -> bool {
        self.cells.iter().all(|c| c.is_off())
    }

    pub fn duration(&self) -> f64 {
        self.ms.clamp(MIN_FRAME_MS, MAX_FRAME_MS) as f64 / 1000.0
    }

    /// Het hele beeldje een stap opschuiven (wat eraf valt verdwijnt).
    pub fn shift(&mut self, dx: i32, dy: i32) {
        let old = self.clone();
        for r in 0..8 {
            for c in 0..8 {
                self.set(c, r, old.get(c - dx, r - dy));
            }
        }
    }

    /// Spiegelen: links ↔ rechts (`horizontal`) of boven ↔ onder.
    pub fn mirror(&mut self, horizontal: bool) {
        let old = self.clone();
        for r in 0..8 {
            for c in 0..8 {
                let v = if horizontal { old.get(7 - c, r) } else { old.get(c, 7 - r) };
                self.set(c, r, v);
            }
        }
    }

    /// Een kwartslag met de klok mee draaien.
    pub fn rotate(&mut self) {
        let old = self.clone();
        for r in 0..8 {
            for c in 0..8 {
                self.set(c, r, old.get(r, 7 - c));
            }
        }
    }

    /// Alle aaneengesloten pads met dezelfde kleur als (col, row) een nieuwe kleur geven.
    pub fn flood(&mut self, col: i32, row: i32, c: Rgb) {
        let from = self.get(col, row);
        if from == c || !(0..8).contains(&col) || !(0..8).contains(&row) {
            return;
        }
        let mut stack = vec![(col, row)];
        while let Some((x, y)) = stack.pop() {
            if !(0..8).contains(&x) || !(0..8).contains(&y) || self.get(x, y) != from {
                continue;
            }
            self.set(x, y, c);
            stack.extend([(x + 1, y), (x - 1, y), (x, y + 1), (x, y - 1)]);
        }
    }
}

/// Een getekend licht.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Drawing {
    /// Vast nummer (nooit 0).
    pub id: u32,
    pub name: String,
    pub frames: Vec<DrawFrame>,
    /// Zacht overlopen van het ene beeldje naar het volgende.
    pub smooth: bool,
    /// Vanaf de pad: de tekening schuift mee, zodat het ankerpunt op de ingedrukte pad komt.
    pub follow_pad: bool,
    /// Ankerpunt (kolom, rij van boven) voor `follow_pad`.
    pub anchor: (u8, u8),
    /// Met `follow_pad`: spiegel de tekening naar de kant waar ruimte is als er anders een deel
    /// (zoals de staart) buiten de Launchpad valt. Links getekend, rechts gedrukt: het effect loopt
    /// dan naar links in plaats van over de rand te verdwijnen.
    pub fit_space: bool,
}

impl Default for Drawing {
    fn default() -> Self {
        Self { id: 0, name: String::new(), frames: vec![DrawFrame::default()], smooth: false, follow_pad: false, anchor: (3, 3), fit_space: true }
    }
}

impl Drawing {
    /// Een nieuwe, lege tekening met een nieuw nummer.
    pub fn new(name: impl Into<String>) -> Self {
        Self { id: new_id(), name: name.into(), ..Default::default() }
    }

    /// Hoe lang alle beeldjes samen duren (s), minstens één korte tik.
    pub fn length(&self) -> f64 {
        self.frames.iter().map(DrawFrame::duration).sum::<f64>().max(MIN_FRAME_MS as f64 / 1000.0)
    }

    /// Welk beeldje er na `secs` seconden staat, en hoe ver (0..1) het in dat beeldje is.
    pub fn frame_at(&self, secs: f64) -> Option<(usize, f32)> {
        if self.frames.is_empty() {
            return None;
        }
        let mut t = secs.max(0.0);
        for (i, f) in self.frames.iter().enumerate() {
            let d = f.duration();
            if t < d {
                return Some((i, (t / d) as f32));
            }
            t -= d;
        }
        Some((self.frames.len() - 1, 1.0))
    }

    /// Hoe ver de tekening (alle beeldjes samen) vanaf het ankerpunt reikt: (links, rechts, boven,
    /// onder) in pads. `None` als alles uit is.
    pub fn reach(&self) -> Option<(i32, i32, i32, i32)> {
        let (ac, ar) = (self.anchor.0 as i32, self.anchor.1 as i32);
        let mut out: Option<(i32, i32, i32, i32)> = None;
        for f in &self.frames {
            for (i, cell) in f.cells.iter().enumerate().take(64) {
                if cell.is_off() {
                    continue;
                }
                let (c, r) = (i as i32 % 8, i as i32 / 8);
                let o = out.get_or_insert((0, 0, 0, 0));
                o.0 = o.0.max(ac - c);
                o.1 = o.1.max(c - ac);
                o.2 = o.2.max(ar - r);
                o.3 = o.3.max(r - ar);
            }
        }
        out
    }

    /// Spiegelen (horizontaal, verticaal) voor een druk op `origin`, zodat zo min mogelijk van de
    /// tekening buiten de Launchpad valt. Alleen met `follow_pad` en `fit_space`; bij gelijkspel
    /// blijft de tekening zoals getekend.
    pub fn flip_for(&self, origin: (f32, f32)) -> (bool, bool) {
        if !self.follow_pad || !self.fit_space {
            return (false, false);
        }
        let Some((l, r, u, d)) = self.reach() else { return (false, false) };
        let lost = |near: i32, far: i32, before: i32, after: i32| (near - before).max(0) + (far - after).max(0);
        let (oc, or) = (origin.0.round().clamp(0.0, 7.0) as i32, origin.1.round().clamp(0.0, 7.0) as i32);
        // Zoals getekend moet `l` links van de pad passen (oc pads) en `r` rechts (7 - oc); gespiegeld
        // wisselen ze van kant.
        let flip_h = lost(r, l, oc, 7 - oc) < lost(l, r, oc, 7 - oc);
        let flip_v = lost(d, u, or, 7 - or) < lost(u, d, or, 7 - or);
        (flip_h, flip_v)
    }

    /// Kleur van pad (col, row) na `secs` seconden, voor een druk op `origin`.
    pub fn color(&self, col: f32, row: f32, secs: f64, origin: (f32, f32)) -> Rgb {
        self.color_flipped(col, row, secs, origin, (false, false))
    }

    /// Als `color`, met de spiegeling uit `flip_for` (eenmaal per druk berekend).
    pub fn color_flipped(&self, col: f32, row: f32, secs: f64, origin: (f32, f32), flip: (bool, bool)) -> Rgb {
        let Some((i, k)) = self.frame_at(secs) else { return Rgb::BLACK };
        let (mut c, mut r) = (col.round() as i32, row.round() as i32);
        if self.follow_pad {
            // Afstand tot de ingedrukte pad, eventueel gespiegeld, vanaf het ankerpunt.
            let (mut dc, mut dr) = (c - origin.0.round() as i32, r - origin.1.round() as i32);
            if flip.0 {
                dc = -dc;
            }
            if flip.1 {
                dr = -dr;
            }
            c = self.anchor.0 as i32 + dc;
            r = self.anchor.1 as i32 + dr;
        }
        let now = self.frames[i].get(c, r);
        if !self.smooth || i + 1 >= self.frames.len() {
            return now;
        }
        now.lerp(self.frames[i + 1].get(c, r), k)
    }
}

fn new_id() -> u32 {
    let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
    let mut id = crate::util::Rng::new(t as u64 ^ 0xD3A7).next_u64() as u32;
    while id == 0 || get(id).is_some() {
        id = id.wrapping_add(0x9E37_79B9);
    }
    id
}

fn registry() -> &'static RwLock<HashMap<u32, Arc<Drawing>>> {
    static R: OnceLock<RwLock<HashMap<u32, Arc<Drawing>>>> = OnceLock::new();
    R.get_or_init(Default::default)
}

/// Een tekening (opnieuw) bekend maken bij de lichtengine.
pub fn register(d: &Drawing) {
    if d.id == 0 {
        return;
    }
    if let Ok(mut r) = registry().write() {
        r.insert(d.id, Arc::new(d.clone()));
    }
}

pub fn register_all(list: &[Drawing]) {
    for d in list {
        register(d);
    }
}

pub fn get(id: u32) -> Option<Arc<Drawing>> {
    if id == 0 {
        return None;
    }
    registry().read().ok()?.get(&id).cloned()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn two_frames() -> Drawing {
        let mut d = Drawing::new("test");
        d.frames[0].set(0, 0, Rgb::RED);
        d.frames[0].ms = 100;
        let mut f = DrawFrame { ms: 300, ..Default::default() };
        f.set(7, 7, Rgb::BLUE);
        d.frames.push(f);
        d
    }

    #[test]
    fn frames_play_in_order_with_their_own_duration() {
        let d = two_frames();
        assert!((d.length() - 0.4).abs() < 1e-9);
        assert_eq!(d.color(0.0, 0.0, 0.05, (0.0, 0.0)), Rgb::RED);
        assert!(d.color(7.0, 7.0, 0.05, (0.0, 0.0)).is_off());
        assert_eq!(d.color(7.0, 7.0, 0.2, (0.0, 0.0)), Rgb::BLUE);
        assert!(d.color(0.0, 0.0, 0.2, (0.0, 0.0)).is_off());
    }

    #[test]
    fn smooth_blends_and_follow_pad_moves_the_anchor() {
        let mut d = two_frames();
        d.frames[1].set(0, 0, Rgb::BLUE);
        d.smooth = true;
        let mid = d.color(0.0, 0.0, 0.05, (0.0, 0.0));
        assert!(mid.r > 0 && mid.b > 0, "half rood, half blauw: {mid:?}");
        let mut d = two_frames();
        d.follow_pad = true;
        d.anchor = (0, 0);
        assert_eq!(d.color(5.0, 2.0, 0.05, (5.0, 2.0)), Rgb::RED, "anker op de ingedrukte pad");
        assert!(d.color(0.0, 0.0, 0.05, (5.0, 2.0)).is_off());
    }

    #[test]
    fn a_trail_drawn_on_the_left_turns_toward_the_free_side() {
        // Ankerpunt links, een staart van vier pads naar rechts.
        let mut d = Drawing::new("staart");
        d.follow_pad = true;
        d.anchor = (0, 3);
        for c in 0..4 {
            d.frames[0].set(c, 3, Rgb::CYAN);
        }
        assert_eq!(d.reach(), Some((0, 3, 0, 0)));
        // Links gedrukt: zoals getekend.
        assert_eq!(d.flip_for((1.0, 3.0)), (false, false));
        // Helemaal rechts gedrukt: gespiegeld, de hele staart blijft zichtbaar.
        let flip = d.flip_for((7.0, 3.0));
        assert_eq!(flip, (true, false));
        let lit = (0..8).filter(|&c| !d.color_flipped(c as f32, 3.0, 0.0, (7.0, 3.0), flip).is_off()).count();
        assert_eq!(lit, 4, "volledige staart naar links");
        assert!(!d.color_flipped(4.0, 3.0, 0.0, (7.0, 3.0), flip).is_off());
        // Zonder de optie valt hij over de rand: alleen de kop is nog zichtbaar.
        d.fit_space = false;
        let flip = d.flip_for((7.0, 3.0));
        let lit = (0..8).filter(|&c| !d.color_flipped(c as f32, 3.0, 0.0, (7.0, 3.0), flip).is_off()).count();
        assert_eq!(lit, 1);
    }

    #[test]
    fn tools_shift_mirror_rotate_and_fill() {
        let mut f = DrawFrame::default();
        f.set(0, 0, Rgb::RED);
        f.shift(1, 2);
        assert_eq!(f.get(1, 2), Rgb::RED);
        f.mirror(true);
        assert_eq!(f.get(6, 2), Rgb::RED);
        f.rotate();
        assert_eq!(f.get(5, 6), Rgb::RED, "kwartslag met de klok mee");
        let mut g = DrawFrame::default();
        g.flood(3, 3, Rgb::GREEN);
        assert!(g.cells.iter().all(|c| *c == Rgb::GREEN), "lege grid helemaal vullen");
        g.set(4, 4, Rgb::BLACK);
        assert_eq!(g.get(4, 4), Rgb::BLACK);
    }

    #[test]
    fn registry_and_old_json() {
        let d = two_frames();
        register(&d);
        assert_eq!(get(d.id).map(|x| x.name.clone()), Some("test".into()));
        assert!(get(0).is_none());
        let old: Drawing = serde_json::from_str(r#"{"id":5,"name":"x"}"#).unwrap();
        assert_eq!(old.frames.len(), 1);
        assert_eq!(old.anchor, (3, 3));
    }
}
