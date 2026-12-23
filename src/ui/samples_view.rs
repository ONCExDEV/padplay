//! Het scherm van Samples. Boven het hele liedje om een stuk te kiezen; daaronder links de Launchpad en
//! rechts daarvan, op dezelfde hoogte, per soort waar hij in het liedje zit. Onderin wat je met het
//! gekozen stuk of de gekozen pad doet.

use super::App;
use super::deck::{self, Facts};
use super::pad_view::{self, Guide, PadOptions};
use super::samples::{Grab, Pick, TOP, Wide};
use super::theme::{self, icon};
use crate::device::{Pad, PadEvent, Rgb};
use crate::mix::{Grid, Source};
use crate::samples::lay::{Area, Cat, Cut, EVERYTHING, Heard, LEAD, Wish};
use crate::samples::rhythm::{self, Patterns};
use crate::samples::{PadMode, SamplePad, from_bottom, is_beat};
use crate::song::parts::Part;
use crate::util::fmt_time;
use eframe::egui::{self, Align2, Color32, CornerRadius, CursorIcon, FontId, PointerButton, Rect, RichText, Sense, Stroke, StrokeKind, Vec2, pos2};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

/// Hoogte van het vak onderin.
const PANEL_H: f32 = 104.0;
/// Breedte van de namen naast de Launchpad.
const NAMES_W: f32 = 92.0;

/// Welke stapgrootte (tellen) past bij deze zoom.
fn snap_step(px_per_beat: f64) -> f64 {
    [0.0625, 0.125, 0.25, 0.5, 1.0, 4.0].into_iter().find(|s| s * px_per_beat >= 14.0).unwrap_or(4.0)
}

fn snapped(grid: Option<&Grid>, t: f64, step: f64) -> f64 {
    grid.map_or(t, |g| g.time((g.beat(t) / step).round() * step))
}

/// Seconden naar plek in beeld en terug.
#[derive(Clone, Copy)]
struct Scale {
    left: f32,
    width: f32,
    from: f64,
    secs: f64,
}

impl Scale {
    fn x(&self, t: f64) -> f32 {
        self.left + ((t - self.from) / self.secs) as f32 * self.width
    }

    fn t(&self, x: f32) -> f64 {
        self.from + f64::from((x - self.left) / self.width) * self.secs
    }
}

/// Hoe lang een stuk is: "4 maten", of anders in seconden.
fn length_text(grid: Option<&Grid>, (a, b): (f64, f64)) -> String {
    let bars = grid.map_or(0.0, |g| (g.beat(b) - g.beat(a)) / 4.0);
    match bars.round() {
        n if bars < 0.9 || (bars - n).abs() > 0.03 => format!("{:.1} s", b - a),
        1.0 => "1 maat".into(),
        n => format!("{n:.0} maten"),
    }
}

impl App {
    pub(super) fn samples_screen(&mut self, ui: &mut egui::Ui) {
        if self.samples.maker.is_some() {
            return self.maker_screen(ui);
        }
        let facts = self.samples_facts();
        let title = self.samples.board.name.clone();
        let mut about = vec![match self.samples.board.pads.len() {
            1 => "1 pad".to_string(),
            n => format!("{n} pads"),
        }];
        if let Some(f) = &facts {
            if f.title != title {
                about.push(f.title.clone());
            }
            about.extend(f.grid.as_ref().map(|g| format!("{:.0} BPM", g.bpm)));
            about.extend(f.tone.map(|k| k.name()));
        }
        theme::toolbar(ui, &title, &about.join(" · "), |ui| {
            let (undo, redo) = (!self.samples.back.is_empty(), !self.samples.forward.is_empty());
            if ui.add_enabled_ui(redo, |ui| theme::icon_button_sized(ui, icon::REDO, "Opnieuw (Ctrl+Y)", theme::CONTROL_H, false)).inner.clicked() {
                self.samples_undo(true);
            }
            if ui.add_enabled_ui(undo, |ui| theme::icon_button_sized(ui, icon::UNDO, "Ongedaan maken (Ctrl+Z)", theme::CONTROL_H, false)).inner.clicked() {
                self.samples_undo(false);
            }
            if theme::icon_button_sized(ui, icon::ADD, "Eigen geluidsbestand op een pad zetten (slepen kan ook)", theme::CONTROL_H, false).clicked()
                && let Some(files) = super::dialog::open_many("Geluid kiezen", &[("Geluid", &crate::audio::decode::AUDIO_EXTENSIONS)])
            {
                self.samples_add_files(&files);
            }
            if self.cfg.looper_tab && !self.samples.board.pads.is_empty() && theme::button(ui, icon::LOOP, "Naar de Looper").on_hover_text("Dit bord als spoor in de Looper gebruiken").clicked() {
                self.samples_to_looper();
            }
        });
        ui.add_space(10.0);
        match &facts {
            Some(f) => {
                self.samples_look(ui, f);
                self.samples_transport(ui, f);
                ui.add_space(8.0);
                if f.info.as_ref().is_some_and(|i| !i.apart()) {
                    ui.horizontal(|ui| {
                        self.split_control(ui, &f.path, &f.title);
                        ui.label(theme::small_label("De nieuwe AI haalt ook kick, snare en hi-hat echt los. Je drumpads volgen vanzelf."));
                    });
                    ui.add_space(8.0);
                }
                self.samples_overview(ui, f);
                ui.add_space(10.0);
            }
            None if self.samples.board.song.is_some() => {
                ui.horizontal(|ui| {
                    ui.add(egui::Spinner::new().size(16.0).color(theme::MUTED()));
                    ui.label(theme::small_label("Liedje openen…"));
                });
                ui.add_space(10.0);
            }
            None if self.samples.board.pads.is_empty() => {
                theme::empty_hint(ui, icon::CUT, "Kies een liedje", "Links bij Liedjes. PadPlay haalt de drums, bas, zang en melodie eruit en legt ze op je Launchpad.");
                return;
            }
            None => {}
        }
        self.samples_stage(ui, facts.as_deref());
        ui.add_space(10.0);
        self.samples_panel(ui, facts.as_deref());
    }

    /// Het beeld vloeiend laten meelopen, en de beat van het liedje uitzoeken.
    fn samples_look(&mut self, ui: &egui::Ui, f: &Facts) {
        let s = &mut self.samples;
        if s.patterns.as_ref().is_none_or(|p| p.0 != f.key)
            && let (Some(g), Some(i)) = (&f.grid, &f.info)
        {
            let n = (g.beat(f.duration) / 4.0).ceil().max(0.0) as i64;
            s.patterns = Some((f.key.clone(), Arc::new(rhythm::patterns(&rhythm::bars(&i.hits, g, 0, n)))));
        }
        let limit = |(a, w): (f64, f64)| {
            let w = w.clamp(0.5, f.duration.max(1.0));
            (a.clamp(0.0, (f.duration - w).max(0.0)), w)
        };
        // De muziek loopt door het beeld; het beeld schuift pas mee als het liedje er breder is.
        if s.playing && s.follow && s.grab.is_none() {
            let (from, w) = s.goal.unwrap_or(s.view);
            let ahead = s.cursor - w * 0.3;
            let fits = s.piece.is_some_and(|(a, b)| a >= from - 0.01 && b <= from + w + 0.01);
            if !fits && s.goal.is_none() && (ahead - s.view.0).abs() < w * 0.05 {
                s.view.0 = limit((ahead, w)).0;
            } else if !fits {
                s.goal = Some((ahead, w));
            }
        }
        if let Some(goal) = s.goal.map(limit) {
            let k = 1.0 - (-f64::from(ui.input(|i| i.stable_dt).min(0.05)) * 14.0).exp();
            s.view.0 += (goal.0 - s.view.0) * k;
            s.view.1 += (goal.1 - s.view.1) * k;
            if (goal.0 - s.view.0).abs() + (goal.1 - s.view.1).abs() < s.view.1 * 0.004 {
                s.view = goal;
                s.goal = None;
            }
            ui.ctx().request_repaint();
        }
        s.view = limit(s.view);
    }

