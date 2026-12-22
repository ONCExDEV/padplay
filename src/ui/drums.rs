//! Studio › Drums: de kick, snare en hi-hat van het liedje zelf spelen, op de pads die je kiest.
//! Boven het liedje met het deel dat speelt, links de Launchpad, rechts per drum een rij met slagen.

use super::App;
use super::pad_view::{self, PadOptions};
use super::studio::REC_LIGHT;
use super::take::{fmt_precise, overview};
use super::theme::{self, icon};
use crate::analysis::stems::{DrumHit, DrumKind};
use crate::audio::engine::{Due, OWNER_KIT, PlayOpts};
use crate::device::{Frame, Pad, Rgb};
use crate::download::{self, Extra};
use crate::game::drumrun::{DrumRun, Hit};
use crate::game::{self, KIT_AHEAD};
use crate::song::kit::{Kit, KitSource, Zone};
use crate::song::map::{self, MIN_PART};
use crate::util::fmt_time;
use eframe::egui::{self, Align2, CornerRadius, CursorIcon, FontId, Pos2, Rect, RichText, Sense, Stroke, StrokeKind, Vec2};
use std::time::{Duration, Instant};

/// Zoveel seconden laten de rijen zien.
const VIEW: f64 = 8.0;
const ROW: f32 = 34.0;
const LABEL: f32 = 132.0;
/// Zo lang van tevoren licht een drumpad op.
const APPROACH: f64 = 0.6;

/// Toestand van het onderdeel Drums.
pub struct DrumsState {
    pub run: Option<DrumRun>,
    /// Waar afspelen begint.
    cursor: f64,
    /// Wat de rijen laten zien: (begin, lengte).
    view: Option<(f64, f64)>,
    /// Slepen over de golfvorm: hier begonnen.
    drag: Option<f64>,
    /// De volgende pad die je aanwijst, wordt de plek van deze drum.
    placing: Option<usize>,
    /// Welke drums je straks zelf speelt (beginscherm).
    pick: [bool; 3],
    /// Na het splitsen: deze drums klaarzetten.
    pub want: Option<Vec<DrumKind>>,
    /// Geluid en licht van de gekozen drum tonen.
    details: bool,
    last_beat: Option<i64>,
    /// Stukjes van de cover die al opgelicht zijn.
    lit: usize,
}

impl Default for DrumsState {
    fn default() -> Self {
        Self { run: None, cursor: 0.0, view: None, drag: None, placing: None, pick: [true; 3], want: None, details: false, last_beat: None, lit: 0 }
    }
}

/// Een stuk dat je aanwijst, op hele maten. Korter dan een halve maat = niets gekozen.
fn whole_bars(a: &crate::analysis::Analysis, x: f64, y: f64) -> Option<(f64, f64)> {
    let near = |t: f64| a.bars.iter().copied().chain([a.duration]).min_by(|p, q| (p - t).abs().total_cmp(&(q - t).abs())).unwrap_or(t);
    let (from, to) = (near(x.min(y)), near(x.max(y)));
    (to - from >= MIN_PART).then_some((from, to))
}

impl App {
    /// Wordt er in de Studio opgenomen (pads of drums)?
    pub(super) fn studio_recording(&self) -> bool {
        self.editor.rec.is_some() || self.editor.drums.run.as_ref().is_some_and(|r| r.recording)
    }

    /// Alles wat in de Studio loopt netjes stoppen.
    pub(super) fn studio_stop(&mut self, now: f64) {
        if self.editor.rec.is_some() {
            self.stop_recording(now);
        }
        self.drums_stop(now);
    }

    // ---------- welk deel speelt ----------

    /// Keuze welk deel van het liedje deze cover speelt.
    pub(super) fn part_menu(&mut self, ui: &mut egui::Ui) {
        let Some(s) = &self.game.song else { return };
        let a = &s.analysis;
        let spans: Vec<(String, (f64, f64))> =
            a.sections.iter().map(|x| (x.name.clone(), (a.bars.get(x.start_bar).copied().unwrap_or(0.0), a.bar_end(x.end_bar.saturating_sub(1))))).filter(|x| x.1.1 - x.1.0 >= MIN_PART).collect();
        let now = s.map.part;
        let same = |p: (f64, f64)| now.is_some_and(|n| (n.0 - p.0).abs() < 0.01 && (n.1 - p.1).abs() < 0.01);
        let time = |p: (f64, f64)| format!("{} – {}", fmt_time(p.0), fmt_time(p.1));
        let text = match now {
            None => "Hele liedje".to_string(),
            Some(p) => spans.iter().find(|x| same(x.1)).map_or_else(|| time(p), |x| format!("{} · {}", x.0, fmt_time(x.1.0))),
        };
        let mut pick: Option<Option<(f64, f64)>> = None;
        let r = egui::ComboBox::from_id_salt("cover_part").width(150.0).height(320.0).selected_text(text).show_ui(ui, |ui| {
            if ui.selectable_label(now.is_none(), "Hele liedje").clicked() {
                pick = Some(None);
            }
            for (name, span) in &spans {
                if ui.selectable_label(same(*span), format!("{name} · {}", time(*span))).clicked() {
                    pick = Some(Some(*span));
                }
            }
        });
        r.response.on_hover_text("Welk deel van het liedje deze cover speelt, ook op het Podium en in een video.\nBij Drums sleep je over de golfvorm voor een eigen stuk.");
        if let Some(p) = pick {
            self.set_part(p);
        }
    }

    fn set_part(&mut self, part: Option<(f64, f64)>) {
        let now = self.now();
        self.drums_stop(now);
        let Some(s) = &mut self.game.song else { return };
        if s.map.part == part {
            return;
        }
        s.map.part = part;
        self.editor.drums.cursor = part.map_or(0.0, |p| p.0);
        self.editor.drums.view = None;
        self.save_map();
        self.game.reset();
    }

    // ---------- drums klaarzetten ----------

    /// Deze drums van het liedje zelf gaan spelen. Is het liedje nog niet gesplitst, dan eerst dat.
    fn own_drums(&mut self, kinds: Vec<DrumKind>) {
        let Some(s) = &self.game.song else { return };
        if s.stems.is_none() {
            self.editor.drums.want = Some(kinds);
            self.start_separation(None, true);
            return;
        }
        self.install_own_drums(&kinds);
    }

