//! Het scherm van Samples, in drie stappen: links kies je een liedje, bovenin een stuk ervan, en daaronder
//! zet je het op een pad van de Launchpad. Naast de Launchpad staat wat je koos met de paar dingen die je
//! eraan kunt veranderen, en waar elke klank in het liedje zit.

use super::App;
use super::clip_edit::{self, Clip};
use super::deck::{self, Facts};
use super::pad_view::{self, Guide, PadOptions};
use super::samples::{Grab, Pick, TOP, Wide, board_menu, title_of};
use super::theme::{self, icon};
use crate::device::{Pad, PadEvent, Rgb};
use crate::i18n::count;
use crate::mix::{Grid, Source};
use crate::samples::lay::{Area, Cat, Cut, EVERYTHING, Heard, LEAD, Wish};
use crate::samples::rhythm::{self, Patterns};
use crate::samples::{PadMode, SamplePad, is_beat};
use crate::song::parts::Part;
use crate::util::fmt_time;
use eframe::egui::{self, Align2, Color32, CornerRadius, CursorIcon, FontId, PointerButton, Rect, RichText, Sense, Stroke, StrokeKind, Vec2, pos2};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

/// Ruimte tussen de vlakken.
const GAP: f32 = 12.0;
/// Breedte van de namen naast de rijen met klanken.
const NAMES_W: f32 = 86.0;
/// Hoogte van de tijdlijn boven die rijen.
const RULER_H: f32 = 18.0;

/// Welke stapgrootte (tellen) past bij deze zoom.
pub(super) fn snap_step(px_per_beat: f64) -> f64 {
    [0.0625, 0.125, 0.25, 0.5, 1.0, 4.0].into_iter().find(|s| s * px_per_beat >= 14.0).unwrap_or(4.0)
}

pub(super) fn snapped(grid: Option<&Grid>, t: f64, step: f64) -> f64 {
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

fn bars_text(n: usize) -> String {
    count(n, t!("maat", "bar"), t!("maten", "bars"))
}

/// Hoe lang een stuk is: "4 maten", of anders in seconden.
fn length_text(grid: Option<&Grid>, (a, b): (f64, f64)) -> String {
    let bars = grid.map_or(0.0, |g| (g.beat(b) - g.beat(a)) / 4.0);
    let n = bars.round();
    if bars < 0.9 || (bars - n).abs() > 0.03 {
        let s = format!("{:.1} s", b - a);
        return if crate::i18n::english() { s } else { s.replace('.', ",") };
    }
    bars_text(n as usize)
}

/// Kopje van een stap: het nummer in een rondje met wat je daar doet.
pub(super) fn step(ui: &mut egui::Ui, n: usize, text: &str) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        let (r, _) = ui.allocate_exact_size(Vec2::splat(20.0), Sense::hover());
        ui.painter().circle_filled(r.center(), 10.0, theme::ACCENT_DIM());
        ui.painter().text(r.center(), Align2::CENTER_CENTER, n.to_string(), FontId::new(11.5, theme::semibold()), theme::ACCENT());
        ui.label(theme::strong(text));
    });
}

/// Een kaart op een vaste plek; wat er niet in past schuift.
fn card_at(ui: &mut egui::Ui, rect: Rect, id: &str, scroll: bool, add: impl FnOnce(&mut egui::Ui)) {
    ui.painter().rect(rect, CornerRadius::same(theme::CARD_RADIUS), theme::RAISED(), Stroke::new(1.0, theme::BORDER()), StrokeKind::Inside);
    let mut inner = ui.new_child(egui::UiBuilder::new().max_rect(rect.shrink(12.0)).layout(egui::Layout::top_down(egui::Align::Min)).id_salt(id));
    if scroll {
        inner.set_clip_rect(rect.shrink(1.0).intersect(ui.clip_rect()));
        egui::ScrollArea::vertical().id_salt(id).auto_shrink(false).show(&mut inner, add);
    } else {
        add(&mut inner);
    }
}

