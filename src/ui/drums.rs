//! Studio › Drums: kiezen welke kick, snare en hi-hat van het liedje je zelf speelt, en op welke pads.
//! Boven het liedje met je drumsets, links de Launchpad, rechts de klanken of de tijdlijn met slagen.
//! Inspelen doe je bij Opnemen, samen met de pads (zie `studio` en `take`).

use super::App;
use super::pad_view::{self, PadOptions};
use super::studio::REC_LIGHT;
use super::take::{fmt_precise, overview};
use super::theme::{self, icon};
use crate::analysis::stems::{DrumHit, DrumKind};
use crate::audio::engine::{Due, GROUP_DRUM, OWNER_KIT, PlayOpts, SLOT_NONE};
use crate::device::{Frame, Pad, Rgb};
use crate::download::{self, Extra};
use crate::game::KIT_AHEAD;
use crate::game::drumrun::DrumRun;
use crate::samples::lay::Voice;
use crate::song::kit::{Kit, MAX_DRUMS, Shown, Zone, shown_name};
use crate::song::map::{self, MIN_PART};
use crate::util::fmt_time;
use eframe::egui::{self, Align2, Color32, CornerRadius, CursorIcon, FontId, Pos2, Rect, Sense, Stroke, StrokeKind, Vec2};
use std::time::{Duration, Instant};

/// Zoveel seconden laten de rijen zien.
const VIEW: f64 = 8.0;
const ROW: f32 = 34.0;
const LABEL: f32 = 132.0;
/// Zo lang van tevoren licht een drumpad op.
const APPROACH: f64 = 0.6;

/// Wat er op de volgende pad komt die je aanwijst.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Place {
    /// Een drum die er al staat verhuist.
    Drum(usize),
    /// Een klank uit het liedje (index in `DrumsState::voices`).
    Voice(usize),
}

/// Toestand van het onderdeel Drums.
pub struct DrumsState {
    pub run: Option<DrumRun>,
    /// Waar afspelen begint.
    cursor: f64,
    /// Wat de rijen laten zien: (begin, lengte).
    view: Option<(f64, f64)>,
    /// Slepen over de golfvorm: hier begonnen.
    drag: Option<f64>,
    placing: Option<Place>,
    /// De klanken van dit liedje, en van hoeveel klappen ze gemaakt zijn (None = nog niet bekeken).
    voices: Option<((usize, bool), Vec<Voice>)>,
    /// Deze klank wordt gesleept.
    dragged: Option<usize>,
    /// Waar de Launchpad op het scherm staat, om een klank op te laten vallen.
    pads_at: Option<Rect>,
    /// Het einde van een balk verslepen: (drum, het eind en niet het begin, waar het nu staat).
    stretch: Option<(usize, bool, f64)>,
    /// Rechts de tijdlijn in plaats van de klanken.
    timeline: bool,
    /// De losse drums van een gesplitst liedje worden stil ingelezen.
    pub peek: bool,
    /// Welke drums je straks zelf speelt (beginscherm).
    pick: [bool; 3],
    /// Na het splitsen: deze drums klaarzetten.
    pub want: Option<Vec<DrumKind>>,
    /// Geluid en licht van de gekozen drum tonen.
    details: bool,
    /// Stukjes van de cover die al opgelicht zijn.
    lit: usize,
    /// De wissel naar deze drumset verslepen, en waar hij nu staat.
    set_drag: Option<(usize, f64)>,
}

impl Default for DrumsState {
    fn default() -> Self {
        Self {
            run: None,
            cursor: 0.0,
            view: None,
            drag: None,
            placing: None,
            voices: None,
            dragged: None,
            pads_at: None,
            stretch: None,
            timeline: false,
            peek: false,
            pick: [true; 3],
            want: None,
            details: false,
            lit: 0,
            set_drag: None,
        }
    }
}

/// Een stuk dat je aanwijst, op hele maten. Korter dan een halve maat = niets gekozen.
fn whole_bars(a: &crate::analysis::Analysis, x: f64, y: f64) -> Option<(f64, f64)> {
    let near = |t: f64| a.bars.iter().copied().chain([a.duration]).min_by(|p, q| (p - t).abs().total_cmp(&(q - t).abs())).unwrap_or(t);
    let (from, to) = (near(x.min(y)), near(x.max(y)));
    (to - from >= MIN_PART).then_some((from, to))
}

/// Van–tot na het verslepen van één kant, op hele maten en minstens één maat lang. Helemaal van begin
/// tot eind = None.
fn stretched(a: &crate::analysis::Analysis, (from, to): (f64, f64), end: bool, t: f64) -> Option<(f64, f64)> {
    let lines = || std::iter::once(0.0).chain(a.bars.iter().copied()).chain([a.duration]);
    let near = |ok: &dyn Fn(f64) -> bool, or: f64| lines().filter(|x| ok(*x)).min_by(|x, y| (x - t).abs().total_cmp(&(y - t).abs())).unwrap_or(or);
    let (from, to) = if end { (from, near(&|x| x > from + 0.3, to)) } else { (near(&|x| x < to - 0.3, from), to) };
    // Voor de eerste maatstreep zit alleen de aanloop.
    let whole = from <= a.bars.first().copied().unwrap_or(0.0).min(a.duration * 0.1) && to >= a.duration - 0.05;
    (!whole).then_some((from, to))
}

impl App {
    /// Wordt er in de Studio opgenomen?
    pub(super) fn studio_recording(&self) -> bool {
        self.editor.rec.is_some()
    }

    /// Alles wat in de Studio loopt netjes stoppen.
    pub(super) fn studio_stop(&mut self, now: f64) {
        if self.editor.rec.is_some() {
            self.stop_recording(now);
        }
        self.drums_stop(now);
        self.take_stop_play();
    }

    // ---------- welk deel speelt ----------

    /// Keuze welk deel van het liedje deze cover speelt.
    pub(super) fn part_menu(&mut self, ui: &mut egui::Ui) {
        let Some(s) = &self.game.song else { return };
        let a = &s.analysis;
        let spans: Vec<(String, (f64, f64))> = a
            .sections
            .iter()
            .map(|x| (super::deck::section_label(&x.name), (a.bars.get(x.start_bar).copied().unwrap_or(0.0), a.bar_end(x.end_bar.saturating_sub(1)))))
            .filter(|x| x.1.1 - x.1.0 >= MIN_PART)
            .collect();
        let now = s.map.part;
        let same = |p: (f64, f64)| now.is_some_and(|n| (n.0 - p.0).abs() < 0.01 && (n.1 - p.1).abs() < 0.01);
        let time = |p: (f64, f64)| format!("{} – {}", fmt_time(p.0), fmt_time(p.1));
        let text = match now {
            None => t!("Hele liedje", "Whole song").to_string(),
            Some(p) => spans.iter().find(|x| same(x.1)).map_or_else(|| time(p), |x| format!("{} · {}", x.0, fmt_time(x.1.0))),
        };
        let mut pick: Option<Option<(f64, f64)>> = None;
        let r = egui::ComboBox::from_id_salt("cover_part").icon(theme::caret).width(150.0).height(320.0).selected_text(text).show_ui(ui, |ui| {
            if ui.selectable_label(now.is_none(), t!("Hele liedje", "Whole song")).clicked() {
                pick = Some(None);
            }
            for (name, span) in &spans {
                if ui.selectable_label(same(*span), format!("{name} · {}", time(*span))).clicked() {
                    pick = Some(Some(*span));
                }
            }
        });
        r.response.on_hover_text(t!(
            "Welk deel van het liedje deze cover speelt, ook op het Podium en in een video.\nBij Drums sleep je over de golfvorm voor een eigen stuk.",
            "Which part of the song this cover plays, also on the Stage and in a video.\nIn Drums you can drag across the waveform to pick your own part."
        ));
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
        s.map.set_kit(Some(Kit { zone: Zone::Free, rest: true, whole: true, ..Kit::default() }));
        // Van rechts naar links gekozen, dus achterstevoren uitdelen: kick, snare, hi-hat.
        let mut spots = s.map.drum_spots(kinds.len());
        spots.sort_by_key(|p| (p.y, p.x));
        for (kind, pad) in kinds.iter().zip(spots) {
            let voice = s.stems.as_ref().and_then(|x| x.heard(s.analysis.duration).main_voice(*kind));
            if let Some(kit) = &mut s.map.kit {
                kit.add_drum(*kind, pad, voice.as_ref(), &found);
            }
            s.map.make_room(pad, None);
        }
        let n = s.map.kit.as_ref().map_or(0, |k| k.hits.len());
        self.editor.kit_sel = None;
        self.drums_changed();
        if kinds.is_empty() {
            return;
        }
        if n == 0 {
            self.toast_info(t!("Geen duidelijke drums gevonden · speel ze zelf in bij Opnemen", "No clear drums found · play them yourself in Record"));
        } else {
            self.toast_good(t!("Je drums staan klaar · sleep ze naar de pads die jij wilt", "Your drums are ready · drag them to the pads you like"));
        }
    }

