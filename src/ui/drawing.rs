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
            Tool::Brush => t!("Penseel", "Brush"),
            Tool::Eraser => t!("Gum", "Eraser"),
            Tool::Fill => t!("Vullen", "Fill"),
            Tool::Picker => t!("Kleur pakken", "Pick colour"),
            Tool::Anchor => t!("Startpunt", "Start point"),
        }
    }

    fn tip(self) -> &'static str {
        match self {
            Tool::Brush => t!("Klik of sleep om te tekenen (B). Rechts klikken = gum.", "Click or drag to draw (B). Right-click = erase."),
            Tool::Eraser => t!("Pads uitzetten (E)", "Turn pads off (E)"),
            Tool::Fill => t!("Alle aangesloten pads met dezelfde kleur vullen (F)", "Fill all connected pads of the same colour (F)"),
            Tool::Picker => t!("Klik op een pad om zijn kleur te gebruiken (I)", "Click a pad to use its colour (I)"),
            Tool::Anchor => t!("Klik op de pad waar het licht begint: die plek komt op de pad die je indrukt (A)", "Click the pad where the light starts: that spot lands on the pad you press (A)"),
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
    /// Rechts open: 0 = Kleur, 1 = Beeldje, 2 = Tekening.
    pub tab: usize,
    /// Startpunt zelf gekozen (anders wordt de eerste getekende pad het startpunt).
    pub anchor_manual: bool,
    /// Wacht op een antwoord: niet bewaarde veranderingen bij wisselen of sluiten.
    pub ask: Option<Ask>,
}

