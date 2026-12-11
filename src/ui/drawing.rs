//! Teken-editor: zelf een licht maken, beeldje voor beeldje.
//!
//! Links het grote 8×8-canvas met gereedschap (penseel, gum, vullen, kleur oppakken, ankerpunt),
//! rechts de beeldjes op een rij, de duur per beeldje, bewerkingen (schuiven, spiegelen, draaien)
//! en de opties. Je kunt ook op de echte Launchpad tekenen: elke druk op een pad tekent met het
//! gekozen gereedschap. Alles is ongedaan te maken (Ctrl+Z / Ctrl+Y).

use super::App;
use super::editor::color_row;
use super::theme::{self, icon};
use crate::device::{Frame, Pad, PadEvent, Rgb};
use crate::lights::drawing::{DrawFrame, Drawing, EDIT_MAX_FRAME_MS, EDIT_MIN_FRAME_MS, MAX_FRAMES, MIN_FRAME_MS};
use crate::lights::fx::Stops;
use crate::lights::{self, Instance, LightFx};
use eframe::egui::{self, Color32, CornerRadius, Margin, Rect, RichText, Sense, Stroke, Vec2};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tool {
    Brush,
    Eraser,
    Fill,
    Picker,
    Anchor,
}

impl Tool {
    const ALL: [Tool; 5] = [Tool::Brush, Tool::Eraser, Tool::Fill, Tool::Picker, Tool::Anchor];

    fn name(self) -> &'static str {
        match self {
            Tool::Brush => "Penseel",
            Tool::Eraser => "Gum",
            Tool::Fill => "Vullen",
            Tool::Picker => "Kleur pakken",
            Tool::Anchor => "Ankerpunt",
        }
    }

    fn tip(self) -> &'static str {
        match self {
            Tool::Brush => "Klik of sleep om te tekenen (B). Rechts klikken = gum.",
            Tool::Eraser => "Pads uitzetten (E)",
            Tool::Fill => "Alle aangesloten pads met dezelfde kleur vullen (F)",
            Tool::Picker => "Klik op een pad om zijn kleur te gebruiken (I)",
            Tool::Anchor => "Het punt dat op de ingedrukte pad komt bij 'Vanaf de pad' (A)",
        }
    }
}

/// Hoeveel stappen terug kunnen.
const UNDO_LIMIT: usize = 200;

pub struct DrawEditor {
    pub d: Drawing,
    /// Het beeldje dat je bewerkt.
    pub frame: usize,
    pub color: Rgb,
    pub tool: Tool,
    /// Afspelen: sinds wanneer (None = stil op het gekozen beeldje).
    playing: Option<f64>,
    /// Het vorige beeldje doorschijnend laten zien.
    pub onion: bool,
    /// Ook op de echte Launchpad laten zien (en daar tekenen).
    pub on_device: bool,
    undo: Vec<(Drawing, usize)>,
    redo: Vec<(Drawing, usize)>,
    /// Pads die tijdens deze sleepbeweging al getekend zijn (één stap ongedaan maken per beweging).
    stroke: bool,
    /// Laatste pad van deze sleepbeweging: bij snel slepen worden de pads ertussen ook getekend.
    last_cell: Option<(i32, i32)>,
    /// Gekopieerd beeldje.
    clip: Option<DrawFrame>,
    /// Andere gekozen beeldjes naast `frame` (Ctrl- of Shift-klik): de duur geldt voor allemaal.
    pub picked: std::collections::BTreeSet<usize>,
    /// Na een nieuw beeldje: de rij schuift ernaartoe.
    scroll_to_frame: bool,
    /// Waar "Op pads zetten" naartoe gaat (groepen in de Studio) en welke laag.
    pub targets: Vec<usize>,
    pub layer: usize,
    /// Effect van de gekozen pad, om om te zetten naar beeldjes.
    pub source: Option<(LightFx, (f32, f32))>,
    /// Is er iets veranderd sinds het bewaren?
    pub dirty: bool,
    /// Geopend vanuit het randlicht: "Op de rand zetten" in plaats van op pads.
    pub edge_target: bool,
    /// Hoe het penseel, vullen en "Alles kleur" kleuren: één kleur, een verloop of de regenboog.
    pub paint: Paint,
    /// Kleuren van het verloop.
    pub stops: Stops,
    /// Harde overgangen in het verloop.
    pub hard: bool,
    /// Richting van verloop en regenboog over de Launchpad.
    pub dir: Direction,
}

/// Hoe er gekleurd wordt.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Paint {
    Solid,
    Gradient,
    Rainbow,
}

impl Paint {
    const ALL: [Paint; 3] = [Paint::Solid, Paint::Gradient, Paint::Rainbow];

    fn name(self) -> &'static str {
        match self {
            Paint::Solid => "Eén kleur",
            Paint::Gradient => "Verloop",
            Paint::Rainbow => "Regenboog",
        }
    }
}

/// Richting van een verloop of regenboog over de hele Launchpad (met de rand).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Direction {
    LeftRight,
    TopBottom,
    Diagonal,
    AntiDiagonal,
    FromCenter,
    Around,
}

impl Direction {
    const ALL: [Direction; 6] = [Direction::LeftRight, Direction::TopBottom, Direction::Diagonal, Direction::AntiDiagonal, Direction::FromCenter, Direction::Around];

    fn name(self) -> &'static str {
        match self {
            Direction::LeftRight => "→",
            Direction::TopBottom => "↓",
            Direction::Diagonal => "↘",
            Direction::AntiDiagonal => "↙",
            Direction::FromCenter => "Vanuit het midden",
            Direction::Around => "Rondom",
        }
    }

    fn tip(self) -> &'static str {
        match self {
            Direction::LeftRight => "Van links naar rechts",
            Direction::TopBottom => "Van boven naar onder",
            Direction::Diagonal => "Schuin van linksboven naar rechtsonder",
            Direction::AntiDiagonal => "Schuin van rechtsboven naar linksonder",
            Direction::FromCenter => "Van het midden naar buiten",
            Direction::Around => "Rond het midden, zoals een kleurenwiel",
        }
    }

    /// Plek 0..1 van cel (kolom, rij) in deze richting; kolom 0..8 en rij -1..7 (met de rand).
    pub fn at(self, col: i32, row: i32) -> f32 {
        let (x, y) = (col as f32 / 8.0, (row + 1) as f32 / 8.0);
        match self {
            Direction::LeftRight => x,
            Direction::TopBottom => y,
            Direction::Diagonal => (x + y) / 2.0,
            Direction::AntiDiagonal => (1.0 - x + y) / 2.0,
            Direction::FromCenter => {
                let (dx, dy) = (col as f32 - 3.5, row as f32 - 3.5);
                ((dx * dx + dy * dy).sqrt() / 6.4).clamp(0.0, 1.0)
            }
            Direction::Around => {
                let (dx, dy) = (col as f32 - 3.5, row as f32 - 3.5);
                (dy.atan2(dx) / std::f32::consts::TAU).rem_euclid(1.0)
            }
        }
        .clamp(0.0, 1.0)
    }
}

impl DrawEditor {
    pub fn new(d: Drawing, targets: Vec<usize>, layer: usize, source: Option<(LightFx, (f32, f32))>) -> Self {
        Self {
            d,
            frame: 0,
            color: Rgb::new(0, 220, 255),
            tool: Tool::Brush,
            playing: None,
            onion: true,
            on_device: true,
            undo: Vec::new(),
            redo: Vec::new(),
            stroke: false,
            last_cell: None,
            clip: None,
            picked: Default::default(),
            scroll_to_frame: false,
            targets,
            layer,
            source,
            dirty: false,
            edge_target: false,
            paint: Paint::Solid,
            stops: Stops::from_slice(&[Rgb::new(0, 80, 255), Rgb::new(255, 0, 150)]),
            hard: false,
            dir: Direction::LeftRight,
        }
    }

    /// De kleur die het gereedschap op cel (kolom, rij) zet.
    pub fn color_at(&self, col: i32, row: i32) -> Rgb {
        match self.paint {
            Paint::Solid => self.color,
            Paint::Gradient => {
                let u = self.dir.at(col, row);
                if self.dir == Direction::Around { self.stops.sample_loop(u, self.hard) } else { self.stops.sample(u, self.hard) }
            }
            Paint::Rainbow => Rgb::hsv(self.dir.at(col, row) * if self.dir == Direction::Around { 1.0 } else { 0.85 }, 1.0, 1.0),
        }
    }

