//! Zelf getekende lichten: een reeks beeldjes (frames) van 8×8 pads met elk een eigen duur.
//!
//! Een `LightFx` blijft `Copy`: die bewaart alleen het nummer van de tekening (`LightFx::drawing`).
//! De tekeningen zelf staan in een gedeeld register dat de app vult vanuit de eigen bibliotheek
//! (instellingen) en vanuit het geladen liedje, zodat een opgeslagen cover zijn tekeningen meeneemt.

use crate::device::Rgb;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::{Arc, OnceLock, RwLock};

/// Kortste en langste duur van één beeldje (ms) bij het omzetten van projectlichten.
pub const MIN_FRAME_MS: u32 = 20;
pub const MAX_FRAME_MS: u32 = 10_000;
/// Wat je zelf in de teken-editor mag kiezen: vanaf 1 ms tot een uur per beeldje.
pub const EDIT_MIN_FRAME_MS: u32 = 1;
pub const EDIT_MAX_FRAME_MS: u32 = 3_600_000;
/// Hoeveel beeldjes een tekening mag hebben.
pub const MAX_FRAMES: usize = 256;

/// Eén beeldje: 64 pads (rij voor rij van boven, zwart = uit) en hoe lang het blijft staan.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DrawFrame {
    pub cells: Vec<Rgb>,
    pub ms: u32,
    /// De knoppen boven en rechts en het logo (volgorde van `edge::slot`, leeg = allemaal uit).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub edge: Vec<Rgb>,
}

impl Default for DrawFrame {
    fn default() -> Self {
        Self { cells: vec![Rgb::BLACK; 64], ms: 150, edge: Vec::new() }
    }
}

/// Plek van een randknop in een beeldje, vanuit (kolom, rij van boven) net buiten de 8×8:
/// rij -1 = bovenrij, kolom 8 = rechterkolom, (8, -1) = logo.
pub fn edge_slot_at(col: i32, row: i32) -> Option<usize> {
    if !(-1..=8).contains(&col) || !(-1..=8).contains(&row) || ((0..8).contains(&col) && (0..8).contains(&row)) {
        return None;
    }
    let pad = crate::device::Pad::new((col + 1) as u8, (8 - row) as u8);
    super::edge::slot(pad)
}

impl DrawFrame {
    /// Kleur van randknop `slot`.
    pub fn edge_get(&self, slot: usize) -> Rgb {
        self.edge.get(slot).copied().unwrap_or(Rgb::BLACK)
    }

    /// Randknop `slot` een kleur geven.
    pub fn edge_set(&mut self, slot: usize, c: Rgb) {
        if slot < super::edge::EDGE_COUNT {
            self.edge.resize(super::edge::EDGE_COUNT, Rgb::BLACK);
            self.edge[slot] = c;
        }
        if self.edge.iter().all(|c| c.is_off()) {
            self.edge.clear();
        }
    }

    /// Kleur op (kolom, rij van boven), ook net buiten de 8×8 (randknoppen en logo).
    pub fn get_at(&self, col: i32, row: i32) -> Rgb {
        match edge_slot_at(col, row) {
            Some(s) => self.edge_get(s),
            None => self.get(col, row),
        }
    }

    /// Als `set`, ook voor de randknoppen en het logo.
    pub fn set_at(&mut self, col: i32, row: i32, c: Rgb) {
        match edge_slot_at(col, row) {
            Some(s) => self.edge_set(s, c),
            None => self.set(col, row, c),
        }
    }

