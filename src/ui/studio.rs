//! Studio, deel 2: live opnemen op de Launchpad, de drumkit inrichten en ongedaan maken.

use super::App;
use super::pad_view::{self, PadOptions};
use super::take::{TakeReview, fmt_precise, recording_overview};
use super::theme::{self, icon};
use crate::analysis::stems::DrumKind;
use crate::device::{Frame, Pad, Rgb};
use crate::game::record::{self, Draft, Press, RecQuantize, Recording, Take};
use crate::lights::presets::{self, Category};
use crate::song::kit::{KitSource, Zone};
use crate::song::map::{self, RecColor, RecordStyle};
use crate::util::fmt_time;
use eframe::egui::{self, RichText, Sense, Vec2};

/// Bovenste knop (0..8) die tijdens het opnemen de vorige druk weghaalt: de pijl naar links.
const REC_BACK_BUTTON: u8 = 2;

/// Kleur voor een pad die tijdens het opnemen nieuw is (zoals hij straks ook wordt).
pub(super) fn rec_color(style: RecordStyle, label_color: Option<Rgb>) -> Rgb {
    match style.color {
        RecColor::Plain => map::PLAIN,
        RecColor::Own(c) => c,
        RecColor::Sections => label_color.filter(|c| *c != map::PLAIN).unwrap_or(Rgb::CYAN),
    }
}

impl App {
    // =====================================================================
    // Ongedaan maken
    // =====================================================================

    pub(super) fn studio_undo(&mut self) {
        self.step_history(true);
    }

    pub(super) fn studio_redo(&mut self) {
        self.step_history(false);
    }

    fn step_history(&mut self, back: bool) {
        self.sync_history();
        let Some(s) = &mut self.game.song else { return };
        let step = if back { self.editor.history.undo(&s.map) } else { self.editor.history.redo(&s.map) };
        if let Some(m) = step {
            s.map = m;
            crate::lights::drawing::register_all(&s.map.drawings);
            map::save(&s.key, &s.map);
            self.game.reset();
            self.toast_info(if back { "Ongedaan gemaakt" } else { "Opnieuw gedaan" });
        }
    }

    // =====================================================================
    // Opnemen
    // =====================================================================

    /// Waar het concept staat. Een andere hand over een bestaande cover hoort bij die cover.
    fn draft_path(&self, cover: Option<u64>) -> Option<std::path::PathBuf> {
        let s = self.game.song.as_ref()?;
        let name = match cover {
            Some(c) => format!("{}-hand-{c:016x}.json", s.key),
            None => format!("{}.json", s.key),
        };
        Some(crate::util::sub_dir("recordings").join(name))
    }

    /// De huidige cover als opname, om er een andere hand overheen te spelen.
    fn cover_take(&self) -> Option<Take> {
        let s = self.game.song.as_ref()?;
        Take::from_cover(&s.map, s.analysis.duration)
    }

    pub(super) fn load_recording_draft(&mut self) {
        if self.editor.draft_checked {
            return;
        }
        self.editor.draft_checked = true;
        let load = |a: &Self, cover| a.draft_path(cover).and_then(|p| crate::util::load_json::<Draft>(&p));
        let Some(draft) = load(self, None).or_else(|| load(self, Some(self.cover_take()?.cover?))) else { return };
        let Some(song) = &self.game.song else { return };
        let blank = draft.blank;
        if let Some(take) = draft.clone().into_take(song.analysis.duration) {
            self.editor.saved_take = Some(draft);
            self.editor.rec_page = if take.hands() > 0 { take.page_at(take.from) } else { take.presses.last().map_or(0, |p| p.1) };
            self.editor.take = Some(TakeReview::new(take, blank));
        }
    }

    pub(super) fn save_recording_draft(&mut self) {
        let Some(review) = &self.editor.take else { return };
        if self.editor.saved_take.as_ref().is_some_and(|d| d.matches(&review.take, review.blank)) {
            return;
        }
        let Some(path) = self.draft_path(review.take.cover) else { return };
        let draft = Draft::from_take(&review.take, review.blank);
        match crate::util::save_json(&path, &draft) {
            Ok(()) => self.editor.saved_take = Some(draft),
            Err(e) => self.toast_bad(format!("Opnameconcept bewaren mislukt: {e}")),
        }
    }

    /// Is de cover onder een andere hand intussen veranderd (bij Indeling), dan komt die hand op
    /// de cover zoals hij nu is.
    pub(super) fn follow_cover(&mut self) {
        let Some(old) = self.editor.take.as_ref().and_then(|rv| rv.take.cover) else { return };
        let now = self.cover_take();
        if now.as_ref().and_then(|t| t.cover) == Some(old) {
            return;
        }
        self.take_stop_play();
        self.clear_recording_draft(Some(old));
        let Some(rv) = self.editor.take.take() else { return };
        match now {
            Some(base) if rv.take.hands() > 0 => {
                self.editor.take = Some(TakeReview::new(rv.take.onto(base), rv.blank));
                self.toast_info("De cover is intussen veranderd · je andere hand ligt er opnieuw overheen");
            }
            _ => self.toast_info("De cover is intussen veranderd"),
        }
    }

    pub(super) fn clear_recording_draft(&mut self, cover: Option<u64>) {
        if let Some(path) = self.draft_path(cover)
            && let Err(e) = std::fs::remove_file(path)
            && e.kind() != std::io::ErrorKind::NotFound
        {
            self.toast_bad(format!("Opnameconcept verwijderen mislukt: {e}"));
        }
        self.editor.saved_take = None;
    }

    fn recording_start(&self, analysis: &crate::analysis::Analysis) -> f64 {
        self.editor
            .rec_cursor
            .or_else(|| {
                let section = (!self.editor.rec_blank).then_some(self.editor.rec_section).flatten()?;
                analysis.bars.get(analysis.sections.get(section)?.start_bar).copied()
            })
            .unwrap_or(0.0)
    }

    fn start_recording(&mut self, now: f64) {
        if self.editor.take.is_some() {
            return;
        }
        let Some(s) = &self.game.song else { return };
        let from = self.recording_start(&s.analysis);
        if from >= s.analysis.duration - 0.01 {
            self.toast_info("Kies een startpunt vóór het einde van het liedje");
            return;
        }
        let count_in = if self.cfg.rec_count_in { s.analysis.beat_period() * 4.0 } else { 0.0 };
        self.editor.rec_page = if self.editor.rec_blank {
            0
        } else {
            s.map.slices.iter().rev().filter(|slice| slice.start < from).find_map(|slice| s.map.groups.get(slice.group).filter(|g| g.placed()).map(|g| g.page)).unwrap_or(0)
        };
        self.game.stop();
        self.editor.rec = Some(if self.cfg.rec_start_on_pad { Recording::on_first_pad(from) } else { Recording::new(from, now, count_in) });
        self.editor.rec_last_beat = None;
        self.editor.fx_engine.clear();
    }

