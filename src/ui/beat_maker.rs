//! Zelf een beat maken in Samples. De Launchpad is het raster: elke drum krijgt twee rijen, de bovenste
//! is tel 1 en 2, de onderste tel 3 en 4. Ernaast staat dezelfde maat als één lange rij. De beat is een
//! gewone pad op het bord: alles bewaart zichzelf, ongedaan maken werkt per vakje, en de beat waar je mee
//! begon blijft zoals hij was.

use super::App;
use super::deck;
use super::pad_view::{self, PadOptions};
use super::samples::Ringing;
use super::theme::{self, icon};
use crate::device::{Frame, Pad, PadEvent, Rgb};
use crate::mix::{Grid, Source};
use crate::samples::beat::MAX_BARS;
use crate::samples::rhythm::STEPS;
use crate::samples::{Beat, Cat, PadMode, SamplePad, from_bottom};
use crate::song::parts::Part;
use eframe::egui::{self, Align2, CornerRadius, CursorIcon, FontId, Key, Rect, Sense, Stroke, StrokeKind, Vec2, pos2};
use std::time::Instant;

/// Breedte van de namen naast de Launchpad, net als bij Samples.
const NAMES_W: f32 = 92.0;
/// Kleur van een beat die je zelf maakte.
const OWN: Rgb = Rgb::new(90, 130, 255);

/// Van onder naar boven, in de volgorde van `DrumKind`.
const LANES: [Cat; 4] = [Cat::Kick, Cat::Snare, Cat::HiHat, Cat::Perc];

pub(super) struct Maker {
    pub pad: Pad,
    /// Welke maat je ziet.
    page: usize,
    /// Net gemaakt van deze pad; zonder wijziging verdwijnt de kopie weer.
    from: Option<Pad>,
    /// Tijdens slepen: vakjes aan- of juist uitzetten.
    paint: Option<bool>,
}

/// Welk vakje hoort bij deze pad: (soort, zestiende in de maat).
fn step_at(p: Pad) -> Option<(usize, usize)> {
    let (x, y) = p.is_grid().then(|| (usize::from(p.x) - 1, usize::from(p.y) - 1))?;
    Some((y / 2, x + if y % 2 == 1 { 0 } else { 8 }))
}

fn pad_of(lane: usize, step: usize) -> Pad {
    from_bottom((step % 8) as u8, (lane * 2 + usize::from(step < 8)) as u8)
}

/// Hoeveel hele maten er in dit stuk gaan, als het precies past.
fn whole_bars(g: &Grid, (a, b): (f64, f64)) -> Option<usize> {
    let bars = (g.beat(b) - g.beat(a)) / 4.0;
    let n = bars.round();
    ((bars - n).abs() < 0.03 && n >= 1.0 && n <= MAX_BARS as f64).then_some(n as usize)
}

impl Ringing {
    /// Waar in het rondje hij nu is (0..1).
    fn turn(&self) -> f64 {
        let now = Instant::now();
        if now < self.from { 0.0 } else { (now.duration_since(self.from).as_secs_f64() / self.secs.max(0.01)).fract() }
    }
}

impl App {
    /// De beat op deze pad bewerken. Een beat uit het liedje krijgt eerst een eigen kopie.
    pub(super) fn maker_open(&mut self, pad: Pad) {
        let Some(i) = self.samples.board.at(pad) else { return };
        let p = self.samples.board.pads[i].clone();
        let mut at = pad;
        if p.beat.is_none() {
            let Some(info) = self.samples_kit(&p) else { return };
            let grid = match self.samples_facts().filter(|_| self.samples.is_from_song(&p)) {
                Some(f) => f.grid.clone(),
                None => p.source.song_key().and_then(Grid::of_song),
            };
            let Some(bars) = grid.and_then(|g| whole_bars(&g, (p.start, p.end))) else {
                self.toast_info(tf!(
                    "Een beat maak je van 1 tot {MAX_BARS} hele maten. Trek de randen van dit stuk op de maat",
                    "A beat is made from 1 to {MAX_BARS} whole bars. Drag the edges of this piece onto the beat"
                ));
                return;
            };
            let Some(spot) = self.samples.board.free_for(Cat::Beat) else {
                self.toast_info(t!("Alle pads zijn bezet. Haal er eerst een leeg", "All pads are taken. Clear one first"));
                return;
            };
            // Bewaard in het Nederlands; `SamplePad::shown` zet hem om.
            let name = |n: usize| format!("Mijn beat {n}");
            let n = (1..).find(|n| self.samples.board.pads.iter().all(|q| q.name != name(*n))).unwrap_or(1);
            let beat = Beat::of(&info, (p.start, p.end), bars);
            self.samples.board.put(SamplePad {
                pad: spot,
                name: name(n),
                color: OWN,
                mode: PadMode::Loop,
                cat: Some(Cat::Beat),
                times: Vec::new(),
                set: 0,
                pitch: 0.0,
                reverse: false,
                beat: Some(beat),
                ..p
            });
            at = spot;
        }
        self.samples_play(false);
        (self.samples.sel, self.samples.one) = (None, None);
        self.samples.maker = Some(Maker { pad: at, page: 0, from: (at != pad).then_some(pad), paint: None });
        // Meteen horen wat je hebt. Speelt de beat waar hij vandaan komt, dan neemt deze het over.
        if !self.maker_plays() {
            self.samples.begin = vec![at];
        }
    }

