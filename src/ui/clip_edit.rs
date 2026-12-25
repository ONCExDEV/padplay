//! Knippen: de golf van één stukje groot in beeld, met een greep aan het begin en aan het eind.

use super::App;
use super::deck::{self, Facts};
use super::samples_view::{snap_step, snapped};
use super::theme;
use crate::mix::Grid;
use crate::song::parts::Part;
use eframe::egui::{self, CornerRadius, CursorIcon, Rect, Sense, Stroke, StrokeKind, Vec2, pos2};

/// Zo dicht (pixels) bij een rand pak je hem vast.
const REACH: f32 = 14.0;

/// Wat je van het stukje ziet, en welke rand je vasthoudt.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Trim {
    view: (f64, f64),
    /// true = het begin, false = het eind.
    held: Option<bool>,
}

/// Wat er geknipt wordt.
pub(super) struct Clip<'a> {
    pub song: &'a Facts,
    /// Welk spoor je ziet; None = het hele liedje.
    pub part: Option<Part>,
    pub color: egui::Color32,
    pub range: (f64, f64),
    /// Op de maat knippen (Alt = vrij), of overal waar je wilt.
    pub on_beat: bool,
    /// Waar het geluid nu is (seconden in het liedje).
    pub now: Option<f64>,
}

/// Het stukje met aan allebei de kanten een kwart erbij, zodat je ook kunt verlengen.
fn around((a, b): (f64, f64), duration: f64) -> (f64, f64) {
    let extra = ((b - a) * 0.25).max(0.04);
    let from = (a - extra).max(0.0);
    (from, ((b + extra).min(duration.max(b)) - from).max(0.05))
}

/// De nieuwe randen als je er een naar `t` sleept.
fn pull((a, b): (f64, f64), start: bool, t: f64) -> (f64, f64) {
    if start { (t.clamp(0.0, (b - 0.02).max(0.0)), b) } else { (a, t.max(a + 0.02)) }
}

/// Een veld met een tijd in het liedje; typen mag als 1:02,5 of als 62,5.
pub(super) fn time_field(ui: &mut egui::Ui, value: &mut f64, range: std::ops::RangeInclusive<f64>, tooltip: &str) -> bool {
    let v = egui::DragValue::new(value).range(range).speed(0.01).custom_formatter(|v, _| time_text(v)).custom_parser(parse_time);
    ui.add_sized(Vec2::new(68.0, 28.0), v).on_hover_text(tooltip).changed()
}

pub(super) fn time_text(v: f64) -> String {
    let v = (v.max(0.0) * 100.0).round() / 100.0;
    let text = format!("{}:{:05.2}", (v / 60.0) as u64, v % 60.0);
    if crate::i18n::english() { text } else { text.replace('.', ",") }
}

fn parse_time(t: &str) -> Option<f64> {
    let t = t.trim().replace(',', ".");
    match t.split_once(':') {
        Some((m, s)) => Some(m.trim().parse::<f64>().ok()? * 60.0 + s.trim().parse::<f64>().ok()?),
        None => t.parse().ok(),
    }
}

