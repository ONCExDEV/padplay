//! De tijdlijn van de Looper: sporen onder elkaar, met stukjes die je sleept, knipt en inkort.

use super::deck::{self, letter_button, paint_wave};
use super::shell::Dragged;
use super::theme::{self, icon};
use super::{App, library};
use crate::audio::instruments::Sound;
use crate::mix::{self, BAR, Clip, Content, Pattern, Session, Tempo};
use eframe::egui::{self, Align2, Color32, CornerRadius, CursorIcon, FontId, Key, Modifiers, Pos2, Rect, Sense, Stroke, StrokeKind, Vec2, pos2};

const HEAD: f32 = 188.0;
const RULER: f32 = 26.0;
const LANE: f32 = 64.0;
/// Balkje met de naam bovenin een clip.
const TITLE: f32 = 16.0;
const ZOOM: std::ops::RangeInclusive<f32> = 1.5..=240.0;

/// Waarop clips vastklikken: (naam, tellen; 0 = vrij).
pub const SNAPS: [f64; 5] = [4.0, 1.0, 0.5, 0.25, 0.0];

pub fn snap_name(i: usize) -> &'static str {
    [t!("Maat", "Bar"), t!("Tel", "Beat"), t!("1/2 tel", "1/2 beat"), t!("1/4 tel", "1/4 beat"), t!("Vrij", "Free")][i]
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Grip {
    Body,
    Left,
    Right,
    FadeIn,
    FadeOut,
}

enum Drag {
    /// Vanaf hoe het was: zo maakt een clip onderweg nergens blijvend iets kapot.
    Clip {
        grip: Grip,
        id: u32,
        beat: f64,
        lane: usize,
        base: Box<Session>,
    },
    Band {
        from: (f64, f32),
    },
    Region {
        from: f64,
    },
}

pub struct TimelineState {
    pub sel: Vec<u32>,
    /// Plek van de speelkop (tellen).
    pub cursor: f64,
    pub looping: bool,
    pub snap: usize,
    /// Punten per tel.
    px: f32,
    /// Eerste tel in beeld en hoeveel de sporen omhoog geschoven zijn.
    x: f64,
    y: f32,
    drag: Option<Drag>,
    /// Waar rechts geklikt is.
    menu: Option<(Option<u32>, usize, f64)>,
    clipboard: Vec<(usize, Clip)>,
    /// Bij het volgende beeldje alles in beeld.
    pub fit: bool,
}

impl Default for TimelineState {
    fn default() -> Self {
        Self { sel: Vec::new(), cursor: 0.0, looping: false, snap: 1, px: 22.0, x: 0.0, y: 0.0, drag: None, menu: None, clipboard: Vec::new(), fit: false }
    }
}

impl TimelineState {
    fn grid(&self) -> f64 {
        SNAPS[self.snap.min(SNAPS.len() - 1)]
    }

    fn snapped(&self, beat: f64, free: bool) -> f64 {
        let g = self.grid();
        if g <= 0.0 || free { beat } else { (beat / g).round() * g }
    }

    fn zoom(&mut self, by: f32, around: f64) {
        let old = self.px;
        self.px = (self.px * by).clamp(*ZOOM.start(), *ZOOM.end());
        self.x = (around - (around - self.x) * f64::from(old / self.px)).max(0.0);
    }

    pub fn dragging(&self) -> bool {
        self.drag.is_some()
    }
}

/// Hoeveel een clip moet schuiven om vast te klikken: met zijn begin, of met zijn einde als dat dichter
/// bij een streep ligt.
fn snap_move(c: &Clip, by: f64, grid: f64) -> f64 {
    if grid <= 0.0 {
        return by;
    }
    let near = |x: f64| (x / grid).round() * grid - x;
    let (a, b) = (near(c.start + by), near(c.end() + by));
    by + if a.abs() <= b.abs() + 1e-9 { a } else { b }
}

/// Een clip inkorten of uitrekken, links of rechts, tot op `beat`.
fn trim(c: &mut Clip, grip: Grip, beat: f64) {
    const MIN: f64 = 0.125;
    match grip {
        Grip::Left => {
            let mut by = (beat - c.start).min(c.len - MIN).max(-c.start);
            // Geluid zonder herhaling begint niet eerder dan het bestand zelf.
            if c.period() <= 0.0 && matches!(&c.content, Content::Audio(a) if a.tempo == Tempo::Free) {
                by = by.max(-c.offset);
            }
            c.start += by;
            c.len -= by;
            c.offset += by;
        }
        Grip::Right => c.len = (beat - c.start).max(MIN),
        Grip::FadeIn => c.fade_in = (beat - c.start).clamp(0.0, (c.len - c.fade_out).max(0.0)),
        Grip::FadeOut => c.fade_out = (c.end() - beat).clamp(0.0, (c.len - c.fade_in).max(0.0)),
        Grip::Body => {}
    }
    c.fade_in = c.fade_in.min(c.len);
    c.fade_out = c.fade_out.min(c.len - c.fade_in);
}

/// Afstand tussen genummerde maten, zodat de cijfers niet over elkaar vallen.
fn ruler_step(px: f32) -> f64 {
    let mut step = BAR;
    while step as f32 * px < 44.0 {
        step *= 2.0;
    }
    step
}

/// Noten als streepjes. `x` zet tellen om in een plek op het scherm.
pub fn paint_notes(p: &egui::Painter, rect: Rect, pat: &Pattern, color: Color32, x: impl Fn(f64) -> f32) {
    let (Some(lo), Some(hi)) = (pat.notes.iter().map(|n| n.key).min(), pat.notes.iter().map(|n| n.key).max()) else { return };
    let rows = f32::from(hi - lo + 1).max(6.0);
    let h = (rect.height() / rows).clamp(1.5, 5.0);
    let spread = f32::from(hi - lo).max(1.0);
    for n in &pat.notes {
        let t = f32::from(hi - n.key) / spread;
        let y = if hi == lo { rect.center().y - h / 2.0 } else { rect.top() + t * (rect.height() - h) };
        let (a, b) = (x(n.at), x(n.at + n.len));
        if b < rect.left() || a > rect.right() {
            continue;
        }
        let r = Rect::from_min_max(pos2(a.max(rect.left()), y), pos2((b - 1.0).max(a + 1.5).min(rect.right()), y + h));
        p.rect_filled(r, CornerRadius::same(1), color.gamma_multiply(0.45 + 0.55 * f32::from(n.vel) / 127.0));
    }
}