    pub(super) fn maker_close(&mut self) {
        let Some(m) = self.samples.maker.take() else { return };
        let Some(i) = self.samples.board.at(m.pad) else { return };
        if m.from.is_some() && self.samples.board.pads[i].beat.as_ref().is_some_and(Beat::as_in_song) {
            self.samples_remove(m.pad);
            self.samples.sel = m.from;
            return;
        }
        self.samples.sel = Some(m.pad);
        if m.from.is_some() {
            self.toast_good(tf!("{} ligt op je Launchpad", "{} is on your Launchpad", self.samples.board.pads[i].shown()));
        }
    }

    fn maker_beat(&self) -> Option<&Beat> {
        let m = self.samples.maker.as_ref()?;
        self.samples.board.pads[self.samples.board.at(m.pad)?].beat.as_ref()
    }

    fn maker_plays(&self) -> bool {
        self.samples.maker.as_ref().is_some_and(|m| self.samples.begin.contains(&m.pad) || self.samples.ringing.get(&m.pad).is_some_and(|r| r.looped))
    }

    /// Iets aan de beat veranderen; is hij uit elkaar gehaald, dan gaan zijn delen mee.
    fn maker_edit(&mut self, change: impl FnOnce(&mut Beat)) {
        let Some(i) = self.samples.maker.as_ref().and_then(|m| self.samples.board.at(m.pad)) else { return };
        let Some(b) = &mut self.samples.board.pads[i].beat else { return };
        let old = b.clone();
        change(b);
        if *b != old {
            self.samples.board.follow_beat(i);
        }
    }

    /// Een vakje van de maat die je ziet aan- of uitzetten. Staat de beat stil, dan hoor je de klap even.
    fn maker_set(&mut self, lane: usize, step: usize, on: bool) {
        let Some(page) = self.samples.maker.as_ref().map(|m| m.page) else { return };
        let step = page * STEPS + step;
        if self.maker_beat().is_none_or(|b| b.on(lane, step) == on) {
            return;
        }
        self.maker_edit(|b| b.set(lane, step, on));
        if on && !self.maker_plays() {
            self.maker_listen(lane, Some(step));
        }
    }

    /// Eén klap laten horen: die van dit vakje, of anders de gewone van deze soort.
    fn maker_listen(&mut self, lane: usize, step: Option<usize>) {
        let hit = self.maker_beat().and_then(|b| step.and_then(|s| b.lanes[lane].steps.get(s)?.hits.first().copied()).or(b.lanes[lane].voice));
        let from = self.samples.maker.as_ref().and_then(|m| self.samples.board.at(m.pad)).map(|i| self.samples.board.pads[i].source.clone());
        if let (Some(h), Some(mut source)) = (hit, from) {
            source.set_parts(&[Part::KIT[lane]]);
            self.samples.hear = Some(SamplePad { source, start: h.start, end: h.end, ..SamplePad::blank() });
        }
    }

    fn maker_play(&mut self) {
        let Some(pad) = self.samples.maker.as_ref().map(|m| m.pad) else { return };
        if self.maker_plays() {
            self.samples.begin.clear();
            self.samples_stop(pad, 0.02);
        } else {
            self.samples.begin = vec![pad];
        }
    }

    fn maker_turn(&mut self, by: isize) {
        let bars = self.maker_beat().map_or(1, Beat::bars);
        if let Some(m) = &mut self.samples.maker {
            m.page = m.page.saturating_add_signed(by).min(bars - 1);
        }
    }