    /// De drums neerleggen, zo laag en ver naar rechts mogelijk; daarna sleep je ze waar je wilt.
    pub(super) fn install_own_drums(&mut self, kinds: &[DrumKind]) {
        let Some(s) = &mut self.game.song else { return };
        let Some(found) = s.stems.as_ref().map(|x| x.hits.clone()) else { return };
        s.map.set_kit(Some(Kit { zone: Zone::Free, rest: true, ..Kit::default() }));
        // Van rechts naar links gekozen, dus achterstevoren uitdelen: kick, snare, hi-hat.
        let mut spots = s.map.drum_spots(kinds.len());
        spots.sort_by_key(|p| (p.y, p.x));
        for (kind, pad) in kinds.iter().zip(spots) {
            if let Some(kit) = &mut s.map.kit {
                kit.add_drum(*kind, pad, &found, s.analysis.duration);
            }
            s.map.make_room(pad, None);
        }
        let n = s.map.kit.as_ref().map_or(0, |k| k.hits.len());
        self.editor.kit_sel = None;
        self.drums_changed();
        if n == 0 {
            self.toast_info("Geen duidelijke drums gevonden · speel ze zelf in met Drums opnemen");
        } else {
            self.toast_good("Je drums staan klaar · sleep ze naar de pads die jij wilt");
        }
    }

    /// Na een verandering aan de drumpads: geluiden, opslaan en spel.
    fn drums_changed(&mut self) {
        if let Some(s) = &mut self.game.song {
            s.samples = game::loader::load_kit_samples(&s.map, s.rate);
        }
        self.save_map();
        self.game.refresh_buffers();
        self.game.reset();
    }

    fn add_drum(&mut self, kind: DrumKind) {
        let Some(s) = &mut self.game.song else { return };
        let (found, dur) = (s.stems.as_ref().map(|x| x.hits.clone()).unwrap_or_default(), s.analysis.duration);
        let Some(pad) = s.map.drum_spots(1).first().copied() else { return };
        let k = s.map.kit.as_mut().map(|kit| kit.add_drum(kind, pad, &found, dur));
        s.map.make_room(pad, None);
        self.editor.kit_sel = k;
        self.editor.drums.placing = None;
        self.drums_changed();
    }

    fn drop_drum(&mut self, k: usize) {
        let Some(s) = &mut self.game.song else { return };
        let Some(kit) = &mut s.map.kit else { return };
        kit.remove_drum(k);
        s.map.give_back();
        self.editor.kit_sel = None;
        self.editor.drums.placing = None;
        self.drums_changed();
        self.toast_info("Drum weggehaald · Ctrl+Z maakt het ongedaan");
    }

    pub(super) fn move_drum(&mut self, k: usize, pad: Pad) {
        self.editor.drums.placing = None;
        if self.game.song.as_mut().is_some_and(|s| s.map.place_drum(k, pad)) {
            self.save_map();
            self.game.reset();
        }
    }

    /// De andere drums van het liedje erbij mengen als er iets aan je drums veranderde. Dat duurt
    /// een seconde, dus op de achtergrond.
    pub(super) fn rest_tick(&mut self) {
        if let Some(rx) = &self.rest_job
            && let Ok((key, mine, buf)) = rx.try_recv()
        {
            self.rest_job = None;
            if let Some(st) = self.game.song.as_mut().filter(|s| s.key == key).and_then(|s| s.stems.as_mut()) {
                st.with_rest = Some((mine, buf));
                self.game.refresh_buffers();
            }
        }
        let Some(s) = &self.game.song else { return };
        let (Some(mine), Some(st)) = (s.map.kit.as_ref().and_then(Kit::keeps_rest), &s.stems) else { return };
        if self.rest_job.is_some() || st.with_rest.as_ref().is_some_and(|r| r.0 == mine) {
            return;
        }
        let (tx, rx) = crossbeam_channel::bounded(1);
        let (st, key, rate, ctx) = (st.clone(), s.key.clone(), s.rate, self.ctx.clone());
        std::thread::spawn(move || {
            let buf = st.mix_rest(&mine, rate);
            let _ = tx.send((key, mine, buf));
            ctx.request_repaint();
        });
        self.rest_job = Some(rx);
    }

    // ---------- opnemen en afspelen ----------

    fn found_hits(&self) -> Vec<DrumHit> {
        self.game.song.as_ref().and_then(|s| s.stems.as_ref()).map(|x| x.hits.clone()).unwrap_or_default()
    }

    /// Gespeelde slagen in de cover zetten. Geeft hoeveel.
    pub(super) fn keep_hits(&mut self, hits: &[Hit], span: (f64, f64)) -> usize {
        if hits.is_empty() {
            return 0;
        }
        let found = self.found_hits();
        let Some(s) = &mut self.game.song else { return 0 };
        let Some(kit) = &mut s.map.kit else { return 0 };
        let n = kit.record(hits, span);
        kit.settle(&found, &s.analysis);
        self.save_map();
        n
    }

    fn drums_start(&mut self, recording: bool, now: f64) {
        let Some(s) = &self.game.song else { return };
        let span = s.map.played_span(s.analysis.duration);
        let looped = s.map.part.is_some();
        let count_in = if recording && self.cfg.rec_count_in { s.analysis.beat_period() * 4.0 } else { 0.0 };
        let begin = self.editor.drums.cursor;
        let starts: Vec<f64> = s.map.slices.iter().map(|x| x.start).collect();
        self.game.stop();
        if let Some(a) = &self.game.audio {
            a.stop_all();
        }
        self.editor.fx_engine.clear();
        let d = &mut self.editor.drums;
        let run = if recording && self.cfg.rec_start_on_pad {
            DrumRun::on_first_pad(span, looped)
        } else {
            DrumRun::new(span, if recording && looped { span.0 } else { begin }, looped, recording, now, count_in)
        };
        (d.placing, d.last_beat, d.drag) = (None, None, None);
        d.lit = starts.partition_point(|x| *x < run.ahead - 0.01);
        d.run = Some(run);
    }