impl App {
    pub(super) fn timeline_view(&mut self, ui: &mut egui::Ui) {
        let all = ui.available_rect_before_wrap();
        ui.allocate_rect(all, Sense::hover());
        let bar = Rect::from_min_max(pos2(all.left(), all.bottom() - 40.0), all.max);
        let area = Rect::from_min_max(all.min, pos2(all.right(), bar.top() - 10.0));
        let body = Rect::from_min_max(pos2(area.left() + HEAD, area.top() + RULER), area.max);
        let ruler = Rect::from_min_max(pos2(body.left(), area.top()), pos2(body.right(), body.top()));
        self.timeline_scroll(ui, area, body);
        let p = ui.painter_at(area);
        p.rect_filled(area, CornerRadius::same(theme::CARD_RADIUS), theme::PANEL());
        self.timeline_grid(ui, ruler, body);
        self.timeline_clips(ui, body);
        self.timeline_ruler(ui, ruler);
        self.timeline_heads(ui, Rect::from_min_max(pos2(area.left(), body.top()), pos2(body.left(), area.bottom())));
        self.timeline_hands(ui, ruler, body);
        ui.painter().rect_stroke(area, CornerRadius::same(theme::CARD_RADIUS), Stroke::new(1.0, theme::BORDER()), StrokeKind::Inside);
        if self.looper.session.length() <= 0.0 && !self.looper.awaits() {
            let c = pos2(body.center().x, body.top() + self.looper.session.lanes.len() as f32 * LANE * 0.5 - self.looper.line.y);
            let q = ui.painter_at(body);
            q.text(c, Align2::CENTER_CENTER, t!("Sleep een liedje hierheen", "Drag a song here"), FontId::new(15.0, theme::semibold()), theme::TEXT());
            q.text(c + Vec2::new(0.0, 22.0), Align2::CENTER_CENTER, t!("of neem op met de rode knop", "or record with the red button"), FontId::proportional(12.5), theme::MUTED());
            let at = Rect::from_center_size(c + Vec2::new(0.0, 54.0), Vec2::new(180.0, 28.0));
            if ui
                .put(at, egui::Button::new(t!("Twee liedjes mixen", "Mix two songs")).fill(theme::RAISED()).stroke(Stroke::new(1.0, theme::BORDER())).corner_radius(CornerRadius::same(theme::PILL)))
                .clicked()
            {
                self.open_blend();
            }
        }
        self.timeline_bar(ui, bar);
    }

    fn timeline_scroll(&mut self, ui: &egui::Ui, area: Rect, body: Rect) {
        let content = (self.looper.session.lanes.len() as f32 + 1.0) * LANE;
        let s = &mut self.looper.line;
        if let Some(at) = ui.input(|i| i.pointer.hover_pos()).filter(|p| area.contains(*p) && ui.ui_contains_pointer()) {
            let (d, zoom, shift) = ui.input(|i| (i.smooth_scroll_delta(), i.zoom_delta(), i.modifiers.shift));
            if zoom != 1.0 {
                let around = s.x + f64::from((at.x - body.left()).max(0.0) / s.px);
                s.zoom(zoom, around);
            } else if shift {
                s.x -= f64::from((d.x + d.y) / s.px);
            } else {
                s.x -= f64::from(d.x / s.px);
                s.y -= d.y;
            }
        }
        if std::mem::take(&mut s.fit) {
            let len = self.looper.session.length().max(16.0);
            (s.x, s.y) = (0.0, 0.0);
            s.px = (body.width() / (len as f32 * 1.04)).clamp(*ZOOM.start(), *ZOOM.end());
        }
        s.x = s.x.max(0.0);
        s.y = s.y.clamp(0.0, (content - body.height()).max(0.0));
        // Meebladeren tijdens het spelen.
        if self.looper.playing && s.drag.is_none() {
            let w = f64::from(body.width() / s.px);
            if s.cursor > s.x + w * 0.92 || s.cursor < s.x {
                s.x = (s.cursor - w * 0.08).max(0.0);
            }
        }
    }

    fn timeline_grid(&self, ui: &egui::Ui, ruler: Rect, body: Rect) {
        let s = &self.looper.line;
        let p = ui.painter_at(ruler.union(body));
        let x = |b: f64| body.left() + ((b - s.x) as f32) * s.px;
        for i in 0..self.looper.session.lanes.len() {
            let y = body.top() + i as f32 * LANE - s.y;
            if i == self.looper.lane {
                p.rect_filled(Rect::from_min_size(pos2(body.left(), y), Vec2::new(body.width(), LANE)), 0.0, theme::line(0.03));
            }
            p.hline(body.x_range(), y + LANE, Stroke::new(1.0, theme::BORDER()));
        }
        let step = if s.px >= 60.0 {
            0.5
        } else if s.px >= 14.0 {
            1.0
        } else {
            ruler_step(s.px)
        };
        let mut b = (s.x / step).floor() * step;
        while x(b) <= body.right() {
            let bar = (b / BAR).fract().abs() < 1e-6;
            p.vline(x(b), body.y_range(), Stroke::new(1.0, theme::line(if bar { 0.11 } else { 0.04 })));
            b += step;
        }
    }

    fn timeline_ruler(&mut self, ui: &mut egui::Ui, ruler: Rect) {
        let r = ui.interact(ruler, ui.scope_id().with("ruler"), Sense::click_and_drag());
        let s = &self.looper.line;
        let p = ui.painter_at(ruler);
        let (sx, px) = (s.x, s.px);
        let x = |b: f64| ruler.left() + ((b - sx) as f32) * px;
        if let Some((a, b)) = self.looper.session.region {
            let c = if s.looping { theme::ACCENT() } else { theme::FAINT() };
            let q = Rect::from_min_max(pos2(x(a), ruler.top() + 2.0), pos2(x(b), ruler.bottom() - 2.0));
            p.rect_filled(q, CornerRadius::same(4), c.gamma_multiply(0.28));
            p.hline(q.x_range(), q.top(), Stroke::new(2.0, c));
        }
        let step = ruler_step(px);
        let mut b = (sx / step).floor() * step;
        while x(b) <= ruler.right() {
            p.text(pos2(x(b) + 5.0, ruler.center().y), Align2::LEFT_CENTER, format!("{:.0}", b / BAR + 1.0), FontId::proportional(10.5), theme::MUTED());
            p.vline(x(b), egui::Rangef::new(ruler.bottom() - 8.0, ruler.bottom()), Stroke::new(1.0, theme::BORDER_STRONG()));
            b += step;
        }
        p.hline(ruler.x_range(), ruler.bottom(), Stroke::new(1.0, theme::BORDER()));
        let beat = |q: Pos2| sx + f64::from((q.x - ruler.left()) / px);
        if r.drag_started_by(egui::PointerButton::Primary)
            && let Some(at) = ui.input(|i| i.pointer.press_origin())
        {
            let from = self.looper.line.snapped(beat(at), false).max(0.0);
            self.looper.line.drag = Some(Drag::Region { from });
        }
        if let (Some(Drag::Region { from }), Some(at)) = (&self.looper.line.drag, r.interact_pointer_pos()) {
            let (a, b) = (*from, self.looper.line.snapped(beat(at), false).max(0.0));
            if (a - b).abs() >= 0.25 {
                self.looper.session.region = Some((a.min(b), a.max(b)));
                self.looper.line.looping = true;
            }
        }
        if r.drag_stopped() {
            self.looper.line.drag = None;
        }
        if r.clicked()
            && let Some(at) = r.interact_pointer_pos()
        {
            let b = self.looper.line.snapped(beat(at), false).max(0.0);
            self.looper_seek(b);
        }
        r.on_hover_text_at_pointer(t!("Klik om hier te beginnen, sleep om een stuk te herhalen", "Click to start here, drag to repeat a piece"));
    }

