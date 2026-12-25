//! Studio › Opnemen: een opname nakijken voordat hij in de cover komt.
//!
//! Na het stoppen luister je terug, zet je alles desgewenst gelijk met het liedje, en kies je Bewaren of
//! Opnieuw. Tot Bewaren verandert er niets aan de cover. Onder "Verbeteren" kun je druk voor druk
//! schuiven, verplaatsen, weghalen, toevoegen of een stuk opnieuw inspelen; alles is ongedaan te maken.

use super::App;
use super::drums::option_row;
use super::pad_view::{self, PadOptions};
use super::studio::even_tip;
use super::theme::{self, icon};
use crate::device::{Frame, Pad, Rgb};
use crate::game::record::{self, Press, RecQuantize, Recording, Take};
use crate::lights::{LayerOrder, LightFx, Shape};
use crate::song::kit::shown_name;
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

/// Vanaf waar je verder opneemt.
#[derive(Clone, Copy)]
enum From {
    /// Een druk opnieuw: het liedje begint een paar tellen ervoor.
    Press(usize),
    Cursor,
    End,
}

/// Het stuk dat nu klinkt: `clock` is de klokstand bij songtijd `from`.
struct Playing {
    clock: f64,
    from: f64,
    until: f64,
    /// Tot hier hebben de drumpads geflitst.
    seen: f64,
}