    /// De klanken van dit liedje, zoals ze ook bij Samples heten.
    fn drum_voices(&mut self) -> Vec<Voice> {
        let Some(s) = &self.game.song else { return Vec::new() };
        let Some(st) = &s.stems else { return Vec::new() };
        let now = (st.hits.len(), self.cfg.sample_all);
        if self.editor.drums.voices.as_ref().is_none_or(|v| v.0 != now) {
            self.editor.drums.voices = Some((now, {
                let heard = st.heard(s.analysis.duration);
                if self.cfg.sample_all { heard.voices() } else { heard.singles() }
            }));
        }
        self.editor.drums.voices.as_ref().map(|v| v.1.clone()).unwrap_or_default()
    }

    /// Een klank uit het liedje op deze pad zetten; de klappen die erop lijken horen er meteen bij.
    fn place_voice(&mut self, i: usize, pad: Pad) {
        self.editor.drums.placing = None;
        let Some(v) = self.drum_voices().get(i).cloned().filter(|_| pad.is_grid()) else { return };
        if self.drums_full(pad) {
            return;
        }
        let found = self.found_hits();
        let Some(s) = &mut self.game.song else { return };
        if s.map.kit.is_none() {
            s.map.set_kit(Some(Kit { zone: Zone::Free, rest: true, whole: true, ..Kit::default() }));
        }
        let Some(kit) = &mut s.map.kit else { return };
        let moved = kit.moved.len();
        let gone = kit.pad_at(pad).filter(|o| kit.pads[*o].kind != v.kind).map(|o| kit.pads[o].name.clone());
        let k = kit.add_drum(v.kind, pad, Some(&v), &found);
        s.map.make_room(pad, None);
        s.map.edited = true;
        let away = s.map.kit.as_ref().is_some_and(|k| k.moved.len() > moved);
        self.editor.kit_sel = Some(k);
        // De eerste drum verandert het scherm: het loslaten van de muis mag geen slepen meer worden.
        self.editor.drum_pad_state = Default::default();
        self.drums_changed();
        self.game.play_kit_sound(k, 0.9);
        if let Some(gone) = gone {
            self.toast_info(tf!("{} ligt nu op de plek van {} · Ctrl+Z zet het terug", "{} now takes the place of {} · Ctrl+Z puts it back", shown_name(&v.name), shown_name(&gone)));
        } else if away {
            self.toast_info(t!("Het stukje dat hier stond, verhuisde naar een vrije pad", "The slice that was here moved to a free pad"));
        }
    }

    /// Meer drums dan er geluiden tegelijk klaar kunnen staan? Dan zeggen, en niets doen.
    fn drums_full(&mut self, pad: Pad) -> bool {
        let full = self.game.song.as_ref().and_then(|s| s.map.kit.as_ref()).is_some_and(|k| k.pads.len() >= MAX_DRUMS && k.pad_at(pad).is_none());
        if full {
            self.toast_info(tf!("Een cover heeft hooguit {} drums", "A cover can have up to {} drums", MAX_DRUMS));
        }
        full
    }

    // ---------- drumsets ----------

    /// De drumset van dit moment onder je vingers leggen.
    pub(super) fn show_set(&mut self, t: f64) {
        if let Some(kit) = self.game.song.as_mut().and_then(|s| s.map.kit.as_mut()) {
            kit.shown = Shown(kit.set_at(t));
        }
    }

    /// Bij Drums hoort de set bij waar je in het liedje bent.
    fn follow_set(&mut self, now: f64) {
        let Some(kit) = self.game.song.as_mut().and_then(|s| s.map.kit.as_mut()) else { return };
        let set = match &self.editor.drums.run {
            None => kit.set_at(self.editor.drums.cursor),
            Some(r) if !r.started => kit.set_at(r.begun),
            Some(r) => kit.set_ahead(r.time(now)),
        };
        if set != std::mem::replace(&mut kit.shown, Shown(set)).0 {
            (self.editor.kit_sel, self.editor.drums.placing) = (None, None);
        }
    }

    /// Vanaf hier andere drums, op eigen pads.
    fn new_set(&mut self) {
        let found = self.found_hits();
        let cursor = self.editor.drums.cursor;
        let Some(s) = &mut self.game.song else { return };
        let dur = s.analysis.duration;
        let Some(kit) = &mut s.map.kit else { return };
        let i = kit.set_at(cursor);
        let range = kit.set_range(i).unwrap_or((0.0, dur));
        // Sta je nog in het stuk waar deze drums spelen, dan begint de nieuwe set erna.
        let end = kit.pads.iter().filter(|p| p.set == i).map(|p| p.span.map_or(range.1, |x| x.1)).fold(range.0, f64::max);
        let t = if cursor < end && end < range.1 - 1.0 { end } else { cursor };
        let t = s.analysis.bars.iter().copied().min_by(|p, q| (p - t).abs().total_cmp(&(q - t).abs())).unwrap_or(t);
        let Some(new) = kit.split_set(t, dur, &found) else {
            self.toast_info(t!("Klik eerst in het liedje waar je nieuwe drums moeten beginnen", "First click in the song where your new drums should start"));
            return;
        };
        let name = kit.sets[new].name.clone();
        kit.shown = Shown(new);
        let d = &mut self.editor.drums;
        (d.cursor, d.view, d.timeline, d.placing) = (t, None, false, None);
        self.editor.kit_sel = None;
        self.drums_changed();
        self.toast_good(tf!("{} begint op {} · kies er nieuwe drums voor", "{} starts at {} · pick new drums for it", shown_name(&name), fmt_time(t)));
    }

    /// Naar een andere set: je gaat naar zijn begin in het liedje.
    fn choose_set(&mut self, i: usize, now: f64) {
        let Some(from) = self.game.song.as_ref().and_then(|s| s.map.kit.as_ref()?.set_range(i).map(|r| r.0.max(s.map.played_span(s.analysis.duration).0))) else { return };
        let playing = self.editor.drums.run.is_some();
        self.drums_stop(now);
        (self.editor.drums.cursor, self.editor.drums.view) = (from, None);
        if playing {
            self.drums_start(now);
        }
    }

    fn drop_set(&mut self) {
        let found = self.found_hits();
        let Some(s) = &mut self.game.song else { return };
        let Some(kit) = &mut s.map.kit else { return };
        let i = kit.shown.0;
        let Some(name) = kit.sets.get(i).map(|x| x.name.clone()) else { return };
        kit.remove_set(i, &found);
        s.map.give_back();
        (self.editor.kit_sel, self.editor.drums.placing) = (None, None);
        self.drums_changed();
        self.toast_info(tf!("{} weggehaald · Ctrl+Z maakt het ongedaan", "{} removed · Ctrl+Z undoes it", shown_name(&name)));
    }