    /// Speelkop en herhaald stuk over de sporen.
    fn timeline_hands(&self, ui: &egui::Ui, ruler: Rect, body: Rect) {
        let s = &self.looper.line;
        let p = ui.painter_at(ruler.union(body));
        let x = |b: f64| body.left() + ((b - s.x) as f32) * s.px;
        if let Some((a, b)) = self.looper.session.region.filter(|_| s.looping) {
            for e in [a, b] {
                p.vline(x(e), body.y_range(), Stroke::new(1.0, theme::ACCENT().gamma_multiply(0.6)));
            }
        }
        if let Some((lane, from)) = self.looper.line_recording() {
            let y = body.top() + lane as f32 * LANE - s.y;
            let r = Rect::from_min_max(pos2(x(from), y + 3.0), pos2(x(s.cursor).max(x(from)), y + LANE - 3.0));
            ui.painter_at(body).rect(r, CornerRadius::same(5), theme::REC.gamma_multiply(0.25), Stroke::new(1.0, theme::REC), StrokeKind::Inside);
        }
        let at = x(s.cursor);
        let c = if self.looper.line_recording().is_some() { theme::REC } else { theme::TEXT() };
        p.vline(at, egui::Rangef::new(ruler.top() + 8.0, body.bottom()), Stroke::new(1.5, c));
        p.add(egui::Shape::convex_polygon(vec![pos2(at - 5.0, ruler.top() + 6.0), pos2(at + 5.0, ruler.top() + 6.0), pos2(at, ruler.top() + 13.0)], c, Stroke::NONE));
    }

    fn clip_rect(&self, body: Rect, lane: usize, c: &Clip) -> Rect {
        let s = &self.looper.line;
        let y = body.top() + lane as f32 * LANE - s.y;
        let a = body.left() + ((c.start - s.x) as f32) * s.px;
        Rect::from_min_size(pos2(a, y + 3.0), Vec2::new((c.len as f32 * s.px).max(4.0), LANE - 6.0))
    }

    fn paint_clip(&self, p: &egui::Painter, r: Rect, c: &Clip, lane: &mix::Lane, dim: bool, selected: bool) {
        let s = &self.looper.line;
        let base = theme::led(lane.color).gamma_multiply(if dim { 0.35 } else { 1.0 });
        p.rect_filled(r, CornerRadius::same(5), theme::PANEL());
        p.rect_filled(r, CornerRadius::same(5), base.gamma_multiply(if theme::is_dark() { 0.24 } else { 0.2 }));
        let head = Rect::from_min_size(r.min, Vec2::new(r.width(), TITLE));
        p.rect_filled(head, CornerRadius { nw: 5, ne: 5, sw: 0, se: 0 }, base.gamma_multiply(0.5));
        let inner = Rect::from_min_max(pos2(r.left(), head.bottom() + 3.0), r.max - Vec2::new(0.0, 3.0));
        let q = p.with_clip_rect(p.clip_rect().intersect(r));
        let ink = if theme::is_dark() { base.lerp_to_gamma(Color32::WHITE, 0.2) } else { base.lerp_to_gamma(Color32::BLACK, 0.15) };
        let spb = 60.0 / self.looper.session.bpm;
        let fade = |b: f64| {
            let (i, o) = (if c.fade_in > 0.0 { b / c.fade_in } else { 1.0 }, if c.fade_out > 0.0 { (c.len - b) / c.fade_out } else { 1.0 });
            i.min(o).clamp(0.0, 1.0) as f32
        };
        match &c.content {
            Content::Notes(pat) => {
                let period = pat.period.max(0.25);
                let mut k = (c.offset / period).floor();
                while k * period - c.offset < c.len {
                    let at = k * period - c.offset;
                    let x = |b: f64| r.left() + ((at + b) as f32) * s.px;
                    if x(period) > p.clip_rect().left() && x(0.0) < p.clip_rect().right() {
                        paint_notes(&q, inner, pat, ink, x);
                    }
                    if at > 0.01 {
                        q.vline(x(0.0), egui::Rangef::new(head.bottom(), r.bottom()), Stroke::new(1.0, base.gamma_multiply(0.5)));
                    }
                    k += 1.0;
                }
            }
            Content::Audio(_) => match self.looper_peaks(c, &lane.sound) {
                Some((wave, first)) => paint_wave(&q, inner, ink, |x0, x1| {
                    let b0 = f64::from((x0 - r.left()) / s.px);
                    let mut at = c.offset - first + b0;
                    let period = c.period();
                    if period > 0.0 {
                        at = at.rem_euclid(period);
                    }
                    let from = at * spb;
                    deck::peak(&wave, mix::render::WAVE, from, from + f64::from((x1 - x0) / s.px) * spb) * c.gain.min(1.5) * fade(b0)
                }),
                None => {
                    q.text(pos2(r.left() + 7.0, inner.center().y), Align2::LEFT_CENTER, t!("Even klaarzetten…", "Getting ready…"), FontId::proportional(11.0), theme::MUTED());
                }
            },
        }
        for (on, a, b) in [(c.fade_in > 0.0, 0.0, c.fade_in), (c.fade_out > 0.0, c.len, c.len - c.fade_out)] {
            if on {
                let x = |b: f64| r.left() + b as f32 * s.px;
                q.line_segment([pos2(x(a), r.bottom()), pos2(x(b), head.bottom())], Stroke::new(1.2, ink));
            }
        }
        if r.width() > 26.0 {
            // De naam blijft in beeld als het begin van de clip buiten beeld ligt.
            let left = r.left().max(p.clip_rect().left());
            let font = FontId::proportional(10.5);
            let mut name = c.name.clone();
            if c.pitch != 0.0 {
                name.push_str(&format!(" {:+}", c.pitch));
            }
            let w = r.right() - left - 12.0;
            if w > 14.0 {
                let t = fit_text(p, &name, &font, w);
                q.text(pos2(left + 6.0, head.center().y), Align2::LEFT_CENTER, t, font, if theme::is_dark() { Color32::WHITE } else { theme::TEXT() });
            }
        }
        let line = if selected { Stroke::new(1.5, theme::TEXT()) } else { Stroke::new(1.0, base.gamma_multiply(0.7)) };
        p.rect_stroke(r, CornerRadius::same(5), line, StrokeKind::Inside);
        if selected && r.width() > 40.0 {
            for x in [c.fade_in, c.len - c.fade_out] {
                let at = pos2((r.left() + x as f32 * s.px).clamp(r.left() + 5.0, r.right() - 5.0), head.bottom());
                p.circle(at, 3.5, theme::TEXT(), Stroke::new(1.0, theme::PANEL()));
            }
        }
    }

