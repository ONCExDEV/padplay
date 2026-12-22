//! Studio: een opname nakijken en verbeteren voordat hij in de indeling komt.
//!
//! Na het stoppen staat elke druk in een tijdlijn en een lijst. Per druk hoor je het stukje dat
//! hij laat klinken en zie je het licht van de pad. Je kunt een druk naar een andere pad zetten,
//! eerder of later leggen, weghalen, een vergeten druk toevoegen of vanaf een druk opnieuw
//! inspelen (de rest erna blijft staan). Alles is ongedaan te maken; pas bij Toepassen verandert
//! de indeling.

use super::App;
use super::pad_view::{self, PadOptions};
use super::theme::{self, icon};
use crate::device::{Frame, Pad, Rgb};
use crate::game::record::{self, Press, RecQuantize, Recording, Take};
use crate::lights::{LayerOrder, LightFx, Shape};
use crate::song::map;
use crate::util::fmt_time;
use eframe::egui::{self, Align2, Color32, CornerRadius, FontId, Pos2, Rect, RichText, Sense, Stroke, StrokeKind, Vec2};

/// Wat een klik op een pad doet tijdens het nakijken.
#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub(super) enum PadMode {
    /// De gekozen druk naar deze pad zetten.
    #[default]
    Replace,
    /// De (volgende) druk op deze pad kiezen en beluisteren.
    Find,
    /// Een nieuwe druk toevoegen op de plek van de afspeelkop.
    Add,
}

/// Een opname die nagekeken wordt.
pub(super) struct TakeReview {
    pub take: Take,
    /// Komt van een lege Launchpad: toepassen maakt een nieuwe versie.
    pub blank: bool,
    /// Afspelen: (klokstand bij `from`, from, tot).
    play: Option<(f64, f64, f64)>,
    /// Druk waarvan het licht het laatst is getoond tijdens afspelen.
    lit: Option<usize>,
    /// Songtijd van de afspeelkop (waar "toevoegen" een druk neerzet).
    cursor: f64,
    confirm_discard: bool,
    pad_mode: PadMode,
    /// Slepen in de tijdlijn: (druk, songtijd onder de muis).
    drag: Option<(usize, f64)>,
    /// De lijst naar de gekozen druk laten scrollen.
    scroll_to: bool,
    /// Wat de tijdlijn laat zien: (begin, lengte); None = de hele opname.
    view: Option<(f64, f64)>,
    /// De schuif voor "samen" wordt versleept: alles samen is één stap terug.
    sliding: bool,
}

/// Zoveel seconden laat de tijdlijn zien als er een andere hand bij is.
const HANDS_VIEW: f64 = 8.0;

impl TakeReview {
    pub fn new(take: Take, blank: bool) -> Self {
        let hands = take.hands() > 0;
        let cursor = if hands { take.selected.and_then(|i| take.presses.get(i)).map_or(take.from, |p| p.0) } else { take.end };
        let view = hands.then_some((cursor - HANDS_VIEW * 0.2, HANDS_VIEW));
        Self { take, blank, play: None, lit: None, cursor, confirm_discard: false, pad_mode: PadMode::default(), drag: None, scroll_to: true, view, sliding: false }
    }
}

/// Tijd tot op honderdsten: 1:23.45
pub(super) fn fmt_precise(t: f64) -> String {
    let t = t.max(0.0);
    let m = (t / 60.0).floor();
    format!("{}:{:05.2}", m as u64, t - m * 60.0)
}

/// Volledige golfvorm met opnamemarkers, afspeelkop en een tijdschaal.
pub(super) fn recording_overview(ui: &mut egui::Ui, analysis: &crate::analysis::Analysis, cursor: f64, range: Option<(f64, f64)>, presses: &[Press], recording: bool, movable: bool) -> Option<f64> {
    let r = overview(ui, analysis, cursor, range, presses, recording, if movable { Sense::click_and_drag() } else { Sense::hover() });
    let (left, width) = (r.rect.left() + 12.0, (r.rect.width() - 24.0).max(1.0));
    if movable && (r.clicked() || r.dragged()) { r.interact_pointer_pos().map(|p| f64::from(((p.x - left) / width).clamp(0.0, 1.0)) * analysis.duration.max(0.01)) } else { None }
}

/// De golfvorm van het hele liedje, met een gemarkeerd stuk, drukken en de afspeelkop.
pub(super) fn overview(ui: &mut egui::Ui, analysis: &crate::analysis::Analysis, cursor: f64, range: Option<(f64, f64)>, presses: &[Press], recording: bool, sense: Sense) -> egui::Response {
    let duration = analysis.duration.max(0.01);
    let (rect, response) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 88.0), sense);
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, CornerRadius::same(theme::CARD_RADIUS), theme::RAISED());
    let inner = rect.shrink2(Vec2::new(12.0, 7.0));
    let x = |t: f64| inner.left() + (t.clamp(0.0, duration) / duration) as f32 * inner.width();
    let at = |px: f32| ((px - inner.left()) / inner.width().max(1.0)).clamp(0.0, 1.0) as f64 * duration;
    let lane_bottom = inner.bottom() - 15.0;
    let mid = (inner.top() + lane_bottom) / 2.0;
    let highlight = if recording { theme::REC } else { theme::ACCENT() };
    if let Some((from, end)) = range {
        painter.rect_filled(Rect::from_min_max(Pos2::new(x(from), inner.top()), Pos2::new(x(end), lane_bottom)), 2.0, highlight.gamma_multiply(0.12));
        painter.line_segment([Pos2::new(x(from), lane_bottom), Pos2::new(x(end), lane_bottom)], Stroke::new(2.0, highlight));
    }
    let samples = &analysis.waveform;
    let columns = ((inner.width() / 2.0) as usize).clamp(1, 2000).min(samples.len());
    for column in 0..columns {
        let start = column * samples.len() / columns;
        let end = (column + 1) * samples.len() / columns;
        let peak = samples[start..end].iter().copied().fold(0.0f32, f32::max).clamp(0.0, 1.0);
        let t = (column as f64 + 0.5) * duration / columns as f64;
        let half = 1.0 + peak * (lane_bottom - inner.top()) * 0.46;
        let color = if range.is_some_and(|(from, end)| (from..=end).contains(&t)) { highlight.gamma_multiply(0.75) } else { theme::MUTED().gamma_multiply(0.52) };
        painter.line_segment([Pos2::new(x(t), mid - half), Pos2::new(x(t), mid + half)], Stroke::new(1.0, color));
    }
    for press in presses {
        let px = x(press.0);
        painter.line_segment([Pos2::new(px, lane_bottom - 7.0), Pos2::new(px, lane_bottom)], Stroke::new(1.5, highlight));
    }
    let divisions = (inner.width() / 100.0).floor().clamp(1.0, 12.0) as usize;
    for i in 0..=divisions {
        let t = duration * i as f64 / divisions as f64;
        let align = if i == 0 {
            Align2::LEFT_BOTTOM
        } else if i == divisions {
            Align2::RIGHT_BOTTOM
        } else {
            Align2::CENTER_BOTTOM
        };
        painter.text(Pos2::new(x(t), inner.bottom()), align, fmt_time(t), FontId::monospace(11.0), theme::MUTED());
    }
    let px = x(cursor);
    painter.line_segment([Pos2::new(px, inner.top()), Pos2::new(px, lane_bottom + 2.0)], Stroke::new(2.0, theme::TEXT()));
    if let Some(pos) = response.hover_pos() {
        response.clone().on_hover_text(fmt_precise(at(pos.x)));
    }
    response
}