    /// Een andere hand over `take` heen opnemen. Het liedje begint opnieuw, de opname licht mee op.
    pub(super) fn record_hand(&mut self, mut take: Take, blank: bool, now: f64) {
        let Some(s) = &self.game.song else { return };
        // "Start bij eerste pad" kan hier niet: de eerste hand speelt al vanaf het begin.
        let count_in = if self.cfg.rec_count_in || self.cfg.rec_start_on_pad { s.analysis.beat_period() * 4.0 } else { 0.0 };
        self.game.stop();
        if let Some(a) = &self.game.audio {
            a.stop_all();
        }
        take.window = self.cfg.rec_together.clamp(record::TOGETHER_MIN, record::TOGETHER_MAX);
        self.editor.rec_blank = blank;
        self.editor.rec_page = take.page_at(take.from);
        self.editor.rec_last_beat = None;
        self.editor.fx_engine.clear();
        self.editor.rec = Some(Recording::over(take, now, count_in));
    }

    /// De opname onder de andere hand: pagina's wisselen mee en zijn drukken lichten op.
    fn follow_first_hand(&mut self, now: f64) {
        let Some(t) = self.rec_time(now) else { return };
        let blank = self.editor.rec_blank;
        let Some(rec) = &mut self.editor.rec else { return };
        let Some(under) = rec.over.as_ref().filter(|_| rec.started) else { return };
        let from = rec.shown;
        rec.shown = under.presses.partition_point(|p| p.0 <= t).max(from);
        let due: Vec<Press> = under.presses[from..rec.shown].iter().filter(|p| t - p.0 < 0.5).copied().collect();
        self.editor.rec_page = under.page_at(t);
        // Alleen de pad zelf, zonder zijn effect: zo blijven je eigen drukken goed te zien.
        for p in due {
            let color = self.take_look(blank, &p).0;
            let color = if color == map::PLAIN { Rgb::new(200, 200, 210) } else { color };
            let fx = crate::lights::LightFx::new(crate::lights::Shape::Glow, color);
            self.editor.fx_engine.trigger(&fx, p.2, now, 1.0);
        }
    }

    /// Songtijd van de opname (negatief tijdens het aftellen).
    fn rec_time(&self, now: f64) -> Option<f64> {
        let r = self.editor.rec.as_ref()?;
        Some(r.from + (now - r.play_at))
    }

    /// Opname stoppen. Er wordt nog niets veranderd: de opname gaat eerst naar het nakijkscherm,
    /// waar je drukken kunt verbeteren en dan pas toepast.
    pub(super) fn stop_recording(&mut self, now: f64) {
        let t = self.rec_time(now);
        let Some(rec) = self.editor.rec.take() else { return };
        if let Some(a) = &self.game.audio {
            a.stop_all();
        }
        self.editor.fx_engine.clear();
        let blank = self.editor.rec_blank;
        let dur = self.game.song.as_ref().map(|s| s.analysis.duration).unwrap_or(0.0);
        if rec.over.is_some() && (!rec.started || rec.presses.is_empty()) {
            // Niets gespeeld: de opname eronder blijft zoals hij was.
            self.toast_info("Geen drukken opgenomen");
            if let Some(take) = rec.over.filter(|t| t.cover.is_none() || t.hands() > 0) {
                self.editor.take = Some(TakeReview::new(take, blank));
            }
            return;
        }
        if !rec.started {
            // Gestopt tijdens het aftellen: bij opnieuw inspelen blijft de opname zoals hij was.
            match rec.punch {
                Some(take) => self.editor.take = Some(TakeReview::new(take, blank)),
                None => self.toast_info("Geen drukken opgenomen"),
            }
            return;
        }
        let punch = rec.punch.is_some();
        if !punch && rec.presses.is_empty() {
            self.toast_info("Geen drukken opgenomen");
            return;
        }
        let stop = t.unwrap_or(dur).clamp(rec.from, dur.max(rec.from));
        let hand = rec.over.is_some();
        let take = rec.finish(stop);
        let n = take.presses.len();
        let (joined, loose) = take.together();
        let mut review = TakeReview::new(take, blank);
        if review.take.selected.is_none() && n > 0 {
            review.take.selected = Some(n - 1);
        }
        if let Some(i) = review.take.selected {
            self.editor.rec_page = review.take.presses[i].1;
        }
        self.editor.take = Some(review);
        self.save_recording_draft();
        if hand {
            self.toast_info(format!("{joined} samen · {loose} los · kijk het na en klik Toepassen"));
        } else {
            self.toast_info(format!("{n} drukken · kijk de opname na en klik Toepassen"));
        }
    }

    /// Bewaar voor wisselen van liedje of versie het concept, zodat het later kan worden hervat.
    pub(super) fn settle_recording(&mut self, now: f64) {
        if self.editor.rec.is_some() {
            self.stop_recording(now);
        }
        self.follow_cover();
        self.save_recording_draft();
        self.take_stop_play();
    }

    /// De nagekeken opname in de indeling zetten (of als nieuwe versie bij een lege Launchpad).
    pub(super) fn apply_take(&mut self) {
        self.follow_cover();
        let Some(rv) = self.editor.take.take() else { return };
        if let Some(a) = &self.game.audio {
            a.stop_all();
        }
        self.editor.fx_engine.clear();
        let take = &rv.take;
        if take.hands() > 0 {
            self.cfg.rec_together = take.window;
        }
        let cover = take.cover;
        // Met een andere hand erbij: klinkt wat samen is alleen als je alles samen drukt?
        let chord_play = (take.hands() > 0).then_some(if take.only_together { map::ChordPlay::All } else { map::ChordPlay::First });
        let done = match take.hands() {
            0 => format!("{} drukken", take.presses.len()),
            _ => format!("{} samen · {} los", take.together().0, take.together().1),
        };
        let presses: Vec<(f64, u8, Pad)> = take.presses.iter().map(Press::plain).collect();
        if presses.is_empty() {
            self.clear_recording_draft(cover);
            self.toast_info("Geen drukken over · er is niets veranderd");
            return;
        }
        if rv.blank {
            // Lege Launchpad: de opname wordt een nieuwe versie.
            let built = self.game.song.as_ref().and_then(|s| crate::song::SongMap::from_recording(&s.analysis, self.cfg.difficulty, &presses, take.end, self.cfg.rec_style));
            match built {
                Some(mut m) => {
                    m.chord_play = chord_play.unwrap_or(m.chord_play);
                    self.clear_recording_draft(cover);
                    self.editor.rec_blank = false;
                    let name = self.versions.add_recording(m.clone());
                    self.apply_map(m);
                    self.save_versions();
                    self.profiles = None;
                    self.game.reset();
                    self.toast_good(format!("'{name}' opgenomen · {done}"));
                }
                None => {
                    self.editor.take = Some(rv);
                    self.toast_bad("Opname kon niet worden toegepast");
                }
            }
            return;
        }
        let rests = take.rests.clone();
        let end = take.end;
        let style = self.cfg.rec_style;
        let mut ok = false;
        // Toepassen is zelf ook ongedaan te maken (Ctrl+Z in de Studio).
        self.studio_undoable(|a| {
            if let Some(s) = &mut a.game.song {
                let end = end.min(s.analysis.duration);
                ok = s.map.apply_take(&presses, &rests, end, &s.analysis, style);
                if ok && let Some(c) = chord_play {
                    s.map.chord_play = c;
                }
            }
        });
        if ok {
            self.clear_recording_draft(cover);
            self.save_map();
            if let Some(s) = &self.game.song
                && self.versions.sync_active(&s.map)
            {
                self.versions_dirty = true;
            }
            self.game.reset();
            self.toast_good(format!("Opname toegepast · {done}"));
        } else {
            self.editor.take = Some(rv);
            self.toast_bad("Opname kon niet worden toegepast");
        }
    }