    /// Alle cellen van het beeldje (pads en, zonder "vanaf de pad", de rand) die `keep` houdt,
    /// opnieuw kleuren met het gereedschap.
    fn paint_cells(&mut self, keep: impl Fn(Rgb) -> bool, grid: bool, edges: bool) {
        let edges = edges && !self.d.follow_pad;
        let mut f = self.cur().clone();
        for r in -1..8 {
            for c in 0..9 {
                let on_grid = (0..8).contains(&c) && (0..8).contains(&r);
                if ((grid && on_grid) || (edges && lights::drawing::edge_slot_at(c, r).is_some())) && keep(f.get_at(c, r)) {
                    f.set_at(c, r, self.color_at(c, r));
                }
            }
        }
        *self.cur_mut() = f;
    }

    fn cur(&self) -> &DrawFrame {
        &self.d.frames[self.frame.min(self.d.frames.len() - 1)]
    }

    fn cur_mut(&mut self) -> &mut DrawFrame {
        let i = self.frame.min(self.d.frames.len() - 1);
        &mut self.d.frames[i]
    }

    /// Huidige toestand bewaren vóór een verandering.
    pub fn snapshot(&mut self) {
        self.undo.push((self.d.clone(), self.frame));
        if self.undo.len() > UNDO_LIMIT {
            self.undo.remove(0);
        }
        self.redo.clear();
        self.dirty = true;
    }

    /// Alle gekozen beeldjes (het huidige en die met Ctrl of Shift erbij), op volgorde.
    pub fn chosen(&self) -> Vec<usize> {
        let mut v: Vec<usize> = self.picked.iter().copied().filter(|&i| i < self.d.frames.len()).collect();
        if !v.contains(&self.frame) {
            v.push(self.frame);
        }
        v.sort_unstable();
        v
    }

    /// Klik op beeldje `i`: gewoon = alleen dat; Ctrl = erbij of eraf; Shift = alles ertussen erbij.
    pub fn click_frame(&mut self, i: usize, ctrl: bool, shift: bool) {
        if i >= self.d.frames.len() {
            return;
        }
        if shift {
            let (a, b) = (self.frame.min(i), self.frame.max(i));
            self.picked.extend(a..=b);
            self.frame = i;
        } else if ctrl {
            let chosen = self.chosen();
            if chosen.contains(&i) && chosen.len() > 1 {
                self.picked.remove(&i);
                if self.frame == i {
                    self.frame = chosen.into_iter().find(|&k| k != i).unwrap_or(0);
                }
            } else {
                self.picked.insert(self.frame);
                self.frame = i;
            }
        } else {
            self.picked.clear();
            self.frame = i;
        }
        self.picked.remove(&self.frame);
    }

    /// Alle beeldjes kiezen.
    pub fn choose_all(&mut self) {
        self.picked = (0..self.d.frames.len()).filter(|&i| i != self.frame).collect();
    }

    /// Alle gekozen beeldjes deze duur geven (1 ms tot een uur).
    pub fn set_chosen_ms(&mut self, ms: u32) {
        let ms = ms.clamp(EDIT_MIN_FRAME_MS, EDIT_MAX_FRAME_MS);
        let chosen = self.chosen();
        if chosen.iter().all(|&i| self.d.frames[i].ms == ms) {
            return;
        }
        self.snapshot();
        for i in chosen {
            self.d.frames[i].ms = ms;
        }
    }

    pub fn undo(&mut self) {
        self.picked.clear();
        if let Some((d, f)) = self.undo.pop() {
            self.redo.push((std::mem::replace(&mut self.d, d), self.frame));
            self.frame = f.min(self.d.frames.len() - 1);
            self.dirty = true;
        }
    }

    pub fn redo(&mut self) {
        self.picked.clear();
        if let Some((d, f)) = self.redo.pop() {
            self.undo.push((std::mem::replace(&mut self.d, d), self.frame));
            self.frame = f.min(self.d.frames.len() - 1);
            self.dirty = true;
        }
    }

    /// Eén pad bewerken met het gekozen gereedschap. `erase` = rechtermuisknop.
    pub fn apply_tool(&mut self, col: i32, row: i32, erase: bool) {
        let tool = if erase { Tool::Eraser } else { self.tool };
        let on_edge = lights::drawing::edge_slot_at(col, row).is_some();
        if on_edge && self.d.follow_pad {
            // Randknoppen hebben een vaste plek; een tekening die met de pad meeschuift kan ze niet gebruiken.
            return;
        }
        match tool {
            Tool::Brush | Tool::Eraser => {
                let c = if tool == Tool::Brush { self.color_at(col, row) } else { Rgb::BLACK };
                if self.cur().get_at(col, row) != c {
                    if !self.stroke {
                        self.snapshot();
                        self.stroke = true;
                    }
                    self.cur_mut().set_at(col, row, c);
                }
            }
            Tool::Fill => {
                if self.paint != Paint::Solid || self.cur().get_at(col, row) != self.color {
                    self.snapshot();
                    if on_edge {
                        let c = self.color_at(col, row);
                        self.cur_mut().set_at(col, row, c);
                    } else {
                        let mut f = self.cur().clone();
                        f.flood_with(col, row, |x, y| self.color_at(x, y));
                        *self.cur_mut() = f;
                    }
                }
            }
            Tool::Picker => {
                let c = self.cur().get_at(col, row);
                if !c.is_off() {
                    self.color = c;
                    self.paint = Paint::Solid;
                    self.tool = Tool::Brush;
                }
            }
            Tool::Anchor if on_edge => {}
            Tool::Anchor => {
                self.snapshot();
                self.d.anchor = (col.clamp(0, 7) as u8, row.clamp(0, 7) as u8);
                self.d.follow_pad = true;
            }
        }
    }

    pub fn end_stroke(&mut self) {
        self.stroke = false;
        self.last_cell = None;
    }

    /// Kwast of gum langs een sleepbeweging: ook de pads tussen de vorige en deze plek, zodat een
    /// snelle beweging een doorlopende lijn wordt in plaats van losse stippen.
    pub fn stroke_to(&mut self, col: i32, row: i32, erase: bool) {
        let from = self.last_cell.unwrap_or((col, row));
        let (dx, dy) = (col - from.0, row - from.1);
        let steps = dx.abs().max(dy.abs()).max(1);
        for k in 1..=steps {
            let t = k as f32 / steps as f32;
            let (c, r) = ((from.0 as f32 + dx as f32 * t).round() as i32, (from.1 as f32 + dy as f32 * t).round() as i32);
            let ok = ((0..8).contains(&c) && (0..8).contains(&r)) || lights::drawing::edge_slot_at(c, r).is_some();
            if ok {
                self.apply_tool(c, r, erase);
            }
        }
        self.last_cell = Some((col, row));
    }

    pub fn add_frame(&mut self, copy: bool) {
        if self.d.frames.len() >= MAX_FRAMES {
            return;
        }
        self.snapshot();
        let f = if copy { self.cur().clone() } else { DrawFrame { ms: self.cur().ms, ..Default::default() } };
        self.picked.clear();
        self.frame = (self.frame + 1).min(self.d.frames.len());
        self.d.frames.insert(self.frame, f);
        self.scroll_to_frame = true;
    }

    /// Het gekozen beeldje weghalen (of alle gekozen beeldjes).
    pub fn delete_frame(&mut self) {
        self.snapshot();
        let chosen = self.chosen();
        self.picked.clear();
        if chosen.len() >= self.d.frames.len() {
            let ms = self.d.frames[0].ms;
            self.d.frames = vec![DrawFrame { ms, ..Default::default() }];
            self.frame = 0;
            return;
        }
        for &i in chosen.iter().rev() {
            self.d.frames.remove(i);
        }
        self.frame = chosen[0].min(self.d.frames.len() - 1);
    }

    pub fn move_frame(&mut self, right: bool) {
        let j = if right { self.frame + 1 } else { self.frame.wrapping_sub(1) };
        if j < self.d.frames.len() {
            self.snapshot();
            self.picked.clear();
            self.d.frames.swap(self.frame, j);
            self.frame = j;
        }
    }

    /// Wat er nu te zien is: tijdens afspelen het lopende beeldje, anders het gekozen beeldje.
    fn shown(&self, now: f64) -> (usize, DrawFrame) {
        let Some(t0) = self.playing else { return (self.frame, self.cur().clone()) };
        let len = self.d.length();
        let t = (now - t0).rem_euclid(len);
        let (i, _) = self.d.frame_at(t).unwrap_or((0, 0.0));
        let mut f = DrawFrame { ms: 0, ..Default::default() };
        // Ook tijdens afspelen het zacht overlopen laten zien (ankerpunt hier niet: geen druk).
        let mut still = self.d.clone();
        still.follow_pad = false;
        for r in -1..8 {
            for c in 0..9 {
                f.set_at(c, r, still.color(c as f32, r as f32, t, (0.0, 0.0)));
            }
        }
        (i, f)
    }