    /// Brandt er een randknop in dit beeldje?
    pub fn has_edge(&self) -> bool {
        self.edge.iter().any(|c| !c.is_off())
    }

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
        self.cells.iter().all(|c| c.is_off()) && !self.has_edge()
    }

    pub fn duration(&self) -> f64 {
        self.ms.clamp(EDIT_MIN_FRAME_MS, EDIT_MAX_FRAME_MS) as f64 / 1000.0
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
    #[cfg(test)]
    pub fn flood(&mut self, col: i32, row: i32, c: Rgb) {
        if self.get(col, row) == c {
            return;
        }
        self.flood_with(col, row, |_, _| c);
    }

    /// Als `flood`, met een eigen kleur per pad (voor verlopen en regenboog).
    pub fn flood_with(&mut self, col: i32, row: i32, color: impl Fn(i32, i32) -> Rgb) {
        if !(0..8).contains(&col) || !(0..8).contains(&row) {
            return;
        }
        let from = self.get(col, row);
        let mut seen = [false; 64];
        let mut stack = vec![(col, row)];
        while let Some((x, y)) = stack.pop() {
            if !(0..8).contains(&x) || !(0..8).contains(&y) || seen[(y * 8 + x) as usize] || self.get(x, y) != from {
                continue;
            }
            seen[(y * 8 + x) as usize] = true;
            self.set(x, y, color(x, y));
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
    /// Vanaf de pad: de hele tekening (ook de rand) schuift mee, zodat het ankerpunt op de
    /// ingedrukte pad komt.
    pub follow_pad: bool,
    /// Ankerpunt (kolom, rij van boven) voor `follow_pad`. Mag ook een randknop zijn: rij -1 is de
    /// bovenrij, kolom 8 de rechterkolom.
    pub anchor: (i8, i8),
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
    /// De kleuren in deze tekening (niet uit), het meest gebruikt eerst, hoogstens `max`.
    pub fn colors(&self, max: usize) -> Vec<Rgb> {
        let mut count: HashMap<Rgb, usize> = HashMap::new();
        for f in &self.frames {
            for &c in f.cells.iter().chain(&f.edge) {
                if !c.is_off() {
                    *count.entry(c).or_default() += 1;
                }
            }
        }
        let mut list: Vec<(Rgb, usize)> = count.into_iter().collect();
        list.sort_by(|a, b| b.1.cmp(&a.1).then((a.0.r, a.0.g, a.0.b).cmp(&(b.0.r, b.0.g, b.0.b))));
        list.into_iter().take(max).map(|(c, _)| c).collect()
    }

    /// Een nieuwe, lege tekening met een nieuw nummer.
    pub fn new(name: impl Into<String>) -> Self {
        Self { id: new_id(), name: name.into(), ..Default::default() }
    }

    /// Een nieuwe tekening voor een pad: begint vanaf de ingedrukte pad, net als de presets.
    /// Het startpunt wordt de eerste pad die je tekent.
    pub fn new_for_pad(name: impl Into<String>) -> Self {
        Self { follow_pad: true, fit_space: false, ..Self::new(name) }
    }

    /// Brandt er ergens in de tekening iets (pads, randknoppen of logo)?
    pub fn has_light(&self) -> bool {
        self.frames.iter().any(|f| !f.is_empty())
    }

    /// Brandt het startpunt ergens in de tekening?
    pub fn anchor_lit(&self) -> bool {
        let (c, r) = (i32::from(self.anchor.0), i32::from(self.anchor.1));
        self.frames.iter().any(|f| !f.get_at(c, r).is_off())
    }

    /// Een goed startpunt voor "vanaf de pad": in het eerste beeldje waar iets brandt, de pad of
    /// randknop die het dichtst bij het midden van dat beeldje ligt (bij één: die). `None` als
    /// er nergens iets brandt.
    pub fn guess_anchor(&self) -> Option<(i8, i8)> {
        let f = self.frames.iter().find(|f| !f.is_empty())?;
        let lit: Vec<(i32, i32)> = lit_cells(f).collect();
        let n = lit.len() as f32;
        let (mx, my) = (lit.iter().map(|p| p.0 as f32).sum::<f32>() / n, lit.iter().map(|p| p.1 as f32).sum::<f32>() / n);
        let best = lit.iter().min_by(|a, b| {
            let da = (a.0 as f32 - mx).powi(2) + (a.1 as f32 - my).powi(2);
            let db = (b.0 as f32 - mx).powi(2) + (b.1 as f32 - my).powi(2);
            da.total_cmp(&db)
        })?;
        Some((best.0 as i8, best.1 as i8))
    }

    /// Zijn er randknoppen of het logo getekend?
    pub fn has_edge(&self) -> bool {
        self.frames.iter().any(DrawFrame::has_edge)
    }

    /// Hoe lang alle beeldjes samen duren (s), minstens één korte tik.
    pub fn length(&self) -> f64 {
        self.frames.iter().map(DrawFrame::duration).sum::<f64>().max(EDIT_MIN_FRAME_MS as f64 / 1000.0)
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
        let (ac, ar) = (i32::from(self.anchor.0), i32::from(self.anchor.1));
        let mut out: Option<(i32, i32, i32, i32)> = None;
        for f in &self.frames {
            for (c, r) in lit_cells(f) {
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
        // Zoals getekend moet `l` links van de pad passen (oc pads) en `r` rechts (8 - oc, met de
        // rechterkolom); gespiegeld wisselen ze van kant. Boven is ook de bovenrij er nog.
        let flip_h = lost(r, l, oc, 8 - oc) < lost(l, r, oc, 8 - oc);
        let flip_v = lost(d, u, or + 1, 7 - or) < lost(u, d, or + 1, 7 - or);
        (flip_h, flip_v)
    }

    /// Kleur van randknop `slot` na `secs` seconden (met zacht overlopen als dat aan staat).
    pub fn edge_color(&self, slot: usize, secs: f64) -> Rgb {
        let Some((i, k)) = self.frame_at(secs) else { return Rgb::BLACK };
        let now = self.frames[i].edge_get(slot);
        if !self.smooth || i + 1 >= self.frames.len() {
            return now;
        }
        now.lerp(self.frames[i + 1].edge_get(slot), k)
    }

    /// Alleen de rand van deze tekening (de 8×8 pads uit), met opeenvolgende gelijke beeldjes
    /// samengevoegd. `None` als de rand nooit brandt.
    pub fn edge_only(&self, id: u32, name: String) -> Option<Drawing> {
        if !self.frames.iter().any(DrawFrame::has_edge) {
            return None;
        }
        let mut frames: Vec<DrawFrame> = Vec::new();
        for f in &self.frames {
            let next = DrawFrame { cells: vec![Rgb::BLACK; 64], ms: f.ms, edge: f.edge.clone() };
            match frames.last_mut() {
                Some(last) if last.edge == next.edge && last.ms.saturating_add(next.ms) <= MAX_FRAME_MS => last.ms += next.ms,
                _ => frames.push(next),
            }
        }
        Some(Drawing { id, name, frames, smooth: self.smooth, follow_pad: false, anchor: self.anchor, fit_space: false })
    }

    /// Kleur van pad (col, row) na `secs` seconden, voor een druk op `origin`.
    pub fn color(&self, col: f32, row: f32, secs: f64, origin: (f32, f32)) -> Rgb {
        self.color_flipped(col, row, secs, origin, (false, false))
    }

    /// Wanneer (s vanaf het begin van de tekening) het lampje op (`col`, `row`) voor het laatst
    /// veranderde tot en met moment `secs`: aan, een andere kleur of uit. `None` = deze tekening
    /// heeft dat lampje nog niet aangeraakt. Zo kan, net als op een echte Launchpad, de laatste
    /// tekening die een lampje veranderde winnen (ook als ze het uitzette).
    pub fn last_change(&self, col: f32, row: f32, secs: f64, origin: (f32, f32), flip: (bool, bool)) -> Option<f64> {
        let (i, _) = self.frame_at(secs)?;
        let (c, r) = self.source(col, row, origin, flip);
        let value = |f: &DrawFrame| f.get_at(c, r);
        let mut at = 0.0;
        let mut last: Option<f64> = None;
        let mut prev: Option<Rgb> = None;
        for f in &self.frames[..=i] {
            let v = value(f);
            let changed = match prev {
                None => !v.is_off(),
                Some(p) => p != v,
            };
            if changed {
                last = Some(at);
            }
            prev = Some(v);
            at += f.duration();
        }
        last
    }

    /// Als `color`, met de spiegeling uit `flip_for` (eenmaal per druk berekend).
    pub fn color_flipped(&self, col: f32, row: f32, secs: f64, origin: (f32, f32), flip: (bool, bool)) -> Rgb {
        let Some((i, k)) = self.frame_at(secs) else { return Rgb::BLACK };
        let (c, r) = self.source(col, row, origin, flip);
        let now = self.frames[i].get_at(c, r);
        if !self.smooth || i + 1 >= self.frames.len() {
            return now;
        }
        now.lerp(self.frames[i + 1].get_at(c, r), k)
    }

    /// Welke cel van de tekening op lampje (`col`, `row`) komt: op een vaste plek dezelfde cel;
    /// vanaf de pad de cel op dezelfde afstand van het startpunt als dit lampje van de
    /// ingedrukte pad (eventueel gespiegeld). Pads, randknoppen en logo schuiven samen mee, dus
    /// een lijn die op een randknop begint blijft één lijn.
    fn source(&self, col: f32, row: f32, origin: (f32, f32), flip: (bool, bool)) -> (i32, i32) {
        let (c, r) = (col.round() as i32, row.round() as i32);
        if !self.follow_pad {
            return (c, r);
        }
        let (mut dc, mut dr) = (c - origin.0.round() as i32, r - origin.1.round() as i32);
        if flip.0 {
            dc = -dc;
        }
        if flip.1 {
            dr = -dr;
        }
        (i32::from(self.anchor.0) + dc, i32::from(self.anchor.1) + dr)
    }

    /// Kan deze tekening randknoppen of het logo laten branden? Vaste plek: als ze getekend zijn.
    /// Vanaf de pad: altijd als er iets brandt, want de tekening kan over de rand doorlopen.
    pub fn may_light_edges(&self) -> bool {
        if self.follow_pad { self.has_light() } else { self.has_edge() }
    }
}

/// Alle brandende cellen van een beeldje als (kolom, rij van boven): de 8×8 en de randknoppen
/// (rij -1 = bovenrij, kolom 8 = rechterkolom, (8, -1) = logo).
fn lit_cells(f: &DrawFrame) -> impl Iterator<Item = (i32, i32)> + '_ {
    let grid = (0..64usize).filter(|&i| f.cells.get(i).is_some_and(|c| !c.is_off())).map(|i| (i as i32 % 8, i as i32 / 8));
    let edges = f.edge.iter().enumerate().filter(|(_, c)| !c.is_off()).filter_map(|(s, _)| {
        let pad = *super::edge::all().get(s)?;
        let (c, r) = super::pos(pad);
        Some((c.round() as i32, r.round() as i32))
    });
    grid.chain(edges)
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
    if let Ok(mut c) = colors_cache().write() {
        c.remove(&d.id);
    }
}

fn colors_cache() -> &'static RwLock<HashMap<u32, Vec<Rgb>>> {
    static C: OnceLock<RwLock<HashMap<u32, Vec<Rgb>>>> = OnceLock::new();
    C.get_or_init(Default::default)
}

/// Meeste kleuren die een tekening laat zien (lampjes en rand, alle beeldjes), het meest gebruikt
/// eerst. Onthouden per tekening tot die opnieuw wordt bekendgemaakt.
pub fn colors_of(id: u32) -> Vec<Rgb> {
    if let Some(c) = colors_cache().read().ok().and_then(|c| c.get(&id).cloned()) {
        return c;
    }
    let Some(d) = get(id) else { return Vec::new() };
    let colors = d.colors(MAX_COLORS);
    if let Ok(mut c) = colors_cache().write() {
        c.insert(id, colors.clone());
    }
    colors
}

/// Hoeveel kleuren van een tekening getoond en gekopieerd worden.
pub const MAX_COLORS: usize = 8;

/// Nummers van tekeningen die uit een cover komen: die kopie gaat voor.
fn cover_ids() -> &'static RwLock<std::collections::HashSet<u32>> {
    static R: OnceLock<RwLock<std::collections::HashSet<u32>>> = OnceLock::new();
    R.get_or_init(Default::default)
}

/// De tekeningen van een cover bekend maken. Die kopieën gaan voor op lichten uit de
/// projectbibliotheek met hetzelfde nummer (zie [`register_library`]).
pub fn register_all(list: &[Drawing]) {
    if let Ok(mut ids) = cover_ids().write() {
        ids.extend(list.iter().map(|d| d.id));
    }
    for d in list {
        register(d);
    }
}

/// Een licht uit de projectbibliotheek bekend maken, behalve als een cover al een eigen kopie met
/// dit nummer heeft: na opnieuw omzetten kan hetzelfde nummer een andere clip zijn, en dan zou
/// een pad opeens een ander (of geen) licht tonen.
pub fn register_library(d: &Drawing) {
    if cover_ids().read().is_ok_and(|ids| ids.contains(&d.id)) {
        return;
    }
    register(d);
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

    #[test]
    fn a_cover_copy_wins_over_a_library_light_with_the_same_number() {
        let mut cover = two_frames();
        cover.id = 0x7123_4567;
        register_all(std::slice::from_ref(&cover));
        let mut other = Drawing::new("ander licht");
        other.id = cover.id;
        register_library(&other);
        assert_eq!(get(cover.id).unwrap().frames, cover.frames, "de kopie uit de cover blijft");
        let mut fresh = Drawing::new("nieuw");
        fresh.id = 0x7123_4568;
        register_library(&fresh);
        assert!(get(fresh.id).is_some(), "andere lichten uit de bibliotheek komen er gewoon bij");
    }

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
    fn edge_buttons_and_logo_have_their_own_cells() {
        use crate::device::Pad;
        use crate::lights::edge;
        assert_eq!(edge_slot_at(0, -1), edge::slot(Pad::top(0)));
        assert_eq!(edge_slot_at(8, 0), edge::slot(Pad::right(0)));
        assert_eq!(edge_slot_at(8, -1), edge::slot(edge::LOGO));
        assert_eq!(edge_slot_at(3, 3), None, "speelveld");
        assert_eq!(edge_slot_at(-1, 3), None, "geen linkerkolom op de Mini MK3");
        let mut d = Drawing::new("rand");
        d.frames[0].set_at(8, -1, Rgb::GREEN);
        assert!(d.has_edge());
        assert_eq!(d.color(8.0, -1.0, 0.0, (0.0, 0.0)), Rgb::GREEN, "logo brandt");
        assert!(d.color(7.0, 0.0, 0.0, (0.0, 0.0)).is_off());
        // Weer uit: geen randlicht meer, en het bewaarde beeldje heeft geen lege randlijst.
        d.frames[0].set_at(8, -1, Rgb::BLACK);
        assert!(!d.has_edge());
        assert!(!serde_json::to_string(&d.frames[0]).unwrap().contains("edge"));
    }

    #[test]
    fn a_drawing_that_starts_on_an_edge_button_moves_as_one_piece() {
        // Een lijn die op bovenknop 4 begint en naar beneden loopt.
        let mut d = Drawing::new_for_pad("van de rand");
        d.frames[0].set_at(3, -1, Rgb::RED);
        d.frames[0].set(3, 0, Rgb::RED);
        d.frames[0].set(3, 1, Rgb::RED);
        assert_eq!(d.guess_anchor(), Some((3, 0)), "het midden van de lijn");
        d.anchor = (3, -1);
        assert!(d.anchor_lit());
        assert_eq!(d.reach(), Some((0, 0, 0, 2)));
        // Gedrukt op (5, 4): de hele lijn begint op die pad, de randknop blijft niet achter.
        let lit: Vec<(i32, i32)> = (-1..8).flat_map(|r| (0..9).map(move |c| (c, r))).filter(|&(c, r)| !d.color(c as f32, r as f32, 0.0, (5.0, 4.0)).is_off()).collect();
        assert_eq!(lit, vec![(5, 4), (5, 5), (5, 6)]);
        assert!(d.may_light_edges());
        // Andersom: een pad die boven het startpunt getekend is, komt op een randknop.
        let mut up = Drawing::new_for_pad("omhoog");
        up.frames[0].set(3, 3, Rgb::BLUE);
        up.frames[0].set(3, 2, Rgb::BLUE);
        up.anchor = (3, 3);
        assert!(!up.has_edge());
        assert!(up.may_light_edges(), "kan over de rand doorlopen");
        assert_eq!(up.color(2.0, -1.0, 0.0, (2.0, 0.0)), Rgb::BLUE, "bovenknop boven de gedrukte pad");
        // Op een vaste plek blijft alles waar het getekend is.
        d.follow_pad = false;
        assert_eq!(d.color(3.0, -1.0, 0.0, (5.0, 4.0)), Rgb::RED);
        assert!(d.color(5.0, 4.0, 0.0, (5.0, 4.0)).is_off());
    }

    #[test]
    fn a_line_drawn_upward_starts_at_the_pressed_pad_and_never_shows_below_it() {
        // Een lijn die van onder naar boven groeit: beeldje 1 alleen de onderste pad.
        let mut d = Drawing::new_for_pad("lijn omhoog");
        d.frames[0].set(3, 7, Rgb::GREEN);
        for k in 1..8 {
            let mut f = d.frames[k - 1].clone();
            f.set(3, 7 - k as i32, Rgb::GREEN);
            d.frames.push(f);
        }
        assert!(d.follow_pad && !d.fit_space, "nieuw voor een pad: vanaf de pad, niet omdraaien");
        assert_eq!(d.guess_anchor(), Some((3, 7)), "het startpunt is waar de lijn begint");
        d.anchor = d.guess_anchor().unwrap();
        // Gedrukt op een pad hoog op de Launchpad (kolom 5, rij 2 van boven).
        let origin = (5.0, 2.0);
        let flip = d.flip_for(origin);
        let end = d.length() - 0.01;
        for r in 0..8 {
            for c in 0..8 {
                let lit = !d.color_flipped(c as f32, r as f32, end, origin, flip).is_off();
                assert_eq!(lit, c == 5 && r <= 2, "pad ({c},{r})");
            }
        }
        // Een kruis: het midden wordt het startpunt.
        let mut x = Drawing::new_for_pad("kruis");
        for (c, r) in [(3, 3), (2, 3), (4, 3), (3, 2), (3, 4)] {
            x.frames[0].set(c, r, Rgb::RED);
        }
        assert_eq!(x.guess_anchor(), Some((3, 3)));
        assert_eq!(Drawing::new("leeg").guess_anchor(), None);
    }

    #[test]
    fn the_edge_alone_becomes_its_own_drawing() {
        let mut d = Drawing::new("clip");
        d.frames[0].set(2, 2, Rgb::RED);
        d.frames[0].ms = 100;
        // Twee beeldjes met dezelfde rand worden één beeldje van 200 ms; het derde is anders.
        let mut f1 = DrawFrame { ms: 100, ..Default::default() };
        f1.set(3, 3, Rgb::BLUE);
        d.frames.push(f1);
        d.frames[0].edge_set(0, Rgb::GREEN);
        d.frames[1].edge_set(0, Rgb::GREEN);
        let mut f2 = DrawFrame { ms: 50, ..Default::default() };
        f2.edge_set(16, Rgb::WHITE);
        d.frames.push(f2);
        let e = d.edge_only(77, "rand".into()).unwrap();
        assert_eq!(e.frames.len(), 2);
        assert_eq!(e.frames[0].ms, 200);
        assert!(e.frames.iter().all(|f| f.cells.iter().all(|c| c.is_off())), "de 8×8 is uit");
        assert_eq!(e.edge_color(0, 0.15), Rgb::GREEN);
        assert_eq!(e.edge_color(16, 0.22), Rgb::WHITE);
        assert!(e.edge_color(0, 0.22).is_off());
        // Zonder randlicht: geen randtekening.
        let mut plain = Drawing::new("p");
        plain.frames[0].set(0, 0, Rgb::RED);
        assert!(plain.edge_only(1, "x".into()).is_none());
    }

    #[test]
    fn flood_with_gives_each_pad_its_own_color() {
        let mut f = DrawFrame::default();
        for c in 0..8 {
            f.set(c, 4, Rgb::WHITE);
        }
        f.flood_with(0, 0, |c, _| if c < 4 { Rgb::RED } else { Rgb::BLUE });
        assert_eq!(f.get(0, 0), Rgb::RED);
        assert_eq!(f.get(7, 3), Rgb::BLUE);
        assert!(f.get(7, 7).is_off(), "achter de witte lijn niet gevuld");
        assert_eq!(f.get(5, 4), Rgb::WHITE);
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