    /// Stoppen; wat je speelde staat meteen in de cover.
    pub(super) fn drums_stop(&mut self, now: f64) {
        let Some(run) = self.editor.drums.run.take() else { return };
        if let Some(a) = &self.game.audio {
            a.cancel_owner(OWNER_KIT);
            a.stop_all();
        }
        self.editor.fx_engine.clear();
        if !run.recording {
            self.editor.drums.cursor = run.time(now).clamp(run.from, run.to);
            return;
        }
        self.editor.drums.cursor = run.from;
        let stop = run.time(now).clamp(run.from, run.to);
        // In de eerste ronde gestopt: wat erna komt blijft zoals het liedje het speelt.
        let end = if run.round == 0 { stop } else { run.to };
        if run.started {
            self.keep_hits(&run.played, (run.from, end));
        }
        self.game.reset();
        if run.total > 0 {
            self.toast_good(format!("{} opgenomen · Ctrl+Z maakt het ongedaan", if run.total == 1 { "1 slag".into() } else { format!("{} slagen", run.total) }));
        } else if run.started {
            self.toast_info("Geen slagen opgenomen");
        }
    }

    /// Verkeerd geslagen: de laatste klap van deze ronde weg.
    pub(super) fn drums_back(&mut self) {
        if let Some(run) = &mut self.editor.drums.run {
            let text = if run.undo().is_some() { "Laatste slag weg" } else { "Nog geen slag in deze ronde" };
            self.toast_info(text);
        }
    }

    /// Het liedje (zonder de drums die jij speelt) vanaf `from`, over `wait` seconden.
    fn play_backing(&self, from: f64, to: f64, wait: f64) {
        let slot = self.game.melody_slot();
        if let Some(a) = &self.game.audio {
            let (x, y) = a.frames(from, to);
            let o = PlayOpts { slot, ..PlayOpts::song(x, y, true) };
            if wait <= 0.0 {
                a.play_opts(o);
            } else {
                a.at(Instant::now() + Duration::from_secs_f64(wait), OWNER_KIT, Due::Play(o, None));
            }
        }
    }

    /// Opnemen bij Opnemen: het liedje zoals de cover klinkt.
    pub(super) fn play_for_recording(&mut self, from: f64) {
        let dur = self.game.song.as_ref().map_or(0.0, |s| s.analysis.duration);
        self.editor.kit_ahead = from;
        if self.editor.rec_blank {
            if let Some(a) = &self.game.audio {
                a.play_seconds(from, dur, true);
            }
        } else {
            self.play_backing(from, dur, 0.0);
        }
    }

    /// Drumslagen van de cover laten meeklinken rond songtijd `t`; geeft tot waar het nu klaarstaat.
    /// `mute` = deze drum speel je nu zelf; `own` = alleen wat je zelf opnam.
    pub(super) fn sound_hits(&mut self, t: f64, ahead: f64, to: f64, own: bool, mute: &dyn Fn(usize) -> bool) -> f64 {
        let until = (t + KIT_AHEAD).min(to);
        // Gesprongen: niet alles ertussen alsnog spelen.
        let from = if ahead < t - 0.25 || ahead > until + 0.5 { t } else { ahead };
        let due: Vec<(usize, f32, f64)> = match self.game.song.as_ref().filter(|s| s.backing().is_some()).and_then(|s| s.map.kit.as_ref()) {
            Some(kit) => kit.hits.iter().filter(|h| h.time >= from && h.time < until && (!own || h.raw.is_some()) && !mute(h.pad)).map(|h| (h.pad, h.velocity(), (h.time - t).max(0.0))).collect(),
            None => Vec::new(),
        };
        for (k, vel, wait) in due {
            self.game.play_kit_sound_in(k, vel, wait);
        }
        until.max(from)
    }

    fn drums_tick(&mut self, now: f64) {
        let Some(s) = &self.game.song else { return };
        let beat = s.analysis.beat_period().max(0.1);
        let Some(mut run) = self.editor.drums.run.take() else { return };
        if !run.started && !run.wait_pad {
            let left = ((now - run.play_at) / beat).floor() as i64;
            if left < 0 && run.recording && self.editor.drums.last_beat != Some(left) {
                self.editor.drums.last_beat = Some(left);
                if let Some(a) = &self.game.audio {
                    a.click(left == -4);
                }
            }
            if run.time(now) >= run.ahead {
                run.started = true;
                self.play_backing(run.ahead, run.to, 0.0);
            }
        }
        if run.started {
            let t = run.time(now);
            // De volgende ronde staat op tijd klaar, zodat het deel zonder gat herhaalt.
            if run.looped && !run.queued && t > run.to - 0.15 {
                run.queued = true;
                self.play_backing(run.from, run.to, (run.to - t).max(0.0));
            }
            if let Some(done) = run.wrap(now) {
                let span = (run.from, run.to);
                if run.recording {
                    self.keep_hits(&done, span);
                }
                self.editor.drums.lit = self.game.song.as_ref().map_or(0, |s| s.map.slices.partition_point(|x| x.end <= run.from + 0.01));
                if !run.looped {
                    // Aan het eind van het liedje.
                    run.played.clear();
                    self.editor.drums.run = Some(run);
                    self.drums_stop(now);
                    self.editor.drums.cursor = span.0;
                    return;
                }
            }
            let t = run.time(now);
            run.ahead = self.sound_hits(t, run.ahead, run.to, run.recording, &|k| run.plays(k));
            if !run.recording {
                self.light_cover(t, now);
            }
        }
        self.editor.drums.run = Some(run);
    }

    /// De pads van de cover lichten mee op terwijl je drumt.
    fn light_cover(&mut self, t: f64, now: f64) {
        let Some(s) = &self.game.song else { return };
        let mut i = self.editor.drums.lit;
        let mut lit: Vec<(Pad, Rgb)> = Vec::new();
        while let Some(x) = s.map.slices.get(i).filter(|x| x.start <= t) {
            for g in x.groups().filter_map(|g| s.map.groups.get(g)).filter(|g| g.placed()) {
                self.editor.page = g.page;
                if t - x.start < 0.5 {
                    lit.push((g.pad, if g.color == map::PLAIN { REC_LIGHT } else { g.color }));
                }
            }
            i += 1;
        }
        self.editor.drums.lit = i;
        for (pad, c) in lit {
            self.editor.fx_engine.trigger(&crate::lights::LightFx::new(crate::lights::Shape::Glow, c), pad, now, 0.8);
        }
    }