    /// Wat er onder de muis ligt.
    fn timeline_hit(&self, body: Rect, at: Pos2) -> Option<(usize, u32, Grip)> {
        let s = &self.looper.line;
        for (i, l) in self.looper.session.lanes.iter().enumerate() {
            for c in l.clips.iter().rev() {
                let r = self.clip_rect(body, i, c);
                if !r.contains(at) {
                    continue;
                }
                let x = |b: f64| (r.left() + b as f32 * s.px).clamp(r.left() + 5.0, r.right() - 5.0);
                if s.sel.contains(&c.id) && r.width() > 40.0 && (at.y - r.top() - TITLE).abs() < 7.0 {
                    if (at.x - x(c.fade_in)).abs() < 7.0 {
                        return Some((i, c.id, Grip::FadeIn));
                    }
                    if (at.x - x(c.len - c.fade_out)).abs() < 7.0 {
                        return Some((i, c.id, Grip::FadeOut));
                    }
                }
                let edge = (r.width() * 0.25).min(7.0);
                let grip = if at.x - r.left() < edge {
                    Grip::Left
                } else if r.right() - at.x < edge {
                    Grip::Right
                } else {
                    Grip::Body
                };
                return Some((i, c.id, grip));
            }
        }
        None
    }

    fn timeline_clips(&mut self, ui: &mut egui::Ui, body: Rect) {
        let r = ui.interact(body, ui.scope_id().with("clips"), Sense::click_and_drag());
        let p = ui.painter_at(body);
        for (i, l) in self.looper.session.lanes.iter().enumerate() {
            let dim = !self.looper.session.audible(i);
            for c in &l.clips {
                let q = self.clip_rect(body, i, c);
                if q.intersects(body) {
                    self.paint_clip(&p, q, c, l, dim, self.looper.line.sel.contains(&c.id));
                }
            }
        }
        let (sx, px, sy) = (self.looper.line.x, self.looper.line.px, self.looper.line.y);
        let beat = |q: Pos2| sx + f64::from((q.x - body.left()) / px);
        let row = |q: Pos2| (((q.y - body.top() + sy) / LANE).max(0.0)) as usize;
        let many = ui.input(|i| i.modifiers.command || i.modifiers.shift);
        let free = ui.input(|i| i.modifiers.alt);
        let lanes = self.looper.session.lanes.len();

        // Liedjes uit de browser laten vallen.
        if r.dnd_hover_payload::<Dragged>().is_some_and(|d| matches!(*d, Dragged::Tracks(_)))
            && let Some(at) = ui.input(|i| i.pointer.hover_pos())
        {
            let (l, b) = (row(at).min(lanes), self.looper.line.snapped(beat(at), free).max(0.0));
            let q = Rect::from_min_size(pos2(body.left() + ((b - sx) as f32) * px, body.top() + l as f32 * LANE - sy + 3.0), Vec2::new(160.0, LANE - 6.0));
            p.rect(q, CornerRadius::same(5), theme::ACCENT_DIM(), Stroke::new(1.5, theme::ACCENT()), StrokeKind::Inside);
            if let Some(d) = r.dnd_release_payload::<Dragged>()
                && let Dragged::Tracks(paths) = &*d
            {
                for (k, path) in paths.iter().enumerate() {
                    let title = self.library.find(path).map(|i| self.library.tracks[i].title.clone()).unwrap_or_default();
                    self.looper_add_song(path, &title, &[], false, Some((l + k, b)));
                }
            }
            return;
        }

        if r.drag_started_by(egui::PointerButton::Primary)
            && let Some(at) = ui.input(|i| i.pointer.press_origin())
        {
            self.looper.line.drag = Some(match self.timeline_hit(body, at) {
                Some((lane, id, grip)) => {
                    let s = &mut self.looper.line;
                    if !s.sel.contains(&id) {
                        if !many {
                            s.sel.clear();
                        }
                        s.sel.push(id);
                    }
                    Drag::Clip { grip, id, beat: beat(at), lane, base: Box::new(self.looper.session.clone()) }
                }
                None => {
                    if !many {
                        self.looper.line.sel.clear();
                    }
                    Drag::Band { from: (beat(at), at.y + sy) }
                }
            });
        }
        if let (Some(d), Some(at)) = (self.looper.line.drag.take(), r.interact_pointer_pos()) {
            match &d {
                Drag::Clip { grip: Grip::Body, id, beat: from, lane, base } => {
                    if let Some((_, c)) = base.find(*id) {
                        let by = snap_move(c, beat(at) - from, if free { 0.0 } else { self.looper.line.grid() });
                        let down = row(at).min(lanes.saturating_sub(1)) as i32 - *lane as i32;
                        self.looper.session = (**base).clone();
                        let sel = self.looper.line.sel.clone();
                        self.looper.session.move_clips(&sel, by, down);
                    }
                }
                Drag::Clip { grip, id, base, .. } => {
                    self.looper.session = (**base).clone();
                    let fade = matches!(grip, Grip::FadeIn | Grip::FadeOut);
                    let to = self.looper.line.snapped(beat(at), free || fade);
                    if let Some(c) = self.looper.session.find_mut(*id) {
                        trim(c, *grip, to);
                        let (a, b) = (c.start, c.end());
                        if let Some((l, _)) = self.looper.session.find(*id) {
                            self.looper.session.make_room(l, a, b, &[*id]);
                        }
                    }
                }
                Drag::Band { from } => {
                    let a = pos2(body.left() + ((from.0 - sx) as f32) * px, from.1 - sy);
                    let q = Rect::from_two_pos(a, at);
                    p.rect(q, CornerRadius::same(3), theme::ACCENT().gamma_multiply(0.12), Stroke::new(1.0, theme::ACCENT().gamma_multiply(0.7)), StrokeKind::Inside);
                    let hits: Vec<u32> = self
                        .looper
                        .session
                        .lanes
                        .iter()
                        .enumerate()
                        .flat_map(|(i, l)| l.clips.iter().map(move |c| (i, c)))
                        .filter(|(i, c)| self.clip_rect(body, *i, c).intersects(q))
                        .map(|(_, c)| c.id)
                        .collect();
                    self.looper.line.sel = hits;
                }
                Drag::Region { .. } => {}
            }
            self.looper.line.drag = Some(d);
        }
        if r.drag_stopped() {
            self.looper.line.drag = None;
        }

        let here = r.interact_pointer_pos().or_else(|| ui.input(|i| i.pointer.hover_pos()));
        if r.clicked()
            && let Some(at) = here
        {
            if row(at) < lanes {
                self.looper.lane = row(at);
            }
            match self.timeline_hit(body, at) {
                Some((_, id, _)) => {
                    let s = &mut self.looper.line;
                    match s.sel.iter().position(|x| *x == id) {
                        Some(k) if many => {
                            s.sel.remove(k);
                        }
                        _ if many => s.sel.push(id),
                        _ => s.sel = vec![id],
                    }
                }
                None => {
                    self.looper.line.sel.clear();
                    let b = self.looper.line.snapped(beat(at), free).max(0.0);
                    self.looper_seek(b);
                }
            }
        }
        if r.double_clicked()
            && let Some((_, id, _)) = here.and_then(|at| self.timeline_hit(body, at))
            && self.looper.session.find(id).is_some_and(|(_, c)| c.notes().is_some())
        {
            self.looper_edit_notes(super::notes::Target::Clip(id));
        }
        if r.secondary_clicked()
            && let Some(at) = here
        {
            let hit = self.timeline_hit(body, at);
            if let Some((_, id, _)) = hit
                && !self.looper.line.sel.contains(&id)
            {
                self.looper.line.sel = vec![id];
            }
            self.looper.line.menu = Some((hit.map(|h| h.1), row(at), self.looper.line.snapped(beat(at), free).max(0.0)));
        }
        if self.looper.line.drag.is_none()
            && r.hovered()
            && let Some(at) = here
            && let Some((_, _, g)) = self.timeline_hit(body, at)
        {
            ui.ctx().set_cursor_icon(match g {
                Grip::Body => CursorIcon::Grab,
                Grip::Left | Grip::Right => CursorIcon::ResizeHorizontal,
                Grip::FadeIn | Grip::FadeOut => CursorIcon::PointingHand,
            });
        }
        r.context_menu(|ui| self.timeline_menu(ui));
        self.timeline_clipboard(ui);
    }

