//! Noten van een loop of clip bekijken en aanpassen: klik zet een noot, sleep verplaatst hem, aan de
//! rechterkant slepen maakt hem langer, rechts klikken haalt hem weg.

use super::theme::{self, icon};
use super::timeline::{SNAPS, snap_name};
use super::{App, library};
use crate::audio::instruments::{self, Sound};
use crate::mix::{BAR, Clip, Content, Note, Pattern, Session};
use crate::samples;
use eframe::egui::{self, Align2, Color32, CornerRadius, CursorIcon, FontId, Pos2, Rect, Sense, Stroke, StrokeKind, Vec2, pos2};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    Clip(u32),
    Slot(usize, usize),
}

pub struct NotesEdit {
    target: Target,
    /// Hoogste toets in beeld.
    top: f32,
    snap: usize,
    /// Net geopend: de klik die hem opende telt niet als klik ernaast.
    fresh: bool,
    sel: Option<usize>,
    /// (noot, rechterkant, waar je hem vasthebt in tellen, noot zoals hij was)
    drag: Option<(usize, bool, f64, Note)>,
}

const ROW: f32 = 17.0;
const KEYS: f32 = 92.0;
const NAMES: [&str; 12] = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];

pub fn note_name(key: u8) -> String {
    format!("{}{}", NAMES[key as usize % 12], i32::from(key) / 12 - 1)
}

fn black(key: u8) -> bool {
    matches!(key % 12, 1 | 3 | 6 | 8 | 10)
}

impl Session {
    fn at(&self, t: Target) -> Option<(usize, &Clip)> {
        match t {
            Target::Clip(id) => self.find(id),
            Target::Slot(l, s) => Some((l, self.lanes.get(l)?.slot(s)?)),
        }
    }

    fn pattern_mut(&mut self, t: Target) -> Option<&mut Pattern> {
        let c = match t {
            Target::Clip(id) => self.find_mut(id)?,
            Target::Slot(l, s) => self.lanes.get_mut(l)?.slots.get_mut(s)?.as_mut()?,
        };
        match &mut c.content {
            Content::Notes(p) => Some(p),
            Content::Audio(_) => None,
        }
    }
}

/// De rijen van boven naar onder: bij drums alleen wat er bestaat, anders alle toetsen.
fn rows(sound: &Sound, pat: &Pattern, board: &[(u8, String)]) -> Vec<(u8, String)> {
    let mut v: Vec<(u8, String)> = match sound {
        Sound::Board { .. } => board.to_vec(),
        s if s.is_drum() => (35..=81).filter_map(|k| Some((k, instruments::drum_name(k)?.to_string()))).collect(),
        _ => (12..=108).map(|k| (k, note_name(k))).collect(),
    };
    for n in &pat.notes {
        if !v.iter().any(|r| r.0 == n.key) {
            v.push((n.key, note_name(n.key)));
        }
    }
    v.sort_by_key(|r| std::cmp::Reverse(r.0));
    v
}

impl App {
    pub(super) fn looper_edit_notes(&mut self, target: Target) {
        self.looper.notes = Some(NotesEdit { target, top: -1.0, snap: 3, fresh: true, sel: None, drag: None });
    }