    /// Beeld voor de echte Launchpad (met randknoppen en logo).
    fn device_frame(&self, now: f64) -> Frame {
        let (_, f) = self.shown(now);
        let mut out = Frame::default();
        for r in 0..8u8 {
            for c in 0..8u8 {
                out.set(Pad::grid(c, r), f.get(c as i32, r as i32));
            }
        }
        if !self.d.follow_pad {
            for (s, p) in lights::edge::all().iter().enumerate() {
                out.set(*p, f.edge_get(s));
            }
        }
        out
    }
}

/// Een lichteffect omzetten naar beeldjes (zodat je het daarna zelf kunt aanpassen).
/// Maximaal 10 seconden, in stappen van `step_ms`.
pub fn bake(fx: &LightFx, origin: (f32, f32), step_ms: u32) -> Vec<DrawFrame> {
    let fx = LightFx { latch: 0, ..*fx };
    let inst = Instance::new(fx, origin, 0.0, 1.0, 7, 0);
    let total = (fx.wait() + fx.duration()).min(10.0);
    let step = step_ms.clamp(MIN_FRAME_MS, 1000) as f64 / 1000.0;
    let n = ((total / step).ceil() as usize).clamp(1, MAX_FRAMES);
    (0..n)
        .map(|k| {
            let t = k as f64 * step;
            let mut f = DrawFrame { ms: step_ms, ..Default::default() };
            for r in 0..8 {
                for c in 0..8 {
                    f.set(c, r, inst.sample(c as f32, r as f32, t));
                }
            }
            f
        })
        .collect()
}

/// Meerdere lagen samen omzetten naar beeldjes, zoals de lichtengine ze optelt (zonder
/// tekeningen: die hebben al beeldjes). Maximaal 10 seconden.
pub fn bake_layers(layers: &[LightFx], origin: (f32, f32), step_ms: u32) -> Vec<DrawFrame> {
    let layers: Vec<LightFx> = layers.iter().filter(|f| f.shape != lights::Shape::Drawing).map(|f| LightFx { latch: 0, ..*f }).collect();
    let Some(first) = layers.first() else { return vec![DrawFrame { ms: step_ms, ..Default::default() }] };
    if layers.len() == 1 {
        return bake(first, origin, step_ms);
    }
    let insts: Vec<Instance> = layers.iter().map(|fx| Instance::new(*fx, origin, 0.0, 1.0, 7, 0)).collect();
    let total = layers.iter().map(|fx| fx.wait() + fx.duration()).fold(0.0f64, f64::max).min(10.0);
    let step = step_ms.clamp(MIN_FRAME_MS, 1000) as f64 / 1000.0;
    let n = ((total / step).ceil() as usize).clamp(1, MAX_FRAMES);
    (0..n)
        .map(|k| {
            let t = k as f64 * step;
            let mut f = DrawFrame { ms: step_ms, ..Default::default() };
            for r in 0..8 {
                for c in 0..8 {
                    let (mut rr, mut gg, mut bb) = (0u16, 0u16, 0u16);
                    for i in &insts {
                        let s = i.sample(c as f32, r as f32, t);
                        rr += s.r as u16;
                        gg += s.g as u16;
                        bb += s.b as u16;
                    }
                    f.set(c, r, Rgb::new(rr.min(255) as u8, gg.min(255) as u8, bb.min(255) as u8));
                }
            }
            f
        })
        .collect()
}

/// Elke aan-pad en aan-randknop van een beeldje dezelfde kleur geven, met de getekende helderheid.
fn recolor_frame(f: &mut DrawFrame, color: Rgb) {
    for x in f.cells.iter_mut().chain(f.edge.iter_mut()) {
        if !x.is_off() {
            *x = color.scale(f32::from(x.max_channel()) / 255.0);
        }
    }
}

/// Klein voorbeeld van één beeldje.
fn paint_frame(p: &egui::Painter, rect: Rect, f: &DrawFrame, gap: f32) {
    let cell = rect.width() / 8.0;
    p.rect_filled(rect.expand(gap), CornerRadius::same((cell * 0.4) as u8), theme::DEVICE());
    for r in 0..8 {
        for c in 0..8 {
            let col = f.get(c, r);
            let fill = if col.is_off() { theme::DEVICE_PAD } else { theme::led(col) };
            let rr = Rect::from_min_size(rect.min + Vec2::new(c as f32 * cell + gap / 2.0, r as f32 * cell + gap / 2.0), Vec2::splat(cell - gap));
            p.rect_filled(rr, CornerRadius::same((cell * 0.18) as u8), fill);
        }
    }
}

impl App {
    /// De teken-editor openen voor deze pads: met de tekening van de gekozen laag, of een nieuwe.
    pub(super) fn open_drawer(&mut self, groups: Vec<usize>, layer: usize) {
        let mut drawing = None;
        let mut source = None;
        if let (Some(&g), Some(s)) = (groups.first(), &self.game.song) {
            let grp = &s.map.groups[g];
            if let Some(fx) = grp.lights.get(layer.min(grp.lights.len().saturating_sub(1))) {
                if fx.shape == lights::Shape::Drawing {
                    drawing = lights::drawing::get(fx.drawing).map(|d| (*d).clone());
                } else {
                    source = Some((*fx, lights::pos(grp.pad)));
                }
            }
        }
        let d = drawing.unwrap_or_else(|| Drawing::new(format!("Tekening {}", self.cfg.drawings.len() + 1)));
        let layer = groups.first().and_then(|&g| self.game.song.as_ref().map(|s| layer.min(s.map.groups[g].lights.len()))).unwrap_or(0);
        self.drawer = Some(DrawEditor::new(d, groups, layer, source));
        egui::Popup::close_all(&self.ctx);
    }

    /// De teken-editor openen voor een randanimatie: nieuw, of een bestaande tekening (`id`).
    /// Een eigen tekening wordt zelf bewerkt; een andere (uit een project) als kopie.
    pub(super) fn open_drawer_edges(&mut self, existing: Option<(String, u32)>) {
        let d = match existing {
            Some((_, id)) if self.cfg.drawings.iter().any(|x| x.id == id) => self.cfg.drawings.iter().find(|x| x.id == id).cloned().unwrap_or_default(),
            Some((name, id)) => {
                let mut copy = Drawing::new(format!("{name} (bewerkt)"));
                if let Some(src) = lights::drawing::get(id) {
                    copy.frames = src.frames.clone();
                    copy.smooth = src.smooth;
                }
                copy.follow_pad = false;
                copy.fit_space = false;
                copy
            }
            None => {
                let n = self.cfg.drawings.iter().filter(|x| x.has_edge()).count() + 1;
                Drawing { follow_pad: false, fit_space: false, ..Drawing::new(format!("Randanimatie {n}")) }
            }
        };
        let mut e = DrawEditor::new(d, Vec::new(), 0, None);
        e.edge_target = true;
        e.color = Rgb::new(0, 160, 255);
        self.drawer = Some(e);
        egui::Popup::close_all(&self.ctx);
    }

    /// Elk beeldje: wat de teken-editor op de Launchpad laat zien.
    pub(super) fn drawer_frame(&mut self, now: f64) -> Option<Frame> {
        let d = self.drawer.as_ref()?;
        d.on_device.then(|| d.device_frame(now))
    }

    /// Een druk op de echte Launchpad tekent mee. Geeft true als de druk gebruikt is.
    pub(super) fn drawer_event(&mut self, ev: PadEvent) -> bool {
        let Some(d) = self.drawer.as_mut() else { return false };
        if !d.on_device || !ev.pad.is_grid() {
            return false;
        }
        if ev.pressed
            && let Some((c, r)) = ev.pad.grid_pos()
        {
            d.playing = None;
            d.end_stroke();
            d.apply_tool(c as i32, r as i32, false);
            d.end_stroke();
        }
        true
    }

    /// Een tekening bewaren in je eigen bibliotheek (en bij de lichtengine bekend maken).
    fn store_drawing(&mut self, d: &Drawing) {
        lights::drawing::register(d);
        match self.cfg.drawings.iter_mut().find(|x| x.id == d.id) {
            Some(x) => *x = d.clone(),
            None => self.cfg.drawings.push(d.clone()),
        }
    }

