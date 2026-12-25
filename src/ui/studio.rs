//! Studio, deel 2: opnemen op de Launchpad, de drumkit inrichten en ongedaan maken.
//!
//! Opnemen gebeurt alleen hier, pads en drums samen. Na het stoppen komt het nakijken (zie `take`); pas
//! bij Bewaren verandert de cover.

use super::drums::option_row;
use super::editor::StudioTab;
use super::pad_view::{self, PadOptions};
use super::take::{TakeReview, fmt_precise, recording_overview};
use super::theme::{self, icon};
use super::{App, Tab};
use crate::analysis::stems::DrumKind;
use crate::audio::engine::OWNER_KIT;
use crate::device::{Frame, Pad, Rgb};
use crate::game::drumrun::Hit;
use crate::game::record::{self, Draft, Press, RecQuantize, Recording, Stroke, Take};
use crate::i18n::count;
use crate::lights::presets::{self, Category};
use crate::song::kit::{Kit, KitSource, Zone, shown_name};
use crate::song::map::{self, RecColor, RecordStyle};
use crate::util::fmt_time;
use eframe::egui::{self, RichText, Sense, Vec2};

/// Bovenste knop (0..8) die tijdens het opnemen de vorige druk weghaalt: de pijl naar links.
const REC_BACK_BUTTON: u8 = 2;

/// Licht voor een pad zonder eigen kleur die meespeelt tijdens het opnemen.
pub(super) const REC_LIGHT: Rgb = Rgb::new(200, 200, 210);

/// Kleur voor een pad die tijdens het opnemen nieuw is (zoals hij straks ook wordt).
pub(super) fn rec_color(style: RecordStyle, label_color: Option<Rgb>) -> Rgb {
    match style.color {
        RecColor::Plain => map::PLAIN,
        RecColor::Own(c) => c,
        RecColor::Sections => label_color.filter(|c| *c != map::PLAIN).unwrap_or(Rgb::CYAN),
    }
}

/// De drumpads kunnen door ongedaan maken veranderd zijn: hun geluiden opnieuw klaarzetten.
fn refresh_kit(game: &mut crate::game::Game) {
    if let Some(s) = game.song.as_mut().filter(|s| s.map.kit.is_some()) {
        s.load_sounds();
        game.refresh_buffers();
    }
}

/// De drums van de cover met een opname erin die nog niet bewaard is, en waaruit ze gemaakt zijn.
pub struct Heard {
    drums: Vec<Stroke>,
    span: Option<(f64, f64)>,
    even: bool,
    base: Kit,
    pub(super) kit: Kit,
    /// De slagen van deze opname zoals ze in `kit` liggen: (songtijd, welke drum).
    pub(super) own: Vec<(f64, usize)>,
}

/// Wat er in een opname zit, in gewone woorden.
pub(super) fn take_text(pads: usize, drums: usize) -> String {
    let pads = (pads > 0).then(|| count(pads, t!("druk", "press"), t!("drukken", "presses")));
    let drums = (drums > 0).then(|| count(drums, t!("drumslag", "drum hit"), t!("drumslagen", "drum hits")));
    [pads, drums].into_iter().flatten().collect::<Vec<_>>().join(" · ")
}

/// Uitleg bij de schakelaar, overal dezelfde.
pub(super) fn even_tip() -> &'static str {
    t!("Aan: drums vallen precies op de drums van het liedje, pads op de tel\nUit: precies zoals je speelt", "On: drums land exactly on the song's drums, pads on the beat\nOff: exactly as you play")
}

/// De grote rode knop, zo breed als de kaart: beginnen en stoppen zit op dezelfde plek.
fn big_record_button(ui: &mut egui::Ui, text: &str, recording: bool, now: f64) -> bool {
    ui.with_layout(egui::Layout::top_down_justified(egui::Align::Center), |ui| {
        ui.spacing_mut().button_padding.y = 12.0;
        // Stil = vol rood, zonder te knipperen.
        theme::record_button(ui, text, true, if recording { now } else { std::f64::consts::FRAC_PI_8 }).clicked()
    })
    .inner
}

fn big_number(ui: &mut egui::Ui, text: &str, color: egui::Color32) {
    ui.label(RichText::new(text).size(40.0).family(theme::semibold()).color(color));
}

impl App {
    // =====================================================================
    // Ongedaan maken
    // =====================================================================

    pub(super) fn studio_undo(&mut self) {
        self.drums_stop(self.now());
        self.step_history(true);
    }