    fn update_recording(&mut self, now: f64) {
        let Some(s) = &self.game.song else { return };
        let dur = s.analysis.duration;
        let beat = s.analysis.beat_period().max(0.1);
        let Some(rec) = &mut self.editor.rec else { return };
        // Aftellen met tikken, daarna het liedje starten. Bij "Start bij eerste pad" wacht het
        // liedje op de eerste druk (zie `rec_press`).
        if !rec.started && !rec.wait_pad {
            let bi = ((now - rec.play_at) / beat).floor() as i64;
            if bi < 0 && self.editor.rec_last_beat != Some(bi) {
                self.editor.rec_last_beat = Some(bi);
                if let Some(a) = &self.game.audio {
                    a.click(bi == -4);
                }
            }
            if now >= rec.play_at {
                rec.started = true;
                if let Some(a) = &self.game.audio {
                    a.play_seconds(rec.from, dur, true);
                }
            }
        }
        if rec.started && rec.from + (now - rec.play_at) >= dur - 0.05 {
            self.stop_recording(now);
            return;
        }
        self.follow_first_hand(now);
    }

    /// Verkeerde pad gedrukt: de laatste druk weghalen en het liedje een paar tellen terugzetten,
    /// tot vlak vóór die druk, zodat je hem meteen opnieuw kunt doen.
    pub(super) fn rec_back(&mut self, now: f64) {
        let Some(s) = &self.game.song else { return };
        let dur = s.analysis.duration;
        let lead = (s.analysis.beat_period() * 2.0).max(0.8);
        let Some(rec) = &mut self.editor.rec else { return };
        if !rec.started {
            return;
        }
        let Some((target, Press(_, page, pad, _))) = rec.undo_last(lead) else {
            self.toast_info("Nog geen druk om weg te halen");
            return;
        };
        // De opnameklok en het geluid samen terugzetten.
        rec.play_at = now - (target - rec.from);
        if let Some(under) = &rec.over {
            rec.shown = under.presses.partition_point(|p| p.0 < target);
        }
        if let Some(a) = &self.game.audio {
            a.play_seconds(target, dur, true);
        }
        if page == self.editor.rec_page {
            let fx = crate::lights::LightFx::new(crate::lights::Shape::Glow, Rgb::new(255, 40, 70));
            self.editor.fx_engine.trigger(&fx, pad, now, 1.0);
        }
        self.toast_info(format!("Druk op {} weggehaald · verder vanaf {}", pad_view::pad_name(pad), fmt_time(target)));
    }

    fn rec_press(&mut self, pad: Pad, now: f64, join: bool) {
        // Bovenrij ← (derde knop): vorige druk weg.
        if pad.top_index() == Some(REC_BACK_BUTTON) {
            self.rec_back(now);
            return;
        }
        if let Some(i) = pad.right_index() {
            if self.editor.rec.as_ref().is_some_and(|r| r.over.is_some()) {
                self.toast_info("De pagina's wisselen vanzelf mee met je eerste hand");
                return;
            }
            self.editor.rec_page = i.min(map::MAX_PAGES - 1);
            return;
        }
        let blank = self.editor.rec_blank;
        let kit_hit = self.game.song.as_ref().filter(|_| !blank).and_then(|s| {
            let k = s.map.kit_pad_at(pad)?;
            Some((k, s.map.kit.as_ref()?.pads.get(k)?.lights.clone()))
        });
        if let Some((k, layers)) = kit_hit {
            // Drums klinken mee maar worden niet opgenomen.
            self.game.play_kit_sound(k, 0.9);
            self.editor.fx_engine.trigger_layers(&layers, pad, now, 1.0);
            return;
        }
        let Some(s) = &self.game.song else { return };
        if (!blank && s.map.in_kit_zone(pad)) || !pad.is_grid() {
            return;
        }
        // Start bij eerste pad: deze druk start het liedje en is zelf de eerste opgenomen druk.
        if let Some(rec) = &mut self.editor.rec
            && rec.start_at_pad(now)
            && let Some(a) = &self.game.audio
        {
            a.play_seconds(rec.from, s.analysis.duration, true);
        }
        let Some(t) = self.rec_time(now) else { return };
        let page = self.editor.rec_page;
        let existing = if blank { None } else { s.map.group_at(page, pad).map(|g| s.map.groups[g].color) };
        let label = s.analysis.section_at_bar(s.analysis.bar_at(t.max(0.0))).and_then(|i| s.analysis.sections.get(i)).map(|x| x.label);
        let label_color = label.and_then(|l| s.map.label_colors.get(l).copied());
        let color = existing.unwrap_or_else(|| rec_color(self.cfg.rec_style, label_color));
        let q = self.cfg.rec_quantize;
        let started = self.editor.rec.as_ref().is_some_and(|r| r.started);
        if started
            && let Some(rec) = &mut self.editor.rec
            && !(join && rec.join_last(page, pad))
        {
            rec.press(&s.analysis, t, page, pad, q);
        }
        let fx = crate::lights::LightFx::new(crate::lights::Shape::Ripple, color);
        self.editor.fx_engine.trigger(&fx, pad, now, 1.0);
    }