    /// Kopiëren en plakken gaat via de gebeurtenissen van het systeem (Ctrl+C is daar geen toets).
    fn timeline_clipboard(&mut self, ui: &egui::Ui) {
        if theme::typing(ui.ctx()) {
            return;
        }
        let (copy, cut, paste) = ui.input(|i| {
            let has = |f: fn(&egui::Event) -> bool| i.events.iter().any(f);
            (has(|e| matches!(e, egui::Event::Copy)), has(|e| matches!(e, egui::Event::Cut)), has(|e| matches!(e, egui::Event::Paste(_))))
        });
        let s = &mut self.looper;
        if (copy || cut) && !s.line.sel.is_empty() {
            s.line.clipboard = s.session.lanes.iter().enumerate().flat_map(|(i, l)| l.clips.iter().map(move |c| (i, c.clone()))).filter(|(_, c)| s.line.sel.contains(&c.id)).collect();
            // Zonder tekst op het klembord komt er straks geen plak-gebeurtenis.
            ui.ctx().copy_text(s.line.clipboard.first().map(|c| c.1.name.clone()).unwrap_or_default());
            if cut {
                s.session.remove(&std::mem::take(&mut s.line.sel));
            }
        }
        if paste {
            self.timeline_paste(self.looper.line.cursor);
        }
    }

    fn timeline_paste(&mut self, at: f64) {
        let s = &mut self.looper;
        let first = s.line.clipboard.iter().map(|c| c.1.start).fold(f64::MAX, f64::min);
        let mut made = Vec::new();
        for (lane, mut c) in s.line.clipboard.clone() {
            c.start += at - first;
            made.push(s.session.place(lane.min(s.session.lanes.len().saturating_sub(1)), c));
        }
        if !made.is_empty() {
            s.line.sel = made;
        }
    }

    fn timeline_menu(&mut self, ui: &mut egui::Ui) {
        let Some((clip, lane, at)) = self.looper.line.menu else { return };
        let Some((_, c)) = clip.and_then(|id| self.looper.session.find(id)) else {
            if ui.add_enabled(!self.looper.line.clipboard.is_empty(), egui::Button::new(theme::icon_text(icon::PASTE, t!("Plakken", "Paste")))).clicked() {
                self.timeline_paste(at);
            }
            let notes = self.looper.session.lanes.get(lane).is_some_and(|l| l.sound != Sound::Input);
            if notes && ui.button(theme::icon_text(icon::EDIT, t!("Noten tekenen", "Draw notes"))).clicked() {
                let start = (at / BAR).floor() * BAR;
                let name = self.looper.session.lanes[lane].name.clone();
                let id = self.looper.session.place(lane, Clip::new(name, start, BAR, Content::Notes(Pattern { period: BAR, ..Default::default() })));
                self.looper.line.sel = vec![id];
                self.looper_edit_notes(super::notes::Target::Clip(id));
            }
            return;
        };
        let c = c.clone();
        let sel = self.looper.line.sel.clone();
        if ui.button(theme::icon_text(icon::CUT, t!("Hier knippen", "Cut here"))).clicked() {
            self.looper.session.split_at(&sel, at);
        }
        if ui.button(theme::icon_text(icon::COPY, t!("Verdubbelen", "Duplicate"))).clicked() {
            self.looper.line.sel = self.looper.session.duplicate(&sel);
        }
        if c.notes().is_some() && ui.button(theme::icon_text(icon::EDIT, t!("Noten bewerken", "Edit notes"))).clicked() {
            self.looper_edit_notes(super::notes::Target::Clip(c.id));
        }
        if let Content::Audio(a) = &c.content
            && !matches!(a.tempo, Tempo::Fixed { .. })
        {
            ui.separator();
            let now = match a.tempo {
                Tempo::Free => 0,
                Tempo::Song { factor } if factor < 0.75 => 1,
                Tempo::Song { factor } if factor > 1.5 => 3,
                _ => 2,
            };
            let opts = [
                (t!("Eigen tempo", "Own tempo"), Tempo::Free),
                (t!("Half tempo", "Half time"), Tempo::Song { factor: 0.5 }),
                (t!("Op tempo", "In tempo"), Tempo::Song { factor: 1.0 }),
                (t!("Dubbel tempo", "Double time"), Tempo::Song { factor: 2.0 }),
            ];
            for (k, (name, t)) in opts.into_iter().enumerate() {
                if ui.selectable_label(k == now, name).clicked() && k != now {
                    self.looper_set_tempo_of(c.id, t);
                }
            }
        }
        ui.separator();
        if ui.button(theme::icon_text(icon::DELETE, t!("Verwijderen", "Delete"))).clicked() {
            self.looper.session.remove(&sel);
            self.looper.line.sel.clear();
        }
    }