/// Een opname die nagekeken wordt.
pub(super) struct TakeReview {
    pub take: Take,
    /// Komt van een lege Launchpad: bewaren maakt een nieuwe cover.
    pub blank: bool,
    play: Option<Playing>,
    /// Druk waarvan het licht het laatst is getoond tijdens afspelen.
    lit: Option<usize>,
    /// Songtijd van de afspeelkop (waar "toevoegen" een druk neerzet).
    cursor: f64,
    confirm_discard: bool,
    /// Staat Verbeteren open? Dicht verandert een druk op een pad niets.
    improve: bool,
    /// Hoe ver "eerder" en "later" schuiven.
    step: RecQuantize,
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
        let cursor = if hands { take.selected.and_then(|i| take.presses.get(i)).map_or(take.from, |p| p.0) } else { take.from };
        let view = hands.then_some((cursor - HANDS_VIEW * 0.2, HANDS_VIEW));
        Self {
            take,
            blank,
            play: None,
            lit: None,
            cursor,
            confirm_discard: false,
            improve: false,
            step: RecQuantize::Half,
            pad_mode: PadMode::default(),
            drag: None,
            scroll_to: true,
            view,
            sliding: false,
        }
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

/// Zo hoog is de rij van een drum in de tijdlijn.
const DRUM_ROW: f32 = 18.0;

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
        s.analysis.section_at_bar(s.analysis.bar_at(t.max(0.0))).and_then(|i| s.analysis.sections.get(i)).map(|x| super::deck::section_label(&x.name)).unwrap_or_default()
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
        rv.lit = None;
        if rv.play.take().is_some() {
            self.rec_silence();
        }
    }

    /// Van `from` tot `until` afspelen zoals de cover straks klinkt: met de drums die je speelde. De lichten en
    /// de keuze lopen mee.
    fn take_play_range(&mut self, from: f64, until: f64, now: f64) {
        self.rec_silence();
        let Some(rv) = &mut self.editor.take else { return };
        if until <= from + 1e-3 {
            return;
        }
        rv.play = Some(Playing { clock: now, from, until, seen: from });
        rv.lit = None;
        rv.cursor = from;
        rv.confirm_discard = false;
        let blank = rv.blank;
        self.editor.kit_ahead = from;
        if !blank {
            self.play_backing(from, until, 0.0);
        } else if let Some(a) = &self.game.audio {
            a.play_seconds(from, until, true);
        }
    }

    /// Hoeveel drumslagen er straks in de cover komen.
    fn take_drums(&self) -> usize {
        let Some(rv) = &self.editor.take else { return 0 };
        self.editor.heard.as_ref().map_or(rv.take.drums.len(), |h| h.own.len())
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
        // Alleen je opname; staat de afspeelkop er voorbij, dan de rest van het liedje.
        let (mine, dur) = (rv.take.until(), self.game.song.as_ref().map_or(rv.take.end, |s| s.analysis.duration));
        let from = if (rv.cursor - mine).abs() < 0.05 || rv.cursor >= dur - 0.05 { rv.take.from } else { rv.cursor };
        let until = if from < mine { mine } else { dur };
        self.take_play_range(from, until, now);
    }

    fn take_update(&mut self, now: f64) {
        let Some(rv) = &mut self.editor.take else { return };
        let Some(play) = &mut rv.play else { return };
        let (t, until) = (play.from + (now - play.clock), play.until);
        let seen = std::mem::replace(&mut play.seen, t.min(until));
        let blank = rv.blank;
        rv.cursor = t.min(until);
        if t >= until {
            self.take_stop_play();
            return;
        }
        if !blank {
            self.editor.kit_ahead = self.sound_hits(t, self.editor.kit_ahead, until, &|_| false);
            // Drumpads flitsen zoals wanneer je ze zelf slaat.
            let kit = self.heard_kit();
            let due: Vec<(Pad, Vec<LightFx>)> =
                kit.into_iter().flat_map(|kit| kit.hits.iter().filter(|h| h.time >= seen && h.time < t).filter_map(|h| kit.pads.get(h.pad))).map(|p| (p.pad, p.lights.clone())).collect();
            for (pad, layers) in due {
                self.editor.fx_engine.trigger_layers(&layers, pad, now, 1.0);
            }
        }
        let Some(rv) = &mut self.editor.take else { return };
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
    fn take_pad(&mut self, pad: Pad, strength: f32, now: f64) {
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
            self.game.play_kit_sound(k, strength);
            self.editor.fx_engine.trigger_layers(&layers, pad, now, 1.0);
            return;
        }
        if !blank && self.game.song.as_ref().is_some_and(|s| s.map.in_kit_zone(pad)) {
            return;
        }
        let Some(rv) = &mut self.editor.take else { return };
        // Zonder Verbeteren hoor je alleen terug wat er op de pad zit.
        let mode = if rv.improve { rv.pad_mode } else { PadMode::Find };
        match (mode, rv.take.selected) {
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
                    None => {
                        self.toast_info(t!("Hier kan geen druk bij: te dicht op een andere druk of buiten de opname", "No room for a press here: too close to another press or outside the recording"))
                    }
                }
            }
            _ => match rv.take.next_on_pad(page, pad, rv.take.selected) {
                Some(i) => self.take_select(i, true, now),
                None if rv.improve => self.toast_info(tf!("Geen druk op {} (pagina {})", "No press on {} (page {})", pad_view::pad_name(pad), page + 1)),
                None => {}
            },
        }
    }

    fn take_nudge(&mut self, forward: bool, now: f64) {
        let Some(s) = &self.game.song else { return };
        let Some(rv) = &mut self.editor.take else { return };
        let q = rv.step;
        let Some(i) = rv.take.selected else { return };
        let t = rv.take.presses[i].0;
        let to = record::grid_step(&s.analysis, t, q, forward);
        if rv.take.move_to(i, to).is_some() {
            self.take_listen(i, now);
        } else {
            self.toast_info(if forward {
                t!("Later kan niet: daar zit de volgende druk", "It can't go later: the next press is there")
            } else {
                t!("Eerder kan niet: daar zit de vorige druk", "It can't go earlier: the previous press is there")
            });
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
            self.toast_info(tf!("Druk op {} ({}) weggehaald · Ctrl+Z maakt het ongedaan", "Press on {} ({}) removed · Ctrl+Z undoes it", pad_view::pad_name(p.2), fmt_precise(p.0)));
        }
    }

    /// De gekozen druk samen laten klinken met de vorige (`true`), of uit zijn akkoord halen.
    fn take_join(&mut self, join: bool, now: f64) {
        let Some(rv) = &mut self.editor.take else { return };
        let Some(i) = rv.take.selected else { return };
        let done = if join { rv.take.join_prev(i) } else { rv.take.split(i) };
        if !done {
            self.toast_info(if join {
                t!("Er is geen druk ervoor", "There is no press before it")
            } else {
                t!("Deze druk staat al los, of er is geen ruimte tot de volgende", "This press is already separate, or there is no room before the next one")
            });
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
            self.toast_info(if redo { t!("Opnieuw gedaan", "Redone") } else { t!("Ongedaan gemaakt", "Undone") });
        }
    }

    /// Verder of opnieuw inspelen. Wat ervoor staat blijft, en wat je na het stoppen niet opnieuw speelde ook.
    fn take_record_from(&mut self, at: From, now: f64) {
        let Some(s) = &self.game.song else { return };
        let (dur, beat) = (s.analysis.duration, s.analysis.beat_period());
        self.take_stop_play();
        let Some(rv) = &self.editor.take else { return };
        let from = match at {
            From::Press(i) => rv.take.punch_start(i, (beat * 2.0).max(0.8)),
            From::Cursor => rv.cursor.max(rv.take.from),
            From::End => rv.take.until(),
        };
        if from >= dur - 0.25 {
            self.toast_info(t!("Het liedje is daar al afgelopen", "The song has already ended there"));
            return;
        }
        let Some(rv) = self.editor.take.take() else { return };
        let first = if let From::Press(i) = at { Some(i) } else { rv.take.at_time(from) };
        self.editor.rec_page = first.and_then(|k| rv.take.presses.get(k)).map_or(0, |p| p.1);
        self.editor.rec_blank = rv.blank;
        self.editor.rec_last_beat = None;
        self.editor.rec_drums.clear();
        self.editor.fx_engine.clear();
        self.game.stop();
        let count_in = if self.cfg.rec_count_in { beat * 4.0 } else { 0.0 };
        let rec = Recording::punch_in(rv.take, from, now, count_in);
        // Wachten op je eerste pad kan niet als het liedje een aanloop neemt.
        let wait = self.cfg.rec_start_on_pad && !matches!(at, From::Press(_));
        self.editor.rec = Some(if wait { rec.waiting() } else { rec });
    }

    /// Opnieuw beginnen: de opname gaat weg, het startpunt blijft.
    fn take_discard(&mut self) {
        let Some(rv) = &mut self.editor.take else { return };
        if !rv.confirm_discard {
            rv.confirm_discard = true;
            return;
        }
        self.take_stop_play();
        let Some(rv) = self.editor.take.take() else { return };
        self.clear_recording_draft(rv.take.cover);
        self.editor.fx_engine.clear();
        self.editor.rec_blank = rv.blank;
        if self.editor.rec_cursor.is_none() && self.editor.rec_section.is_none() && rv.take.from > 0.0 {
            self.editor.rec_cursor = Some(rv.take.from);
        }
        self.toast_info(t!("Opname weggegooid · je cover is niet veranderd", "Recording thrown away · your cover has not changed"));
    }

    /// Toetsen tijdens het nakijken. Geeft true als de toets gebruikt is.
    pub(super) fn take_key(&mut self, key: egui::Key, m: egui::Modifiers, now: f64) -> bool {
        use egui::Key;
        if self.editor.rec.is_some() || self.editor.take.is_none() {
            return false;
        }
        // Zonder Verbeteren verandert geen toets iets aan de opname, op ongedaan maken na.
        let fix = self.editor.take.as_ref().is_some_and(|rv| rv.improve);
        let changes = matches!(key, Key::Delete | Key::Backspace) || (matches!(key, Key::S | Key::L) && m.is_none()) || (matches!(key, Key::ArrowLeft | Key::ArrowRight) && m.shift);
        if changes && !fix && !m.command {
            return true;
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
            self.take_pad(ev.pad, f32::from(ev.velocity.max(1)) / 127.0, now);
        }
        self.follow_cover();
        self.take_update(now);
        let Some(rv) = &self.editor.take else { return };
        self.show_set(rv.cursor);
        let Some(rv) = &self.editor.take else { return };
        let presses = rv.take.presses.clone();
        let looks: Vec<(Rgb, Vec<LightFx>, bool)> = presses.iter().map(|p| self.take_look(rv.blank, p)).collect();

        // Boven: wat je speelde, op tijd. Pads en drums onder elkaar.
        let text = format!("{} / {}", fmt_precise(rv.cursor), fmt_precise(rv.take.until()));
        ui.add(egui::Label::new(theme::small_label(text)).truncate());
        self.take_timeline(ui, &presses, &looks, now);
        ui.add_space(12.0);

        let avail = ui.available_size();
        let grid = (avail.y - 4.0).min(avail.x * 0.5).clamp(200.0, 560.0);
        let (frame, sel_pad, counts) = self.take_screen(&presses, &looks, now);
        let text_fn = |p: Pad| -> Option<String> { counts.iter().find(|(q, c)| *q == p && *c > 1).map(|(_, c)| format!("{c}×")) };
        let kit = self.game.song.as_ref().and_then(|s| s.map.kit.as_ref()).filter(|_| self.editor.take.as_ref().is_some_and(|rv| !rv.blank));
        let names: Vec<(Pad, String)> = kit.into_iter().flat_map(|k| k.shown_pads()).map(|(_, p)| (p.pad, shown_name(&p.name))).collect();
        let name = |p: Pad| names.iter().find(|n| n.0 == p).map(|n| n.1.clone());
        let opts = PadOptions { selected: &sel_pad, pad_text: Some(&text_fn), pad_name: Some(&name), ..Default::default() };
        let mut clicked: Vec<Pad> = Vec::new();
        ui.horizontal_top(|ui| {
            clicked = pad_view::launchpad(ui, &frame, grid, &mut self.editor.rec_pad_state, &opts).pressed;
            ui.add_space(12.0);
            ui.vertical(|ui| {
                ui.set_width(ui.available_width());
                egui::ScrollArea::vertical().id_salt("take_side").auto_shrink([false, false]).show(ui, |ui| {
                    self.take_card(ui, now);
                    // Bewaard, weggegooid of verder opnemen: dan is er niets meer na te kijken.
                    if self.editor.take.is_none() {
                        return;
                    }
                    ui.add_space(12.0);
                    self.take_improve(ui, &presses, &looks, now);
                });
            });
        });
        for p in clicked {
            self.take_pad(p, 0.9, now);
        }
    }

    /// Wat de Launchpad laat zien: de pads van deze opname en je drums. Ook welke pad gekozen is en hoe vaak
    /// elke pad gedrukt werd.
    fn take_screen(&mut self, presses: &[Press], looks: &[(Rgb, Vec<LightFx>, bool)], now: f64) -> (Frame, Vec<Pad>, Vec<(Pad, usize)>) {
        let page = self.editor.rec_page;
        let mut frame = Frame::default();
        let mut extra: Vec<(Pad, Rgb)> = Vec::new();
        let mut counts: Vec<(Pad, usize)> = Vec::new();
        let Some(rv) = &self.editor.take else { return (frame, Vec::new(), counts) };
        let (blank, selected) = (rv.blank, rv.take.selected);
        for (k, p) in presses.iter().enumerate().filter(|(_, p)| p.1 == page) {
            let c = if looks[k].0 == map::PLAIN { Rgb::new(150, 150, 160) } else { looks[k].0 };
            let c = c.scale(if selected == Some(k) { 0.9 } else { 0.4 });
            // De gekozen druk wint van andere drukken op dezelfde pad.
            if selected.and_then(|i| presses.get(i)).is_none_or(|s| s.2 != p.2 || selected == Some(k)) {
                frame.set(p.2, c);
                extra.push((p.2, c));
            }
            match counts.iter_mut().find(|(q, _)| *q == p.2) {
                Some(e) => e.1 += 1,
                None => counts.push((p.2, 1)),
            }
        }
        if !blank && let Some(kit) = self.game.song.as_ref().and_then(|s| s.map.kit.as_ref()) {
            for (_, kp) in kit.shown_pads() {
                frame.set(kp.pad, kp.color.scale(0.25));
                extra.push((kp.pad, kp.color.scale(0.25)));
            }
        }
        self.editor.fx_engine.render(&mut frame, now, None);
        for pg in 0..8u8 {
            let c = if pg == page {
                Rgb::new(178, 178, 178)
            } else if presses.iter().any(|p| p.1 == pg) {
                Rgb::new(90, 90, 104)
            } else {
                Rgb::new(14, 14, 18)
            };
            frame.set(Pad::right(pg), c);
        }
        self.studio_frame = Some(self.studio_device(&frame, page, !blank, &extra, now));
        let sel = selected.and_then(|i| presses.get(i)).filter(|p| p.1 == page).map(|p| p.2);
        (frame, sel.into_iter().collect(), counts)
    }

    /// Wat je speelde, en wat je ermee wilt: luisteren, gelijk zetten, bewaren of opnieuw.
    fn take_card(&mut self, ui: &mut egui::Ui, now: f64) {
        #[derive(PartialEq)]
        enum Act {
            Save,
            Discard,
            Play,
            More,
            Even(bool),
        }
        let mut act = None;
        let Some(rv) = &self.editor.take else { return };
        let (blank, confirm, playing) = (rv.blank, rv.confirm_discard, rv.play.is_some());
        let drums = self.take_drums();
        let pads = rv.take.played();
        let text = super::studio::take_text(pads, drums);
        let (from, until) = (rv.take.from, rv.take.until());
        let mut even = rv.take.even;
        let can_even = rv.take.can_even();
        // Zijn de drums weg uit de cover, dan kunnen je slagen nergens heen.
        let lost = !rv.take.drums.is_empty() && self.game.song.as_ref().is_some_and(|s| s.map.kit.is_none());
        let hand = rv.take.hands() > 0;
        theme::card(ui, |ui| {
            ui.set_width(ui.available_width());
            let title = if text.is_empty() { t!("Niets meer in deze opname", "Nothing left in this recording").to_string() } else { text };
            ui.add(egui::Label::new(theme::strong(title).size(17.0)).wrap());
            let what = if blank {
                t!("Wordt een nieuwe cover · nog niet bewaard", "Becomes a new cover · not saved yet")
            } else if hand {
                t!("Je andere hand · nog niet bewaard", "Your other hand · not saved yet")
            } else {
                t!("Nog niet bewaard", "Not saved yet")
            };
            ui.add(egui::Label::new(theme::small_label(format!("{} – {} · {what}", fmt_time(from), fmt_time(until)))).wrap());
            if lost {
                ui.add_space(4.0);
                let note = t!("Deze cover heeft geen drums meer; je drumslagen kunnen er niet in.", "This cover no longer has drums, so your drum hits can't be saved.");
                ui.add(egui::Label::new(theme::small_label(note).color(theme::WARN)).wrap());
            }
            ui.add_space(12.0);
            ui.horizontal_wrapped(|ui| {
                let (i, name) = if playing { (icon::STOP, t!("Stop", "Stop")) } else { (icon::PLAY, t!("Afspelen", "Play")) };
                if theme::button(ui, i, name).on_hover_text(t!("Zo gaat je cover klinken (spatie)", "This is how your cover will sound (space)")).clicked() {
                    act = Some(Act::Play);
                }
                if theme::button(ui, icon::RECORD, t!("Verder opnemen", "Keep recording")).on_hover_text(t!("Ga verder waar deze opname stopte", "Carry on where this recording stopped")).clicked() {
                    act = Some(Act::More);
                }
            });
            if can_even {
                ui.add_space(8.0);
                if option_row(ui, t!("Gelijk met het liedje", "In time with the song"), even_tip(), false, |ui| theme::toggle(ui, &mut even).changed()) {
                    act = Some(Act::Even(even));
                }
            }
            ui.add_space(12.0);
            ui.horizontal_wrapped(|ui| {
                ui.add_enabled_ui(pads + drums > 0 && !(lost && pads == 0), |ui| {
                    let name = if blank { t!("Opslaan als cover", "Save as cover") } else { t!("Bewaren", "Save") };
                    if theme::primary_button(ui, icon::CHECK, name)
                        .on_hover_text(t!("Zet deze opname in je cover. Ook daarna nog ongedaan te maken", "Puts this recording in your cover. You can still undo it afterwards"))
                        .clicked()
                    {
                        act = Some(Act::Save);
                    }
                });
                let name = if confirm { t!("Zeker weten?", "Are you sure?") } else { t!("Opnieuw", "Start over") };
                if theme::button(ui, icon::RESTART, name).on_hover_text(t!("Gooit deze opname weg; je cover blijft zoals hij was", "Throws this recording away; your cover stays as it was")).clicked()
                {
                    act = Some(Act::Discard);
                }
            });
        });
        match act {
            Some(Act::Save) => self.apply_take(),
            Some(Act::Discard) => self.take_discard(),
            Some(Act::Play) => self.take_toggle_play(now),
            Some(Act::More) => self.take_record_from(From::End, now),
            Some(Act::Even(on)) => self.take_even(on),
            None => {}
        }
    }

    /// Alles gelijk zetten met het liedje, of terug naar hoe je het speelde. De volgende opname onthoudt het.
    fn take_even(&mut self, on: bool) {
        self.take_stop_play();
        let grid = self.rec_grid();
        self.cfg.rec_even = Some(on);
        if let (Some(rv), Some(s)) = (&mut self.editor.take, &self.game.song) {
            rv.take.set_even(on, &s.analysis, grid);
        }
    }

    /// Alles om de opname druk voor druk te verbeteren. Dicht = een druk op een pad verandert niets.
    fn take_improve(&mut self, ui: &mut egui::Ui, presses: &[Press], looks: &[(Rgb, Vec<LightFx>, bool)], now: f64) {
        #[derive(PartialEq)]
        enum Act {
            Undo,
            Redo,
            FromCursor,
            JoinClose,
            OtherHand,
            RemoveHand,
        }
        let mut act = None;
        let Some(rv) = &mut self.editor.take else { return };
        ui.horizontal(|ui| {
            let i = if rv.improve { icon::CHEVRON_DOWN } else { icon::CHEVRON_RIGHT };
            let tip = t!("Drukken verplaatsen, weghalen of toevoegen, of een stuk opnieuw inspelen", "Move, remove or add presses, or play a part again");
            if theme::button(ui, i, t!("Verbeteren", "Improve")).on_hover_text(tip).clicked() {
                rv.improve = !rv.improve;
                rv.scroll_to = true;
            }
        });
        if !rv.improve {
            return;
        }
        ui.add_space(8.0);
        let hands = rv.take.hands();
        // Met een andere hand erbij bepaalt de schuif wat samen hoort.
        let close = if hands == 0 { rv.take.close_to_prev().len() } else { 0 };
        let mut seek = None;
        theme::card(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.add_enabled_ui(rv.take.can_undo(), |ui| {
                    if theme::icon_button(ui, icon::UNDO, t!("Ongedaan maken (Ctrl+Z)", "Undo (Ctrl+Z)")).clicked() {
                        act = Some(Act::Undo);
                    }
                });
                ui.add_enabled_ui(rv.take.can_redo(), |ui| {
                    if theme::icon_button(ui, icon::REDO, t!("Opnieuw doen (Ctrl+Y)", "Redo (Ctrl+Y)")).clicked() {
                        act = Some(Act::Redo);
                    }
                });
                theme::info(
                    ui,
                    t!(
                        "←/→ = vorige/volgende druk · Shift+←/→ = eerder/later\nEnter = beluisteren · Spatie = afspelen · Delete = weghalen\nS = samen met de vorige druk · L = los maken\nCtrl+Z / Ctrl+Y = ongedaan maken / opnieuw",
                        "←/→ = previous/next press · Shift+←/→ = earlier/later\nEnter = preview · Space = play · Delete = remove\nS = together with the previous press · L = separate\nCtrl+Z / Ctrl+Y = undo / redo"
                    ),
                );
            });
            ui.add_space(4.0);
            ui.label(theme::small_label(t!("Een klik op een pad", "Clicking a pad")));
            let modes = [PadMode::Replace, PadMode::Find, PadMode::Add];
            let names = [t!("Verplaatst de druk", "Moves the press"), t!("Zoekt", "Finds"), t!("Voegt toe", "Adds")];
            let tips = [
                t!("De gekozen druk gaat naar de pad die je klikt", "The selected press goes to the pad you click"),
                t!("Kiest de druk die op die pad staat (nog eens klikken = de volgende)", "Selects the press on that pad (click again = the next one)"),
                t!("Zet een nieuwe druk op de plek van de afspeelkop", "Puts a new press at the playhead"),
            ];
            let cur = modes.iter().position(|m| *m == rv.pad_mode).unwrap_or(0);
            if let Some(i) = theme::segmented(ui, &names, cur, &tips) {
                rv.pad_mode = modes[i];
            }
            ui.add_space(8.0);
            ui.label(theme::small_label(t!("Eerder en later gaat per", "Earlier and later move by")));
            let names: Vec<&str> = RecQuantize::ALL.iter().map(|q| q.name()).collect();
            let cur = RecQuantize::ALL.iter().position(|q| *q == rv.step).unwrap_or(0);
            if let Some(i) = theme::segmented(ui, &names, cur, &[]) {
                rv.step = RecQuantize::ALL[i];
            }
            if close > 0 {
                ui.add_space(12.0);
                let text = if close == 1 {
                    t!("1 druk komt vlak na de vorige. Bedoelde je die samen?", "1 press comes right after the previous one. Did you mean them together?").to_string()
                } else {
                    tf!("{} drukken komen vlak na de vorige. Bedoelde je die samen?", "{} presses come right after the previous one. Did you mean them together?", close)
                };
                ui.add(egui::Label::new(theme::dim(text)).wrap());
                let tip = t!("Elke druk die vlak na de vorige komt, klinkt samen met die druk (één stukje)", "Every press right after another sounds together with it (one slice)");
                if theme::button(ui, icon::LINK, t!("Samen maken", "Put together")).on_hover_text(tip).clicked() {
                    act = Some(Act::JoinClose);
                }
            }
            ui.add_space(12.0);
            theme::hairline(ui);
            ui.add_space(8.0);
            if let Some(song) = &self.game.song {
                ui.label(theme::small_label(t!("Klik in het liedje om de afspeelkop te zetten", "Click in the song to place the playhead")));
                seek = recording_overview(ui, &song.analysis, rv.cursor, Some((rv.take.from, rv.take.until())), &rv.take.presses, false, true);
            }
            ui.add_space(8.0);
            ui.horizontal_wrapped(|ui| {
                let tip = t!("Neem op vanaf de afspeelkop. Wat ervoor staat, blijft", "Record from the playhead. What comes before it stays");
                if theme::button(ui, icon::RECORD, t!("Opnemen vanaf afspeelkop", "Record from playhead")).on_hover_text(tip).clicked() {
                    act = Some(Act::FromCursor);
                }
                let tip = t!(
                    "Het liedje begint opnieuw en deze opname licht mee op.\nWat je (bijna) tegelijk drukt, komt vanzelf bij elkaar.",
                    "The song starts again and this recording lights up along with it.\nWhat you press at (almost) the same time is put together by itself."
                );
                let name = if hands == 0 { t!("Andere hand opnemen", "Record other hand") } else { t!("Nog een hand opnemen", "Record another hand") };
                if !presses.is_empty() && theme::button(ui, icon::LAYERS, name).on_hover_text(tip).clicked() {
                    act = Some(Act::OtherHand);
                }
            });
            if hands > 0 {
                ui.add_space(12.0);
                theme::hairline(ui);
                ui.add_space(8.0);
                let (joined, loose) = rv.take.together();
                ui.label(theme::strong(tf!("Je handen: {} samen · {} los", "Your hands: {} together · {} separate", joined, loose)));
                ui.add_space(4.0);
                let mut w = rv.take.window;
                ui.spacing_mut().slider_width = 140.0;
                let tip = t!(
                    "Zoveel mogen je handen verschillen om als samen te tellen.\nWat je zelf samenvoegt of losmaakt, blijft zo.",
                    "How far apart your hands may be and still count as together.\nWhat you join or separate yourself stays that way."
                );
                option_row(ui, t!("Samen binnen", "Together within"), tip, false, |ui| {
                    let r = ui.add(egui::Slider::new(&mut w, record::TOGETHER_MIN..=record::TOGETHER_MAX).step_by(0.01).fixed_decimals(2).suffix(" s"));
                    if r.changed() {
                        rv.take.set_window(w, !rv.sliding);
                        rv.sliding = true;
                    }
                    if !r.dragged() {
                        rv.sliding = false;
                    }
                    false
                });
                let tip = t!(
                    "Aan: wat samen hoort, klinkt pas als je al die pads samen drukt. Eén pad alleen blijft stil.\nUit: het klinkt al bij de eerste pad.",
                    "On: what belongs together only sounds when you press all those pads. One pad alone stays silent.\nOff: it already sounds with the first pad."
                );
                option_row(ui, t!("Klinkt alleen samen", "Only sounds together"), tip, false, |ui| theme::toggle(ui, &mut rv.take.only_together).changed());
                // Bij een bestaande cover is dit hetzelfde als Opnieuw.
                if !(rv.take.cover.is_some() && hands == 1) {
                    ui.add_space(4.0);
                    let name = if hands > 1 { t!("Laatste hand weg", "Remove last hand") } else { t!("Andere hand weg", "Remove other hand") };
                    if theme::button(ui, icon::DELETE, name).on_hover_text(t!("Alleen wat je er het laatst overheen speelde gaat weg", "Only removes what you last played over it")).clicked() {
                        act = Some(Act::RemoveHand);
                    }
                }
            }
        });
        if let Some(t) = seek {
            self.take_stop_play();
            if let Some(rv) = &mut self.editor.take {
                rv.cursor = t;
            }
        }
        match act {
            Some(Act::Undo) => self.take_undo(false),
            Some(Act::Redo) => self.take_undo(true),
            Some(Act::FromCursor) => return self.take_record_from(From::Cursor, now),
            Some(Act::OtherHand) => {
                self.take_stop_play();
                if let Some(rv) = self.editor.take.take() {
                    self.record_hand(rv.take, rv.blank, now);
                }
                return;
            }
            Some(Act::RemoveHand) => {
                self.take_stop_play();
                if let Some(rv) = &mut self.editor.take {
                    rv.take.remove_hand();
                }
                self.toast_info(t!("Andere hand weggehaald · Ctrl+Z maakt het ongedaan", "Other hand removed · Ctrl+Z undoes it"));
            }
            Some(Act::JoinClose) => {
                let n = self.editor.take.as_mut().map(|rv| rv.take.join_all_close()).unwrap_or(0);
                if n > 0 {
                    self.take_stop_play();
                    self.toast_good(tf!("{} keer samen gemaakt · Ctrl+Z maakt het ongedaan", "Put together {} times · Ctrl+Z undoes it", n));
                }
            }
            None => {}
        }
        // Is er net iets veranderd, dan klopt de lijst van dit beeldje niet meer.
        if self.editor.take.as_ref().is_none_or(|rv| rv.take.presses != presses) {
            ui.ctx().request_repaint();
            return;
        }
        if presses.is_empty() {
            return;
        }
        ui.add_space(12.0);
        self.take_details(ui, presses, looks, now);
        if self.editor.take.as_ref().is_none_or(|rv| rv.take.presses != presses) {
            ui.ctx().request_repaint();
            return;
        }
        ui.add_space(12.0);
        self.take_list(ui, presses, looks, now);
    }

    fn take_details(&mut self, ui: &mut egui::Ui, presses: &[Press], looks: &[(Rgb, Vec<LightFx>, bool)], now: f64) {
        let Some(rv) = &self.editor.take else { return };
        let sel = rv.take.selected.filter(|i| *i < presses.len());
        let seg = sel.and_then(|i| rv.take.segment(i));
        let hands = rv.take.hands();
        let step_name = rv.step.name();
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
                ui.label(theme::strong(t!("Geen druk gekozen", "No press selected")));
                ui.label(theme::small_label(t!("Kies een druk in de tijdlijn of de lijst.", "Pick a press in the timeline or the list.")));
                return;
            };
            let p = presses[i];
            let (color, layers, new) = &looks[i];
            ui.horizontal(|ui| {
                ui.label(theme::overline(&tf!("Druk {} van {}", "Press {} of {}", i + 1, presses.len())));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.add_enabled_ui(i + 1 < presses.len(), |ui| {
                        if theme::icon_button(ui, icon::NEXT, t!("Volgende druk (→)", "Next press (→)")).clicked() {
                            act = Act::Next;
                        }
                    });
                    ui.add_enabled_ui(i > 0, |ui| {
                        if theme::icon_button(ui, icon::PREV, t!("Vorige druk (←)", "Previous press (←)")).clicked() {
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
                    ui.label(theme::dim(tf!("{} · pagina {} · {}", "{} · page {} · {}", pad_view::pad_name(p.2), p.1 + 1, self.take_section_name(p.0))));
                });
            });
            ui.add_space(4.0);
            if let Some((a, b)) = seg {
                ui.label(theme::small_label(tf!("Geluid: {:.2} s, tot {}", "Sound: {:.2} s, until {}", b - a, fmt_precise(b))));
            }
            let light = if layers.is_empty() {
                if *new {
                    t!("Licht: nieuwe pad, nog zonder effect (kies het later bij Licht)", "Light: new pad, no effect yet (choose one later in Lights)").to_string()
                } else {
                    t!("Licht: alleen de padkleur", "Light: just the pad colour").to_string()
                }
            } else {
                tf!("Licht: {}", "Light: {}", layers.iter().map(|l| l.summary()).collect::<Vec<_>>().join(" + "))
            };
            ui.label(theme::small_label(light));
            // Samen gedrukt (akkoord) of los.
            if let Some((others, can_split, gap)) = &together {
                ui.add_space(6.0);
                ui.horizontal_wrapped(|ui| {
                    if !others.is_empty() {
                        let names: Vec<String> = others.iter().map(|p| pad_view::pad_name(*p)).collect();
                        ui.label(RichText::new(tf!("Samen met {}", "Together with {}", names.join(", "))).size(12.5).color(theme::ACCENT()));
                        ui.add_enabled_ui(*can_split, |ui| {
                            if theme::button(ui, icon::CUT, t!("Los maken", "Separate"))
                                .on_hover_text(t!("Deze pad wordt een eigen druk, net na de andere (L)", "This pad becomes its own press, just after the other (L)"))
                                .clicked()
                            {
                                act = Act::Split;
                            }
                        });
                    } else {
                        if hands == 0 && *gap < record::CLOSE {
                            ui.label(RichText::new(tf!("{:.2} s na de vorige druk: samen bedoeld?", "{:.2} s after the previous press: meant together?", gap)).size(12.5).color(theme::ACCENT()));
                        } else {
                            ui.label(theme::small_label(t!("Los: speelt een eigen stukje", "Separate: plays its own slice")));
                        }
                        ui.add_enabled_ui(gap.is_finite(), |ui| {
                            if theme::button(ui, icon::LINK, t!("Samen met vorige", "Join previous"))
                                .on_hover_text(t!(
                                    "Deze druk klinkt samen met de druk ervoor: één stukje, beide pads (S)",
                                    "This press sounds together with the one before it: one slice, both pads (S)"
                                ))
                                .clicked()
                            {
                                act = Act::Join;
                            }
                        });
                    }
                });
            }
            ui.add_space(8.0);
            ui.horizontal_wrapped(|ui| {
                if theme::button(ui, icon::SPEAKER, t!("Beluisteren", "Preview"))
                    .on_hover_text(t!("Het stukje van deze druk, met zijn licht (Enter)", "The slice of this press, with its light (Enter)"))
                    .clicked()
                {
                    act = Act::Listen;
                }
                if theme::button(ui, icon::PREV, t!("Eerder", "Earlier")).on_hover_text(tf!("{} eerder (Shift+←)", "{} earlier (Shift+←)", step_name)).clicked() {
                    act = Act::Earlier;
                }
                if theme::button(ui, icon::NEXT, t!("Later", "Later")).on_hover_text(tf!("{} later (Shift+→)", "{} later (Shift+→)", step_name)).clicked() {
                    act = Act::Later;
                }
                if theme::button(ui, icon::DELETE, t!("Weghalen", "Remove"))
                    .on_hover_text(t!("Deze druk weg: het stukje ervoor klinkt dan door (Delete)", "Removes this press; the slice before it then plays on (Delete)"))
                    .clicked()
                {
                    act = Act::Remove;
                }
                if theme::button(ui, icon::RECORD, t!("Opnieuw vanaf hier", "Record again from here"))
                    .on_hover_text(t!(
                        "Speel vanaf deze druk opnieuw in. Het liedje begint een paar tellen ervoor;\nwat na je stop nog kwam, blijft staan.",
                        "Play again from this press. The song starts a few beats before it;\nwhat came after you stop stays as it was."
                    ))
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
            (Act::Punch, Some(i)) => self.take_record_from(From::Press(i), now),
            (Act::Join, _) => self.take_join(true, now),
            (Act::Split, _) => self.take_join(false, now),
            _ => {}
        }
    }

    /// Tijdlijn van de opname: elk gekleurd blok is het stukje dat een druk laat klinken, met per drum een rij
    /// slagen eronder. Klik = kiezen en horen; slepen = verplaatsen (alleen bij Verbeteren).
    fn take_timeline(&mut self, ui: &mut egui::Ui, presses: &[Press], looks: &[(Rgb, Vec<LightFx>, bool)], now: f64) {
        let Some(s) = &self.game.song else { return };
        let Some(rv) = &self.editor.take else { return };
        let (from, end) = (rv.take.from, rv.take.until().max(rv.take.from + 0.1));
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
        let (q, improve) = (rv.step, rv.improve);
        // Per drum die je speelde een rij: naam, kleur en slagen.
        let mut drums: Vec<(String, Color32, Vec<f64>)> = Vec::new();
        if let Some(h) = &self.editor.heard {
            for (k, p) in h.kit.pads.iter().enumerate() {
                let hits: Vec<f64> = h.own.iter().filter(|o| o.1 == k).map(|o| o.0).collect();
                if !hits.is_empty() {
                    drums.push((shown_name(&p.name), theme::led(p.color), hits));
                }
            }
        }
        // Alleen drums gespeeld: dan is er geen rij met pads.
        let pads_h = match (presses.is_empty() && !drums.is_empty(), hands) {
            (true, _) => 0.0,
            (_, 1) => 44.0,
            (_, n) => 34.0 * n.min(4) as f32,
        };
        let drums_h = DRUM_ROW * drums.len().min(8) as f32 + if drums.is_empty() { 0.0 } else { 6.0 };
        let gutter = if drums.is_empty() && hands == 1 { 0.0 } else { 72.0 };
        let w = ui.available_width();
        let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, 48.0 + pads_h + drums_h), if improve { Sense::click_and_drag() } else { Sense::click() });
        let mut inner = rect.shrink2(Vec2::new(12.0, 12.0));
        inner.min.x += gutter;
        let x_of = |t: f64| inner.left() + ((t - v0) / (v1 - v0)) as f32 * inner.width();
        let t_of = |x: f32| v0 + ((x - inner.left()) / inner.width()) as f64 * (v1 - v0);
        let p = ui.painter_at(rect);
        p.rect_filled(rect, CornerRadius::same(theme::CARD_RADIUS), theme::RAISED());
        let lane = Rect::from_min_max(Pos2::new(inner.left(), inner.top() + 14.0), Pos2::new(inner.right(), inner.bottom() - 10.0 - drums_h));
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
                p.line_segment([Pos2::new(x_of(b), lane.bottom() + drums_h), Pos2::new(x_of(b), lane.bottom() + drums_h + 4.0)], Stroke::new(1.0, theme::line(0.25)));
            }
        }
        // Elke hand heeft zijn eigen rij.
        let row_h = lane.height() / hands as f32;
        let row = |nr: u8| Rect::from_min_size(Pos2::new(lane.left(), lane.top() + nr as f32 * row_h), Vec2::new(lane.width(), row_h - if hands > 1 { 4.0 } else { 0.0 }));
        let label = |y: f32, text: String| {
            let job = egui::text::LayoutJob::simple_singleline(text, FontId::proportional(11.0), theme::MUTED());
            let wrap = egui::text::TextWrapping::truncate_at_width(gutter - 4.0);
            let g = p.layout_job(egui::text::LayoutJob { wrap, ..job });
            p.galley(Pos2::new(rect.left() + 12.0, y - g.size().y / 2.0), g, theme::MUTED());
        };
        if gutter > 0.0 && pads_h > 0.0 {
            for nr in 0..hands as u8 {
                let r = row(nr);
                label(r.center().y, if hands > 1 { format!("Hand {}", nr + 1) } else { "Pads".to_string() });
                p.rect_filled(r, 3.0, theme::line(0.05));
            }
        }
        for (i, (name, color, hits)) in drums.iter().take(8).enumerate() {
            let y = lane.bottom() + 6.0 + DRUM_ROW * (i as f32 + 0.5);
            label(y, name.clone());
            p.line_segment([Pos2::new(inner.left(), y), Pos2::new(inner.right(), y)], Stroke::new(1.0, theme::line(0.08)));
            for t in hits.iter().filter(|t| **t >= v0 && **t <= v1) {
                p.rect_filled(Rect::from_center_size(Pos2::new(x_of(*t), y), Vec2::new(4.0, DRUM_ROW - 6.0)), 2.0, *color);
            }
        }
        let p = ui.painter_at(Rect::from_min_max(Pos2::new(inner.left() - 4.0, rect.top()), Pos2::new(inner.right() + 4.0, rect.bottom())));
        for (k, pr) in presses.iter().enumerate() {
            let next = rv.take.segment(k).map_or(rv.take.end, |s| s.1);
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
                let name = pad_view::pad_name(pr.2);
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
            p.text(Pos2::new(x + 4.0, inner.top()), Align2::LEFT_TOP, format!("{} → {}", pad_view::pad_name(presses[k].2), fmt_precise(tq)), FontId::proportional(10.5), theme::ACCENT());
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
            && improve
            && (near(h).is_some() || drag.is_some())
        {
            ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
        }
        resp.clone().on_hover_text(if improve {
            t!(
                "Klik = druk kiezen en horen · sleep een streep = druk verplaatsen\nScrollen = verschuiven · Ctrl+scrollen = inzoomen",
                "Click = select and hear a press · drag a line = move the press\nScroll = move along · Ctrl+scroll = zoom in"
            )
        } else {
            t!("Klik = vanaf hier luisteren\nScrollen = verschuiven · Ctrl+scrollen = inzoomen", "Click = listen from here\nScroll = move along · Ctrl+scroll = zoom in")
        });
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
            match near(pos).filter(|_| improve) {
                Some(k) => select = Some(k),
                None => {
                    set_cursor = Some(t);
                    // In de rij van een hand: de druk van die hand die daar klinkt.
                    let nr = (0..hands as u8).find(|nr| hands > 1 && row(*nr).y_range().contains(pos.y));
                    if improve {
                        select = rv.take.at_time(t).map(|i| rv.take.chord(i).find(|&k| Some(presses[k].3.nr) == nr).unwrap_or(i));
                    }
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
        // Zonder Verbeteren luister je vanaf waar je klikt.
        if let Some(t) = set_cursor.filter(|_| !improve) {
            self.take_play_range(t, end, now);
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
            egui::ScrollArea::vertical().id_salt("take_list").auto_shrink([false, true]).max_height(260.0).show(ui, |ui| {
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
                        (t!("samen met vorige", "with previous").to_string(), theme::ACCENT())
                    } else if close {
                        (tf!("{:.2} s na vorige", "{:.2} s after previous", p.0 - presses[k - 1].0), theme::ACCENT())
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
            });
        });
        if let Some(k) = pick {
            self.take_select(k, true, now);
        }
    }
}