/// Wat er gebeurt na de vraag over niet bewaarde veranderingen.
#[derive(Clone, Debug)]
pub enum Ask {
    Open(Box<Drawing>),
    New,
    Close,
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
            Paint::Solid => t!("Eén kleur", "One colour"),
            Paint::Gradient => t!("Verloop", "Gradient"),
            Paint::Rainbow => t!("Regenboog", "Rainbow"),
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
            Direction::FromCenter => t!("Vanuit het midden", "From the centre"),
            Direction::Around => t!("Rondom", "Around"),
        }
    }

    fn tip(self) -> &'static str {
        match self {
            Direction::LeftRight => t!("Van links naar rechts", "From left to right"),
            Direction::TopBottom => t!("Van boven naar onder", "From top to bottom"),
            Direction::Diagonal => t!("Schuin van linksboven naar rechtsonder", "Diagonally from top left to bottom right"),
            Direction::AntiDiagonal => t!("Schuin van rechtsboven naar linksonder", "Diagonally from top right to bottom left"),
            Direction::FromCenter => t!("Van het midden naar buiten", "From the centre outwards"),
            Direction::Around => t!("Rond het midden, zoals een kleurenwiel", "Around the centre, like a colour wheel"),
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
            tab: 0,
            anchor_manual: false,
            ask: None,
        }
        .with_anchor_state()
    }

    /// Een bestaande tekening met iets erin heeft al een startpunt.
    fn with_anchor_state(mut self) -> Self {
        self.anchor_manual = self.d.has_light();
        self
    }

    /// Een andere tekening openen; gereedschap, kleur en het geopende tabblad blijven.
    pub fn switch_to(&mut self, d: Drawing) {
        self.d = d;
        self.frame = 0;
        self.playing = None;
        self.undo.clear();
        self.redo.clear();
        self.picked.clear();
        self.stroke = false;
        self.last_cell = None;
        self.dirty = false;
        self.scroll_to_frame = true;
        self.anchor_manual = self.d.has_light();
        if self.tool == Tool::Anchor && !self.d.follow_pad {
            self.tool = Tool::Brush;
        }
    }

    /// Vanaf de ingedrukte pad of altijd op de getekende plek.
    pub fn set_follow(&mut self, follow: bool) {
        if self.d.follow_pad == follow {
            return;
        }
        self.snapshot();
        self.d.follow_pad = follow;
        if follow {
            // Niet omdraaien: het licht begint op de pad, wat niet past valt weg.
            self.d.fit_space = false;
            if !(self.anchor_manual && self.d.anchor_lit())
                && let Some(a) = self.d.guess_anchor()
            {
                self.d.anchor = a;
            }
        } else if self.tool == Tool::Anchor {
            self.tool = Tool::Brush;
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
        // De eerste pad of randknop die je tekent wordt het startpunt (tot je het zelf kiest).
        let first = self.d.follow_pad && !self.anchor_manual && !self.d.has_light();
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
            Tool::Anchor => {
                self.snapshot();
                self.d.anchor = (col.clamp(-1, 8) as i8, row.clamp(-1, 8) as i8);
                self.d.follow_pad = true;
                self.anchor_manual = true;
            }
        }
        if first && matches!(tool, Tool::Brush | Tool::Fill) && self.d.has_light() {
            self.d.anchor = (col.clamp(-1, 8) as i8, row.clamp(-1, 8) as i8);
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
        for (s, p) in lights::edge::all().iter().enumerate() {
            out.set(*p, f.edge_get(s));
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

/// Klein voorbeeld van één beeldje. Met `edges` ook de bovenrij, de rechterkolom en het logo,
/// zoals op de Launchpad (dan 9×9 in plaats van 8×8).
fn paint_frame(p: &egui::Painter, rect: Rect, f: &DrawFrame, gap: f32, edges: bool) {
    let n = if edges { 9.0 } else { 8.0 };
    let cell = rect.width() / n;
    p.rect_filled(rect.expand(gap), CornerRadius::same((cell * 0.4) as u8), theme::DEVICE());
    let top = if edges { -1 } else { 0 };
    let right = if edges { 9 } else { 8 };
    for r in top..8 {
        for c in 0..right {
            let edge = lights::drawing::edge_slot_at(c, r);
            if !((0..8).contains(&c) && (0..8).contains(&r)) && edge.is_none() {
                continue;
            }
            let col = f.get_at(c, r);
            let fill = if col.is_off() { theme::DEVICE_PAD } else { theme::led(col) };
            let y = (r - top) as f32;
            let full = Rect::from_min_size(rect.min + Vec2::new(c as f32 * cell + gap / 2.0, y * cell + gap / 2.0), Vec2::splat(cell - gap));
            let rr = if edge.is_some() { full.shrink(cell * 0.12) } else { full };
            p.rect_filled(rr, CornerRadius::same((cell * 0.18) as u8), fill);
        }
    }
}

/// Wat er in de teken-editor gevraagd is (na het tekenen van het venster uitgevoerd).
enum Act {
    Save,
    Apply,
    Close,
    New,
    Open(Drawing),
    Delete(u32),
    Restore(u32),
    Duplicate(u32),
    Move(u32, bool),
}

/// Hoeveel verwijderde tekeningen terug te zetten zijn.
const TRASH_LIMIT: usize = 30;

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
        let d = drawing.unwrap_or_else(|| Drawing::new_for_pad(self.next_drawing_name()));
        let layer = groups.first().and_then(|&g| self.game.song.as_ref().map(|s| layer.min(s.map.groups[g].lights.len()))).unwrap_or(0);
        self.drawer = Some(DrawEditor::new(d, groups, layer, source));
        egui::Popup::close_all(&self.ctx);
    }

    /// Een nieuwe, lege tekening voor de gekozen pads ("Op pad zetten" vervangt de gekozen laag).
    pub(super) fn open_drawer_new(&mut self) {
        let groups = self.selected_groups();
        let layer = groups.first().and_then(|&g| self.game.song.as_ref().map(|s| self.editor.layer.min(s.map.groups[g].lights.len()))).unwrap_or(0);
        let d = Drawing::new_for_pad(self.next_drawing_name());
        let mut e = DrawEditor::new(d, groups, layer, None);
        e.dirty = false;
        self.drawer = Some(e);
        egui::Popup::close_all(&self.ctx);
    }

    /// "Tekening n" met het eerste nummer dat nog vrij is.
    fn next_drawing_name(&self) -> String {
        (1..).map(|n| tf!("Tekening {n}", "Drawing {n}")).find(|name| !self.cfg.drawings.iter().any(|d| &d.name == name)).unwrap_or_default()
    }

    /// De teken-editor openen voor een randanimatie: nieuw, of een bestaande tekening (`id`).
    /// Een eigen tekening wordt zelf bewerkt; een andere (uit een project) als kopie.
    pub(super) fn open_drawer_edges(&mut self, existing: Option<(String, u32)>) {
        let d = match existing {
            Some((_, id)) if self.cfg.drawings.iter().any(|x| x.id == id) => self.cfg.drawings.iter().find(|x| x.id == id).cloned().unwrap_or_default(),
            Some((name, id)) => {
                let mut copy = Drawing::new(tf!("{name} (bewerkt)", "{name} (edited)"));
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
                Drawing { follow_pad: false, fit_space: false, ..Drawing::new(tf!("Randanimatie {n}", "Edge animation {n}")) }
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

    /// Vanaf de ingedrukte pad of op de getekende plek, voor een tekening op alle pads (eigen
    /// bibliotheek en de kopie in de cover). Bij "vanaf de pad" wordt, als het startpunt nergens
    /// brandt, het midden van het eerste beeldje het startpunt.
    pub(super) fn set_drawing_follow(&mut self, id: u32, follow: bool) {
        let Some(src) = lights::drawing::get(id) else { return };
        let mut d = (*src).clone();
        if d.follow_pad == follow {
            return;
        }
        d.follow_pad = follow;
        if follow {
            d.fit_space = false;
            if !d.anchor_lit()
                && let Some(a) = d.guess_anchor()
            {
                d.anchor = a;
            }
        }
        lights::drawing::register(&d);
        if let Some(x) = self.cfg.drawings.iter_mut().find(|x| x.id == id) {
            *x = d.clone();
        }
        if let Some(s) = self.game.song.as_mut() {
            match s.map.drawings.iter_mut().find(|x| x.id == id) {
                Some(x) => *x = d.clone(),
                None => s.map.drawings.push(d.clone()),
            }
        }
        self.save_map();
        self.toast_good(if follow {
            tf!("'{}' begint nu vanaf de pad die je indrukt", "'{}' now starts from the pad you press", d.name)
        } else {
            tf!("'{}' staat nu altijd op de getekende plek", "'{}' now always stays where it was drawn", d.name)
        });
    }

    /// Een tekening uit "Mijn tekeningen" halen. Ze blijft terug te zetten (Onlangs verwijderd),
    /// en pads die haar gebruiken houden hun kopie.
    pub(super) fn trash_drawing(&mut self, id: u32) {
        let Some(i) = self.cfg.drawings.iter().position(|x| x.id == id) else { return };
        let d = self.cfg.drawings.remove(i);
        let name = d.name.clone();
        self.cfg.drawings_trash.retain(|x| x.id != id);
        self.cfg.drawings_trash.insert(0, d);
        self.cfg.drawings_trash.truncate(TRASH_LIMIT);
        if let Some(e) = self.drawer.as_mut()
            && e.d.id == id
        {
            // Nog open: opnieuw bewaren zet hem terug.
            e.dirty = true;
        }
        self.toast_info(tf!("'{name}' verwijderd · terug te zetten in de teken-editor", "'{name}' deleted · can be restored in the drawing editor"));
    }

    /// Een verwijderde tekening terug in "Mijn tekeningen".
    fn restore_drawing(&mut self, id: u32) {
        let Some(i) = self.cfg.drawings_trash.iter().position(|x| x.id == id) else { return };
        let d = self.cfg.drawings_trash.remove(i);
        let name = d.name.clone();
        self.store_drawing(&d);
        if let Some(e) = self.drawer.as_mut()
            && e.d == d
        {
            e.dirty = false;
        }
        self.toast_good(tf!("'{name}' teruggezet", "'{name}' restored"));
    }

    /// Een kopie van een eigen tekening, met een nieuw nummer, direct erachter.
    fn duplicate_drawing(&mut self, id: u32) -> Option<Drawing> {
        let i = self.cfg.drawings.iter().position(|x| x.id == id)?;
        let src = self.cfg.drawings[i].clone();
        let copy = Drawing { id: Drawing::new("").id, name: tf!("{} (kopie)", "{} (copy)", src.name), ..src };
        lights::drawing::register(&copy);
        self.cfg.drawings.insert(i + 1, copy.clone());
        Some(copy)
    }

    /// Wat "Op pad zetten" doet: (opschrift, uitleg, kan het).
    fn drawer_apply_label(&self, d: &DrawEditor) -> (String, String, bool) {
        if d.edge_target {
            return (
                t!("Op de rand zetten", "Put on the edge").into(),
                t!(
                    "Bewaren en als randlicht op de randknoppen die de tekening gebruikt (bovenrij, rechterkolom, logo)",
                    "Save and use as edge lights on the edge buttons in the drawing (top row, right column, logo)"
                )
                .into(),
                true,
            );
        }
        let Some(s) = &self.game.song else {
            return (t!("Op pad zetten", "Put on pad").into(), t!("Open eerst een liedje in de Studio", "Open a song in the Studio first").into(), false);
        };
        let layer = tf!("laag {}", "layer {}", d.layer + 1);
        match d.targets.as_slice() {
            [] => (t!("Op pad zetten", "Put on pad").into(), t!("Kies eerst een pad in de Studio en open dan Licht tekenen", "Pick a pad in the Studio first, then open Draw lights").into(), false),
            [g] => {
                let pad = s.map.groups.get(*g).map(|grp| super::pad_view::pad_name(grp.pad)).unwrap_or_default();
                (tf!("Op pad {pad} zetten", "Put on pad {pad}"), tf!("Bewaren en als licht op pad {pad} zetten ({layer})", "Save and use as lights on pad {pad} ({layer})"), true)
            }
            many => (
                tf!("Op {} pads zetten", "Put on {} pads", many.len()),
                tf!("Bewaren en als licht op de {} gekozen pads zetten ({layer})", "Save and use as lights on the {} selected pads ({layer})", many.len()),
                true,
            ),
        }
    }

    pub(super) fn drawer_window(&mut self, ctx: &egui::Context) {
        let Some(editor) = self.drawer.as_ref() else { return };
        let now = self.now();
        let screen = ctx.content_rect();
        let size = Vec2::new((screen.width() - 48.0).min(1200.0), (screen.height() - 48.0).min(960.0));
        let recent = self.cfg.recent_colors.clone();
        let library = self.cfg.drawings.clone();
        let trash = self.cfg.drawings_trash.clone();
        let (apply_label, apply_tip, can_apply) = self.drawer_apply_label(editor);
        let edge_target = editor.edge_target;
        let mut acts: Vec<Act> = Vec::new();
        let frame = egui::Frame::new().fill(theme::PANEL()).corner_radius(CornerRadius::same(theme::PANEL_RADIUS)).inner_margin(Margin::same(20)).shadow(egui::epaint::Shadow {
            offset: [0, 16],
            blur: 48,
            spread: 0,
            color: Color32::from_black_alpha(140),
        });
        ctx.layer_painter(egui::LayerId::new(egui::Order::Middle, egui::Id::unique("drawer_dim"))).rect_filled(screen, 0.0, Color32::from_black_alpha(150));
        egui::Window::new(t!("Licht tekenen", "Draw lights"))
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
                header(ui, d, &library, (&apply_label, &apply_tip, can_apply), &mut acts);
                ui.add_space(10.0);
                theme::hairline(ui);
                ui.add_space(12.0);
                const BOTTOM: f32 = 148.0;
                let body_h = (ui.available_height() - BOTTOM).max(320.0);
                ui.horizontal_top(|ui| {
                    // ---- Links: je tekeningen ----
                    ui.vertical(|ui| {
                        ui.set_width(200.0);
                        ui.set_max_height(body_h);
                        library_panel(ui, d, &library, &trash, &mut acts);
                    });
                    ui.add_space(18.0);
                    // ---- Midden: gereedschap, canvas, beeldje kiezen ----
                    let canvas_w = (body_h - 88.0).min(size.x * 0.44).clamp(240.0, 560.0);
                    ui.vertical(|ui| {
                        ui.set_width(canvas_w);
                        tool_row(ui, d);
                        canvas(ui, d, canvas_w, now);
                        nav_row(ui, d, now);
                    });
                    ui.add_space(18.0);
                    // ---- Rechts: kleur, beeldje, tekening ----
                    ui.vertical(|ui| {
                        ui.set_width(ui.available_width());
                        if let Some(t) = theme::split_tabs(ui, &[t!("Kleur", "Colour"), t!("Beeldje", "Frame"), t!("Tekening", "Drawing")], d.tab) {
                            d.tab = t;
                        }
                        ui.add_space(8.0);
                        egui::ScrollArea::vertical().id_salt(("drawer_side", d.tab)).max_height(body_h - 44.0).auto_shrink([false, false]).show(ui, |ui| {
                            ui.set_width(ui.available_width() - 10.0);
                            match d.tab {
                                0 => color_panel(ui, d, &recent),
                                1 => frame_tools(ui, d),
                                _ => drawing_options(ui, d, edge_target),
                            }
                        });
                    });
                });
                ui.add_space(8.0);
                frames_strip(ui, d, now);
            });
        // ---- Vraag: niet bewaarde veranderingen ----
        let mut answer: Option<(Ask, bool)> = None;
        let mut cancel = false;
        if let Some(d) = self.drawer.as_ref()
            && let Some(ask) = d.ask.clone()
        {
            let name = d.d.name.trim().to_string();
            let can_save = !name.is_empty();
            let area = egui::Modal::default_area(egui::Id::unique("drawer_ask")).order(egui::Order::Tooltip);
            let resp = theme::modal(ctx, "drawer_ask").area(area).show(ctx, |ui| {
                ui.set_width(380.0);
                ui.label(theme::title(t!("Niet bewaarde veranderingen", "Unsaved changes")));
                ui.add_space(4.0);
                let what = match &ask {
                    Ask::Close => t!("Wil je ze bewaren voor je sluit?", "Save them before you close?"),
                    Ask::New | Ask::Open(_) => t!("Wil je ze bewaren voor je een andere tekening opent?", "Save them before you open another drawing?"),
                };
                ui.label(theme::dim(tf!("'{}' is veranderd. {what}", "'{}' has changed. {what}", if can_save { name.as_str() } else { t!("Deze tekening", "This drawing") })));
                ui.add_space(12.0);
                ui.horizontal(|ui| {
                    ui.add_enabled_ui(can_save, |ui| {
                        if theme::primary_button(ui, icon::SAVE, t!("Bewaren", "Save")).clicked() {
                            answer = Some((ask.clone(), true));
                        }
                    });
                    if theme::button(ui, icon::DELETE, t!("Niet bewaren", "Don't save")).clicked() {
                        answer = Some((ask.clone(), false));
                    }
                    if ui.button(t!("Annuleren", "Cancel")).clicked() {
                        cancel = true;
                    }
                });
            });
            if resp.should_close() {
                cancel = true;
            }
        }
        // ---- Sneltoetsen (niet tijdens typen of tijdens de vraag) ----
        let typing = theme::typing(ctx);
        let asking = self.drawer.as_ref().is_some_and(|d| d.ask.is_some());
        if !typing
            && !asking
            && let Some(d) = self.drawer.as_mut()
        {
            ctx.input_mut(|i| {
                if i.consume_key(egui::Modifiers::COMMAND, egui::Key::Z) {
                    d.undo();
                }
                if i.consume_key(egui::Modifiers::COMMAND, egui::Key::Y) || i.consume_key(egui::Modifiers::COMMAND | egui::Modifiers::SHIFT, egui::Key::Z) {
                    d.redo();
                }
                if i.consume_key(egui::Modifiers::COMMAND, egui::Key::S) && !d.d.name.trim().is_empty() {
                    acts.push(Act::Save);
                }
                if i.consume_key(egui::Modifiers::NONE, egui::Key::Space) {
                    d.playing = if d.playing.is_some() { None } else { Some(now) };
                }
                if i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowRight) {
                    d.frame = (d.frame + 1).min(d.d.frames.len() - 1);
                    d.picked.clear();
                    d.playing = None;
                    d.scroll_to_frame = true;
                }
                if i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowLeft) {
                    d.frame = d.frame.saturating_sub(1);
                    d.picked.clear();
                    d.playing = None;
                    d.scroll_to_frame = true;
                }
                for (k, t) in [(egui::Key::B, Tool::Brush), (egui::Key::E, Tool::Eraser), (egui::Key::F, Tool::Fill), (egui::Key::I, Tool::Picker), (egui::Key::A, Tool::Anchor)] {
                    if i.consume_key(egui::Modifiers::NONE, k) && (t != Tool::Anchor || d.d.follow_pad) {
                        d.tool = t;
                    }
                }
                if i.consume_key(egui::Modifiers::SHIFT, egui::Key::N) {
                    d.add_frame(false);
                    d.playing = None;
                }
                if i.consume_key(egui::Modifiers::NONE, egui::Key::N) {
                    d.add_frame(true);
                    d.playing = None;
                }
            });
        }
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            if asking {
                cancel = true;
            } else {
                acts.push(Act::Close);
            }
        }
        if cancel && let Some(d) = self.drawer.as_mut() {
            d.ask = None;
        }
        if let Some((ask, save)) = answer {
            if let Some(d) = self.drawer.as_mut() {
                d.ask = None;
            }
            if save {
                self.drawer_save(false);
            }
            self.drawer_do(ask);
        }
        for act in acts {
            self.drawer_act(act);
        }
    }

    /// Bewaren (en met `apply` ook op de pads of de rand zetten).
    fn drawer_save(&mut self, apply: bool) {
        let Some(d) = self.drawer.as_mut() else { return };
        d.d.name = d.d.name.trim().to_string();
        if d.d.name.is_empty() {
            return;
        }
        d.dirty = false;
        let drawing = d.d.clone();
        let (edge_target, layer, targets) = (d.edge_target, d.layer, d.targets.clone());
        self.store_drawing(&drawing);
        if !apply {
            self.toast_good(tf!("'{}' bewaard bij 'Van mij'", "'{}' saved under 'Mine'", drawing.name));
            return;
        }
        if edge_target {
            if !drawing.has_edge() {
                self.toast_info(t!("Teken eerst iets op de bovenrij, de rechterkolom of het logo", "Draw something on the top row, the right column or the logo first"));
            } else if self.game.song.is_none() {
                self.toast_info(t!("Bewaard. Open een liedje om de randanimatie te gebruiken", "Saved. Open a song to use the edge animation"));
            } else {
                let sel = self.editor.sel_edges.clone();
                let n = self.apply_edge_look(crate::lights::edge::EdgeLook::drawn(drawing.id), &sel);
                self.toast_good(tf!("Randanimatie op {}", "Edge animation on {}", crate::i18n::count(n, t!("knop", "button"), t!("knoppen", "buttons"))));
            }
            return;
        }
        let id = drawing.id;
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
        let start = if drawing.follow_pad { t!("begint vanaf de pad die je indrukt", "starts from the pad you press") } else { t!("staat op de getekende plek", "stays where it was drawn") };
        self.toast_good(tf!(
            "'{}' op {} gezet · {start} · Ctrl+Z in de Studio zet het terug",
            "'{}' put on {} · {start} · Ctrl+Z in the Studio undoes it",
            drawing.name,
            crate::i18n::count(n, "pad", "pads")
        ));
    }

    /// Na de vraag (of als er niets te vragen was): openen, nieuw of sluiten.
    fn drawer_do(&mut self, ask: Ask) {
        match ask {
            Ask::Close => self.drawer = None,
            Ask::New => {
                let name = self.next_drawing_name();
                if let Some(d) = self.drawer.as_mut() {
                    let fresh = if d.edge_target { Drawing { follow_pad: false, fit_space: false, ..Drawing::new(name) } } else { Drawing::new_for_pad(name) };
                    d.switch_to(fresh);
                }
            }
            Ask::Open(x) => {
                if let Some(d) = self.drawer.as_mut() {
                    d.switch_to(*x);
                }
            }
        }
    }

    fn drawer_act(&mut self, act: Act) {
        let dirty = self.drawer.as_ref().is_some_and(|d| d.dirty);
        let ask = |a: &mut Self, what: Ask| {
            if dirty {
                if let Some(d) = a.drawer.as_mut() {
                    d.ask = Some(what);
                }
            } else {
                a.drawer_do(what);
            }
        };
        match act {
            Act::Save => self.drawer_save(false),
            Act::Apply => self.drawer_save(true),
            Act::Close => ask(self, Ask::Close),
            Act::New => ask(self, Ask::New),
            Act::Open(x) => ask(self, Ask::Open(Box::new(x))),
            Act::Delete(id) => self.trash_drawing(id),
            Act::Restore(id) => self.restore_drawing(id),
            Act::Duplicate(id) => {
                if let Some(copy) = self.duplicate_drawing(id) {
                    self.toast_good(tf!("'{}' gemaakt", "'{}' created", copy.name));
                    ask(self, Ask::Open(Box::new(copy)));
                }
            }
            Act::Move(id, up) => {
                if let Some(i) = self.cfg.drawings.iter().position(|x| x.id == id) {
                    let j = if up { i.checked_sub(1) } else { (i + 1 < self.cfg.drawings.len()).then_some(i + 1) };
                    if let Some(j) = j {
                        self.cfg.drawings.swap(i, j);
                    }
                }
            }
        }
    }
}

