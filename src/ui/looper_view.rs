//! Het scherm van de Looper: werkbalk, loopvakjes, het gekozen spoor en de browserkolom.

use super::deck::{self, ShelfAct, letter_button, paint_wave, play_button};
use super::looper::{Page, View};
use super::notes::Target;
use super::pad_view::{self, PadOptions};
use super::shell::Undo;
use super::theme::{self, icon};
use super::timeline::paint_notes;
use super::{App, library};
use crate::audio::input;
use crate::audio::instruments::{Sound, Synth};
use crate::device::{Pad, PadEvent};
use crate::download::{self, Extra};
use crate::mix::{self, BAR, COLUMNS, Clip, Content, SLOTS};
use crate::song::parts::Part;
use eframe::egui::{self, Align2, Color32, CornerRadius, FontId, Rect, Sense, Stroke, StrokeKind, Vec2, pos2};
use std::time::Instant;

/// Families van de 128 instrumenten, acht per stuk.
const FAMILIES: [&str; 16] =
    ["Piano", "Klokjes", "Orgel", "Gitaar", "Bas", "Strijkers", "Ensemble", "Koper", "Riet", "Fluit", "Synth-lead", "Synth-pad", "Synth-effecten", "Wereld", "Slagwerk", "Geluiden"];

/// Wat je van een liedje kunt gebruiken: (naam, sporen, elk apart).
const PIECES: [(&str, &[Part], bool); 7] = [
    ("Hele liedje", &[], false),
    ("Drums", &[Part::Drums], false),
    ("Bas", &[Part::Bass], false),
    ("Zang", &[Part::Vocals], false),
    ("Rest", &[Part::Rest], false),
    ("Zonder zang", &[Part::Drums, Part::Bass, Part::Rest], false),
    ("Alle sporen los", &[], true),
];

impl App {
    pub(super) fn looper_view(&mut self, ui: &mut egui::Ui) {
        let n = self.looper.session.lanes.len();
        let mut sub = if n == 1 { "1 spoor".to_string() } else { format!("{n} sporen") };
        if let Some(k) = self.looper.session.key {
            sub.push_str(&format!(" · {}", k.name()));
        }
        let title = self.looper.session.name.clone();
        theme::toolbar(ui, &title, &sub, |ui| {
            let (undo, redo) = (self.looper.history.can_undo(), self.looper.history.can_redo());
            if ui.add_enabled_ui(redo, |ui| theme::icon_button_sized(ui, icon::REDO, "Opnieuw (Ctrl+Y)", theme::CONTROL_H, false)).inner.clicked() {
                self.looper_undo(true);
            }
            if ui.add_enabled_ui(undo, |ui| theme::icon_button_sized(ui, icon::UNDO, "Ongedaan maken (Ctrl+Z)", theme::CONTROL_H, false)).inner.clicked() {
                self.looper_undo(false);
            }
            match self.looper.exporting() {
                Some(f) => {
                    theme::progress_bar(ui, 90.0, f, theme::ACCENT());
                    ui.label(theme::small_label("Bewaren…"));
                }
                None => {
                    if theme::button(ui, icon::EXPORT, "Bewaren als geluid").on_hover_text("De tijdlijn als WAV of FLAC").clicked() {
                        self.looper_export();
                    }
                }
            }
        });
        ui.add_space(10.0);
        self.looper_transport(ui);
        ui.add_space(12.0);
        match self.looper.view {
            View::Loops => self.loops_view(ui),
            View::Timeline => self.timeline_view(ui),
        }
        let ctx = ui.ctx().clone();
        self.notes_window(&ctx);
        self.blend_window(&ctx);
        self.looper_repaint(ui);
    }