    fn samples_transport(&mut self, ui: &mut egui::Ui, f: &Facts) {
        let split = f.info.is_some();
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            if self.samples.song.is_some() {
                let tip = match (self.samples.playing, self.samples.piece) {
                    (true, _) => "Stop (spatie)",
                    (_, Some(_)) => "Dit stuk afspelen, steeds opnieuw (spatie)",
                    _ => "Liedje afspelen (spatie)",
                };
                if deck::play_button(ui, self.samples.playing, tip) {
                    self.samples_play(!self.samples.playing);
                }
            } else {
                ui.add(egui::Spinner::new().size(18.0).color(theme::MUTED()));
                ui.add_space(8.0);
            }
            let (r, _) = ui.allocate_exact_size(Vec2::new(92.0, 32.0), Sense::hover());
            ui.painter().text(
                r.left_center() + Vec2::new(4.0, 0.0),
                Align2::LEFT_CENTER,
                format!("{} / {}", fmt_time(self.samples.cursor), fmt_time(f.duration)),
                FontId::monospace(11.5),
                theme::MUTED(),
            );
            if !split {
                self.split_control(ui, &f.path, &f.title);
                ui.label(theme::small_label("Daarna zie je per klank waar hij zit."));
                return;
            }
            let all = self.samples.focus == EVERYTHING;
            if theme::pill(ui, "Alles", all).on_hover_text("Alles horen en zien").clicked() {
                self.samples.focus = EVERYTHING;
            }
            for (cats, cat) in TOP {
                let on = !all && self.samples.focus & cats != 0;
                let name = if cat == Cat::Beat { "Drums" } else { cat.name() };
                if kind_pill(ui, name, theme::led(cat.color()), on).on_hover_text("Alleen dit horen en zien").clicked() {
                    self.samples_focus(cats);
                }
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let tips = ["Het liedje speelt en de pads lichten op waar elke klank zit", "De pads kondigen aan wat er komt. Kies links wat jij speelt: dat klinkt dan niet meer uit het liedje"];
                if let Some(i) = theme::segmented(ui, &["Meekijken", "Meespelen"], usize::from(self.samples.join), &tips) {
                    self.samples.join = i == 1;
                }
            });
        });
    }

    /// Het hele liedje met zijn delen: klik op een deel of sleep om een stuk te kiezen.
    fn samples_overview(&mut self, ui: &mut egui::Ui, f: &Facts) {
        const NAMES: f32 = 18.0;
        let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 52.0), Sense::click_and_drag());
        let sc = Scale { left: rect.left(), width: rect.width(), from: 0.0, secs: f.duration.max(0.1) };
        let p = ui.painter_at(rect);
        p.rect_filled(rect, CornerRadius::same(6), theme::PANEL());
        let song = Rect::from_min_max(pos2(rect.left(), rect.top() + NAMES), rect.max);
        let a = &f.analysis;
        let hover = resp.hover_pos();
        let mut over = None;
        for (i, x) in a.sections.iter().enumerate() {
            let (t0, t1) = (a.bars.get(x.start_bar).copied().unwrap_or(0.0), a.bar_end(x.end_bar.saturating_sub(1)));
            let r = Rect::from_min_max(pos2(sc.x(t0) + 1.0, rect.top() + 1.0), pos2(sc.x(t1) - 1.0, rect.top() + NAMES - 1.0));
            let same = self.samples.piece.is_some_and(|(p0, p1)| (p0 - t0).abs() < 0.05 && (p1 - t1).abs() < 0.05);
            let hot = hover.is_some_and(|h| r.contains(h));
            if hot {
                over = Some((t0, t1));
            }
            p.rect_filled(
                r,
                CornerRadius::same(4),
                if same {
                    theme::ACCENT_DIM()
                } else if hot {
                    theme::HOVER()
                } else {
                    theme::RAISED()
                },
            );
            let font = FontId::proportional(10.5);
            let name = super::library::fit(ui, &x.name, &font, r.width() - 8.0);
            if r.width() > 24.0 {
                p.text(pos2(r.left() + 5.0, r.center().y), Align2::LEFT_CENTER, name, font, if same { theme::ACCENT() } else { theme::MUTED() });
            }
            if i > 0 {
                p.vline(sc.x(t0), song.y_range(), Stroke::new(1.0, theme::BORDER()));
            }
        }
        deck::paint_wave(&p, song.shrink2(Vec2::new(0.0, 4.0)), theme::MUTED().gamma_multiply(0.55), |x, y| f.peak(None, sc.t(x), sc.t(y)));
        // Wat je hieronder ziet, en het gekozen stuk.
        let (v0, vw) = self.samples.view;
        let seen = Rect::from_min_max(pos2(sc.x(v0), song.top()), pos2(sc.x(v0 + vw).max(sc.x(v0) + 2.0), song.bottom()));
        p.rect_filled(seen, CornerRadius::same(3), theme::TEXT().gamma_multiply(0.08));
        if let Some((x, y)) = self.samples.piece {
            let r = Rect::from_min_max(pos2(sc.x(x), song.top()), pos2(sc.x(y).max(sc.x(x) + 2.0), song.bottom() - 0.5));
            p.rect(r, CornerRadius::same(3), theme::ACCENT().gamma_multiply(0.2), Stroke::new(1.5, theme::ACCENT()), StrokeKind::Inside);
        }
        p.vline(sc.x(self.samples.cursor), song.y_range(), Stroke::new(1.5, theme::TEXT()));

        // Rechts slepen: wat je hieronder ziet schuift mee.
        let by = f64::from(pan_by(ui, &resp) / rect.width()) * f.duration;
        self.samples_pan(f, by);
        if resp.drag_started_by(PointerButton::Primary)
            && let Some(o) = ui.input(|i| i.pointer.press_origin())
        {
            self.samples.grab = Some(Grab::New(sc.t(o.x)));
        }
        if resp.dragged_by(PointerButton::Primary)
            && let (Some(Grab::New(o)), Some(q)) = (self.samples.grab, resp.interact_pointer_pos())
        {
            // Hier altijd hele maten.
            let t = sc.t(q.x).clamp(0.0, f.duration);
            let (lo, hi) = (snapped(f.grid.as_ref(), o.min(t), 4.0).max(0.0), snapped(f.grid.as_ref(), o.max(t), 4.0).min(f.duration));
            if hi - lo > 0.05 {
                self.samples.choose(Some((lo, hi)));
            }
        }
        if resp.drag_stopped() {
            self.samples.grab = None;
        }
        if resp.clicked()
            && let Some(q) = resp.interact_pointer_pos()
        {
            if let Some(part) = over {
                let same = self.samples.piece == Some(part);
                self.samples.choose((!same).then_some(part));
            } else {
                let t = sc.t(q.x).clamp(0.0, f.duration);
                if self.samples.piece.is_some_and(|(x, y)| !(x..y).contains(&t)) {
                    self.samples.choose(None);
                }
                self.samples_seek(t);
                let w = self.samples.view.1;
                self.samples.goal = Some((t - w * 0.3, w));
            }
        }
        resp.on_hover_text_at_pointer("Klik op een deel, of sleep over de golf om een stuk te kiezen");
    }

    pub(super) fn samples_seek(&mut self, t: f64) {
        self.samples.cursor = t;
        self.samples.follow = true;
        if self.samples.playing
            && let Some(a) = &self.game.audio
        {
            a.rack_play((t * f64::from(a.sample_rate)) as u64);
        }
    }

    /// De Launchpad met ernaast, rij voor rij, waar elke klank in het liedje zit.
    fn samples_stage(&mut self, ui: &mut egui::Ui, f: Option<&Facts>) {
        let room = (ui.available_height() - PANEL_H - 12.0).max(180.0);
        let size = room.min(if f.is_some() { ui.available_width() * 0.46 } else { ui.available_width() }).min(620.0);
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 10.0;
            let pad = self.samples_launchpad(ui, size);
            if let Some(f) = f {
                let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), size), Sense::hover());
                self.samples_rows(ui, f, rect, pad);
            }
        });
    }

    fn samples_launchpad(&mut self, ui: &mut egui::Ui, size: f32) -> Rect {
        let frame = self.device_frame.clone();
        let s = &self.samples;
        let names: HashMap<Pad, String> = s.board.pads.iter().filter(|p| s.focused(p)).map(|p| (p.pad, if p.beat.is_some() { p.name.replace("Mijn beat", "Mijn") } else { p.name.clone() })).collect();
        let selected: Vec<Pad> = s.sel.into_iter().collect();
        let name = |p: Pad| names.get(&p).cloned();
        // Meespelen: een ring krimpt naar de pad tot het moment dat je moet drukken.
        let lead = self.samples_beat();
        let mut guides: Vec<Guide> = if s.join && s.playing {
            let coming = |p: &&SamplePad| s.focused(p) && s.is_from_song(p) && p.end - p.start < 2.5;
            s.board
                .pads
                .iter()
                .filter(coming)
                .filter_map(|p| Some(Guide { pad: p.pad, progress: 1.0 - (p.coming(s.cursor).filter(|c| *c < lead)? / lead) as f32, color: theme::led(p.color) }))
                .collect()
        } else {
            Vec::new()
        };
        // Niet meer dan je kunt volgen: de eerste drie.
        guides.sort_by(|a, b| b.progress.total_cmp(&a.progress));
        guides.truncate(3);
        let groups = s.board.sets();
        let opts = PadOptions { guides: &guides, selected: &selected, pad_name: Some(&name), groups: &groups, ..Default::default() };
        let r = pad_view::launchpad(ui, &frame, size, &mut self.samples.pads, &opts);
        for p in &r.pressed {
            let had = self.samples.board.at(*p).is_some();
            self.samples_event(PadEvent { pad: *p, pressed: true, velocity: 110 });
            if p.is_grid() && had {
                self.samples_select(Some(*p));
            } else if p.is_grid() && self.samples.board.at(*p).is_none() {
                self.samples.sel = None;
            }
        }
        for p in &r.released {
            self.samples_event(PadEvent { pad: *p, pressed: false, velocity: 0 });
        }
        if let Some((a, b)) = r.dragged.filter(|(a, b)| a.is_grid() && b.is_grid()) {
            self.samples_swap(a, b);
        }
        let Some(resp) = &r.response else { return Rect::NOTHING };
        if let Some(p) = r.secondary.filter(|p| self.samples.board.at(*p).is_some()) {
            self.samples_select(Some(p));
        }
        let at = self.samples.sel;
        resp.context_menu(|ui| {
            if ui.add_enabled(at.is_some(), egui::Button::new(theme::icon_text(icon::DELETE, "Van de pad halen"))).clicked()
                && let Some(p) = at
            {
                self.samples_remove(p);
            }
            if ui.button(theme::icon_text(icon::CLOSE, "Alle pads leegmaken")).clicked() {
                self.samples_silence();
                self.samples.board.pads.clear();
                self.samples.sel = None;
            }
        });
        resp.rect
    }

    fn samples_rows(&mut self, ui: &mut egui::Ui, f: &Facts, all: Rect, device: Rect) {
        // Elke rij even hoog als de rij pads ernaast.
        let (top, bottom) = (pad_view::pad_center(device, from_bottom(0, 7)).y, pad_view::pad_center(device, from_bottom(0, 0)).y);
        let h = (bottom - top) / 7.0;
        let area = Rect::from_min_max(pos2(all.left() + NAMES_W, top - h / 2.0), pos2(all.right(), bottom + h / 2.0));
        let ruler = Rect::from_min_max(pos2(area.left(), area.top() - 20.0), pos2(area.right(), area.top()));
        let resp = ui.interact(ruler.union(area), ui.scope_id().with("sample_rows"), Sense::click_and_drag());
        self.samples_zoom(ui, f, &resp, area);
        // Rechts slepen: het liedje schuift met de muis mee.
        let by = f64::from(pan_by(ui, &resp) / area.width()) * self.samples.view.1;
        self.samples_pan(f, -by);
        let sc = Scale { left: area.left(), width: area.width(), from: self.samples.view.0, secs: self.samples.view.1 };
        let p = ui.painter_at(all);
        p.rect_filled(area, CornerRadius::same(6), theme::PANEL());
        let row = |c: Cat| Rect::from_min_size(pos2(area.left(), area.top() + (7 - c as usize) as f32 * h), Vec2::new(area.width(), h));
        self.samples_bar_lines(&p, f, area, ruler, &sc);
        let inner = p.with_clip_rect(area.intersect(p.clip_rect()));
        if f.info.is_none() {
            deck::paint_wave(&inner, area.shrink2(Vec2::new(0.0, h)), theme::ACCENT().gamma_multiply(0.7), |a, b| f.peak(None, sc.t(a), sc.t(b)));
        } else {
            for c in Cat::ALL {
                let r = row(c);
                if c != Cat::Vocals {
                    p.hline(area.x_range(), r.top(), Stroke::new(1.0, theme::BG()));
                }
                self.samples_name(ui, c, Rect::from_min_max(pos2(all.left(), r.top()), pos2(area.left() - 6.0, r.bottom())));
                self.samples_row(&inner, f, c, r, &sc);
            }
        }
        self.samples_marks(&inner, f, area, &row, &sc);
        let x = sc.x(self.samples.cursor);
        if area.x_range().contains(x) {
            p.vline(x, ruler.top() + 6.0..=area.bottom(), Stroke::new(1.5, theme::TEXT()));
            p.circle_filled(pos2(x, ruler.top() + 7.0), 3.5, theme::TEXT());
        }
        self.samples_grab(ui, f, &resp, area, h, &sc);
    }

    /// Het beeld `by` seconden verschuiven; het blijft daarna waar je het neerzet.
    fn samples_pan(&mut self, f: &Facts, by: f64) {
        if by != 0.0 {
            let s = &mut self.samples;
            s.view.0 = (s.view.0 + by).clamp(0.0, (f.duration - s.view.1).max(0.0));
            (s.goal, s.follow) = (None, false);
        }
    }

    /// Scrollen = zoomen rond de muis, opzij = schuiven.
    fn samples_zoom(&mut self, ui: &egui::Ui, f: &Facts, resp: &egui::Response, area: Rect) {
        let Some(p) = resp.hover_pos() else { return };
        let (d, zoom) = ui.input(|i| (i.smooth_scroll_delta(), i.zoom_delta()));
        if d == Vec2::ZERO && zoom == 1.0 {
            return;
        }
        let s = &mut self.samples;
        let k = f64::from((p.x - area.left()) / area.width());
        let at = s.view.0 + k * s.view.1;
        let factor = if zoom != 1.0 { 1.0 / f64::from(zoom) } else { (-f64::from(d.y) * 0.004).exp() };
        let w = (s.view.1 * factor).clamp(0.5, f.duration.max(1.0));
        s.view = ((at - k * w - f64::from(d.x / area.width()) * w).clamp(0.0, (f.duration - w).max(0.0)), w);
        s.goal = None;
        // Zelf geschoven: het beeld blijft waar je het neerzet.
        s.follow &= d.x == 0.0;
    }

    fn samples_bar_lines(&self, p: &egui::Painter, f: &Facts, area: Rect, ruler: Rect, sc: &Scale) {
        let Some(g) = &f.grid else { return };
        let px = f64::from(sc.width) / sc.secs * 60.0 / g.bpm;
        let (a, b) = (g.beat(sc.from).floor() as i64, g.beat(sc.from + sc.secs).ceil() as i64);
        let every = [4, 8, 16, 32, 64, 128].into_iter().find(|k| f64::from(*k) * px >= 40.0).unwrap_or(256);
        for k in a..=b {
            let bar = k.rem_euclid(4) == 0;
            let numbered = k >= 0 && k.rem_euclid(i64::from(every)) == 0;
            if !bar && px < 12.0 || bar && !numbered && 4.0 * px < 6.0 {
                continue;
            }
            let x = sc.x(g.time(k as f64));
            if !area.x_range().contains(x) {
                continue;
            }
            p.vline(x, area.y_range(), Stroke::new(1.0, if bar { theme::BORDER_STRONG() } else { theme::BORDER() }));
            if numbered {
                p.text(pos2(x + 4.0, ruler.center().y), Align2::LEFT_CENTER, format!("maat {}", k / 4 + 1), FontId::proportional(10.0), theme::FAINT());
            } else if !bar && px >= 34.0 {
                p.text(pos2(x + 4.0, ruler.center().y), Align2::LEFT_CENTER, format!("{}", k.rem_euclid(4) + 1), FontId::proportional(9.5), theme::FAINT().gamma_multiply(0.7));
            }
        }
    }

    /// De naam van een rij is ook de knop om alleen die soort te horen.
    fn samples_name(&mut self, ui: &egui::Ui, c: Cat, r: Rect) {
        let resp = ui.interact(r, ui.scope_id().with(("sample_kind", c as u8)), Sense::click());
        let on = c.within(self.samples.focus);
        let p = ui.painter();
        if resp.hovered() {
            p.rect_filled(r.shrink2(Vec2::new(0.0, 2.0)), CornerRadius::same(5), theme::HOVER());
        }
        p.circle_filled(pos2(r.left() + 10.0, r.center().y), 4.0, theme::led(c.color()).gamma_multiply(if on { 1.0 } else { 0.3 }));
        p.text(pos2(r.left() + 20.0, r.center().y), Align2::LEFT_CENTER, c.name(), FontId::proportional(12.0), if on { theme::TEXT() } else { theme::FAINT() });
        resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, on, c.name()));
        if resp.on_hover_text(format!("{}\nKlik = alleen dit horen en zien", c.help())).clicked() {
            self.samples_focus(c.bit());
        }
    }

    fn samples_row(&self, p: &egui::Painter, f: &Facts, c: Cat, r: Rect, sc: &Scale) {
        let s = &self.samples;
        let on = c.within(s.focus);
        let col = theme::led(c.color()).gamma_multiply(if on { 1.0 } else { 0.22 });
        let seen = sc.from - 0.5..sc.from + sc.secs + 0.1;
        let sel = s.sel.and_then(|q| s.board.at(q)).map(|i| &s.board.pads[i]).filter(|q| s.is_from_song(q) && Cat::of(q) == Some(c));
        let chosen = |t: f64| sel.is_some_and(|q| if q.is_part() { (q.start - 0.03..q.end - 0.03).contains(&t) } else { q.moments().iter().any(|m| (m - t).abs() < 0.03) });
        if let (Some(kind), Some(info)) = (c.kind(), &f.info) {
            // Het eigen spoor erachter: zo zie je hoe lang een klap doorklinkt en waar je kunt knippen.
            if info.apart() {
                deck::paint_wave(p, r.shrink2(Vec2::new(0.0, 3.0)), col.gamma_multiply(0.3), |a, b| f.peak(Some(c.own_part(true)), sc.t(a), sc.t(b)));
            }
            let from = info.hits.partition_point(|h| h.time < seen.start);
            // Net zo breed als een zestiende toelaat, zodat snelle hi-hats los blijven.
            let step = (f.grid.as_ref().map_or(0.12, |g| 15.0 / g.bpm) / sc.secs) as f32 * sc.width;
            let w = (step * 0.62).clamp(2.0, 12.0);
            for h in info.hits[from..].iter().take_while(|h| h.time < seen.end).filter(|h| h.kind == kind) {
                // De klap die net klonk springt op en zakt terug.
                let since = s.cursor - h.time;
                let hot = if s.playing && (0.0..0.4).contains(&since) { (-since * 9.0).exp() as f32 } else { 0.0 };
                let half = r.height() * (0.14 + 0.2 * h.strength.clamp(0.0, 1.0) + 0.12 * hot);
                let x = sc.x(h.time);
                let b = Rect::from_min_max(pos2(x, r.center().y - half), pos2(x + w * (1.0 + 0.5 * hot), r.center().y + half));
                let dim = if sel.is_some() && !chosen(h.time) { 0.3 } else { 0.55 + 0.45 * hot };
                p.rect_filled(b, CornerRadius::same((w * 0.35) as u8), if chosen(h.time) { col } else { col.gamma_multiply(dim) });
            }
            return;
        }
        if c != Cat::Beat {
            deck::paint_wave(p, r.shrink2(Vec2::new(0.0, 3.0)), col.gamma_multiply(0.75), |a, b| f.peak(Some(c.part()), sc.t(a), sc.t(b)));
            return;
        }
        // Beat: elke maat een blok; dezelfde letter is dezelfde beat.
        let (Some((_, pat)), Some(g)) = (&s.patterns, &f.grid) else { return };
        let pat: &Patterns = pat;
        let first = (g.beat(sc.from) / 4.0).floor().max(0.0) as usize;
        for (k, of) in pat.of.iter().enumerate().skip(first) {
            let (a, b) = (g.time(k as f64 * 4.0), g.time(k as f64 * 4.0 + 4.0));
            if a > seen.end {
                break;
            }
            let Some(i) = of else { continue };
            let b = Rect::from_min_max(pos2(sc.x(a) + 1.0, r.top() + 4.0), pos2(sc.x(b) - 1.0, r.bottom() - 4.0));
            let now = s.playing && (a..g.time(k as f64 * 4.0 + 4.0)).contains(&s.cursor);
            p.rect_filled(
                b,
                CornerRadius::same(4),
                col.gamma_multiply(if now {
                    0.75
                } else if chosen(a) {
                    0.6
                } else {
                    [0.34, 0.2][i % 2]
                }),
            );
            if b.width() > 14.0 {
                let ink = if now {
                    Color32::WHITE
                } else if on {
                    theme::TEXT()
                } else {
                    theme::FAINT()
                };
                p.text(pos2(b.left() + 6.0, b.center().y), Align2::LEFT_CENTER, rhythm::letter(*i), FontId::new(11.0, theme::semibold()), ink);
            }
        }
    }

    /// Het gekozen stuk, de aangeklikte klank en waar de gekozen pad vandaan komt.
    fn samples_marks(&self, p: &egui::Painter, f: &Facts, area: Rect, row: &dyn Fn(Cat) -> Rect, sc: &Scale) {
        let s = &self.samples;
        if let Some((a, b)) = s.piece {
            let r = Rect::from_min_max(pos2(sc.x(a), area.top()), pos2(sc.x(b), area.bottom()));
            // Wat er niet bij hoort een tint terug.
            let shade = theme::BG().gamma_multiply(0.55);
            p.rect_filled(Rect::from_min_max(area.min, pos2(r.left().max(area.left()), area.bottom())), 0.0, shade);
            p.rect_filled(Rect::from_min_max(pos2(r.right().min(area.right()), area.top()), area.max), 0.0, shade);
            p.rect_stroke(r, CornerRadius::same(4), Stroke::new(1.5, theme::ACCENT()), StrokeKind::Inside);
        }
        let place = |c: Option<Cat>| if f.info.is_some() { c.map_or(area, row) } else { area };
        let bracket = |c: Option<Cat>, a: f64, b: f64, col: Color32| {
            let r = place(c);
            let r = Rect::from_min_max(pos2(sc.x(a), r.top() + 2.0), pos2(sc.x(b).max(sc.x(a) + 3.0), r.bottom() - 2.0));
            p.rect(r, CornerRadius::same(4), col.gamma_multiply(0.15), Stroke::new(1.5, col), StrokeKind::Inside);
        };
        for q in s.board.pads.iter().filter(|q| s.is_from_song(q) && q.end > sc.from && q.start < sc.from + sc.secs) {
            let c = Cat::of(q);
            if s.sel == Some(q.pad) {
                bracket(c, q.start, q.end, theme::TEXT());
            } else if f.info.is_some() && c.is_some_and(|c| c.kind().is_none() && c.within(s.focus)) {
                // Streepje onderin: dit stuk ligt al op een pad.
                let r = place(c);
                p.rect_filled(Rect::from_min_max(pos2(sc.x(q.start) + 1.0, r.bottom() - 4.0), pos2(sc.x(q.end) - 1.0, r.bottom() - 2.0)), 1.0, theme::led(q.color));
            }
        }
        if let Some(o) = &s.one {
            bracket(Some(o.row), o.from, o.to, theme::ACCENT());
        }
    }

    /// Muis in de rijen: een stuk kiezen, een klank aanklikken, randen verslepen, de afspeelkop verzetten.
    fn samples_grab(&mut self, ui: &egui::Ui, f: &Facts, resp: &egui::Response, area: Rect, h: f32, sc: &Scale) {
        let step = f.grid.as_ref().map_or(1.0, |g| snap_step(f64::from(sc.width) / sc.secs * 60.0 / g.bpm));
        let free = ui.input(|i| i.modifiers.alt);
        // Vlak bij een klap: precies het begin daarvan. Anders op de maat.
        let near_hit = |t: f64, row: Option<Cat>| {
            let (kind, info) = (row?.kind()?, f.info.as_ref()?);
            let reach = 7.0 / f64::from(sc.width) * sc.secs;
            let hits = &info.hits[info.hits.partition_point(|h| h.time < t - reach)..];
            hits.iter().take_while(|h| h.time < t + reach).filter(|h| h.kind == kind).map(|h| h.time - if info.apart() { LEAD } else { 0.008 }).min_by(|a, b| (a - t).abs().total_cmp(&(b - t).abs()))
        };
        let snap = |t: f64, row: Option<Cat>| if free { t } else { near_hit(t, row).unwrap_or_else(|| snapped(f.grid.as_ref(), t, step)) }.clamp(0.0, f.duration);
        let cat_at = |y: f32| Cat::ALL[7 - (((y - area.top()) / h).max(0.0) as usize).min(7)];
        let edge = |x: f32, y: f32| {
            let near = |a: f64, b: f64, from: Grab, to: Grab| {
                let (a, b) = ((x - sc.x(a)).abs(), (x - sc.x(b)).abs());
                (a.min(b) < 6.0).then_some(if a < b { from } else { to })
            };
            if y < area.top() {
                return None;
            }
            let s = &self.samples;
            if let Some(o) = s.one.as_ref().filter(|o| f.info.is_none() || o.row == cat_at(y)) {
                return near(o.from, o.to, Grab::OneFrom, Grab::OneTo);
            }
            let pad = s.sel.and_then(|p| s.board.at(p)).map(|i| &s.board.pads[i]).filter(|p| s.is_from_song(p) && p.beat.is_none() && (f.info.is_none() || Cat::of(p) == Some(cat_at(y))));
            pad.and_then(|p| near(p.start, p.end, Grab::PadFrom(p.pad), Grab::PadTo(p.pad))).or_else(|| s.piece.and_then(|(a, b)| near(a, b, Grab::From, Grab::To)))
        };
        if let Some(p) = resp.hover_pos() {
            let panning = resp.dragged() && !resp.dragged_by(PointerButton::Primary);
            ui.ctx().set_cursor_icon(match edge(p.x, p.y) {
                _ if panning => CursorIcon::Grabbing,
                Some(_) => CursorIcon::ResizeHorizontal,
                None => CursorIcon::Default,
            });
        }
        if resp.drag_started_by(PointerButton::Primary)
            && let Some(p) = ui.input(|i| i.pointer.press_origin())
        {
            let row = (f.info.is_some() && p.y >= area.top()).then(|| cat_at(p.y));
            let grab = edge(p.x, p.y).unwrap_or(if p.y < area.top() { Grab::Playhead } else { Grab::New(snap(sc.t(p.x), row)) });
            (self.samples.grab, self.samples.row) = (Some(grab), row);
        }
        if resp.dragged_by(PointerButton::Primary)
            && let (Some(g), Some(p)) = (self.samples.grab, resp.interact_pointer_pos())
        {
            let t = snap(sc.t(p.x), self.samples.row);
            let exact = sc.t(p.x).clamp(0.0, f.duration);
            let s = &mut self.samples;
            if let Some(o) = &mut s.one {
                // Een losse klank knip je op gevoel.
                match g {
                    Grab::OneFrom if exact < o.to - 0.02 => o.from = exact,
                    Grab::OneTo if exact > o.from + 0.02 => o.to = exact,
                    _ => {}
                }
            }
            match (g, &mut s.piece) {
                (Grab::New(o), piece) if (t - o).abs() > 0.02 => {
                    *piece = Some((o.min(t), o.max(t)));
                    (s.sel, s.one) = (None, None);
                }
                (Grab::From, Some(r)) if t < r.1 - 0.05 => r.0 = t,
                (Grab::To, Some(r)) if t > r.0 + 0.05 => r.1 = t,
                (Grab::PadFrom(q) | Grab::PadTo(q), _) => {
                    // Een pad knip je op gevoel: vrij, tenzij hij hele maten speelt.
                    let t = if s.board.at(q).is_some_and(|i| s.board.pads[i].mode == PadMode::Loop) { t } else { sc.t(p.x).clamp(0.0, f.duration) };
                    if let Some(q) = s.board.at(q).map(|i| &mut s.board.pads[i]) {
                        match g {
                            Grab::PadFrom(_) if t < q.end - 0.02 => q.start = t,
                            Grab::PadTo(_) if t > q.start + 0.02 => q.end = t.min(q.start + crate::samples::MAX_SECS),
                            _ => {}
                        }
                        // Een beat en zijn delen blijven even lang, anders lopen ze niet meer gelijk.
                        let (set, start, end) = (q.set, q.start, q.end);
                        s.board.pads.iter_mut().filter(|p| set > 0 && p.set == set).for_each(|p| (p.start, p.end) = (start, end));
                    }
                }
                (Grab::Playhead, _) => self.samples_seek(sc.t(p.x).clamp(0.0, f.duration)),
                _ => {}
            }
        }
        if resp.drag_stopped() {
            match (self.samples.grab.take(), self.samples.piece, self.samples.row) {
                // Een stukje korter dan een maat, in één rij: dat is een losse klank.
                (Some(Grab::New(_)), Some((a, b)), Some(row)) if b - a < f.grid.as_ref().map_or(1.8, |g| 239.0 / g.bpm) => {
                    self.samples.piece = None;
                    self.samples.one = Some(Pick::new(row, (a, b), vec![a]));
                    self.samples_listen(f);
                }
                (Some(Grab::OneFrom | Grab::OneTo), ..) => self.samples_listen(f),
                _ => {}
            }
        }
        let Some(p) = resp.interact_pointer_pos() else { return };
        if resp.double_clicked()
            && let Some(g) = &f.grid
        {
            // Dubbelklik: de hele maat.
            let bar = (g.beat(sc.t(p.x)) / 4.0).floor() * 4.0;
            self.samples.piece = Some((g.time(bar).max(0.0), g.time(bar + 4.0).min(f.duration)));
            (self.samples.sel, self.samples.one) = (None, None);
        } else if resp.clicked() {
            let t = sc.t(p.x).clamp(0.0, f.duration);
            if p.y >= area.top() && self.samples_pick(f, cat_at(p.y), t, sc) {
                return;
            }
            if self.samples.piece.is_some_and(|(a, b)| !(a..b).contains(&t)) {
                self.samples.piece = None;
            }
            (self.samples.sel, self.samples.one) = (None, None);
            self.samples_seek(t);
        }
    }

    /// Op een klank geklikt: laat hem horen. Een klap is meteen klaar om op een pad te zetten; van een beat of
    /// stuk zang dat al ergens ligt, opent de pad.
    fn samples_pick(&mut self, f: &Facts, c: Cat, t: f64, sc: &Scale) -> bool {
        let Some(info) = &f.info else { return false };
        let (range, times) = match c.kind() {
            Some(kind) => {
                let reach = 9.0 / f64::from(sc.width) * sc.secs;
                let hit = info.hits.iter().filter(|h| h.kind == kind && (-0.4 * reach..1.4 * reach).contains(&(t - h.time))).min_by(|a, b| (t - a.time).abs().total_cmp(&(t - b.time).abs()));
                let Some(h) = hit else { return false };
                let heard = Heard::of(info);
                (heard.range(h), heard.alike(h))
            }
            None => {
                let on = |p: &&SamplePad| self.samples.is_from_song(p) && p.beat.is_none() && Cat::of(p) == Some(c) && (p.start..p.end).contains(&t);
                let found = self.samples.board.pads.iter().filter(on).min_by(|a, b| (a.end - a.start).total_cmp(&(b.end - b.start)));
                let Some(p) = found else { return false };
                ((p.start, p.end), Vec::new())
            }
        };
        if let Some(pad) = self.samples_home(c, range.0).filter(|_| c.kind().is_none()) {
            self.samples_event(PadEvent { pad, pressed: true, velocity: 110 });
            self.samples_select(Some(pad));
        } else {
            self.samples.sel = None;
            self.samples.one = Some(Pick::new(c, range, times));
            self.samples_listen(f);
        }
        true
    }

    /// De pad waar deze klank al op ligt.
    fn samples_home(&self, c: Cat, from: f64) -> Option<Pad> {
        let here = |p: &&SamplePad| self.samples.is_from_song(p) && !p.is_part() && p.beat.is_none() && Cat::of(p) == Some(c) && p.moments().iter().any(|m| (m - from).abs() < 0.03);
        self.samples.board.pads.iter().find(here).map(|p| p.pad)
    }

    // ---------- onderin ----------

    fn samples_panel(&mut self, ui: &mut egui::Ui, f: Option<&Facts>) {
        let sel = self.samples.sel.and_then(|p| self.samples.board.at(p));
        if sel.is_none() && f.is_none() {
            ui.label(theme::small_label("Klik op een pad om hem aan te passen, of kies links een liedje."));
            return;
        }
        theme::card(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.set_min_height(PANEL_H - 24.0);
            match (sel, f) {
                (Some(i), _) => self.samples_pad_panel(ui, i),
                (_, Some(f)) => self.samples_piece_panel(ui, f),
                _ => {}
            }
        });
    }

    fn samples_piece_panel(&mut self, ui: &mut egui::Ui, f: &Facts) {
        let grid = f.grid.as_ref();
        let split = f.info.is_some();
        if self.samples.one.is_some() {
            return self.samples_pick_panel(ui, f);
        }
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            let Some((a, b)) = self.samples.piece else {
                ui.label(theme::strong("Het hele liedje").size(13.5));
                ui.label(theme::small_label("Sleep om een stuk te kiezen, rechts slepen is schuiven. Of neem vanaf hier"));
                self.samples_lengths(ui, f, self.samples.cursor);
                return;
            };
            ui.label(theme::strong(length_text(grid, (a, b))).size(13.5));
            ui.label(theme::small_label(format!("{} – {}", fmt_time(a), fmt_time(b))));
            self.samples_lengths(ui, f, a);
            let move_by = |by: f64| Some((a + by, b + by)).filter(|(x, y)| *x >= -0.01 && *y <= f.duration + 0.01);
            for (ic, tip, to) in [(icon::CHEVRON_LEFT, "Het stuk hiervoor", move_by(a - b)), (icon::CHEVRON_RIGHT, "Het stuk hierna", move_by(b - a))] {
                if ui.add_enabled_ui(to.is_some(), |ui| theme::icon_button_sized(ui, ic, tip, 26.0, false)).inner.clicked() {
                    self.samples.choose(to);
                }
            }
            if theme::icon_button_sized(ui, icon::CLOSE, "Weer het hele liedje (Esc)", 26.0, false).clicked() {
                self.samples.choose(None);
            }
            // Wat voor beat dit is, in gewone woorden.
            if let (Some(info), Some(g)) = (&f.info, grid) {
                let (x, y) = ((g.beat(a) / 4.0).round() as i64, (g.beat(b) / 4.0).round() as i64);
                let p = rhythm::patterns(&rhythm::bars(&info.hits, g, x, y.max(x + 1)));
                let most = (0..p.beats.len()).max_by_key(|i| (p.of.iter().filter(|o| **o == Some(*i)).count(), std::cmp::Reverse(*i)));
                let words = most.map(|i| rhythm::feel(&p.beats[i]).into_iter().map(rhythm::Feel::dutch).collect::<Vec<_>>().join(" · ")).unwrap_or_default();
                ui.add(egui::Label::new(theme::small_label(words)).truncate());
            }
        });
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 10.0;
            if !split {
                ui.label(theme::small_label("Splits het liedje om losse drums, bas, zang en melodie op de pads te leggen."));
            } else {
                let what = match self.samples.focus {
                    EVERYTHING => "Alles".to_string(),
                    c => TOP.into_iter().find(|t| t.0 == c).map_or_else(
                        || Cat::ALL.into_iter().filter(|x| x.within(c)).map(Cat::name).collect::<Vec<_>>().join(", "),
                        |t| if t.1 == Cat::Beat { "Drums".into() } else { t.1.name().into() },
                    ),
                };
                let tips = ["Elke klank die erin zit krijgt een eigen pad, elke soort een eigen rij", "Het stuk in gelijke blokjes: speel de pads van linksboven naar rechtsonder en je speelt het na"];
                if let Some(i) = theme::segmented(ui, &["Losse klanken", "Op volgorde"], usize::from(self.samples.cut == Cut::Order), &tips) {
                    self.samples.cut = if i == 1 { Cut::Order } else { Cut::Sounds };
                }
                let areas = Area::ALL.map(Area::name);
                let cur = Area::ALL.iter().position(|a| *a == self.samples.area).unwrap_or(0);
                // In een smal venster past de rij knoppen niet.
                if ui.available_width() < 680.0 {
                    theme::dropdown(ui, "sample_area", areas[cur], 110.0, |ui| {
                        for (a, name) in Area::ALL.into_iter().zip(areas) {
                            ui.selectable_value(&mut self.samples.area, a, name);
                        }
                    });
                } else if let Some(i) = theme::segmented(
                    ui,
                    &areas,
                    cur,
                    &[
                        "De hele Launchpad",
                        "Alleen de linkerhelft; rechts blijft zoals het is",
                        "Alleen de rechterhelft; links blijft zoals het is",
                        "Alleen de onderste helft",
                        "Alleen de bovenste helft",
                    ],
                ) {
                    self.samples.area = Area::ALL[i];
                }
                if theme::primary_button(ui, icon::GRID, &format!("{what} op de pads")).on_hover_text("PadPlay knipt de klanken eruit en legt ze neer. Ongedaan maken: Ctrl+Z").clicked() {
                    let s = &self.samples;
                    let wish = Wish { cats: s.focus, cut: s.cut, area: s.area, range: s.piece };
                    self.samples_lay(f, wish);
                }
            }
            if self.samples.piece.is_some() {
                self.samples_free_pad(ui, "Als één pad");
            }
        });
    }

    /// Een zelf aangewezen klank: wat is het, wat zit erin, en op welke pad.
    fn samples_pick_panel(&mut self, ui: &mut egui::Ui, f: &Facts) {
        let Some(mut o) = self.samples.one.clone() else { return };
        let home = o.row.kind().and_then(|_| self.samples_home(o.row, o.from));
        let mut listen = false;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            if theme::icon_button_sized(ui, icon::PLAY, "Nog eens horen", 28.0, false).clicked() {
                listen = true;
            }
            ui.label(theme::strong(format!("{} op {}", o.cat.name(), fmt_time(o.from))).size(13.5));
            let often = if o.times.len() > 1 { format!(" · {}× in het liedje", o.times.len()) } else { String::new() };
            ui.label(theme::small_label(format!("{:.0} ms{often}", (o.to - o.from) * 1000.0)));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if theme::icon_button_sized(ui, icon::CLOSE, "Toch niet (Esc)", 28.0, false).clicked() {
                    self.samples.one = None;
                }
                ui.add(egui::Label::new(theme::small_label("Versleep de randen om te knippen. Druk op een lege pad om hem daar te zetten.")).truncate());
            });
        });
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 10.0;
            let drums = o.row.part() == Part::Drums;
            let wide_enough = ui.available_width() > 860.0;
            if drums {
                const KINDS: [Cat; 4] = [Cat::Kick, Cat::Snare, Cat::HiHat, Cat::Perc];
                if wide_enough {
                    ui.label(theme::small_label("Dit is"));
                }
                let cur = KINDS.iter().position(|c| *c == o.cat).unwrap_or(usize::MAX);
                if let Some(i) = theme::segmented(ui, &KINDS.map(Cat::name), cur, &KINDS.map(Cat::help)) {
                    o.cat = KINDS[i];
                }
            }
            let own = if o.row == Cat::Beat { None } else { Some((Wide::Own, o.row.name(), "Alleen dit geluid, de rest is weg")) };
            let all = [(Wide::Drums, "Alle drums", "Alle drums die hier klinken"), (Wide::All, "Alles", "Zoals het in het liedje klinkt")];
            let wide: Vec<_> = own.into_iter().chain(all.into_iter().filter(|w| drums || w.0 == Wide::All)).collect();
            if wide_enough {
                ui.label(theme::small_label("Geluid"));
            }
            let cur = wide.iter().position(|w| w.0 == o.wide).unwrap_or(0);
            let (names, tips): (Vec<&str>, Vec<&str>) = wide.iter().map(|w| (w.1, w.2)).unzip();
            if let Some(i) = theme::segmented(ui, &names, cur, &tips) {
                o.wide = wide[i].0;
                listen = true;
            }
            if self.samples.one.is_some() {
                self.samples.one = Some(o);
                self.samples_free_pad(ui, "Op een vrije pad");
                if let Some(pad) = home
                    && let Some(name) = self.samples.board.at(pad).map(|i| self.samples.board.pads[i].name.clone())
                    && if wide_enough {
                        theme::button(ui, icon::GRID, &format!("Naar {name}")).on_hover_text("Deze klank ligt al op een pad").clicked()
                    } else {
                        theme::icon_button_sized(ui, icon::GRID, &format!("Deze klank ligt al op {name}"), 28.0, false).clicked()
                    }
                {
                    self.samples_select(Some(pad));
                }
            }
        });
        if listen {
            self.samples_listen(f);
        }
    }

    fn samples_free_pad(&mut self, ui: &mut egui::Ui, text: &str) {
        if theme::button(ui, icon::ADD, text).on_hover_text("Op de eerste vrije pad, of druk zelf op een lege pad").clicked() {
            let spot = self.samples.one.as_ref().map_or_else(|| self.samples.board.free(), |o| self.samples.board.free_for(o.cat));
            match spot {
                Some(p) => self.samples_place(p),
                None => self.toast_info("Alle pads zijn bezet"),
            }
        }
    }

    /// Een stuk van 1, 2, 4 of 8 maten vanaf `at`.
    fn samples_lengths(&mut self, ui: &mut egui::Ui, f: &Facts, at: f64) {
        let Some(g) = &f.grid else { return };
        let bar = ((g.beat(at) + 0.05) / 4.0).floor().max(0.0) * 4.0;
        for n in [1u32, 2, 4, 8] {
            let r = (g.time(bar).max(0.0), g.time(bar + f64::from(n) * 4.0).min(f.duration));
            let on = self.samples.piece.is_some_and(|p| (p.0 - r.0).abs() < 0.02 && (p.1 - r.1).abs() < 0.02);
            if theme::pill(ui, &n.to_string(), on).on_hover_text(if n == 1 { "1 maat".to_string() } else { format!("{n} maten") }).clicked() {
                self.samples.choose(Some(r));
            }
        }
        ui.label(theme::small_label("maten"));
    }

    fn samples_pad_panel(&mut self, ui: &mut egui::Ui, i: usize) {
        let mut remove = false;
        let mut close = false;
        let mut linked: Option<(PathBuf, String)> = None;
        let (mut apart, mut make) = (false, false);
        let p = &self.samples.board.pads[i];
        let from = match &p.source {
            Source::Song { path, .. } | Source::File { path } => path.clone(),
        };
        let here = self.samples.is_from_song(p);
        let (beat, own, pulled) = (is_beat(p), p.beat.is_some(), !self.samples.board.parts_of(p).is_empty());
        let is_song = matches!(p.source, Source::Song { .. });
        let title = self.library.tracks.iter().find(|t| t.path == from).map_or_else(|| from.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default(), |t| t.title.clone());
        let p = &mut self.samples.board.pads[i];
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            ui.menu_button(RichText::new("⬤").size(13.0).color(theme::led(p.color)), |ui| {
                ui.horizontal(|ui| {
                    for c in Cat::ALL.map(Cat::color).into_iter().chain([Rgb::new(90, 130, 255), Rgb::new(255, 255, 255)]) {
                        if theme::swatch(ui, theme::led(c), p.color == c, 20.0).clicked() {
                            p.color = c;
                        }
                    }
                });
            })
            .response
            .on_hover_text("Kleur");
            ui.add(egui::TextEdit::singleline(&mut p.name).desired_width(150.0).char_limit(40));
            let modes: Vec<&str> = PadMode::ALL.iter().map(|m| m.name()).collect();
            let cur = PadMode::ALL.iter().position(|m| *m == p.mode).unwrap_or(0);
            if let Some(k) = theme::segmented(ui, &modes, cur, &["Eén tik speelt het hele stuk", "Klinkt zolang je vasthoudt", "Blijft herhalen tot je weer drukt; loops lopen samen gelijk"]) {
                p.mode = PadMode::ALL[k];
            }
            let n = p.moments().len();
            let place = if own {
                "zelf gemaakt".to_string()
            } else if here && n > 1 {
                format!("klinkt {n}× in het liedje")
            } else if here {
                format!("op {}", fmt_time(p.start))
            } else {
                title.clone()
            };
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                close = theme::icon_button_sized(ui, icon::CLOSE, "Klaar (Esc)", 28.0, false).clicked();
                remove = theme::icon_button_sized(ui, icon::DELETE, "Van de pad halen (Delete)", 28.0, false).clicked();
                if !here && is_song && theme::pill(ui, "Liedje openen", false).clicked() {
                    linked = Some((from.clone(), title.clone()));
                }
                if beat {
                    make = theme::button(ui, icon::DRUM, if own { "Beat aanpassen" } else { "Beat maken" })
                        .on_hover_text(if own { "Klappen aan- en uitzetten" } else { "Een eigen beat maken, met deze als begin. Deze blijft zoals hij is" })
                        .clicked();
                    let (text, tip) =
                        if pulled { ("Bij elkaar halen", "De losse delen weer weg; de beat zelf blijft") } else { ("Uit elkaar halen", "Kick, snare en hi-hat van deze beat elk op een eigen pad") };
                    apart = theme::button(ui, if pulled { icon::LAYERS } else { icon::CUT }, text).on_hover_text(tip).clicked();
                }
                ui.add(egui::Label::new(theme::small_label(place)).truncate());
            });
        });
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            ui.spacing_mut().slider_width = ((ui.available_width() - 620.0) / 2.0).clamp(44.0, 120.0);
            ui.label(theme::small_label("Volume"));
            let mut v = p.gain * 100.0;
            if ui.add(egui::Slider::new(&mut v, 0.0..=200.0).suffix("%").fixed_decimals(0)).changed() {
                p.gain = v / 100.0;
            }
            ui.add_space(6.0);
            ui.label(theme::small_label("Toonhoogte"));
            ui.add(egui::Slider::new(&mut p.pitch, -12.0..=12.0).step_by(1.0).fixed_decimals(0)).on_hover_text("Halve tonen");
            ui.add_space(6.0);
            if theme::pill(ui, "Achterstevoren", p.reverse).clicked() {
                p.reverse ^= true;
            }
            let text = if p.choke == 0 { "Kapt niets af".to_string() } else { format!("Kapt af: groep {}", p.choke) };
            theme::dropdown(ui, "sample_choke", &text, 140.0, |ui| {
                ui.selectable_value(&mut p.choke, 0, "Kapt niets af");
                for g in 1..=8 {
                    ui.selectable_value(&mut p.choke, g, format!("Groep {g}"));
                }
            });
            theme::info(ui, "Pads in dezelfde groep stoppen elkaar, zoals een open en een dichte hi-hat");
        });
        if let Some((path, title)) = linked {
            let keep = self.samples.sel;
            self.samples_open_song(&path, &title);
            self.samples_select(keep);
        }
        if let Some(pad) = self.samples.sel.filter(|_| apart || make) {
            if apart {
                self.samples_apart(pad)
            } else {
                self.maker_open(pad)
            }
            return;
        }
        if close {
            self.samples.sel = None;
        }
        if remove && let Some(p) = self.samples.sel {
            self.samples_remove(p);
        }
    }
}