/// Afstand in pixels waarbinnen je een druk in de tijdlijn pakt.
const GRAB_PX: f32 = 7.0;

impl App {
    /// Kleur en lichtlagen die een druk straks krijgt: de bestaande pad als die er al is,
    /// anders zoals nieuwe pads bij het opnemen worden.
    pub(super) fn take_look(&self, blank: bool, p: &Press) -> (Rgb, Vec<LightFx>, bool) {
        let Some(s) = &self.game.song else { return (map::PLAIN, Vec::new(), true) };
        if !blank && let Some(g) = s.map.group_at(p.1, p.2) {
            let g = &s.map.groups[g];
            return (g.color, g.lights.clone(), false);
        }
        let label = s.analysis.section_at_bar(s.analysis.bar_at(p.0.max(0.0))).and_then(|i| s.analysis.sections.get(i)).map(|x| x.label);
        let label_color = label.and_then(|l| s.map.label_colors.get(l).copied());
        (super::studio::rec_color(self.cfg.rec_style, label_color), Vec::new(), true)
    }

    fn take_section_name(&self, t: f64) -> String {
        let Some(s) = &self.game.song else { return String::new() };
        s.analysis.section_at_bar(s.analysis.bar_at(t.max(0.0))).and_then(|i| s.analysis.sections.get(i)).map(|x| x.name.clone()).unwrap_or_default()
    }

    /// Het licht van druk `i` op het scherm (en de Launchpad) laten zien.
    fn take_flash(&mut self, i: usize, now: f64) {
        let Some(rv) = &self.editor.take else { return };
        let blank = rv.blank;
        // Alles wat samen gedrukt is, licht samen op.
        let together: Vec<Press> = rv.take.presses[rv.take.chord(i)].to_vec();
        let Some(page) = rv.take.presses.get(i).map(|p| p.1) else { return };
        self.editor.rec_page = page;
        for p in together.iter().filter(|p| p.1 == page) {
            self.press_light(blank, p, now);
        }
    }

    /// Het licht van één druk.
    pub(super) fn press_light(&mut self, blank: bool, p: &Press, now: f64) {
        let (color, layers, _) = self.take_look(blank, p);
        if layers.is_empty() {
            // Alleen de pad zelf: je ziet waar de druk zit, zonder effect dat er niet op staat.
            let fx = LightFx::new(Shape::Glow, if color == map::PLAIN { Rgb::new(200, 200, 210) } else { color });
            self.editor.fx_engine.trigger(&fx, p.2, now, 1.0);
        } else {
            let order = self.game.song.as_ref().and_then(|s| s.map.group_at(p.1, p.2).map(|g| s.map.groups[g].light_order)).unwrap_or(LayerOrder::Together);
            self.editor.fx_engine.trigger_ordered(&layers, p.2, now, 1.0, order);
        }
    }

    pub(super) fn take_stop_play(&mut self) {
        let Some(rv) = &mut self.editor.take else { return };
        if rv.play.take().is_some()
            && let Some(a) = &self.game.audio
        {
            a.stop_all();
        }
        rv.lit = None;
    }

    /// Van `from` tot `until` afspelen; de lichten en de keuze lopen mee.
    fn take_play_range(&mut self, from: f64, until: f64, now: f64) {
        let Some(rv) = &mut self.editor.take else { return };
        if until <= from + 1e-3 {
            return;
        }
        rv.play = Some((now, from, until));
        rv.lit = None;
        rv.cursor = from;
        if let Some(a) = &self.game.audio {
            a.play_seconds(from, until, true);
        }
    }

    /// Een druk kiezen en (desgewenst) meteen het stukje met zijn licht laten horen.
    fn take_select(&mut self, i: usize, listen: bool, now: f64) {
        let Some(rv) = &mut self.editor.take else { return };
        if i >= rv.take.presses.len() {
            return;
        }
        rv.take.selected = Some(i);
        rv.scroll_to = true;
        rv.confirm_discard = false;
        rv.cursor = rv.take.presses[i].0;
        self.editor.rec_page = rv.take.presses[i].1;
        if listen {
            self.take_listen(i, now);
        }
    }

    /// Het stukje van druk `i` beluisteren, met zijn licht.
    fn take_listen(&mut self, i: usize, now: f64) {
        let Some(seg) = self.editor.take.as_ref().and_then(|rv| rv.take.segment(i)) else { return };
        self.take_stop_play();
        self.take_play_range(seg.0, seg.1, now);
    }

    /// Alles vanaf de gekozen druk (of het begin) afspelen, of stoppen.
    fn take_toggle_play(&mut self, now: f64) {
        let Some(rv) = &self.editor.take else { return };
        if rv.play.is_some() {
            self.take_stop_play();
            return;
        }
        let end = self.game.song.as_ref().map_or(rv.take.end, |s| s.analysis.duration);
        let from = if rv.cursor >= end - 0.01 { rv.take.from } else { rv.cursor };
        self.take_play_range(from, end, now);
    }

    fn take_update(&mut self, now: f64) {
        let Some(rv) = &mut self.editor.take else { return };
        let Some((clock, from, until)) = rv.play else { return };
        let t = from + (now - clock);
        rv.cursor = t.min(until);
        if t >= until {
            rv.play = None;
            rv.lit = None;
            if let Some(a) = &self.game.audio {
                a.stop_all();
            }
            return;
        }
        let idx = rv.take.at_time(t);
        if idx != rv.lit {
            rv.lit = idx;
            if let Some(i) = idx {
                rv.take.selected = Some(i);
                rv.scroll_to = true;
                self.take_flash(i, now);
            }
        }
    }

    /// Een pad gedrukt (op het scherm of op de Launchpad).
    fn take_pad(&mut self, pad: Pad, now: f64) {
        if let Some(i) = pad.right_index() {
            self.editor.rec_page = i.min(map::MAX_PAGES - 1);
            return;
        }
        if !pad.is_grid() {
            return;
        }
        let page = self.editor.rec_page;
        let blank = self.editor.take.as_ref().is_some_and(|rv| rv.blank);
        // Drums klinken gewoon mee, maar horen niet bij de opname.
        if !blank && let Some((k, layers)) = self.game.song.as_ref().and_then(|s| Some((s.map.kit_pad_at(pad)?, s.map.kit.as_ref()?.pads.get(s.map.kit_pad_at(pad)?)?.lights.clone()))) {
            self.game.play_kit_sound(k, 0.9);
            self.editor.fx_engine.trigger_layers(&layers, pad, now, 1.0);
            return;
        }
        if !blank && self.game.song.as_ref().is_some_and(|s| s.map.in_kit_zone(pad)) {
            return;
        }
        let Some(rv) = &mut self.editor.take else { return };
        match (rv.pad_mode, rv.take.selected) {
            (PadMode::Replace, Some(i)) => {
                // Zelfde pad = niets veranderd; je hoort hem in beide gevallen.
                rv.take.set_pad(i, page, pad);
                self.take_listen(i, now);
            }
            (PadMode::Add, _) => {
                let t = rv.cursor;
                match rv.take.insert(t, page, pad) {
                    Some(i) => {
                        rv.scroll_to = true;
                        self.take_listen(i, now);
                    }
                    None => self.toast_info("Hier kan geen druk bij: te dicht op een andere druk of buiten de opname"),
                }
            }
            _ => match rv.take.next_on_pad(page, pad, rv.take.selected) {
                Some(i) => self.take_select(i, true, now),
                None => self.toast_info(format!("Geen druk op {} (pagina {})", pad_view::pad_name(pad), page + 1)),
            },
        }
    }