/// Kop: naam, of het bewaard is, ongedaan maken, bewaren en op de pad zetten.
fn header(ui: &mut egui::Ui, d: &mut DrawEditor, library: &[Drawing], (apply_label, apply_tip, can_apply): (&str, &str, bool), acts: &mut Vec<Act>) {
    ui.horizontal(|ui| {
        ui.label(RichText::new(icon::EDIT).size(20.0).color(theme::ACCENT()));
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            ui.label(theme::small_label(if d.edge_target { t!("Randanimatie tekenen", "Draw edge animation") } else { t!("Licht tekenen", "Draw lights") }));
            let before = d.d.name.clone();
            ui.add(egui::TextEdit::singleline(&mut d.d.name).hint_text(t!("Naam van je tekening", "Name of your drawing")).font(egui::FontId::new(16.0, theme::semibold())).desired_width(280.0));
            if d.d.name != before {
                d.dirty = true;
            }
        });
        ui.add_space(8.0);
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            ui.add_space(14.0);
            let saved = library.iter().any(|x| x.id == d.d.id);
            let (color, text) = match (d.dirty, saved) {
                (false, true) => (theme::GOOD, t!("Bewaard", "Saved")),
                (true, true) => (theme::WARN, t!("Niet bewaarde veranderingen", "Unsaved changes")),
                (_, false) => (theme::WARN, t!("Nog niet bewaard", "Not saved yet")),
            };
            theme::dot_label(ui, color, text);
            let n = d.d.frames.len();
            let secs = format!("{:.2} s", d.d.length()).replace('.', ",");
            let start = if d.d.follow_pad { t!("begint vanaf de pad", "starts from the pad") } else { t!("vaste plek", "fixed place") };
            ui.label(theme::small_label(format!("{} · {secs} · {start}", crate::i18n::count(n, t!("beeldje", "frame"), t!("beeldjes", "frames")))));
        });
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if theme::icon_button(ui, icon::CLOSE, t!("Sluiten (Esc)", "Close (Esc)")).clicked() {
                acts.push(Act::Close);
            }
            ui.add_space(10.0);
            let ok = !d.d.name.trim().is_empty();
            ui.add_enabled_ui(ok && can_apply, |ui| {
                if theme::primary_button(ui, icon::CHECK, apply_label).on_hover_text(apply_tip).on_disabled_hover_text(apply_tip).clicked() {
                    acts.push(Act::Apply);
                }
            });
            ui.add_enabled_ui(ok, |ui| {
                if theme::button(ui, icon::SAVE, t!("Bewaren", "Save")).on_hover_text(t!("Bewaren in Mijn tekeningen (Ctrl+S)", "Save to My drawings (Ctrl+S)")).clicked() {
                    acts.push(Act::Save);
                }
            });
            ui.add_space(10.0);
            ui.add_enabled_ui(!d.redo.is_empty(), |ui| {
                if theme::icon_button(ui, icon::REDO, t!("Opnieuw (Ctrl+Y)", "Redo (Ctrl+Y)")).clicked() {
                    d.redo();
                }
            });
            ui.add_enabled_ui(!d.undo.is_empty(), |ui| {
                if theme::icon_button(ui, icon::UNDO, t!("Ongedaan maken (Ctrl+Z)", "Undo (Ctrl+Z)")).clicked() {
                    d.undo();
                }
            });
        });
    });
}