    /// Een liedje op half, gewoon, dubbel of zijn eigen tempo, met het begin op dezelfde plek.
    fn looper_set_tempo_of(&mut self, id: u32, t: Tempo) {
        let bpm = self.looper.session.bpm;
        let Some(c) = self.looper.session.find_mut(id) else { return };
        let Content::Audio(a) = &mut c.content else { return };
        let Some(grid) = a.source.song_key().and_then(mix::Grid::of_song) else { return };
        let time = match a.tempo {
            Tempo::Free => c.offset * 60.0 / bpm,
            Tempo::Song { factor } => grid.clone().scaled(factor).time(c.offset),
            Tempo::Fixed { .. } => return,
        };
        c.offset = match t {
            Tempo::Song { factor } => grid.scaled(factor).beat(time),
            _ => time * bpm / 60.0,
        };
        a.tempo = t;
    }

    fn timeline_heads(&mut self, ui: &mut egui::Ui, area: Rect) {
        let mut ui = ui.new_child(egui::UiBuilder::new().max_rect(area).id_salt("heads"));
        ui.set_clip_rect(area.intersect(ui.clip_rect()));
        let ui = &mut ui;
        ui.painter().rect_filled(area, 0.0, theme::PANEL());
        let y0 = area.top() - self.looper.line.y;
        let n = self.looper.session.lanes.len();
        let mut act: Option<(usize, LaneAct)> = None;
        for i in 0..n {
            let r = Rect::from_min_size(pos2(area.left(), y0 + i as f32 * LANE), Vec2::new(area.width(), LANE));
            if !r.intersects(area) {
                continue;
            }
            if let Some(a) = self.lane_head(ui, r, i) {
                act = Some((i, a));
            }
        }
        let r = Rect::from_min_size(pos2(area.left() + 10.0, y0 + n as f32 * LANE + 14.0), Vec2::new(area.width() - 20.0, theme::CONTROL_H));
        if n < mix::MAX_LANES && r.intersects(area) {
            let mut c = ui.new_child(egui::UiBuilder::new().max_rect(r).id_salt("add_lane"));
            if theme::wide_button(&mut c, icon::ADD, t!("Spoor", "Track"), r.width()).clicked() {
                self.looper_add_lane();
            }
        }
        ui.painter().vline(area.right(), area.y_range(), Stroke::new(1.0, theme::BORDER()));
        if let Some((i, a)) = act {
            self.lane_act(i, a);
        }
    }

    fn lane_head(&mut self, ui: &mut egui::Ui, r: Rect, i: usize) -> Option<LaneAct> {
        let resp = ui.interact(r, ui.scope_id().with(("lane", i)), Sense::click());
        let on = self.looper.lane == i;
        let l = &self.looper.session.lanes[i];
        let (color, name, sound) = (theme::led(l.color), l.name.clone(), l.about());
        let p = ui.painter().clone();
        if on || resp.hovered() {
            p.rect_filled(r, 0.0, if on { theme::PRESSED() } else { theme::HOVER() });
        }
        p.rect_filled(Rect::from_min_size(r.min, Vec2::new(4.0, r.height())), 0.0, color);
        p.hline(r.x_range(), r.bottom(), Stroke::new(1.0, theme::BORDER()));
        let mut act = None;
        if let Some((k, text, fresh)) = &mut self.looper.lane_naming
            && *k == i
        {
            let q = Rect::from_min_size(r.min + Vec2::new(8.0, 4.0), Vec2::new(r.width() - 12.0, 26.0));
            let done = theme::name_field_at(ui, q, "", text, fresh);
            if done != theme::Naming::Busy {
                let (k, text, _) = self.looper.lane_naming.take().unwrap();
                if done == theme::Naming::Done && !text.trim().is_empty() {
                    self.looper.session.lanes[k].name = text.trim().to_string();
                }
            }
        } else {
            let font = FontId::new(12.5, theme::semibold());
            p.text(pos2(r.left() + 14.0, r.top() + 17.0), Align2::LEFT_CENTER, library::fit(ui, &name, &font, r.width() - 82.0), font, theme::TEXT());
            let l = &mut self.looper.session.lanes[i];
            for (k, (letter, tip)) in [("M", t!("Dempen", "Mute")), ("S", t!("Alleen dit spoor", "Only this track"))].into_iter().enumerate() {
                let q = Rect::from_min_size(pos2(r.right() - 54.0 + k as f32 * 24.0, r.top() + 7.0), Vec2::splat(20.0));
                let (flag, c) = if k == 0 { (&mut l.mute, theme::WARN) } else { (&mut l.solo, theme::ACCENT()) };
                if letter_button(ui, q, letter, *flag, c, tip) {
                    *flag ^= true;
                }
            }
        }
        let small = FontId::proportional(11.0);
        p.text(pos2(r.left() + 14.0, r.top() + 42.0), Align2::LEFT_CENTER, library::fit(ui, &sound, &small, r.width() - 96.0), small, theme::MUTED());
        let q = Rect::from_min_size(pos2(r.right() - 78.0, r.top() + 34.0), Vec2::new(68.0, 16.0));
        gain_slider(ui, q, &mut self.looper.session.lanes[i].gain);
        if resp.clicked() || resp.secondary_clicked() {
            self.looper.lane = i;
        }
        if resp.double_clicked() {
            self.looper.lane_naming = Some((i, name, true));
        }
        resp.context_menu(|ui| act = self.lane_menu(ui, i));
        act
    }