    fn take_nudge(&mut self, forward: bool, now: f64) {
        let q = self.cfg.rec_quantize;
        let Some(s) = &self.game.song else { return };
        let Some(rv) = &mut self.editor.take else { return };
        let Some(i) = rv.take.selected else { return };
        let t = rv.take.presses[i].0;
        let to = record::grid_step(&s.analysis, t, q, forward);
        if rv.take.move_to(i, to).is_some() {
            self.take_listen(i, now);
        } else {
            self.toast_info(if forward { "Verder kan niet: de volgende druk zit ervoor" } else { "Eerder kan niet: de vorige druk zit ervoor" });
        }
    }

    fn take_step(&mut self, forward: bool, now: f64) {
        let Some(rv) = &self.editor.take else { return };
        let n = rv.take.presses.len();
        if n == 0 {
            return;
        }
        let i = match rv.take.selected {
            Some(i) if forward => (i + 1).min(n - 1),
            Some(i) => i.saturating_sub(1),
            None => 0,
        };
        self.take_select(i, true, now);
    }

    fn take_remove(&mut self) {
        let Some(rv) = &mut self.editor.take else { return };
        let Some(i) = rv.take.selected else { return };
        let p = rv.take.presses[i];
        if rv.take.remove(i) {
            rv.scroll_to = true;
            self.take_stop_play();
            self.toast_info(format!("Druk op {} ({}) weggehaald", pad_view::pad_name(p.2), fmt_precise(p.0)));
        }
    }

    /// De gekozen druk samen laten klinken met de vorige (`true`), of uit zijn akkoord halen.
    fn take_join(&mut self, join: bool, now: f64) {
        let Some(rv) = &mut self.editor.take else { return };
        let Some(i) = rv.take.selected else { return };
        let done = if join { rv.take.join_prev(i) } else { rv.take.split(i) };
        if !done {
            self.toast_info(if join { "Er is geen druk ervoor" } else { "Deze druk staat al los, of er is geen ruimte tot de volgende" });
            return;
        }
        rv.scroll_to = true;
        if let Some(k) = rv.take.selected {
            self.take_listen(k, now);
        }
    }

    fn take_undo(&mut self, redo: bool) {
        let Some(rv) = &mut self.editor.take else { return };
        let ok = if redo { rv.take.redo() } else { rv.take.undo() };
        rv.scroll_to = true;
        if ok {
            self.take_stop_play();
            self.toast_info(if redo { "Opnieuw gedaan" } else { "Ongedaan gemaakt" });
        }
    }

    /// Opnieuw inspelen vanaf druk `i` (of verder na het einde als `i` None is). Het liedje
    /// begint een paar tellen ervoor; wat je na het stoppen niet opnieuw speelde, blijft staan.
    fn take_punch(&mut self, i: Option<usize>, now: f64) {
        self.take_record_from(i, false, now);
    }

    fn take_record_from(&mut self, i: Option<usize>, from_cursor: bool, now: f64) {
        let Some(s) = &self.game.song else { return };
        let dur = s.analysis.duration;
        let lead = (s.analysis.beat_period() * 2.0).max(0.8);
        let count_in = if self.cfg.rec_count_in { s.analysis.beat_period() * 4.0 } else { 0.0 };
        let Some(rv) = self.editor.take.take() else { return };
        let from = match i {
            Some(i) => rv.take.punch_start(i, lead),
            None if from_cursor => rv.cursor.max(rv.take.from),
            None => rv.take.end,
        };
        if from >= dur - 0.25 {
            self.editor.take = Some(rv);
            self.toast_info("Het liedje is daar al afgelopen");
            return;
        }
        if let Some(a) = &self.game.audio {
            a.stop_all();
        }
        let page = i.or_else(|| rv.take.at_time(from)).and_then(|k| rv.take.presses.get(k)).map(|p| p.1).unwrap_or(0);
        self.editor.rec_blank = rv.blank;
        self.editor.rec_page = page;
        self.editor.rec_last_beat = None;
        self.editor.fx_engine.clear();
        self.game.stop();
        self.editor.rec = Some(Recording::punch_in(rv.take, from, now, count_in));
        self.toast_info(format!("Opnieuw inspelen vanaf {} · Esc of Stop = terug naar nakijken", fmt_time(from)));
    }

    fn take_discard(&mut self) {
        let Some(rv) = &mut self.editor.take else { return };
        if !rv.confirm_discard {
            rv.confirm_discard = true;
            return;
        }
        let cover = rv.take.cover;
        self.take_stop_play();
        self.editor.take = None;
        self.clear_recording_draft(cover);
        self.editor.fx_engine.clear();
        self.toast_info("Opname weggegooid · de indeling is niet veranderd");
    }

    /// Toetsen tijdens het nakijken. Geeft true als de toets gebruikt is.
    pub(super) fn take_key(&mut self, key: egui::Key, m: egui::Modifiers, now: f64) -> bool {
        use egui::Key;
        if self.editor.rec.is_some() || self.editor.take.is_none() {
            return false;
        }
        match key {
            Key::Z if m.command => self.take_undo(m.shift),
            Key::Y if m.command => self.take_undo(true),
            Key::Delete | Key::Backspace => self.take_remove(),
            Key::S if m.is_none() => self.take_join(true, now),
            Key::L if m.is_none() => self.take_join(false, now),
            _ if m.command => return false,
            Key::ArrowLeft if m.shift => self.take_nudge(false, now),
            Key::ArrowRight if m.shift => self.take_nudge(true, now),
            Key::ArrowLeft | Key::ArrowUp => self.take_step(false, now),
            Key::ArrowRight | Key::ArrowDown => self.take_step(true, now),
            Key::Enter => {
                if let Some(i) = self.editor.take.as_ref().and_then(|rv| rv.take.selected) {
                    self.take_listen(i, now);
                }
            }
            Key::Space => self.take_toggle_play(now),
            Key::Escape => {
                let playing = self.editor.take.as_ref().is_some_and(|rv| rv.play.is_some());
                if playing {
                    self.take_stop_play();
                } else if let Some(rv) = &mut self.editor.take {
                    rv.confirm_discard = false;
                }
            }
            _ => return false,
        }
        true
    }

    // =====================================================================
    // Scherm
    // =====================================================================