    pub(super) fn drawer_window(&mut self, ctx: &egui::Context) {
        if self.drawer.is_none() {
            return;
        }
        let now = self.now();
        let screen = ctx.content_rect();
        let size = Vec2::new((screen.width() - 80.0).min(1160.0), (screen.height() - 70.0).min(800.0));
        let recent = self.cfg.recent_colors.clone();
        let library = self.cfg.drawings.clone();
        let mut close = false;
        let mut save = false;
        let mut apply = false;
        let mut load: Option<Drawing> = None;
        let mut delete: Option<u32> = None;
        let mut new = false;
        let has_targets = self.drawer.as_ref().is_some_and(|d| !d.targets.is_empty() || d.edge_target);
        let edge_target = self.drawer.as_ref().is_some_and(|d| d.edge_target);
        let frame = egui::Frame::new().fill(theme::PANEL()).corner_radius(CornerRadius::same(theme::PANEL_RADIUS)).inner_margin(Margin::same(24)).shadow(egui::epaint::Shadow {
            offset: [0, 16],
            blur: 48,
            spread: 0,
            color: Color32::from_black_alpha(140),
        });
        ctx.layer_painter(egui::LayerId::new(egui::Order::Middle, egui::Id::unique("drawer_dim"))).rect_filled(screen, 0.0, Color32::from_black_alpha(150));
        egui::Window::new("Licht tekenen")
            .id(egui::Id::unique("drawer_window"))
            .order(egui::Order::Foreground)
            .title_bar(false)
            .collapsible(false)
            .resizable(false)
            .fixed_size(size)
            .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
            .frame(frame)
            .show(ctx, |ui| {
                let Some(d) = self.drawer.as_mut() else { return };
                ui.spacing_mut().item_spacing = Vec2::new(10.0, 8.0);
                // ---- Kop ----
                ui.horizontal(|ui| {
                    ui.label(RichText::new(icon::EDIT).size(20.0).color(theme::ACCENT()));
                    ui.vertical(|ui| {
                        ui.label(theme::title(if edge_target { "Randanimatie tekenen" } else { "Licht tekenen" }));
                        let secs = d.d.length();
                        ui.label(theme::dim(format!("{} beeldje{} · {}", d.d.frames.len(), if d.d.frames.len() == 1 { "" } else { "s" }, format!("{secs:.2} s").replace('.', ","))));
                    });
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if theme::icon_button(ui, icon::CLOSE, "Sluiten (Esc)").clicked() {
                            close = true;
                        }
                        ui.add_enabled_ui(!d.redo.is_empty(), |ui| {
                            if theme::icon_button(ui, icon::REDO, "Opnieuw (Ctrl+Y)").clicked() {
                                d.redo();
                            }
                        });
                        ui.add_enabled_ui(!d.undo.is_empty(), |ui| {
                            if theme::icon_button(ui, icon::UNDO, "Ongedaan maken (Ctrl+Z)").clicked() {
                                d.undo();
                            }
                        });
                    });
                });
                ui.add_space(10.0);
                let body_h = ui.available_height();
                ui.horizontal_top(|ui| {
                    // ---- Links: canvas, gereedschap, kleur ----
                    let left_w = (size.x * 0.44).clamp(340.0, 480.0);
                    ui.vertical(|ui| {
                        ui.set_width(left_w);
                        ui.set_max_height(body_h);
                        canvas(ui, d, left_w, now);
                        ui.add_space(6.0);
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing = Vec2::new(4.0, 4.0);
                            for t in Tool::ALL {
                                if theme::pill(ui, t.name(), d.tool == t).on_hover_text(t.tip()).clicked() {
                                    d.tool = t;
                                }
                            }
                        });
                        ui.add_space(4.0);
                        egui::ScrollArea::vertical().id_salt("drawer_left").auto_shrink([false, true]).max_height(ui.available_height() - 44.0).show(ui, |ui| {
                            ui.set_width(left_w - 8.0);
                            color_panel(ui, d, &recent);
                        });
                        ui.add_space(6.0);
                        ui.horizontal(|ui| {
                            let playing = d.playing.is_some();
                            if theme::primary_button(ui, if playing { icon::PAUSE } else { icon::PLAY }, if playing { "Stoppen" } else { "Afspelen" }).on_hover_text("Spatie").clicked() {
                                d.playing = if playing { None } else { Some(now) };
                            }
                            ui.add_space(6.0);
                            ui.label(theme::small_label("Vorige doorschijnend"));
                            theme::toggle(ui, &mut d.onion);
                            ui.add_space(6.0);
                            ui.label(theme::small_label("Op Launchpad"));
                            theme::toggle(ui, &mut d.on_device).on_hover_text("Laat de tekening op je Launchpad zien; een druk op een pad tekent mee");
                        });
                    });
                    ui.add_space(24.0);
                    // ---- Rechts: beeldjes, bewerken, opties, bewaren ----
                    ui.vertical(|ui| {
                        ui.set_width(ui.available_width());
                        egui::ScrollArea::vertical().id_salt("drawer_right").max_height(body_h).auto_shrink([false, false]).show(ui, |ui| {
                            ui.set_width(ui.available_width() - 8.0);
                            frames_strip(ui, d, now);
                            ui.add_space(6.0);
                            frame_tools(ui, d);
                            ui.add_space(10.0);
                            options(ui, d);
                            ui.add_space(10.0);
                            theme::card(ui, |ui| {
                                ui.set_width(ui.available_width());
                                ui.label(theme::overline("Bewaren"));
                                ui.add_space(4.0);
                                let before = d.d.name.clone();
                                ui.add(egui::TextEdit::singleline(&mut d.d.name).hint_text("Naam van je tekening").desired_width(ui.available_width()));
                                if d.d.name != before {
                                    d.dirty = true;
                                }
                                ui.add_space(6.0);
                                ui.horizontal_wrapped(|ui| {
                                    let ok = !d.d.name.trim().is_empty();
                                    ui.add_enabled_ui(ok, |ui| {
                                        if theme::primary_button(ui, icon::SAVE, "Bewaren").on_hover_text("In 'Mijn tekeningen' (Ctrl+S)").clicked() {
                                            save = true;
                                        }
                                    });
                                    ui.add_enabled_ui(ok && has_targets, |ui| {
                                        let (label, tip) = if edge_target {
                                            ("Op de rand zetten", "Bewaren en als randlicht op alle randknoppen die de tekening gebruikt (bovenrij, rechterkolom, logo)")
                                        } else {
                                            ("Op gekozen pads zetten", "Bewaren en als lichteffect op de pads die je in de Studio gekozen had")
                                        };
                                        if theme::button(ui, icon::CHECK, label).on_hover_text(tip).clicked() {
                                            apply = true;
                                        }
                                    });
                                    if theme::button(ui, icon::ADD, "Nieuwe tekening").clicked() {
                                        new = true;
                                    }
                                });
                                if d.dirty {
                                    ui.label(theme::small_label("Niet bewaarde veranderingen"));
                                }
                            });
                            ui.add_space(10.0);
                            ui.label(theme::overline("Mijn tekeningen"));
                            ui.add_space(4.0);
                            if library.is_empty() {
                                ui.label(theme::small_label("Nog geen tekeningen bewaard."));
                            }
                            for x in &library {
                                let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 44.0), Sense::click());
                                let sel = x.id == d.d.id;
                                let p = ui.painter();
                                if sel || resp.hovered() {
                                    p.rect_filled(rect, CornerRadius::same(10), if sel { theme::PRESSED() } else { theme::HOVER() });
                                }
                                let pr = Rect::from_min_size(rect.min + Vec2::new(6.0, 6.0), Vec2::splat(32.0));
                                let first = x.frames.iter().find(|f| !f.is_empty()).or(x.frames.first());
                                if let Some(f) = first {
                                    paint_frame(p, pr, f, 1.0);
                                }
                                p.text(rect.left_center() + Vec2::new(50.0, 0.0), egui::Align2::LEFT_CENTER, &x.name, egui::FontId::new(13.5, theme::semibold()), theme::TEXT());
                                let del = Rect::from_center_size(rect.right_center() - Vec2::new(18.0, 0.0), Vec2::splat(26.0));
                                let over_del = resp.hover_pos().is_some_and(|q| del.contains(q));
                                if resp.hovered() {
                                    p.text(del.center(), egui::Align2::CENTER_CENTER, icon::DELETE, egui::FontId::proportional(13.0), if over_del { theme::BAD } else { theme::MUTED() });
                                }
                                if resp.clicked() {
                                    if over_del {
                                        delete = Some(x.id);
                                    } else {
                                        load = Some(x.clone());
                                    }
                                }
                            }
                        });
                    });
                });
            });
        // ---- Sneltoetsen (niet tijdens typen) ----
        let typing = ctx.memory(|m| m.focused().is_some());
        if !typing && let Some(d) = self.drawer.as_mut() {
            ctx.input_mut(|i| {
                if i.consume_key(egui::Modifiers::COMMAND, egui::Key::Z) {
                    d.undo();
                }
                if i.consume_key(egui::Modifiers::COMMAND, egui::Key::Y) || i.consume_key(egui::Modifiers::COMMAND | egui::Modifiers::SHIFT, egui::Key::Z) {
                    d.redo();
                }
                if i.consume_key(egui::Modifiers::COMMAND, egui::Key::S) {
                    save = !d.d.name.trim().is_empty();
                }
                if i.consume_key(egui::Modifiers::NONE, egui::Key::Space) {
                    d.playing = if d.playing.is_some() { None } else { Some(now) };
                }
                if i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowRight) {
                    d.frame = (d.frame + 1).min(d.d.frames.len() - 1);
                    d.playing = None;
                }
                if i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowLeft) {
                    d.frame = d.frame.saturating_sub(1);
                    d.playing = None;
                }
                for (k, t) in [(egui::Key::B, Tool::Brush), (egui::Key::E, Tool::Eraser), (egui::Key::F, Tool::Fill), (egui::Key::I, Tool::Picker), (egui::Key::A, Tool::Anchor)] {
                    if i.consume_key(egui::Modifiers::NONE, k) {
                        d.tool = t;
                    }
                }
                if i.consume_key(egui::Modifiers::NONE, egui::Key::N) {
                    d.add_frame(true);
                }
            });
        }
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            close = true;
        }
        if let Some(id) = delete {
            self.cfg.drawings.retain(|x| x.id != id);
            self.toast_info("Tekening verwijderd uit 'Mijn tekeningen' (pads die hem gebruiken houden hun kopie)");
        }
        if let Some(x) = load
            && let Some(d) = self.drawer.as_mut()
        {
            let (targets, layer, source) = (d.targets.clone(), d.layer, d.source);
            *d = DrawEditor::new(x, targets, layer, source);
        }
        if new && let Some(d) = self.drawer.as_mut() {
            let (targets, layer, source) = (d.targets.clone(), d.layer, d.source);
            *d = DrawEditor::new(Drawing::new(format!("Tekening {}", library.len() + 1)), targets, layer, source);
        }
        if (save || apply)
            && let Some(d) = self.drawer.as_mut()
        {
            d.d.name = d.d.name.trim().to_string();
            d.dirty = false;
            let drawing = d.d.clone();
            self.store_drawing(&drawing);
            if !apply {
                self.toast_good(format!("'{}' bewaard bij Mijn tekeningen", drawing.name));
            }
        }
        if apply
            && edge_target
            && let Some(d) = &self.drawer
        {
            let (id, has_edge) = (d.d.id, d.d.has_edge());
            if !has_edge {
                self.toast_info("Teken eerst iets op de bovenrij, de rechterkolom of het logo");
            } else if self.game.song.is_none() {
                self.toast_info("Bewaard. Open een liedje om de randanimatie te gebruiken");
            } else {
                let sel = self.editor.sel_edges.clone();
                let n = self.apply_edge_look(crate::lights::edge::EdgeLook::drawn(id), &sel);
                self.toast_good(format!("Randanimatie op {n} {}", if n == 1 { "knop" } else { "knoppen" }));
            }
        } else if apply && let Some(d) = &self.drawer {
            let (id, layer, targets) = (d.d.id, d.layer, d.targets.clone());
            self.studio_undoable(|a| {
                if let Some(s) = a.game.song.as_mut() {
                    for &g in &targets {
                        let Some(grp) = s.map.groups.get_mut(g) else { continue };
                        // Lengte, blijven en helderheid van een bestaande tekening-laag houden.
                        let fx = match grp.lights.get(layer) {
                            Some(old) if old.shape == lights::Shape::Drawing => LightFx { drawing: id, ..*old },
                            _ => LightFx::drawn(id),
                        };
                        if layer < grp.lights.len() {
                            grp.lights[layer] = fx;
                        } else {
                            grp.lights.push(fx);
                        }
                    }
                }
                a.save_map();
            });
            let n = targets.len();
            self.toast_good(format!("Tekening op {n} {} gezet", if n == 1 { "pad" } else { "pads" }));
        }
        if close {
            if self.drawer.as_ref().is_some_and(|d| d.dirty) {
                self.toast_info("Tekening gesloten zonder te bewaren");
            }
            self.drawer = None;
        }
    }
}