/// Links: je eigen tekeningen. Klik = openen, rechtsklik = kopie, volgorde, verwijderen.
/// Verwijderde tekeningen staan onderaan, terug te zetten.
fn library_panel(ui: &mut egui::Ui, d: &DrawEditor, library: &[Drawing], trash: &[Drawing], acts: &mut Vec<Act>) {
    ui.horizontal(|ui| {
        ui.label(theme::overline(t!("Mijn tekeningen", "My drawings")));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if theme::button(ui, icon::ADD, t!("Nieuw", "New")).on_hover_text(t!("Een nieuwe, lege tekening", "A new, empty drawing")).clicked() {
                acts.push(Act::New);
            }
        });
    });
    ui.add_space(2.0);
    let open_is_new = !library.iter().any(|x| x.id == d.d.id);
    egui::ScrollArea::vertical().id_salt("drawer_library").auto_shrink([false, true]).max_height(ui.available_height() - if trash.is_empty() { 0.0 } else { 40.0 }).show(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 2.0;
        if open_is_new {
            library_row(ui, &d.d, true, t!("nog niet bewaard", "not saved yet"));
        }
        if library.is_empty() && !open_is_new {
            ui.label(theme::small_label(t!("Nog geen tekeningen bewaard.", "No drawings saved yet.")));
        }
        let n = library.len();
        for (i, x) in library.iter().enumerate() {
            let sel = x.id == d.d.id;
            let frames = x.frames.len();
            let sub = format!(
                "{} · {}",
                crate::i18n::count(frames, t!("beeldje", "frame"), t!("beeldjes", "frames")),
                if x.follow_pad { t!("vanaf de pad", "from the pad") } else { t!("vaste plek", "fixed place") }
            );
            let resp = library_row(ui, x, sel, &sub);
            let del = Rect::from_center_size(resp.rect.right_center() - Vec2::new(16.0, 0.0), Vec2::splat(24.0));
            let over_del = resp.hover_pos().is_some_and(|q| del.contains(q));
            if resp.hovered() {
                ui.painter().text(del.center(), egui::Align2::CENTER_CENTER, icon::DELETE, egui::FontId::proportional(13.0), if over_del { theme::BAD } else { theme::MUTED() });
            }
            let resp = resp.on_hover_text(if over_del {
                t!("Verwijderen (terug te zetten bij Onlangs verwijderd)", "Delete (can be restored under Recently deleted)")
            } else {
                t!("Klik = openen · rechtsklik = meer", "Click = open · right-click = more")
            });
            if resp.clicked() {
                if over_del {
                    acts.push(Act::Delete(x.id));
                } else if !sel {
                    acts.push(Act::Open(x.clone()));
                }
            }
            resp.context_menu(|ui| {
                if !sel && ui.button(theme::icon_text(icon::EDIT, t!("Openen", "Open"))).clicked() {
                    acts.push(Act::Open(x.clone()));
                    ui.close();
                }
                if ui.button(theme::icon_text(icon::COPY, t!("Kopie maken", "Duplicate"))).clicked() {
                    acts.push(Act::Duplicate(x.id));
                    ui.close();
                }
                ui.add_enabled_ui(i > 0, |ui| {
                    if ui.button(theme::icon_text(icon::UP, t!("Omhoog", "Up"))).clicked() {
                        acts.push(Act::Move(x.id, true));
                        ui.close();
                    }
                });
                ui.add_enabled_ui(i + 1 < n, |ui| {
                    if ui.button(theme::icon_text(icon::DOWN, t!("Omlaag", "Down"))).clicked() {
                        acts.push(Act::Move(x.id, false));
                        ui.close();
                    }
                });
                ui.separator();
                if ui
                    .button(theme::icon_text(icon::DELETE, t!("Verwijderen", "Delete")))
                    .on_hover_text(t!("Terug te zetten bij Onlangs verwijderd", "Can be restored under Recently deleted"))
                    .clicked()
                {
                    acts.push(Act::Delete(x.id));
                    ui.close();
                }
            });
        }
    });
    if !trash.is_empty() {
        ui.add_space(4.0);
        egui::CollapsingHeader::new(theme::small_label(tf!("Onlangs verwijderd ({})", "Recently deleted ({})", trash.len()))).id_salt("drawer_trash").default_open(false).show(ui, |ui| {
            egui::ScrollArea::vertical().id_salt("drawer_trash_list").max_height(180.0).show(ui, |ui| {
                for x in trash {
                    ui.horizontal(|ui| {
                        let (r, _) = ui.allocate_exact_size(Vec2::splat(24.0), Sense::hover());
                        if let Some(f) = x.frames.iter().find(|f| !f.is_empty()).or(x.frames.first()) {
                            paint_frame(ui.painter(), r.shrink(1.0), f, 0.5, x.has_edge());
                        }
                        ui.label(RichText::new(&x.name).size(12.5));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.small_button(t!("Terugzetten", "Restore")).clicked() {
                                acts.push(Act::Restore(x.id));
                            }
                        });
                    });
                }
            });
        });
    }
}