    /// De drumsets onder het liedje: klik = die set, sleep de grens = eerder of later wisselen.
    fn drums_sets(&mut self, ui: &mut egui::Ui, now: f64) {
        const H: f32 = 26.0;
        let Some(s) = &self.game.song else { return };
        let Some(kit) = s.map.kit.as_ref().filter(|k| k.sets.len() > 1) else { return };
        let dur = s.analysis.duration.max(0.01);
        ui.add_space(4.0);
        let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), H), Sense::hover());
        let lane = rect.shrink2(Vec2::new(12.0, 0.0));
        let mut drag = self.editor.drums.set_drag;
        let from = |i: usize| drag.filter(|d| d.0 == i).map_or(kit.sets[i].from, |d| d.1);
        let x_of = |t: f64| lane.left() + (t / dur) as f32 * lane.width();
        let edges: Vec<f64> = (0..kit.sets.len()).map(from).chain([dur]).collect();
        let (mut choose, mut change) = (None, None);
        let p = ui.painter_at(rect);
        for (i, set) in kit.sets.iter().enumerate() {
            let r = Rect::from_min_max(Pos2::new(x_of(edges[i]) + 1.0, lane.top()), Pos2::new(x_of(edges[i + 1]) - 1.0, lane.bottom()));
            let on = kit.shown.0 == i;
            let resp = ui.interact(r, ui.scope_id().with(("drum_set", i)), Sense::click());
            p.rect_filled(r, 4.0, if on { theme::ACCENT().gamma_multiply(0.2) } else { theme::line(if resp.hovered() { 0.12 } else { 0.07 }) });
            if on {
                p.rect_stroke(r, 4.0, Stroke::new(1.0, theme::ACCENT()), StrokeKind::Inside);
            }
            let n = kit.pads.iter().filter(|p| p.set == i).count();
            let color = if on { theme::TEXT() } else { theme::MUTED() };
            ui.painter_at(r.shrink(2.0)).text(Pos2::new(r.left() + 8.0, r.center().y), Align2::LEFT_CENTER, shown_name(&set.name), FontId::proportional(12.0), color);
            if resp.clicked() {
                choose = Some(i);
            }
            resp.on_hover_text(format!("{} · {} – {} · {}", shown_name(&set.name), fmt_time(edges[i]), fmt_time(edges[i + 1]), crate::i18n::count(n, "drum", "drums")));
        }
        for (i, &edge) in edges.iter().enumerate().take(kit.sets.len()).skip(1) {
            let grip = Rect::from_center_size(Pos2::new(x_of(edge), lane.center().y), Vec2::new(10.0, H));
            let resp = ui.interact(grip, ui.scope_id().with(("drum_set_edge", i)), Sense::drag());
            if let Some(pos) = resp.interact_pointer_pos().filter(|_| resp.dragged()) {
                let t = f64::from(((pos.x - lane.left()) / lane.width().max(1.0)).clamp(0.0, 1.0)) * dur;
                let near = s.analysis.bars.iter().copied().min_by(|a, b| (a - t).abs().total_cmp(&(b - t).abs())).unwrap_or(t);
                drag = Some((i, near.clamp(kit.sets[i - 1].from, kit.sets[i].to)));
            }
            if resp.drag_stopped() {
                change = drag.take();
            }
            if resp.hovered() || resp.dragged() {
                p.rect_filled(Rect::from_center_size(grip.center(), Vec2::new(3.0, H)), 1.5, theme::TEXT());
                ui.ctx().set_cursor_icon(CursorIcon::ResizeHorizontal);
            }
            resp.on_hover_text(t!("Sleep: hier wisselen de drums", "Drag: the drums change here"));
        }
        self.editor.drums.set_drag = drag;
        if let Some((i, t)) = change {
            let found = self.found_hits();
            if let Some(kit) = self.game.song.as_mut().and_then(|s| s.map.kit.as_mut()) {
                kit.move_set(i, t, &found);
            }
            self.drums_changed();
        }
        if let Some(i) = choose {
            self.choose_set(i, now);
        }
    }

    /// Een klank laten horen voordat hij ergens ligt.
    fn hear_voice(&self, v: &Voice) {
        let (Some(a), Some(s)) = (&self.game.audio, &self.game.song) else { return };
        // Bijgeknipt bij Samples: dan hoor je hem hier ook zo.
        if let Some((c, b)) = crate::song::cuts::for_voice(&s.cuts, v).and_then(|c| Some((c, crate::song::cuts::sound(&s.key, c, s.rate)?))) {
            a.play_buffer(b, PlayOpts { gain: c.made.gain, ..PlayOpts::one_shot(SLOT_NONE, 0, usize::MAX, GROUP_DRUM) });
            return;
        }
        let Some(st) = &s.stems else { return };
        let (start, end) = a.frames(v.start, v.end);
        a.play_buffer(st.drums.clone(), PlayOpts::one_shot(SLOT_NONE, start, end, GROUP_DRUM));
    }

    /// Na een verandering aan de drumpads: geluiden, opslaan en spel.
    fn drums_changed(&mut self) {
        if let Some(s) = &mut self.game.song {
            s.load_sounds();
        }
        self.save_map();
        self.game.refresh_buffers();
        self.game.reset();
    }

    fn add_drum(&mut self, kind: DrumKind) {
        let Some(s) = &mut self.game.song else { return };
        let found = s.stems.as_ref().map(|x| x.hits.clone()).unwrap_or_default();
        let voice = s.stems.as_ref().and_then(|x| x.heard(s.analysis.duration).main_voice(kind));
        let Some(pad) = s.map.drum_spots(1).first().copied() else { return };
        if s.map.kit.as_ref().is_some_and(|k| k.pads.len() >= MAX_DRUMS) {
            self.toast_info(tf!("Een cover heeft hooguit {} drums", "A cover can have up to {} drums", MAX_DRUMS));
            return;
        }
        let k = s.map.kit.as_mut().map(|kit| kit.add_drum(kind, pad, voice.as_ref(), &found));
        s.map.make_room(pad, None);
        self.editor.kit_sel = k;
        self.editor.drums.placing = None;
        self.drums_changed();
    }

    fn drop_drum(&mut self, k: usize) {
        let found = self.found_hits();
        let Some(s) = &mut self.game.song else { return };
        let Some(kit) = &mut s.map.kit else { return };
        kit.remove_drum(k, &found);
        s.map.give_back();
        self.editor.kit_sel = None;
        self.editor.drums.placing = None;
        self.drums_changed();
        self.toast_info(t!("Drum weggehaald · Ctrl+Z maakt het ongedaan", "Drum removed · Ctrl+Z undoes it"));
    }

    pub(super) fn move_drum(&mut self, k: usize, pad: Pad) {
        self.editor.drums.placing = None;
        if self.game.song.as_mut().is_some_and(|s| s.map.place_drum(k, pad)) {
            self.save_map();
            self.game.reset();
        }
    }

    /// Wat jij speelt uit het liedje halen als er iets aan je drums veranderde, op de achtergrond.
    pub(super) fn rest_tick(&mut self) {
        if let Some(rx) = &self.rest_job
            && let Ok((key, gone, buf)) = rx.try_recv()
        {
            self.rest_job = None;
            if let Some(st) = self.game.song.as_mut().filter(|s| s.key == key).and_then(|s| s.stems.as_mut()) {
                st.with_rest = Some((gone, buf));
                self.game.refresh_buffers();
            }
        }
        let Some(s) = &self.game.song else { return };
        // Bij het nakijken telt wat je net speelde al mee: dan hoor je de cover zoals hij wordt.
        let (Some(kit), Some(st)) = (self.heard_kit(), &s.stems) else { return };
        // Tijdens het opnemen verandert het liedje niet onder je vingers.
        let busy = self.rest_job.is_some() || self.editor.rec.as_ref().is_some_and(|r| r.started);
        let Some(gone) = kit.out(&st.hits).filter(|g| !busy && st.with_rest.as_ref().is_none_or(|r| r.0 != *g)) else { return };
        let (tx, rx) = crossbeam_channel::bounded(1);
        let (st, key, ctx) = (st.clone(), s.key.clone(), self.ctx.clone());
        std::thread::spawn(move || {
            let buf = st.mix_rest(&gone);
            let _ = tx.send((key, gone, buf));
            ctx.request_repaint();
        });
        self.rest_job = Some(rx);
    }

    // ---------- afspelen ----------

    pub(super) fn found_hits(&self) -> Vec<DrumHit> {
        self.game.song.as_ref().and_then(|s| s.stems.as_ref()).map(|x| x.hits.clone()).unwrap_or_default()
    }

    fn drums_start(&mut self, now: f64) {
        let Some(s) = &self.game.song else { return };
        let run = DrumRun::new(s.map.played_span(s.analysis.duration), self.editor.drums.cursor, s.map.part.is_some(), now);
        let lit = s.map.slices.partition_point(|x| x.start < run.ahead - 0.01);
        self.game.stop();
        self.rec_silence();
        self.editor.fx_engine.clear();
        let d = &mut self.editor.drums;
        (d.placing, d.drag, d.lit, d.run) = (None, None, lit, Some(run));
    }

    pub(super) fn drums_stop(&mut self, now: f64) {
        let Some(run) = self.editor.drums.run.take() else { return };
        self.rec_silence();
        self.editor.fx_engine.clear();
        self.editor.drums.cursor = run.time(now).clamp(run.from, run.to);
    }

    /// Het liedje (zonder de drums die jij speelt) vanaf `from`, over `wait` seconden.
    pub(super) fn play_backing(&self, from: f64, to: f64, wait: f64) {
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
    /// `mute` = deze drum speel je nu zelf.
    pub(super) fn sound_hits(&mut self, t: f64, ahead: f64, to: f64, mute: &dyn Fn(usize) -> bool) -> f64 {
        let until = (t + KIT_AHEAD).min(to);
        // Gesprongen: niet alles ertussen alsnog spelen.
        let from = if ahead < t - 0.25 || ahead > until + 0.5 { t } else { ahead };
        // Speelt het liedje zijn eigen drums nog, dan klinken er alleen de slagen bij die jij speelde.
        let own = self.game.song.as_ref().is_some_and(|s| s.backing().is_none());
        let due: Vec<(usize, f64, f32, f64)> = self
            .heard_kit()
            .iter()
            .flat_map(|kit| &kit.hits)
            .filter(|h| h.time >= from && h.time < until && !mute(h.pad) && (!own || h.raw.is_some()))
            .map(|h| (h.pad, h.time, h.velocity(), h.time - t))
            .collect();
        for (k, time, vel, wait) in due {
            self.game.play_kit_hit_in(k, time, vel, wait);
        }
        until.max(from)
    }

    fn drums_tick(&mut self, now: f64) {
        let Some(mut run) = self.editor.drums.run.take() else { return };
        if !run.started && run.time(now) >= run.ahead {
            run.started = true;
            self.play_backing(run.ahead, run.to, 0.0);
        }
        if run.started {
            let t = run.time(now);
            // De volgende ronde staat op tijd klaar, zodat het deel zonder gat herhaalt.
            if run.looped && !run.queued && t > run.to - 0.15 {
                run.queued = true;
                self.play_backing(run.from, run.to, (run.to - t).max(0.0));
            }
            if run.wrap(now) {
                self.editor.drums.lit = self.game.song.as_ref().map_or(0, |s| s.map.slices.partition_point(|x| x.end <= run.from + 0.01));
                if !run.looped {
                    // Aan het eind van het liedje: terug naar waar je begon.
                    let back = run.begun;
                    self.editor.drums.run = Some(run);
                    self.drums_stop(now);
                    self.editor.drums.cursor = back;
                    return;
                }
            }
            let t = run.time(now);
            run.ahead = self.sound_hits(t, run.ahead, run.to, &|_| false);
            self.light_cover(t, now);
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
        if let Some(place) = self.editor.drums.placing.filter(|_| pad.is_grid()) {
            match place {
                Place::Drum(k) => self.move_drum(k, pad),
                Place::Voice(i) => self.place_voice(i, pad),
            }
            return;
        }
        let Some((k, layers)) = self.game.song.as_ref().and_then(|s| {
            let k = s.map.kit_pad_at(pad)?;
            Some((k, s.map.kit.as_ref()?.pads.get(k)?.lights.clone()))
        }) else {
            return;
        };
        let vel = f32::from(velocity.max(1)) / 127.0;
        // Eerst het geluid, dan de rest. Bij het afspelen slaat PadPlay de drums al.
        let t = self.editor.drums.run.as_ref().map(|r| r.time(now));
        self.game.play_kit_press(k, vel, t, t.is_none());
        self.editor.fx_engine.trigger_layers(&layers, pad, now, 1.0);
        if t.is_none() {
            self.editor.kit_sel = Some(k);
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
                ui.label(theme::strong(t!("Drums worden uit het liedje gehaald…", "Taking the drums out of the song…")));
                ui.label(theme::small_label(t!("Dat hoeft maar één keer per liedje", "This only happens once per song")));
            });
            return;
        }
        let free = self.game.song.as_ref().and_then(|s| s.map.kit.as_ref()).map(|k| k.zone == Zone::Free);
        let split = self.game.song.as_ref().is_some_and(|s| s.stems.is_some());
        if free.is_none() && !split {
            // Al gesplitst (bij Samples bijvoorbeeld): dan staan de klanken er zo.
            if self.game.song.as_ref().is_some_and(|s| crate::song::parts::exists(&s.key)) {
                self.editor.drums.peek = true;
                self.start_separation(None, true);
            }
            self.studio_frame = None;
            self.drums_begin(ui);
            return;
        }
        self.drums_tick(now);
        self.follow_set(now);
        for ev in events.into_iter().filter(|e| e.pressed) {
            self.drums_press(ev.pad, ev.velocity, now);
        }
        // Altijd een eigen vak, ook als het leeg is: anders krijgt de knop die na je eerste drum
        // verschijnt het nummer van de Launchpad, en telt het loslaten van de muis als een klik erop.
        ui.scope(|ui| {
            let Some(free) = free else { return };
            self.drums_header(ui, free, now);
            ui.add_space(10.0);
            self.drums_overview(ui, now);
            self.drums_sets(ui, now);
            ui.add_space(12.0);
        });
        let avail = ui.available_size();
        let grid = (avail.y - 24.0).min(avail.x * 0.42).clamp(190.0, 520.0);
        let frame = self.drums_screen(now);
        let names: Vec<(Pad, String)> = self.game.song.as_ref().and_then(|s| s.map.kit.as_ref()).map(|k| k.shown_pads().map(|(_, p)| (p.pad, shown_name(&p.name))).collect()).unwrap_or_default();
        let name = |p: Pad| names.iter().find(|n| n.0 == p).map(|n| n.1.clone());
        let chosen: Vec<Pad> =
            self.editor.kit_sel.filter(|_| self.editor.drums.run.is_none()).and_then(|k| self.game.song.as_ref()?.map.kit.as_ref()?.pads.get(k).map(|p| p.pad)).into_iter().collect();
        let mut pressed = Vec::new();
        let mut dragged = None;
        // Een klank die je sleept, valt op de pad onder de muis.
        let over = |at: Option<Rect>, ui: &egui::Ui| at.zip(ui.input(|i| i.pointer.latest_pos())).and_then(|(r, p)| pad_view::grid_pad_at(r, p));
        let target = self.editor.drums.dragged.and_then(|_| over(self.editor.drums.pads_at, ui));
        ui.horizontal_top(|ui| {
            ui.vertical(|ui| {
                ui.set_max_width(grid);
                let opts = PadOptions { selected: &chosen, pad_name: Some(&name), drop_target: target, ..Default::default() };
                let r = pad_view::launchpad(ui, &frame, grid, &mut self.editor.drum_pad_state, &opts);
                self.editor.drums.pads_at = r.response.as_ref().map(|r| r.rect);
                (pressed, dragged) = (r.pressed, r.dragged);
            });
            ui.add_space(20.0);
            ui.vertical(|ui| {
                ui.set_width(ui.available_width());
                egui::ScrollArea::vertical().id_salt("drum_side").auto_shrink([false, false]).show(ui, |ui| {
                    let Some(free) = free else {
                        self.drums_palette(ui);
                        ui.add_space(12.0);
                        self.drums_begin(ui);
                        return;
                    };
                    let running = self.editor.drums.run.is_some();
                    if free && !running {
                        if let Some(i) = theme::segmented(
                            ui,
                            &[t!("Klanken", "Sounds"), t!("Tijdlijn", "Timeline")],
                            usize::from(self.editor.drums.timeline),
                            &[
                                t!("Kies welke drums je speelt, en op welke pads", "Choose which drums you play, and on which pads"),
                                t!("Wanneer elke drum klinkt, en van waar tot waar", "When each drum sounds, and from where to where"),
                            ],
                        ) {
                            self.editor.drums.timeline = i == 1;
                        }
                        ui.add_space(10.0);
                    }
                    if free && !running && !self.editor.drums.timeline {
                        self.drums_palette(ui);
                    } else {
                        if free {
                            self.drums_spans(ui);
                        }
                        self.drums_rows(ui, now);
                    }
                    if running {
                        return;
                    }
                    ui.add_space(12.0);
                    if free {
                        self.drums_card(ui);
                        if self.editor.drums.timeline {
                            self.drums_options(ui);
                        }
                        if self.editor.kit_sel.is_some() && self.editor.drums.details {
                            ui.add_space(12.0);
                            self.kit_pad_editor(ui, now);
                        }
                    } else {
                        self.kit_settings(ui);
                        if self.editor.kit_sel.is_some() {
                            ui.add_space(12.0);
                            self.kit_pad_editor(ui, now);
                        }
                    }
                });
            });
        });
        if let Some(i) = self.editor.drums.dragged
            && !ui.input(|i| i.pointer.primary_down())
        {
            self.editor.drums.dragged = None;
            if let Some(pad) = target {
                self.place_voice(i, pad);
            }
        }
        for p in pressed {
            self.drums_press(p, 115, now);
        }
        if let Some((a, b)) = dragged.filter(|(a, b)| a != b && b.is_grid())
            && free == Some(true)
            && self.editor.drums.run.is_none()
            && let Some(k) = self.game.song.as_ref().and_then(|s| s.map.kit_pad_at(a))
        {
            self.move_drum(k, b);
        }
    }

    /// De drumklanken van dit liedje. Klik er een aan en dan een pad, of sleep hem erheen.
    fn drums_palette(&mut self, ui: &mut egui::Ui) {
        let voices = self.drum_voices();
        if voices.is_empty() {
            return;
        }
        let armed = match self.editor.drums.placing {
            Some(Place::Voice(i)) => Some(i),
            _ => None,
        };
        let on_pad: Vec<Vec<Pad>> = {
            let pads: Vec<_> = self.game.song.as_ref().and_then(|s| s.map.kit.as_ref()).map(|k| k.shown_pads().map(|x| x.1).collect()).unwrap_or_default();
            voices.iter().map(|v| pads.iter().filter(|p| p.kind == v.kind && p.name == v.name).map(|p| p.pad).collect()).collect()
        };
        let mut pick = None;
        let mut grab = None;
        let mut all = self.cfg.sample_all;
        theme::card(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.label(theme::strong(t!("Kies een klank en dan een pad", "Pick a sound, then a pad")));
                theme::info(
                    ui,
                    t!(
                        "Dezelfde klanken als bij Samples. Slepen naar een pad kan ook.\nElke slag van het liedje hoort bij de pad die er het meest op lijkt. Leg je één kick neer, dan speelt die alle kicks. Leg je er meer neer, dan worden ze verdeeld.",
                        "The same sounds as in Samples. You can also drag them to a pad.\nEvery hit in the song belongs to the pad that sounds most like it. Put down one kick and it plays all kicks. Put down more and they are shared out."
                    ),
                );
            });
            let hint = match armed.and_then(|i| voices.get(i)) {
                Some(v) => theme::small_label(tf!("{} · klik nu op een pad, of druk hem in op je Launchpad", "{} · now click a pad, or press it on your Launchpad", shown_name(&v.name)))
                    .color(theme::ACCENT()),
                None => theme::small_label(t!("De klanken komen uit dit liedje", "The sounds come from this song")),
            };
            ui.add(egui::Label::new(hint).wrap());
            ui.add_space(8.0);
            one_or_all(ui, &mut all);
            ui.add_space(8.0);
            for kind in DrumKind::ALL {
                let mine: Vec<usize> = (0..voices.len()).filter(|i| voices[*i].kind == kind).collect();
                if mine.is_empty() {
                    continue;
                }
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = Vec2::splat(6.0);
                    for i in mine {
                        let r = voice_tile(ui, &voices[i], armed == Some(i), &on_pad[i]);
                        if r.clicked() {
                            pick = Some(i);
                        }
                        if r.drag_started() {
                            grab = Some(i);
                        }
                    }
                });
                ui.add_space(6.0);
            }
        });
        if all != self.cfg.sample_all {
            self.cfg.sample_all = all;
            (self.editor.drums.voices, self.editor.drums.placing, self.editor.drums.dragged) = (None, None, None);
            return;
        }
        if let Some(i) = pick.or(grab) {
            self.hear_voice(&voices[i]);
        }
        if let Some(i) = pick {
            self.editor.drums.placing = (armed != Some(i)).then_some(Place::Voice(i));
        }
        if let Some(i) = grab {
            (self.editor.drums.placing, self.editor.drums.dragged) = (None, Some(i));
        }
        // Wat je sleept hangt aan de muis.
        if let Some(v) = self.editor.drums.dragged.and_then(|i| voices.get(i))
            && let Some(pos) = ui.input(|i| i.pointer.latest_pos())
        {
            let p = ui.ctx().layer_painter(egui::LayerId::new(egui::Order::Tooltip, egui::Id::unique("drum_drag")));
            let r = Rect::from_min_size(pos + Vec2::new(12.0, 8.0), Vec2::new(74.0, 26.0));
            p.rect_filled(r, 6.0, theme::led(v.color));
            p.text(r.center(), Align2::CENTER_CENTER, shown_name(&v.name), FontId::new(12.5, theme::semibold()), Color32::from_black_alpha(210));
            ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
        }
    }

    /// Per drum een balk onder het liedje: van waar tot waar jij hem speelt.
    fn drums_spans(&mut self, ui: &mut egui::Ui) {
        const H: f32 = 22.0;
        let mut change: Option<(usize, Option<(f64, f64)>)> = None;
        let mut stretch = self.editor.drums.stretch;
        {
            let Some(s) = &self.game.song else { return };
            let Some(kit) = s.map.kit.as_ref().filter(|k| k.shown_pads().next().is_some()) else { return };
            let dur = s.analysis.duration.max(0.01);
            ui.label(theme::small_label(t!("Sleep aan een uiteinde: van waar tot waar jij deze drum speelt", "Drag an end: from where to where you play this drum")));
            ui.add_space(4.0);
            for (k, d) in kit.shown_pads() {
                let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), H), Sense::hover());
                let lane = Rect::from_min_max(Pos2::new(rect.left() + 12.0, rect.top()), Pos2::new(rect.right() - 12.0, rect.bottom() - 3.0));
                let resp = ui.interact(lane.expand2(Vec2::new(8.0, 0.0)), ui.scope_id().with(("drum_span", k)), Sense::click_and_drag());
                let x_of = |t: f64| lane.left() + (t / dur) as f32 * lane.width();
                let t_of = |x: f32| f64::from(((x - lane.left()) / lane.width().max(1.0)).clamp(0.0, 1.0)) * dur;
                let now = d.span.unwrap_or((0.0, dur));
                let near_end = |x: f32| (x - x_of(now.1)).abs() < (x - x_of(now.0)).abs();
                if resp.drag_started()
                    && let Some(p) = ui.input(|i| i.pointer.press_origin())
                {
                    stretch = Some((k, near_end(p.x), t_of(p.x)));
                }
                let mut shown = now;
                if let Some((_, end, t)) = stretch.as_mut().filter(|x| x.0 == k) {
                    if let Some(p) = resp.interact_pointer_pos() {
                        *t = t_of(p.x);
                    }
                    let to = stretched(&s.analysis, now, *end, *t);
                    shown = to.unwrap_or((0.0, dur));
                    if resp.drag_stopped() {
                        change = Some((k, to));
                    }
                }
                if resp.double_clicked() {
                    change = Some((k, None));
                } else if resp.clicked() {
                    self.editor.kit_sel = Some(k);
                }
                let p = ui.painter_at(rect);
                p.rect_filled(lane, 4.0, theme::line(0.05));
                let bar = Rect::from_min_max(Pos2::new(x_of(shown.0), lane.top()), Pos2::new(x_of(shown.1), lane.bottom()));
                let c = theme::led(d.color);
                p.rect_filled(bar, 4.0, c.gamma_multiply(if self.editor.kit_sel == Some(k) { 0.42 } else { 0.24 }));
                // Waar er geslagen wordt, hooguit één streepje per twee punten.
                let mut last = f32::NEG_INFINITY;
                for h in kit.hits.iter().filter(|h| h.pad == k && h.time >= shown.0 - 0.1 && h.time <= shown.1) {
                    let x = x_of(h.time);
                    if x - last >= 2.0 {
                        p.line_segment([Pos2::new(x, bar.bottom() - 6.0), Pos2::new(x, bar.bottom() - 1.0)], Stroke::new(1.0, c.gamma_multiply(if h.raw.is_some() { 1.0 } else { 0.55 })));
                        last = x;
                    }
                }
                for x in [bar.left() + 1.5, bar.right() - 1.5] {
                    p.rect_filled(Rect::from_center_size(Pos2::new(x, bar.center().y), Vec2::new(3.0, bar.height())), 1.5, c);
                }
                let name = shown_name(&d.name);
                let text = if shown == (0.0, dur) { name } else { format!("{name} · {} – {}", fmt_time(shown.0), fmt_time(shown.1)) };
                let g = p.layout_no_wrap(text, FontId::proportional(11.5), theme::TEXT());
                // Past de naam niet in de balk, dan staat hij ernaast.
                let inside = g.size().x + 20.0 < bar.width();
                let x = (if inside { bar.left() } else { bar.right() } + 8.0).min(lane.right() - g.size().x - 6.0);
                let at = Pos2::new(x, lane.center().y - g.size().y / 2.0);
                p.rect_filled(Rect::from_min_size(at, g.size()).expand2(Vec2::new(4.0, 0.0)), 3.0, theme::BG().gamma_multiply(0.72));
                p.galley(at, g, theme::TEXT());
                if let Some(pos) = resp.hover_pos()
                    && (pos.x - bar.left()).abs().min((pos.x - bar.right()).abs()) < 9.0
                {
                    ui.ctx().set_cursor_icon(CursorIcon::ResizeHorizontal);
                }
                resp.on_hover_text(t!(
                    "Sleep aan een uiteinde: van waar tot waar jij deze drum speelt.\nDaarbuiten speelt het liedje hem zelf. Dubbelklik = zo lang mogelijk",
                    "Drag an end: from where to where you play this drum.\nOutside it the song plays it itself. Double-click = as long as possible"
                ));
            }
        }
        ui.add_space(8.0);
        self.editor.drums.stretch = stretch.filter(|_| change.is_none());
        if let Some((k, span)) = change {
            let found = self.found_hits();
            if let Some(kit) = self.game.song.as_mut().and_then(|s| s.map.kit.as_mut()) {
                kit.set_span(k, span, &found);
            }
            self.editor.kit_sel = Some(k);
            self.save_map();
            self.game.refresh_buffers();
            self.game.reset();
        }
    }

    /// Nog geen drums: kiezen welke je zelf wilt spelen.
    fn drums_begin(&mut self, ui: &mut egui::Ui) {
        let mut go = None;
        let mut whole = None;
        let split = self.game.song.as_ref().is_some_and(|s| s.stems.is_some());
        theme::card(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(theme::strong(if split { t!("Of laat ze klaarzetten", "Or have them set up for you") } else { t!("Speel de drums van dit liedje zelf", "Play the drums of this song yourself") }));
            ui.add_space(4.0);
            ui.add(egui::Label::new(theme::dim(t!("Kies wat jij speelt. De rest van het liedje klinkt gewoon door.", "Choose what you play. The rest of the song keeps playing."))).wrap());
            ui.add_space(12.0);
            ui.horizontal_wrapped(|ui| {
                let kinds = [DrumKind::Kick, DrumKind::Snare, DrumKind::HiHat];
                for (on, k) in self.editor.drums.pick.iter_mut().zip(kinds) {
                    if theme::pill(ui, &shown_name(k.name()), *on).clicked() {
                        *on = !*on;
                    }
                }
            });
            ui.add_space(12.0);
            ui.horizontal_wrapped(|ui| {
                let chosen: Vec<DrumKind> = kinds_on(self.editor.drums.pick);
                ui.add_enabled_ui(!chosen.is_empty(), |ui| {
                    let r = theme::primary_button(ui, icon::DRUM, t!("Op mijn pads zetten", "Put them on my pads"));
                    let tip = t!(
                        "Haalt deze drums uit het liedje en legt ze op je pads (de eerste keer duurt dat even)",
                        "Takes these drums out of the song and puts them on your pads (the first time takes a moment)"
                    );
                    if r.on_hover_text(tip).clicked() {
                        go = Some(chosen);
                    }
                });
                if !split {
                    let r = theme::button(ui, icon::GRID, t!("Klanken zelf kiezen", "Choose the sounds myself"));
                    let tip = t!("Haalt alle drumklanken uit het liedje; jij legt ze één voor één op je pads", "Takes all drum sounds out of the song; you put them on your pads one by one");
                    if r.on_hover_text(tip).clicked() {
                        go = Some(Vec::new());
                    }
                }
            });
            self.split_hint(ui);
        });
        ui.add_space(12.0);
        theme::card(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.label(theme::strong(t!("Of een hele drumkit", "Or a whole drum kit")));
                theme::info(
                    ui,
                    t!(
                        "Een vast blok van 16 of 32 drumpads met ingebouwde klanken: kick, snare, hi-hats, toms, bekkens en meer.",
                        "A fixed block of 16 or 32 drum pads with built-in sounds: kick, snare, hi-hats, toms, cymbals and more."
                    ),
                );
            });
            ui.add_space(8.0);
            ui.horizontal_wrapped(|ui| {
                theme::dropdown(ui, "kit_zone_new", self.cfg.kit_zone.name(), 170.0, |ui| {
                    for z in Zone::ALL {
                        if ui.selectable_label(self.cfg.kit_zone == z, z.name()).clicked() {
                            self.cfg.kit_zone = z;
                            ui.close();
                        }
                    }
                });
                if theme::button(ui, icon::DRUM, t!("Drumkit maken", "Make a drum kit"))
                    .on_hover_text(t!("Het liedje speelt gewoon, jij drumt erbij", "The song plays as usual and you drum along"))
                    .clicked()
                {
                    whole = Some(false);
                }
                let r = theme::button(ui, icon::SYNC, t!("Zonder de drums van het liedje", "Without the song's drums"));
                let tip = t!("De drums van het liedje gaan eruit; de drumpads lichten op wanneer er een slag komt", "The song's own drums are taken out; the drum pads light up when a hit is coming");
                if r.on_hover_text(tip).clicked() {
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
        if crate::song::parts::exists(&s.key) && !crate::song::parts::dated(&s.key) {
            return;
        }
        let split = s.stems.is_some();
        if Extra::Split.ready() {
            if split
                && theme::button(ui, icon::SYNC, t!("Schoner splitsen met de AI", "Split more cleanly with the AI"))
                    .on_hover_text(t!(
                        "Kick, snare en hi-hat komen dan echt los. Duurt ongeveer een minuut. Je slagen en pads blijven.",
                        "Kick, snare and hi-hat then come apart properly. Takes about a minute. Your hits and pads stay."
                    ))
                    .clicked()
            {
                self.start_separation(None, true);
            }
            return;
        }
        ui.add_space(10.0);
        ui.horizontal_wrapped(|ui| match self.extras.downloading(Extra::Split) {
            Some(f) => {
                theme::progress_bar(ui, 180.0, f, theme::ACCENT());
                ui.label(theme::small_label(tf!("AI downloaden… {:.0}%", "Downloading AI… {:.0}%", f * 100.0)));
            }
            None => {
                ui.label(theme::small_label(t!("Met de AI gaan de drums er veel schoner uit.", "With the AI the drums come out much cleaner.")));
                if theme::button(ui, icon::IMPORT, &tf!("AI downloaden · {}", "Download AI · {}", download::fmt_size(Extra::Split.size()))).clicked() {
                    self.download_extra(Extra::Split);
                }
            }
        });
    }

    /// Horen, door naar Opnemen, en de drumsets.
    fn drums_header(&mut self, ui: &mut egui::Ui, free: bool, now: f64) {
        #[derive(PartialEq)]
        enum Act {
            Play,
            Record,
            NewSet,
            DropSet,
            Remove,
        }
        let mut act = None;
        let playing = self.editor.drums.run.is_some();
        let Some(kit) = self.game.song.as_ref().and_then(|s| s.map.kit.as_ref()) else { return };
        let (has_hits, several, filled) = (!kit.hits.is_empty(), kit.sets.len() > 1, kit.shown_pads().next().is_some());
        ui.horizontal(|ui| {
            ui.add_enabled_ui(has_hits || playing, |ui| {
                let text = if playing { t!("Stop", "Stop") } else { t!("Afspelen", "Play") };
                if theme::button(ui, if playing { icon::STOP } else { icon::PLAY }, text)
                    .on_hover_text(t!("Het liedje met jouw drums horen (spatie)", "Hear the song with your drums (space)"))
                    .clicked()
                {
                    act = Some(Act::Play);
                }
            });
            ui.add_enabled_ui(filled, |ui| {
                let r = theme::primary_button(ui, icon::RECORD, t!("Naar Opnemen", "Go to Record"));
                if r.on_hover_text(t!("Speel je drums daar in, samen met je pads", "Play your drums there, together with your pads")).clicked() {
                    act = Some(Act::Record);
                }
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if !free || playing {
                    return;
                }
                let more = theme::icon_button_sized(ui, icon::MORE, t!("Meer", "More"), theme::CONTROL_H, false);
                egui::Popup::menu(&more).show(|ui| {
                    if several && ui.button(theme::icon_text(icon::DELETE, t!("Deze drumset weg", "Remove this drum set"))).on_hover_text(t!("Met je slagen erop", "With your hits on it")).clicked() {
                        act = Some(Act::DropSet);
                        ui.close();
                    }
                    let tip = t!("Het liedje speelt weer gewoon met zijn eigen drums; je pads gaan terug naar hun plek", "The song plays its own drums again; your pads go back to where they were");
                    if ui.button(theme::icon_text(icon::DELETE, t!("Alle drums weg", "Remove all drums"))).on_hover_text(tip).clicked() {
                        act = Some(Act::Remove);
                        ui.close();
                    }
                });
                ui.add_enabled_ui(filled, |ui| {
                    let tip = t!(
                        "Verderop in het liedje andere drums spelen, op dezelfde of andere pads.\nDe set begint waar je in het liedje klikte, of na je laatste drums",
                        "Play different drums further on in the song, on the same or other pads.\nThe set starts where you clicked in the song, or after your last drums"
                    );
                    if theme::button(ui, icon::ADD, t!("Nieuwe drumset", "New drum set")).on_hover_text(tip).clicked() {
                        act = Some(Act::NewSet);
                    }
                });
            });
        });
        match act {
            Some(Act::Play) => self.drums_space(now),
            Some(Act::Record) => self.set_studio_tab(super::editor::StudioTab::Record),
            Some(Act::NewSet) => self.new_set(),
            Some(Act::DropSet) => self.drop_set(),
            Some(Act::Remove) => self.remove_kit(),
            None => {}
        }
    }

    /// Spatie bij Drums: afspelen of stoppen.
    pub(super) fn drums_space(&mut self, now: f64) {
        if self.editor.drums.run.is_some() {
            self.drums_stop(now);
        } else if self.game.song.as_ref().is_some_and(|s| s.map.kit.is_some()) {
            self.drums_start(now);
        }
    }

    /// Het hele liedje; slepen kiest het deel dat speelt.
    fn drums_overview(&mut self, ui: &mut egui::Ui, now: f64) {
        let Some(s) = &self.game.song else { return };
        let dur = s.analysis.duration;
        let run = self.editor.drums.run.as_ref();
        let cursor = run.map_or(self.editor.drums.cursor, |r| r.time(now).clamp(r.from, r.to));
        let (first, last) = s.map.played_span(dur);
        let cursor = cursor.clamp(first, last);
        let drag = self.editor.drums.drag;
        let mut range = s.map.part;
        let (resp, x_range) = {
            let pos = ui.input(|i| i.pointer.latest_pos());
            let left = ui.cursor().min.x + 12.0;
            let width = (ui.available_width() - 24.0).max(1.0);
            let at = |x: f32| f64::from(((x - left) / width).clamp(0.0, 1.0)) * dur;
            if let (Some(a), Some(p)) = (drag, pos) {
                range = whole_bars(&s.analysis, a, at(p.x)).or(range);
            }
            let time = format!("{} / {}", fmt_precise(cursor), fmt_precise(dur));
            let text = match range {
                Some((a, b)) => tf!("{} · dit deel speelt: {} – {}", "{} · this part plays: {} – {}", time, fmt_time(a), fmt_time(b)),
                None => tf!("{} · sleep over het liedje om een deel te kiezen", "{} · drag across the song to pick a part", time),
            };
            ui.add(egui::Label::new(theme::small_label(text)).truncate());
            (overview(ui, &s.analysis, cursor, range, &[], false, Sense::click_and_drag()), (left, width))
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
                self.drums_start(now);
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
        let run = self.editor.drums.run.as_ref();
        let placing = self.editor.drums.placing;
        for (k, p) in kit.shown_pads() {
            let mut level = if placing == Some(Place::Drum(k)) { 0.3 + 0.7 * (0.5 + 0.5 * (now * 6.0).sin() as f32) } else { 0.28 };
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
        self.studio_frame = Some(self.studio_device(&frame, page, false, &extra, now));
        frame
    }

    /// Per drum een rij met slagen: klik = slag erbij of weg.
    fn drums_rows(&mut self, ui: &mut egui::Ui, now: f64) {
        let Some(s) = &self.game.song else { return };
        let Some(kit) = &s.map.kit else { return };
        // Een hele drumkit heeft 16 of 32 pads: alleen die met slagen.
        let free = kit.zone == Zone::Free;
        let rows: Vec<usize> = kit.shown_pads().map(|x| x.0).filter(|k| free || kit.hits.iter().any(|h| h.pad == *k)).take(8).collect();
        if rows.is_empty() {
            return;
        }
        let (first, last) = s.map.played_span(s.analysis.duration);
        let run = self.editor.drums.run.as_ref();
        let t = run.map_or(self.editor.drums.cursor, |r| r.time(now).clamp(r.from, r.to));
        let (mut a, len) = self.editor.drums.view.unwrap_or(((t - VIEW * 0.1).clamp(first, (last - VIEW).max(first)), VIEW));
        let len = len.min((last - first).max(2.0));
        if run.is_some() && (t < a || t > a + len * 0.92) {
            a = t - len * 0.06;
        }
        a = a.clamp(first, (last - len).max(first));
        let (v0, v1) = (a, a + len);
        let mut view = Some((a, len));
        let busy = run.is_some();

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
            let text = ui.painter().layout_no_wrap(shown_name(&d.name), FontId::proportional(12.5), theme::TEXT());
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
                resp.on_hover_text(t!(
                    "Klik in een rij = slag erbij of weg · klik op de naam = instellen\nShift+scrollen = verschuiven · Ctrl+scrollen = inzoomen",
                    "Click in a row = add or remove a hit · click the name = settings\nShift+scroll = move · Ctrl+scroll = zoom"
                ));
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
    }

    /// De gekozen drum: verplaatsen, weghalen en instellen. En drums die niet in het liedje zitten.
    fn drums_card(&mut self, ui: &mut egui::Ui) {
        enum Act {
            Add(DrumKind),
            Move(usize),
            Restore(usize),
            /// Weer de klank van het liedje, in plaats van wat je bij Samples knipte.
            Uncut(u32),
            Drop(usize),
        }
        let mut act = None;
        let placing = self.editor.drums.placing;
        let moving = |k: usize| placing == Some(Place::Drum(k));
        let timeline = self.editor.drums.timeline;
        // Klanken uit het liedje kies je hierboven; wat er niet in zit, komt er zo bij.
        let heard: Vec<DrumKind> = self.drum_voices().iter().map(|v| v.kind).collect();
        let missing: Vec<DrumKind> = DrumKind::ALL.into_iter().filter(|k| !heard.contains(k) && !timeline).collect();
        let mut details = self.editor.drums.details;
        let kit = self.game.song.as_ref().and_then(|s| s.map.kit.as_ref());
        let chosen = self.editor.kit_sel.and_then(|k| Some((k, kit?.pads.get(k)?)));
        let cut = chosen.and_then(|(k, _)| self.game.song.as_ref()?.cut(k)).map(|c| c.id);
        if let Some((k, d)) = chosen {
            let own = kit.is_some_and(|kit| kit.hits.iter().any(|h| h.pad == k && h.raw.is_some()));
            theme::card(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    theme::dot_label(ui, theme::led(d.color), "");
                    ui.label(theme::strong(shown_name(&d.name)));
                    ui.label(theme::dim(pad_view::pad_name(d.pad)));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if theme::icon_button(ui, icon::DELETE, t!("Weghalen: deze drum speel je niet zelf", "Remove: you don't play this drum yourself")).clicked() {
                            act = Some(Act::Drop(k));
                        }
                    });
                });
                if let Some(id) = cut {
                    ui.add_space(4.0);
                    ui.horizontal_wrapped(|ui| {
                        ui.label(theme::small_label(t!("Klinkt zoals je hem bij Samples maakte", "Sounds the way you made it in Samples")).color(theme::ACCENT()));
                        let tip = t!("Je eigen klank weg, in al je covers van dit liedje", "Removes your own sound, in all your covers of this song");
                        if theme::button(ui, icon::UNDO, t!("Klank van het liedje", "The song's sound")).on_hover_text(tip).clicked() {
                            act = Some(Act::Uncut(id));
                        }
                    });
                }
                ui.add_space(8.0);
                ui.horizontal_wrapped(|ui| {
                    if theme::pill(ui, if moving(k) { t!("Druk op een pad…", "Press a pad…") } else { t!("Andere pad", "Other pad") }, moving(k))
                        .on_hover_text(t!("Klik daarna op een pad, of druk hem op je Launchpad. Slepen kan ook", "Then click a pad, or press it on your Launchpad. Dragging works too"))
                        .clicked()
                    {
                        act = Some(Act::Move(k));
                    }
                    if theme::pill(ui, t!("Geluid en licht", "Sound and light"), details).clicked() {
                        details = !details;
                    }
                    if own {
                        let r = theme::button(ui, icon::HISTORY, t!("Zoals in het liedje", "As in the song"));
                        let tip = t!(
                            "Je eigen slagen van deze drum weg (in het deel dat speelt); de slagen van het liedje komen terug",
                            "Removes your own hits on this drum (in the part that plays); the song's hits come back"
                        );
                        if r.on_hover_text(tip).clicked() {
                            act = Some(Act::Restore(k));
                        }
                    }
                });
            });
            ui.add_space(12.0);
        }
        if !missing.is_empty() {
            theme::card(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(theme::strong(t!("Niet in dit liedje gevonden", "Not found in this song")));
                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    for &k in &missing {
                        let r = theme::button(ui, icon::ADD, &shown_name(k.name()));
                        if r.on_hover_text(t!("Toevoegen met een ingebouwde klank", "Add with a built-in sound")).clicked() {
                            act = Some(Act::Add(k));
                        }
                    }
                });
            });
            ui.add_space(12.0);
        }
        self.editor.drums.details = details;
        self.split_hint(ui);
        match act {
            Some(Act::Add(kind)) => self.add_drum(kind),
            Some(Act::Move(k)) => self.editor.drums.placing = (!moving(k)).then_some(Place::Drum(k)),
            Some(Act::Drop(k)) => self.drop_drum(k),
            Some(Act::Uncut(id)) => {
                if let Some(key) = self.game.song.as_ref().map(|s| s.key.clone()) {
                    self.forget_cut(&key, id);
                }
            }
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
            None => {}
        }
    }

    /// Bij de tijdlijn: hoe je slagen klinken, en wie ze speelt.
    fn drums_options(&mut self, ui: &mut egui::Ui) {
        let (mut save, mut even) = (false, None);
        let mixing = self.rest_job.is_some();
        {
            let Some(kit) = self.game.song.as_mut().and_then(|s| s.map.kit.as_mut()) else { return };
            theme::card(ui, |ui| {
                ui.set_width(ui.available_width());
                if let Some(mut on) = kit.even() {
                    let tip = t!(
                        "Aan: je slagen vallen precies op de drums van het liedje\nUit: precies zoals jij ze speelde",
                        "On: your hits land exactly on the song's drums\nOff: exactly as you played them"
                    );
                    if option_row(ui, t!("Gelijk met het liedje", "In time with the song"), tip, false, |ui| theme::toggle(ui, &mut on).changed()) {
                        even = Some(on);
                    }
                    ui.add_space(4.0);
                }
                let tip = t!("Elke slag die jij niet speelt, blijft in het liedje klinken", "Every hit you don't play stays in the song");
                save |= option_row(ui, t!("Andere drums horen", "Hear the other drums"), tip, mixing, |ui| theme::toggle(ui, &mut kit.rest).changed());
                ui.add_space(4.0);
                if kit.rest {
                    let tip = t!(
                        "Aan: ligt er een kick op een pad, dan gaat elke kick uit het liedje en klinkt je pad altijd hetzelfde\nUit: alleen de klappen die je speelt gaan eruit, en je pad speelt precies die klap van het liedje",
                        "On: with a kick on a pad, every kick leaves the song and your pad always sounds the same\nOff: only the hits you play leave the song, and your pad plays exactly that hit from the song"
                    );
                    save |= option_row(ui, t!("Mijn drums helemaal uit het liedje", "Take my drums out of the song"), tip, mixing, |ui| theme::toggle(ui, &mut kit.whole).changed());
                    ui.add_space(4.0);
                }
                let tips = [
                    t!("Op het Podium sla je ze zelf", "On the Stage you play them yourself"),
                    t!("Geen zin om te drummen? Dan speelt PadPlay je slagen", "Don't feel like drumming? PadPlay plays your hits"),
                ];
                save |= option_row(ui, t!("Wie speelt de drums?", "Who plays the drums?"), "", false, |ui| {
                    let pick = theme::segmented(ui, &[t!("Ik", "Me"), "PadPlay"], usize::from(kit.auto_drums), &tips);
                    kit.auto_drums = pick.map_or(kit.auto_drums, |i| i == 1);
                    pick.is_some()
                });
            });
        }
        ui.add_space(12.0);
        if let Some(on) = even {
            let found = self.found_hits();
            if let Some(s) = &mut self.game.song
                && let Some(kit) = &mut s.map.kit
            {
                kit.set_even(on, &found, &s.analysis);
            }
            save = true;
        }
        if save {
            self.save_map();
            self.game.refresh_buffers();
            self.game.reset();
        }
    }

    /// Het liedje is opnieuw gesplitst: pads zonder eigen slagen volgen wat er nu gevonden is.
    pub(super) fn own_drums_resplit(&mut self) {
        let Some(s) = &mut self.game.song else { return };
        let (Some(st), Some(kit)) = (&s.stems, s.map.kit.as_mut()) else { return };
        let dur = s.analysis.duration;
        let heard = st.heard(dur);
        let voices = heard.voices();
        kit.resplit(&voices, &|kind| heard.main_voice(kind), &st.hits, &s.analysis);
        self.editor.drums.voices = None;
        self.drums_changed();
        self.toast_good(t!("Opnieuw gesplitst met de AI", "Split again with the AI"));
    }
}