    // ---------- Launchpad ----------

    pub(super) fn maker_event(&mut self, ev: PadEvent) {
        if let Some(i @ 0..=6) = ev.pad.right_index() {
            return self.perform_button(i as usize, ev.pressed);
        }
        if !ev.pressed {
            return;
        }
        if let Some((lane, step)) = step_at(ev.pad) {
            let page = self.samples.maker.as_ref().map_or(0, |m| m.page);
            let on = self.maker_beat().is_some_and(|b| b.on(lane, page * STEPS + step));
            return self.maker_set(lane, step, !on);
        }
        match (ev.pad.top_index(), ev.pad.right_index()) {
            (Some(2), _) => self.maker_turn(-1),
            (Some(3), _) => self.maker_turn(1),
            (Some(6), _) => self.maker_close(),
            (Some(7), _) => self.maker_play(),
            (_, Some(7)) => self.samples_silence(),
            _ => {}
        }
    }

    pub(super) fn maker_key(&mut self, key: Key) -> bool {
        match key {
            Key::Space => self.maker_play(),
            Key::Escape => self.maker_close(),
            Key::ArrowLeft => self.maker_turn(-1),
            Key::ArrowRight => self.maker_turn(1),
            _ => return false,
        }
        true
    }

    /// De zestiende die nu klinkt, als de beat speelt.
    fn maker_now(&self) -> Option<usize> {
        let r = self.samples.ringing.get(&self.samples.maker.as_ref()?.pad).filter(|r| r.looped)?;
        Some((r.turn() * self.maker_beat()?.steps() as f64) as usize)
    }

    pub(super) fn maker_frame(&self) -> Frame {
        let mut f = Frame::default();
        let (Some(m), Some(b)) = (&self.samples.maker, self.maker_beat()) else { return f };
        let now = self.maker_now();
        for (lane, cat) in LANES.into_iter().enumerate() {
            for step in 0..STEPS {
                let at = m.page * STEPS + step;
                f.set(pad_of(lane, step), light(cat.color(), b.on(lane, at), b.lanes[lane].voice.is_some(), step % 4 == 0, now == Some(at)));
            }
        }
        if b.bars() > 1 {
            f.set(Pad::top(2), Rgb::WHITE.scale(if m.page > 0 { 0.5 } else { 0.05 }));
            f.set(Pad::top(3), Rgb::WHITE.scale(if m.page + 1 < b.bars() { 0.5 } else { 0.05 }));
        }
        f.set(Pad::top(6), Rgb::WHITE.scale(0.5));
        f.set(Pad::top(7), Rgb::new(40, 220, 110).scale(if self.maker_plays() { 1.0 } else { 0.2 }));
        self.perform_column(&mut f, 7);
        if !self.samples.ringing.is_empty() {
            f.set(Pad::right(7), Rgb::new(255, 60, 60).scale(0.6));
        }
        f
    }

    // ---------- scherm ----------