/// Eén tekening in de lijst: voorbeeld (met randknoppen als ze die gebruikt), naam en wat erbij.
fn library_row(ui: &mut egui::Ui, x: &Drawing, sel: bool, sub: &str) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 50.0), Sense::click());
    let p = ui.painter();
    if sel || resp.hovered() {
        p.rect_filled(rect, CornerRadius::same(10), if sel { theme::PRESSED() } else { theme::HOVER() });
    }
    let pr = Rect::from_min_size(rect.min + Vec2::new(6.0, 6.0), Vec2::splat(38.0));
    if let Some(f) = x.frames.iter().find(|f| !f.is_empty()).or(x.frames.first()) {
        paint_frame(p, pr, f, 1.0, x.has_edge());
    }
    let text = Rect::from_min_max(egui::pos2(rect.left() + 52.0, rect.top()), egui::pos2(rect.right() - 30.0, rect.bottom()));
    let p = p.with_clip_rect(text);
    let name = if x.name.trim().is_empty() { t!("Naamloos", "Untitled") } else { x.name.as_str() };
    p.text(egui::pos2(text.left(), rect.center().y - 8.0), egui::Align2::LEFT_CENTER, name, egui::FontId::new(13.0, theme::semibold()), theme::TEXT());
    p.text(egui::pos2(text.left(), rect.center().y + 9.0), egui::Align2::LEFT_CENTER, sub, egui::FontId::proportional(11.0), theme::MUTED());
    resp
}

/// Gereedschap boven het canvas. Startpunt alleen bij een tekening die vanaf de pad begint.
fn tool_row(ui: &mut egui::Ui, d: &mut DrawEditor) {
    let tools: Vec<Tool> = Tool::ALL.into_iter().filter(|t| *t != Tool::Anchor || d.d.follow_pad).collect();
    let names: Vec<&str> = tools.iter().map(|t| t.name()).collect();
    let tips: Vec<&str> = tools.iter().map(|t| t.tip()).collect();
    let cur = tools.iter().position(|t| *t == d.tool).unwrap_or(0);
    if let Some(i) = theme::segmented(ui, &names, cur, &tips) {
        d.tool = tools[i];
    }
}

/// Onder het canvas: afspelen, bladeren door de beeldjes en er een bij maken.
fn nav_row(ui: &mut egui::Ui, d: &mut DrawEditor, now: f64) {
    let n = d.d.frames.len();
    ui.horizontal(|ui| {
        let playing = d.playing.is_some();
        if theme::button(ui, if playing { icon::PAUSE } else { icon::PLAY }, if playing { t!("Stoppen", "Stop") } else { t!("Afspelen", "Play") }).on_hover_text(t!("Spatie", "Space")).clicked() {
            d.playing = if playing { None } else { Some(now) };
        }
        ui.add_space(6.0);
        ui.add_enabled_ui(d.frame > 0, |ui| {
            if theme::icon_button(ui, icon::PREV, t!("Vorig beeldje (←)", "Previous frame (←)")).clicked() {
                d.frame -= 1;
                d.picked.clear();
                d.playing = None;
                d.scroll_to_frame = true;
            }
        });
        let shown = if d.playing.is_some() { d.shown(now).0 } else { d.frame };
        ui.label(theme::strong(tf!("Beeldje {} van {n}", "Frame {} of {n}", shown + 1)));
        ui.add_enabled_ui(d.frame + 1 < n, |ui| {
            if theme::icon_button(ui, icon::NEXT, t!("Volgend beeldje (→)", "Next frame (→)")).clicked() {
                d.frame += 1;
                d.picked.clear();
                d.playing = None;
                d.scroll_to_frame = true;
            }
        });
    });
}