    fn looper_transport(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            let sel = usize::from(self.looper.view == View::Timeline);
            if let Some(i) = theme::segmented(ui, &["Loopen", "Tijdlijn"], sel, &["Vakjes opnemen en starten, met je Launchpad en keyboard", "Alles onder elkaar zetten, zoals in een videobewerker"]) {
                self.looper_stop();
                self.looper.view = if i == 1 { View::Timeline } else { View::Loops };
            }
            ui.add_space(4.0);
            if play_button(ui, self.looper.playing, if self.looper.playing { "Stop (spatie)" } else { "Afspelen (spatie)" }) {
                self.looper_play();
            }
            let t = self.now();
            match self.looper.view {
                View::Timeline => {
                    let on = self.looper.line_recording().is_some();
                    if record(ui, on, t, "Opnemen wat je speelt op het gekozen spoor (R)") {
                        self.looper_record_line();
                    }
                    if theme::icon_button_sized(ui, icon::LOOP, "Het gekozen stuk herhalen (L). Sleep over de maten om het te kiezen.", theme::CONTROL_H, self.looper.line.looping).clicked() {
                        if self.looper.session.region.is_none() {
                            let end = (self.looper.session.length() / BAR).ceil().max(1.0) * BAR;
                            self.looper.session.region = Some((0.0, end.min(4.0 * BAR)));
                        }
                        self.looper.line.looping ^= true;
                    }
                }
                View::Loops => {
                    let on = self.looper.live.logging();
                    if record(ui, on, t, "Wat je nu loopt op de tijdlijn zetten") {
                        let now = self.looper_now();
                        self.looper_log(now);
                    }
                }
            }
            if theme::icon_button_sized(ui, icon::METRONOME, "Metronoom", theme::CONTROL_H, self.looper.click).clicked() {
                self.looper.click ^= true;
            }
            let mut bpm = self.looper.bpm_edit.unwrap_or(self.looper.session.bpm as f32);
            if theme::number(ui, &mut bpm, *mix::BPM_RANGE.start() as f32..=*mix::BPM_RANGE.end() as f32, 1, "") {
                self.looper.bpm_edit = Some(bpm);
            }
            // Pas als je loslaat: een ander tempo rekent al het geluid opnieuw uit.
            if let Some(b) = self.looper.bpm_edit
                && !ui.input(|i| i.pointer.any_down())
                && !theme::typing(ui.ctx())
            {
                self.looper.session.bpm = f64::from((b * 10.0).round() / 10.0);
                self.looper.bpm_edit = None;
            }
            ui.label(theme::small_label("BPM"));
            let beat = if self.looper.view == View::Timeline { Some(self.looper.line.cursor) } else { self.looper_now() };
            if let Some(b) = beat {
                let text = format!("{}.{}", (b / BAR) as i64 + 1, (b.rem_euclid(BAR)) as i64 + 1);
                let (r, _) = ui.allocate_exact_size(Vec2::new(54.0, 32.0), Sense::hover());
                ui.painter().text(r.left_center() + Vec2::new(6.0, 0.0), Align2::LEFT_CENTER, text, FontId::monospace(13.0), theme::TEXT());
            }
            if self.looper_busy() || self.looper.awaits() {
                ui.add(egui::Spinner::new().size(14.0).color(theme::MUTED())).on_hover_text("Geluid klaarzetten");
            }
            self.looper_incoming_status(ui);
        });
    }

    /// Een liedje dat eerst nog gesplitst of gedownload moet worden.
    fn looper_incoming_status(&mut self, ui: &mut egui::Ui) {
        let Some((path, title)) = self.looper.waiting_for() else { return };
        ui.label(theme::small_label(library::fit(ui, &title, &FontId::proportional(11.5), 120.0)));
        if !self.split_control(ui, &path, &title) && ui.available_width() < 10.0 {
            ui.ctx().request_repaint();
        }
    }

    // ---------- loopvakjes ----------

    fn loops_view(&mut self, ui: &mut egui::Ui) {
        let all = ui.available_rect_before_wrap();
        ui.allocate_rect(all, Sense::hover());
        let side = if all.width() > 900.0 { 290.0 } else { 236.0 };
        let left = Rect::from_min_max(all.min, pos2(all.right() - side - 20.0, all.bottom()));
        let right = Rect::from_min_max(pos2(all.right() - side, all.top()), all.max);
        let n = self.looper.session.lanes.len().min(COLUMNS);
        let cols = (n + usize::from(n < COLUMNS)).max(5);
        let gap = 8.0;
        let w = ((left.width() - gap * (cols - 1) as f32) / cols as f32).min(150.0);
        let head = 44.0;
        let foot = 30.0;
        let h = ((left.height() - head - foot - 30.0 - gap * (SLOTS + 1) as f32) / SLOTS as f32).clamp(34.0, 84.0);
        let beat = self.looper_now();
        let mut act = None;
        for x in 0..n {
            let cx = left.left() + x as f32 * (w + gap);
            let hr = Rect::from_min_size(pos2(cx, left.top()), Vec2::new(w, head));
            if let Some(a) = self.loop_head(ui, hr, x) {
                act = Some((x, a));
            }
            for k in 0..SLOTS {
                let r = Rect::from_min_size(pos2(cx, left.top() + head + gap + k as f32 * (h + gap)), Vec2::new(w, h));
                self.loop_slot(ui, r, x, k, beat);
            }
            let y = left.top() + head + gap + SLOTS as f32 * (h + gap);
            let l = &mut self.looper.session.lanes[x];
            let b = |k: f32| Rect::from_min_size(pos2(cx + k * 27.0, y), Vec2::new(23.0, 22.0));
            if letter_button(ui, b(0.0), "M", l.mute, theme::WARN, "Dempen") {
                l.mute ^= true;
            }
            if letter_button(ui, b(1.0), "S", l.solo, theme::ACCENT(), "Alleen dit spoor") {
                l.solo ^= true;
            }
            let on = self.looper.live.lanes.get(x).is_some_and(|l| l.playing.is_some() || l.next.is_some());
            if on && w > 84.0 && theme::icon_at(ui, b(2.0), icon::STOP, 11.0, "Dit spoor stil op de volgende maat").clicked() {
                self.looper_stop_lane(x);
            }
        }
        if n < COLUMNS {
            let r = Rect::from_min_size(pos2(left.left() + n as f32 * (w + gap), left.top()), Vec2::new(w, head));
            let resp = ui.interact(r, ui.scope_id().with("add_lane"), Sense::click());
            let c = if resp.hovered() { theme::TEXT() } else { theme::MUTED() };
            ui.painter().rect(r, CornerRadius::same(6), if resp.hovered() { theme::HOVER() } else { Color32::TRANSPARENT }, Stroke::new(1.0, theme::BORDER()), StrokeKind::Inside);
            ui.painter().text(r.center(), Align2::CENTER_CENTER, if w > 70.0 { theme::icon_text(icon::ADD, "Spoor") } else { icon::ADD.into() }, FontId::proportional(12.5), c);
            resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "Spoor toevoegen"));
            if resp.clicked() {
                self.looper_add_lane();
            }
        }
        let y = left.top() + head + gap + SLOTS as f32 * (h + gap) + foot + 8.0;
        ui.painter().text(pos2(left.left(), y), Align2::LEFT_CENTER, self.loops_hint(), FontId::proportional(12.0), theme::MUTED());
        if let Some((i, a)) = act {
            self.lane_act(i, a);
        }
        let mut side = ui.new_child(egui::UiBuilder::new().max_rect(right).id_salt("loop_side"));
        self.loop_side(&mut side);
    }

    fn loops_hint(&self) -> &'static str {
        let s = &self.looper;
        match &s.live.rec {
            Some(r) if r.from.is_none() && r.audio => "Opnemen… Klik nog eens op het vakje als de loop klaar is.",
            Some(r) if r.free => "Speel maar. Klik nog eens op het vakje als de loop klaar is: dat bepaalt het tempo.",
            Some(r) if r.to.is_some() => "Nog even: de loop sluit op de maat.",
            Some(_) => "Opnemen… Klik nog eens op het vakje om te sluiten.",
            None if !s.session.has_loops() => "Klik op een leeg vakje en speel iets. Klik nog eens en het blijft doorgaan.",
            None => "Klik op een vakje om te starten of te stoppen. Rechts klikken voor meer.",
        }
    }

    fn loop_head(&mut self, ui: &mut egui::Ui, r: Rect, i: usize) -> Option<super::timeline::LaneAct> {
        if let Some((k, text, fresh)) = &mut self.looper.lane_naming
            && *k == i
        {
            let done = theme::name_field_at(ui, Rect::from_min_size(r.min, Vec2::new(r.width(), 28.0)), "", text, fresh);
            if done != theme::Naming::Busy {
                let (k, text, _) = self.looper.lane_naming.take().unwrap();
                if done == theme::Naming::Done && !text.trim().is_empty() {
                    self.looper.session.lanes[k].name = text.trim().to_string();
                }
            }
            return None;
        }
        let resp = ui.interact(r, ui.scope_id().with(("loop_head", i)), Sense::click());
        let on = self.looper.lane == i;
        let l = &self.looper.session.lanes[i];
        let p = ui.painter();
        if on || resp.hovered() {
            p.rect_filled(r, CornerRadius::same(6), if on { theme::PRESSED() } else { theme::HOVER() });
        }
        p.rect_filled(
            Rect::from_min_size(pos2(r.left() + 8.0, r.bottom() - 3.0), Vec2::new(r.width() - 16.0, 3.0)),
            CornerRadius::same(2),
            theme::led(l.color).gamma_multiply(if on { 1.0 } else { 0.6 }),
        );
        let (font, small) = (FontId::new(12.5, theme::semibold()), FontId::proportional(10.5));
        p.text(pos2(r.left() + 8.0, r.top() + 13.0), Align2::LEFT_CENTER, library::fit(ui, &l.name, &font, r.width() - 14.0), font, theme::TEXT());
        p.text(pos2(r.left() + 8.0, r.top() + 29.0), Align2::LEFT_CENTER, library::fit(ui, &l.about(), &small, r.width() - 14.0), small, theme::MUTED());
        let name = l.name.clone();
        resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, on, &name));
        if resp.clicked() || resp.secondary_clicked() {
            self.looper.lane = i;
        }
        if resp.double_clicked() {
            self.looper.lane_naming = Some((i, name, true));
        }
        let mut act = None;
        resp.context_menu(|ui| act = self.lane_menu(ui, i));
        act
    }

    fn loop_slot(&mut self, ui: &mut egui::Ui, r: Rect, lane: usize, slot: usize, beat: Option<f64>) {
        let resp = ui.interact(r, ui.scope_id().with(("slot", lane, slot)), Sense::click());
        let s = &self.looper;
        let l = &s.session.lanes[lane];
        let color = theme::led(l.color);
        let st = s.live.lanes.get(lane).copied().unwrap_or_default();
        let rec = s.live.rec.as_ref().filter(|x| (x.lane, x.slot) == (lane, slot));
        let round = CornerRadius::same(6);
        let p = ui.painter_at(r.expand(2.0));
        let t = ui.input(|i| i.time);
        let playing = st.playing.filter(|x| x.0 == slot);
        let next = st.next.is_some_and(|n| n.1.map(|x| x.0) == Some(slot));
        let stopping = playing.is_some() && st.next.is_some_and(|n| n.1.map(|x| x.0) != Some(slot));
        if let Some(x) = rec {
            let wait = x.from.is_none() && !x.audio || x.from.is_some_and(|f| beat.is_none_or(|b| b < f));
            let a = if wait { 0.25 + 0.2 * ((t * 5.0).sin() as f32).abs() } else { 0.85 };
            p.rect_filled(r, round, theme::REC.gamma_multiply(a));
            let text = match (x.from, x.to, beat) {
                (None, _, _) if x.audio => "Opnemen".to_string(),
                (None, _, _) => "Speel…".into(),
                (Some(f), _, Some(b)) if b < f => format!("{:.0}", (f - b).ceil()),
                (Some(f), _, Some(b)) => format!("{} {}", ((b - f) / BAR) as i64 + 1, if b - f < BAR { "maat" } else { "maten" }),
                _ => "Opnemen".into(),
            };
            p.text(r.center(), Align2::CENTER_CENTER, text, FontId::new(12.5, theme::semibold()), if wait { theme::TEXT() } else { Color32::WHITE });
        } else if let Some(c) = l.slot(slot) {
            let a = match (playing.is_some(), next || stopping) {
                (_, true) => 0.22 + 0.28 * ((t * 8.0).sin() as f32).abs(),
                (true, _) => 0.5,
                _ => 0.2,
            };
            p.rect_filled(r, round, theme::PANEL());
            p.rect_filled(r, round, color.gamma_multiply(a));
            let inner = Rect::from_min_max(r.min + Vec2::new(6.0, 20.0), r.max - Vec2::new(6.0, 5.0));
            let ink = if playing.is_some() && theme::is_dark() { Color32::WHITE.gamma_multiply(0.9) } else { color };
            self.slot_content(&p, inner, c, l, ink);
            let font = FontId::proportional(11.0);
            p.text(pos2(r.left() + 7.0, r.top() + 11.0), Align2::LEFT_CENTER, library::fit(ui, &c.name, &font, r.width() - 24.0), font, theme::TEXT());
            if playing.is_some() || resp.hovered() {
                let ic = if playing.is_some() { icon::STOP } else { icon::PLAY };
                p.text(pos2(r.right() - 11.0, r.top() + 11.0), Align2::CENTER_CENTER, ic, FontId::proportional(8.5), theme::TEXT());
            }
            if let (Some((_, from)), Some(b)) = (playing, beat) {
                let period = c.period().max(0.25);
                let x = inner.left() + ((b - from).rem_euclid(period) / period) as f32 * inner.width();
                p.vline(x, inner.y_range(), Stroke::new(1.5, theme::TEXT()));
            }
        } else {
            p.rect_filled(r, round, if resp.hovered() { theme::HOVER() } else { theme::RAISED() });
            if resp.hovered() {
                p.circle_filled(r.center(), 5.0, theme::REC);
            }
        }
        let line = if playing.is_some() { color } else { theme::BORDER() };
        p.rect_stroke(r, round, Stroke::new(if playing.is_some() { 1.5 } else { 1.0 }, line), StrokeKind::Inside);
        let filled = l.slot(slot).is_some();
        resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, playing.is_some(), format!("Loop {} van spoor {}", slot + 1, lane + 1)));
        // Op het indrukken, niet pas bij het loslaten: anders valt de loop te laat.
        if resp.is_pointer_button_down_on() && ui.input(|i| i.pointer.primary_pressed()) {
            self.looper_press_slot(lane, slot, Instant::now());
        }
        if resp.double_clicked() && filled {
            // Twee keer drukken heft elkaar op; het gaat om de noten.
            if self.looper.session.lanes[lane].slot(slot).is_some_and(|c| c.notes().is_some()) {
                self.looper_edit_notes(Target::Slot(lane, slot));
            }
        }
        if resp.secondary_clicked() {
            self.looper.lane = lane;
        }
        resp.context_menu(|ui| self.slot_menu(ui, lane, slot));
    }

    fn slot_content(&self, p: &egui::Painter, r: Rect, c: &Clip, lane: &mix::Lane, ink: Color32) {
        if r.height() < 6.0 {
            return;
        }
        let period = c.period().max(0.25);
        match &c.content {
            Content::Notes(pat) => paint_notes(p, r, pat, ink, |b| r.left() + (b / period) as f32 * r.width()),
            Content::Audio(_) => {
                if let Some((wave, _)) = self.looper_peaks(c, &lane.sound) {
                    let secs = period * 60.0 / self.looper.session.bpm;
                    let t = |x: f32| f64::from((x - r.left()) / r.width()) * secs;
                    paint_wave(p, r, ink, |a, b| deck::peak(&wave, mix::render::WAVE, t(a), t(b)));
                }
            }
        }
    }

    fn slot_menu(&mut self, ui: &mut egui::Ui, lane: usize, slot: usize) {
        let Some(c) = self.looper.session.lanes.get(lane).and_then(|l| l.slot(slot)).cloned() else {
            let notes = self.looper.session.lanes.get(lane).is_some_and(|l| l.sound != Sound::Input);
            if notes && ui.button(theme::icon_text(icon::EDIT, "Noten tekenen")).clicked() {
                let pat = mix::Pattern { period: BAR, ..Default::default() };
                self.looper.session.set_slot(lane, slot, Some(Clip::new(format!("Loop {}", slot + 1), 0.0, BAR, Content::Notes(pat))));
                self.looper_edit_notes(Target::Slot(lane, slot));
            }
            return;
        };
        if c.notes().is_some() {
            if ui.button(theme::icon_text(icon::EDIT, "Noten bewerken")).clicked() {
                self.looper_edit_notes(Target::Slot(lane, slot));
            }
            if ui.button(theme::icon_text(icon::GRID, "Strak op de maat")).clicked() {
                let mut c = c.clone();
                if let Content::Notes(p) = &mut c.content {
                    p.quantize(0.25);
                }
                self.looper.session.set_slot(lane, slot, Some(c));
            }
        }
        if ui.button(theme::icon_text(icon::COPY, "Naar de tijdlijn")).clicked() {
            let at = (self.looper.session.length() / BAR).ceil() * BAR;
            let mut c = c.clone();
            c.start = at;
            c.len = c.period().max(BAR);
            self.looper.session.place(lane, c);
            self.toast_good("Staat achteraan op de tijdlijn");
        }
        if ui.button(theme::icon_text(icon::DELETE, "Wissen")).clicked() {
            self.looper_clear_slot(lane, slot);
        }
    }

    /// Rechts: het gekozen spoor en wat de Launchpad doet.
    fn loop_side(&mut self, ui: &mut egui::Ui) {
        let i = self.looper.lane;
        let Some(l) = self.looper.session.lanes.get(i) else { return };
        let w = ui.available_width();
        let (name, sound, color) = (l.name.clone(), l.sound.clone(), theme::led(l.color));
        ui.horizontal(|ui| {
            let (r, _) = ui.allocate_exact_size(Vec2::splat(10.0), Sense::hover());
            ui.painter().rect_filled(r, CornerRadius::same(3), color);
            ui.label(theme::strong(library::fit(ui, &name, &FontId::proportional(13.0), w - 30.0)));
        });
        ui.add_space(6.0);
        let label = library::fit(ui, &sound.name(), &FontId::proportional(13.0), w - 50.0);
        if theme::wide_button(ui, sound_icon(&sound), &label, w).on_hover_text("Ander geluid kiezen").clicked() {
            self.looper.browser_page = 1;
            self.cfg.browser_hidden = false;
        }
        ui.add_space(4.0);
        if sound == Sound::Input {
            self.input_controls(ui);
        } else if sound.needs_font() && self.looper.bank.is_none() {
            self.instrument_download(ui);
        }
        let l = &mut self.looper.session.lanes[i];
        theme::row(ui, "Volume", |ui| {
            ui.spacing_mut().slider_width = 108.0;
            let r = ui.add(egui::Slider::new(&mut l.gain, 0.0..=1.4).show_value(false).trailing_fill(true)).on_hover_text("Dubbelklik voor gewoon volume");
            if r.double_clicked() {
                l.gain = 1.0;
            }
        });
        // Wat het keyboard zelf speelt, gaat niet door de effecten van PadPlay.
        if sound != Sound::Keyboard {
            for (name, v, off) in [("Galm", &mut l.fx.reverb, 0.0), ("Echo", &mut l.fx.delay, 0.0), ("Helderheid", &mut l.fx.tone, 1.0f32)] {
                theme::row(ui, name, |ui| {
                    ui.spacing_mut().slider_width = 108.0;
                    let r = ui.add(egui::Slider::new(v, 0.0..=1.0).show_value(false).trailing_fill(true));
                    if r.double_clicked() {
                        *v = off;
                    }
                });
            }
        }
        ui.add_space(6.0);
        theme::hairline(ui);
        ui.add_space(8.0);
        const PAGES: [Page; 3] = [Page::Loops, Page::Notes, Page::Effects];
        let page = PAGES.iter().position(|p| *p == self.looper.page).unwrap_or(0);
        ui.horizontal(|ui| {
            let tips = ["De pads starten en stoppen loops", "De pads spelen het gekozen spoor", "Elke kolom een effect over alles, hoger is sterker. Vasthouden = aan"];
            if let Some(k) = theme::segmented(ui, &["Loops", "Spelen", "Effecten"], page, &tips) {
                self.looper.page = PAGES[k];
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| self.keys_badge(ui));
        });
        ui.add_space(8.0);
        let size = w.min(ui.available_height() - 4.0);
        if size > 150.0 {
            let frame = self.looper_frame(self.now());
            let mut pads = std::mem::take(&mut self.looper.pads);
            let r = pad_view::launchpad(ui, &frame, size, &mut pads, &PadOptions::default());
            self.looper.pads = pads;
            for (list, pressed) in [(r.pressed, true), (r.released, false)] {
                for pad in list {
                    self.looper_event(PadEvent { pad, pressed, velocity: if pressed { 100 } else { 0 } }, Instant::now());
                }
            }
            if let Some(tip) = r.hovered.and_then(|p| pad_tip(p, self.looper.page))
                && let Some(r) = r.response
            {
                r.on_hover_text_at_pointer(tip);
            }
        }
    }

    fn keys_badge(&mut self, ui: &mut egui::Ui) {
        let names = self.looper.keys.as_ref().map(|k| k.connected()).unwrap_or_default();
        let (col, text, tip) = match names.first() {
            Some(n) => (theme::GOOD, n.clone(), "Je keyboard speelt het gekozen spoor"),
            None => (theme::FAINT(), "Geen keyboard".to_string(), "Sluit je keyboard aan via USB. De pads van je Launchpad werken ook."),
        };
        let font = FontId::proportional(11.5);
        // Past de naam niet, dan alleen de stip; de uitleg noemt hem.
        let room = ui.available_width() - 20.0;
        let (t, tip) = if room < 60.0 { (String::new(), format!("{text} · {tip}")) } else { (library::fit(ui, &text, &font, room), tip.to_string()) };
        let g = ui.painter().layout_no_wrap(t, font, theme::MUTED());
        let (r, resp) = ui.allocate_exact_size(Vec2::new(g.size().x + 14.0, 24.0), Sense::hover());
        ui.painter().circle_filled(pos2(r.left() + 5.0, r.center().y), 3.5, col);
        ui.painter().galley(pos2(r.left() + 14.0, r.center().y - g.size().y / 2.0), g, theme::MUTED());
        resp.on_hover_text(tip);
    }

    fn input_controls(&mut self, ui: &mut egui::Ui) {
        let level = self.looper.input.as_ref().map_or(0.0, |i| i.level());
        theme::row(ui, "Niveau", |ui| {
            theme::progress_bar(ui, 120.0, level.clamp(0.0, 1.0), if level > 0.95 { theme::BAD } else { theme::GOOD });
        });
        let now = self.looper.input.as_ref().map(|i| i.device_name.clone()).or_else(|| self.cfg.input_device.clone()).unwrap_or_else(|| "Standaard".into());
        let w = ui.available_width();
        let shown = library::fit(ui, &now, &FontId::proportional(13.0), w - 40.0);
        let mut pick = None;
        theme::dropdown(ui, "input_device", &shown, w, |ui| {
            for n in input::input_device_names() {
                if ui.selectable_label(n == now, &n).clicked() {
                    pick = Some(n);
                    ui.close();
                }
            }
        });
        if pick.is_some() {
            self.cfg.input_device = pick;
            self.looper.input = None;
        }
        ui.ctx().request_repaint_after(std::time::Duration::from_millis(50));
        ui.add_space(4.0);
    }

    fn instrument_download(&mut self, ui: &mut egui::Ui) {
        match self.extras.downloading(Extra::Instruments) {
            Some(f) => {
                theme::progress_bar(ui, ui.available_width() - 8.0, f, theme::ACCENT());
            }
            None if Extra::Instruments.ready() => {
                ui.add(egui::Spinner::new().size(14.0).color(theme::MUTED()));
            }
            None => {
                let w = ui.available_width();
                if theme::wide_button(ui, icon::IMPORT, &format!("Downloaden ({})", download::fmt_size(Extra::Instruments.size())), w).on_hover_text(Extra::Instruments.what()).clicked() {
                    self.download_extra(Extra::Instruments);
                }
            }
        }
        ui.add_space(4.0);
    }

    pub(super) fn looper_add_lane(&mut self) {
        let s = &mut self.looper;
        s.lane = s.session.add_lane("Piano", Sound::Synth(Synth::Piano));
        s.browser_page = 1;
    }

    /// Kort laten horen hoe een toets op een spoor klinkt.
    pub(super) fn looper_preview(&mut self, lane: usize, key: u8) {
        let keep = std::mem::replace(&mut self.looper.lane, lane);
        self.looper_touch(key);
        self.looper.lane = keep;
    }

    // ---------- browserkolom ----------

    pub(super) fn looper_browser(&mut self, ui: &mut egui::Ui) {
        if let Some(i) = theme::split_tabs(ui, &["Sessies", "Geluid", "Liedjes"], self.looper.browser_page) {
            self.looper.browser_page = i;
        }
        ui.add_space(8.0);
        match self.looper.browser_page {
            0 => self.sessions_browser(ui),
            1 => self.sounds_browser(ui),
            _ => self.songs_browser(ui),
        }
    }

    fn sessions_browser(&mut self, ui: &mut egui::Ui) {
        if theme::browser_heading_action(ui, "Sessies", icon::ADD, "Nieuwe sessie") {
            self.looper_new();
        }
        let Some(rows) = self.looper.list.take() else { return };
        let (mut open, mut copy, mut delete) = (None, None, None);
        egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            for r in &rows {
                if let Some((id, text, fresh)) = &mut self.looper.naming
                    && *id == r.id
                {
                    let done = theme::name_field(ui, icon::LOOP, text, fresh);
                    if done != theme::Naming::Busy {
                        let (id, text, _) = self.looper.naming.take().unwrap();
                        if done == theme::Naming::Done && !text.trim().is_empty() {
                            self.looper_rename(&id, text.trim());
                        }
                    }
                    continue;
                }
                let on = r.id == self.looper.session.id;
                let resp = theme::browser_row(ui, icon::LOOP, &r.name, None, on);
                if resp.double_clicked() {
                    self.looper.naming = Some((r.id.clone(), r.name.clone(), true));
                } else if resp.clicked() && !on {
                    open = Some(r.id.clone());
                }
                resp.context_menu(|ui| {
                    if ui.button(theme::icon_text(icon::EDIT, "Naam wijzigen")).clicked() {
                        self.looper.naming = Some((r.id.clone(), r.name.clone(), true));
                    }
                    if ui.button(theme::icon_text(icon::COPY, "Kopie maken")).clicked() {
                        copy = Some(r.id.clone());
                    }
                    if ui.button(theme::icon_text(icon::DELETE, "Verwijderen")).clicked() {
                        delete = Some((r.id.clone(), r.name.clone()));
                    }
                });
            }
        });
        if self.looper.list.is_none() {
            self.looper.list = Some(rows);
        }
        if let Some(id) = open {
            self.looper_open(&id);
        }
        if let Some(mut s) = copy.and_then(|id| mix::load(&id)) {
            s.id = mix::new_id();
            s.name = format!("{} (kopie)", s.name);
            let id = s.id.clone();
            match mix::save(&s) {
                Ok(()) => self.looper_open(&id),
                Err(e) => self.toast_bad(format!("Kopie maken lukte niet: {e:#}")),
            }
            self.looper_refresh();
        }
        if let Some((id, name)) = delete {
            self.looper_delete(&id);
            self.toast_undo(format!("Sessie '{name}' verwijderd"), Undo::Session(id));
        }
    }

    /// Waarmee het gekozen spoor klinkt.
    fn sounds_browser(&mut self, ui: &mut egui::Ui) {
        let lane = self.looper.lane;
        let Some(l) = self.looper.session.lanes.get(lane) else { return };
        let now = l.sound.clone();
        ui.horizontal(|ui| {
            ui.add_space(8.0);
            theme::dot_label(ui, theme::led(l.color), format!("Geluid van {}", library::fit(ui, &l.name, &FontId::proportional(12.5), 110.0)));
        });
        ui.add_space(4.0);
        theme::search_field(ui, &mut self.looper.sound_search, "Zoek een geluid");
        ui.add_space(4.0);
        let q = self.looper.sound_search.to_lowercase();
        let ok = |n: &str| q.is_empty() || n.to_lowercase().contains(&q);
        let mut pick: Option<Sound> = None;
        let mut row = |ui: &mut egui::Ui, s: Sound| {
            let name = s.name();
            if ok(&name) && theme::browser_row(ui, sound_icon(&s), &name, None, s == now).clicked() {
                pick = Some(s);
            }
        };
        let mut get = false;
        egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            row(ui, Sound::Drums);
            row(ui, Sound::Keyboard);
            row(ui, Sound::Input);
            for (id, name) in &self.looper.boards {
                row(ui, Sound::Board { id: id.clone(), name: name.clone() });
            }
            theme::browser_heading(ui, "Synths");
            for s in Synth::ALL {
                row(ui, Sound::Synth(s));
            }
            let Some(bank) = self.looper.bank.clone() else {
                theme::browser_heading(ui, "Meer instrumenten");
                get = true;
                return;
            };
            let font = |p: &crate::audio::instruments::FontPreset| Sound::Font { bank: p.bank, patch: p.patch, name: p.name.clone() };
            if !q.is_empty() {
                theme::browser_heading(ui, "Instrumenten");
                bank.presets.iter().for_each(|p| row(ui, font(p)));
                return;
            }
            theme::fold(ui, "font_kits", "Drumstellen", "", false, |ui| bank.presets.iter().filter(|p| p.is_kit()).for_each(|p| row(ui, font(p))));
            for (f, name) in FAMILIES.iter().enumerate() {
                theme::fold(ui, ("font", f), name, "", false, |ui| {
                    bank.presets.iter().filter(|p| !p.is_kit() && p.patch as usize / 8 == f).for_each(|p| row(ui, font(p)));
                });
            }
        });
        if get {
            let mut c = ui.new_child(egui::UiBuilder::new().max_rect(ui.min_rect().with_min_y(ui.min_rect().bottom() - 78.0)).id_salt("get_font"));
            c.add(egui::Label::new(theme::small_label("128 instrumenten en echte drumstellen")).wrap());
            self.instrument_download(&mut c);
        }
        if let Some(s) = pick {
            let l = &mut self.looper.session.lanes[lane];
            // Een spoor dat nog zijn standaardnaam heeft, heet naar zijn geluid.
            let named = ["Piano", "Drums", "Bas", "Keyboard"].contains(&l.name.as_str()) || l.name == l.sound.name();
            if named {
                l.name = if s == Sound::Keyboard {
                    "Keyboard".into()
                } else if s == Sound::Input {
                    "Opname".into()
                } else {
                    s.name()
                };
            }
            if s == Sound::Keyboard && !self.looper.keys.as_ref().is_some_and(|k| k.can_play()) {
                self.toast_info("Sluit je keyboard aan via USB. Wat je opneemt, speelt het keyboard dan zelf terug.");
            }
            self.looper.session.lanes[lane].sound = s;
        }
    }

    fn songs_browser(&mut self, ui: &mut egui::Ui) {
        if theme::browser_row(ui, icon::LINK, "Twee liedjes mixen", None, false).on_hover_text("Bijvoorbeeld de drums van het ene onder de zang van het andere").clicked() {
            self.open_blend();
        }
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            ui.add_space(8.0);
            ui.add(egui::Label::new(theme::small_label("Sleep naar de tijdlijn, of klik en kies wat je wilt gebruiken.")).wrap());
        });
        ui.add_space(6.0);
        let (i, menu) = match self.song_shelf(ui, None, true) {
            Some(ShelfAct::Open(i)) => {
                self.looper.song_menu = Some((self.library.tracks[i].path.clone(), ui.input(|x| x.pointer.interact_pos()).unwrap_or_default()));
                return;
            }
            Some(ShelfAct::Menu(i, r)) => (Some(i), Some(r)),
            None => (None, None),
        };
        if let (Some(i), Some(r)) = (i, menu) {
            let t = self.library.tracks[i].clone();
            r.context_menu(|ui| {
                if self.song_pieces(ui, &t.path, &t.title) {
                    ui.close();
                }
            });
        }
        // Een gewone klik geeft hetzelfde menu.
        if let Some((path, at)) = self.looper.song_menu.clone() {
            let title = self.library.find(&path).map(|i| self.library.tracks[i].title.clone()).unwrap_or_default();
            let mut done = false;
            let area = egui::Area::new(egui::Id::unique("looper_song_menu")).order(egui::Order::Foreground).fixed_pos(at).constrain(true).show(ui.ctx(), |ui| {
                egui::Frame::menu(ui.style()).show(ui, |ui| {
                    ui.set_width(170.0);
                    done = self.song_pieces(ui, &path, &title);
                });
            });
            let outside = ui.input(|i| i.pointer.any_pressed() && i.pointer.interact_pos().is_some_and(|p| !area.response.rect.contains(p)));
            if done || outside || ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                self.looper.song_menu = None;
            }
        }
    }

    fn song_pieces(&mut self, ui: &mut egui::Ui, path: &std::path::Path, title: &str) -> bool {
        let split = self.deck.is_split(&crate::util::file_key(path));
        let mut done = false;
        for (k, (name, parts, apart)) in PIECES.into_iter().enumerate() {
            if k == 1 {
                ui.separator();
                if !split {
                    ui.label(theme::small_label("Splitst het liedje eerst")).on_hover_text("Dat duurt ongeveer een minuut en hoeft maar één keer");
                }
            }
            if ui.add(egui::Button::new(name).min_size(Vec2::new(ui.available_width(), 0.0)).frame_when_inactive(false)).clicked() {
                self.looper_stop();
                self.looper_add_song(path, title, parts, apart, None);
                done = true;
            }
        }
        done
    }
}