/// Kleur kiezen: één kleur, een verloop met een eigen kleurenlijst, of de regenboog, met een
/// richting over de hele Launchpad. Het voorbeeld laat zien hoe het penseel op elke plek kleurt.
fn color_panel(ui: &mut egui::Ui, d: &mut DrawEditor, recent: &[Rgb]) {
    ui.horizontal(|ui| {
        ui.label(theme::overline("Kleur"));
        ui.spacing_mut().item_spacing = Vec2::new(4.0, 4.0);
        for p in Paint::ALL {
            if theme::pill(ui, p.name(), d.paint == p).clicked() {
                d.paint = p;
            }
        }
    });
    if d.paint == Paint::Solid {
        ui.horizontal(|ui| {
            let (r, _) = ui.allocate_exact_size(Vec2::new(40.0, 18.0), Sense::hover());
            ui.painter().rect_filled(r, CornerRadius::same(5), theme::led(d.color));
            ui.label(theme::small_label(d.color.to_hex()));
        });
        color_row(ui, &mut d.color, recent);
        return;
    }
    ui.horizontal(|ui| {
        // Hoe het penseel nu op elke plek kleurt.
        let (r, _) = ui.allocate_exact_size(Vec2::splat(54.0), Sense::hover());
        super::editor::paint_full(ui.painter(), r.shrink(3.0), |c, row| d.color_at(c, row));
        ui.vertical(|ui| {
            ui.label(theme::small_label("Richting"));
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = Vec2::new(4.0, 4.0);
                for dir in Direction::ALL {
                    if theme::pill(ui, dir.name(), d.dir == dir).on_hover_text(dir.tip()).clicked() {
                        d.dir = dir;
                    }
                }
            });
        });
    });
    if d.paint == Paint::Gradient {
        egui::CollapsingHeader::new(theme::small_label("Kleuren van het verloop")).id_salt("drawer_stops").default_open(true).show(ui, |ui| {
            super::designer::color_list_editor(ui, &mut d.stops, &mut d.hard, recent);
        });
    }
    ui.label(theme::small_label("Penseel, Vullen en Alles kleur gebruiken deze kleuren: elke pad krijgt de kleur van zijn plek."));
}