/// Eén kick voor alles, of elke kick die net iets anders klinkt apart.
pub(super) fn one_or_all(ui: &mut egui::Ui, all: &mut bool) {
    let tips = [
        t!("Eén kick, één snare en één hi-hat. Die spelen elke klap van hun soort", "One kick, one snare and one hi-hat. They play every hit of their kind"),
        t!("Kicks die net iets anders klinken krijgen elk een eigen pad", "Kicks that sound slightly different each get their own pad"),
    ];
    if let Some(i) = theme::segmented(ui, &[t!("Eén per soort", "One of each"), t!("Alle klanken", "All sounds")], usize::from(*all), &tips) {
        *all = i == 1;
    }
}

/// Een regel met links wat het is en rechts de keuze. `busy` = er wordt nog aan gerekend.
pub(super) fn option_row(ui: &mut egui::Ui, label: &str, tip: &str, busy: bool, add: impl FnOnce(&mut egui::Ui) -> bool) -> bool {
    ui.horizontal(|ui| {
        ui.set_min_height(theme::CONTROL_H);
        let r = ui.label(label);
        if !tip.is_empty() {
            r.on_hover_text(tip);
            theme::info(ui, tip);
        }
        if busy {
            ui.add(egui::Spinner::new().size(14.0).color(theme::MUTED()));
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), add).inner
    })
    .inner
}