    pub(super) fn studio_redo(&mut self) {
        self.drums_stop(self.now());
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
            self.editor.kit_sel = None;
            refresh_kit(&mut self.game);
            self.game.reset();
            self.toast_info(if back { t!("Ongedaan gemaakt", "Undone") } else { t!("Opnieuw gedaan", "Redone") });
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
            Err(e) => self.toast_bad(tf!("Je opname kon niet tussendoor bewaard worden: {}", "Your recording could not be saved in the meantime: {}", e)),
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
                self.toast_info(t!("De cover is intussen veranderd · je andere hand ligt er opnieuw overheen", "The cover has changed · your other hand has been laid over it again"));
            }
            _ => self.toast_info(t!("De cover is intussen veranderd", "The cover has changed")),
        }
    }

    pub(super) fn clear_recording_draft(&mut self, cover: Option<u64>) {
        if let Some(path) = self.draft_path(cover)
            && let Err(e) = std::fs::remove_file(path)
            && e.kind() != std::io::ErrorKind::NotFound
        {
            self.toast_bad(tf!("De oude opname kon niet weggegooid worden: {}", "The old recording could not be deleted: {}", e));
        }
        self.editor.saved_take = None;
    }

    fn recording_start(&self, analysis: &crate::analysis::Analysis) -> f64 {
        let part = self.game.song.as_ref().and_then(|s| s.map.part).filter(|_| !self.editor.rec_blank);
        self.editor
            .rec_cursor
            .or_else(|| {
                let section = (!self.editor.rec_blank).then_some(self.editor.rec_section).flatten()?;
                analysis.bars.get(analysis.sections.get(section)?.start_bar).copied()
            })
            .or(part.map(|p| p.0))
            .unwrap_or(0.0)
    }

    /// Waar een opname die op `from` begint vanzelf stopt: aan het eind van het deel dat speelt.
    fn recording_end(&self, from: f64) -> f64 {
        let Some(s) = &self.game.song else { return 0.0 };
        s.map.part.filter(|p| !self.editor.rec_blank && from >= p.0 - 0.05 && from < p.1 - 0.05).map_or(s.analysis.duration, |p| p.1)
    }

    fn start_recording(&mut self, now: f64) {
        if self.editor.take.is_some() {
            return;
        }
        let Some(s) = &self.game.song else { return };
        let from = self.recording_start(&s.analysis);
        if from >= s.analysis.duration - 0.01 {
            self.toast_info(t!("Kies een startpunt vóór het einde van het liedje", "Pick a starting point before the end of the song"));
            return;
        }
        let count_in = if self.cfg.rec_count_in { s.analysis.beat_period() * 4.0 } else { 0.0 };
        self.editor.rec_page = if self.editor.rec_blank {
            0
        } else {
            s.map.slices.iter().rev().filter(|slice| slice.start < from).find_map(|slice| s.map.groups.get(slice.group).filter(|g| g.placed()).map(|g| g.page)).unwrap_or(0)
        };
        self.game.stop();
        self.editor.rec_drums.clear();
        self.editor.rec = Some(if self.cfg.rec_start_on_pad { Recording::on_first_pad(from) } else { Recording::new(from, now, count_in) });
        self.editor.rec_last_beat = None;
        self.editor.fx_engine.clear();
    }

    /// Een andere hand over `take` heen opnemen. Het liedje begint opnieuw, de opname licht mee op.
    pub(super) fn record_hand(&mut self, mut take: Take, blank: bool, now: f64) {
        let Some(s) = &self.game.song else { return };
        let count_in = if self.cfg.rec_count_in { s.analysis.beat_period() * 4.0 } else { 0.0 };
        // Speelt de cover maar een deel, dan begint de andere hand daar ook.
        let part = s.map.part.filter(|_| !blank).map_or(0.0, |p| p.0);
        let from = take.presses.iter().map(|p| p.0).find(|t| *t >= part - 0.05).unwrap_or(if part > 0.0 { part } else { take.from });
        self.game.stop();
        if let Some(a) = &self.game.audio {
            a.stop_all();
        }
        take.window = self.cfg.rec_together.clamp(record::TOGETHER_MIN, record::TOGETHER_MAX);
        self.editor.rec_blank = blank;
        self.editor.rec_last_beat = None;
        self.editor.rec_drums.clear();
        self.editor.fx_engine.clear();
        // Start bij eerste pad: het liedje wacht bij het eerste moment van de andere hand.
        let on_pad = self.cfg.rec_start_on_pad;
        self.editor.rec_page = take.page_at(if on_pad { from } else { take.from });
        self.editor.rec = Some(if on_pad { Recording::over_on_first_pad(take, from) } else { Recording::over(take, now, count_in) });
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
            let color = if color == map::PLAIN { REC_LIGHT } else { color };
            let fx = crate::lights::LightFx::new(crate::lights::Shape::Glow, color);
            self.editor.fx_engine.trigger(&fx, p.2, now, 1.0);
        }
    }

    /// De pads die je in deze opname al gedrukt hebt, op deze pagina (met de drums van nu).
    fn pressed_pads(&self, page: u8) -> Vec<Pad> {
        let Some(rec) = &self.editor.rec else { return Vec::new() };
        let kit = self.game.song.as_ref().and_then(|s| s.map.kit.as_ref());
        let drums = kit.into_iter().flat_map(|k| k.shown_pads()).filter(|(k, _)| self.editor.rec_drums.iter().any(|h| h.1 == *k)).map(|(_, p)| p.pad);
        rec.presses.iter().filter(|p| p.1 == page).map(|p| p.2).chain(drums).collect()
    }

    /// Songtijd van de opname (negatief tijdens het aftellen).
    fn rec_time(&self, now: f64) -> Option<f64> {
        let r = self.editor.rec.as_ref()?;
        Some(r.from + (now - r.play_at))
    }

    /// Het raster waar pads op komen als ze gelijk staan met het liedje.
    pub(super) fn rec_grid(&self) -> RecQuantize {
        if self.cfg.rec_quantize == RecQuantize::Off { RecQuantize::Half } else { self.cfg.rec_quantize }
    }

    /// Komen nieuwe opnames gelijk te staan met het liedje?
    fn rec_even(&self) -> bool {
        self.cfg.rec_even.unwrap_or(self.cfg.rec_quantize != RecQuantize::Off)
    }

    /// Alles wat bij het opnemen en nakijken klinkt meteen stil.
    pub(super) fn rec_silence(&self) {
        if let Some(a) = &self.game.audio {
            a.cancel_owner(OWNER_KIT);
            a.stop_all();
        }
    }

    /// Opname stoppen. Er wordt nog niets veranderd: pads en drums gaan samen naar het nakijkscherm,
    /// en pas bij Bewaren komen ze in de cover.
    pub(super) fn stop_recording(&mut self, now: f64) {
        let t = self.rec_time(now);
        let Some(rec) = self.editor.rec.take() else { return };
        self.rec_silence();
        self.editor.fx_engine.clear();
        let blank = self.editor.rec_blank;
        let played = std::mem::take(&mut self.editor.rec_drums);
        let (even, grid, end) = (self.rec_even(), self.rec_grid(), self.recording_end(rec.from));
        let Some(s) = &self.game.song else { return };
        let pads = s.map.kit.as_ref().map(|k| &k.pads[..]).unwrap_or_default();
        let drums: Vec<Stroke> = played.iter().filter_map(|&(t, k, strength)| pads.get(k).map(|p| Stroke { t, pad: p.pad, kind: p.kind, strength })).collect();
        if !rec.started || (!rec.has_pads() && drums.is_empty()) {
            // Niets gespeeld: een opname eronder blijft zoals hij was.
            self.toast_info(t!("Niets opgenomen", "Nothing recorded"));
            if let Some(take) = rec.punch.or(rec.over.filter(|t| t.cover.is_none() || t.hands() > 0)) {
                self.editor.take = Some(TakeReview::new(take, blank));
            }
            return;
        }
        let stop = t.unwrap_or(end).clamp(rec.from, end.max(rec.from));
        let take = rec.finish_with(stop, drums, &s.analysis, grid, even);
        let first = take.selected.or((!take.presses.is_empty()).then_some(0)).map(|i| take.presses[i].1);
        self.editor.rec_page = first.unwrap_or(0);
        self.editor.take = Some(TakeReview::new(take, blank));
        self.save_recording_draft();
    }

    // ---------- de drums van een opname die nog niet bewaard is ----------

    /// De opname waar je mee bezig bent en die nog niet in de cover staat.
    fn open_take(&self) -> Option<&Take> {
        match (&self.editor.rec, &self.editor.take) {
            (Some(r), _) if !self.editor.rec_blank => r.punch.as_ref().or(r.over.as_ref()),
            (None, Some(rv)) if !rv.blank => Some(&rv.take),
            _ => None,
        }
    }

    /// De drums zoals ze nu horen te klinken: bij het nakijken met je nieuwe slagen erin.
    pub(super) fn heard_kit(&self) -> Option<&Kit> {
        let here = self.tab == Tab::Studio && self.editor.sub == StudioTab::Record;
        self.editor.heard.as_ref().filter(|_| here).map(|h| &h.kit).or(self.game.song.as_ref()?.map.kit.as_ref())
    }

    /// De drums van de cover met die van deze opname erin, en hoeveel slagen dat er zijn.
    fn laid(&self, take: &Take) -> Option<(Kit, usize)> {
        let s = self.game.song.as_ref()?;
        let mut kit = s.map.kit.clone()?;
        let played: Vec<Hit> = take.drums.iter().filter_map(|d| Some((d.t, kit.drum_for(d.t, d.pad, d.kind)?, d.strength))).collect();
        let found = s.stems.as_ref().map_or(&[][..], |x| &x.hits);
        let n = kit.lay_take(&played, take.drum_span?, take.even, found, &s.analysis);
        (n > 0).then_some((kit, n))
    }

    /// Bijhouden wat je bij het nakijken hoort.
    fn heard_tick(&mut self) {
        let base = self.game.song.as_ref().and_then(|s| s.map.kit.as_ref());
        let Some((take, base)) = self.open_take().filter(|t| !t.drums.is_empty()).zip(base) else {
            self.editor.heard = None;
            return;
        };
        if self.editor.heard.as_ref().is_some_and(|h| h.drums == take.drums && h.span == take.drum_span && h.even == take.even && h.base == *base) {
            return;
        }
        let heard = self.laid(take).map(|(kit, _)| {
            let mine = |raw: f64, k: usize| kit.pads.get(k).is_some_and(|p| take.drums.iter().any(|d| d.t == raw && d.kind == p.kind));
            let own = kit.hits.iter().filter(|h| h.raw.is_some_and(|raw| mine(raw, h.pad))).map(|h| (h.time, h.pad)).collect();
            Heard { drums: take.drums.clone(), span: take.drum_span, even: take.even, base: base.clone(), kit, own }
        });
        self.editor.heard = heard;
    }

    /// Bewaar voor wisselen van liedje of versie het concept, zodat het later kan worden hervat.
    pub(super) fn settle_recording(&mut self, now: f64) {
        self.studio_stop(now);
        self.follow_cover();
        self.save_recording_draft();
        self.take_stop_play();
    }

    /// De nagekeken opname in de indeling zetten (of als nieuwe versie bij een lege Launchpad).
    pub(super) fn apply_take(&mut self) {
        self.follow_cover();
        let Some(rv) = self.editor.take.take() else { return };
        self.rec_silence();
        self.editor.fx_engine.clear();
        let take = &rv.take;
        if take.hands() > 0 {
            self.cfg.rec_together = take.window;
        }
        let cover = take.cover;
        // Met een andere hand erbij: klinkt wat samen is alleen als je alles samen drukt?
        let chord_play = (take.hands() > 0).then_some(if take.only_together { map::ChordPlay::All } else { map::ChordPlay::First });
        let laid = self.laid(take).filter(|_| !rv.blank);
        let done = take_text(take.played(), laid.as_ref().map_or(0, |l| l.1));
        let presses: Vec<(f64, u8, Pad)> = take.presses.iter().map(Press::plain).collect();
        if presses.is_empty() && laid.is_none() {
            self.clear_recording_draft(cover);
            self.toast_info(t!("Er stond niets meer in de opname · je cover is niet veranderd", "There was nothing left in the recording · your cover has not changed"));
            return;
        }
        if rv.blank {
            // Lege Launchpad: de opname wordt een nieuwe versie.
            let built =
                self.game.song.as_ref().and_then(|s| crate::song::SongMap::from_recording(&s.analysis, self.cfg.difficulty, &presses, take.end, RecordStyle { lights: false, ..self.cfg.rec_style }));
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
                    self.toast_good(tf!("Bewaard als '{}' · {}", "Saved as '{}' · {}", name, done));
                }
                None => {
                    self.editor.take = Some(rv);
                    self.toast_bad(t!("De opname kon niet bewaard worden", "The recording could not be saved"));
                }
            }
            return;
        }
        let rests = take.rests.clone();
        let end = take.end;
        let style = RecordStyle { lights: false, ..self.cfg.rec_style };
        let mut ok = false;
        // Pads en drums in één keer: de Studio maakt van alles wat in dit beeldje verandert één stap terug.
        if let Some(s) = &mut self.game.song {
            let end = end.min(s.analysis.duration);
            ok = presses.is_empty() || s.map.apply_take(&presses, &rests, end, &s.analysis, style);
            if ok && let Some((kit, _)) = laid {
                s.map.kit = Some(kit);
            }
            if ok && let Some(c) = chord_play {
                s.map.chord_play = c;
            }
            // Kwam er na het opnemen een drum op een pad van deze opname, dan verhuist dat stukje.
            let drums: Vec<Pad> = s.map.kit.iter().flat_map(|k| &k.pads).map(|p| p.pad).collect();
            for pad in drums.into_iter().filter(|_| ok && !presses.is_empty()) {
                s.map.make_room(pad, None);
            }
        }
        if ok {
            self.clear_recording_draft(cover);
            self.save_map();
            if let Some(s) = &self.game.song
                && self.versions.sync_active(&s.map)
            {
                self.versions_dirty = true;
            }
            self.editor.heard = None;
            self.game.reset();
            self.toast_good(tf!("Bewaard in je cover · {} · Ctrl+Z maakt het ongedaan", "Saved in your cover · {} · Ctrl+Z undoes it", done));
        } else {
            self.editor.take = Some(rv);
            self.toast_bad(t!("De opname kon niet bewaard worden", "The recording could not be saved"));
        }
    }

    fn update_recording(&mut self, now: f64) {
        let Some(s) = &self.game.song else { return };
        let beat = s.analysis.beat_period().max(0.1);
        let end = self.editor.rec.as_ref().map_or(0.0, |r| self.recording_end(r.from));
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
                let from = rec.from;
                self.play_for_recording(from);
            }
        }
        let Some(rec) = &self.editor.rec else { return };
        if rec.started && rec.from + (now - rec.play_at) >= end - 0.05 {
            self.stop_recording(now);
            return;
        }
        // De drums van de cover klinken mee, behalve die je nu zelf speelt.
        if rec.started && !self.editor.rec_blank {
            let t = rec.from + (now - rec.play_at);
            let mine: Vec<usize> = self.editor.rec_drums.iter().map(|h| h.1).collect();
            self.editor.kit_ahead = self.sound_hits(t, self.editor.kit_ahead, end, &|k| mine.contains(&k));
        }
        self.follow_first_hand(now);
    }

    /// Verkeerde pad gedrukt: de laatste druk weghalen en het liedje een paar tellen terugzetten,
    /// tot vlak vóór die druk, zodat je hem meteen opnieuw kunt doen.
    pub(super) fn rec_back(&mut self, now: f64) {
        let Some(s) = &self.game.song else { return };
        let lead = (s.analysis.beat_period() * 2.0).max(0.8);
        let Some(rec) = &mut self.editor.rec else { return };
        if !rec.started {
            return;
        }
        // Was het laatste een drumslag, dan gaat die weg.
        let press = rec.presses.last().map_or(f64::NEG_INFINITY, |p| p.3.raw.unwrap_or(p.0));
        let (target, pad) = match self.editor.rec_drums.last().filter(|h| h.0 > press) {
            Some(&(t, k, _)) => {
                self.editor.rec_drums.pop();
                let pad = s.map.kit.as_ref().and_then(|kit| kit.pads.get(k)).map(|p| p.pad);
                ((t - lead).max(press + 0.05).max(rec.from).min(t), pad)
            }
            None => match rec.undo_last(lead) {
                Some((target, p)) => (target, Some(p.2)),
                None => {
                    self.toast_info(t!("Nog niets om weg te halen", "Nothing to remove yet"));
                    return;
                }
            },
        };
        // De opnameklok en het geluid samen terugzetten.
        rec.play_at = now - (target - rec.from);
        if let Some(under) = &rec.over {
            rec.shown = under.presses.partition_point(|p| p.0 < target);
        }
        self.editor.rec_drums.retain(|h| h.0 < target);
        self.rec_silence();
        self.play_for_recording(target);
        self.toast_info(tf!("{} weggehaald · verder vanaf {}", "{} removed · continuing from {}", pad.map(pad_view::pad_name).unwrap_or_default(), fmt_time(target)));
    }

    /// Start bij eerste pad: deze druk start het liedje en is zelf de eerste opgenomen druk.
    fn rec_begin(&mut self, now: f64) {
        if let Some(rec) = &mut self.editor.rec
            && rec.start_at_pad(now)
        {
            let from = rec.from;
            self.play_for_recording(from);
        }
    }

    fn rec_press(&mut self, pad: Pad, strength: f32, now: f64, join: bool) {
        // Bovenrij ← (derde knop): vorige druk weg.
        if pad.top_index() == Some(REC_BACK_BUTTON) {
            self.rec_back(now);
            return;
        }
        if let Some(i) = pad.right_index() {
            if self.editor.rec.as_ref().is_some_and(|r| r.over.is_some()) {
                self.toast_info(t!("De pagina's wisselen vanzelf mee met je eerste hand", "The pages follow your first hand by themselves"));
                return;
            }
            self.editor.rec_page = i.min(map::MAX_PAGES - 1);
            return;
        }
        let blank = self.editor.rec_blank;
        let kit_hit = self.game.song.as_ref().filter(|_| !blank).and_then(|s| s.map.kit_pad_at(pad));
        if let Some(k) = kit_hit {
            // Een drum klinkt meteen en wacht nergens op; hij knipt het liedje ook niet.
            let rec = self.editor.rec.as_ref();
            let t = rec.filter(|r| r.wait_pad || r.started).map(|r| if r.started { r.from + (now - r.play_at) } else { r.from });
            self.game.play_kit_press(k, strength, t, true);
            self.rec_begin(now);
            if let Some(rec) = self.editor.rec.as_ref().filter(|r| r.started) {
                self.editor.rec_drums.push((rec.from + (now - rec.play_at), k, strength));
            }
            return;
        }
        let Some(s) = &self.game.song else { return };
        if (!blank && s.map.in_kit_zone(pad)) || !pad.is_grid() {
            return;
        }
        self.rec_begin(now);
        let Some(s) = &self.game.song else { return };
        let Some(t) = self.rec_time(now) else { return };
        let page = self.editor.rec_page;
        let started = self.editor.rec.as_ref().is_some_and(|r| r.started);
        if started
            && let Some(rec) = &mut self.editor.rec
            && !(join && rec.join_last(page, pad))
        {
            // Precies wanneer je drukt; gelijk zetten met het liedje gebeurt bij het nakijken.
            rec.press(&s.analysis, t, page, pad, RecQuantize::Off);
        }
    }

    pub(super) fn record_view(&mut self, ui: &mut egui::Ui, now: f64) {
        self.update_recording(now);
        self.heard_tick();
        if self.editor.rec.is_none() && self.editor.take.is_some() {
            self.take_view(ui, now);
            self.save_recording_draft();
            return;
        }
        let recording = self.editor.rec.is_some();
        for ev in std::mem::take(&mut self.studio_events).into_iter().filter(|e| e.pressed) {
            let strength = f32::from(ev.velocity.max(1)) / 127.0;
            if recording {
                self.rec_press(ev.pad, strength, now, false);
            } else {
                self.rec_try(ev.pad, strength, now);
            }
        }
        // Je drums horen bij waar je in het liedje bent.
        let at = match &self.editor.rec {
            Some(r) if r.started => self.rec_time(now),
            Some(r) => Some(r.from),
            None => self.game.song.as_ref().map(|s| self.recording_start(&s.analysis)),
        };
        self.show_set(at.unwrap_or(0.0));
        self.rec_song(ui, now);
        ui.add_space(12.0);

        let avail = ui.available_size();
        let grid = (avail.y - 4.0).min(avail.x * 0.5).clamp(200.0, 560.0);
        let frame = self.rec_screen(now);
        let mut pressed = Vec::new();
        ui.horizontal_top(|ui| {
            // De namen van je drums staan alleen op het scherm.
            let kit = self.game.song.as_ref().and_then(|s| s.map.kit.as_ref()).filter(|_| !self.editor.rec_blank);
            let names: Vec<(Pad, String)> = kit.into_iter().flat_map(|k| k.shown_pads()).map(|(_, p)| (p.pad, shown_name(&p.name))).collect();
            let name = |p: Pad| names.iter().find(|n| n.0 == p).map(|n| n.1.clone());
            pressed = pad_view::launchpad(ui, &frame, grid, &mut self.editor.rec_pad_state, &PadOptions { pad_name: Some(&name), ..Default::default() }).pressed;
            ui.add_space(12.0);
            ui.vertical(|ui| {
                ui.set_width(ui.available_width());
                egui::ScrollArea::vertical().id_salt("rec_side").auto_shrink([false, false]).show(ui, |ui| {
                    if self.editor.rec.is_some() {
                        self.rec_live(ui, now);
                    } else {
                        self.rec_ready(ui, now);
                    }
                });
            });
        });
        // Met de muis kan maar één pad tegelijk: Shift+klik zet de pad bij de vorige druk.
        let join = ui.input(|i| i.modifiers.shift);
        for p in pressed {
            if recording {
                self.rec_press(p, 0.9, now, join);
            } else {
                self.rec_try(p, 0.9, now);
            }
        }
    }

    /// Nog niet aan het opnemen: een drum laten horen, zodat je kunt oefenen.
    fn rec_try(&mut self, pad: Pad, strength: f32, now: f64) {
        let kit = self.game.song.as_ref().and_then(|s| s.map.kit.as_ref()).filter(|_| !self.editor.rec_blank);
        let Some((k, lights)) = kit.and_then(|kit| kit.pad_at(pad).map(|k| (k, kit.pads[k].lights.clone()))) else { return };
        self.game.play_kit_sound(k, strength);
        self.editor.fx_engine.trigger_layers(&lights, pad, now, 1.0);
    }

    /// Het hele liedje met waar je begint of bent. Klikken kiest het startpunt.
    fn rec_song(&mut self, ui: &mut egui::Ui, now: f64) {
        let Some(s) = &self.game.song else { return };
        let rec = self.editor.rec.as_ref();
        let start = self.recording_start(&s.analysis);
        let cursor = rec.map_or(start, |r| if r.started { self.rec_time(now).unwrap_or(r.from) } else { r.from });
        let range = rec.map(|r| (r.from, cursor.max(r.from)));
        let presses: Vec<Press> = rec.map(|r| r.presses.iter().chain(r.over.iter().flat_map(|t| &t.presses)).copied().collect()).unwrap_or_default();
        // Ook terwijl het liedje op je eerste druk wacht, kun je nog ergens anders beginnen.
        let movable = rec.is_none_or(|r| r.wait_pad && r.punch.is_none());
        let time = format!("{} / {}", fmt_precise(cursor), fmt_precise(s.analysis.duration));
        let text = if movable { tf!("Begint op {} · klik in het liedje om ergens anders te beginnen", "Starts at {} · click in the song to start somewhere else", time) } else { time };
        ui.add(egui::Label::new(theme::small_label(text)).truncate());
        let Some(time) = recording_overview(ui, &s.analysis, cursor, range, &presses, rec.is_some(), movable) else { return };
        match &mut self.editor.rec {
            Some(r) => {
                r.wait_at(time);
                if let Some(page) = r.over.as_ref().map(|t| t.page_at(r.from)) {
                    self.editor.rec_page = page;
                }
            }
            None => self.editor.rec_cursor = Some(time),
        }
    }

    /// Wat de Launchpad laat zien. Opnemen doe je op een donkere Launchpad: geen indeling en geen
    /// lichteffecten, alleen de pads die je al gedrukt hebt zijn wit. Bij "Andere hand" zie je ook waar je eerste
    /// hand speelt; daar speel je immers overheen.
    fn rec_screen(&mut self, now: f64) -> Frame {
        let mut frame = Frame::default();
        let Some(s) = &self.game.song else { return frame };
        let (page, blank) = (self.editor.rec_page, self.editor.rec_blank);
        let drums: Vec<(Pad, Rgb)> = s.map.kit.iter().filter(|_| !blank).flat_map(|k| k.shown_pads()).map(|(_, p)| (p.pad, p.color.scale(0.25))).collect();
        let Some(rec) = &self.editor.rec else {
            // Klaar om te beginnen: op het scherm zie je waar je drums liggen, de Launchpad blijft donker.
            let mut device = Frame::default();
            self.editor.fx_engine.render(&mut device, now, None);
            self.studio_frame = Some(device);
            for (pad, c) in drums {
                frame.set(pad, c);
            }
            self.editor.fx_engine.render(&mut frame, now, None);
            return frame;
        };
        let mut extra: Vec<(Pad, Rgb)> = Vec::new();
        if let Some(under) = &rec.over {
            for p in under.presses.iter().filter(|p| p.1 == page) {
                let c = self.take_look(blank, p).0;
                let c = if c == map::PLAIN { Rgb::new(150, 150, 160) } else { c };
                frame.set(p.2, c.scale(0.2));
            }
            // Je drums liggen er ook: die speel je met deze hand.
            for (pad, c) in drums {
                frame.set(pad, c);
                extra.push((pad, c));
            }
            // Wacht het liedje op je eerste druk, dan knippert wat de eerste hand daar speelt.
            if rec.wait_pad {
                let pulse = 0.35 + 0.65 * (0.5 + 0.5 * (now * 5.0).sin() as f32);
                for p in under.presses.iter().filter(|p| (p.0 - rec.from).abs() < 1e-6 && p.1 == page) {
                    frame.set(p.2, REC_LIGHT.scale(pulse));
                    extra.push((p.2, REC_LIGHT.scale(pulse)));
                }
            }
        }
        let hand = rec.over.is_some();
        let white = self.pressed_pads(page);
        if hand {
            self.editor.fx_engine.render(&mut frame, now, None);
        }
        for pad in white {
            frame.set(pad, REC_LIGHT);
            extra.push((pad, REC_LIGHT));
        }
        self.studio_frame = Some(if hand { self.studio_device(&frame, page, false, &extra, now) } else { frame.clone() });
        frame
    }

    /// Klaar om op te nemen: de grote knop, hoe het liedje begint, en welke drums je hebt.
    fn rec_ready(&mut self, ui: &mut egui::Ui, now: f64) {
        #[derive(PartialEq)]
        enum Act {
            Start,
            Resume(f64),
            OtherHand,
            Cancel,
            Drums,
        }
        let mut act = None;
        let blank = self.editor.rec_blank;
        let Some(s) = &self.game.song else { return };
        let resume = s.map.recording_resume_at(s.analysis.duration).filter(|_| !blank);
        let placed = !blank && s.map.groups.iter().any(|g| g.placed());
        let drums: Vec<(String, Pad, Rgb)> = s.map.kit.iter().filter(|_| !blank).flat_map(|k| k.shown_pads()).map(|(_, p)| (shown_name(&p.name), p.pad, p.color)).collect();
        let no_kit = s.map.kit.is_none();

        theme::card(ui, |ui| {
            ui.set_width(ui.available_width());
            if blank {
                ui.horizontal(|ui| {
                    ui.label(theme::strong(t!("Nieuwe cover op een lege Launchpad", "New cover on an empty Launchpad")));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if theme::icon_button(ui, icon::CLOSE, t!("Annuleren", "Cancel")).clicked() {
                            act = Some(Act::Cancel);
                        }
                    });
                });
                ui.add_space(8.0);
            }
            if big_record_button(ui, t!("Opnemen", "Record"), false, now) {
                act = Some(Act::Start);
            }
            if resume.is_some() || placed {
                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    if let Some(from) = resume {
                        let r = theme::button(ui, icon::RECORD, &tf!("Verder vanaf {}", "Continue from {}", fmt_time(from)));
                        if r.on_hover_text(t!("Neem verder op waar je vorige opname stopte", "Carry on recording where your last recording stopped")).clicked() {
                            act = Some(Act::Resume(from));
                        }
                    }
                    if placed {
                        let r = theme::button(ui, icon::LAYERS, t!("Andere hand opnemen", "Record other hand"));
                        let tip = t!(
                            "Speel je andere hand over deze cover heen. Het liedje begint opnieuw en de pads van de cover lichten mee op.\nWat je (bijna) tegelijk drukt, komt vanzelf bij elkaar.",
                            "Play your other hand over this cover. The song starts again and the pads of the cover light up along with it.\nWhat you press at (almost) the same time is put together by itself."
                        );
                        if r.on_hover_text(tip).clicked() {
                            act = Some(Act::OtherHand);
                        }
                    }
                });
            }
            ui.add_space(12.0);
            ui.label(theme::small_label(t!("Het liedje begint", "The song starts")));
            ui.add_space(2.0);
            let cur = if self.cfg.rec_start_on_pad { 2 } else { usize::from(self.cfg.rec_count_in) };
            let names = [t!("Meteen", "Right away"), t!("Na aftellen", "After a count-in"), t!("Bij je eerste pad", "On your first pad")];
            let tips = [
                "",
                t!("Eerst één maat tikken", "One bar of clicks first"),
                t!("Het liedje wacht op je. Je eerste druk telt meteen mee", "The song waits for you. Your first press counts right away"),
            ];
            if let Some(i) = theme::segmented(ui, &names, cur, &tips) {
                (self.cfg.rec_count_in, self.cfg.rec_start_on_pad) = (i == 1, i == 2);
            }
            ui.add_space(8.0);
            let mut even = self.rec_even();
            if option_row(ui, t!("Gelijk met het liedje", "In time with the song"), even_tip(), false, |ui| theme::toggle(ui, &mut even).changed()) {
                self.cfg.rec_even = Some(even);
            }
            theme::fold(ui, "rec_more", t!("Meer", "More"), "", false, |ui| self.rec_more(ui, blank));
        });
        ui.add_space(12.0);

        theme::card(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(theme::strong(t!("Zo werkt het", "How it works")));
            ui.add_space(4.0);
            let steps = [
                t!("Druk op Opnemen en speel mee, met je pads en je drums samen.", "Press Record and play along, pads and drums together."),
                t!("Stop en luister terug.", "Stop and listen back."),
                t!("Tevreden? Bewaren. Anders begin je gewoon opnieuw.", "Happy? Save it. Otherwise simply start over."),
            ];
            for (i, text) in steps.into_iter().enumerate() {
                ui.horizontal(|ui| {
                    ui.label(theme::strong((i + 1).to_string()).color(theme::ACCENT()));
                    ui.add(egui::Label::new(theme::dim(text)).wrap());
                });
            }
        });
        if !blank {
            ui.add_space(12.0);
            theme::card(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.label(theme::strong(t!("Jouw drums", "Your drums")));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if theme::button(ui, icon::DRUM, if drums.is_empty() { t!("Drums kiezen", "Choose drums") } else { t!("Aanpassen", "Change") }).clicked() {
                            act = Some(Act::Drums);
                        }
                    });
                });
                if drums.is_empty() {
                    let text = if no_kit {
                        t!("Wil je de kick en snare zelf spelen? Kies ze eerst bij Drums.", "Want to play the kick and snare yourself? Choose them in Drums first.")
                    } else {
                        t!("In dit stuk van het liedje heb je nog geen drums.", "You have no drums in this part of the song yet.")
                    };
                    ui.add(egui::Label::new(theme::dim(text)).wrap());
                    return;
                }
                ui.add_space(4.0);
                // Een drumkit kan 32 pads hebben: dan is een lijst geen hulp meer.
                const MOST: usize = 12;
                ui.horizontal_wrapped(|ui| {
                    for (name, pad, color) in drums.iter().take(MOST) {
                        theme::chip(ui, theme::led(*color), &format!("{name}  {}", pad_view::pad_name(*pad)));
                    }
                    if drums.len() > MOST {
                        ui.label(theme::dim(format!("+{}", drums.len() - MOST)));
                    }
                });
            });
        }
        match act {
            Some(Act::Start) => self.start_recording(now),
            Some(Act::Resume(from)) => {
                self.editor.rec_cursor = Some(from);
                self.start_recording(now);
            }
            Some(Act::OtherHand) => {
                if let Some(take) = self.cover_take() {
                    self.record_hand(take, false, now);
                }
            }
            Some(Act::Cancel) => self.editor.rec_blank = false,
            Some(Act::Drums) => self.set_studio_tab(StudioTab::Drums),
            None => {}
        }
    }

    /// Wat je zelden verandert: waar je begint, het raster en de kleur van nieuwe pads.
    fn rec_more(&mut self, ui: &mut egui::Ui, blank: bool) {
        if !blank && let Some(s) = &self.game.song {
            let start = |i: usize| s.analysis.bars.get(i).copied().unwrap_or(0.0);
            let names: Vec<(Option<usize>, String)> = std::iter::once((None, t!("Begin", "Beginning").to_string()))
                .chain(s.analysis.sections.iter().enumerate().map(|(i, sec)| (Some(i), format!("{} · {}", super::deck::section_label(&sec.name), fmt_time(start(sec.start_bar))))))
                .collect();
            let cur = match self.editor.rec_cursor {
                Some(t) => fmt_precise(t),
                None => names.iter().find(|(i, _)| *i == self.editor.rec_section).map(|(_, n)| n.clone()).unwrap_or_default(),
            };
            let mut pick = None;
            option_row(ui, t!("Beginnen vanaf", "Start from"), "", false, |ui| {
                theme::dropdown(ui, "rec_from", &cur, 170.0, |ui| {
                    for (i, name) in &names {
                        if ui.selectable_label(*i == self.editor.rec_section && self.editor.rec_cursor.is_none(), name).clicked() {
                            pick = Some(*i);
                            ui.close();
                        }
                    }
                });
                false
            });
            if let Some(i) = pick {
                (self.editor.rec_section, self.editor.rec_cursor) = (i, None);
            }
        }
        let grids = [RecQuantize::Half, RecQuantize::Beat];
        let cur = usize::from(self.rec_grid() == RecQuantize::Beat);
        let tip = t!("Waar je pads op komen als ze gelijk staan met het liedje", "Where your pads land when they are in time with the song");
        option_row(ui, t!("Pads komen op de", "Pads land on the"), tip, false, |ui| {
            if let Some(i) = theme::segmented(ui, &grids.map(RecQuantize::name), cur, &[]) {
                // De keuze voor wel of niet gelijk zetten staat los van het raster.
                self.cfg.rec_even = Some(self.rec_even());
                self.cfg.rec_quantize = grids[i];
            }
            false
        });
        ui.add_space(4.0);
        ui.label(theme::small_label(t!("Kleur van nieuwe pads", "Colour of new pads")));
        ui.horizontal_wrapped(|ui| {
            let st = &mut self.cfg.rec_style;
            let cur = match st.color {
                RecColor::Plain => 0,
                RecColor::Own(_) => 1,
                RecColor::Sections => 2,
            };
            let names = [t!("Rustig", "Plain"), t!("Eigen kleur", "Own colour"), t!("Per deel", "Per part")];
            let tips = [
                t!("Eén rustige kleur; kleur ze later zelf", "One plain colour; colour them yourself later"),
                t!("Alle nieuwe pads in de kleur die je kiest", "All new pads in the colour you pick"),
                t!("Elk deel van het liedje een eigen kleur", "A colour for each part of the song"),
            ];
            if let Some(i) = theme::segmented(ui, &names, cur, &tips) {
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
        });
    }

    /// Er wordt opgenomen: stoppen, hoe laat het is en hoeveel je al speelde.
    fn rec_live(&mut self, ui: &mut egui::Ui, now: f64) {
        let Some(rec) = &self.editor.rec else { return };
        let Some(s) = &self.game.song else { return };
        let t = rec.from + (now - rec.play_at);
        let hits = self.editor.rec_drums.len();
        let mine = rec.presses.iter().filter(|p| p.0 >= rec.from - 1e-9).count();
        let can_back = rec.started && (!rec.presses.is_empty() || hits > 0);
        let (started, waiting, over, punch) = (rec.started, rec.wait_pad, rec.over.is_some(), rec.punch.is_some());
        let section = s.analysis.section_at_bar(s.analysis.bar_at(t.max(0.0))).and_then(|i| s.analysis.sections.get(i)).map(|x| super::deck::section_label(&x.name)).unwrap_or_default();
        let left = ((rec.play_at - now) / s.analysis.beat_period().max(0.1)).ceil().max(1.0);
        let (mut stop, mut back) = (false, false);
        theme::card(ui, |ui| {
            ui.set_width(ui.available_width());
            stop = big_record_button(ui, t!("Stop", "Stop"), true, now);
            ui.add_space(12.0);
            if waiting {
                big_number(ui, t!("Klaar", "Ready"), theme::REC);
                let text = if over {
                    t!("Druk op een pad: dan begint het liedje. Wat knippert, speelt je eerste hand daar.", "Press a pad and the song starts. The blinking pads are what your first hand plays there.")
                } else {
                    t!("Druk op een pad: dan begint het liedje.", "Press a pad and the song starts.")
                };
                ui.add(egui::Label::new(theme::dim(text)).wrap());
                return;
            }
            if !started {
                big_number(ui, &format!("{left:.0}"), theme::REC);
                ui.label(theme::dim(t!("Aftellen…", "Counting in…")));
                return;
            }
            ui.horizontal(|ui| {
                let (r, _) = ui.allocate_exact_size(Vec2::splat(12.0), Sense::hover());
                ui.painter().circle_filled(r.center(), 5.0, theme::REC.gamma_multiply(0.5 + 0.5 * ((now * 4.0).sin() as f32).abs()));
                ui.label(theme::strong(t!("Opname loopt", "Recording")).color(theme::REC));
                ui.label(theme::dim(section));
            });
            big_number(ui, &fmt_precise(t.max(0.0)), theme::TEXT());
            let played = take_text(mine, hits);
            ui.label(if played.is_empty() { theme::dim(t!("Speel maar mee", "Play along")) } else { theme::strong(played) });
            if over || punch {
                ui.add_space(4.0);
                let text = if over {
                    t!("Je andere hand · de eerste licht mee op", "Your other hand · the first one lights up along with it")
                } else {
                    t!("Opnieuw inspelen · wat na je stop komt, blijft staan", "Playing it again · what comes after you stop stays as it was")
                };
                ui.add(egui::Label::new(theme::small_label(text)).wrap());
            }
            ui.add_space(12.0);
            ui.add_enabled_ui(can_back, |ui| {
                let tip = t!(
                    "Verkeerde pad? Haalt je laatste druk of drumslag weg en spoelt een paar tellen terug,\nzodat je hem meteen opnieuw doet.\nOok met Backspace, Ctrl+Z of ← op de Launchpad",
                    "Wrong pad? Removes your last press or drum hit and goes back a few beats,\nso you can do it again right away.\nAlso with Backspace, Ctrl+Z or ← on the Launchpad"
                );
                back = theme::button(ui, icon::UNDO, t!("Laatste druk weg", "Undo last press")).on_hover_text(tip).clicked();
            });
        });
        ui.add_space(12.0);
        let hint = t!("Meer pads tegelijk mag (met de muis: Shift+klik). Esc = stoppen.", "You can press several pads at once (with the mouse: Shift+click). Esc = stop.");
        ui.add(egui::Label::new(theme::small_label(hint)).wrap());
        if back {
            self.rec_back(now);
        } else if stop {
            self.stop_recording(now);
        }
    }

    // =====================================================================
    // Drums
    // =====================================================================

    pub(super) fn kit_settings(&mut self, ui: &mut egui::Ui) {
        let mut save = false;
        let mut rebuild: Option<Zone> = None;
        let mut remove = false;
        let mut separate: Option<bool> = None;
        let mut from_song = None;
        let has_stems = self.game.song.as_ref().is_some_and(|s| s.stems.is_some());
        let melody_only;
        {
            let Some(kit) = self.game.song.as_mut().and_then(|s| s.map.kit.as_mut()) else { return };
            theme::section(ui, t!("Drumkit", "Drum kit"), |ui| {
                let hits = if kit.hits.is_empty() { t!("geen slagen aangewezen", "no hits pointed out").to_string() } else { tf!("{} slagen aangewezen", "{} hits pointed out", kit.hits.len()) };
                ui.label(theme::dim(format!("{} · {hits} · {}", count(kit.pads.len(), "pad", "pads"), kit.zone.name())));
                ui.add_space(8.0);
                let tip = t!(
                    "De pads van het liedje spelen zonder drums, zodat jij de drums speelt. De eerste keer worden de drums uit het liedje gehaald (duurt even).",
                    "The song's pads play without drums, so that you play them. The first time the drums are taken out of the song (takes a moment)."
                );
                let mut on = kit.melody_only;
                if option_row(ui, t!("Liedje zonder drums", "Song without drums"), tip, false, |ui| theme::toggle(ui, &mut on).changed()) {
                    if on && !has_stems {
                        separate = Some(true);
                    } else {
                        kit.melody_only = on;
                        save = true;
                    }
                }
                let mut on = kit.guide_hits;
                let tip = t!("Drumpads lichten op vlak voordat een slag komt", "Drum pads light up just before a hit comes");
                if option_row(ui, t!("Drums aanwijzen", "Point out the drums"), tip, false, |ui| theme::toggle(ui, &mut on).changed()) {
                    if kit.hits.is_empty() && !has_stems {
                        separate = Some(false);
                    } else {
                        kit.guide_hits = on;
                        save = true;
                    }
                }
                let tip = t!("Jij speelt alleen de melodie, de drums gaan vanzelf", "You only play the melody, the drums play by themselves");
                save |= option_row(ui, t!("PadPlay speelt de drums", "PadPlay plays the drums"), tip, false, |ui| theme::toggle(ui, &mut kit.auto_drums).changed());
                let mut on = kit.pads.iter().any(|p| matches!(p.source, KitSource::Stem { .. }));
                let tip = t!(
                    "Elke drumpad krijgt een slag van dit liedje zelf. Klinkt het mooist als het liedje met de AI gesplitst is",
                    "Every drum pad gets a hit from this song itself. Sounds best when the song was split with the AI"
                );
                if option_row(ui, t!("Klanken uit het liedje", "Sounds from the song"), tip, false, |ui| theme::toggle(ui, &mut on).changed()) {
                    from_song = Some(on);
                }
                ui.add_space(8.0);
                ui.horizontal_wrapped(|ui| {
                    theme::dropdown(ui, "kit_zone", self.cfg.kit_zone.name(), 170.0, |ui| {
                        for z in Zone::ALL {
                            if ui.selectable_label(self.cfg.kit_zone == z, z.name()).clicked() {
                                self.cfg.kit_zone = z;
                                ui.close();
                            }
                        }
                    });
                    if theme::button(ui, icon::SYNC, t!("Opnieuw maken", "Make again"))
                        .on_hover_text(t!("Kit en indeling opnieuw maken op deze plek", "Make the kit and layout again in this spot"))
                        .clicked()
                    {
                        rebuild = Some(self.cfg.kit_zone);
                    }
                    if theme::button(ui, icon::DELETE, t!("Verwijderen", "Delete")).clicked() {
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
        let voices = s.stems.as_ref().map(|x| x.heard(s.analysis.duration).voices());
        let Some(kit) = s.map.kit.as_mut() else { return };
        if !from_song {
            crate::song::kit::built_in_sounds(kit);
        } else if let Some(voices) = voices {
            if crate::song::kit::sounds_from_song(kit, &voices) == 0 {
                self.toast_info(t!("Geen duidelijke drums gevonden in dit liedje", "No clear drums found in this song"));
                return;
            }
        } else {
            self.editor.kit_from_song = true;
            self.start_separation(None, false);
            return;
        }
        s.load_sounds();
        self.save_map();
        self.game.refresh_buffers();
    }

    pub(super) fn kit_pad_editor(&mut self, ui: &mut egui::Ui, now: f64) {
        let Some(k) = self.editor.kit_sel else {
            theme::card(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(theme::strong(t!("Kies een drumpad", "Pick a drum pad")));
                ui.label(theme::small_label(t!("Stel naam, soort, volume, kleur, licht en geluid per pad in.", "Set the name, type, volume, colour, light and sound per pad.")));
            });
            return;
        };
        let mut save = false;
        let mut audition = false;
        let mut resynth = false;
        let mut need_separation = false;
        let mut no_sample = false;
        let had_cut;
        let mut new_file: Option<std::path::PathBuf> = None;
        let mut new_fx: Option<crate::lights::LightFx> = None;
        let drum_presets: Vec<&presets::Preset> = presets::all().iter().filter(|p| matches!(p.category, Category::Drums | Category::Rings | Category::Lines)).collect();
        {
            let Some(s) = self.game.song.as_mut() else { return };
            let dur = s.analysis.duration;
            had_cut = s.cut(k).map(|c| c.id);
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
                        ui.label(theme::strong(format!("{} · pad {}", shown_name(&kp.name), pad_view::pad_name(kp.pad))));
                        ui.label(theme::small_label(shown_name(kp.kind.name())));
                    });
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if theme::button(ui, icon::PLAY, t!("Horen", "Hear")).clicked() {
                            audition = true;
                        }
                    });
                });
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    ui.label(theme::overline(t!("Naam", "Name")));
                    let mut name = shown_name(&kp.name);
                    if ui.add(egui::TextEdit::singleline(&mut name).desired_width(160.0)).changed() {
                        kp.name = name;
                        save = true;
                    }
                    ui.add_space(8.0);
                    ui.label(theme::overline(t!("Soort", "Type")));
                    let before = kp.kind;
                    egui::ComboBox::from_id_salt("kit_kind").icon(theme::caret).width(110.0).selected_text(shown_name(kp.kind.name())).show_ui(ui, |ui| {
                        for kind in DrumKind::ALL {
                            ui.selectable_value(&mut kp.kind, kind, shown_name(kind.name()));
                        }
                    });
                    if kp.kind != before {
                        save = true;
                    }
                });
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    ui.label(theme::overline(t!("Volume", "Volume")));
                    if ui.add(egui::Slider::new(&mut kp.gain, 0.0..=1.5).custom_formatter(|v, _| format!("{:.0}%", v * 100.0))).changed() {
                        save = true;
                    }
                });
                ui.add_space(6.0);
                ui.label(theme::overline(t!("Kleur", "Colour")));
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(3.0, 3.0);
                    for kind in DrumKind::ALL {
                        let c = crate::song::kit::kind_color(kind);
                        if theme::swatch(ui, theme::led(c), kp.color == c, 22.0).on_hover_text(shown_name(kind.name())).clicked() {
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
                ui.label(theme::overline(t!("Geluid", "Sound")));
                let src = match kp.source {
                    KitSource::Synth { .. } => 0,
                    KitSource::Stem { .. } => 1,
                    KitSource::File { .. } => 2,
                };
                ui.horizontal_wrapped(|ui| {
                    if theme::pill(ui, t!("Ingebouwd", "Built-in"), src == 0)
                        .on_hover_text(t!("Schone drumklank, te stemmen en korter of langer te maken", "Clean drum sound that you can tune and make shorter or longer"))
                        .clicked()
                        && src != 0
                    {
                        let sound = crate::song::kit::main_sound(kp.kind);
                        kp.source = KitSource::synth(sound);
                        kp.name = crate::song::kit::synth_name(sound, 0.0);
                        resynth = true;
                        save = true;
                    }
                    if theme::pill(ui, t!("Uit het liedje", "From the song"), src == 1)
                        .on_hover_text(t!("Een slag van deze soort uit de drums van het liedje (klinkt minder schoon)", "A hit of this type from the song's drums (sounds less clean)"))
                        .clicked()
                        && src != 1
                    {
                        match s.stems.as_ref().map(|x| x.heard(dur).main_voice(kp.kind)) {
                            Some(Some(v)) => {
                                kp.source = KitSource::Stem { start: v.start, end: v.end };
                                save = true;
                                audition = true;
                            }
                            Some(None) => no_sample = true,
                            None => need_separation = true,
                        }
                    }
                    if theme::pill(ui, t!("Eigen bestand", "Your own file"), src == 2).on_hover_text("wav, mp3, flac… (max. 12 s)").clicked() {
                        new_file = super::dialog::open(t!("Geluid kiezen", "Choose a sound"), &[(t!("Geluid", "Sound"), &crate::audio::decode::AUDIO_EXTENSIONS)]);
                    }
                });
                ui.add_space(4.0);
                match &mut kp.source {
                    KitSource::Synth { sound, tune, decay } => {
                        let before = (*sound, *tune);
                        egui::ComboBox::from_id_salt("kit_sound").icon(theme::caret).width(180.0).height(420.0).selected_text(shown_name(sound.name())).show_ui(ui, |ui| {
                            for kind in DrumKind::ALL {
                                ui.label(theme::overline(&shown_name(kind.name())));
                                for s in crate::audio::drums::DrumSound::ALL.into_iter().filter(|s| s.kind() == kind) {
                                    ui.selectable_value(sound, s, shown_name(s.name()));
                                }
                            }
                        });
                        ui.horizontal(|ui| {
                            ui.label(theme::small_label(t!("Toonhoogte", "Pitch")));
                            let r = ui.add(egui::Slider::new(tune, -12.0..=12.0).step_by(1.0).custom_formatter(|v, _| if v == 0.0 { t!("normaal", "normal").into() } else { format!("{v:+.0}") }));
                            if r.changed() {
                                save = true;
                            }
                            if r.drag_stopped() || (r.changed() && !r.dragged()) {
                                resynth = true;
                            }
                        });
                        ui.horizontal(|ui| {
                            ui.label(theme::small_label(t!("Lengte", "Length")));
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
                    KitSource::Stem { .. } if had_cut.is_some() => {
                        ui.label(theme::small_label(t!("Zoals je hem bij Samples maakte", "The way you made it in Samples")));
                    }
                    KitSource::Stem { start, end } => {
                        ui.label(theme::small_label(tf!("Uit het liedje · {} · {:.0} ms", "From the song · {} · {:.0} ms", fmt_time(*start), (*end - *start) * 1000.0)));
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
                            ui.label(theme::small_label(t!("Lengte", "Length")));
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
                            ui.label(theme::small_label(tf!("Eigen geluid · {}", "Your own sound · {}", path.file_name().map(|f| f.to_string_lossy().to_string()).unwrap_or_default())));
                            if ui.small_button(t!("Ander bestand…", "Other file…")).clicked() {
                                new_file = super::dialog::open(t!("Geluid kiezen", "Choose a sound"), &[(t!("Geluid", "Sound"), &crate::audio::decode::AUDIO_EXTENSIONS)]);
                            }
                        });
                    }
                }
                ui.add_space(8.0);
                ui.label(theme::overline(t!("Lichteffect", "Light effect")));
                let cur = kp.lights.first().and_then(presets::matching).map(|p| p.name.clone()).unwrap_or_else(|| kp.lights.first().map(|f| f.summary()).unwrap_or_else(|| t!("Geen", "None").into()));
                egui::ComboBox::from_id_salt("kit_fx").icon(theme::caret).width(ui.available_width().min(260.0)).height(360.0).selected_text(cur).show_ui(ui, |ui| {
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
            s.load_sounds();
            if s.samples.get(k).is_none_or(|x| x.is_none()) {
                self.toast_bad(t!("Kan dit geluid niet lezen", "This sound can't be read"));
            }
            self.game.refresh_buffers();
            audition = true;
        }
        // Een andere naam, soort of bron: hoort er dan een andere bijgeknipte klank bij?
        if save
            && let Some(s) = self.game.song.as_mut()
            && s.map.kit.as_ref().and_then(|kit| crate::song::cuts::for_pad(&s.cuts, kit.pads.get(k)?)).map(|c| c.id) != had_cut
        {
            s.load_sounds();
            self.game.refresh_buffers();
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
            self.toast_info(t!(
                "Eerst worden de drums uit het liedje gehaald; kies daarna nog een keer \"Uit het liedje\"",
                "First the drums are taken out of the song; then choose \"From the song\" again"
            ));
            self.start_separation(None, false);
        }
        if no_sample {
            self.toast_info(t!("Geen bruikbare slag van deze soort gevonden in het liedje", "No usable hit of this type found in the song"));
        }
        if save {
            self.save_map();
        }
        if audition && let Some(pad) = self.game.song.as_ref().and_then(|s| s.map.kit.as_ref()).and_then(|kit| kit.pads.get(k)).map(|kp| kp.pad) {
            self.drum_press(pad, now);
        }
    }
}