/// Hoeveel pixels er deze frame met de rechter- of middelste muisknop gesleept is.
fn pan_by(ui: &egui::Ui, resp: &egui::Response) -> f32 {
    let on = resp.dragged_by(PointerButton::Secondary) || resp.dragged_by(PointerButton::Middle);
    if on { ui.input(|i| i.pointer.delta().x) } else { 0.0 }
}

/// Keuze met een gekleurde stip.
fn kind_pill(ui: &mut egui::Ui, text: &str, color: Color32, on: bool) -> egui::Response {
    let r = theme::pill(ui, &format!("     {text}"), on);
    ui.painter().circle_filled(pos2(r.rect.left() + 15.0, r.rect.center().y), 4.0, color);
    r
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pieces_snap_to_the_beat() {
        let g = Grid::fixed(120.0, 0.25);
        assert_eq!(snapped(Some(&g), 1.31, 1.0), 1.25);
        assert!((snapped(Some(&g), 1.31, 0.25) - 1.25).abs() < 1e-9);
        assert_eq!(snapped(None, 1.31, 1.0), 1.31);
        assert_eq!((snap_step(100.0), snap_step(20.0), snap_step(2.0)), (0.25, 1.0, 4.0));
    }

    #[test]
    fn lengths_are_named_in_bars() {
        let g = Grid::fixed(120.0, 0.0);
        assert_eq!(length_text(Some(&g), (2.0, 4.0)), "1 maat");
        assert_eq!(length_text(Some(&g), (2.0, 10.0)), "4 maten");
        assert_eq!(length_text(Some(&g), (2.0, 2.5)), "0.5 s");
        assert_eq!(length_text(None, (0.0, 4.0)), "4.0 s");
    }

    #[test]
    fn time_and_place_belong_together() {
        let s = Scale { left: 100.0, width: 400.0, from: 10.0, secs: 8.0 };
        assert_eq!((s.x(10.0), s.x(18.0)), (100.0, 500.0));
        assert!((s.t(s.x(13.3)) - 13.3).abs() < 1e-4);
    }
}