impl App {
    pub(super) fn samples_screen(&mut self, ui: &mut egui::Ui) {
        if self.samples.maker.is_some() {
            return self.maker_screen(ui);
        }
        let facts = self.samples_facts();
        self.samples_header(ui, facts.as_deref());
        ui.add_space(GAP);
        match &facts {
            Some(f) => {
                self.samples_look(ui, f);
                self.samples_song_card(ui, f);
                ui.add_space(GAP);
            }
            None if self.samples.board.song.is_some() => {
                theme::card(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.set_height(112.0);
                    ui.centered_and_justified(|ui| ui.add(egui::Spinner::new().size(20.0).color(theme::MUTED())));
                });
                ui.add_space(GAP);
            }
            None if self.samples.board.pads.is_empty() => return self.samples_empty(ui),
            None => {}
        }
        self.samples_stage(ui, facts.as_deref());
    }

    /// Staat de lijst met liedjes links in beeld?
    fn samples_sidebar(&self) -> bool {
        !self.cfg.browser_hidden && self.ctx.content_rect().width() >= 1000.0
    }

    fn samples_empty(&mut self, ui: &mut egui::Ui) {
        theme::empty_state(
            ui,
            icon::SAMPLES,
            t!("Begin met een liedje", "Start with a song"),
            t!("PadPlay haalt de drums, bas, zang en melodie eruit en legt ze op je pads.", "PadPlay takes out the drums, bass, vocals and melody and puts them on your pads."),
        );
        ui.add_space(16.0);
        ui.vertical_centered(|ui| {
            let r = theme::primary_button(ui, icon::MUSIC, t!("Liedje kiezen", "Choose a song"));
            if self.samples_sidebar() {
                self.samples.look_for |= r.clicked();
            } else {
                self.samples_popup(&r);
            }
        });
    }

    /// De lijst met borden en liedjes als uitklapmenu, voor als de zijbalk dicht is.
    fn samples_popup(&mut self, at: &egui::Response) {
        let height = (self.ctx.content_rect().height() * 0.6).clamp(240.0, 520.0);
        egui::Popup::menu(at).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
            ui.set_width(280.0);
            ui.set_height(height);
            let now = |a: &App| (a.samples.board.id.clone(), a.samples.board.song.as_ref().map(|s| s.0.clone()));
            let was = now(self);
            self.samples_browser(ui);
            if was != now(self) {
                ui.close();
            }
        });
    }

    /// Bovenaan: het bord met zijn liedje, en rechts wat je met het hele bord kunt doen.
    fn samples_header(&mut self, ui: &mut egui::Ui, f: Option<&Facts>) {
        let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 44.0), Sense::hover());
        let mut right = ui.new_child(egui::UiBuilder::new().max_rect(rect).layout(egui::Layout::right_to_left(egui::Align::Center)).id_salt("samples_header"));
        right.spacing_mut().item_spacing.x = 4.0;
        self.samples_actions(&mut right);
        let end = right.min_rect().left() - 16.0;

        let song = self.samples.board.song.clone();
        let mut left = rect.left();
        if let Some((_, path, title)) = &song {
            let pic = Rect::from_min_size(rect.min, Vec2::splat(44.0));
            let art = if self.cfg.show_covers { self.covers.get(&self.ctx, path) } else { None };
            match &art {
                Some(t) => theme::paint_cover(ui.painter(), pic, Some(t), theme::FAINT()),
                None => super::library::placeholder(ui.painter(), pic, title),
            }
            left = pic.right() + 12.0;
        }
        let name = self.samples.board.name.clone();
        // Hernoemen doe je op de plek van de naam zelf.
        if let Some(n) = self.samples.naming.as_mut().filter(|n| n.above && n.id == self.samples.board.id) {
            let field = Rect::from_min_max(pos2(left, rect.center().y - 16.0), pos2(end.min(left + 320.0), rect.center().y + 16.0));
            let done = theme::name_field_at(ui, field, "", &mut n.text, &mut n.fresh);
            return self.samples_named(done);
        }
        let mut about = Vec::new();
        if let Some((_, path, title)) = song.as_ref().filter(|s| s.2 != name || f.is_some()) {
            if *title != name {
                about.push(title.clone());
            }
            about.extend(self.library.tracks.iter().find(|t| t.path == *path).map(|t| t.artist.clone()).filter(|a| !a.is_empty()));
        }
        if let Some(f) = f {
            about.extend(f.grid.as_ref().map(|g| format!("{:.0} BPM", g.bpm)));
            about.extend(f.tone.map(deck::tone_label));
        }
        about.push(count(self.samples.board.pads.len(), "pad", "pads"));
        // Zonder zijbalk kies je hier een ander bord of liedje.
        let list = !self.samples_sidebar();
        let font = FontId::new(20.0, theme::semibold());
        let small = FontId::proportional(12.0);
        let room = (end - left - if list { 24.0 } else { 0.0 }).max(40.0);
        let shown = super::library::fit(ui, &name, &font, room);
        let sub = super::library::fit(ui, &about.join("  ·  "), &small, room);
        let title = ui.painter().layout_no_wrap(shown, font, theme::TEXT());
        let w = title.size().x;
        if list {
            let hot = Rect::from_min_max(pos2(left - 6.0, rect.top()), pos2((left + w + 28.0).min(end), rect.bottom()));
            let r = ui.interact(hot, ui.scope_id().with("samples_title"), Sense::click()).on_hover_text(t!("Ander bord of liedje", "Another board or song"));
            r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::ComboBox, true, &name));
            if r.hovered() {
                ui.painter().rect_filled(hot, CornerRadius::same(theme::PILL), theme::HOVER());
            }
            ui.painter().text(pos2(left + w + 14.0, rect.top() + 14.0), Align2::CENTER_CENTER, icon::CHEVRON_DOWN, FontId::proportional(10.0), theme::MUTED());
            self.samples_popup(&r);
        }
        ui.painter().galley(pos2(left, rect.top() + 13.0 - title.size().y / 2.0), title, theme::TEXT());
        ui.painter().text(pos2(left, rect.top() + 35.0), Align2::LEFT_CENTER, sub, small, theme::MUTED());
    }

    fn samples_actions(&mut self, ui: &mut egui::Ui) {
        let filled = !self.samples.board.pads.is_empty();
        let more = theme::icon_button_sized(ui, icon::MORE, t!("Meer", "More"), theme::CONTROL_H, false);
        let mut act = None;
        egui::Popup::menu(&more).show(|ui| {
            if ui.button(theme::icon_text(icon::ADD, t!("Nieuw bord", "New board"))).clicked() {
                self.samples_new_board();
            }
            let tip = t!("Van je computer. Slepen naar het venster kan ook", "From your computer. You can also drag it onto the window");
            if ui.button(theme::icon_text(icon::IMPORT, t!("Eigen geluid toevoegen", "Add your own sound"))).on_hover_text(tip).clicked()
                && let Some(files) = super::dialog::open_many(t!("Geluid kiezen", "Choose a sound"), &[(t!("Geluid", "Sound"), &crate::audio::decode::AUDIO_EXTENSIONS)])
            {
                self.samples_add_files(&files);
            }
            ui.separator();
            act = board_menu(ui);
            if self.cfg.looper_tab
                && ui
                    .add_enabled(filled, egui::Button::new(theme::icon_text(icon::LOOP, t!("Naar de Looper", "Use in the Looper"))))
                    .on_hover_text(t!("Dit bord als spoor in de Looper gebruiken", "Use this board as a track in the Looper"))
                    .clicked()
            {
                self.samples_to_looper();
            }
            ui.separator();
            if ui.add_enabled(filled, egui::Button::new(theme::icon_text(icon::CLOSE, t!("Alle pads leegmaken", "Clear all pads")))).clicked() {
                self.samples_clear();
            }
        });
        if let Some(a) = act {
            let b = &self.samples.board;
            self.samples_board_act(b.id.clone(), b.name.clone(), a, true);
        }
        let (undo, redo) = (!self.samples.back.is_empty(), !self.samples.forward.is_empty());
        if ui.add_enabled_ui(redo, |ui| theme::icon_button_sized(ui, icon::REDO, t!("Opnieuw (Ctrl+Y)", "Redo (Ctrl+Y)"), theme::CONTROL_H, false)).inner.clicked() {
            self.samples_undo(true);
        }
        if ui.add_enabled_ui(undo, |ui| theme::icon_button_sized(ui, icon::UNDO, t!("Ongedaan maken (Ctrl+Z)", "Undo (Ctrl+Z)"), theme::CONTROL_H, false)).inner.clicked() {
            self.samples_undo(false);
        }
    }

    fn samples_clear(&mut self) {
        self.samples_silence();
        self.samples.board.pads.clear();
        self.samples.sel = None;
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

    /// Stap 2: het hele liedje met zijn delen, en wat je ervan hoort.
    fn samples_song_card(&mut self, ui: &mut egui::Ui, f: &Facts) {
        theme::card(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.set_height(32.0);
                ui.spacing_mut().item_spacing.x = 6.0;
                step(ui, 2, t!("Kies een stuk", "Choose a piece"));
                ui.add_space(10.0);
                if f.info.is_none() {
                    self.split_control(ui, &f.path, &f.title);
                    let why = t!("Dan komen drums, bas, zang en melodie los op je pads.", "This puts drums, bass, vocals and melody on your pads separately.");
                    ui.add(egui::Label::new(theme::small_label(why)).truncate());
                    return;
                }
                self.samples_hearing(ui);
            });
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 14.0;
                ui.allocate_ui_with_layout(Vec2::new(62.0, 78.0), egui::Layout::top_down(egui::Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.y = 4.0;
                    ui.add_space(5.0);
                    if self.samples.song.is_some() {
                        let tip = match (self.samples.playing, self.samples.piece) {
                            (true, _) => t!("Stop (spatie)", "Stop (space)"),
                            (_, Some(_)) => t!("Dit stuk afspelen, steeds opnieuw (spatie)", "Play this piece on repeat (space)"),
                            _ => t!("Liedje afspelen (spatie)", "Play the song (space)"),
                        };
                        if deck::play_button_sized(ui, self.samples.playing, tip, 48.0) {
                            self.samples_play(!self.samples.playing);
                        }
                    } else {
                        let (r, _) = ui.allocate_exact_size(Vec2::splat(48.0), Sense::hover());
                        ui.painter().circle_filled(r.center(), 24.0, theme::HOVER());
                        egui::Spinner::new().color(theme::MUTED()).paint_at(ui, r.shrink(14.0));
                    }
                    ui.label(RichText::new(fmt_time(self.samples.cursor)).size(12.0).color(theme::MUTED()));
                });
                self.samples_overview(ui, f);
            });
            if f.info.as_ref().is_some_and(|i| !i.apart()) {
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    self.split_control(ui, &f.path, &f.title);
                    let why = t!("Daarna zijn ook kick, snare en hi-hat echt los.", "This also separates kick, snare and hi-hat.");
                    ui.add(egui::Label::new(theme::small_label(why)).truncate());
                });
            }
        });
    }

    /// Alles, of alleen de drums, de bas, de melodie of de zang.
    fn samples_hearing(&mut self, ui: &mut egui::Ui) {
        let all = self.samples.focus == EVERYTHING;
        let tip = t!("Alleen dit horen, en alleen dit komt op je pads", "Hear only this, and put only this on your pads");
        if theme::pill(ui, t!("Alles", "All"), all).on_hover_text(t!("Alles horen", "Hear everything")).clicked() {
            self.samples.focus = EVERYTHING;
        }
        for (cats, cat) in TOP {
            let on = !all && self.samples.focus & cats != 0;
            if kind_pill(ui, top_name(cat), theme::led(cat.color()), on).on_hover_text(tip).clicked() {
                self.samples_focus(cats);
            }
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let tip = t!(
                "Meespelen: de pads laten zien wat er komt. Kies welke soort jij speelt; die klinkt dan niet meer uit het liedje",
                "Play along: the pads show what is coming. Choose which kind you play; it no longer sounds in the song"
            );
            let on = self.samples.join;
            let clicked = if ui.available_width() > 120.0 {
                theme::pill(ui, t!("Meespelen", "Play along"), on).on_hover_text(tip).clicked()
            } else {
                theme::icon_button_sized(ui, icon::GAME, tip, 30.0, on).clicked()
            };
            self.samples.join ^= clicked;
        });
    }

    /// Het hele liedje met zijn delen: klik op een deel om het te horen, of sleep om zelf een stuk te kiezen.
    fn samples_overview(&mut self, ui: &mut egui::Ui, f: &Facts) {
        const TILE: f32 = 28.0;
        let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 78.0), Sense::click_and_drag());
        let sc = Scale { left: rect.left(), width: rect.width(), from: 0.0, secs: f.duration.max(0.1) };
        let p = ui.painter_at(rect);
        let song = Rect::from_min_max(pos2(rect.left(), rect.top() + TILE + 4.0), rect.max);
        p.rect_filled(song, CornerRadius::same(theme::PILL), theme::PANEL());
        let a = &f.analysis;
        let hover = resp.hover_pos();
        let mut over = None;
        for (i, x) in a.sections.iter().enumerate() {
            let (t0, t1) = (a.bars.get(x.start_bar).copied().unwrap_or(0.0), a.bar_end(x.end_bar.saturating_sub(1)));
            let r = Rect::from_min_max(pos2(sc.x(t0) + if i > 0 { 1.5 } else { 0.0 }, rect.top()), pos2(sc.x(t1) - 1.5, rect.top() + TILE));
            let same = self.samples.piece.is_some_and(|(p0, p1)| (p0 - t0).abs() < 0.05 && (p1 - t1).abs() < 0.05);
            let hot = hover.is_some_and(|h| r.contains(h));
            let name = deck::section_label(&x.name);
            if hot {
                over = Some(((t0, t1), same, format!("{name} · {}", length_text(f.grid.as_ref(), (t0, t1)))));
            }
            let fill = if same {
                theme::ACCENT_DIM()
            } else if hot {
                theme::PRESSED()
            } else {
                theme::HOVER()
            };
            p.rect_filled(r, CornerRadius::same(6), fill);
            let ink = if same { theme::ACCENT() } else { theme::TEXT().gamma_multiply(0.85) };
            let mut left = r.left() + 8.0;
            if r.width() > 34.0 {
                let c = pos2(r.left() + 13.0, r.center().y);
                if same && self.samples.playing {
                    p.rect_filled(Rect::from_center_size(c, Vec2::splat(8.0)), CornerRadius::same(1), ink);
                } else {
                    theme::paint_play(&p, c, 4.5, false, ink);
                }
                left += 14.0;
            }
            if r.right() - left > 22.0 {
                let font = FontId::new(11.5, if same { theme::semibold() } else { egui::FontFamily::Proportional });
                let name = super::library::fit(ui, &name, &font, r.right() - left - 5.0);
                p.text(pos2(left, r.center().y), Align2::LEFT_CENTER, name, font, ink);
            }
            if i > 0 {
                p.vline(sc.x(t0), song.y_range(), Stroke::new(1.0, theme::BORDER()));
            }
        }
        let focus = self.samples.focus;
        let one = TOP.into_iter().find(|t| focus == t.0 && f.info.is_some()).map(|t| t.1);
        let color = one.map_or(theme::MUTED().gamma_multiply(0.6), |c| theme::led(c.color()).gamma_multiply(0.8));
        deck::paint_wave(&p, song.shrink2(Vec2::new(0.0, 4.0)), color, |x, y| f.peak(one.map(Cat::part), sc.t(x), sc.t(y)));
        if let Some((x, y)) = self.samples.piece {
            let r = Rect::from_min_max(pos2(sc.x(x), song.top()), pos2(sc.x(y).max(sc.x(x) + 2.0), song.bottom()));
            p.rect(r, CornerRadius::same(4), theme::ACCENT().gamma_multiply(0.2), Stroke::new(1.5, theme::ACCENT()), StrokeKind::Inside);
        }
        p.vline(sc.x(self.samples.cursor), song.y_range(), Stroke::new(1.5, theme::TEXT()));

        // Rechts slepen: de rijen met klanken schuiven mee.
        let by = f64::from(pan_by(ui, &resp) / rect.width()) * f.duration;
        self.samples_pan(f, by);
        let piece = self.samples.piece;
        let edge = |x: f32| {
            let (a, b) = piece?;
            let (a, b) = ((x - sc.x(a)).abs(), (x - sc.x(b)).abs());
            (a.min(b) < 6.0).then_some(if a < b { Grab::From } else { Grab::To })
        };
        if hover.is_some_and(|h| h.y >= song.top() && edge(h.x).is_some()) {
            ui.ctx().set_cursor_icon(CursorIcon::ResizeHorizontal);
        }
        if resp.drag_started_by(PointerButton::Primary)
            && let Some(o) = ui.input(|i| i.pointer.press_origin())
        {
            // De rand die blijft staan is waar je vanaf sleept.
            let from = match edge(o.x).filter(|_| o.y >= song.top()) {
                Some(Grab::From) => piece.map(|p| p.1),
                Some(_) => piece.map(|p| p.0),
                None => None,
            };
            self.samples.grab = Some(Grab::New(from.unwrap_or_else(|| sc.t(o.x))));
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
        let mut tip = t!("Sleep om zelf een stuk te kiezen", "Drag to choose your own piece").to_string();
        if resp.clicked()
            && let Some(q) = resp.interact_pointer_pos()
        {
            if let Some((part, same, _)) = over {
                // Een deel dat al speelt: stil. Anders hoor je het meteen.
                let stop = same && self.samples.playing;
                self.samples.choose(Some(part));
                self.samples_play(!stop);
            } else if q.y >= song.top() {
                let t = sc.t(q.x).clamp(0.0, f.duration);
                if self.samples.piece.is_some_and(|(x, y)| !(x..y).contains(&t)) {
                    self.samples.choose(None);
                }
                self.samples_seek(t);
                let w = self.samples.view.1;
                self.samples.goal = Some((t - w * 0.3, w));
            }
        } else if let Some((_, _, name)) = over {
            tip = name;
        }
        resp.on_hover_text_at_pointer(tip);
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

    /// Stap 3: links de Launchpad, rechts wat je koos en waar elke klank in het liedje zit.
    fn samples_stage(&mut self, ui: &mut egui::Ui, f: Option<&Facts>) {
        let room = ui.available_rect_before_wrap();
        // De Launchpad zo groot als past; de kolom ernaast houdt genoeg ruimte voor zijn knoppen.
        let side = if room.width() > 900.0 { 440.0 } else { (room.width() * 0.46).max(270.0) };
        let size = room.height().min(room.width() - side - GAP).max(200.0);
        let device = Rect::from_min_size(room.min, Vec2::splat(size));
        let mut left = ui.new_child(egui::UiBuilder::new().max_rect(device).layout(egui::Layout::top_down(egui::Align::Min)).id_salt("sample_pads"));
        self.samples_launchpad(&mut left, size);

        let right = Rect::from_min_max(pos2(device.right() + GAP, room.top()), room.max);
        let song = f.filter(|f| f.info.is_some());
        let rows_h = (right.height() * 0.42).clamp(8.0 * 24.0 + RULER_H + 24.0, 360.0);
        if let Some(f) = song.filter(|_| right.height() > rows_h + 290.0) {
            // Hoog genoeg: allebei onder elkaar.
            let (top, bottom) = right.split_top_bottom_at_y(right.bottom() - rows_h);
            self.samples_chosen(ui, Some(f), Rect::from_min_max(top.min, pos2(top.right(), top.bottom() - GAP)));
            card_at(ui, bottom, "sample_rows", false, |ui| self.samples_rows(ui, f));
            return;
        }
        let Some(f) = song else { return self.samples_chosen(ui, f, right) };
        let mut tabs = ui.new_child(egui::UiBuilder::new().max_rect(right).id_salt("sample_tabs"));
        let names = [t!("Gekozen", "Selected"), t!("Alle klanken", "All sounds")];
        if let Some(i) = theme::split_tabs(&mut tabs, &names, usize::from(self.samples.rows_open)) {
            self.samples.rows_open = i == 1;
        }
        let rest = Rect::from_min_max(pos2(right.left(), right.top() + theme::CONTROL_H + 8.0), right.max);
        if self.samples.rows_open {
            card_at(ui, rest, "sample_rows", false, |ui| self.samples_rows(ui, f));
        } else {
            self.samples_chosen(ui, Some(f), rest);
        }
    }

    fn samples_launchpad(&mut self, ui: &mut egui::Ui, size: f32) {
        let frame = self.device_frame.clone();
        let s = &self.samples;
        let names: HashMap<Pad, String> = s.board.pads.iter().filter(|p| s.focused(p)).map(|p| (p.pad, p.shown())).collect();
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
                self.samples.rows_open = false;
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
        let Some(resp) = &r.response else { return };
        let spot = egui::Id::unique("samples_menu_pad");
        if let Some(p) = r.secondary.filter(|p| p.is_grid()) {
            ui.data_mut(|d| d.insert_temp(spot, p));
            // Alleen kiezen als er niets klaarligt om neer te zetten.
            if self.samples.one.is_none() && self.samples.piece.is_none() && self.samples.board.at(p).is_some() {
                self.samples_select(Some(p));
            }
        }
        resp.context_menu(|ui| {
            let Some(p) = ui.data(|d| d.get_temp::<Pad>(spot)) else { return };
            let there = self.samples.board.at(p).is_some();
            if self.samples.one.is_some() || self.samples.piece.is_some() {
                let text = if there { t!("Vervangen door wat je koos", "Replace with your selection") } else { t!("Hier neerzetten", "Place it here") };
                if ui.button(theme::icon_text(icon::DOWN, text)).clicked() {
                    self.samples_stop(p, 0.02);
                    self.samples_place(p);
                }
            }
            if ui.add_enabled(there, egui::Button::new(theme::icon_text(icon::EDIT, t!("Aanpassen", "Edit")))).clicked() {
                self.samples_select(Some(p));
            }
            if ui.add_enabled(there, egui::Button::new(theme::icon_text(icon::DELETE, t!("Van de pad halen", "Remove from pad")))).clicked() {
                self.samples_remove(p);
            }
        });
    }

    /// Per soort een rij met elk moment waarop hij klinkt.
    fn samples_rows(&mut self, ui: &mut egui::Ui, f: &Facts) {
        let all = ui.available_rect_before_wrap();
        let area = Rect::from_min_max(pos2(all.left() + NAMES_W, all.top() + RULER_H), all.max);
        let h = area.height() / 8.0;
        let ruler = Rect::from_min_max(pos2(area.left(), all.top()), pos2(area.right(), area.top()));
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
        for c in Cat::ALL {
            let r = row(c);
            if c != Cat::Vocals {
                p.hline(area.x_range(), r.top(), Stroke::new(1.0, theme::RAISED()));
            }
            self.samples_name(ui, c, Rect::from_min_max(pos2(all.left(), r.top()), pos2(area.left() - 6.0, r.bottom())));
            self.samples_row(&inner, f, c, r, &sc);
        }
        self.samples_marks(&inner, area, &row, &sc);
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
                p.text(pos2(x + 4.0, ruler.center().y), Align2::LEFT_CENTER, tf!("maat {}", "bar {}", k / 4 + 1), FontId::proportional(10.0), theme::FAINT());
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
        if resp.on_hover_text(tf!("{}\nKlik = alleen dit horen", "{}\nClick = hear only this", c.help())).clicked() {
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
                let ink = if now || on { theme::TEXT() } else { theme::FAINT() };
                p.text(pos2(b.left() + 6.0, b.center().y), Align2::LEFT_CENTER, rhythm::letter(*i), FontId::new(11.0, theme::semibold()), ink);
            }
        }
    }

    /// Het gekozen stuk, de aangeklikte klank en waar de gekozen pad vandaan komt.
    fn samples_marks(&self, p: &egui::Painter, area: Rect, row: &dyn Fn(Cat) -> Rect, sc: &Scale) {
        let s = &self.samples;
        if let Some((a, b)) = s.piece {
            let r = Rect::from_min_max(pos2(sc.x(a), area.top()), pos2(sc.x(b), area.bottom()));
            // Wat er niet bij hoort een tint terug.
            let shade = theme::BG().gamma_multiply(0.55);
            p.rect_filled(Rect::from_min_max(area.min, pos2(r.left().max(area.left()), area.bottom())), 0.0, shade);
            p.rect_filled(Rect::from_min_max(pos2(r.right().min(area.right()), area.top()), area.max), 0.0, shade);
            p.rect_stroke(r, CornerRadius::same(4), Stroke::new(1.5, theme::ACCENT()), StrokeKind::Inside);
        }
        let place = |c: Option<Cat>| c.map_or(area, row);
        let bracket = |c: Option<Cat>, a: f64, b: f64, col: Color32| {
            let r = place(c);
            let r = Rect::from_min_max(pos2(sc.x(a), r.top() + 2.0), pos2(sc.x(b).max(sc.x(a) + 3.0), r.bottom() - 2.0));
            p.rect(r, CornerRadius::same(4), col.gamma_multiply(0.15), Stroke::new(1.5, col), StrokeKind::Inside);
        };
        for q in s.board.pads.iter().filter(|q| s.is_from_song(q) && q.end > sc.from && q.start < sc.from + sc.secs) {
            let c = Cat::of(q);
            if s.sel == Some(q.pad) {
                bracket(c, q.start, q.end, theme::TEXT());
            } else if c.is_some_and(|c| c.kind().is_none() && c.within(s.focus)) {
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
                (heard.range(h), heard.alike(h, !self.cfg.sample_all))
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

    // ---------- wat je koos ----------

    /// De kaart naast de Launchpad: een pad, een losse klank, een stuk, of wat je nu kunt doen.
    fn samples_chosen(&mut self, ui: &mut egui::Ui, f: Option<&Facts>, rect: Rect) {
        let sel = self.samples.sel.and_then(|p| self.samples.board.at(p));
        let what = match (sel, &self.samples.one, self.samples.piece) {
            (Some(_), ..) => "pad",
            (_, Some(_), _) => "one",
            (.., Some(_)) => "piece",
            _ => "none",
        };
        card_at(ui, rect, what, true, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 8.0;
            match (sel, f) {
                (Some(i), _) => self.samples_pad_card(ui, i),
                (None, Some(f)) if self.samples.one.is_some() => self.samples_one_card(ui, f),
                (None, Some(f)) => self.samples_piece_card(ui, f),
                (None, None) => {
                    step(ui, 3, t!("Zet het op een pad", "Put it on a pad"));
                    ui.add(egui::Label::new(theme::dim(t!("Druk op een pad om hem te horen en aan te passen.", "Press a pad to hear and edit it."))).wrap());
                }
            }
        });
    }

    /// Naam links, en rechts knopjes zoals sluiten.
    fn samples_card_head(ui: &mut egui::Ui, title: &str, sub: &str, icons: impl FnOnce(&mut egui::Ui)) {
        ui.horizontal(|ui| {
            ui.set_height(28.0);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 2.0;
                icons(ui);
                ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    ui.label(theme::strong(title).size(14.5));
                    ui.add(egui::Label::new(theme::small_label(sub)).truncate());
                });
            });
        });
    }

    fn samples_piece_card(&mut self, ui: &mut egui::Ui, f: &Facts) {
        let split = f.info.is_some();
        let grid = f.grid.as_ref();
        step(ui, 3, t!("Zet het op een pad", "Put it on a pad"));
        let Some((a, b)) = self.samples.piece else {
            let text = t!("Klik hierboven op een deel van het liedje. Of druk op een pad om hem te horen en aan te passen.", "Click a part of the song above. Or press a pad to hear and edit it.");
            ui.add(egui::Label::new(theme::dim(text)).wrap());
            ui.add_space(4.0);
            ui.label(theme::small_label(tf!("Of neem een stuk vanaf {}", "Or take a piece from {}", fmt_time(self.samples.cursor))));
            self.samples_lengths(ui, f, self.samples.cursor);
            if split {
                ui.add_space(4.0);
                self.samples_fill_card(ui, f);
            }
            return;
        };
        let part = f.analysis.sections.iter().find(|x| {
            let (t0, t1) = (f.analysis.bars.get(x.start_bar).copied().unwrap_or(0.0), f.analysis.bar_end(x.end_bar.saturating_sub(1)));
            (a - t0).abs() < 0.05 && (b - t1).abs() < 0.05
        });
        let length = length_text(grid, (a, b));
        let name = part.map_or_else(|| length.clone(), |x| deck::section_label(&x.name));
        let place = format!("{} – {}{}", fmt_time(a), fmt_time(b), if part.is_some() { format!(" · {length}") } else { String::new() });
        let move_by = |by: f64| Some((a + by, b + by)).filter(|(x, y)| *x >= -0.01 && *y <= f.duration + 0.01);
        let mut to = None;
        Self::samples_card_head(ui, &name, &place, |ui| {
            if theme::icon_button_sized(ui, icon::CLOSE, t!("Weer het hele liedje (Esc)", "Back to the whole song (Esc)"), 28.0, false).clicked() {
                to = Some(None);
            }
            for (ic, tip, there) in
                [(icon::CHEVRON_RIGHT, t!("Het stuk hierna", "The next piece"), move_by(b - a)), (icon::CHEVRON_LEFT, t!("Het stuk hiervoor", "The previous piece"), move_by(a - b))]
            {
                if ui.add_enabled_ui(there.is_some(), |ui| theme::icon_button_sized(ui, ic, tip, 28.0, false)).inner.clicked() {
                    to = Some(there);
                }
            }
        });
        if let Some(to) = to {
            self.samples.choose(to);
            return;
        }
        self.samples_lengths(ui, f, a);
        // Wat voor beat dit is, in gewone woorden.
        if let (Some(info), Some(g)) = (&f.info, grid) {
            let (x, y) = ((g.beat(a) / 4.0).round() as i64, (g.beat(b) / 4.0).round() as i64);
            let p = rhythm::patterns(&rhythm::bars(&info.hits, g, x, y.max(x + 1)));
            let most = (0..p.beats.len()).max_by_key(|i| (p.of.iter().filter(|o| **o == Some(*i)).count(), std::cmp::Reverse(*i)));
            let words = most.map(|i| rhythm::feel(&p.beats[i]).into_iter().map(rhythm::Feel::label).collect::<Vec<_>>().join(" · ")).unwrap_or_default();
            if !words.is_empty() {
                ui.add(egui::Label::new(theme::small_label(words)).truncate());
            }
        }
        ui.add_space(4.0);
        let what = Some(self.samples.focus).filter(|c| split && *c != EVERYTHING).map(|c| self.samples_focus_name(c));
        let text = what.map_or_else(|| t!("Op een pad zetten", "Put on a pad").to_string(), |w| tf!("{w} op een pad", "{w} on a pad"));
        self.samples_to_free_pad(ui, &text);
        if split {
            ui.add_space(4.0);
            self.samples_fill_card(ui, f);
        }
    }

    /// De eerste vrije pad vullen met wat je koos; zelf op een lege pad drukken kan ook.
    fn samples_to_free_pad(&mut self, ui: &mut egui::Ui, text: &str) {
        if theme::primary_button(ui, icon::DOWN, text).on_hover_text(t!("Op de eerste vrije pad", "On the first free pad")).clicked() {
            let spot = self.samples.one.as_ref().map_or_else(|| self.samples.board.free(), |o| self.samples.board.free_for(o.cat));
            match spot {
                Some(p) => self.samples_place(p),
                None => self.toast_info(t!("Alle pads zijn bezet. Rechtsklik op een pad om hem te vervangen", "All pads are taken. Right-click a pad to replace it")),
            }
        }
        ui.add(egui::Label::new(theme::small_label(t!("Of druk op een lege pad, dan komt het daar.", "Or press an empty pad to put it there."))).wrap());
    }

    fn samples_focus_name(&self, c: crate::samples::lay::Cats) -> String {
        let one = TOP.into_iter().find(|t| t.0 == c).map(|t| top_name(t.1).to_string());
        one.unwrap_or_else(|| Cat::ALL.into_iter().filter(|x| x.within(c)).map(Cat::name).collect::<Vec<_>>().join(", "))
    }

    /// PadPlay het stuk laten knippen en over de pads verdelen.
    fn samples_fill_card(&mut self, ui: &mut egui::Ui, f: &Facts) {
        let empty = self.samples.board.pads.is_empty();
        theme::fold(ui, "samples_fill", t!("Pads vanzelf vullen", "Fill the pads for me"), "", empty, |ui| {
            ui.spacing_mut().item_spacing.y = 8.0;
            let text = if self.samples.piece.is_some() {
                t!("PadPlay knipt dit stuk en verdeelt het over je pads.", "PadPlay cuts up this piece and spreads it over your pads.")
            } else {
                t!("PadPlay knipt het liedje en verdeelt het over je pads.", "PadPlay cuts up the song and spreads it over your pads.")
            };
            ui.add(egui::Label::new(theme::small_label(text)).wrap());
            let tips = [
                t!("Elke klank die erin zit krijgt een eigen pad, elke soort een eigen rij", "Every sound gets its own pad, every kind its own row"),
                t!(
                    "Het stuk in gelijke blokjes: speel de pads van linksboven naar rechtsonder en je speelt het na",
                    "The piece in equal blocks: play the pads from top left to bottom right to play it back"
                ),
            ];
            if let Some(i) = theme::segmented(ui, &[t!("Losse klanken", "Separate sounds"), t!("Op volgorde", "In order")], usize::from(self.samples.cut == Cut::Order), &tips) {
                self.samples.cut = if i == 1 { Cut::Order } else { Cut::Sounds };
            }
            // Wat je hierboven koos gaat voor; anders deze soorten.
            if self.samples.focus == EVERYTHING {
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = Vec2::splat(6.0);
                    for c in Cat::ALL {
                        let on = c.within(self.cfg.sample_kinds);
                        if theme::pill(ui, c.name(), on).on_hover_text(c.help()).clicked() && (!on || self.cfg.sample_kinds != c.bit()) {
                            self.cfg.sample_kinds ^= c.bit();
                        }
                    }
                });
            }
            if self.samples.cut == Cut::Sounds {
                super::drums::one_or_all(ui, &mut self.cfg.sample_all);
            }
            let areas = Area::ALL.map(Area::name);
            let cur = Area::ALL.iter().position(|a| *a == self.samples.area).unwrap_or(0);
            ui.horizontal(|ui| {
                ui.label(theme::small_label(t!("Welke pads", "Which pads")));
                theme::dropdown(ui, "sample_area", areas[cur], 120.0, |ui| {
                    for (a, name) in Area::ALL.into_iter().zip(areas) {
                        ui.selectable_value(&mut self.samples.area, a, name);
                    }
                });
            });
            let what = match self.samples.focus {
                EVERYTHING => t!("Vullen", "Fill").to_string(),
                c => tf!("Vullen met {}", "Fill with {}", self.samples_focus_name(c).to_lowercase()),
            };
            let button = if empty && self.samples.piece.is_none() { theme::primary_button } else { theme::button };
            let tip = t!("Wat op die pads lag gaat weg. Ongedaan maken: Ctrl+Z", "Replaces what was on those pads. Undo: Ctrl+Z");
            if button(ui, icon::GRID, &what).on_hover_text(tip).clicked() {
                let s = &self.samples;
                let cats = if s.focus == EVERYTHING { self.cfg.sample_kinds } else { s.focus };
                let wish = Wish { cats, cut: s.cut, area: s.area, range: s.piece, one: !self.cfg.sample_all };
                self.samples_lay(f, wish);
            }
        });
    }

    /// Een stuk van 1, 2, 4 of 8 maten vanaf `at`.
    fn samples_lengths(&mut self, ui: &mut egui::Ui, f: &Facts, at: f64) {
        let Some(g) = &f.grid else { return };
        let bar = ((g.beat(at) + 0.05) / 4.0).floor().max(0.0) * 4.0;
        let ranges = [1usize, 2, 4, 8].map(|n| (n, (g.time(bar).max(0.0), g.time(bar + n as f64 * 4.0).min(f.duration))));
        let cur = ranges.iter().position(|(_, r)| self.samples.piece.is_some_and(|p| (p.0 - r.0).abs() < 0.02 && (p.1 - r.1).abs() < 0.02));
        let names = ranges.map(|(n, _)| if n == 1 { bars_text(1) } else { n.to_string() });
        let tips = ranges.map(|(n, _)| bars_text(n));
        let (names, tips) = (names.each_ref().map(String::as_str), tips.each_ref().map(String::as_str));
        if let Some(i) = theme::segmented(ui, &names, cur.unwrap_or(usize::MAX), &tips) {
            self.samples.choose(Some(ranges[i].1));
        }
    }

    /// Een zelf aangewezen klank: horen, knippen, zeggen wat het is, en op een pad.
    fn samples_one_card(&mut self, ui: &mut egui::Ui, f: &Facts) {
        let Some(mut o) = self.samples.one.clone() else { return };
        let home = o.row.kind().and_then(|_| self.samples_home(o.row, o.from));
        let (mut listen, mut close) = (false, false);
        let often = if o.times.len() > 1 { tf!(" · {}× in het liedje", " · {}× in the song", o.times.len()) } else { String::new() };
        Self::samples_card_head(ui, o.cat.name(), &tf!("op {}{often}", "at {}{often}", fmt_time(o.from)), |ui| {
            close = theme::icon_button_sized(ui, icon::CLOSE, t!("Toch niet (Esc)", "Never mind (Esc)"), 28.0, false).clicked();
        });
        let part = match o.wide {
            Wide::Own => Some(o.row.own_part(f.info.as_ref().is_some_and(|i| i.apart()))),
            Wide::Drums => Some(Part::Drums),
            Wide::All => None,
        };
        ui.horizontal(|ui| {
            listen |= deck::play_button_sized(ui, false, t!("Nog eens horen", "Hear it again"), 40.0);
            let c = Clip { song: f, part, color: theme::led(o.cat.color()), range: (o.from, o.to), on_beat: false, now: None };
            let (range, done) = self.samples_clip(ui, &c, 60.0);
            if let Some(r) = range {
                (o.from, o.to) = r;
            }
            listen |= done;
        });
        let drums = o.row.part() == Part::Drums;
        if drums {
            const KINDS: [Cat; 4] = [Cat::Kick, Cat::Snare, Cat::HiHat, Cat::Perc];
            ui.label(theme::small_label(t!("Dit is", "This is")));
            let cur = KINDS.iter().position(|c| *c == o.cat).unwrap_or(usize::MAX);
            if let Some(i) = theme::segmented(ui, &KINDS.map(Cat::name), cur, &KINDS.map(Cat::help)) {
                o.cat = KINDS[i];
            }
        }
        let own = (o.row != Cat::Beat).then(|| (Wide::Own, o.row.name(), t!("Alleen dit geluid, de rest is weg", "Only this sound, without the rest")));
        let all = [
            (Wide::Drums, t!("Alle drums", "All drums"), t!("Alle drums die hier klinken", "All drums that sound here")),
            (Wide::All, t!("Alles", "Everything"), t!("Zoals het in het liedje klinkt", "As it sounds in the song")),
        ];
        let wide: Vec<_> = own.into_iter().chain(all.into_iter().filter(|w| drums || w.0 == Wide::All)).collect();
        ui.label(theme::small_label(t!("Wat je hoort", "What you hear")));
        let cur = wide.iter().position(|w| w.0 == o.wide).unwrap_or(0);
        let (names, tips): (Vec<&str>, Vec<&str>) = wide.iter().map(|w| (w.1, w.2)).unzip();
        if let Some(i) = theme::segmented(ui, &names, cur, &tips) {
            o.wide = wide[i].0;
            listen = true;
        }
        self.samples.one = (!close).then_some(o);
        if close {
            return;
        }
        ui.add_space(4.0);
        self.samples_to_free_pad(ui, t!("Op een pad zetten", "Put on a pad"));
        if let Some(pad) = home
            && let Some(name) = self.samples.board.at(pad).map(|i| self.samples.board.pads[i].shown())
            && theme::button(ui, icon::GRID, &tf!("Ligt al op {name}", "Already on {name}")).on_hover_text(t!("Die pad openen", "Open that pad")).clicked()
        {
            self.samples_select(Some(pad));
        }
        if listen {
            self.samples_listen(f);
        }
    }

    fn samples_pad_card(&mut self, ui: &mut egui::Ui, i: usize) {
        let old = self.samples.board.pads[i].clone();
        let mut p = old.clone();
        let pad = p.pad;
        let (from, is_song) = match &p.source {
            Source::Song { path, .. } => (path.clone(), true),
            Source::File { path } => (path.clone(), false),
        };
        let here = self.samples.is_from_song(&p);
        let (beat, own, pulled) = (is_beat(&p), p.beat.is_some(), !self.samples.board.parts_of(&p).is_empty());
        let title = title_of(&from, &self.library.tracks);
        let (mut remove, mut close, mut apart, mut make) = (false, false, false, false);
        let mut linked: Option<(PathBuf, String)> = None;

        // Naam en kleur.
        ui.horizontal(|ui| {
            ui.set_height(30.0);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 2.0;
                close = theme::icon_button_sized(ui, icon::CLOSE, t!("Klaar", "Done"), 28.0, false).clicked();
                remove = theme::icon_button_sized(ui, icon::DELETE, t!("Van de pad halen (Delete)", "Remove from pad (Delete)"), 28.0, false).clicked();
                ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    let dot = theme::swatch(ui, theme::led(p.color), false, 22.0).on_hover_text(t!("Kleur", "Colour"));
                    egui::Popup::menu(&dot).show(|ui| {
                        ui.horizontal(|ui| {
                            for c in Cat::ALL.map(Cat::color).into_iter().chain([Rgb::new(90, 130, 255), Rgb::new(255, 255, 255)]) {
                                if theme::swatch(ui, theme::led(c), p.color == c, 22.0).clicked() {
                                    p.color = c;
                                }
                            }
                        });
                    });
                    let mut name = p.shown();
                    let field = egui::TextEdit::singleline(&mut name).desired_width(ui.available_width() - 12.0).char_limit(40).font(FontId::new(14.0, theme::semibold()));
                    if ui.add(field).changed() {
                        p.name = name;
                    }
                });
            });
        });

        // Horen en knippen.
        ui.horizontal(|ui| {
            let ringing = self.samples.ringing.get(&pad).copied();
            if deck::play_button_sized(ui, ringing.is_some(), t!("Deze pad laten horen", "Play this pad"), 40.0) {
                match ringing {
                    Some(_) => {
                        self.samples_stop(pad, 0.03);
                    }
                    None => self.samples_press(pad, 127),
                }
            }
            if own {
                ui.vertical(|ui| {
                    ui.label(theme::strong(t!("Zelfgemaakte beat", "Your own beat")));
                    ui.add(egui::Label::new(theme::small_label(tf!("Met de drums van {title}", "With the drums from {title}"))).truncate());
                });
                return;
            }
            let ctx = self.ctx.clone();
            let facts = if is_song { self.deck.facts(&ctx, &from, &title) } else { None };
            let now = ringing.map(|r| std::time::Instant::now().saturating_duration_since(r.from).as_secs_f64());
            let length = (p.end - p.start).max(0.01);
            let now = now.map(|t| p.start + if ringing.is_some_and(|r| r.looped) { t % length } else { t.min(length) });
            let color = theme::led(p.color);
            let Some(song) = facts else { return self.samples_file_wave(ui, &p, now, color, 60.0) };
            let part = match &p.source {
                Source::Song { parts, .. } if parts.len() == 1 && song.info.is_some() => Some(parts[0]),
                _ => None,
            };
            let c = Clip { song: &song, part, color, range: (p.start, p.end), on_beat: p.mode == PadMode::Loop, now };
            if let (Some(r), _) = self.samples_clip(ui, &c, 60.0) {
                (p.start, p.end) = r;
            }
        });
        let longest = crate::samples::MAX_SECS;
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(6.0, 8.0);
            if !own {
                ui.label(theme::small_label(t!("Van", "From")));
                let (a, b) = (p.start, p.end);
                clip_edit::time_field(ui, &mut p.start, 0.0..=(b - 0.02).max(0.0), t!("Waar het begint", "Where it starts"));
                ui.label(theme::small_label(t!("tot", "to")));
                clip_edit::time_field(ui, &mut p.end, a + 0.02..=a + longest, t!("Waar het stopt", "Where it ends"));
                ui.add_space(10.0);
            }
            theme::room_for(ui, 190.0);
            ui.label(theme::small_label("Volume"));
            ui.spacing_mut().slider_width = (ui.available_size_before_wrap().x - 60.0).clamp(70.0, 150.0);
            let mut v = p.gain * 100.0;
            if ui.add(egui::Slider::new(&mut v, 0.0..=200.0).suffix("%").fixed_decimals(0)).changed() {
                p.gain = v / 100.0;
            }
        });

        // Hoe hij speelt.
        let modes: Vec<&str> = PadMode::ALL.iter().map(|m| m.name()).collect();
        let cur = PadMode::ALL.iter().position(|m| *m == p.mode).unwrap_or(0);
        let tips = [
            t!("Eén tik speelt het hele stuk", "One tap plays the whole thing"),
            t!("Klinkt zolang je vasthoudt", "Plays for as long as you hold it"),
            t!("Blijft herhalen tot je weer drukt; loops lopen samen gelijk", "Repeats until you press again; loops stay in time together"),
        ];
        if let Some(k) = theme::segmented(ui, &modes, cur, &tips) {
            p.mode = PadMode::ALL[k];
        }

        if beat {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = Vec2::splat(8.0);
                let (text, tip) = if pulled {
                    (t!("Bij elkaar halen", "Put back together"), t!("De losse delen weer weg; de beat zelf blijft", "Removes the separate parts; the beat itself stays"))
                } else {
                    (t!("Uit elkaar halen", "Take apart"), t!("Kick, snare en hi-hat van deze beat elk op een eigen pad", "Kick, snare and hi-hat of this beat each on their own pad"))
                };
                apart = theme::button(ui, if pulled { icon::LAYERS } else { icon::CUT }, text).on_hover_text(tip).clicked();
                let (text, tip) = if own {
                    (t!("Beat aanpassen", "Edit beat"), t!("Klappen aan- en uitzetten", "Turn hits on and off"))
                } else {
                    (t!("Beat maken", "Make a beat"), t!("Een eigen beat maken, met deze als begin. Deze blijft zoals hij is", "Make your own beat, starting from this one. This one stays as it is"))
                };
                make = theme::button(ui, icon::DRUM, text).on_hover_text(tip).clicked();
            });
        }

        // Een losse drum uit een liedje: zo ook in de Studio.
        let (mut keep, mut forget) = (false, None);
        if p.loose_drum().is_some() {
            let kept = self.samples_cut(&p);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = Vec2::splat(8.0);
                if kept.as_ref().is_some_and(|c| c.same(&p)) {
                    ui.label(theme::small_label(t!("Klinkt ook zo in de Studio", "Sounds like this in the Studio too")).color(theme::ACCENT()));
                } else {
                    let tip = t!(
                        "Deze drum klinkt dan in de Studio en in al je covers van dit liedje precies zoals hier.\nMet volume op 100% is hij daar zo hard als in het liedje",
                        "This drum then sounds exactly like this in the Studio and in all your covers of this song.\nAt 100% volume it is as loud there as in the song"
                    );
                    keep = theme::button(ui, icon::SAVE, t!("Opslaan voor Studio", "Save for Studio")).on_hover_text(tip).clicked();
                }
                if let Some(c) = kept {
                    let tip = t!("In de Studio weer de klank van het liedje zelf. Deze pad blijft zoals hij is", "The song's own sound in the Studio again. This pad stays as it is");
                    if theme::button(ui, icon::UNDO, t!("Studio terugzetten", "Reset Studio")).on_hover_text(tip).clicked() {
                        forget = Some(c.id);
                    }
                }
            });
        }

        let extra = p.pitch != 0.0 || p.reverse;
        theme::fold(ui, "samples_pad_more", t!("Meer", "More"), if extra { t!("aangepast", "changed") } else { "" }, false, |ui| {
            ui.spacing_mut().item_spacing.y = 6.0;
            theme::prop_row(ui, t!("Toonhoogte", "Pitch"), |ui| {
                ui.spacing_mut().slider_width = (ui.available_width() - 60.0).clamp(60.0, 180.0);
                ui.add(egui::Slider::new(&mut p.pitch, -12.0..=12.0).step_by(1.0).fixed_decimals(0)).on_hover_text(t!("In halve tonen", "In semitones"));
            });
            theme::prop_row(ui, t!("Achterstevoren", "Reverse"), |ui| {
                theme::toggle(ui, &mut p.reverse);
            });
            theme::prop_row(ui, t!("Afkappen", "Cut off"), |ui| {
                let name = |g: u8| if g == 0 { t!("Niets", "Nothing").to_string() } else { tf!("Groep {g}", "Group {g}") };
                theme::dropdown(ui, "sample_choke", &name(p.choke), 120.0, |ui| {
                    for g in 0..=8 {
                        ui.selectable_value(&mut p.choke, g, name(g));
                    }
                });
                theme::info(ui, t!("Pads in dezelfde groep stoppen elkaar, zoals een open en een dichte hi-hat", "Pads in the same group stop each other, like an open and a closed hi-hat"));
            });
            if here && !own {
                let n = p.moments().len();
                ui.label(theme::small_label(tf!("Klinkt {n}× in het liedje", "Sounds {n}× in the song")));
            }
        });
        if !here && is_song {
            ui.add(egui::Label::new(theme::small_label(tf!("Uit {title}", "From {title}"))).truncate());
            if theme::button(ui, icon::MUSIC, t!("Dat liedje tonen", "Show that song")).clicked() {
                linked = Some((from.clone(), title.clone()));
            }
        }

        if keep {
            self.samples_to_studio(&p);
        } else if let (Some(id), Some(key)) = (forget, p.source.song_key()) {
            self.forget_cut(key, id);
        }
        // Een druk hierboven kan de pad intussen vervangen hebben; dan niet terugzetten.
        if p != old
            && let Some(q) = self.samples.board.at(pad).map(|i| &mut self.samples.board.pads[i]).filter(|q| **q == old)
        {
            let range = (p.start, p.end);
            (p.start, p.end) = (old.start, old.end);
            *q = p;
            if range != (old.start, old.end) {
                self.samples_trim(pad, range);
            }
        }
        if let Some((path, title)) = linked {
            self.samples_add_song(&path, &title);
            self.samples_select(Some(pad));
        } else if apart {
            self.samples_apart(pad);
        } else if make {
            self.maker_open(pad);
        } else if close {
            self.samples.sel = None;
        } else if remove {
            self.samples_remove(pad);
        }
    }

    /// De golf van een eigen geluidsbestand: precies wat de pad laat horen.
    fn samples_file_wave(&mut self, ui: &mut egui::Ui, p: &SamplePad, now: Option<f64>, color: Color32, h: f32) {
        let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), h), Sense::hover());
        ui.painter().rect(rect, CornerRadius::same(theme::PILL), theme::PANEL(), Stroke::new(1.0, theme::BORDER()), StrokeKind::Inside);
        let (rate, ctx) = (self.game.audio_rate(), self.ctx.clone());
        let Some(buf) = self.samples.sound(p, rate, &self.deck.sources, &ctx) else { return };
        let n = buf.len() / 2;
        let at = |x: f32| (f64::from((x - rect.left()) / rect.width()).clamp(0.0, 1.0) * n as f64) as usize;
        let peak = |a: f32, b: f32| {
            let (a, b) = (at(a), at(b).max(at(a) + 1).min(n));
            // Een lang bestand hoeft niet sample voor sample.
            (a..b).step_by((b.saturating_sub(a) / 48).max(1)).filter_map(|i| buf.get(i * 2)).fold(0.0f32, |m, v| m.max(v.abs()))
        };
        deck::paint_wave(ui.painter(), rect.shrink2(Vec2::new(1.0, 6.0)), color, peak);
        if let Some(t) = now {
            let x = rect.left() + ((t - p.start) / (p.end - p.start).max(0.01)) as f32 * rect.width();
            ui.painter().vline(x, rect.y_range(), Stroke::new(1.5, theme::TEXT()));
        }
    }
}

/// De naam van een groep in de knoppen boven: de beat staat daar voor alle drums.
fn top_name(c: Cat) -> &'static str {
    if c == Cat::Beat { "Drums" } else { c.name() }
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
        assert_eq!(length_text(Some(&g), (2.0, 2.5)), "0,5 s");
        assert_eq!(length_text(None, (0.0, 4.0)), "4,0 s");
    }

    #[test]
    fn time_and_place_belong_together() {
        let s = Scale { left: 100.0, width: 400.0, from: 10.0, secs: 8.0 };
        assert_eq!((s.x(10.0), s.x(18.0)), (100.0, 500.0));
        assert!((s.t(s.x(13.3)) - 13.3).abs() < 1e-4);
    }
}