    /// Een druk op de Launchpad of het scherm.
    fn drums_press(&mut self, pad: Pad, velocity: u8, now: f64) {
        if let Some(p) = pad.right_index() {
            self.editor.page = p.min(self.game.song.as_ref().map_or(1, |s| s.map.pages).saturating_sub(1));
            return;
        }
        if let Some(k) = self.editor.drums.placing
            && pad.is_grid()
        {
            self.move_drum(k, pad);
            return;
        }
        let Some((k, layers)) = self.game.song.as_ref().and_then(|s| {
            let k = s.map.kit_pad_at(pad)?;
            Some((k, s.map.kit.as_ref()?.pads.get(k)?.lights.clone()))
        }) else {
            return;
        };
        let vel = f32::from(velocity.max(1)) / 127.0;
        // Eerst het geluid, dan de rest.
        self.game.play_kit_sound(k, vel);
        // Opnemen blijft donker.
        if self.editor.drums.run.as_ref().is_none_or(|r| !r.recording) {
            self.editor.fx_engine.trigger_layers(&layers, pad, now, 1.0);
        }
        let mut begins = None;
        if let Some(run) = &mut self.editor.drums.run {
            if run.press(now, k, vel) {
                begins = Some((run.from, run.to));
            }
        } else {
            self.editor.kit_sel = Some(k);
        }
        if let Some((from, to)) = begins {
            self.play_backing(from, to, 0.0);
        }
    }

    pub(super) fn drum_press(&mut self, pad: Pad, now: f64) {
        self.drums_press(pad, 115, now);
    }

    // ---------- scherm ----------

    pub(super) fn drums_view(&mut self, ui: &mut egui::Ui, now: f64) {
        let events = std::mem::take(&mut self.studio_events);
        if self.kit_job.is_some() {
            self.studio_frame = None;
            ui.add_space(ui.available_height() * 0.3);
            ui.vertical_centered(|ui| {
                ui.add(egui::Spinner::new().size(24.0).color(theme::ACCENT()));
                ui.add_space(10.0);
                ui.label(theme::strong("Drums worden uit het liedje gehaald…"));
                ui.label(theme::small_label("Dat hoeft maar één keer per liedje"));
            });
            return;
        }
        let Some(free) = self.game.song.as_ref().and_then(|s| s.map.kit.as_ref()).map(|k| k.zone == Zone::Free) else {
            self.studio_frame = None;
            self.drums_begin(ui);
            return;
        };
        self.drums_tick(now);
        for ev in events.into_iter().filter(|e| e.pressed) {
            self.drums_press(ev.pad, ev.velocity, now);
        }
        self.drums_header(ui, free, now);
        ui.add_space(10.0);
        self.drums_overview(ui, now);
        ui.add_space(12.0);
        let avail = ui.available_size();
        let grid = (avail.y - 24.0).min(avail.x * 0.42).clamp(190.0, 520.0);
        let frame = self.drums_screen(now);
        let names: Vec<(Pad, String)> = self.game.song.as_ref().and_then(|s| s.map.kit.as_ref()).map(|k| k.pads.iter().map(|p| (p.pad, p.name.clone())).collect()).unwrap_or_default();
        let name = |p: Pad| names.iter().find(|n| n.0 == p).map(|n| n.1.clone());
        let chosen: Vec<Pad> = self.editor.kit_sel.filter(|_| self.editor.drums.run.is_none()).and_then(|k| names.get(k)).map(|n| n.0).into_iter().collect();
        let mut pressed = Vec::new();
        let mut dragged = None;
        ui.horizontal_top(|ui| {
            ui.vertical(|ui| {
                ui.set_max_width(grid);
                let opts = PadOptions { selected: &chosen, pad_name: Some(&name), ..Default::default() };
                let r = pad_view::launchpad(ui, &frame, grid, &mut self.editor.drum_pad_state, &opts);
                (pressed, dragged) = (r.pressed, r.dragged);
            });
            ui.add_space(20.0);
            ui.vertical(|ui| {
                ui.set_width(ui.available_width());
                egui::ScrollArea::vertical().id_salt("drum_side").auto_shrink([false, false]).show(ui, |ui| {
                    self.drums_rows(ui, now);
                    if self.editor.drums.run.is_some() {
                        return;
                    }
                    ui.add_space(12.0);
                    if free {
                        self.drums_card(ui);
                    } else {
                        self.kit_settings(ui);
                    }
                    if self.editor.kit_sel.is_some() && (!free || self.editor.drums.details) {
                        ui.add_space(12.0);
                        self.kit_pad_editor(ui, now);
                    }
                });
            });
        });
        for p in pressed {
            self.drums_press(p, 115, now);
        }
        if let Some((a, b)) = dragged.filter(|(a, b)| a != b && b.is_grid())
            && free
            && self.editor.drums.run.is_none()
            && let Some(k) = self.game.song.as_ref().and_then(|s| s.map.kit_pad_at(a))
        {
            self.move_drum(k, b);
        }
    }