/// Het grote canvas: klik of sleep om te tekenen, rechts = gum.
fn canvas(ui: &mut egui::Ui, d: &mut DrawEditor, w: f32, now: f64) {
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(w), Sense::click_and_drag());
    let p = ui.painter();
    p.rect_filled(rect, CornerRadius::same(18), theme::DEVICE());
    let inner = rect.shrink(16.0);
    // 9×9: de 8×8 pads, met de bovenrij erboven en de rechterkolom ernaast (logo rechtsboven).
    let cell = inner.width() / 9.0;
    let gap = 5.0;
    let (shown_i, shown) = d.shown(now);
    let prev = (d.playing.is_none() && d.onion && d.frame > 0).then(|| d.d.frames[d.frame - 1].clone());
    let at = |q: egui::Pos2| {
        let (c, r) = (((q.x - inner.left()) / cell).floor() as i32, ((q.y - inner.top()) / cell).floor() as i32 - 1);
        (((0..8).contains(&c) && (0..8).contains(&r)) || lights::drawing::edge_slot_at(c, r).is_some()).then_some((c, r))
    };
    let hover = resp.hover_pos().filter(|q| inner.contains(*q)).and_then(at);
    let edges_off = d.d.follow_pad;
    for r in -1..8 {
        for c in 0..9 {
            let edge = lights::drawing::edge_slot_at(c, r);
            let grid = (0..8).contains(&c) && (0..8).contains(&r);
            if !grid && edge.is_none() {
                continue;
            }
            let col = shown.get_at(c, r);
            let mut fill = if col.is_off() { theme::DEVICE_PAD } else { theme::led(col) };
            if col.is_off()
                && let Some(pf) = &prev
            {
                let pc = pf.get_at(c, r);
                if !pc.is_off() {
                    fill = theme::DEVICE_PAD.lerp_to_gamma(theme::led(pc), 0.25);
                }
            }
            let full = Rect::from_min_size(inner.min + Vec2::new(c as f32 * cell + gap / 2.0, (r + 1) as f32 * cell + gap / 2.0), Vec2::splat(cell - gap));
            // Randknoppen iets kleiner, het logo nog kleiner, zoals op de Launchpad.
            let rr = if edge == Some(lights::edge::slot(lights::edge::LOGO).unwrap_or(8)) {
                full.shrink(cell * 0.22)
            } else if edge.is_some() {
                full.shrink(cell * 0.1)
            } else {
                full
            };
            if edge.is_some() && edges_off {
                fill = fill.gamma_multiply(0.35);
            }
            p.rect_filled(rr, CornerRadius::same(6), fill);
            if hover == Some((c, r)) && d.playing.is_none() && !(edge.is_some() && edges_off) {
                p.rect_stroke(rr, CornerRadius::same(6), Stroke::new(2.0, Color32::from_white_alpha(160)), egui::StrokeKind::Inside);
            }
        }
    }
    if d.d.follow_pad {
        let (ac, ar) = d.d.anchor;
        let o = inner.min + Vec2::new((ac as f32 + 0.5) * cell, (ar as f32 + 1.5) * cell);
        p.circle_stroke(o, cell * 0.34, Stroke::new(2.0, Color32::from_white_alpha(200)));
        p.circle_filled(o, 3.0, Color32::from_white_alpha(200));
    }
    if d.playing.is_some() {
        p.text(rect.right_top() + Vec2::new(-14.0, 8.0), egui::Align2::RIGHT_TOP, format!("{}", shown_i + 1), egui::FontId::proportional(12.0), Color32::from_white_alpha(160));
    }
    // Tekenen.
    let (down, erase) = ui.input(|i| (i.pointer.primary_down() || i.pointer.secondary_down(), i.pointer.secondary_down()));
    let active = resp.is_pointer_button_down_on() || resp.dragged() || resp.clicked() || resp.secondary_clicked();
    if active && let Some((c, r)) = hover.or_else(|| resp.interact_pointer_pos().filter(|q| inner.contains(*q)).and_then(at)) {
        d.playing = None;
        let continuous = matches!(d.tool, Tool::Brush | Tool::Eraser) || erase;
        if continuous {
            if down || resp.clicked() || resp.secondary_clicked() {
                d.stroke_to(c, r, erase || resp.secondary_clicked());
            }
        } else if resp.clicked() {
            d.apply_tool(c, r, false);
        }
    }
    if !down {
        d.end_stroke();
    }
}

/// De beeldjes op een rij: klik = kiezen.
fn frames_strip(ui: &mut egui::Ui, d: &mut DrawEditor, now: f64) {
    ui.horizontal(|ui| {
        ui.label(theme::overline("Beeldjes"));
        theme::info(ui, "Klik om een beeldje te kiezen. Ctrl+klik = er een bij kiezen, Shift+klik = alles ertussen. ← en → bladeren, N = beeldje erbij (kopie), Spatie = afspelen.");
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let n = d.chosen().len();
            if n > 1 && ui.small_button("Alleen dit").on_hover_text("Alleen het huidige beeldje gekozen").clicked() {
                d.picked.clear();
            }
            if ui.small_button("Alles kiezen").on_hover_text("Alle beeldjes kiezen, bijvoorbeeld om hun duur samen te veranderen").clicked() {
                d.choose_all();
            }
            if n > 1 {
                ui.label(theme::small_label(format!("{n} gekozen")));
            }
        });
    });
    let playing_i = d.playing.map(|_| d.shown(now).0);
    let chosen = d.chosen();
    let (ctrl, shift) = ui.input(|i| (i.modifiers.command, i.modifiers.shift));
    let mut clicked = None;
    let mut add = None;
    // Eén vaste rij: links de beeldjes (schuifbaar), rechts vast de knoppen om er een bij te
    // maken. De schuifbalk krijgt een eigen strookje onder de beeldjes, zodat hij de
    // onderschriften niet bedekt, en de rij eronder begint pas na de schuifbalk.
    const TILE: Vec2 = Vec2::new(66.0, 84.0);
    const BAR: f32 = 10.0;
    const BTN: f32 = 38.0;
    let (row, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), TILE.y + BAR), Sense::hover());
    let strip_rect = Rect::from_min_max(row.min, egui::pos2((row.right() - BTN - 10.0).max(row.left() + 80.0), row.bottom()));
    let btn_rect = Rect::from_min_size(egui::pos2(row.right() - BTN, row.top()), Vec2::new(BTN, TILE.y));
    {
        let mut ui = ui.new_child(egui::UiBuilder::new().max_rect(strip_rect).layout(egui::Layout::left_to_right(egui::Align::Min)).id_salt("drawer_strip_row"));
        let ui = &mut ui;
        ui.spacing_mut().scroll = egui::style::ScrollStyle::solid();
        ui.spacing_mut().scroll.bar_width = 6.0;
        ui.spacing_mut().scroll.bar_inner_margin = BAR - 6.0;
        {
            egui::ScrollArea::horizontal().id_salt("drawer_strip").max_width(strip_rect.width()).auto_shrink([false, true]).show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    for i in 0..d.d.frames.len() {
                        let (rect, resp) = ui.allocate_exact_size(TILE, Sense::click());
                        let p = ui.painter();
                        let sel = i == d.frame;
                        let also = !sel && chosen.contains(&i);
                        if sel && d.scroll_to_frame {
                            resp.scroll_to_me(Some(egui::Align::Center));
                            d.scroll_to_frame = false;
                        }
                        let fill = if sel {
                            theme::ACCENT_DIM()
                        } else if also {
                            theme::ACCENT_DIM().gamma_multiply(0.55)
                        } else if resp.hovered() {
                            theme::HOVER()
                        } else {
                            theme::RAISED()
                        };
                        p.rect_filled(rect, CornerRadius::same(8), fill);
                        if playing_i == Some(i) || also {
                            p.rect_stroke(rect, CornerRadius::same(8), Stroke::new(1.5, theme::ACCENT()), egui::StrokeKind::Inside);
                        }
                        paint_frame(p, Rect::from_min_size(rect.min + Vec2::new(5.0, 5.0), Vec2::splat(56.0)), &d.d.frames[i], 1.0);
                        let ms = d.d.frames[i].ms;
                        p.text(egui::pos2(rect.center().x, rect.bottom() - 11.0), egui::Align2::CENTER_CENTER, format!("{} · {}", i + 1, fmt_ms(ms)), egui::FontId::proportional(10.5), theme::MUTED());
                        if resp.clicked() {
                            clicked = Some(i);
                        }
                    }
                });
            });
        }
    }
    {
        let mut ui = ui.new_child(egui::UiBuilder::new().max_rect(btn_rect).layout(egui::Layout::top_down(egui::Align::Center)).id_salt("drawer_strip_add"));
        let ui = &mut ui;
        ui.spacing_mut().item_spacing.y = TILE.y - 2.0 * BTN;
        ui.add_enabled_ui(d.d.frames.len() < MAX_FRAMES, |ui| {
            if theme::add_button(ui, "Leeg beeldje erbij, meteen tekenen", BTN).clicked() {
                add = Some(false);
            }
            if theme::icon_button_sized(ui, icon::COPY, "Kopie van dit beeldje erbij (N)", BTN, false).clicked() {
                add = Some(true);
            }
        });
    }
    ui.add_space(6.0);
    if let Some(i) = clicked {
        d.click_frame(i, ctrl, shift);
        d.playing = None;
    }
    if let Some(copy) = add {
        d.add_frame(copy);
        d.playing = None;
    }
}

/// Duur als tekst: ms, of seconden vanaf 1 s.
fn fmt_ms(ms: u32) -> String {
    if ms >= 1000 { format!("{} s", (f64::from(ms) / 1000.0 * 100.0).round() / 100.0).replace('.', ",") } else { format!("{ms} ms") }
}