    pub(super) fn lane_menu(&mut self, ui: &mut egui::Ui, i: usize) -> Option<LaneAct> {
        let mut act = None;
        for (ic, name, a, on) in [
            (icon::EDIT, t!("Naam wijzigen", "Rename"), LaneAct::Rename, true),
            (icon::MUSIC, t!("Ander geluid", "Another sound"), LaneAct::Sound, true),
            (icon::UP, t!("Omhoog", "Move up"), LaneAct::Move(-1), i > 0),
            (icon::DOWN, t!("Omlaag", "Move down"), LaneAct::Move(1), i + 1 < self.looper.session.lanes.len()),
            (icon::DELETE, t!("Spoor verwijderen", "Delete track"), LaneAct::Delete, self.looper.session.lanes.len() > 1),
        ] {
            if ui.add_enabled(on, egui::Button::new(theme::icon_text(ic, name))).clicked() {
                act = Some(a);
            }
        }
        act
    }

    pub(super) fn lane_act(&mut self, i: usize, a: LaneAct) {
        match a {
            LaneAct::Rename => self.looper.lane_naming = Some((i, self.looper.session.lanes[i].name.clone(), true)),
            LaneAct::Sound => {
                self.looper.lane = i;
                self.looper.browser_page = 1;
                self.cfg.browser_hidden = false;
            }
            LaneAct::Move(d) => {
                let j = (i as i32 + d) as usize;
                self.looper_stop();
                self.looper.session.lanes.swap(i, j);
                self.looper.live.reset();
                self.looper.lane = j;
            }
            LaneAct::Delete => {
                self.looper_stop();
                self.looper.session.lanes.remove(i);
                self.looper.live.reset();
                self.looper.lane = self.looper.lane.min(self.looper.session.lanes.len().saturating_sub(1));
            }
        }
    }

    /// Onderin: wat je met de gekozen stukjes kunt doen.
    fn timeline_bar(&mut self, ui: &mut egui::Ui, r: Rect) {
        let mut ui = ui.new_child(egui::UiBuilder::new().max_rect(r).layout(egui::Layout::left_to_right(egui::Align::Center)).id_salt("clipbar"));
        let ui = &mut ui;
        ui.spacing_mut().item_spacing.x = 8.0;
        let wide = r.width() > 880.0;
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if theme::icon_button_sized(ui, icon::ADD, t!("Inzoomen (Ctrl + scrollen)", "Zoom in (Ctrl + scroll)"), 28.0, false).clicked() {
                let c = self.looper.line.cursor;
                self.looper.line.zoom(1.4, c);
            }
            if theme::icon_button_sized(ui, "\u{E738}", t!("Uitzoomen", "Zoom out"), 28.0, false).clicked() {
                let c = self.looper.line.cursor;
                self.looper.line.zoom(1.0 / 1.4, c);
            }
            let now = snap_name(self.looper.line.snap);
            theme::dropdown(ui, "snap", now, 96.0, |ui| {
                for i in 0..SNAPS.len() {
                    if ui.selectable_label(i == self.looper.line.snap, snap_name(i)).clicked() {
                        self.looper.line.snap = i;
                        ui.close();
                    }
                }
            });
            ui.label(theme::small_label(t!("Raster", "Grid"))).on_hover_text(t!("Waar stukjes op vastklikken. Houd Alt ingedrukt om vrij te slepen.", "What pieces snap to. Hold Alt to drag freely."));
            ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| self.clip_bar(ui, wide));
        });
    }

    fn clip_bar(&mut self, ui: &mut egui::Ui, wide: bool) {
        let sel = self.looper.line.sel.clone();
        let Some(first) = sel.first().and_then(|id| self.looper.session.find(*id)).map(|(_, c)| c.clone()) else {
            ui.label(theme::small_label(if self.looper.session.length() > 0.0 { t!("Klik op een stuk om het aan te passen", "Click a piece to edit it") } else { "" }));
            return;
        };
        let title = if sel.len() == 1 { first.name.clone() } else { tf!("{} stukken", "{} pieces", sel.len()) };
        let font = FontId::new(12.5, theme::semibold());
        let t = library::fit(ui, &title, &font, if wide { 170.0 } else { 90.0 });
        ui.label(egui::RichText::new(t).font(font).color(theme::TEXT()));
        let mut each = |f: &dyn Fn(&mut Clip)| sel.iter().for_each(|id| self.looper.session.find_mut(*id).into_iter().for_each(f));
        let mut gain = first.gain * 100.0;
        ui.label(theme::small_label("Volume"));
        if theme::number(ui, &mut gain, 0.0..=200.0, 0, "%") {
            each(&|c| c.gain = gain / 100.0);
        }
        let mut pitch = first.pitch;
        ui.label(theme::small_label(t!("Toon", "Pitch")));
        if theme::number(ui, &mut pitch, -24.0..=24.0, 0, "") {
            each(&|c| c.pitch = pitch.round());
        }
        if wide {
            for (name, start, v) in [("In", true, first.fade_in), (t!("Uit", "Out"), false, first.fade_out)] {
                let mut x = v as f32;
                ui.label(theme::small_label(name)).on_hover_text(t!("Zacht beginnen of eindigen, in tellen", "Fade in or out, in beats"));
                if theme::number(ui, &mut x, 0.0..=first.len as f32, 2, "") {
                    each(&|c| if start { c.fade_in = f64::from(x).min(c.len - c.fade_out) } else { c.fade_out = f64::from(x).min(c.len - c.fade_in) });
                }
            }
        }
        if first.notes().is_some() && theme::icon_button(ui, icon::EDIT, t!("Noten bewerken (dubbelklik)", "Edit notes (double-click)")).clicked() {
            self.looper_edit_notes(super::notes::Target::Clip(first.id));
        }
        if theme::icon_button(ui, icon::CUT, t!("Knippen bij de speelkop (S)", "Cut at the playhead (S)")).clicked() {
            self.timeline_key(Key::S, Modifiers::NONE);
        }
        if theme::icon_button(ui, icon::COPY, t!("Verdubbelen (Ctrl+D)", "Duplicate (Ctrl+D)")).clicked() {
            self.timeline_key(Key::D, Modifiers::COMMAND);
        }
        if theme::icon_button(ui, icon::DELETE, t!("Verwijderen (Delete)", "Delete (Delete)")).clicked() {
            self.timeline_key(Key::Delete, Modifiers::NONE);
        }
    }

    pub(super) fn timeline_key(&mut self, key: Key, m: Modifiers) -> bool {
        let s = &mut self.looper;
        let sel = s.line.sel.clone();
        let step = s.line.grid().max(0.25);
        match key {
            Key::Delete | Key::Backspace => {
                s.session.remove(&sel);
                s.line.sel.clear();
            }
            Key::S if !m.command => {
                // Niets gekozen: alles onder de speelkop.
                let at = s.line.cursor;
                let ids = if sel.is_empty() { s.session.lanes.iter().flat_map(|l| &l.clips).map(|c| c.id).collect() } else { sel };
                let made = s.session.split_at(&ids, at);
                if made.is_empty() {
                    self.toast_info(t!("Zet de speelkop eerst op de plek waar je wilt knippen", "Put the playhead where you want to cut first"));
                } else {
                    s.line.sel = made;
                }
            }
            Key::D if m.command => s.line.sel = s.session.duplicate(&sel),
            Key::A if m.command => s.line.sel = s.session.lanes.iter().flat_map(|l| &l.clips).map(|c| c.id).collect(),
            Key::ArrowLeft | Key::ArrowRight if !sel.is_empty() => s.session.move_clips(&sel, if key == Key::ArrowLeft { -step } else { step }, 0),
            Key::ArrowUp | Key::ArrowDown if !sel.is_empty() => s.session.move_clips(&sel, 0.0, if key == Key::ArrowUp { -1 } else { 1 }),
            Key::ArrowLeft | Key::ArrowRight => {
                let to = s.line.cursor + if key == Key::ArrowLeft { -step } else { step };
                self.looper_seek(to);
            }
            Key::Home => {
                s.line.x = 0.0;
                self.looper_seek(0.0);
            }
            Key::L => s.line.looping ^= true,
            Key::R if !m.command => self.looper_record_line(),
            _ => return false,
        }
        true
    }
}