    pub(super) fn take_view(&mut self, ui: &mut egui::Ui, now: f64) {
        for ev in std::mem::take(&mut self.studio_events).into_iter().filter(|e| e.pressed) {
            self.take_pad(ev.pad, now);
        }
        self.follow_cover();
        self.take_update(now);
        if let Some(t) = self.editor.take.as_ref().map(|rv| rv.cursor) {
            self.show_set(t);
        }
        let Some(rv) = &self.editor.take else { return };
        let blank = rv.blank;
        let hands = rv.take.hands();
        let n = rv.take.presses.len();
        let playing = rv.play.is_some();
        let (can_undo, can_redo) = (rv.take.can_undo(), rv.take.can_redo());
        let selected = rv.take.selected;
        let confirm = rv.confirm_discard;
        let mut pad_mode = rv.pad_mode;

        // ---- Kop ----
        #[derive(PartialEq)]
        enum Act {
            None,
            Apply,
            Discard,
            Play,
            Undo,
            Redo,
            More,
            FromCursor,
            JoinClose,
            OtherHand,
            RemoveHand,
        }
        let mut act = Act::None;
        // Met een andere hand erbij bepaalt de schuif wat samen hoort.
        let close = self.editor.take.as_ref().filter(|_| hands == 0).map(|rv| rv.take.close_to_prev().len()).unwrap_or(0);
        theme::card(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.label(theme::strong("Opname nakijken").size(17.0));
                ui.add_space(6.0);
                theme::chip(ui, if blank { theme::ACCENT() } else { theme::MUTED() }, if blank { "Wordt een nieuwe cover" } else { "Over je huidige indeling" });
                ui.add_space(6.0);
                let (from, end) = self.editor.take.as_ref().map(|rv| (rv.take.from, rv.take.end)).unwrap_or_default();
                ui.label(theme::dim(format!("{n} drukken · {} – {}", fmt_time(from), fmt_time(end))));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.add_enabled_ui(n > 0, |ui| {
                        if theme::primary_button(ui, icon::CHECK, if blank { "Opslaan als cover" } else { "Toepassen" })
                            .on_hover_text("Zet de opname zoals hij nu is in de indeling. Ook daarna nog ongedaan te maken.")
                            .clicked()
                        {
                            act = Act::Apply;
                        }
                    });
                    let label = if confirm { "Echt weggooien?" } else { "Weggooien" };
                    if theme::button(ui, icon::DELETE, label).on_hover_text("De opname laten vallen; de indeling blijft zoals hij was").clicked() {
                        act = Act::Discard;
                    }
                });
            });
            ui.add_space(8.0);
            ui.horizontal_wrapped(|ui| {
                if theme::button(ui, if playing { icon::STOP } else { icon::PLAY }, if playing { "Stop" } else { "Afspelen" }).on_hover_text("Speelt vanaf de afspeelkop (spatie)").clicked() {
                    act = Act::Play;
                }
                ui.add_enabled_ui(can_undo, |ui| {
                    if theme::icon_button(ui, icon::UNDO, "Ongedaan maken (Ctrl+Z)").clicked() {
                        act = Act::Undo;
                    }
                });
                ui.add_enabled_ui(can_redo, |ui| {
                    if theme::icon_button(ui, icon::REDO, "Opnieuw (Ctrl+Y)").clicked() {
                        act = Act::Redo;
                    }
                });
                ui.add_space(8.0);
                if theme::button(ui, icon::LAYERS, if hands == 0 { "Andere hand opnemen" } else { "Nog een hand opnemen" })
                    .on_hover_text("Het liedje begint opnieuw en deze opname licht mee op.\nWat je (bijna) tegelijk drukt, komt vanzelf bij elkaar.")
                    .clicked()
                {
                    act = Act::OtherHand;
                }
                if theme::primary_button(ui, icon::RECORD, "Verder opnemen").on_hover_text("Ga verder waar deze opname stopte").clicked() {
                    act = Act::More;
                }
                if theme::button(ui, icon::RECORD, "Vanaf afspeelkop").on_hover_text("Neem op vanaf de gekozen tijd. Eerdere drukken blijven staan.").clicked() {
                    act = Act::FromCursor;
                }
                ui.add_space(12.0);
                theme::room_for(ui, 280.0);
                ui.label(theme::overline("Schuiven per"));
                let names: Vec<&str> = RecQuantize::ALL.iter().map(|q| q.name()).collect();
                let cur = RecQuantize::ALL.iter().position(|q| *q == self.cfg.rec_quantize).unwrap_or(0);
                if let Some(i) = theme::segmented(ui, &names, cur, &["Kleine stapjes van 20 ms", "Naar de vorige/volgende halve tel", "Naar de vorige/volgende tel"]) {
                    self.cfg.rec_quantize = RecQuantize::ALL[i];
                }
                theme::room_for(ui, 350.0);
                ui.label(theme::overline("Klik op een pad"));
                let cur = match pad_mode {
                    PadMode::Replace => 0,
                    PadMode::Find => 1,
                    PadMode::Add => 2,
                };
                if let Some(i) = theme::segmented(
                    ui,
                    &["Vervangt", "Zoekt", "Voegt toe"],
                    cur,
                    &["De gekozen druk gaat naar de pad die je klikt", "Kiest de druk die op die pad staat (nog eens klikken = de volgende)", "Zet een nieuwe druk op de plek van de afspeelkop"],
                ) {
                    pad_mode = [PadMode::Replace, PadMode::Find, PadMode::Add][i];
                }
                theme::info(
                    ui,
                    "Niets is al veranderd: pas bij Toepassen komt de opname in de indeling.\n\
                     ←/→ = vorige/volgende druk · Shift+←/→ = eerder/later\n\
                     Enter = beluisteren · Spatie = afspelen · Delete = weghalen\n\
                     S = samen met de vorige druk · L = los maken\n\
                     Ctrl+Z / Ctrl+Y = ongedaan maken / opnieuw",
                );
            });
            if hands > 0
                && let Some(rv) = &mut self.editor.take
            {
                ui.add_space(8.0);
                ui.horizontal_wrapped(|ui| {
                    let (joined, loose) = rv.take.together();
                    ui.label(RichText::new(icon::LAYERS).color(theme::ACCENT()));
                    ui.label(RichText::new(format!("{joined} samen · {loose} los")).family(theme::semibold()).color(theme::TEXT()));
                    ui.add_space(12.0);
                    ui.label(theme::overline("Samen binnen"));
                    let mut w = rv.take.window;
                    ui.spacing_mut().slider_width = 140.0;
                    let tip = if self.cfg.rec_quantize == RecQuantize::Off {
                        "Zoveel mogen je handen verschillen om als samen te tellen.\nWat je zelf samenvoegt of losmaakt, blijft zo."
                    } else {
                        "Zoveel mogen je handen verschillen om als samen te tellen.\nWat je zelf samenvoegt of losmaakt, blijft zo.\nDrukken op dezelfde (halve) tel horen altijd samen."
                    };
                    let range = record::TOGETHER_MIN..=record::TOGETHER_MAX;
                    let r = ui.add(egui::Slider::new(&mut w, range).step_by(0.01).fixed_decimals(2).suffix(" s")).on_hover_text(tip);
                    if r.changed() {
                        rv.take.set_window(w, !rv.sliding);
                        rv.sliding = true;
                    }
                    if !r.dragged() {
                        rv.sliding = false;
                    }
                    ui.add_space(8.0);
                    if theme::pill(ui, "Klinkt alleen samen", rv.take.only_together)
                        .on_hover_text("Aan: wat samen hoort, klinkt pas als je al die pads samen drukt. Eén pad alleen blijft stil.\nUit: het klinkt al bij de eerste pad.")
                        .clicked()
                    {
                        rv.take.only_together = !rv.take.only_together;
                    }
                    // Bij een bestaande cover is dit hetzelfde als Weggooien.
                    let only_hand = rv.take.cover.is_some() && hands == 1;
                    if !only_hand
                        && theme::button(ui, icon::DELETE, if hands > 1 { "Laatste hand weg" } else { "Andere hand weg" })
                            .on_hover_text("Alleen wat je er het laatst overheen speelde gaat weg")
                            .clicked()
                    {
                        act = Act::RemoveHand;
                    }
                });
            }
            if close > 0 {
                ui.add_space(8.0);
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new(icon::INFO).color(theme::ACCENT()));
                    let what = if close == 1 { "1 druk komt" } else { "drukken komen" };
                    let n = if close == 1 { String::new() } else { format!("{close} ") };
                    ui.label(RichText::new(format!("{n}{what} vlak na de vorige. Bedoelde je die samen?")).size(12.5).color(theme::TEXT()));
                    if theme::button(ui, icon::LINK, "Allemaal samen maken").on_hover_text("Elke druk die vlak na de vorige komt, klinkt samen met die druk (één stukje)").clicked() {
                        act = Act::JoinClose;
                    }
                });
            }
        });
        if let Some(rv) = &mut self.editor.take {
            rv.pad_mode = pad_mode;
        }
        match act {
            Act::Apply => {
                self.apply_take();
                return;
            }
            Act::Discard => {
                self.take_discard();
                if self.editor.take.is_none() {
                    return;
                }
            }
            Act::Play => self.take_toggle_play(now),
            Act::Undo => self.take_undo(false),
            Act::Redo => self.take_undo(true),
            Act::More => {
                self.take_punch(None, now);
                return;
            }
            Act::FromCursor => {
                self.take_record_from(None, true, now);
                return;
            }
            Act::OtherHand => {
                self.take_stop_play();
                if let Some(rv) = self.editor.take.take() {
                    self.record_hand(rv.take, rv.blank, now);
                }
                return;
            }
            Act::RemoveHand => {
                self.take_stop_play();
                if let Some(rv) = &mut self.editor.take {
                    rv.take.remove_hand();
                }
                self.toast_info("Andere hand weggehaald · Ctrl+Z maakt het ongedaan");
            }
            Act::JoinClose => {
                let n = self.editor.take.as_mut().map(|rv| rv.take.join_all_close()).unwrap_or(0);
                if n > 0 {
                    self.take_stop_play();
                    self.toast_good(format!("{n} keer samen gemaakt · Ctrl+Z maakt het ongedaan"));
                }
            }
            Act::None => {}
        }
        ui.add_space(12.0);
        let Some(rv) = &self.editor.take else { return };
        let seek = self.game.song.as_ref().and_then(|song| {
            ui.label(theme::dim(format!("{} / {}  ·  Opname tot {}", fmt_precise(rv.cursor), fmt_precise(song.analysis.duration), fmt_precise(rv.take.end))));
            recording_overview(ui, &song.analysis, rv.cursor, Some((rv.take.from, rv.take.end)), &rv.take.presses, false, true)
        });
        if let Some(cursor) = seek {
            self.take_stop_play();
            if let Some(rv) = &mut self.editor.take {
                rv.cursor = cursor;
            }
        }
        ui.add_space(12.0);

        // ---- Raster ----
        let avail = ui.available_size();
        let grid = (avail.y - 40.0).min(avail.x * 0.42).clamp(200.0, 520.0);
        let page = self.editor.rec_page;
        let Some(rv) = &self.editor.take else { return };
        let presses = rv.take.presses.clone();
        let looks: Vec<(Rgb, Vec<LightFx>, bool)> = presses.iter().map(|p| self.take_look(blank, p)).collect();
        let mut frame = Frame::default();
        let mut dev_extra: Vec<(Pad, Rgb)> = Vec::new();
        let mut counts: Vec<(Pad, usize)> = Vec::new();
        for (k, p) in presses.iter().enumerate() {
            if p.1 != page {
                continue;
            }
            let c = if looks[k].0 == map::PLAIN { Rgb::new(150, 150, 160) } else { looks[k].0 };
            let c = c.scale(if selected == Some(k) { 0.9 } else { 0.4 });
            frame.set(p.2, c);
            dev_extra.push((p.2, c));
            match counts.iter_mut().find(|(q, _)| *q == p.2) {
                Some(e) => e.1 += 1,
                None => counts.push((p.2, 1)),
            }
        }
        if !blank
            && let Some(s) = &self.game.song
            && let Some(kit) = &s.map.kit
        {
            for (_, kp) in kit.shown_pads() {
                frame.set(kp.pad, kp.color.scale(0.25));
                dev_extra.push((kp.pad, kp.color.scale(0.25)));
            }
        }
        self.editor.fx_engine.render(&mut frame, now, None);
        let used_pages = presses.iter().map(|p| p.1 + 1).max().unwrap_or(1);
        for pg in 0..8u8 {
            let on = presses.iter().any(|p| p.1 == pg);
            frame.set(
                Pad::right(pg),
                if pg == page {
                    Rgb::new(255, 255, 255).scale(0.7)
                } else if on {
                    Rgb::new(90, 90, 104)
                } else if pg < used_pages.max(page + 1) {
                    Rgb::new(30, 30, 36)
                } else {
                    Rgb::new(14, 14, 18)
                },
            );
        }
        let sel_pad: Vec<Pad> = selected.and_then(|i| presses.get(i)).filter(|p| p.1 == page).map(|p| vec![p.2]).unwrap_or_default();
        let text_fn = |p: Pad| -> Option<String> { counts.iter().find(|(q, c)| *q == p && *c > 1).map(|(_, c)| format!("{c}×")) };
        let opts = PadOptions { selected: &sel_pad, pad_text: Some(&text_fn), ..Default::default() };
        self.studio_frame = Some(self.studio_device(&frame, page, !blank, &dev_extra, now));
        let mut clicked: Vec<Pad> = Vec::new();
        ui.horizontal_top(|ui| {
            ui.vertical(|ui| {
                ui.set_max_width(grid);
                let r = pad_view::launchpad(ui, &frame, grid, &mut self.editor.rec_pad_state, &opts);
                clicked = r.pressed;
                ui.add_space(6.0);
                ui.label(theme::small_label(match pad_mode {
                    PadMode::Replace => "Klik een pad: de gekozen druk gaat daarheen. Rechterknoppen = pagina.",
                    PadMode::Find => "Klik een pad om zijn druk te kiezen en te horen. Rechterknoppen = pagina.",
                    PadMode::Add => "Klik een pad: nieuwe druk op de plek van de afspeelkop. Rechterknoppen = pagina.",
                }));
            });
            ui.add_space(20.0);
            ui.vertical(|ui| {
                ui.set_width(ui.available_width());
                let mut parts = |ui: &mut egui::Ui| {
                    // Met twee handen gaat het om de tijdlijn: die staat dan bovenaan.
                    if hands > 0 {
                        self.take_timeline(ui, &presses, &looks, now);
                        ui.add_space(12.0);
                    }
                    self.take_details(ui, &presses, &looks, now);
                    ui.add_space(12.0);
                    if hands == 0 {
                        self.take_timeline(ui, &presses, &looks, now);
                        ui.add_space(12.0);
                    }
                    self.take_list(ui, &presses, &looks, now);
                };
                // Klein venster: deze kolom scrolt.
                if avail.y < 460.0 {
                    egui::ScrollArea::vertical().id_salt("take_parts").auto_shrink([false, false]).show(ui, parts);
                } else {
                    parts(ui);
                }
            });
        });
        for p in clicked {
            self.take_pad(p, now);
        }
    }

    fn take_details(&mut self, ui: &mut egui::Ui, presses: &[Press], looks: &[(Rgb, Vec<LightFx>, bool)], now: f64) {
        let Some(rv) = &self.editor.take else { return };
        let sel = rv.take.selected.filter(|i| *i < presses.len());
        let seg = sel.and_then(|i| rv.take.segment(i));
        let hands = rv.take.hands();
        let step_name = match self.cfg.rec_quantize {
            RecQuantize::Off => "20 ms",
            RecQuantize::Half => "½ tel",
            RecQuantize::Beat => "1 tel",
        };
        #[derive(PartialEq)]
        enum Act {
            None,
            Prev,
            Next,
            Listen,
            Earlier,
            Later,
            Remove,
            Punch,
            Join,
            Split,
        }
        let mut act = Act::None;
        let together: Option<(Vec<Pad>, bool, f64)> = sel.map(|i| {
            let ch = rv.take.chord(i);
            let others = presses[ch.clone()].iter().enumerate().filter(|(k, _)| ch.start + k != i).map(|(_, p)| p.2).collect();
            let gap = if ch.start > 0 { presses[ch.start].0 - presses[ch.start - 1].0 } else { f64::INFINITY };
            (others, rv.take.can_split(i), gap)
        });
        theme::card(ui, |ui| {
            ui.set_width(ui.available_width());
            let Some(i) = sel else {
                ui.label(theme::strong("Geen druk gekozen"));
                ui.label(theme::small_label("Kies een druk in de tijdlijn of de lijst, of klik een pad met 'Zoekt'."));
                return;
            };
            let p = presses[i];
            let (color, layers, new) = &looks[i];
            ui.horizontal(|ui| {
                ui.label(theme::overline(&format!("Druk {} van {}", i + 1, presses.len())));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.add_enabled_ui(i + 1 < presses.len(), |ui| {
                        if theme::icon_button(ui, icon::NEXT, "Volgende druk (→)").clicked() {
                            act = Act::Next;
                        }
                    });
                    ui.add_enabled_ui(i > 0, |ui| {
                        if theme::icon_button(ui, icon::PREV, "Vorige druk (←)").clicked() {
                            act = Act::Prev;
                        }
                    });
                });
            });
            ui.horizontal(|ui| {
                let (r, _) = ui.allocate_exact_size(Vec2::splat(34.0), Sense::hover());
                let c = if *color == map::PLAIN { Color32::from_gray(120) } else { theme::led(*color) };
                ui.painter().rect_filled(r, CornerRadius::same(6), c);
                ui.add_space(6.0);
                ui.vertical(|ui| {
                    ui.label(RichText::new(fmt_precise(p.0)).size(26.0).family(theme::semibold()).color(theme::TEXT()));
                    ui.label(theme::dim(format!("{} · pagina {} · {}", pad_view::pad_name(p.2), p.1 + 1, self.take_section_name(p.0))));
                });
            });
            ui.add_space(4.0);
            if let Some((a, b)) = seg {
                ui.label(theme::small_label(format!("Geluid: {:.2} s, tot {}", b - a, fmt_precise(b))));
            }
            let light = if layers.is_empty() {
                if *new { "Licht: nieuwe pad, nog zonder effect (kies het later in Lichten)".to_string() } else { "Licht: alleen de padkleur".to_string() }
            } else {
                format!("Licht: {}", layers.iter().map(|l| l.summary()).collect::<Vec<_>>().join(" + "))
            };
            ui.label(theme::small_label(light));
            // Samen gedrukt (akkoord) of los.
            if let Some((others, can_split, gap)) = &together {
                ui.add_space(6.0);
                ui.horizontal_wrapped(|ui| {
                    if !others.is_empty() {
                        let names: Vec<String> = others.iter().map(|p| pad_view::pad_name(*p)).collect();
                        ui.label(RichText::new(format!("Samen met {}", names.join(", "))).size(12.5).color(theme::ACCENT()));
                        ui.add_enabled_ui(*can_split, |ui| {
                            if theme::button(ui, icon::CUT, "Los maken").on_hover_text("Deze pad wordt een eigen druk, net na de andere (L)").clicked() {
                                act = Act::Split;
                            }
                        });
                    } else {
                        if hands == 0 && *gap < record::CLOSE {
                            ui.label(RichText::new(format!("{:.2} s na de vorige druk: samen bedoeld?", gap)).size(12.5).color(theme::ACCENT()));
                        } else {
                            ui.label(theme::small_label("Los: speelt een eigen stukje"));
                        }
                        ui.add_enabled_ui(gap.is_finite(), |ui| {
                            if theme::button(ui, icon::LINK, "Samen met vorige").on_hover_text("Deze druk klinkt samen met de druk ervoor: één stukje, beide pads (S)").clicked() {
                                act = Act::Join;
                            }
                        });
                    }
                });
            }
            ui.add_space(8.0);
            ui.horizontal_wrapped(|ui| {
                if theme::button(ui, icon::SPEAKER, "Beluisteren").on_hover_text("Het stukje van deze druk, met zijn licht (Enter)").clicked() {
                    act = Act::Listen;
                }
                if theme::button(ui, icon::PREV, "Eerder").on_hover_text(format!("{step_name} eerder (Shift+←)")).clicked() {
                    act = Act::Earlier;
                }
                if theme::button(ui, icon::NEXT, "Later").on_hover_text(format!("{step_name} later (Shift+→)")).clicked() {
                    act = Act::Later;
                }
                if theme::button(ui, icon::DELETE, "Weghalen").on_hover_text("Deze druk weg: het stukje ervoor klinkt dan door (Delete)").clicked() {
                    act = Act::Remove;
                }
                if theme::button(ui, icon::RECORD, "Opnieuw vanaf hier")
                    .on_hover_text("Speel vanaf deze druk opnieuw in. Het liedje begint een paar tellen ervoor;\nwat na je stop nog kwam, blijft staan.")
                    .clicked()
                {
                    act = Act::Punch;
                }
            });
        });
        match (act, sel) {
            (Act::Prev, _) => self.take_step(false, now),
            (Act::Next, _) => self.take_step(true, now),
            (Act::Listen, Some(i)) => self.take_listen(i, now),
            (Act::Earlier, _) => self.take_nudge(false, now),
            (Act::Later, _) => self.take_nudge(true, now),
            (Act::Remove, _) => self.take_remove(),
            (Act::Punch, Some(i)) => self.take_punch(Some(i), now),
            (Act::Join, _) => self.take_join(true, now),
            (Act::Split, _) => self.take_join(false, now),
            _ => {}
        }
    }

    /// Tijdlijn van de opname: elk gekleurd blok is het stukje dat een druk laat klinken.
    /// Klik = kiezen en horen, slepen = verplaatsen.
    fn take_timeline(&mut self, ui: &mut egui::Ui, presses: &[Press], looks: &[(Rgb, Vec<LightFx>, bool)], now: f64) {
        let Some(s) = &self.game.song else { return };
        let Some(rv) = &self.editor.take else { return };
        let (from, end) = (rv.take.from, rv.take.end.max(rv.take.from + 0.1));
        let pad = ((end - from) * 0.01).max(0.05);
        let whole = (from - pad, end + pad);
        let sel = rv.take.selected;
        let hands = rv.take.hands() as usize + 1;
        // Ingezoomd loopt het beeld mee met het afspelen en met de gekozen druk.
        let mut view = rv.view;
        if let Some((a, len)) = &mut view {
            let follow = if rv.play.is_some() { Some(rv.cursor) } else { sel.filter(|_| rv.scroll_to).and_then(|i| presses.get(i)).map(|p| p.0) };
            if let Some(t) = follow
                && (t < *a + *len * 0.05 || t > *a + *len * 0.85)
            {
                *a = t - *len * 0.2;
            }
            *a = a.clamp(whole.0, (whole.1 - *len).max(whole.0));
        }
        let (v0, v1) = view.map_or(whole, |(a, len)| (a, (a + len).min(whole.1).max(a + 0.1)));
        let drag = rv.drag;
        let cursor = rv.cursor;
        let playing = rv.play.is_some();
        let bands: Vec<(f64, f64, Color32)> = s
            .analysis
            .sections
            .iter()
            .map(|sec| {
                let a = s.analysis.bars.get(sec.start_bar).copied().unwrap_or(0.0);
                let b = s.analysis.bar_end(sec.end_bar.saturating_sub(1));
                (a, b, theme::led(s.map.label_colors.get(sec.label).copied().unwrap_or_default()))
            })
            .collect();
        let q = self.cfg.rec_quantize;
        let w = ui.available_width();
        let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, if hands > 1 { 62.0 + 34.0 * hands.min(4) as f32 } else { 92.0 }), Sense::click_and_drag());
        let mut inner = rect.shrink2(Vec2::new(12.0, 12.0));
        if hands > 1 {
            inner.min.x += 46.0;
        }
        let x_of = |t: f64| inner.left() + ((t - v0) / (v1 - v0)) as f32 * inner.width();
        let t_of = |x: f32| v0 + ((x - inner.left()) / inner.width()) as f64 * (v1 - v0);
        let p = ui.painter_at(rect);
        p.rect_filled(rect, CornerRadius::same(theme::CARD_RADIUS), theme::RAISED());
        let lane = Rect::from_min_max(Pos2::new(inner.left(), inner.top() + 14.0), Pos2::new(inner.right(), inner.bottom() - 10.0));
        for &(a, b, c) in &bands {
            if b < v0 || a > v1 {
                continue;
            }
            p.rect_filled(Rect::from_min_max(Pos2::new(x_of(a.max(v0)), inner.bottom() - 3.0), Pos2::new(x_of(b.min(v1)) - 1.0, inner.bottom())), 1.0, c.gamma_multiply(0.7));
        }
        // Tellen als fijne streepjes (alleen als ze niet te dicht op elkaar zitten).
        let beat_px = (s.analysis.beat_period() / (v1 - v0)) as f32 * inner.width();
        if beat_px > 5.0 {
            for &b in s.analysis.beats.iter().filter(|b| **b >= v0 && **b <= v1) {
                p.line_segment([Pos2::new(x_of(b), lane.bottom()), Pos2::new(x_of(b), lane.bottom() + 4.0)], Stroke::new(1.0, theme::line(0.25)));
            }
        }
        // Elke hand heeft zijn eigen rij.
        let row_h = lane.height() / hands as f32;
        let row = |nr: u8| Rect::from_min_size(Pos2::new(lane.left(), lane.top() + nr as f32 * row_h), Vec2::new(lane.width(), row_h - if hands > 1 { 4.0 } else { 0.0 }));
        if hands > 1 {
            for nr in 0..hands as u8 {
                let r = row(nr);
                p.text(Pos2::new(rect.left() + 10.0, r.center().y), Align2::LEFT_CENTER, format!("Hand {}", nr + 1), FontId::proportional(11.0), theme::MUTED());
                p.rect_filled(r, 3.0, theme::line(0.05));
            }
        }
        let p = ui.painter_at(Rect::from_min_max(Pos2::new(inner.left() - 4.0, rect.top()), Pos2::new(inner.right() + 4.0, rect.bottom())));
        for (k, pr) in presses.iter().enumerate() {
            let next = rv.take.segment(k).map_or(end, |s| s.1);
            if next < v0 || pr.0 > v1 {
                continue;
            }
            let lane = row(pr.3.nr);
            let x0 = x_of(pr.0);
            let x1 = x_of(next).max(x0 + 1.0);
            let c = if looks[k].0 == map::PLAIN { Color32::from_gray(150) } else { theme::led(looks[k].0) };
            let is_sel = sel == Some(k);
            let block = Rect::from_min_max(Pos2::new(x0, lane.top()), Pos2::new(x1 - 1.0, lane.bottom()));
            p.rect_filled(block, 3.0, c.gamma_multiply(if is_sel { 0.55 } else { 0.22 }));
            if is_sel {
                p.rect_stroke(block, 3.0, Stroke::new(1.5, theme::TEXT()), StrokeKind::Inside);
            }
            p.line_segment([Pos2::new(x0, lane.top() - if hands > 1 { 0.0 } else { 4.0 }), Pos2::new(x0, lane.bottom())], Stroke::new(if is_sel { 2.5 } else { 1.5 }, c));
            if x1 - x0 > 26.0 {
                let name = if hands > 1 { pad_view::pad_name(pr.2) } else { format!("{}", k + 1) };
                p.text(Pos2::new(x0 + 4.0, lane.top() + 3.0), Align2::LEFT_TOP, name, FontId::proportional(10.0), theme::TEXT().gamma_multiply(if is_sel { 1.0 } else { 0.6 }));
            }
        }
        // Samen gedrukt: het aantal pads boven de streep; vlak na elkaar: een boogje ertussen.
        let mut k = 0;
        while k < presses.len() {
            let ch = rv.take.chord(k);
            let x0 = x_of(presses[k].0);
            if hands > 1 && presses[ch.clone()].iter().any(|q| q.3.nr != presses[k].3.nr) {
                // Beide handen samen: een doorlopende streep.
                p.line_segment([Pos2::new(x0, lane.top() - 2.0), Pos2::new(x0, lane.bottom())], Stroke::new(2.5, theme::ACCENT()));
            }
            if ch.len() > 1 {
                p.text(Pos2::new(x0, inner.top() + 1.0), Align2::CENTER_TOP, format!("{}×", ch.len()), FontId::proportional(10.0), theme::ACCENT());
            }
            if hands == 1 && k > 0 && presses[k].0 - presses[k - 1].0 < record::CLOSE {
                let xp = x_of(presses[k - 1].0);
                p.line_segment([Pos2::new(xp, inner.top() + 6.0), Pos2::new(x0, inner.top() + 6.0)], Stroke::new(2.0, theme::ACCENT().gamma_multiply(0.7)));
            }
            k = ch.end.max(k + 1);
        }
        if let Some((k, t)) = drag {
            let tq = record::quantize_time(&s.analysis, t, q);
            let x = x_of(tq);
            p.line_segment([Pos2::new(x, inner.top()), Pos2::new(x, lane.bottom())], Stroke::new(2.0, theme::ACCENT()));
            p.text(Pos2::new(x + 4.0, inner.top()), Align2::LEFT_TOP, format!("{} → {}", k + 1, fmt_precise(tq)), FontId::proportional(10.5), theme::ACCENT());
        }
        let xc = x_of(cursor.clamp(v0, v1));
        p.line_segment(
            [Pos2::new(xc, rect.top() + 4.0), Pos2::new(xc, rect.bottom() - 4.0)],
            Stroke::new(if playing { 2.0 } else { 1.0 }, theme::TEXT().gamma_multiply(if playing { 1.0 } else { 0.5 })),
        );
        let zoomed = view.is_some();
        p.text(Pos2::new(inner.left(), rect.top() + 6.0), Align2::LEFT_TOP, fmt_time(if zoomed { v0 } else { from }), FontId::proportional(10.5), theme::FAINT());
        p.text(Pos2::new(inner.right(), rect.top() + 6.0), Align2::RIGHT_TOP, fmt_time(if zoomed { v1 } else { end }), FontId::proportional(10.5), theme::FAINT());

        // ---- Bediening ----
        let near = |pos: Pos2| -> Option<usize> {
            // Met meer handen: alleen drukken in de rij onder de muis.
            let here = |pr: &Press| hands == 1 || row(pr.3.nr).y_range().expand(3.0).contains(pos.y);
            presses.iter().enumerate().filter(|(_, pr)| here(pr)).map(|(k, pr)| (k, (x_of(pr.0) - pos.x).abs())).filter(|(_, d)| *d <= GRAB_PX).min_by(|a, b| a.1.total_cmp(&b.1)).map(|(k, _)| k)
        };
        // Scrollen = verschuiven, Ctrl+scrollen = in- en uitzoomen rond de muis.
        if let Some(pos) = resp.hover_pos() {
            let (zoom, scroll) = ui.input(|i| (i.zoom_delta() as f64, (i.smooth_scroll_delta().x + i.smooth_scroll_delta().y) as f64));
            let len = v1 - v0;
            if (zoom - 1.0).abs() > 1e-3 {
                let wide = (len / zoom).max(2.0);
                view = (wide < whole.1 - whole.0).then(|| (t_of(pos.x) - (t_of(pos.x) - v0) * wide / len, wide));
            } else if scroll != 0.0
                && let Some((a, len)) = &mut view
            {
                *a -= scroll / inner.width() as f64 * *len;
            }
        }
        let hover = resp.hover_pos();
        if let Some(h) = hover
            && (near(h).is_some() || drag.is_some())
        {
            ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
        }
        resp.clone().on_hover_text("Klik = druk kiezen en horen · sleep een streep = druk verplaatsen (volgt 'Schuiven per')\nScrollen = verschuiven · Ctrl+scrollen = inzoomen");
        let mut select: Option<usize> = None;
        let mut set_cursor: Option<f64> = None;
        let mut new_drag = drag;
        let mut drop: Option<(usize, f64)> = None;
        // Pakken op de plek waar de muis werd ingedrukt: slepen begint pas na een paar pixels.
        if resp.drag_started()
            && let Some(pos) = ui.input(|i| i.pointer.press_origin()).or(resp.interact_pointer_pos())
            && let Some(k) = near(pos)
        {
            new_drag = Some((k, presses[k].0));
        }
        if resp.dragged()
            && let (Some((k, _)), Some(pos)) = (new_drag, resp.interact_pointer_pos())
        {
            new_drag = Some((k, t_of(pos.x).clamp(from, end)));
        }
        if resp.drag_stopped()
            && let Some(d) = new_drag.take()
        {
            drop = Some(d);
        }
        if resp.clicked()
            && let Some(pos) = resp.interact_pointer_pos()
        {
            let t = t_of(pos.x).clamp(from, end);
            match near(pos) {
                Some(k) => select = Some(k),
                None => {
                    set_cursor = Some(t);
                    // In de rij van een hand: de druk van die hand die daar klinkt.
                    let nr = (0..hands as u8).find(|nr| hands > 1 && row(*nr).y_range().contains(pos.y));
                    select = rv.take.at_time(t).map(|i| rv.take.chord(i).find(|&k| Some(presses[k].3.nr) == nr).unwrap_or(i));
                }
            }
        }
        let drop = drop.map(|(k, t)| (k, record::quantize_time(&s.analysis, t, q)));
        if let Some(rv) = &mut self.editor.take {
            rv.drag = new_drag;
            rv.view = view;
            if let Some(t) = set_cursor {
                rv.cursor = t;
            }
        }
        if let Some((k, t)) = drop {
            let moved = self.editor.take.as_mut().and_then(|rv| rv.take.move_to(k, t));
            if moved.is_some() {
                self.take_listen(k, now);
            }
        } else if let Some(k) = select {
            let keep_cursor = set_cursor;
            self.take_select(k, true, now);
            if let (Some(t), Some(rv)) = (keep_cursor, &mut self.editor.take) {
                rv.cursor = t;
            }
        }
    }

    /// Alle drukken onder elkaar.
    fn take_list(&mut self, ui: &mut egui::Ui, presses: &[Press], looks: &[(Rgb, Vec<LightFx>, bool)], now: f64) {
        let sections: Vec<String> = presses.iter().map(|p| self.take_section_name(p.0)).collect();
        let Some(rv) = &mut self.editor.take else { return };
        let sel = rv.take.selected;
        let scroll_to = std::mem::take(&mut rv.scroll_to);
        let end = rv.take.end;
        let ends: Vec<f64> = (0..presses.len()).map(|k| rv.take.segment(k).map_or(end, |s| s.1)).collect();
        let hands = rv.take.hands() > 0;
        let mut pick: Option<usize> = None;
        theme::card(ui, |ui| {
            ui.set_width(ui.available_width());
            if presses.is_empty() {
                ui.label(theme::strong("Geen drukken meer"));
                ui.label(theme::small_label("Voeg er een toe (klik op een pad met 'Voegt toe'), speel opnieuw in of maak ongedaan."));
                return;
            }
            egui::ScrollArea::vertical().id_salt("take_list").auto_shrink([false, true]).max_height(if ui.available_height().is_finite() { ui.available_height().max(140.0) } else { 220.0 }).show(
                ui,
                |ui| {
                    for (k, p) in presses.iter().enumerate() {
                        let next = ends.get(k).copied().unwrap_or(end);
                        let (r, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 28.0), Sense::click());
                        let is_sel = sel == Some(k);
                        let painter = ui.painter();
                        if is_sel {
                            painter.rect_filled(r, 6.0, theme::ACCENT_DIM());
                        } else if resp.hovered() {
                            painter.rect_filled(r, 6.0, theme::HOVER());
                        }
                        let c = if looks[k].0 == map::PLAIN { Color32::from_gray(150) } else { theme::led(looks[k].0) };
                        let y = r.center().y;
                        let txt = if is_sel { theme::TEXT() } else { theme::MUTED() };
                        painter.text(Pos2::new(r.left() + 10.0, y), Align2::LEFT_CENTER, format!("{}", k + 1), FontId::monospace(11.0), theme::FAINT());
                        painter.text(Pos2::new(r.left() + 42.0, y), Align2::LEFT_CENTER, fmt_precise(p.0), FontId::monospace(12.0), txt);
                        painter.circle_filled(Pos2::new(r.left() + 124.0, y), 5.0, c);
                        painter.text(Pos2::new(r.left() + 136.0, y), Align2::LEFT_CENTER, format!("{} · p{}", pad_view::pad_name(p.2), p.1 + 1), FontId::proportional(12.5), txt);
                        let same = k > 0 && (p.0 - presses[k - 1].0).abs() < 1e-9;
                        let close = !hands && k > 0 && !same && p.0 - presses[k - 1].0 < record::CLOSE;
                        let (tag, tag_col) = if same {
                            ("samen met vorige".to_string(), theme::ACCENT())
                        } else if close {
                            (format!("{:.2} s na vorige", p.0 - presses[k - 1].0), theme::ACCENT())
                        } else {
                            (sections[k].clone(), theme::FAINT())
                        };
                        let tag = if hands { format!("hand {} · {tag}", p.3.nr + 1) } else { tag };
                        painter.text(Pos2::new(r.left() + 250.0, y), Align2::LEFT_CENTER, tag, FontId::proportional(12.0), tag_col);
                        painter.text(Pos2::new(r.right() - 10.0, y), Align2::RIGHT_CENTER, format!("{:.2} s", next - p.0), FontId::monospace(11.0), theme::FAINT());
                        if resp.clicked() {
                            pick = Some(k);
                        }
                        if is_sel && scroll_to {
                            resp.scroll_to_me(Some(egui::Align::Center));
                        }
                    }
                },
            );
        });
        if let Some(k) = pick {
            self.take_select(k, true, now);
        }
    }
}