fn sound_icon(s: &Sound) -> &'static str {
    match s {
        Sound::Board { .. } => icon::GRID,
        Sound::Keyboard => icon::KEYBOARD,
        Sound::Input => "\u{E720}",
        s if s.is_drum() => icon::DRUM,
        _ => icon::MUSIC,
    }
}

/// Ronde opneemknop.
fn record(ui: &mut egui::Ui, on: bool, t: f64, tip: &str) -> bool {
    let (r, resp) = ui.allocate_exact_size(Vec2::splat(theme::CONTROL_H), Sense::click());
    let a = if on { 0.6 + 0.4 * ((t * 4.0).sin() as f32).abs() } else { 1.0 };
    ui.painter().rect_filled(
        r,
        CornerRadius::same(theme::PILL),
        if on {
            theme::REC.gamma_multiply(0.25)
        } else if resp.hovered() {
            theme::HOVER()
        } else {
            theme::RAISED()
        },
    );
    if on {
        ui.painter().rect_filled(Rect::from_center_size(r.center(), Vec2::splat(11.0)), CornerRadius::same(2), theme::REC.gamma_multiply(a));
    } else {
        ui.painter().circle_filled(r.center(), 6.0, theme::REC);
    }
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, on, tip));
    resp.on_hover_text(tip).clicked()
}