#[derive(Clone, Copy, Debug)]
pub enum LaneAct {
    Rename,
    Sound,
    Move(i32),
    Delete,
}

/// Dun volumebalkje; dubbelklik zet hem terug op 100%.
pub fn gain_slider(ui: &mut egui::Ui, r: Rect, gain: &mut f32) {
    let resp = ui.interact(r, ui.scope_id().with(("gain", r.min.x as i32, r.min.y as i32)), Sense::click_and_drag());
    if let Some(at) = resp.interact_pointer_pos().filter(|_| resp.dragged() || resp.clicked()) {
        // 100% ligt op driekwart.
        *gain = ((at.x - r.left()) / r.width() / 0.75).clamp(0.0, 1.0 / 0.75);
        if (*gain - 1.0).abs() < 0.05 {
            *gain = 1.0;
        }
    }
    if resp.double_clicked() {
        *gain = 1.0;
    }
    let t = (*gain * 0.75).clamp(0.0, 1.0);
    let p = ui.painter();
    let track = Rect::from_center_size(r.center(), Vec2::new(r.width(), 4.0));
    p.rect_filled(track, CornerRadius::same(2), theme::line(0.14));
    p.rect_filled(Rect::from_min_size(track.min, Vec2::new(track.width() * t, 4.0)), CornerRadius::same(2), theme::ACCENT());
    p.circle_filled(pos2(track.left() + track.width() * t, track.center().y), if resp.hovered() || resp.dragged() { 5.5 } else { 4.5 }, theme::TEXT());
    resp.on_hover_text(format!("Volume {:.0}%", *gain * 100.0));
}

fn fit_text(p: &egui::Painter, text: &str, font: &FontId, w: f32) -> String {
    let wide = |t: &str| p.layout_no_wrap(t.to_string(), font.clone(), Color32::WHITE).size().x;
    if wide(text) <= w {
        return text.to_string();
    }
    let chars: Vec<char> = text.chars().collect();
    let (mut lo, mut hi) = (0, chars.len());
    while lo < hi {
        let mid = (lo + hi).div_ceil(2);
        if wide(&format!("{}…", chars[..mid].iter().collect::<String>())) <= w { lo = mid } else { hi = mid - 1 }
    }
    if lo == 0 { String::new() } else { format!("{}…", chars[..lo].iter().collect::<String>()) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fades_can_be_dragged_after_a_clip_was_cut_short() {
        use crate::mix::{Pattern, Session};
        let clip = |start: f64, len: f64| Clip::new("x", start, len, Content::Notes(Pattern { period: 4.0, ..Default::default() }));
        let mut s = Session::fresh("t");
        let mut long = clip(0.0, 16.0);
        long.fade_in = 8.0;
        let id = s.place(0, long);
        // Er komt een clip overheen: van de lange blijven twee tellen over.
        s.place(0, clip(2.0, 14.0));
        let c = s.find_mut(id).unwrap();
        trim(c, Grip::FadeOut, 1.0);
        assert!(c.fade_in >= 0.0 && c.fade_out >= 0.0 && c.fade_in + c.fade_out <= c.len + 1e-9);
    }

    fn clip(start: f64, len: f64) -> Clip {
        Clip::new("x", start, len, Content::Notes(Pattern { period: 4.0, ..Default::default() }))
    }

    #[test]
    fn clips_snap_with_either_end() {
        assert_eq!(snap_move(&clip(0.0, 4.0), 3.8, 4.0), 4.0);
        // Een clip van 3 tellen: het einde ligt hier dichter bij een maat dan het begin.
        assert!((snap_move(&clip(0.0, 3.0), 1.2, 4.0) - 1.0).abs() < 1e-9);
        assert_eq!(snap_move(&clip(0.0, 3.0), 1.2, 0.0), 1.2);
    }

    #[test]
    fn trimming_keeps_the_sound_in_place() {
        let mut c = clip(4.0, 8.0);
        trim(&mut c, Grip::Left, 6.0);
        assert_eq!((c.start, c.len, c.offset), (6.0, 6.0, 2.0));
        trim(&mut c, Grip::Right, 7.0);
        assert_eq!((c.start, c.len), (6.0, 1.0));
        // Nooit tot niets.
        trim(&mut c, Grip::Right, 0.0);
        assert!(c.len > 0.0);
        trim(&mut c, Grip::FadeIn, 99.0);
        trim(&mut c, Grip::FadeOut, 0.0);
        assert!(c.fade_in + c.fade_out <= c.len + 1e-9);
    }

    #[test]
    fn zooming_keeps_the_spot_under_the_mouse() {
        let mut s = TimelineState { x: 10.0, px: 20.0, ..Default::default() };
        let at = |s: &TimelineState| (14.0 - s.x) * f64::from(s.px);
        let before = at(&s);
        s.zoom(1.5, 14.0);
        assert!((at(&s) - before).abs() < 1e-3);
        assert_eq!(ruler_step(22.0), 4.0);
        assert_eq!(ruler_step(2.0), 32.0);
    }
}