    /// Nog geen drums: kiezen welke je zelf wilt spelen.
    fn drums_begin(&mut self, ui: &mut egui::Ui) {
        let mut go = None;
        let mut whole = None;
        theme::card(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(theme::strong("Speel de drums van dit liedje zelf").size(17.0));
            ui.add(egui::Label::new(theme::dim("Kies wat jij speelt en op welke pads. De rest van het liedje klinkt gewoon door.")).wrap());
            ui.add_space(14.0);
            ui.horizontal_wrapped(|ui| {
                let kinds = [DrumKind::Kick, DrumKind::Snare, DrumKind::HiHat];
                for (on, k) in self.editor.drums.pick.iter_mut().zip(kinds) {
                    if theme::pill(ui, k.name(), *on).clicked() {
                        *on = !*on;
                    }
                }
                ui.add_space(10.0);
                let chosen: Vec<DrumKind> = kinds.into_iter().zip(self.editor.drums.pick).filter(|x| x.1).map(|x| x.0).collect();
                ui.add_enabled_ui(!chosen.is_empty(), |ui| {
                    if theme::primary_button(ui, icon::DRUM, "Klaarzetten").on_hover_text("Haalt deze drums uit het liedje en legt ze op je pads (de eerste keer duurt dat even)").clicked() {
                        go = Some(chosen);
                    }
                });
            });
            self.split_hint(ui);
        });
        ui.add_space(12.0);
        theme::card(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal_wrapped(|ui| {
                ui.label(theme::strong("Of een hele drumkit"));
                theme::info(ui, "Een vast blok van 16 of 32 drumpads met ingebouwde klanken: kick, snare, hi-hats, toms, bekkens en meer.");
                ui.add_space(8.0);
                egui::ComboBox::from_id_salt("kit_zone_new").width(170.0).selected_text(self.cfg.kit_zone.name()).show_ui(ui, |ui| {
                    for z in Zone::ALL {
                        ui.selectable_value(&mut self.cfg.kit_zone, z, z.name());
                    }
                });
                if theme::button(ui, icon::DRUM, "Drumkit maken").on_hover_text("Het liedje speelt gewoon, jij drumt erbij").clicked() {
                    whole = Some(false);
                }
                if theme::button(ui, icon::SYNC, "Zonder de drums van het liedje").on_hover_text("De drums van het liedje gaan eruit; de drumpads lichten op wanneer er een klap komt").clicked() {
                    whole = Some(true);
                }
            });
        });
        if let Some(kinds) = go {
            self.own_drums(kinds);
        }
        if let Some(separate) = whole {
            self.make_kit(self.cfg.kit_zone, separate);
        }
    }

    /// Zonder de AI lukt splitsen minder schoon: aanbieden om hem te gebruiken.
    fn split_hint(&mut self, ui: &mut egui::Ui) {
        let Some(s) = &self.game.song else { return };
        if crate::song::parts::exists(&s.key) {
            return;
        }
        let split = s.stems.is_some();
        if Extra::Split.ready() {
            if split && theme::button(ui, icon::SYNC, "Schoner splitsen met de AI").on_hover_text("Duurt ongeveer een minuut. Je slagen en pads blijven.").clicked() {
                self.start_separation(None, true);
            }
            return;
        }
        ui.add_space(10.0);
        ui.horizontal_wrapped(|ui| match self.extras.downloading(Extra::Split) {
            Some(f) => {
                theme::progress_bar(ui, 180.0, f, theme::ACCENT());
                ui.label(theme::small_label(format!("AI downloaden… {:.0}%", f * 100.0)));
            }
            None => {
                ui.label(theme::small_label("Met de AI gaan de drums er veel schoner uit."));
                if theme::button(ui, icon::IMPORT, &format!("AI downloaden · {}", download::fmt_size(Extra::Split.size()))).clicked() {
                    self.download_extra(Extra::Split);
                }
            }
        });
    }

    fn drums_header(&mut self, ui: &mut egui::Ui, free: bool, now: f64) {
        let (mut rec, mut play, mut snap, mut remove) = (false, false, false, false);
        let info = self.editor.drums.run.as_ref().map(|r| (r.recording, r.round, r.total, r.looped));
        let has_hits = self.game.song.as_ref().and_then(|s| s.map.kit.as_ref()).is_some_and(|k| !k.hits.is_empty());
        let snapping = self.game.song.as_ref().and_then(|s| s.map.kit.as_ref()).is_some_and(|k| k.snap);
        theme::card(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal_wrapped(|ui| {
                if info.is_none_or(|i| i.0) && theme::record_button(ui, if info.is_some() { "Stop" } else { "Drums opnemen" }, info.is_some(), now).clicked() {
                    rec = true;
                }
                if let Some((true, round, total, looped)) = info {
                    if looped {
                        theme::chip(ui, theme::REC, &format!("Ronde {} · het deel herhaalt", round + 1));
                    }
                    ui.label(theme::dim(format!("{total} slagen")));
                    ui.label(theme::small_label("Backspace = laatste slag weg"));
                    return;
                }
                let playing = info.is_some();
                if (has_hits || playing) && theme::button(ui, if playing { icon::STOP } else { icon::PLAY }, if playing { "Stop" } else { "Afspelen" }).on_hover_text("Het liedje met jouw drums horen (spatie)").clicked() {
                    play = true;
                }
                if playing {
                    return;
                }
                ui.add_space(10.0);
                if theme::pill(ui, "Aftellen", self.cfg.rec_count_in && !self.cfg.rec_start_on_pad).on_hover_text("Eén maat tikken voordat het liedje begint").clicked() {
                    self.cfg.rec_count_in = !self.cfg.rec_count_in || self.cfg.rec_start_on_pad;
                    self.cfg.rec_start_on_pad = false;
                }
                if theme::pill(ui, "Start bij eerste pad", self.cfg.rec_start_on_pad).on_hover_text("Het liedje wacht, en begint bij je eerste klap. Die telt meteen mee").clicked() {
                    self.cfg.rec_start_on_pad = !self.cfg.rec_start_on_pad;
                }
                ui.add_space(10.0);
                if theme::pill(ui, "Rechtzetten", snapping).on_hover_text("Aan: je slagen komen op de echte drumslagen van het liedje\nUit: precies wanneer jij drukte").clicked() {
                    snap = true;
                }
                theme::info(ui, "Speel één drum tegelijk als je wilt: kies een deel, dan herhaalt het en neem je er elke ronde iets bij op.\nEen drum die je opnieuw speelt, vervangt wat er stond. De andere blijven.");
                if free {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        remove = theme::button(ui, icon::DELETE, "Drums weg").on_hover_text("Het liedje speelt weer gewoon met zijn eigen drums; je pads gaan terug naar hun plek").clicked();
                    });
                }
            });
        });
        if rec || play {
            if self.editor.drums.run.is_some() {
                self.drums_stop(now);
            } else {
                self.drums_start(rec, now);
            }
        }
        if snap {
            let found = self.found_hits();
            if let Some(s) = &mut self.game.song
                && let Some(kit) = &mut s.map.kit
            {
                kit.snap = !kit.snap;
                kit.settle(&found, &s.analysis);
            }
            self.save_map();
            self.game.reset();
        }
        if remove {
            self.remove_kit();
        }
    }

    /// Spatie bij Drums: afspelen of stoppen.
    pub(super) fn drums_space(&mut self, now: f64) {
        if self.editor.drums.run.is_some() {
            self.drums_stop(now);
        } else if self.game.song.as_ref().is_some_and(|s| s.map.kit.is_some()) {
            self.drums_start(false, now);
        }
    }

    /// Het hele liedje; slepen kiest het deel dat speelt.
    fn drums_overview(&mut self, ui: &mut egui::Ui, now: f64) {
        let Some(s) = &self.game.song else { return };
        let dur = s.analysis.duration;
        let run = self.editor.drums.run.as_ref();
        let recording = run.is_some_and(|r| r.recording);
        let cursor = run.map_or(self.editor.drums.cursor, |r| if r.wait_pad { r.from } else { r.time(now).clamp(r.from, r.to) });
        let (first, last) = s.map.played_span(dur);
        let cursor = cursor.clamp(first, last);
        let drag = self.editor.drums.drag;
        let mut range = s.map.part;
        let (resp, x_range) = {
            let sense = if recording { Sense::hover() } else { Sense::click_and_drag() };
            let pos = ui.input(|i| i.pointer.latest_pos());
            let left = ui.cursor().min.x + 12.0;
            let width = (ui.available_width() - 24.0).max(1.0);
            let at = |x: f32| f64::from(((x - left) / width).clamp(0.0, 1.0)) * dur;
            if let (Some(a), Some(p)) = (drag, pos) {
                range = whole_bars(&s.analysis, a, at(p.x)).or(range);
            }
            ui.label(theme::dim(match range {
                Some((a, b)) => format!("{} / {} · dit deel speelt: {} – {}", fmt_precise(cursor), fmt_precise(dur), fmt_time(a), fmt_time(b)),
                None => format!("{} / {} · sleep over het liedje om een deel te kiezen", fmt_precise(cursor), fmt_precise(dur)),
            }));
            (overview(ui, &s.analysis, cursor, range, &[], recording, sense), (left, width))
        };
        let at = |x: f32| f64::from(((x - x_range.0) / x_range.1).clamp(0.0, 1.0)) * dur;
        if resp.drag_started()
            && let Some(p) = ui.input(|i| i.pointer.press_origin())
        {
            self.editor.drums.drag = Some(at(p.x));
        }
        if resp.drag_stopped() && self.editor.drums.drag.take().is_some() && range.is_some() && range != self.game.song.as_ref().and_then(|s| s.map.part) {
            self.set_part(range);
        } else if resp.double_clicked() {
            self.set_part(None);
        } else if resp.clicked()
            && let Some(p) = resp.interact_pointer_pos()
        {
            let playing = self.editor.drums.run.is_some();
            self.drums_stop(now);
            self.editor.drums.cursor = at(p.x);
            self.editor.drums.view = None;
            if playing {
                self.drums_start(false, now);
            }
        }
    }

    /// Wat de Launchpad laat zien; de echte krijgt hetzelfde, zonder de pads van het liedje.
    fn drums_screen(&mut self, now: f64) -> Frame {
        let mut frame = Frame::default();
        let mut extra: Vec<(Pad, Rgb)> = Vec::new();
        let Some(s) = &self.game.song else { return frame };
        let Some(kit) = &s.map.kit else { return frame };
        let page = self.editor.page.min(s.map.pages.saturating_sub(1));
        for (_, g) in s.map.groups_on_page(page) {
            frame.set(g.pad, g.color.scale(0.12));
        }
        let run = self.editor.drums.run.as_ref().filter(|r| r.started || !r.wait_pad);
        let placing = self.editor.drums.placing;
        for (k, p) in kit.pads.iter().enumerate() {
            let mut level = if placing == Some(k) { 0.3 + 0.7 * (0.5 + 0.5 * (now * 6.0).sin() as f32) } else { 0.28 };
            if let Some(r) = run {
                // Komt er zo een slag, dan wordt de pad steeds feller.
                let t = r.time(now);
                let next = kit.hits[kit.hits.partition_point(|h| h.time < t - 0.02)..].iter().take_while(|h| h.time < (t + APPROACH).min(r.to)).find(|h| h.pad == k);
                if let Some(h) = next {
                    let x = (1.0 - (h.time - t) / APPROACH).clamp(0.0, 1.0) as f32;
                    level = level.max(0.2 + 0.8 * x * x);
                }
            }
            let c = p.color.scale(level);
            frame.set(p.pad, c);
            extra.push((p.pad, c));
        }
        self.editor.fx_engine.render(&mut frame, now, None);
        for p in 0..s.map.pages {
            frame.set(Pad::right(p), if p == page { Rgb::new(90, 90, 100) } else { Rgb::new(30, 30, 36) });
        }
        if self.editor.drums.run.as_ref().is_some_and(|r| r.recording) {
            self.studio_frame = Some(Frame::default());
            return Frame::default();
        }
        self.studio_frame = Some(self.studio_device(&frame, page, false, &extra, now));
        frame
    }

    /// Per drum een rij met slagen: klik = slag erbij of weg.
    fn drums_rows(&mut self, ui: &mut egui::Ui, now: f64) {
        let Some(s) = &self.game.song else { return };
        let Some(kit) = &s.map.kit else { return };
        // Een hele drumkit heeft 16 of 32 pads: alleen die met slagen.
        let free = kit.zone == Zone::Free;
        let rows: Vec<usize> = (0..kit.pads.len()).filter(|k| free || kit.hits.iter().any(|h| h.pad == *k)).take(8).collect();
        if rows.is_empty() {
            return;
        }
        let (first, last) = s.map.played_span(s.analysis.duration);
        let run = self.editor.drums.run.as_ref();
        let t = run.map_or(self.editor.drums.cursor, |r| if r.wait_pad { r.from } else { r.time(now).clamp(r.from, r.to) });
        let (mut a, len) = self.editor.drums.view.unwrap_or(((t - VIEW * 0.1).clamp(first, (last - VIEW).max(first)), VIEW));
        let len = len.min((last - first).max(2.0));
        if run.is_some() && (t < a || t > a + len * 0.92) {
            a = t - len * 0.06;
        }
        a = a.clamp(first, (last - len).max(first));
        let (v0, v1) = (a, a + len);
        let mut view = Some((a, len));
        let busy = run.is_some();
        let played: Vec<Hit> = run.map(|r| r.played.clone()).unwrap_or_default();

        let h = ROW * rows.len() as f32 + 20.0;
        let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), h), Sense::click());
        let p = ui.painter_at(rect);
        p.rect_filled(rect, CornerRadius::same(theme::CARD_RADIUS), theme::RAISED());
        let label = LABEL.min(rect.width() * 0.3);
        let lane = Rect::from_min_max(Pos2::new(rect.left() + label, rect.top() + 16.0), Pos2::new(rect.right() - 12.0, rect.bottom() - 4.0));
        let x_of = |t: f64| lane.left() + ((t - v0) / (v1 - v0)) as f32 * lane.width();
        let t_of = |x: f32| v0 + f64::from((x - lane.left()) / lane.width()) * (v1 - v0);
        let row = |i: usize| Rect::from_min_size(Pos2::new(lane.left(), lane.top() + i as f32 * ROW), Vec2::new(lane.width(), ROW - 4.0));
        p.text(Pos2::new(lane.left(), rect.top() + 3.0), Align2::LEFT_TOP, fmt_precise(v0), FontId::proportional(10.5), theme::FAINT());
        p.text(Pos2::new(lane.right(), rect.top() + 3.0), Align2::RIGHT_TOP, fmt_precise(v1), FontId::proportional(10.5), theme::FAINT());
        for (i, &k) in rows.iter().enumerate() {
            let r = row(i);
            let d = &kit.pads[k];
            let c = theme::led(d.color);
            if self.editor.kit_sel == Some(k) && !busy {
                p.rect_filled(Rect::from_min_max(Pos2::new(rect.left() + 4.0, r.top()), Pos2::new(lane.left() - 6.0, r.bottom())), 4.0, theme::line(0.09));
            }
            p.circle_filled(Pos2::new(rect.left() + 16.0, r.center().y), 4.5, c);
            let text = ui.painter().layout_no_wrap(d.name.clone(), FontId::proportional(12.5), theme::TEXT());
            p.with_clip_rect(Rect::from_min_max(rect.min, Pos2::new(lane.left() - 32.0, rect.bottom()))).galley(Pos2::new(rect.left() + 27.0, r.center().y - text.size().y / 2.0), text, theme::TEXT());
            p.text(Pos2::new(lane.left() - 12.0, r.center().y), Align2::RIGHT_CENTER, pad_view::pad_name(d.pad), FontId::proportional(11.0), theme::MUTED());
            p.rect_filled(r, 3.0, theme::line(0.05));
        }
        // Tellen en maten.
        let beat_px = (s.analysis.beat_period() / (v1 - v0)) as f32 * lane.width();
        if beat_px > 5.0 {
            for (i, &b) in s.analysis.beats.iter().enumerate().filter(|(_, b)| **b >= v0 && **b <= v1) {
                let bar = s.analysis.bars.iter().any(|x| (x - s.analysis.beats[i]).abs() < 0.02);
                p.line_segment([Pos2::new(x_of(b), lane.top()), Pos2::new(x_of(b), lane.bottom() - 4.0)], Stroke::new(1.0, theme::line(if bar { 0.22 } else { 0.09 })));
            }
        }
        let clip = ui.painter_at(lane.expand2(Vec2::new(3.0, 0.0)));
        let bar = |r: Rect, t: f64| Rect::from_min_max(Pos2::new(x_of(t) - 2.5, r.top() + 4.0), Pos2::new(x_of(t) + 2.5, r.bottom() - 4.0));
        for x in kit.hits.iter().filter(|x| x.time >= v0 - 0.1 && x.time <= v1 + 0.1) {
            let Some(i) = rows.iter().position(|k| *k == x.pad) else { continue };
            let c = theme::led(kit.pads[x.pad].color);
            // Eigen slagen vol, die van het liedje zachter.
            clip.rect_filled(bar(row(i), x.time), 2.0, c.gamma_multiply(if x.raw.is_some() { 1.0 } else { 0.38 }));
        }
        for x in &played {
            if let Some(i) = rows.iter().position(|k| *k == x.1) {
                clip.rect_stroke(bar(row(i), x.0).expand(1.5), 2.0, Stroke::new(1.5, theme::REC), StrokeKind::Outside);
            }
        }
        if t >= v0 && t <= v1 {
            p.line_segment(
                [Pos2::new(x_of(t), rect.top() + 4.0), Pos2::new(x_of(t), rect.bottom() - 4.0)],
                Stroke::new(if busy { 2.0 } else { 1.0 }, theme::TEXT().gamma_multiply(if busy { 1.0 } else { 0.5 })),
            );
        }

        // ---- Bediening ----
        let mut toggle = None;
        let mut choose = None;
        if let Some(pos) = resp.hover_pos() {
            let (zoom, scroll) = ui.input(|i| (f64::from(i.zoom_delta()), f64::from(i.smooth_scroll_delta().x + if i.modifiers.shift { i.smooth_scroll_delta().y } else { 0.0 })));
            if (zoom - 1.0).abs() > 1e-3 && lane.contains(pos) {
                let wide = (len / zoom).clamp(2.0, 40.0);
                view = Some((t_of(pos.x) - (t_of(pos.x) - v0) * wide / len, wide));
            } else if scroll != 0.0 {
                view = Some((v0 - scroll / f64::from(lane.width()) * len, len));
            }
            if let Some(i) = (0..rows.len()).find(|i| row(*i).y_range().contains(pos.y)) {
                ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                if resp.clicked() {
                    if pos.x < lane.left() - 4.0 {
                        choose = Some(rows[i]);
                    } else if !busy {
                        toggle = Some((rows[i], t_of(pos.x), 5.0 / f64::from(lane.width()) * len));
                    }
                }
            }
            if !busy {
                resp.on_hover_text("Klik in een rij = slag erbij of weg · klik op de naam = instellen\nShift+scrollen = verschuiven · Ctrl+scrollen = inzoomen");
            }
        }
        self.editor.drums.view = view;
        if let Some((k, t, near)) = toggle {
            let found = self.found_hits();
            let mut on = false;
            if let Some(s) = &mut self.game.song
                && let Some(kit) = &mut s.map.kit
            {
                on = kit.toggle_hit(k, t, near, &found, &s.analysis);
            }
            self.save_map();
            self.game.reset();
            if on {
                self.game.play_kit_sound(k, 0.9);
            }
        }
        if let Some(k) = choose.filter(|_| !busy) {
            self.editor.kit_sel = Some(k);
            self.editor.drums.placing = None;
            self.game.play_kit_sound(k, 0.9);
        }
        if let Some(r) = &self.editor.drums.run {
            let text = if r.wait_pad {
                "Klaar · het liedje begint bij je eerste klap".to_string()
            } else if !r.started && r.recording {
                let beat = self.game.song.as_ref().map_or(0.5, |s| s.analysis.beat_period());
                format!("Begint over {:.0}…", ((r.play_at - now) / beat).ceil().max(1.0))
            } else if r.recording {
                "Sla op je drumpads · ze lichten op vlak voor een slag van het liedje".to_string()
            } else {
                return;
            };
            ui.add_space(10.0);
            ui.label(RichText::new(text).size(15.0).family(theme::semibold()).color(if r.started { theme::TEXT() } else { theme::REC }));
        }
    }

    /// Drums erbij of weg, en wie wat speelt.
    fn drums_card(&mut self, ui: &mut egui::Ui) {
        enum Act {
            Add(DrumKind),
            Move(usize),
            Restore(usize),
            Drop(usize),
            Save,
        }
        let mut act = None;
        let sel = self.editor.kit_sel;
        let placing = self.editor.drums.placing;
        let mixing = self.rest_job.is_some();
        let mut details = self.editor.drums.details;
        {
            let Some(s) = self.game.song.as_mut() else { return };
            let Some(kit) = s.map.kit.as_mut() else { return };
            theme::card(ui, |ui| {
                ui.set_width(ui.available_width());
                if let Some((k, d)) = sel.and_then(|k| Some((k, kit.pads.get(k)?))) {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(theme::strong(format!("{} · {}", d.name, pad_view::pad_name(d.pad))));
                        ui.add_space(6.0);
                        if theme::pill(ui, if placing == Some(k) { "Druk op een pad…" } else { "Andere pad" }, placing == Some(k))
                            .on_hover_text("Klik daarna op een pad, of druk hem op je Launchpad. Slepen kan ook")
                            .clicked()
                        {
                            act = Some(Act::Move(k));
                        }
                        let own = kit.hits.iter().any(|h| h.pad == k && h.raw.is_some());
                        ui.add_enabled_ui(own, |ui| {
                            if theme::button(ui, icon::HISTORY, "Zoals in het liedje")
                                .on_hover_text("Je eigen slagen van deze drum weg (in het deel dat speelt); de slagen van het liedje komen terug")
                                .clicked()
                            {
                                act = Some(Act::Restore(k));
                            }
                        });
                        if theme::pill(ui, "Geluid en licht", details).clicked() {
                            details = !details;
                        }
                        if theme::button(ui, icon::DELETE, "Weg").on_hover_text("Deze drum speel je niet zelf").clicked() {
                            act = Some(Act::Drop(k));
                        }
                    });
                    ui.add_space(8.0);
                }
                ui.horizontal_wrapped(|ui| {
                    ui.label(theme::overline("Drum erbij"));
                    for k in DrumKind::ALL {
                        if theme::button(ui, icon::ADD, k.name()).clicked() {
                            act = Some(Act::Add(k));
                        }
                    }
                });
                ui.add_space(8.0);
                ui.horizontal_wrapped(|ui| {
                    ui.label(theme::overline("Jouw drums"));
                    if let Some(i) =
                        theme::segmented(ui, &["Speel ik", "Speelt PadPlay"], usize::from(kit.auto_drums), &["Op het Podium sla je ze zelf", "Geen zin om te drummen? Dan speelt PadPlay je slagen"])
                    {
                        kit.auto_drums = i == 1;
                        act = Some(Act::Save);
                    }
                    ui.add_space(8.0);
                    if theme::pill(ui, "Andere drums horen", kit.rest).on_hover_text("De drums die jij niet speelt, blijven in het liedje klinken").clicked() {
                        kit.rest = !kit.rest;
                        act = Some(Act::Save);
                    }
                    if mixing {
                        ui.add(egui::Spinner::new().size(14.0).color(theme::MUTED()));
                    }
                });
            });
        }
        self.editor.drums.details = details;
        self.split_hint(ui);
        match act {
            Some(Act::Add(kind)) => self.add_drum(kind),
            Some(Act::Move(k)) => self.editor.drums.placing = (placing != Some(k)).then_some(k),
            Some(Act::Drop(k)) => self.drop_drum(k),
            Some(Act::Restore(k)) => {
                let found = self.found_hits();
                if let Some(s) = &mut self.game.song {
                    let span = s.map.played_span(s.analysis.duration);
                    if let Some(kit) = &mut s.map.kit {
                        kit.back_to_found(k, &found, span);
                    }
                }
                self.save_map();
                self.game.reset();
            }
            Some(Act::Save) => {
                self.save_map();
                self.game.refresh_buffers();
                self.game.reset();
            }
            None => {}
        }
    }

    /// Het liedje is opnieuw gesplitst: pads zonder eigen slagen volgen wat er nu gevonden is.
    pub(super) fn own_drums_resplit(&mut self, found: &[DrumHit]) {
        let Some(s) = &mut self.game.song else { return };
        let dur = s.analysis.duration;
        let Some(kit) = s.map.kit.as_mut() else { return };
        for k in 0..kit.pads.len() {
            let first = kit.pads.iter().position(|p| p.kind == kit.pads[k].kind) == Some(k);
            if first && !kit.hits.iter().any(|h| h.pad == k && h.raw.is_some()) {
                kit.back_to_found(k, found, (0.0, dur));
            }
            let kind = kit.pads[k].kind;
            if let KitSource::Stem { start, end } = &mut kit.pads[k].source
                && let Some(b) = crate::analysis::stems::best_hits(found, kind, 1).first()
            {
                (*start, *end) = crate::samples::hit_range(found, b, dur);
            }
        }
        kit.settle(found, &s.analysis);
        self.drums_changed();
        self.toast_good("Opnieuw gesplitst met de AI");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_dragged_part_lands_on_whole_bars() {
        let a = crate::analysis::Analysis { duration: 21.0, bars: (0..10).map(|i| f64::from(i) * 2.0 + 0.5).collect(), ..Default::default() };
        assert_eq!(whole_bars(&a, 6.2, 2.9), Some((2.5, 6.5)));
        assert_eq!(whole_bars(&a, 4.4, 4.9), None);
        assert_eq!(whole_bars(&a, 15.0, 30.0), Some((14.5, 21.0)));
    }
}