/// Uitleg bij een knop van de Launchpad op het scherm.
fn pad_tip(p: Pad, page: Page) -> Option<&'static str> {
    if let Some(i) = p.top_index() {
        return Some(match i {
            0 => "Octaaf hoger",
            1 => "Octaaf lager",
            2 => "Ongedaan maken",
            3 => "Erbij spelen: wat je speelt komt in de lopende loop",
            4 => "Loops, en nog eens voor de effecten",
            5 => "Drums spelen",
            6 => "Toetsen spelen",
            _ => "Afspelen of stoppen",
        });
    }
    if let Some(i) = p.right_index() {
        return match i {
            7 => Some("Alles stoppen"),
            i if (i as usize) >= SLOTS => None,
            _ if page != Page::Notes => Some("Deze hele rij starten"),
            _ => Some("Loop van dit spoor opnemen, starten of stoppen"),
        };
    }
    let (col, row) = p.grid_pos()?;
    if page == Page::Effects {
        return crate::audio::perform::Effect::ALL.get(col as usize).map(|e| e.what());
    }
    match (page, row) {
        (Page::Loops, 6) => Some("Spoor kiezen"),
        (Page::Loops, 7) => Some("Spoor dempen"),
        (Page::Loops, _) => Some("Loop opnemen, starten of stoppen"),
        _ => None,
    }
}