/// Knoppen voor het gekozen beeldje.
fn frame_tools(ui: &mut egui::Ui, d: &mut DrawEditor) {
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = Vec2::new(4.0, 4.0);
        if theme::button(ui, icon::COPY, "Kopie erbij").on_hover_text("Dit beeldje nog een keer, erachter (N)").clicked() {
            d.add_frame(true);
        }
        if theme::button(ui, icon::DELETE, "Weg").on_hover_text("Dit beeldje weghalen (of alle gekozen beeldjes)").clicked() {
            d.delete_frame();
        }
        if theme::icon_button(ui, icon::PREV, "Naar links schuiven").clicked() {
            d.move_frame(false);
        }
        if theme::icon_button(ui, icon::NEXT, "Naar rechts schuiven").clicked() {
            d.move_frame(true);
        }
        if theme::icon_button(ui, icon::COPY, "Beeldje kopiëren").clicked() {
            d.clip = Some(d.cur().clone());
        }
        ui.add_enabled_ui(d.clip.is_some(), |ui| {
            if theme::icon_button(ui, icon::PASTE, "Plakken over dit beeldje").clicked()
                && let Some(c) = d.clip.clone()
            {
                d.snapshot();
                let ms = d.cur().ms;
                *d.cur_mut() = DrawFrame { ms, ..c };
            }
        });
    });
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        let n = d.chosen().len();
        ui.label(theme::small_label(if n > 1 { format!("Duur van de {n} gekozen beeldjes") } else { "Duur van dit beeldje".to_string() }));
        // Vrij in te tikken: elk getal van 1 ms tot een uur (klik en typ, of sleep).
        let mut ms = d.cur().ms;
        let dv = egui::DragValue::new(&mut ms).range(EDIT_MIN_FRAME_MS..=EDIT_MAX_FRAME_MS).speed(1.0).suffix(" ms");
        if ui.add_sized(Vec2::new(90.0, 24.0), dv).on_hover_text("Klik en typ een getal (1 ms of meer), of sleep").changed() {
            d.set_chosen_ms(ms);
        }
        if theme::pill(ui, "Voor alle beeldjes", false).on_hover_text("Elk beeldje krijgt deze duur").clicked() {
            d.snapshot();
            let ms = d.cur().ms;
            for f in &mut d.d.frames {
                f.ms = ms;
            }
        }
    });
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = Vec2::new(4.0, 4.0);
        for (label, ms) in [("Snel", 60), ("Normaal", 150), ("Rustig", 400), ("1 s", 1000)] {
            if theme::pill(ui, label, d.cur().ms == ms).clicked() {
                d.set_chosen_ms(ms);
            }
        }
    });
    ui.add_space(6.0);
    ui.label(theme::overline("Bewerken"));
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = Vec2::new(4.0, 4.0);
        let mut edit = |ui: &mut egui::Ui, label: &str, tip: &str, f: &dyn Fn(&mut DrawFrame)| {
            if theme::pill(ui, label, false).on_hover_text(tip).clicked() {
                d.snapshot();
                f(d.cur_mut());
            }
        };
        edit(ui, "↑", "Alles een pad omhoog", &|f| f.shift(0, -1));
        edit(ui, "↓", "Alles een pad omlaag", &|f| f.shift(0, 1));
        edit(ui, "←", "Alles een pad naar links", &|f| f.shift(-1, 0));
        edit(ui, "→", "Alles een pad naar rechts", &|f| f.shift(1, 0));
        edit(ui, "Spiegel ↔", "Links en rechts omwisselen", &|f| f.mirror(true));
        edit(ui, "Spiegel ↕", "Boven en onder omwisselen", &|f| f.mirror(false));
        edit(ui, "Draai", "Een kwartslag met de klok mee", &|f| f.rotate());
        edit(ui, "Wissen", "Alle pads van dit beeldje uit", &|f| *f = DrawFrame { ms: f.ms, ..Default::default() });
        let edge_target = d.edge_target;
        if theme::pill(ui, "Alles kleur", false)
            .on_hover_text(if edge_target { "De hele rand van dit beeldje in de gekozen kleur, verloop of regenboog" } else { "Alle pads van dit beeldje in de gekozen kleur, verloop of regenboog" })
            .clicked()
        {
            d.snapshot();
            // Een randanimatie: alleen de rand; anders alleen de 8×8.
            d.paint_cells(|_| true, !edge_target, edge_target);
        }
        if theme::pill(ui, "Kleur vervangen", false).on_hover_text("Elke aan-pad (ook op de rand) in dit beeldje krijgt de gekozen kleur, verloop of regenboog").clicked() {
            d.snapshot();
            d.paint_cells(|x| !x.is_off(), true, true);
        }
    });
    ui.add_space(4.0);
    ui.label(theme::overline("Kleur over alle beeldjes"));
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = Vec2::new(4.0, 4.0);
        if theme::pill(ui, "Regenboog door de tijd", false).on_hover_text("Elk beeldje een volgende kleur van de regenboog; helderheid blijft zoals getekend").clicked() {
            d.snapshot();
            let n = d.d.frames.len().max(1) as f32;
            for (k, f) in d.d.frames.iter_mut().enumerate() {
                recolor_frame(f, Rgb::hsv(k as f32 / n, 1.0, 1.0));
            }
        }
        if theme::pill(ui, "Verloop door de tijd", false).on_hover_text("Elk beeldje een volgende kleur uit 'Kleuren van het verloop'; helderheid blijft zoals getekend").clicked() {
            d.snapshot();
            let n = d.d.frames.len();
            let (stops, hard) = (d.stops, d.hard);
            for (k, f) in d.d.frames.iter_mut().enumerate() {
                let u = if n > 1 { k as f32 / (n - 1) as f32 } else { 0.0 };
                recolor_frame(f, stops.sample(u, hard));
            }
        }
        if theme::pill(ui, "Regenboog laten draaien", false).on_hover_text("Elke aan-pad krijgt de kleur van zijn plek (regenboog in de gekozen richting), en die schuift per beeldje verder").clicked()
        {
            d.snapshot();
            let n = d.d.frames.len().max(1) as f32;
            let dir = d.dir;
            for (k, f) in d.d.frames.iter_mut().enumerate() {
                for r in -1..8 {
                    for c in 0..9 {
                        let x = f.get_at(c, r);
                        if !x.is_off() {
                            let v = f32::from(x.max_channel()) / 255.0;
                            f.set_at(c, r, Rgb::hsv((dir.at(c, r) + k as f32 / n).rem_euclid(1.0), 1.0, 1.0).scale(v));
                        }
                    }
                }
            }
        }
    });
    ui.add_space(4.0);
    ui.label(theme::overline("Snel maken"));
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = Vec2::new(4.0, 4.0);
        let n = d.d.frames.len();
        let can = n < MAX_FRAMES;
        ui.add_enabled_ui(can, |ui| {
            for (label, tip, dx, dy) in [
                ("Laat lopen →", "Zeven kopieën die steeds een pad naar rechts schuiven", 1, 0),
                ("Laat vallen ↓", "Zeven kopieën die steeds een pad zakken", 0, 1),
                ("Laat stijgen ↑", "Zeven kopieën die steeds een pad stijgen", 0, -1),
            ] {
                if theme::pill(ui, label, false).on_hover_text(tip).clicked() {
                    d.snapshot();
                    let mut f = d.cur().clone();
                    let at = d.frame + 1;
                    for k in 0..7 {
                        if d.d.frames.len() >= MAX_FRAMES {
                            break;
                        }
                        f.shift(dx, dy);
                        d.d.frames.insert(at + k, f.clone());
                    }
                }
            }
            if theme::pill(ui, "Uitdoven", false).on_hover_text("Vier kopieën die steeds donkerder worden").clicked() {
                d.snapshot();
                let base = d.cur().clone();
                let at = d.frame + 1;
                for k in 1..=4 {
                    let mut f = base.clone();
                    for x in &mut f.cells {
                        *x = x.scale(1.0 - k as f32 / 5.0);
                    }
                    if d.d.frames.len() < MAX_FRAMES {
                        d.d.frames.insert(at + k - 1, f);
                    }
                }
            }
            if theme::pill(ui, "Heen en terug", false).on_hover_text("Alle beeldjes nog eens achterstevoren erachter").clicked() && n > 1 {
                d.snapshot();
                let back: Vec<DrawFrame> = d.d.frames[1..n - 1].iter().rev().cloned().collect();
                for f in back {
                    if d.d.frames.len() < MAX_FRAMES {
                        d.d.frames.push(f);
                    }
                }
            }
        });
    });
    // Op een eigen regel: een uitgeschakelde groep in een omlopende rij krijgt alleen de restbreedte
    // en zette de tekst letter voor letter onder elkaar.
    let source = d.source;
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Extend);
        ui.add_enabled_ui(source.is_some(), |ui| {
            if theme::pill(ui, "Uit effect van de pad", false)
                .on_hover_text("Het lichteffect van de gekozen pad omzetten naar beeldjes (50 ms per beeldje), om daarna zelf aan te passen. Vervangt alle beeldjes.")
                .clicked()
                && let Some((fx, origin)) = source
            {
                d.snapshot();
                d.d.frames = bake(&fx, origin, 50);
                d.frame = 0;
            }
        });
    });
}