    pub(super) fn notes_window(&mut self, ctx: &egui::Context) {
        let Some(mut e) = self.looper.notes.take() else { return };
        let Some((lane, clip)) = self.looper.session.at(e.target).map(|(l, c)| (l, c.clone())) else { return };
        let Some(mut pat) = clip.notes().cloned() else { return };
        let (sound, color) = (self.looper.session.lanes[lane].sound.clone(), theme::led(self.looper.session.lanes[lane].color));
        let board: Vec<(u8, String)> = match &sound {
            Sound::Board { id, .. } => self.looper.board_names(id),
            _ => Vec::new(),
        };
        let rows = rows(&sound, &pat, &board);
        let size = ctx.content_rect().size();
        let (w, h) = ((size.x - 120.0).clamp(560.0, 1100.0), (size.y - 220.0).clamp(300.0, 560.0));
        let mut close = false;
        let mut heard = None;
        let resp = theme::modal(ctx, "padplay_notes").show(ctx, |ui| {
            ui.set_width(w);
            theme::toolbar(ui, &clip.name, &crate::i18n::count(pat.notes.len(), t!("noot", "note"), t!("noten", "notes")), |ui| {
                if theme::primary_button(ui, icon::CHECK, t!("Klaar", "Done")).clicked() {
                    close = true;
                }
                if theme::button(ui, icon::GRID, t!("Strak op de maat", "Tighten to the beat"))
                    .on_hover_text(t!("Alle noten naar de dichtstbijzijnde streep", "Move all notes to the nearest line"))
                    .clicked()
                {
                    pat.quantize(SNAPS[e.snap].max(0.25));
                }
                theme::dropdown(ui, "notes_snap", snap_name(e.snap), 100.0, |ui| {
                    for i in 0..SNAPS.len() {
                        if ui.selectable_label(i == e.snap, snap_name(i)).clicked() {
                            e.snap = i;
                            ui.close();
                        }
                    }
                });
                for (ic, up, tip) in [(icon::UP, 12, t!("Een octaaf hoger", "One octave up")), (icon::DOWN, -12, t!("Een octaaf lager", "One octave down"))] {
                    if !sound.is_drum() && theme::icon_button_sized(ui, ic, tip, theme::CONTROL_H, false).clicked() {
                        pat.transpose(up);
                    }
                }
            });
            ui.add_space(10.0);
            let (area, _) = ui.allocate_exact_size(Vec2::new(w, h), Sense::hover());
            let head = self.looper.notes_playhead(e.target, &clip);
            heard = notes_grid(ui, area, &mut e, &mut pat, &rows, color, head);
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                if super::deck::play_button(ui, self.looper.playing, t!("Afspelen of stoppen (spatie)", "Play or stop (space)")) {
                    self.looper_play();
                }
                if let Some(n) = e.sel.and_then(|i| pat.notes.get_mut(i)) {
                    let mut v = f32::from(n.vel);
                    ui.label(theme::small_label(t!("Aanslag", "Velocity")));
                    if theme::number(ui, &mut v, 1.0..=127.0, 0, "") {
                        n.vel = v as u8;
                    }
                } else {
                    ui.label(theme::small_label(t!("Klik om een noot te zetten · sleep om te verplaatsen · rechts klikken haalt weg", "Click to place a note · drag to move · right-click removes")));
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let mut bars = (pat.period / BAR) as f32;
                    if theme::number(ui, &mut bars, 1.0..=32.0, 0, "") {
                        pat.period = f64::from(bars.round()) * BAR;
                    }
                    ui.label(theme::small_label(t!("Maten", "Bars")));
                });
            });
        });
        if let Some(key) = heard {
            self.looper_preview(lane, key);
        }
        let longer = pat.period;
        if clip.notes() != Some(&pat) {
            if let Some(p) = self.looper.session.pattern_mut(e.target) {
                *p = pat;
            }
            // Een clip die precies zijn loop lang was, groeit mee.
            if let Target::Clip(id) = e.target
                && clip.offset == 0.0
                && clip.len == clip.period()
                && longer != clip.len
                && let Some(c) = self.looper.session.find_mut(id)
            {
                c.len = longer;
                let to = c.end();
                self.looper.session.make_room(lane, clip.start, to, &[id]);
            }
        }
        if !close && (std::mem::take(&mut e.fresh) || !resp.should_close()) {
            self.looper.notes = Some(e);
        }
    }
}