    pub(super) fn maker_screen(&mut self, ui: &mut egui::Ui) {
        let Some((pad, page)) = self.samples.maker.as_ref().map(|m| (m.pad, m.page)) else { return };
        let Some(i) = self.samples.board.at(pad) else { return };
        let p = &self.samples.board.pads[i];
        let Some(b) = &p.beat else { return };
        let (name, bars, same, empty) = (p.shown(), b.bars(), b.as_in_song(), (0..4).all(|k| !b.sounds(k)));
        let bpm = match &p.source {
            Source::Song { path, .. } => self.deck.known(path).and_then(|f| f.grid.as_ref().map(|g| format!("{:.0} BPM", g.bpm))),
            Source::File { .. } => None,
        };
        let mut done = false;
        theme::toolbar(ui, &name, &bpm.unwrap_or_default(), |ui| {
            done = theme::header_button(ui, icon::CHECK, t!("Klaar", "Done"))
                .on_hover_text(t!("Terug naar je pads (Esc). Je beat is al bewaard", "Back to your pads (Esc). Your beat is already saved"))
                .clicked();
            let (undo, redo) = (!self.samples.back.is_empty(), !self.samples.forward.is_empty());
            if ui.add_enabled_ui(redo, |ui| theme::icon_button_sized(ui, icon::REDO, t!("Opnieuw (Ctrl+Y)", "Redo (Ctrl+Y)"), theme::CONTROL_H, false)).inner.clicked() {
                self.samples_undo(true);
            }
            if ui.add_enabled_ui(undo, |ui| theme::icon_button_sized(ui, icon::UNDO, t!("Ongedaan maken (Ctrl+Z)", "Undo (Ctrl+Z)"), theme::CONTROL_H, false)).inner.clicked() {
                self.samples_undo(false);
            }
        });
        ui.add_space(10.0);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            let plays = self.maker_plays();
            if deck::play_button_sized(ui, plays, if plays { t!("Stop (spatie)", "Stop (space)") } else { t!("Afspelen (spatie)", "Play (space)") }, 40.0) {
                self.maker_play();
            }
            if bars > 1 {
                ui.add_space(8.0);
                ui.label(theme::small_label(t!("Maat", "Bar")));
                for k in 0..bars {
                    if theme::pill(ui, &(k + 1).to_string(), k == page).clicked()
                        && let Some(m) = &mut self.samples.maker
                    {
                        m.page = k;
                    }
                }
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.add_enabled_ui(!empty, |ui| theme::button(ui, icon::CLOSE, t!("Alles uit", "All off"))).inner.clicked() {
                    self.maker_edit(Beat::clear);
                }
                if ui.add_enabled_ui(!same, |ui| theme::button(ui, icon::MUSIC, t!("Zoals in het liedje", "As in the song"))).inner.clicked() {
                    self.maker_edit(Beat::restore);
                }
            });
        });
        ui.add_space(10.0);
        let room = (ui.available_height() - 34.0).max(180.0);
        let size = room.min(ui.available_width() * 0.46).min(620.0);
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 10.0;
            let (device, over) = self.maker_launchpad(ui, size);
            let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), size), Sense::hover());
            self.maker_grid(ui, rect, device, over);
        });
        ui.add_space(8.0);
        ui.add(
            egui::Label::new(theme::small_label(t!(
                "Druk op een vakje: aan of uit. Op de Launchpad heeft elke drum twee rijen: boven tel 1 en 2, onder tel 3 en 4. User = afspelen, Keys = klaar.",
                "Press a box to turn it on or off. On the Launchpad every drum has two rows: beats 1 and 2 on top, 3 and 4 below. User = play, Keys = done."
            )))
            .truncate(),
        );
        if done {
            self.maker_close();
        }
    }

    fn maker_launchpad(&mut self, ui: &mut egui::Ui, size: f32) -> (Rect, Option<(usize, usize)>) {
        let frame = self.device_frame.clone();
        // Op de eerste pad van elke tel staat welke tel het is.
        let beat = |p: Pad| step_at(p).filter(|(_, s)| s % 4 == 0).map(|(_, s)| (s / 4 + 1).to_string());
        let opts = PadOptions { pad_text: Some(&beat), ..Default::default() };
        let r = pad_view::launchpad(ui, &frame, size, &mut self.samples.pads, &opts);
        for p in &r.pressed {
            self.maker_event(PadEvent { pad: *p, pressed: true, velocity: 110 });
        }
        for p in &r.released {
            self.maker_event(PadEvent { pad: *p, pressed: false, velocity: 0 });
        }
        (r.response.map_or(Rect::NOTHING, |r| r.rect), r.hovered.and_then(step_at))
    }

    fn maker_grid(&mut self, ui: &mut egui::Ui, all: Rect, device: Rect, over: Option<(usize, usize)>) {
        let (Some(b), Some(page)) = (self.maker_beat().cloned(), self.samples.maker.as_ref().map(|m| m.page)) else { return };
        // Elke soort even hoog als zijn twee rijen op de Launchpad ernaast.
        let y = |row: u8| pad_view::pad_center(device, from_bottom(0, row)).y;
        let h = (y(0) - y(7)) / 7.0;
        let left = all.left() + NAMES_W;
        // Tussen de tellen een kiertje, zodat je ze ziet.
        const GAP: f32 = 8.0;
        let w = ((all.right() - left - 3.0 * GAP) / STEPS as f32).max(6.0);
        let cell = |lane: usize, step: usize| {
            let x = left + step as f32 * w + (step / 4) as f32 * GAP;
            Rect::from_min_max(pos2(x + 1.5, y(lane as u8 * 2 + 1) - h * 0.38), pos2(x + w - 1.5, y(lane as u8 * 2) + h * 0.38))
        };
        let area = Rect::from_min_max(pos2(left, cell(3, 0).top()), pos2(all.right(), cell(0, 0).bottom()));
        let resp = ui.interact(area, ui.scope_id().with("beat_steps"), Sense::click_and_drag());
        let at = |p: egui::Pos2| (0..4).flat_map(|l| (0..STEPS).map(move |s| (l, s))).find(|(l, s)| cell(*l, *s).expand2(Vec2::new(1.5, 0.0)).contains(p));
        let hover = resp.hover_pos().and_then(at).filter(|(l, _)| b.lanes[*l].voice.is_some());
        if hover.is_some() {
            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        }
        let now = self.maker_now();
        let p = ui.painter_at(all.expand2(Vec2::new(0.0, 24.0)));
        for beat in 0..4 {
            p.text(pos2(cell(3, beat * 4).left() + 2.0, area.top() - 6.0), Align2::LEFT_BOTTOM, tf!("tel {}", "beat {}", beat + 1), FontId::proportional(10.5), theme::FAINT());
        }
        for (lane, cat) in LANES.into_iter().enumerate() {
            let there = b.lanes[lane].voice.is_some();
            let row = cell(lane, 0);
            let names = Rect::from_min_max(pos2(all.left(), row.top()), pos2(left - 6.0, row.bottom()));
            self.maker_name(ui, lane, cat, there, names);
            for step in 0..STEPS {
                let (r, i) = (cell(lane, step), page * STEPS + step);
                let (on, own, playing) = (b.on(lane, i), !b.lanes[lane].steps[i].hits.is_empty(), there && now == Some(i));
                let round = CornerRadius::same(4);
                let led = theme::led(cat.color());
                let fill = match (on, playing) {
                    (true, true) => led.lerp_to_gamma(egui::Color32::WHITE, 0.55),
                    (true, false) => led,
                    (false, true) => theme::BORDER_STRONG(),
                    (false, false) if there => theme::RAISED(),
                    _ => theme::PANEL(),
                };
                p.rect_filled(r, round, fill);
                if own && !on {
                    // Hier klinkt in het liedje wel iets.
                    p.rect_stroke(r, round, Stroke::new(1.0, led.gamma_multiply(0.45)), StrokeKind::Inside);
                }
                if there && (hover == Some((lane, step)) || over == Some((lane, step))) {
                    p.rect_stroke(r, round, Stroke::new(1.5, theme::TEXT()), StrokeKind::Inside);
                }
            }
        }
        // Drukken zet om; doorslepen doet met de volgende vakjes hetzelfde.
        let down = resp.is_pointer_button_down_on() && ui.input(|i| i.pointer.primary_down());
        let click = ui.input(|i| i.pointer.primary_pressed().then(|| i.pointer.interact_pos()).flatten()).filter(|_| resp.contains_pointer()).and_then(at);
        let was = |(l, s): (usize, usize)| b.on(l, page * STEPS + s);
        if let Some(m) = &mut self.samples.maker {
            match click {
                Some(c) => m.paint = Some(!was(c)),
                None if !down => m.paint = None,
                None => {}
            }
        }
        let paint = self.samples.maker.as_ref().and_then(|m| m.paint);
        if let Some(on) = paint {
            // Ook wat er sinds het vorige beeld tussen lag: wie snel sleept slaat anders vakjes over.
            let drag = resp.interact_pointer_pos().filter(|_| down && click.is_none()).map(|q| (q - ui.input(|i| i.pointer.delta()), q));
            let mut cells: Vec<_> = click.into_iter().chain(drag.into_iter().flat_map(|(a, b)| between(a, b, w * 0.4)).filter_map(at)).collect();
            cells.dedup();
            for (l, s) in cells {
                self.maker_set(l, s, on);
            }
        }
        if now.is_some() {
            ui.ctx().request_repaint();
        }
    }

    /// De naam van een drum is ook de knop om hem even te horen.
    fn maker_name(&mut self, ui: &egui::Ui, lane: usize, cat: Cat, there: bool, r: Rect) {
        let resp = ui.interact(r, ui.scope_id().with(("beat_lane", lane)), Sense::click());
        let p = ui.painter();
        if there && resp.hovered() {
            p.rect_filled(r, CornerRadius::same(5), theme::HOVER());
        }
        p.circle_filled(pos2(r.left() + 10.0, r.center().y), 4.0, theme::led(cat.color()).gamma_multiply(if there { 1.0 } else { 0.3 }));
        p.text(pos2(r.left() + 20.0, r.center().y), Align2::LEFT_CENTER, cat.name(), FontId::proportional(12.0), if there { theme::TEXT() } else { theme::FAINT() });
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, there, cat.name()));
        if resp.on_hover_text(if there { t!("Klik om hem te horen", "Click to hear it") } else { t!("Deze drum klinkt niet in dit liedje", "This drum isn't in this song") }).clicked() && there {
            self.maker_listen(lane, None);
        }
    }
}