/// Kleur kiezen: één kleur, een verloop met een eigen kleurenlijst, of de regenboog, met een
/// richting over de hele Launchpad. Het voorbeeld laat zien hoe het penseel op elke plek kleurt.
fn color_panel(ui: &mut egui::Ui, d: &mut DrawEditor, recent: &[Rgb]) {
    let names = Paint::ALL.map(Paint::name);
    if let Some(i) = theme::segmented(ui, &names, Paint::ALL.iter().position(|p| *p == d.paint).unwrap_or(0), &[]) {
        d.paint = Paint::ALL[i];
    }
    ui.add_space(4.0);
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
            ui.label(theme::small_label(t!("Richting", "Direction")));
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
        egui::CollapsingHeader::new(theme::small_label(t!("Kleuren van het verloop", "Gradient colours"))).id_salt("drawer_stops").default_open(true).show(ui, |ui| {
            super::designer::color_list_editor(ui, &mut d.stops, &mut d.hard, recent);
        });
    }
    ui.label(theme::small_label(t!(
        "Penseel, Vullen en Alles kleur gebruiken deze kleuren: elke pad krijgt de kleur van zijn plek.",
        "Brush, Fill and Colour all use these colours: every pad gets the colour of its place."
    )));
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
            p.rect_filled(rr, CornerRadius::same(6), fill);
            if hover == Some((c, r)) && d.playing.is_none() {
                p.rect_stroke(rr, CornerRadius::same(6), Stroke::new(2.0, Color32::from_white_alpha(160)), egui::StrokeKind::Inside);
            }
        }
    }
    if d.d.follow_pad && (d.d.has_light() || d.anchor_manual) {
        // Startpunt: deze plek komt op de pad die je indrukt.
        let (ac, ar) = d.d.anchor;
        let o = inner.min + Vec2::new((ac as f32 + 0.5) * cell, (ar as f32 + 1.5) * cell);
        p.circle_stroke(o, cell * 0.36, Stroke::new(2.5, Color32::from_black_alpha(140)));
        p.circle_stroke(o, cell * 0.36, Stroke::new(1.5, Color32::WHITE));
        p.circle_filled(o, 3.5, Color32::WHITE);
    }
    if d.d.follow_pad && !d.d.has_light() && !d.anchor_manual && d.playing.is_none() {
        let msg = t!("Waar je begint met tekenen, is het startpunt", "Where you begin drawing is the start point");
        // Op een donker plaatje, zodat de tekst over de pads heen leesbaar is.
        let text = p.layout_no_wrap(msg.to_owned(), egui::FontId::proportional(12.5), Color32::from_white_alpha(210));
        let at = Rect::from_center_size(egui::pos2(inner.left() + 4.0 * cell, inner.top() + 5.0 * cell), text.size());
        p.rect_filled(at.expand2(Vec2::new(12.0, 7.0)), CornerRadius::same(theme::PILL), Color32::from_black_alpha(215));
        p.galley(at.min, text, Color32::WHITE);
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
    let mut add = None;
    ui.horizontal(|ui| {
        ui.set_min_height(theme::CONTROL_H);
        ui.label(theme::overline(t!("Beeldjes", "Frames")));
        theme::info(
            ui,
            t!(
                "Klik om een beeldje te kiezen. Ctrl+klik = er een bij kiezen, Shift+klik = alles ertussen. ← en → bladeren, N = kopie erbij, Shift+N = leeg beeldje erbij, Spatie = afspelen.",
                "Click to select a frame. Ctrl+click = add one, Shift+click = everything in between. ← and → step through, N = add a copy, Shift+N = add an empty frame, Space = play."
            ),
        );
        ui.add_space(12.0);
        theme::toggle(ui, &mut d.onion).on_hover_text(t!("Het vorige beeldje zwak laten zien tijdens het tekenen", "Show the previous frame faintly while you draw"));
        ui.label(theme::small_label(t!("Vorige doorschijnend", "Onion skin")));
        ui.add_space(8.0);
        theme::toggle(ui, &mut d.on_device).on_hover_text(t!("Laat de tekening op je Launchpad zien; een druk op een pad tekent mee", "Shows the drawing on your Launchpad; pressing a pad draws too"));
        ui.label(theme::small_label(t!("Op Launchpad", "On Launchpad")));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let n = d.chosen().len();
            ui.spacing_mut().item_spacing.x = 6.0;
            ui.add_enabled_ui(d.d.frames.len() < MAX_FRAMES, |ui| {
                let tip = t!("Kopie van dit beeldje erbij, om verder te tekenen (N)", "Add a copy of this frame, to draw further (N)");
                if theme::button(ui, icon::COPY, t!("Kopie", "Copy")).on_hover_text(tip).clicked() {
                    add = Some(true);
                }
                let tip = t!("Leeg beeldje erbij, zonder kopie (Shift+N)", "Add an empty frame, without a copy (Shift+N)");
                if theme::button(ui, icon::ADD, t!("Leeg beeldje", "Empty frame")).on_hover_text(tip).clicked() {
                    add = Some(false);
                }
            });
            if theme::icon_button(ui, icon::DELETE, t!("Dit beeldje weghalen (of alle gekozen beeldjes)", "Remove this frame (or all selected frames)")).clicked() {
                d.delete_frame();
                d.playing = None;
            }
            if n > 1 && theme::pill(ui, t!("Alleen dit", "Only this"), false).on_hover_text(t!("Alleen het huidige beeldje gekozen", "Select only the current frame")).clicked() {
                d.picked.clear();
            }
            if theme::pill(ui, t!("Alles kiezen", "Select all"), false)
                .on_hover_text(t!("Alle beeldjes kiezen, bijvoorbeeld om hun duur samen te veranderen", "Select every frame, for example to change their length together"))
                .clicked()
            {
                d.choose_all();
            }
            if n > 1 {
                ui.label(theme::small_label(tf!("{n} gekozen", "{n} selected")));
            }
        });
    });
    let playing_i = d.playing.map(|_| d.shown(now).0);
    let chosen = d.chosen();
    let edges = d.d.has_edge();
    let (ctrl, shift) = ui.input(|i| (i.modifiers.command, i.modifiers.shift));
    let mut clicked = None;
    // De schuifbalk krijgt een eigen strookje onder de beeldjes, zodat hij de onderschriften niet
    // bedekt.
    const TILE: Vec2 = Vec2::new(66.0, 84.0);
    const BAR: f32 = 10.0;
    let (strip_rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), TILE.y + BAR), Sense::hover());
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
                        paint_frame(p, Rect::from_min_size(rect.min + Vec2::new(5.0, 5.0), Vec2::splat(56.0)), &d.d.frames[i], 1.0, edges);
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