/// Het raster. Geeft een toets terug die even moet klinken.
fn notes_grid(ui: &mut egui::Ui, area: Rect, e: &mut NotesEdit, pat: &mut Pattern, rows: &[(u8, String)], color: Color32, head: Option<f64>) -> Option<u8> {
    let seen = (area.height() / ROW).floor();
    let last = (rows.len() as f32 - seen).max(0.0);
    if e.top < 0.0 {
        // Openen op de noten die er zijn, anders rond de middelste C of de kick.
        let mid = if pat.notes.is_empty() { None } else { Some(pat.notes.iter().map(|n| f32::from(n.key)).sum::<f32>() / pat.notes.len() as f32) };
        let mid = mid.unwrap_or(if rows.len() > 80 { 60.0 } else { 36.0 });
        let at = rows.iter().position(|r| f32::from(r.0) <= mid).unwrap_or(rows.len());
        e.top = at as f32 - seen / 2.0;
    }
    let r = ui.interact(area, ui.scope_id().with("notes"), Sense::click_and_drag());
    if r.contains_pointer() {
        e.top -= ui.input(|i| i.smooth_scroll_delta().y) / ROW;
    }
    e.top = e.top.clamp(0.0, last);
    let grid = Rect::from_min_max(pos2(area.left() + KEYS, area.top()), area.max);
    let period = pat.period.max(1.0);
    let px = grid.width() / period as f32;
    let x = |b: f64| grid.left() + b as f32 * px;
    let y = |row: usize| area.top() + (row as f32 - e.top) * ROW;
    let p = ui.painter_at(area);
    p.rect_filled(area, CornerRadius::same(6), theme::BG());
    for (i, (key, name)) in rows.iter().enumerate().skip(e.top as usize).take(seen as usize + 2) {
        let q = Rect::from_min_size(pos2(grid.left(), y(i)), Vec2::new(grid.width(), ROW));
        if black(*key) && rows.len() > 80 {
            p.rect_filled(q, 0.0, theme::line(0.05));
        }
        p.hline(area.x_range(), q.bottom(), Stroke::new(1.0, theme::line(if key % 12 == 0 { 0.12 } else { 0.04 })));
        let font = FontId::proportional(10.5);
        p.text(
            pos2(area.left() + 8.0, q.center().y),
            Align2::LEFT_CENTER,
            library::fit(ui, name, &font, KEYS - 14.0),
            font,
            if key % 12 == 0 || rows.len() < 80 { theme::TEXT() } else { theme::FAINT() },
        );
    }
    let step = if px > 60.0 {
        0.25
    } else if px > 14.0 {
        1.0
    } else {
        BAR
    };
    let mut b = 0.0;
    while b <= period {
        let a = if (b / BAR).fract() < 1e-6 {
            0.2
        } else if b.fract() < 1e-6 {
            0.1
        } else {
            0.04
        };
        p.vline(x(b), area.y_range(), Stroke::new(1.0, theme::line(a)));
        b += step;
    }
    let row_of = |key: u8| rows.iter().position(|r| r.0 == key);
    let rect_of = |n: &Note| row_of(n.key).map(|i| Rect::from_min_max(pos2(x(n.at), y(i) + 1.0), pos2((x(n.at + n.len)).max(x(n.at) + 5.0).min(grid.right()), y(i) + ROW - 1.0)));
    let q = p.with_clip_rect(grid.intersect(p.clip_rect()));
    for (i, n) in pat.notes.iter().enumerate() {
        if let Some(r) = rect_of(n) {
            q.rect_filled(r, CornerRadius::same(3), color.gamma_multiply(0.4 + 0.6 * f32::from(n.vel) / 127.0));
            if e.sel == Some(i) {
                q.rect_stroke(r, CornerRadius::same(3), Stroke::new(1.5, theme::TEXT()), StrokeKind::Inside);
            }
        }
    }
    if let Some(b) = head {
        q.vline(x(b.rem_euclid(period)), area.y_range(), Stroke::new(1.5, theme::TEXT()));
    }
    let hit = |at: Pos2| pat.notes.iter().enumerate().rev().find_map(|(i, n)| rect_of(n).filter(|r| r.contains(at)).map(|r| (i, r.right() - at.x < (r.width() * 0.35).min(7.0))));
    let snap = SNAPS[e.snap];
    let to = |b: f64, down: bool| {
        if snap <= 0.0 {
            b
        } else if down {
            (b / snap + 1e-6).floor() * snap
        } else {
            (b / snap).round() * snap
        }
    };
    let beat = |at: Pos2| f64::from((at.x - grid.left()) / px);
    let row = |at: Pos2| rows.get((((at.y - area.top()) / ROW) + e.top).max(0.0) as usize).map(|r| r.0);
    let mut heard = None;
    let pos = r.interact_pointer_pos();

    if r.drag_started_by(egui::PointerButton::Primary)
        && let Some(at) = ui.input(|i| i.pointer.press_origin()).filter(|a| grid.contains(*a))
    {
        e.drag = hit(at).map(|(i, edge)| (i, edge, beat(at), pat.notes[i]));
        e.sel = e.drag.map(|d| d.0);
    }
    if let (Some((i, edge, from, was)), Some(at)) = (e.drag, pos) {
        let key = row(at);
        if let Some(n) = pat.notes.get_mut(i) {
            let old = n.key;
            if edge {
                n.len = resized(to(was.at + was.len + beat(at) - from, false) - was.at, snap, period - was.at);
            } else {
                n.at = to(was.at + beat(at) - from, false).clamp(0.0, period - 0.05);
                n.key = key.unwrap_or(n.key);
            }
            if n.key != old {
                heard = Some(n.key);
            }
        }
        if r.drag_stopped() {
            e.drag = None;
        }
    } else if r.clicked()
        && let Some(at) = pos
    {
        if at.x < grid.left() {
            heard = row(at);
        } else if let Some((i, _)) = hit(at) {
            e.sel = Some(i);
            heard = Some(pat.notes[i].key);
        } else if let Some(key) = row(at) {
            let at = to(beat(at), true).clamp(0.0, period - 0.05);
            let ch = pat.notes.first().map_or(0, |n| n.ch);
            pat.notes.push(Note { at, len: if snap > 0.0 { snap.min(period - at) } else { 0.5 }, key, vel: 100, ch });
            e.sel = Some(pat.notes.len() - 1);
            heard = Some(key);
        }
    } else if r.secondary_clicked()
        && let Some((i, _)) = pos.and_then(hit)
    {
        pat.notes.remove(i);
        e.sel = None;
    }
    if e.drag.is_none()
        && let Some((_, edge)) = ui.input(|i| i.pointer.hover_pos()).filter(|a| r.hovered() && grid.contains(*a)).and_then(|at| {
            // Na een wijziging hierboven opnieuw kijken.
            pat.notes.iter().find_map(|n| rect_of(n).filter(|r| r.contains(at)).map(|r| ((), r.right() - at.x < (r.width() * 0.35).min(7.0))))
        })
    {
        ui.ctx().set_cursor_icon(if edge { CursorIcon::ResizeHorizontal } else { CursorIcon::Grab });
    }
    heard
}