/// De gekozen soorten van het beginscherm.
fn kinds_on(pick: [bool; 3]) -> Vec<DrumKind> {
    [DrumKind::Kick, DrumKind::Snare, DrumKind::HiHat].into_iter().zip(pick).filter(|x| x.1).map(|x| x.0).collect()
}

/// Een klank om op een pad te leggen: naam, hoe vaak hij klinkt, en waar hij al ligt.
fn voice_tile(ui: &mut egui::Ui, v: &Voice, armed: bool, pads: &[Pad]) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(104.0, 34.0), Sense::click_and_drag());
    let c = theme::led(v.color);
    let p = ui.painter();
    let fill = if armed || !pads.is_empty() { c.gamma_multiply(0.22) } else { theme::line(if resp.hovered() { 0.11 } else { 0.06 }) };
    p.rect_filled(rect, 7.0, fill);
    if armed {
        p.rect_stroke(rect, 7.0, Stroke::new(2.0, theme::ACCENT()), StrokeKind::Inside);
    }
    p.rect_filled(Rect::from_min_size(rect.min + Vec2::new(7.0, 8.0), Vec2::new(4.0, rect.height() - 16.0)), 2.0, c);
    p.text(rect.min + Vec2::new(18.0, 4.0), Align2::LEFT_TOP, shown_name(&v.name), FontId::new(12.5, theme::semibold()), theme::TEXT());
    p.text(rect.min + Vec2::new(18.0, 18.0), Align2::LEFT_TOP, format!("{}×", v.count), FontId::proportional(11.0), theme::MUTED());
    if let Some(first) = pads.first() {
        let more = if pads.len() > 1 { format!("{} +{}", pad_view::pad_name(*first), pads.len() - 1) } else { pad_view::pad_name(*first) };
        p.text(rect.right_top() + Vec2::new(-8.0, 5.0), Align2::RIGHT_TOP, more, FontId::proportional(11.0), theme::TEXT());
    }
    resp.on_hover_cursor(CursorIcon::Grab)
        .on_hover_text(t!("Klik = horen en kiezen, daarna een pad aanwijzen\nSlepen naar een pad kan ook", "Click = hear and pick, then point at a pad\nYou can also drag it to a pad"))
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

    #[test]
    fn a_drum_ends_where_you_drag_it() {
        let a = crate::analysis::Analysis { duration: 21.0, bars: (0..10).map(|i| f64::from(i) * 2.0 + 0.5).collect(), ..Default::default() };
        assert_eq!(stretched(&a, (0.0, 21.0), true, 11.0), Some((0.0, 10.5)));
        assert_eq!(stretched(&a, (0.0, 10.5), false, 4.1), Some((4.5, 10.5)));
        assert_eq!(stretched(&a, (4.5, 10.5), false, 15.0), Some((8.5, 10.5)), "er blijft een maat over");
        assert_eq!(stretched(&a, (0.0, 10.5), true, 21.0), None, "weer het hele liedje");
    }
}