/// Het lampje van een vakje.
fn light(c: Rgb, on: bool, there: bool, beat: bool, now: bool) -> Rgb {
    match (on, now) {
        (true, true) => c.lerp(Rgb::WHITE, 0.7),
        (true, false) => c,
        (false, true) if there => Rgb::WHITE.scale(0.18),
        // Heel zacht, zodat je ziet welke rijen bij elkaar horen en waar een tel begint.
        (false, false) if there => c.scale(if beat { 0.13 } else { 0.05 }),
        _ => Rgb::default(),
    }
}

/// Punten van `a` naar `b`, nooit verder dan `step` uit elkaar.
fn between(a: egui::Pos2, b: egui::Pos2, step: f32) -> impl Iterator<Item = egui::Pos2> {
    let n = ((b - a).length() / step.max(1.0)).ceil().clamp(1.0, 4000.0) as usize;
    (0..=n).map(move |i| a.lerp(b, i as f32 / n as f32))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::analysis::stems::DrumKind;
    use std::collections::HashSet;

    #[test]
    fn every_box_has_one_pad_and_every_pad_one_box() {
        let all: HashSet<Pad> = (0..4).flat_map(|l| (0..STEPS).map(move |s| pad_of(l, s))).collect();
        assert_eq!(all.len(), 64);
        for l in 0..4 {
            for s in 0..STEPS {
                assert_eq!(step_at(pad_of(l, s)), Some((l, s)));
            }
        }
        // Kick onderop, en je leest van links naar rechts, eerst de bovenste rij.
        assert_eq!((pad_of(0, 0), pad_of(0, 7), pad_of(0, 8), pad_of(0, 15)), (from_bottom(0, 1), from_bottom(7, 1), from_bottom(0, 0), from_bottom(7, 0)));
        assert_eq!(pad_of(3, 0), from_bottom(0, 7));
        assert_eq!((step_at(Pad::top(0)), step_at(Pad::right(3))), (None, None));
    }

    #[test]
    fn the_rows_are_the_drums_in_order() {
        for (k, c) in LANES.into_iter().enumerate() {
            assert_eq!(c.kind().map(DrumKind::index), Some(k));
        }
    }

    #[test]
    fn a_fast_drag_skips_nothing() {
        let p: Vec<_> = between(pos2(10.0, 5.0), pos2(210.0, 5.0), 9.0).collect();
        assert_eq!((p[0], p[p.len() - 1]), (pos2(10.0, 5.0), pos2(210.0, 5.0)));
        assert!(p.windows(2).all(|w| w[1].x - w[0].x <= 9.0));
        assert_eq!(between(pos2(3.0, 3.0), pos2(3.0, 3.0), 9.0).count(), 2);
    }

    #[test]
    fn only_whole_bars_become_a_beat() {
        let g = Grid::fixed(120.0, 0.25);
        assert_eq!(whole_bars(&g, (0.25, 2.25)), Some(1));
        assert_eq!(whole_bars(&g, (4.25, 12.25)), Some(4));
        assert_eq!(whole_bars(&g, (0.25, 1.75)), None);
        assert_eq!(whole_bars(&g, (0.25, 0.25 + 34.0)), None, "te lang");
    }

    #[test]
    fn you_can_tell_the_boxes_apart_on_the_pads() {
        let c = Cat::Kick.color();
        let sum = |c: Rgb| u32::from(c.r) + u32::from(c.g) + u32::from(c.b);
        let [on, beat, off, gone] = [light(c, true, true, false, false), light(c, false, true, true, false), light(c, false, true, false, false), light(c, false, false, true, false)].map(sum);
        assert!(on > beat * 5 && beat > off * 2 && off > 0 && gone == 0, "{on} {beat} {off} {gone}");
        assert!(sum(light(c, true, true, false, true)) > on, "wat nu klinkt springt eruit");
    }
}