impl App {
    /// Tekent de golf met grepen. Geeft de nieuwe randen, en of je net losliet.
    pub(super) fn samples_clip(&mut self, ui: &mut egui::Ui, c: &Clip, h: f32) -> (Option<(f64, f64)>, bool) {
        let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), h), Sense::click_and_drag());
        let t = &mut self.samples.trim;
        if t.held.is_none() {
            t.view = around(c.range, c.song.duration);
        }
        let (from, secs) = t.view;
        let x = |s: f64| rect.left() + ((s - from) / secs) as f32 * rect.width();
        let at = |x: f32| from + f64::from((x - rect.left()) / rect.width()) * secs;
        let near = |p: egui::Pos2| {
            let (a, b) = ((p.x - x(c.range.0)).abs(), (p.x - x(c.range.1)).abs());
            (a.min(b) < REACH).then_some(a < b)
        };
        if resp.drag_started() {
            t.held = ui.input(|i| i.pointer.press_origin()).and_then(near);
        }
        let mut out = None;
        if let (Some(start), Some(p)) = (t.held.filter(|_| resp.dragged()), resp.interact_pointer_pos()) {
            let grid: Option<&Grid> = c.song.grid.as_ref().filter(|_| c.on_beat && !ui.input(|i| i.modifiers.alt));
            let step = grid.map_or(1.0, |g| snap_step(f64::from(rect.width()) / secs * 60.0 / g.bpm));
            let to = snapped(grid, at(p.x.clamp(rect.left(), rect.right())), step).clamp(0.0, c.song.duration);
            out = Some(pull(c.range, start, to));
        }
        let done = resp.drag_stopped() && t.held.take().is_some();
        let hot = t.held.or_else(|| resp.hover_pos().and_then(near));
        if hot.is_some() {
            ui.ctx().set_cursor_icon(CursorIcon::ResizeHorizontal);
        }

        let (a, b) = out.unwrap_or(c.range);
        let p = ui.painter_at(rect);
        let round = CornerRadius::same(theme::PILL);
        p.rect_filled(rect, round, theme::PANEL());
        let body = Rect::from_min_max(pos2(x(a), rect.top()), pos2(x(b), rect.bottom()));
        p.rect_filled(body, CornerRadius::same(4), c.color.gamma_multiply(0.14));
        if let Some(g) = &c.song.grid {
            let px = f64::from(rect.width()) / secs * 60.0 / g.bpm;
            let every = if px >= 12.0 { 1 } else { 4 };
            for k in g.beat(from).ceil() as i64..=g.beat(from + secs).floor() as i64 {
                if k.rem_euclid(every) == 0 && f64::from(every as i32) * px >= 6.0 {
                    p.vline(x(g.time(k as f64)), rect.y_range(), Stroke::new(1.0, if k.rem_euclid(4) == 0 { theme::BORDER_STRONG() } else { theme::BORDER() }));
                }
            }
        }
        let wave = rect.shrink2(Vec2::new(0.0, 6.0));
        let peak = |l: f32, r: f32| c.song.peak(c.part, at(l), at(r));
        deck::paint_wave(&p, wave, theme::FAINT().gamma_multiply(0.5), peak);
        deck::paint_wave(&p.with_clip_rect(body.intersect(rect)), wave, c.color, peak);
        if let Some(n) = c.now {
            p.vline(x(n), rect.y_range(), Stroke::new(1.5, theme::TEXT()));
        }
        for (s, start) in [(a, true), (b, false)] {
            let w = if hot == Some(start) { 3.0 } else { 2.0 };
            p.vline(x(s), rect.y_range(), Stroke::new(w, theme::TEXT()));
            p.rect_filled(Rect::from_center_size(pos2(x(s), rect.center().y), Vec2::new(w + 5.0, 20.0)), CornerRadius::same(3), theme::TEXT());
        }
        p.rect_stroke(rect, round, Stroke::new(1.0, theme::BORDER()), StrokeKind::Inside);
        resp.on_hover_text_at_pointer(t!("Versleep het begin of het eind", "Drag the start or the end"));
        (out, done)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_time_can_be_typed_in_two_ways() {
        assert_eq!((parse_time("1:02,5"), parse_time("62.5"), parse_time(" 0:07 ")), (Some(62.5), Some(62.5), Some(7.0)));
        assert_eq!(parse_time("straks"), None);
        assert_eq!((time_text(62.5), time_text(59.999)), ("1:02,50".into(), "1:00,00".into()));
    }

    #[test]
    fn a_piece_never_turns_inside_out() {
        assert_eq!(pull((1.0, 2.0), true, 5.0), (1.98, 2.0));
        assert_eq!(pull((1.0, 2.0), false, 0.0), (1.0, 1.02));
        assert_eq!(pull((1.0, 2.0), false, 3.0), (1.0, 3.0));
    }

    #[test]
    fn there_is_room_to_make_it_longer() {
        let (from, secs) = around((4.0, 8.0), 100.0);
        assert_eq!((from, from + secs), (3.0, 9.0));
        assert_eq!(around((0.0, 4.0), 4.0), (0.0, 4.0));
    }
}