    pub(super) fn record_view(&mut self, ui: &mut egui::Ui, now: f64) {
        self.update_recording(now);
        if self.editor.rec.is_none() && self.editor.take.is_some() {
            self.take_view(ui, now);
            self.save_recording_draft();
            return;
        }
        let events = std::mem::take(&mut self.studio_events);
        let recording = self.editor.rec.is_some();
        for ev in events.into_iter().filter(|e| e.pressed) {
            if recording {
                self.rec_press(ev.pad, now, false);
            }
        }
        let avail = ui.available_size();
        let grid = (avail.y - 220.0).min(avail.x * 0.5).clamp(210.0, 560.0);
        // ---- Kop: instellingen en knop ----
        let mut toggle = false;
        let mut resume = None;
        let mut other_hand = None;
        let mut back = false;
        let mut cancel_blank = false;
        let blank = self.editor.rec_blank;
        theme::card(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal_wrapped(|ui| {
                let rec = self.editor.rec.is_some();
                if theme::record_button(ui, if rec { "Stop" } else { "Opnemen" }, rec, now).clicked() {
                    toggle = true;
                }
                if !rec
                    && !blank
                    && let Some(from) = self.game.song.as_ref().and_then(|s| s.map.recording_resume_at(s.analysis.duration))
                    && theme::button(ui, icon::RECORD, &format!("Verder vanaf {}", fmt_precise(from))).on_hover_text("Neem verder op in de bestaande indeling").clicked()
                {
                    resume = Some(from);
                }
                if !rec
                    && !blank
                    && self.game.song.as_ref().is_some_and(|s| s.map.groups.iter().any(|g| g.placed()))
                    && theme::button(ui, icon::LAYERS, "Andere hand opnemen")
                        .on_hover_text("Speel je andere hand over deze cover heen. Het liedje begint opnieuw en de pads van de cover lichten mee op.\nWat je (bijna) tegelijk drukt, komt vanzelf bij elkaar.")
                        .clicked()
                {
                    other_hand = self.cover_take();
                }
                let can_back = self.editor.rec.as_ref().is_some_and(|r| r.started && !r.presses.is_empty());
                if rec {
                    ui.add_enabled_ui(can_back, |ui| {
                        if theme::button(ui, icon::UNDO, "Vorige druk weg")
                            .on_hover_text("Verkeerde pad gedrukt? Haalt de laatste druk weg en spoelt een paar tellen terug,\nzodat je hem meteen opnieuw doet.\nOok met Backspace, Ctrl+Z of ← op de Launchpad.")
                            .clicked()
                        {
                            back = true;
                        }
                    });
                }
                ui.add_space(12.0);
                if self.editor.rec.as_ref().is_some_and(|r| r.over.is_some()) {
                    theme::chip(ui, theme::REC, "Andere hand · de eerste licht mee op");
                    ui.add_space(8.0);
                } else if self.editor.rec.as_ref().is_some_and(|r| r.punch.is_some()) {
                    theme::chip(ui, theme::REC, "Opnieuw inspelen · wat na je stop komt blijft staan");
                    ui.add_space(8.0);
                } else if blank {
                    theme::chip(ui, theme::ACCENT(), "Nieuwe cover · lege Launchpad");
                    ui.add_space(8.0);
                }
                // Tijdens het opnemen alleen wat je dan nodig hebt.
                if rec {
                    return;
                }
                ui.scope(|ui| {
                    if !blank {
                    ui.label(theme::overline("Vanaf"));
                    let secs: Vec<(Option<usize>, String)> = match &self.game.song {
                        Some(s) => std::iter::once((None, "Begin".to_string()))
                            .chain(s.analysis.sections.iter().enumerate().map(|(i, sec)| (Some(i), format!("{} · {}", sec.name, fmt_time(s.analysis.bars.get(sec.start_bar).copied().unwrap_or(0.0))))))
                            .collect(),
                        None => Vec::new(),
                    };
                    let cur = secs.iter().find(|(i, _)| *i == self.editor.rec_section).map(|(_, n)| n.clone()).unwrap_or_else(|| "Begin".into());
                    egui::ComboBox::from_id_salt("rec_from").width(170.0).selected_text(cur).show_ui(ui, |ui| {
                        for (i, name) in &secs {
                            if ui.selectable_value(&mut self.editor.rec_section, *i, name).clicked() {
                                self.editor.rec_cursor = None;
                            }
                        }
                    });
                    ui.add_space(8.0);
                    }
                    ui.label(theme::overline("Op de tel"));
                    let names: Vec<&str> = RecQuantize::ALL.iter().map(|q| q.name()).collect();
                    let cur = RecQuantize::ALL.iter().position(|q| *q == self.cfg.rec_quantize).unwrap_or(0);
                    if let Some(i) = theme::segmented(ui, &names, cur, &["Precies wanneer je drukt", "Op de dichtstbijzijnde halve tel", "Op de dichtstbijzijnde tel"]) {
                        self.cfg.rec_quantize = RecQuantize::ALL[i];
                    }
                    ui.add_space(8.0);
                    if theme::pill(ui, "Aftellen", self.cfg.rec_count_in && !self.cfg.rec_start_on_pad).on_hover_text("Eén maat tikken voordat het liedje begint").clicked() {
                        self.cfg.rec_count_in = !self.cfg.rec_count_in || self.cfg.rec_start_on_pad;
                        self.cfg.rec_start_on_pad = false;
                    }
                    if theme::pill(ui, "Start bij eerste pad", self.cfg.rec_start_on_pad)
                        .on_hover_text("Geen aftellen: het liedje begint pas als je de eerste pad indrukt,\nen die druk is meteen de eerste van de opname")
                        .clicked()
                    {
                        self.cfg.rec_start_on_pad = !self.cfg.rec_start_on_pad;
                    }
                    ui.add_space(8.0);
                    // Kleur en lichten van nieuwe pads: standaard niets automatisch.
                    ui.label(theme::overline("Nieuwe pads"));
                    let st = &mut self.cfg.rec_style;
                    let cur = match st.color {
                        RecColor::Plain => 0,
                        RecColor::Own(_) => 1,
                        RecColor::Sections => 2,
                    };
                    if let Some(i) = theme::segmented(ui, &["Rustig", "Eigen kleur", "Per deel"], cur, &["Eén rustige kleur; kleur ze later zelf", "Alle nieuwe pads in de kleur die je kiest", "Elk deel van het liedje een eigen kleur (automatisch)"]) {
                        st.color = match i {
                            0 => RecColor::Plain,
                            1 => RecColor::Own(match st.color {
                                RecColor::Own(c) => c,
                                _ => Rgb::new(52, 211, 153),
                            }),
                            _ => RecColor::Sections,
                        };
                    }
                    if let RecColor::Own(c) = &mut st.color
                        && let Some(n) = super::editor::custom_color_button(ui, *c, true)
                    {
                        *c = n;
                    }
                    if theme::pill(ui, "Lichteffecten", st.lights).on_hover_text("Elke nieuwe pad meteen een lichteffect geven (anders kies je ze zelf)").clicked() {
                        st.lights = !st.lights;
                    }
                    theme::info(ui, "Druk op de pad waar het liedje vanaf dat moment moet klinken: elke druk is een knip.\nRechterknoppen = pagina · Esc = stoppen\nVerkeerde pad? Backspace, Ctrl+Z of ← op de Launchpad = vorige druk weg en even terugspoelen");
                });
                if blank && !rec {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if theme::button(ui, icon::CLOSE, "Annuleren").clicked() {
                            cancel_blank = true;
                        }
                    });
                }
            });
        });
        if cancel_blank {
            self.editor.rec_blank = false;
        }
        if back {
            self.rec_back(now);
        }
        if toggle {
            if self.editor.rec.is_some() {
                self.stop_recording(now);
            } else {
                self.start_recording(now);
            }
        }
        if let Some(from) = resume {
            self.editor.rec_cursor = Some(from);
            self.start_recording(now);
        }
        if let Some(take) = other_hand {
            self.record_hand(take, false, now);
        }
        ui.add_space(12.0);
        // ---- Raster ----
        let Some(s) = &self.game.song else { return };
        let page = self.editor.rec_page;
        let mut frame = Frame::default();
        let rec_pads: Vec<(u8, Pad)> = self.editor.rec.as_ref().map(|r| r.presses.iter().map(|p| (p.1, p.2)).collect()).unwrap_or_default();
        let under = self.editor.rec.as_ref().and_then(|r| r.over.as_ref());
        // Bestaande indeling zwak (niet bij een lege Launchpad), opgenomen pads helderder.
        if !blank {
            for (_, g) in s.map.groups_on_page(page) {
                frame.set(g.pad, g.color.scale(if self.editor.rec.is_some() { 0.08 } else { 0.25 }));
            }
        }
        // Op de echte Launchpad alleen wat een eigen kleur heeft (zie `studio_device`).
        let mut dev_extra: Vec<(Pad, Rgb)> = Vec::new();
        // Andere hand: waar de eerste hand speelt, zie je zwak.
        for p in under.iter().flat_map(|t| &t.presses).filter(|p| p.1 == page) {
            let c = self.take_look(blank, p).0;
            let c = if c == map::PLAIN { Rgb::new(150, 150, 160) } else { c };
            frame.set(p.2, c.scale(0.2));
        }
        for (pg, pad) in &rec_pads {
            if *pg == page {
                let existing = if blank { None } else { s.map.group_at(page, *pad).map(|g| s.map.groups[g].color) };
                let c = existing.unwrap_or_else(|| rec_color(self.cfg.rec_style, None));
                frame.set(*pad, c.scale(0.45));
                if c != map::PLAIN {
                    dev_extra.push((*pad, c.scale(0.45)));
                }
            }
        }
        if !blank && let Some(kit) = &s.map.kit {
            for kp in &kit.pads {
                frame.set(kp.pad, kp.color.scale(0.3));
                dev_extra.push((kp.pad, kp.color.scale(0.3)));
            }
        }
        self.editor.fx_engine.render(&mut frame, now, None);
        let under_pages = under.iter().flat_map(|t| &t.presses).map(|p| p.1 + 1);
        let used_pages = if blank { rec_pads.iter().map(|p| p.0 + 1).chain(under_pages).max().unwrap_or(1) } else { s.map.pages };
        for p in 0..8u8 {
            frame.set(
                Pad::right(p),
                if p == page {
                    Rgb::new(255, 40, 70).scale(0.8)
                } else if p < used_pages {
                    Rgb::new(40, 40, 48)
                } else {
                    Rgb::new(14, 14, 18)
                },
            );
        }
        // Tijdens het opnemen: de ←-knop haalt de vorige druk weg (oranje als er iets weg kan).
        let can_back = self.editor.rec.as_ref().is_some_and(|r| r.started && !r.presses.is_empty());
        if self.editor.rec.is_some() {
            frame.set(Pad::top(REC_BACK_BUTTON), if can_back { Rgb::new(255, 140, 0).scale(0.8) } else { Rgb::new(40, 40, 48) });
        }
        let opts = PadOptions::default();
        let t = self.rec_time(now);
        let dur = s.analysis.duration;
        let rec = self.editor.rec.as_ref();
        let press_count = rec.map_or(0, |r| r.presses.len());
        let presses: Vec<Press> = rec.map(|r| r.presses.iter().chain(r.over.iter().flat_map(|t| &t.presses)).copied().collect()).unwrap_or_default();
        let start = self.recording_start(&s.analysis);
        let cursor = rec.map_or(start, |r| if r.started { t.unwrap_or(r.from) } else { r.from });
        let range = rec.map(|r| (r.from, cursor.max(r.from)));
        ui.label(theme::dim(format!("{} / {}", fmt_precise(cursor), fmt_precise(dur))));
        if let Some(time) = recording_overview(ui, &s.analysis, cursor, range, &presses, rec.is_some()) {
            self.editor.rec_cursor = Some(time);
        }
        ui.add_space(12.0);
        let started = self.editor.rec.as_ref().is_some_and(|r| r.started);
        let section_name = t.and_then(|tt| s.analysis.section_at_bar(s.analysis.bar_at(tt.max(0.0)))).and_then(|i| s.analysis.sections.get(i)).map(|x| x.name.clone()).unwrap_or_default();
        let beat = s.analysis.beat_period();
        self.studio_frame = Some(self.studio_device(&frame, page, !blank, &dev_extra, now));
        ui.horizontal_top(|ui| {
            let r = pad_view::launchpad(ui, &frame, grid, &mut self.editor.rec_pad_state, &opts);
            if self.editor.rec.is_some() {
                // Met de muis kan maar één pad tegelijk: Shift+klik zet de pad bij de vorige druk.
                let join = ui.input(|i| i.modifiers.shift);
                for p in r.pressed {
                    self.rec_press(p, now, join);
                }
            }
            ui.add_space(20.0);
            ui.vertical(|ui| {
                ui.set_width(ui.available_width());
                theme::card(ui, |ui| {
                    ui.set_width(ui.available_width());
                    let waiting_pad = self.editor.rec.as_ref().is_some_and(|r| r.wait_pad);
                    match (t, started) {
                        (Some(_), false) if waiting_pad => {
                            ui.label(RichText::new("Klaar").size(40.0).family(theme::semibold()).color(theme::REC));
                            ui.label(theme::dim("Druk op een pad: het liedje begint bij je eerste druk"));
                        }
                        (Some(tt), false) => {
                            let left = ((-(tt - self.editor.rec.as_ref().map(|r| r.from).unwrap_or(0.0))) / beat).ceil().max(1.0);
                            ui.label(RichText::new(format!("{left:.0}")).size(64.0).family(theme::semibold()).color(theme::REC));
                            ui.label(theme::dim(if self.editor.rec.as_ref().is_some_and(|r| r.over.is_some()) { "Aftellen… speel alleen je andere hand" } else { "Aftellen…" }));
                        }
                        (Some(tt), true) => {
                            ui.horizontal(|ui| {
                                let (rr, _) = ui.allocate_exact_size(Vec2::splat(14.0), Sense::hover());
                                let a = 0.5 + 0.5 * ((now * 4.0).sin() as f32).abs();
                                ui.painter().circle_filled(rr.center(), 6.0, theme::REC.gamma_multiply(a));
                                ui.label(RichText::new("OPNAME").family(theme::semibold()).color(theme::REC));
                            });
                            ui.label(RichText::new(fmt_precise(tt.max(0.0))).size(40.0).family(theme::semibold()).color(theme::TEXT()));
                            ui.label(theme::dim(format!("{section_name} · pagina {} · {press_count} drukken", page + 1)));
                            ui.label(theme::small_label("Meer pads tegelijk drukken mag: ze spelen samen hetzelfde stukje. Met de muis: Shift+klik."));
                        }
                        _ => {
                            ui.label(theme::strong(if blank { "Lege Launchpad" } else { "Klaar" }).size(16.0));
                            ui.label(theme::small_label("Klik op de golfvorm om je startpunt te kiezen"));
                        }
                    }
                });
                ui.add_space(12.0);
            });
        });
    }

    // =====================================================================
    // Drums
    // =====================================================================

    pub(super) fn drums_view(&mut self, ui: &mut egui::Ui, now: f64) {
        let events = std::mem::take(&mut self.studio_events);
        if self.kit_job.is_some() {
            self.studio_frame = None;
            ui.add_space(ui.available_height() * 0.3);
            ui.vertical_centered(|ui| {
                ui.add(egui::Spinner::new().size(24.0).color(theme::ACCENT()));
                ui.add_space(10.0);
                ui.label(theme::strong("Drums worden uit het liedje gehaald…"));
            });
            return;
        }
        let has_kit = self.game.song.as_ref().is_some_and(|s| s.map.kit.is_some());
        if !has_kit {
            self.studio_frame = None;
            theme::card(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.label(theme::strong(theme::icon_text(icon::DRUM, "Drumkit")).size(17.0));
                    theme::info(ui, "Een vaste zone met drumpads: kick, snare, hi-hats, toms, bekkens en meer. De klanken zijn ingebouwd en altijd schoon; per pad kun je ze stemmen, korter of langer maken of een eigen geluid kiezen.");
                });
                ui.add_space(12.0);
                ui.label(theme::overline("Zone"));
                ui.add_space(2.0);
                let names: Vec<&str> = Zone::ALL.iter().map(|z| z.name()).collect();
                let cur = Zone::ALL.iter().position(|z| *z == self.cfg.kit_zone).unwrap_or(0);
                if let Some(i) = theme::segmented(ui, &names, cur, &[]) {
                    self.cfg.kit_zone = Zone::ALL[i];
                }
                ui.add_space(12.0);
                ui.horizontal_wrapped(|ui| {
                    let z = self.cfg.kit_zone;
                    if theme::primary_button(ui, icon::DRUM, "Drumkit maken").on_hover_text("Meteen klaar. Het liedje speelt gewoon, jij drumt erbij.").clicked() {
                        self.make_kit(z, false);
                    }
                    if theme::button(ui, icon::SYNC, "Met drums uit het liedje")
                        .on_hover_text("Haalt eerst de drums uit het liedje (duurt even). De melodie-pads spelen dan zonder drums en de drumpads lichten op wanneer er een klap komt.")
                        .clicked()
                    {
                        self.make_kit(z, true);
                    }
                });
                ui.add_space(6.0);
                // Met de AI (Instellingen › Onderdelen) is dat wel schoon.
                if !crate::download::Extra::Split.ready() {
                    ui.label(theme::small_label("Drums uit een liedje halen lukt zonder AI nooit helemaal schoon: de melodie houdt soms een beetje drums over."));
                }
            });
            return;
        }
        // Drukken op de Launchpad: kitpad kiezen en horen.
        for ev in events.into_iter().filter(|e| e.pressed) {
            self.drum_press(ev.pad, now);
        }
        let avail = ui.available_size();
        let grid = (avail.y - 40.0).min(avail.x * 0.45).clamp(240.0, 560.0);
        let mut frame = Frame::default();
        let mut selected: Vec<Pad> = Vec::new();
        let mut dev_extra: Vec<(Pad, Rgb)> = Vec::new();
        {
            let s = self.game.song.as_ref().unwrap();
            let kit = s.map.kit.as_ref().unwrap();
            for (_, g) in s.map.groups_on_page(0) {
                frame.set(g.pad, g.color.scale(0.1));
            }
            for (k, kp) in kit.pads.iter().enumerate() {
                let c = kp.color.scale(if self.editor.kit_sel == Some(k) { 0.8 } else { 0.4 });
                frame.set(kp.pad, c);
                dev_extra.push((kp.pad, c));
                if self.editor.kit_sel == Some(k) {
                    selected.push(kp.pad);
                }
            }
        }
        self.editor.fx_engine.render(&mut frame, now, None);
        let device = self.studio_device(&frame, 0, false, &dev_extra, now);
        let names: Vec<(Pad, String)> = {
            let kit = self.game.song.as_ref().unwrap().map.kit.as_ref().unwrap();
            kit.pads.iter().map(|k| (k.pad, k.kind.name().chars().take(2).collect())).collect()
        };
        let text_fn = |p: Pad| -> Option<String> { names.iter().find(|(pp, _)| *pp == p).map(|(_, n)| n.clone()) };
        let opts = PadOptions { selected: &selected, pad_text: Some(&text_fn), ..Default::default() };
        let mut pressed: Vec<Pad> = Vec::new();
        ui.horizontal_top(|ui| {
            ui.vertical(|ui| {
                let r = pad_view::launchpad(ui, &frame, grid, &mut self.editor.drum_pad_state, &opts);
                pressed = r.pressed;
            });
            self.studio_frame = Some(device);
            ui.add_space(20.0);
            ui.vertical(|ui| {
                ui.set_width(ui.available_width());
                egui::ScrollArea::vertical().id_salt("drum_side").auto_shrink([false, false]).show(ui, |ui| {
                    self.kit_settings(ui);
                    ui.add_space(12.0);
                    self.kit_pad_editor(ui, now);
                });
            });
        });
        for p in pressed {
            self.drum_press(p, now);
        }
    }

    fn drum_press(&mut self, pad: Pad, now: f64) {
        let Some((k, layers)) = self.game.song.as_ref().and_then(|s| {
            let k = s.map.kit_pad_at(pad)?;
            Some((k, s.map.kit.as_ref()?.pads.get(k)?.lights.clone()))
        }) else {
            return;
        };
        self.editor.kit_sel = Some(k);
        self.game.play_kit_sound(k, 0.9);
        self.editor.fx_engine.trigger_layers(&layers, pad, now, 1.0);
    }

    fn kit_settings(&mut self, ui: &mut egui::Ui) {
        let mut save = false;
        let mut rebuild: Option<Zone> = None;
        let mut remove = false;
        let mut separate: Option<bool> = None;
        let mut from_song = None;
        let has_stems = self.game.song.as_ref().is_some_and(|s| s.stems.is_some());
        let melody_only;
        {
            let Some(kit) = self.game.song.as_mut().and_then(|s| s.map.kit.as_mut()) else { return };
            theme::section(ui, "Drumkit", |ui| {
                let hits = if kit.hits.is_empty() { "geen klappen aangewezen".to_string() } else { format!("{} klappen aangewezen", kit.hits.len()) };
                ui.label(theme::dim(format!("{} pads · {hits} · {}", kit.pads.len(), kit.zone.name())));
                ui.add_space(8.0);
                ui.horizontal_wrapped(|ui| {
                    if theme::pill(ui, "Melodie zonder drums", kit.melody_only)
                        .on_hover_text("De melodie-pads spelen het liedje zonder drums, zodat jij de drums speelt. De eerste keer worden de drums uit het liedje gehaald (duurt even).")
                        .clicked()
                    {
                        if !kit.melody_only && !has_stems {
                            separate = Some(true);
                        } else {
                            kit.melody_only = !kit.melody_only;
                            save = true;
                        }
                    }
                    if theme::pill(ui, "Drums aanwijzen", kit.guide_hits).on_hover_text("Drumpads lichten op vlak voordat een klap komt").clicked() {
                        if kit.hits.is_empty() && !has_stems {
                            separate = Some(false);
                        } else {
                            kit.guide_hits = !kit.guide_hits;
                            save = true;
                        }
                    }
                    if theme::pill(ui, "Computer speelt drums", kit.auto_drums).on_hover_text("Jij speelt alleen de melodie, de drums gaan vanzelf").clicked() {
                        kit.auto_drums = !kit.auto_drums;
                        save = true;
                    }
                    let on = kit.pads.iter().any(|p| matches!(p.source, KitSource::Stem { .. }));
                    if theme::pill(ui, "Klanken uit het liedje", on).on_hover_text("Elke drumpad krijgt een klap van dit liedje zelf. Klinkt het mooist als de AI om te splitsen aan staat").clicked() {
                        from_song = Some(!on);
                    }
                });
                ui.add_space(10.0);
                ui.horizontal_wrapped(|ui| {
                    ui.label(theme::overline("Zone"));
                    let mut z = self.cfg.kit_zone;
                    egui::ComboBox::from_id_salt("kit_zone").width(170.0).selected_text(z.name()).show_ui(ui, |ui| {
                        for zz in Zone::ALL {
                            ui.selectable_value(&mut z, zz, zz.name());
                        }
                    });
                    self.cfg.kit_zone = z;
                    if theme::button(ui, icon::SYNC, "Opnieuw maken").on_hover_text("Kit en indeling opnieuw maken in deze zone").clicked() {
                        rebuild = Some(z);
                    }
                    if theme::button(ui, icon::DELETE, "Verwijderen").clicked() {
                        remove = true;
                    }
                });
            });
            melody_only = kit.melody_only;
        }
        if save {
            self.save_map();
            self.game.reset();
        }
        if let Some(on) = from_song {
            self.kit_sounds(on);
        }
        if let Some(melody) = separate {
            self.start_separation(None, melody);
        }
        if let Some(z) = rebuild {
            self.make_kit(z, melody_only);
        }
        if remove {
            self.remove_kit();
        }
    }

    /// De klanken van alle drumpads uit het liedje halen, of weer de ingebouwde nemen.
    pub(super) fn kit_sounds(&mut self, from_song: bool) {
        let Some(s) = self.game.song.as_mut() else { return };
        let hits = s.stems.as_ref().map(|x| x.hits.clone());
        let Some(kit) = s.map.kit.as_mut() else { return };
        if !from_song {
            crate::song::kit::built_in_sounds(kit);
        } else if let Some(hits) = hits {
            if crate::song::kit::sounds_from_song(kit, &hits, s.analysis.duration) == 0 {
                self.toast_info("Geen duidelijke drums gevonden in dit liedje");
                return;
            }
        } else {
            self.editor.kit_from_song = true;
            self.start_separation(None, false);
            return;
        }
        s.samples = crate::game::loader::load_kit_samples(&s.map, s.rate);
        self.save_map();
        self.game.refresh_buffers();
    }

    fn kit_pad_editor(&mut self, ui: &mut egui::Ui, now: f64) {
        let Some(k) = self.editor.kit_sel else {
            theme::card(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(theme::strong("Kies een drumpad"));
                ui.label(theme::small_label("Stel naam, soort, volume, kleur, lichteffect en geluid per pad in."));
            });
            return;
        };
        let mut save = false;
        let mut audition = false;
        let mut resynth = false;
        let mut need_separation = false;
        let mut no_sample = false;
        let mut new_file: Option<std::path::PathBuf> = None;
        let mut new_fx: Option<crate::lights::LightFx> = None;
        let drum_presets: Vec<&presets::Preset> = presets::all().iter().filter(|p| matches!(p.category, Category::Drums | Category::Rings | Category::Lines)).collect();
        {
            let Some(s) = self.game.song.as_mut() else { return };
            let dur = s.analysis.duration;
            let song_hits = s.stems.as_ref().map(|x| x.hits.clone());
            let Some(kp) = s.map.kit.as_mut().and_then(|kit| kit.pads.get_mut(k)) else {
                self.editor.kit_sel = None;
                return;
            };
            theme::card(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    let (r, _) = ui.allocate_exact_size(Vec2::splat(36.0), Sense::hover());
                    ui.painter().circle_filled(r.center(), 18.0, theme::led(kp.color));
                    ui.vertical(|ui| {
                        ui.label(theme::strong(format!("{} · pad {}", kp.name, pad_view::pad_name(kp.pad))).size(16.0));
                        ui.label(theme::small_label(kp.kind.name()));
                    });
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if theme::button(ui, icon::PLAY, "Horen").clicked() {
                            audition = true;
                        }
                    });
                });
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    ui.label(theme::overline("Naam"));
                    if ui.add(egui::TextEdit::singleline(&mut kp.name).desired_width(160.0)).changed() {
                        save = true;
                    }
                    ui.add_space(8.0);
                    ui.label(theme::overline("Soort"));
                    let before = kp.kind;
                    egui::ComboBox::from_id_salt("kit_kind").width(110.0).selected_text(kp.kind.name()).show_ui(ui, |ui| {
                        for kind in DrumKind::ALL {
                            ui.selectable_value(&mut kp.kind, kind, kind.name());
                        }
                    });
                    if kp.kind != before {
                        save = true;
                    }
                });
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    ui.label(theme::overline("Volume"));
                    if ui.add(egui::Slider::new(&mut kp.gain, 0.0..=1.5).custom_formatter(|v, _| format!("{:.0}%", v * 100.0))).changed() {
                        save = true;
                    }
                });
                ui.add_space(6.0);
                ui.label(theme::overline("Kleur"));
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(3.0, 3.0);
                    for kind in DrumKind::ALL {
                        let c = crate::song::kit::kind_color(kind);
                        if theme::swatch(ui, theme::led(c), kp.color == c, 22.0).on_hover_text(kind.name()).clicked() {
                            kp.color = c;
                            save = true;
                        }
                    }
                    if let Some(n) = super::editor::custom_color_button(ui, kp.color, true) {
                        kp.color = n;
                        save = true;
                    }
                });
                ui.add_space(8.0);
                ui.label(theme::overline("Geluid"));
                let src = match kp.source {
                    KitSource::Synth { .. } => 0,
                    KitSource::Stem { .. } => 1,
                    KitSource::File { .. } => 2,
                };
                ui.horizontal_wrapped(|ui| {
                    if theme::pill(ui, "Ingebouwd", src == 0).on_hover_text("Schone drumklank, te stemmen en korter of langer te maken").clicked() && src != 0 {
                        let sound = crate::song::kit::main_sound(kp.kind);
                        kp.source = KitSource::synth(sound);
                        kp.name = crate::song::kit::synth_name(sound, 0.0);
                        resynth = true;
                        save = true;
                    }
                    if theme::pill(ui, "Uit het liedje", src == 1).on_hover_text("Een klap van deze soort uit het drumdeel van het liedje (klinkt minder schoon)").clicked() && src != 1 {
                        match song_hits.as_ref().map(|h| crate::song::kit::song_sample(h, kp.kind, dur)) {
                            Some(Some((start, end))) => {
                                kp.source = KitSource::Stem { start, end };
                                save = true;
                                audition = true;
                            }
                            Some(None) => no_sample = true,
                            None => need_separation = true,
                        }
                    }
                    if theme::pill(ui, "Eigen bestand", src == 2).on_hover_text("wav, mp3, flac… (max. 12 s)").clicked() {
                        let exts: Vec<&str> = crate::audio::decode::AUDIO_EXTENSIONS.to_vec();
                        new_file = rfd::FileDialog::new().add_filter("Geluid", &exts).pick_file();
                    }
                });
                ui.add_space(4.0);
                match &mut kp.source {
                    KitSource::Synth { sound, tune, decay } => {
                        let before = (*sound, *tune);
                        egui::ComboBox::from_id_salt("kit_sound").width(180.0).height(420.0).selected_text(sound.name()).show_ui(ui, |ui| {
                            for kind in DrumKind::ALL {
                                ui.label(theme::overline(kind.name()));
                                for s in crate::audio::drums::DrumSound::ALL.into_iter().filter(|s| s.kind() == kind) {
                                    ui.selectable_value(sound, s, s.name());
                                }
                            }
                        });
                        ui.horizontal(|ui| {
                            ui.label(theme::small_label("Toonhoogte"));
                            let r = ui.add(egui::Slider::new(tune, -12.0..=12.0).step_by(1.0).custom_formatter(|v, _| if v == 0.0 { "normaal".into() } else { format!("{v:+.0}") }));
                            if r.changed() {
                                save = true;
                            }
                            if r.drag_stopped() || (r.changed() && !r.dragged()) {
                                resynth = true;
                            }
                        });
                        ui.horizontal(|ui| {
                            ui.label(theme::small_label("Lengte"));
                            let r = ui.add(egui::Slider::new(decay, 0.25..=3.0).custom_formatter(|v, _| format!("{:.0}%", v * 100.0)));
                            if r.changed() {
                                save = true;
                            }
                            if r.drag_stopped() || (r.changed() && !r.dragged()) {
                                resynth = true;
                            }
                        });
                        if (*sound, *tune) != before {
                            // Naam en soort volgen de klank, tenzij je zelf een naam gaf.
                            if kp.name.is_empty() || kp.name == crate::song::kit::synth_name(before.0, before.1) {
                                kp.name = crate::song::kit::synth_name(*sound, *tune);
                            }
                            if before.0 != *sound {
                                kp.kind = sound.kind();
                                resynth = true;
                            }
                            save = true;
                        }
                    }
                    KitSource::Stem { start, end } => {
                        ui.label(theme::small_label(format!("Uit het liedje · {} · {:.0} ms", fmt_time(*start), (*end - *start) * 1000.0)));
                        ui.horizontal(|ui| {
                            if ui.small_button("◀ 10 ms").clicked() {
                                *start = (*start - 0.01).max(0.0);
                                *end = (*end - 0.01).max(*start + 0.03);
                                save = true;
                                audition = true;
                            }
                            if ui.small_button("10 ms ▶").clicked() {
                                *start = (*start + 0.01).min(dur - 0.05);
                                *end = (*end + 0.01).min(dur);
                                save = true;
                                audition = true;
                            }
                            let mut len = (*end - *start) as f32;
                            ui.label(theme::small_label("Lengte"));
                            if ui.add(egui::Slider::new(&mut len, 0.03..=1.5).custom_formatter(|v, _| format!("{:.0} ms", v * 1000.0))).drag_stopped() {
                                audition = true;
                            }
                            let ne = (*start + len as f64).min(dur);
                            if (ne - *end).abs() > 1e-6 {
                                *end = ne;
                                save = true;
                            }
                        });
                    }
                    KitSource::File { path } => {
                        ui.horizontal(|ui| {
                            ui.label(theme::small_label(format!("Eigen geluid · {}", path.file_name().map(|f| f.to_string_lossy().to_string()).unwrap_or_default())));
                            if ui.small_button("Ander bestand…").clicked() {
                                let exts: Vec<&str> = crate::audio::decode::AUDIO_EXTENSIONS.to_vec();
                                new_file = rfd::FileDialog::new().add_filter("Geluid", &exts).pick_file();
                            }
                        });
                    }
                }
                ui.add_space(8.0);
                ui.label(theme::overline("Lichteffect"));
                let cur = kp.lights.first().and_then(presets::matching).map(|p| p.name.clone()).unwrap_or_else(|| kp.lights.first().map(|f| f.summary()).unwrap_or_else(|| "Geen".into()));
                egui::ComboBox::from_id_salt("kit_fx").width(ui.available_width().min(260.0)).height(360.0).selected_text(cur).show_ui(ui, |ui| {
                    for p in &drum_presets {
                        if ui.selectable_label(false, &p.name).clicked() {
                            new_fx = Some(p.apply(kp.color));
                        }
                    }
                });
            });
            if let Some(fx) = new_fx {
                kp.lights = vec![fx];
                save = true;
                audition = true;
            }
            if let Some(p) = &new_file {
                kp.source = KitSource::File { path: p.clone() };
                if kp.name.is_empty() || kp.name.starts_with(kp.kind.name()) {
                    kp.name = p.file_stem().map(|f| f.to_string_lossy().to_string()).unwrap_or_default();
                }
                save = true;
            }
        }
        if new_file.is_some()
            && let Some(s) = self.game.song.as_mut()
        {
            s.samples = crate::game::loader::load_kit_samples(&s.map, s.rate);
            if s.samples.get(k).is_none_or(|x| x.is_none()) {
                self.toast_bad("Kan dit geluid niet lezen");
            }
            self.game.refresh_buffers();
            audition = true;
        }
        // Alleen deze ene klank opnieuw berekenen (snel, ook tijdens het schuiven).
        if resynth
            && new_file.is_none()
            && let Some(s) = self.game.song.as_mut()
            && let Some(KitSource::Synth { sound, tune, decay }) = s.map.kit.as_ref().and_then(|kit| kit.pads.get(k)).map(|p| p.source.clone())
        {
            let n = s.map.kit.as_ref().map(|kit| kit.pads.len()).unwrap_or(0);
            s.samples.resize(n.max(k + 1), None);
            s.samples[k] = Some(crate::audio::SongBuffer::new(sound.render(s.rate, tune, decay)));
            self.game.refresh_buffers();
            audition = true;
        }
        if need_separation {
            self.toast_info("Eerst worden de drums uit het liedje gehaald; kies daarna nog een keer \"Uit het liedje\"");
            self.start_separation(None, false);
        }
        if no_sample {
            self.toast_info("Geen bruikbare klap van deze soort gevonden in het liedje");
        }
        if save {
            self.save_map();
        }
        if audition && let Some(pad) = self.game.song.as_ref().and_then(|s| s.map.kit.as_ref()).and_then(|kit| kit.pads.get(k)).map(|kp| kp.pad) {
            self.drum_press(pad, now);
        }
    }
}