/// Opties van de hele tekening.
fn options(ui: &mut egui::Ui, d: &mut DrawEditor) {
    ui.label(theme::overline("Opties"));
    let mut smooth = d.d.smooth;
    theme::row(ui, "Zacht overlopen naar het volgende beeldje", |ui| {
        if theme::toggle(ui, &mut smooth).changed() {
            d.snapshot();
            d.d.smooth = smooth;
        }
    });
    let mut follow = d.d.follow_pad;
    theme::row(ui, "Vanaf de pad (ankerpunt komt op de ingedrukte pad)", |ui| {
        if theme::toggle(ui, &mut follow).changed() {
            d.snapshot();
            d.d.follow_pad = follow;
        }
    });
    if d.d.follow_pad {
        ui.label(theme::small_label(format!("Ankerpunt: kolom {}, rij {} · kies het met het gereedschap Ankerpunt", d.d.anchor.0 + 1, d.d.anchor.1 + 1)));
        let mut fit = d.d.fit_space;
        theme::row(ui, "Naar de vrije kant spiegelen (staart blijft binnen de Launchpad)", |ui| {
            if theme::toggle(ui, &mut fit).changed() {
                d.snapshot();
                d.d.fit_space = fit;
            }
        });
    }
    ui.label(theme::small_label("Herhalen, blijven tot de volgende, helderheid en neon stel je daarna in bij het lichteffect van de pad."));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lights::Shape;

    #[test]
    fn painting_is_one_undo_step_per_stroke_and_redo_works() {
        let mut e = DrawEditor::new(Drawing::new("t"), vec![], 0, None);
        e.color = Rgb::RED;
        e.apply_tool(0, 0, false);
        e.apply_tool(1, 0, false);
        e.apply_tool(2, 0, false);
        e.end_stroke();
        assert_eq!(e.cur().get(2, 0), Rgb::RED);
        e.apply_tool(2, 0, true);
        e.end_stroke();
        assert!(e.cur().get(2, 0).is_off(), "rechts = gum");
        e.undo();
        assert_eq!(e.cur().get(2, 0), Rgb::RED);
        e.undo();
        assert!(e.cur().is_empty(), "de hele streep in één stap terug");
        e.redo();
        assert_eq!(e.cur().get(1, 0), Rgb::RED);
    }

    #[test]
    fn frames_can_be_multi_selected_and_get_any_duration() {
        let mut d = DrawEditor::new(Drawing::new("t"), Vec::new(), 0, None);
        for _ in 0..4 {
            d.add_frame(false);
        }
        assert_eq!(d.d.frames.len(), 5);
        d.click_frame(1, false, false);
        d.click_frame(3, true, false);
        assert_eq!(d.chosen(), vec![1, 3], "Ctrl+klik kiest er een bij");
        d.click_frame(4, false, true);
        assert_eq!(d.chosen(), vec![1, 3, 4], "Shift+klik kiest alles ertussen");
        d.click_frame(3, true, false);
        assert_eq!(d.chosen(), vec![1, 4], "Ctrl+klik op een gekozen beeldje haalt het eraf");
        // Elke duur, ook 1 ms en meer dan 10 s, voor alle gekozen beeldjes.
        d.set_chosen_ms(1);
        assert_eq!(d.d.frames.iter().map(|f| f.ms).collect::<Vec<_>>(), vec![150, 1, 150, 150, 1]);
        d.set_chosen_ms(90_000);
        assert_eq!(d.d.frames[1].ms, 90_000);
        assert!((d.d.frames[1].duration() - 90.0).abs() < 1e-9);
        d.set_chosen_ms(0);
        assert_eq!(d.d.frames[4].ms, 1, "minstens 1 ms");
        // Alles kiezen en samen weghalen laat één leeg beeldje over.
        d.choose_all();
        assert_eq!(d.chosen().len(), 5);
        d.click_frame(0, false, false);
        d.click_frame(2, true, false);
        d.delete_frame();
        assert_eq!(d.d.frames.len(), 3);
        // Een nieuw beeldje: alleen dat is gekozen.
        d.add_frame(false);
        assert_eq!(d.chosen(), vec![d.frame]);
    }

    #[test]
    fn frames_add_copy_move_and_delete() {
        let mut e = DrawEditor::new(Drawing::new("t"), vec![], 0, None);
        e.color = Rgb::BLUE;
        e.apply_tool(3, 3, false);
        e.end_stroke();
        e.add_frame(true);
        assert_eq!(e.d.frames.len(), 2);
        assert_eq!(e.frame, 1);
        assert_eq!(e.cur().get(3, 3), Rgb::BLUE, "kopie van het vorige");
        e.add_frame(false);
        assert!(e.cur().is_empty());
        e.move_frame(false);
        assert_eq!(e.frame, 1);
        assert!(e.d.frames[1].is_empty());
        e.delete_frame();
        assert_eq!(e.d.frames.len(), 2);
        e.tool = Tool::Picker;
        e.frame = 0;
        e.color = Rgb::GREEN;
        e.apply_tool(3, 3, false);
        assert_eq!(e.color, Rgb::BLUE, "kleur pakken");
        assert_eq!(e.tool, Tool::Brush);
        e.tool = Tool::Anchor;
        e.apply_tool(5, 6, false);
        assert!(e.d.follow_pad);
        assert_eq!(e.d.anchor, (5, 6));
    }

    #[test]
    fn gradient_and_rainbow_color_each_pad_by_its_place() {
        let mut e = DrawEditor::new(Drawing::new("t"), vec![], 0, None);
        e.paint = Paint::Gradient;
        e.stops = Stops::from_slice(&[Rgb::RED, Rgb::BLUE]);
        e.dir = Direction::LeftRight;
        // Penseel: links rood, helemaal rechts (de rechterkolom) blauw.
        e.apply_tool(0, 2, false);
        e.apply_tool(8, 2, false);
        e.end_stroke();
        assert_eq!(e.cur().get(0, 2), Rgb::RED);
        assert_eq!(e.cur().get_at(8, 2), Rgb::BLUE);
        // Vullen met een verloop van boven naar onder: elke rij een andere kleur.
        e.dir = Direction::TopBottom;
        e.tool = Tool::Fill;
        e.apply_tool(4, 5, false);
        assert_ne!(e.cur().get(4, 0), e.cur().get(4, 7));
        assert_eq!(e.cur().get(4, 7), Rgb::BLUE);
        // Regenboog: verschillende tinten naast elkaar, alles fel.
        e.paint = Paint::Rainbow;
        e.dir = Direction::LeftRight;
        let (a, b) = (e.color_at(0, 3), e.color_at(4, 3));
        assert_ne!(a, b);
        assert_eq!(a.max_channel(), 255);
        // Kleur pakken zet terug op één kleur.
        e.tool = Tool::Picker;
        e.apply_tool(0, 2, false);
        assert_eq!(e.paint, Paint::Solid);
        assert_eq!(e.color, Rgb::RED);
    }

    #[test]
    fn whole_frame_coloring_keeps_the_edge_of_pad_drawings_dark() {
        let mut e = DrawEditor::new(Drawing::new("t"), vec![], 0, None);
        e.color = Rgb::GREEN;
        e.paint_cells(|_| true, true, false);
        assert!(e.cur().cells.iter().all(|c| *c == Rgb::GREEN));
        assert!(!e.cur().has_edge());
        // Een randanimatie: alleen de rand.
        let mut r = DrawEditor::new(Drawing::new("r"), vec![], 0, None);
        r.edge_target = true;
        r.color = Rgb::RED;
        r.paint_cells(|_| true, false, true);
        assert!(r.cur().cells.iter().all(|c| c.is_off()));
        assert_eq!(r.cur().edge.len(), lights::edge::EDGE_COUNT);
        assert!(r.cur().edge.iter().all(|c| *c == Rgb::RED));
    }

    #[test]
    fn an_effect_can_be_baked_into_frames() {
        let fx = LightFx::new(Shape::Ripple, Rgb::GREEN);
        let frames = bake(&fx, (3.0, 3.0), 50);
        assert!(frames.len() >= 10, "{} beeldjes", frames.len());
        assert!(frames.iter().any(|f| !f.is_empty()));
        assert!(frames.iter().all(|f| f.ms == 50));
    }
}