/// Tabblad Beeldje: duur, het beeldje zelf, bewerken en snel maken.
fn frame_tools(ui: &mut egui::Ui, d: &mut DrawEditor) {
    let n = d.chosen().len();
    ui.label(theme::overline(&if n > 1 { tf!("{n} gekozen beeldjes", "{n} selected frames") } else { tf!("Beeldje {}", "Frame {}", d.frame + 1) }));
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = Vec2::new(4.0, 4.0);
        if theme::icon_button(ui, icon::PREV, t!("Beeldje naar links schuiven", "Move frame left")).clicked() {
            d.move_frame(false);
        }
        if theme::icon_button(ui, icon::NEXT, t!("Beeldje naar rechts schuiven", "Move frame right")).clicked() {
            d.move_frame(true);
        }
        if theme::button(ui, icon::COPY, t!("Kopiëren", "Copy")).on_hover_text(t!("Dit beeldje onthouden om ergens anders te plakken", "Remember this frame to paste it somewhere else")).clicked() {
            d.clip = Some(d.cur().clone());
        }
        ui.add_enabled_ui(d.clip.is_some(), |ui| {
            if theme::button(ui, icon::PASTE, t!("Plakken", "Paste"))
                .on_hover_text(t!("Het gekopieerde beeldje over dit beeldje zetten (de duur blijft)", "Put the copied frame over this one (the length stays)"))
                .clicked()
                && let Some(c) = d.clip.clone()
            {
                d.snapshot();
                let ms = d.cur().ms;
                *d.cur_mut() = DrawFrame { ms, ..c };
            }
        });
        if theme::button(ui, icon::DELETE, t!("Weghalen", "Remove"))
            .on_hover_text(t!("Dit beeldje weghalen (of alle gekozen beeldjes) · Ctrl+Z zet het terug", "Remove this frame (or all selected frames) · Ctrl+Z undoes it"))
            .clicked()
        {
            d.delete_frame();
        }
    });
    ui.add_space(8.0);
    ui.label(theme::overline(t!("Duur", "Length")));
    ui.horizontal(|ui| {
        let n = d.chosen().len();
        ui.label(theme::small_label(if n > 1 { tf!("Duur van de {n} gekozen beeldjes", "Length of the {n} selected frames") } else { t!("Duur van dit beeldje", "Length of this frame").to_string() }));
        // Vrij in te tikken: elk getal van 1 ms tot een uur (klik en typ, of sleep).
        let mut ms = d.cur().ms;
        let dv = egui::DragValue::new(&mut ms).range(EDIT_MIN_FRAME_MS..=EDIT_MAX_FRAME_MS).speed(1.0).suffix(" ms");
        if ui.add_sized(Vec2::new(90.0, 24.0), dv).on_hover_text(t!("Klik en typ een getal (1 ms of meer), of sleep", "Click and type a number (1 ms or more), or drag")).changed() {
            d.set_chosen_ms(ms);
        }
        if theme::pill(ui, t!("Voor alle beeldjes", "For all frames"), false).on_hover_text(t!("Elk beeldje krijgt deze duur", "Every frame gets this length")).clicked() {
            d.snapshot();
            let ms = d.cur().ms;
            for f in &mut d.d.frames {
                f.ms = ms;
            }
        }
    });
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = Vec2::new(4.0, 4.0);
        for (label, ms) in [(t!("Snel", "Fast"), 60), (t!("Normaal", "Normal"), 150), (t!("Rustig", "Calm"), 400), ("1 s", 1000)] {
            if theme::pill(ui, label, d.cur().ms == ms).clicked() {
                d.set_chosen_ms(ms);
            }
        }
    });
    ui.add_space(8.0);
    ui.label(theme::overline(t!("Bewerken", "Edit")));
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = Vec2::new(4.0, 4.0);
        let mut edit = |ui: &mut egui::Ui, label: &str, tip: &str, f: &dyn Fn(&mut DrawFrame)| {
            if theme::pill(ui, label, false).on_hover_text(tip).clicked() {
                d.snapshot();
                f(d.cur_mut());
            }
        };
        edit(ui, "↑", t!("Alles een pad omhoog", "Move everything one pad up"), &|f| f.shift(0, -1));
        edit(ui, "↓", t!("Alles een pad omlaag", "Move everything one pad down"), &|f| f.shift(0, 1));
        edit(ui, "←", t!("Alles een pad naar links", "Move everything one pad left"), &|f| f.shift(-1, 0));
        edit(ui, "→", t!("Alles een pad naar rechts", "Move everything one pad right"), &|f| f.shift(1, 0));
        edit(ui, t!("Spiegel ↔", "Mirror ↔"), t!("Links en rechts omwisselen", "Swap left and right"), &|f| f.mirror(true));
        edit(ui, t!("Spiegel ↕", "Mirror ↕"), t!("Boven en onder omwisselen", "Swap top and bottom"), &|f| f.mirror(false));
        edit(ui, t!("Draai", "Rotate"), t!("Een kwartslag met de klok mee", "A quarter turn clockwise"), &|f| f.rotate());
        edit(ui, t!("Wissen", "Clear"), t!("Alle pads van dit beeldje uit", "Turn off every pad in this frame"), &|f| *f = DrawFrame { ms: f.ms, ..Default::default() });
        let edge_target = d.edge_target;
        if theme::pill(ui, t!("Alles kleur", "Colour all"), false)
            .on_hover_text(if edge_target {
                t!("De hele rand van dit beeldje in de gekozen kleur, verloop of regenboog", "The whole edge of this frame in the chosen colour, gradient or rainbow")
            } else {
                t!("Alle pads van dit beeldje in de gekozen kleur, verloop of regenboog", "Every pad of this frame in the chosen colour, gradient or rainbow")
            })
            .clicked()
        {
            d.snapshot();
            // Een randanimatie: alleen de rand; anders alleen de 8×8.
            d.paint_cells(|_| true, !edge_target, edge_target);
        }
        if theme::pill(ui, t!("Kleur vervangen", "Replace colour"), false)
            .on_hover_text(t!(
                "Elke aan-pad (ook op de rand) in dit beeldje krijgt de gekozen kleur, verloop of regenboog",
                "Every lit pad (also on the edge) in this frame gets the chosen colour, gradient or rainbow"
            ))
            .clicked()
        {
            d.snapshot();
            d.paint_cells(|x| !x.is_off(), true, true);
        }
    });
    ui.add_space(8.0);
    ui.label(theme::overline(t!("Kleur over alle beeldjes", "Colour across all frames")));
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = Vec2::new(4.0, 4.0);
        if theme::pill(ui, t!("Regenboog door de tijd", "Rainbow over time"), false)
            .on_hover_text(t!("Elk beeldje een volgende kleur van de regenboog; helderheid blijft zoals getekend", "Every frame gets the next colour of the rainbow; brightness stays as drawn"))
            .clicked()
        {
            d.snapshot();
            let n = d.d.frames.len().max(1) as f32;
            for (k, f) in d.d.frames.iter_mut().enumerate() {
                recolor_frame(f, Rgb::hsv(k as f32 / n, 1.0, 1.0));
            }
        }
        if theme::pill(ui, t!("Verloop door de tijd", "Gradient over time"), false)
            .on_hover_text(t!(
                "Elk beeldje een volgende kleur uit 'Kleuren van het verloop'; helderheid blijft zoals getekend",
                "Every frame gets the next colour from 'Gradient colours'; brightness stays as drawn"
            ))
            .clicked()
        {
            d.snapshot();
            let n = d.d.frames.len();
            let (stops, hard) = (d.stops, d.hard);
            for (k, f) in d.d.frames.iter_mut().enumerate() {
                let u = if n > 1 { k as f32 / (n - 1) as f32 } else { 0.0 };
                recolor_frame(f, stops.sample(u, hard));
            }
        }
        if theme::pill(ui, t!("Regenboog laten draaien", "Rotating rainbow"), false)
            .on_hover_text(t!(
                "Elke aan-pad krijgt de kleur van zijn plek (regenboog in de gekozen richting), en die schuift per beeldje verder",
                "Every lit pad gets the colour of its place (rainbow in the chosen direction), which moves on with every frame"
            ))
            .clicked()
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
    ui.add_space(8.0);
    ui.label(theme::overline(t!("Snel maken", "Quick moves")));
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = Vec2::new(4.0, 4.0);
        let n = d.d.frames.len();
        let can = n < MAX_FRAMES;
        ui.add_enabled_ui(can, |ui| {
            for (label, tip, dx, dy) in [
                (t!("Laat lopen →", "Slide →"), t!("Zeven kopieën die steeds een pad naar rechts schuiven", "Seven copies that each move one pad to the right"), 1, 0),
                (t!("Laat vallen ↓", "Drop ↓"), t!("Zeven kopieën die steeds een pad zakken", "Seven copies that each move one pad down"), 0, 1),
                (t!("Laat stijgen ↑", "Rise ↑"), t!("Zeven kopieën die steeds een pad stijgen", "Seven copies that each move one pad up"), 0, -1),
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
            if theme::pill(ui, t!("Uitdoven", "Fade out"), false).on_hover_text(t!("Vier kopieën die steeds donkerder worden", "Four copies that get darker each time")).clicked() {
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
            if theme::pill(ui, t!("Heen en terug", "Back and forth"), false).on_hover_text(t!("Alle beeldjes nog eens achterstevoren erachter", "Add all frames again in reverse order")).clicked()
                && n > 1
            {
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
            if theme::pill(ui, t!("Uit effect van de pad", "From the pad's effect"), false)
                .on_hover_text(t!(
                    "Het lichteffect van de gekozen pad omzetten naar beeldjes (50 ms per beeldje), om daarna zelf aan te passen. Vervangt alle beeldjes.",
                    "Turn the light effect of the selected pad into frames (50 ms per frame), to change yourself afterwards. Replaces all frames."
                ))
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

/// Tabblad Tekening: waar het licht begint, het startpunt en zacht overlopen.
fn drawing_options(ui: &mut egui::Ui, d: &mut DrawEditor, edge_target: bool) {
    if !edge_target {
        ui.label(theme::overline(t!("Waar begint het licht?", "Where do the lights start?")));
        let cur = usize::from(!d.d.follow_pad);
        if let Some(i) = theme::segmented(
            ui,
            &[t!("Vanaf de pad die je indrukt", "From the pad you press"), t!("Altijd op dezelfde plek", "Always in the same place")],
            cur,
            &[
                t!(
                    "Net als de presets: het startpunt komt op de pad die je indrukt, en het licht loopt vanaf daar",
                    "Like the presets: the start point lands on the pad you press, and the light runs from there"
                ),
                t!("Het licht staat altijd precies waar je het getekend hebt, welke pad je ook indrukt", "The light is always exactly where you drew it, whichever pad you press"),
            ],
        ) {
            d.set_follow(i == 0);
        }
        ui.add_space(4.0);
        if d.d.follow_pad {
            let start = cell_name(d.d.anchor);
            ui.label(theme::small_label(tf!(
                "Startpunt: {start} (de witte cirkel). Die plek komt op de pad die je indrukt en de hele tekening, ook de randknoppen, schuift mee. Wat buiten de Launchpad valt, zie je niet.", "Start point: {start} (the white circle). That spot lands on the pad you press and the whole drawing, edge buttons included, moves along. You don't see what falls outside the Launchpad."
            )));
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = Vec2::new(4.0, 4.0);
                if theme::pill(ui, t!("Startpunt kiezen", "Choose start point"), d.tool == Tool::Anchor)
                    .on_hover_text(t!("Klik daarna op het canvas op de pad of randknop waar het licht begint (A)", "Then click the pad or edge button on the canvas where the light starts (A)"))
                    .clicked()
                {
                    d.tool = Tool::Anchor;
                }
                ui.add_enabled_ui(d.d.has_light(), |ui| {
                    if theme::pill(ui, t!("Automatisch", "Automatic"), false)
                        .on_hover_text(t!("Het midden van het eerste beeldje waar iets brandt", "The centre of the first frame with something lit"))
                        .clicked()
                        && let Some(a) = d.d.guess_anchor()
                        && a != d.d.anchor
                    {
                        d.snapshot();
                        d.d.anchor = a;
                        d.anchor_manual = true;
                    }
                });
            });
            let mut fit = d.d.fit_space;
            theme::row(ui, t!("Omdraaien als er geen ruimte is", "Turn around if there is no room"), |ui| {
                if theme::toggle(ui, &mut fit).changed() {
                    d.snapshot();
                    d.d.fit_space = fit;
                }
            });
            ui.label(theme::small_label(if d.d.fit_space {
                t!("Aan: valt het licht aan een kant over de rand, dan loopt het de andere kant op (gespiegeld).", "On: if the light falls off one side, it runs the other way (mirrored).")
            } else {
                t!("Uit: het licht loopt altijd de kant op die je getekend hebt.", "Off: the light always runs the way you drew it.")
            }));
            ui.add_space(6.0);
            start_preview(ui, d);
        } else {
            ui.label(theme::small_label(t!(
                "Handig voor een vast plaatje, zoals een hart in het midden of een rand die oplicht. Alles, ook de knoppen boven en rechts en het logo, blijft waar je het getekend hebt.",
                "Handy for a fixed picture, such as a heart in the middle or an edge that lights up. Everything, including the buttons at the top and right and the logo, stays where you drew it."
            )));
        }
        ui.add_space(10.0);
    }
    ui.label(theme::overline(t!("Afspelen", "Play")));
    let mut smooth = d.d.smooth;
    theme::row(ui, t!("Zacht overlopen naar het volgende beeldje", "Blend softly into the next frame"), |ui| {
        if theme::toggle(ui, &mut smooth).changed() {
            d.snapshot();
            d.d.smooth = smooth;
        }
    });
    ui.add_space(6.0);
    ui.label(theme::small_label(t!(
        "Herhalen, blijven (zolang je vasthoudt of tot de volgende), helderheid en kleurenpalet stel je daarna in de Studio in, bij de laag van de pad.",
        "Repeat, staying on (while you hold or until the next), brightness and colour palette are set afterwards in the Studio, on the pad's layer."
    )));
}

/// Naam van een plek op het canvas: een pad ("D8"), een randknop of het logo.
fn cell_name((c, r): (i8, i8)) -> String {
    match (c, r) {
        (8, -1) => t!("het logo", "the logo").into(),
        (0..=7, -1) => tf!("bovenknop {}", "top button {}", c + 1),
        (8, 0..=7) => tf!("rechterknop {}", "right button {}", r + 1),
        _ => format!("pad {}", super::pad_view::pad_name(Pad::grid(c.clamp(0, 7) as u8, r.clamp(0, 7) as u8))),
    }
}

/// Klein voorbeeld: klik op een pad en zie waar de tekening dan komt (het volste beeldje).
fn start_preview(ui: &mut egui::Ui, d: &DrawEditor) {
    let id = ui.scope_id().with("drawer_try_pad");
    let mut at: (u8, u8) = ui.data(|m| m.get_temp(id)).unwrap_or((5, 2));
    ui.horizontal(|ui| {
        let (rect, resp) = ui.allocate_exact_size(Vec2::splat(160.0), Sense::click());
        let cell = rect.width() / 9.0;
        if resp.clicked()
            && let Some(q) = resp.interact_pointer_pos()
        {
            at = (((q.x - rect.left()) / cell).clamp(0.0, 7.0) as u8, ((q.y - rect.top()) / cell - 1.0).clamp(0.0, 7.0) as u8);
            ui.data_mut(|m| m.insert_temp(id, at));
        }
        // Het beeldje met de meeste lichten, op het moment dat het begint.
        let (mut best, mut t, mut acc) = ((0usize, 0usize), 0.0, 0.0);
        for f in &d.d.frames {
            let lit = f.cells.iter().chain(&f.edge).filter(|c| !c.is_off()).count();
            if lit >= best.0 {
                best = (lit, 0);
                t = acc;
            }
            acc += f.duration();
        }
        let origin = (f32::from(at.0), f32::from(at.1));
        let flip = d.d.flip_for(origin);
        let mut f = DrawFrame::default();
        for r in -1..8 {
            for c in 0..9 {
                f.set_at(c, r, d.d.color_flipped(c as f32, r as f32, t + 1e-4, origin, flip));
            }
        }
        let p = ui.painter();
        paint_frame(p, rect, &f, 2.0, true);
        let pr = Rect::from_min_size(rect.min + Vec2::new(f32::from(at.0) * cell, (f32::from(at.1) + 1.0) * cell), Vec2::splat(cell)).shrink(0.5);
        p.rect_stroke(pr, CornerRadius::same(3), Stroke::new(2.0, Color32::WHITE), egui::StrokeKind::Inside);
        ui.vertical(|ui| {
            ui.label(theme::small_label(t!("Probeer het", "Try it")));
            ui.label(theme::small_label(tf!("Gedrukt op pad {}:", "Pressed on pad {}:", super::pad_view::pad_name(Pad::grid(at.0, at.1)))));
            ui.label(theme::small_label(t!("zo komt je tekening te staan. Klik op een andere pad om het te zien.", "this is where your drawing lands. Click another pad to see it there.")));
        });
    });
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
    fn a_line_started_on_an_edge_button_starts_there() {
        let mut e = DrawEditor::new(Drawing::new_for_pad("van boven"), vec![], 0, None);
        e.color = Rgb::RED;
        // Op bovenknop 4 beginnen en naar beneden slepen.
        e.stroke_to(3, -1, false);
        e.stroke_to(3, 2, false);
        e.end_stroke();
        assert_eq!(e.d.anchor, (3, -1), "de randknop is het startpunt");
        assert_eq!(e.cur().get(3, 1), Rgb::RED);
        assert_eq!(cell_name(e.d.anchor), "bovenknop 4");
        // Gedrukt op (6, 3): de lijn loopt van die pad naar beneden, niets erboven.
        let d = &e.d;
        assert!(!d.color(6.0, 3.0, 0.0, (6.0, 3.0)).is_off());
        assert!(!d.color(6.0, 6.0, 0.0, (6.0, 3.0)).is_off());
        assert!(d.color(6.0, 2.0, 0.0, (6.0, 3.0)).is_off());
        assert!(d.color(3.0, -1.0, 0.0, (6.0, 3.0)).is_off(), "de randknop blijft niet achter");
        // Met Startpunt kiezen kan het ook het logo of een rechterknop zijn.
        e.tool = Tool::Anchor;
        e.apply_tool(8, 2, false);
        assert_eq!(e.d.anchor, (8, 2));
        assert_eq!(cell_name(e.d.anchor), "rechterknop 3");
    }

    #[test]
    fn the_first_painted_pad_becomes_the_start_point() {
        let mut e = DrawEditor::new(Drawing::new_for_pad("lijn"), vec![], 0, None);
        e.color = Rgb::RED;
        // Een lijn van onder naar boven slepen: de onderste pad is het startpunt.
        e.stroke_to(3, 7, false);
        e.stroke_to(3, 4, false);
        e.end_stroke();
        assert_eq!(e.d.anchor, (3, 7));
        assert_eq!(e.cur().get(3, 5), Rgb::RED, "ook de pads ertussen");
        e.apply_tool(0, 0, false);
        e.end_stroke();
        assert_eq!(e.d.anchor, (3, 7), "verder tekenen verplaatst het startpunt niet");
        // Een leeg beeldje erbij, zonder kopie.
        e.add_frame(false);
        assert!(e.cur().is_empty());
        assert_eq!((e.d.frames.len(), e.frame), (2, 1));
        // De rand kan ook in een tekening die vanaf de pad begint.
        e.apply_tool(8, -1, false);
        e.end_stroke();
        assert!(e.d.has_edge());
        // Zelf gekozen startpunt blijft.
        e.tool = Tool::Anchor;
        e.apply_tool(3, 4, false);
        assert_eq!(e.d.anchor, (3, 4));
        assert!(e.anchor_manual);
    }

    #[test]
    fn switching_an_old_drawing_to_start_from_the_pad_picks_a_start_point() {
        let mut d = Drawing::new("vast");
        d.frames[0].set(6, 1, Rgb::BLUE);
        d.fit_space = true;
        let mut e = DrawEditor::new(d, vec![], 0, None);
        e.set_follow(true);
        assert!(e.d.follow_pad && !e.d.fit_space, "vanaf de pad, zonder omdraaien");
        assert_eq!(e.d.anchor, (6, 1), "het ankerpunt in het midden brandde niet: de getekende pad wordt het startpunt");
        e.undo();
        assert!(!e.d.follow_pad, "in één stap terug");
        // Een andere tekening openen begint met een schone lei.
        let mut other = Drawing::new_for_pad("ander");
        other.frames[0].set(1, 1, Rgb::GREEN);
        e.dirty = true;
        e.switch_to(other);
        assert!(!e.dirty && e.undo.is_empty() && e.anchor_manual);
        assert_eq!(e.d.name, "ander");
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