/// Namen van de pads op een sampleboard, als rijen.
pub fn board_rows(id: &str) -> Vec<(u8, String)> {
    samples::load(id).map(|b| b.pads.iter().map(|p| (samples::pad_note(p.pad), p.name.clone())).collect()).unwrap_or_default()
}

/// Nieuwe lengte van een noot bij het uitrekken: minstens één rasterstap, maar nooit voorbij het
/// einde van de loop (`room` tellen verderop).
fn resized(len: f64, snap: f64, room: f64) -> f64 {
    len.max(snap.max(0.06)).min(room.max(0.05))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_note_near_the_end_can_still_be_resized() {
        // Rasterstap van een tel, maar nog een kwart tel over tot het einde van de loop.
        assert_eq!(resized(2.0, 1.0, 0.25), 0.25);
        assert_eq!(resized(0.0, 0.25, 3.0), 0.25);
        assert_eq!(resized(9.0, 0.25, 3.0), 3.0);
    }

    #[test]
    fn every_note_has_a_row() {
        let pat = Pattern { period: 4.0, notes: vec![Note { at: 0.0, len: 1.0, key: 5, vel: 90, ch: 0 }], voices: Vec::new() };
        let melodic = rows(&Sound::Synth(instruments::Synth::Piano), &pat, &[]);
        assert!(melodic.iter().any(|r| r.0 == 5) && melodic.windows(2).all(|w| w[0].0 > w[1].0));
        let drums = rows(&Sound::Drums, &pat, &[]);
        assert!(drums.iter().any(|r| r.0 == 36) && drums.len() < 60);
        assert_eq!(note_name(60), "C4");
    }
}
