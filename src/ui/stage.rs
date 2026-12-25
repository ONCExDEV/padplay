//! Podium: een eigen plek met alleen de Launchpad, op een zwart scherm.
//!
//! Je kiest een cover, een liedje of een geïmporteerd project en speelt. Alles is donker tot je
//! drukt: geen knopkleuren, aanwijzingen of indeling, ook niet op de echte Launchpad; alleen de
//! lichten van de cover of het project zelf. De zwevende balk bovenaan verschijnt als je er met de
//! muis naartoe gaat. Het Podium is in elk thema zwart en heeft daarom eigen, vaste kleuren.

use super::pad_view::{self, PadOptions};
use super::profiles::{ProfileAction, ProfileCard};
use super::theme::{self, icon};
use super::{App, Tab};
use crate::device::{Frame, PadEvent};
use crate::project::runtime::Mode as ProjectMode;
use crate::project::store::Summary;
use eframe::egui::{self, Align2, Color32, CornerRadius, FontId, Key, Modifiers, Rect, Sense, Stroke, StrokeKind, Vec2, pos2};
use std::path::PathBuf;

/// Wat er op het Podium staat.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Source {
    /// Het geladen liedje met zijn cover.
    Cover,
    /// Het geopende Launchpad-project.
    Project,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum PickTab {
    #[default]
    Covers,
    Songs,
    Projects,
}

impl PickTab {
    const ALL: [PickTab; 3] = [PickTab::Covers, PickTab::Songs, PickTab::Projects];
}

pub(super) struct StageState {
    pub source: Option<Source>,
    /// Rechtstreeks geopend vanaf een cover of project: dan komt de kiezer niet eerst.
    pub direct: bool,
    picking: bool,
    tab: PickTab,
    query: String,
    /// Waar je vandaan kwam (Esc gaat daarnaar terug).
    back: Tab,
    entered: f64,
}

impl Default for StageState {
    fn default() -> Self {
        Self { source: None, direct: false, picking: false, tab: PickTab::default(), query: String::new(), back: Tab::Library, entered: 0.0 }
    }
}

/// Wat je in de kiezer aanklikte.
enum Pick {
    Cover(PathBuf, usize),
    Song(usize),
    Project(String),
}

/// Hoogte van de zwevende balk, en de ruimte tot de rand van het venster.
const BAR_H: f32 = 52.0;
const BAR_GAP: f32 = 12.0;

// De kleuren van het Podium, los van het thema.
const BAR: Color32 = Color32::from_rgb(24, 25, 29);
const LINE: Color32 = Color32::from_rgb(47, 49, 55);
const HOT: Color32 = Color32::from_rgb(45, 47, 53);
const INK: Color32 = Color32::from_rgb(240, 241, 243);
const SOFT: Color32 = Color32::from_rgb(166, 169, 176);
const FAINT: Color32 = Color32::from_rgb(84, 87, 94);
/// Zo lang (s) blijft de balk na het openen staan, zodat je ziet dat hij er is.
const BAR_INTRO: f64 = 3.5;

/// Wat er na het openen van het Podium klaarstaat, afhankelijk van waar je vandaan komt.
fn source_after(from: Tab, last: Option<Source>, song: bool, project: bool) -> Option<Source> {
    let valid = |s: Source| match s {
        Source::Cover => song,
        Source::Project => project,
    };
    let preferred = match from {
        Tab::Projects => Some(Source::Project),
        Tab::Settings | Tab::Stage => last,
        _ => Some(Source::Cover),
    };
    preferred.into_iter().chain(last).chain([Source::Cover, Source::Project]).find(|s| valid(*s))
}

/// Het beeld op het scherm feller of zwakker. Het scherm tilt zwakke kleuren op (`led_vivid`), dus
/// in het kwadraat: 50% ziet er dan ook half zo fel uit.
pub(super) fn dim(frame: &mut Frame, level: f32) {
    if level != 1.0 {
        for c in frame.0.iter_mut() {
            *c = c.gain(level * level);
        }
    }
}

impl App {
    /// Speelt er op het Podium een project (in plaats van een cover)?
    pub(super) fn stage_project(&self) -> bool {
        self.tab == Tab::Stage && self.stage.source == Some(Source::Project) && self.projects.has_player()
    }

    /// Staan de live effecten op de rechterrij?
    pub(super) fn stage_fx(&self) -> bool {
        self.tab == Tab::Stage && self.cfg.stage_fx && !self.stage.picking
    }

    /// Elke frame, vóór de knoppen: het Podium in- en uitgaan.
    pub(super) fn stage_tick(&mut self, now: f64) {
        let on = self.tab == Tab::Stage;
        if on && self.prev_tab != Tab::Stage {
            let first = self.stage.source.is_none() && !self.stage.direct;
            self.stage.back = self.prev_tab;
            self.stage.entered = now;
            self.stage.source = source_after(self.prev_tab, self.stage.source, self.game.song.is_some(), self.projects.has_player());
            // De eerste keer (of als er niets klaarstaat) eerst kiezen.
            self.stage.picking = first || self.stage.source.is_none();
            self.stage.direct = false;
            self.device.stop_text();
            if self.stage.source == Some(Source::Project) {
                self.projects.play_empty();
            }
        } else if !on && self.prev_tab == Tab::Stage {
            self.stage.picking = false;
            self.ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(false));
        }
        if on != self.game.on_stage() {
            self.game.set_stage(on);
            if !on {
                self.game.set_mode(self.cfg.mode);
            }
        }
    }

    fn stage_fullscreen(&self) -> bool {
        self.ctx.input(|i| i.viewport().fullscreen.unwrap_or(false))
    }

    fn toggle_stage_fullscreen(&self) {
        self.ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(!self.stage_fullscreen()));
    }

    /// Sneltoetsen op het Podium: Esc = terug, F11 = volledig scherm, spatie of R = opnieuw.
    pub(super) fn stage_key(&mut self, key: Key, modifiers: Modifiers, now: f64) {
        if self.stage.picking || self.video.open() {
            return;
        }
        match key {
            Key::F11 => self.toggle_stage_fullscreen(),
            Key::Escape if self.stage_fullscreen() => self.toggle_stage_fullscreen(),
            Key::Escape => self.tab = self.stage.back,
            Key::ArrowUp if modifiers.shift_only() => self.cfg.set_stage_brightness(self.cfg.stage_brightness + 0.05),
            Key::ArrowDown if modifiers.shift_only() => self.cfg.set_stage_brightness(self.cfg.stage_brightness - 0.05),
            Key::Space | Key::R if modifiers.is_none() => self.stage_restart(now),
            // Een pedaal om bladmuziek om te slaan stuurt ook deze toetsen.
            Key::PageDown => self.stage_step(1),
            Key::PageUp => self.stage_step(-1),
            Key::ArrowRight if modifiers.command => self.stage_step(1),
            Key::ArrowLeft if modifiers.command => self.stage_step(-1),
            _ => {}
        }
    }

    /// De covers die bij elkaar horen: dezelfde map als de cover die nu op het Podium staat, op naam.
    /// Een map is zo ook je setlist. Geeft de covers en de plek van deze.
    fn stage_set(&mut self) -> Option<(Vec<SetItem>, usize)> {
        if self.stage.source != Some(Source::Cover) || self.load_job.is_some() {
            return None;
        }
        self.load_profiles();
        let (path, version) = (self.current_path.clone()?, self.versions.active?);
        let cards = self.profiles.as_deref()?;
        let here = cards.iter().find(|c| c.path == path && c.version == version)?;
        let mut set: Vec<&ProfileCard> = cards.iter().filter(|c| c.folder == here.folder).collect();
        set.sort_by_cached_key(|c| (natural(&c.head), natural(&c.sub), c.version));
        let at = set.iter().position(|c| c.path == path && c.version == version)?;
        Some((set.into_iter().map(|c| (c.path.clone(), c.version, c.head.clone())).collect(), at))
    }

    /// Naar de volgende (of vorige) cover van de setlist.
    fn stage_step(&mut self, dir: i32) {
        let Some((set, at)) = self.stage_set() else { return };
        if let Some((path, version, _)) = usize::try_from(at as i32 + dir).ok().and_then(|i| set.get(i)).cloned() {
            self.stage_open(Pick::Cover(path, version));
        }
    }

    /// Alles stil en donker, en weer vooraan beginnen.
    fn stage_restart(&mut self, now: f64) {
        match self.stage.source {
            Some(Source::Project) => self.projects.play_empty(),
            Some(Source::Cover) => self.game.start(now),
            None => {}
        }
    }

    /// Titel en ondertitel van wat er klaarstaat.
    pub(super) fn stage_title(&self) -> Option<(String, String)> {
        match self.stage.source? {
            Source::Cover => self.game.song.as_ref().map(|s| (s.track.display(), self.current_cover_name())),
            Source::Project => self.projects.title().map(|t| (t, "Launchpad-project".to_string())),
        }
    }

    /// Het beeld van het project, met de live effecten erbij.
    pub(super) fn stage_project_frame(&self) -> Frame {
        let mut f = self.projects.picture().unwrap_or_default().0;
        if self.stage_fx() {
            self.perform_column(&mut f, 8);
        }
        f
    }

    pub(super) fn stage_view(&mut self, ui: &mut egui::Ui) {
        let now = self.now();
        let full = ui.max_rect();
        ui.painter().rect_filled(full, 0.0, Color32::BLACK);
        // De Launchpad zo groot als past; boven blijft ruimte vrij voor de balk.
        let room = Rect::from_min_max(pos2(full.left() + 20.0, full.top() + BAR_GAP + BAR_H + 10.0), pos2(full.right() - 20.0, full.bottom() - 18.0));
        let size = room.width().min(room.height()).max(200.0);
        let pad_rect = Rect::from_center_size(pos2(room.center().x, room.top() + room.height().max(size) / 2.0), Vec2::splat(size));
        let project = self.stage_project();
        let (mut frame, loading) = if project {
            self.projects.picture().unwrap_or_default()
        } else if self.stage.source == Some(Source::Cover) {
            (self.screen_frame.clone(), self.load_job.is_some().then_some(None))
        } else {
            (Frame::default(), self.load_job.is_some().then_some(None))
        };
        let fx = self.stage_fx();
        if fx && self.stage.source != Some(Source::Cover) {
            self.perform_column(&mut frame, 8);
        }
        dim(&mut frame, self.cfg.stage_brightness);
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(pad_rect).layout(egui::Layout::top_down(egui::Align::Min)).id_salt("stage_pads"));
        let opts = PadOptions { stage: true, ..Default::default() };
        let r = pad_view::launchpad(&mut child, &frame, size, &mut self.pad_state, &opts);
        let mut r = r;
        if fx {
            self.perform_names(ui, pad_rect, 8);
            for (list, on) in [(&mut r.pressed, true), (&mut r.released, false)] {
                list.retain(|p| match p.right_index() {
                    Some(i) => {
                        self.perform_button(i as usize, on);
                        false
                    }
                    None => true,
                });
            }
        }
        if project {
            for p in &r.pressed {
                self.projects.pad(PadEvent { pad: *p, pressed: true, velocity: 110 });
            }
            for p in &r.released {
                self.projects.pad(PadEvent { pad: *p, pressed: false, velocity: 0 });
            }
        } else {
            self.feed_pad_response(&r);
        }
        if let Some(part) = loading {
            let text = match part {
                Some(f) => tf!("Klanken laden… {:.0}%", "Loading sounds… {:.0}%", f * 100.0),
                None => t!("Laden…", "Loading…").to_string(),
            };
            ui.painter().text(pos2(full.center().x, full.top() + BAR_GAP + BAR_H / 2.0), Align2::CENTER_CENTER, text, FontId::proportional(13.0), SOFT);
        }
        // Tijdens het opnemen altijd te zien, ook als de balk weg is.
        if let Some(t) = self.video_rec_time() {
            let at = pos2(full.right() - 20.0, full.top() + BAR_GAP + BAR_H / 2.0);
            let r = ui.painter().text(at, Align2::RIGHT_CENTER, crate::util::fmt_time(t), FontId::monospace(12.5), SOFT);
            ui.painter().circle_filled(pos2(r.left() - 11.0, at.y), 4.5, theme::REC.gamma_multiply(0.6 + 0.4 * (t * 3.0).sin().abs() as f32));
        }
        if self.stage.source.is_none() && self.load_job.is_none() && !self.stage.picking {
            self.stage_welcome(ui, pad_rect);
        }
        self.stage_bar(ui, full, now);
        self.stage_picker(ui.ctx());
    }

    /// Nog niets gekozen: één knop, midden op het Podium.
    fn stage_welcome(&mut self, ui: &mut egui::Ui, pads: Rect) {
        let text = t!("Kiezen wat je speelt", "Choose what to play");
        let g = ui.painter().layout_no_wrap(text.to_string(), FontId::new(14.0, theme::semibold()), BAR);
        let r = Rect::from_center_size(pads.center(), g.size() + Vec2::new(44.0, 24.0));
        let resp = ui.interact(r, ui.scope_id().with("stage_welcome"), Sense::click());
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, text));
        ui.painter().rect_filled(r, CornerRadius::same(255), if resp.hovered() { Color32::WHITE } else { INK });
        ui.painter().galley(r.center() - g.size() / 2.0, g, BAR);
        if resp.clicked() {
            self.open_stage_picker();
        }
    }

    /// De zwevende balk: wat er speelt (klik = iets anders kiezen), opnieuw, opnemen, geluid en licht.
    fn stage_bar(&mut self, ui: &mut egui::Ui, full: Rect, now: f64) {
        let near = ui.input(|i| i.pointer.latest_pos()).is_some_and(|p| full.contains(p) && p.y < full.top() + BAR_GAP + BAR_H + 20.0);
        // Tijdens het schuiven van het volume blijft de balk staan.
        let held = ui.input(|i| i.pointer.any_down()) && ui.ctx().data(|d| d.get_temp::<bool>(egui::Id::unique("stage_bar_held")).unwrap_or(false));
        let show = near || held || self.stage.source.is_none() || now - self.stage.entered < BAR_INTRO;
        ui.ctx().data_mut(|d| d.insert_temp(egui::Id::unique("stage_bar_held"), show && (near || held)));
        let a = ui.ctx().animate_bool_with_time(egui::Id::unique("stage_bar"), show, 0.18);
        if a < 0.02 {
            return;
        }
        // Smal venster: korte schuiven, en de naam van de cover valt weg.
        let small = full.width() < 860.0;
        let w = (full.width() - 2.0 * BAR_GAP).min(1040.0);
        // Hij schuift een klein stukje mee omlaag.
        let top = full.top() + BAR_GAP - (1.0 - a) * 10.0;
        let rect = Rect::from_min_size(pos2(full.center().x - w / 2.0, top), Vec2::new(w, BAR_H));
        let mut bar = ui.new_child(egui::UiBuilder::new().max_rect(rect.shrink2(Vec2::new(8.0, 0.0))).layout(egui::Layout::right_to_left(egui::Align::Center)).id_salt("stage_bar"));
        bar.set_opacity(a);
        bar.painter().with_clip_rect(full).rect(rect, CornerRadius::same(theme::PANEL_RADIUS), BAR, Stroke::new(1.0, LINE), StrokeKind::Inside);
        let ui = &mut bar;
        ui.spacing_mut().item_spacing.x = 4.0;

        let fs = self.stage_fullscreen();
        if bar_button(ui, if fs { icon::SMALLER } else { icon::LARGER }, if fs { t!("Venster (F11)", "Window (F11)") } else { t!("Volledig scherm (F11)", "Full screen (F11)") }, false, true) {
            self.toggle_stage_fullscreen();
        }
        bar_line(ui);
        self.stage_brightness_control(ui, small);
        self.stage_volume(ui, small);
        bar_line(ui);
        let fx = t!(
            "Live effecten op de rechterrij van je Launchpad: echo, opbouw, stotter en meer. Vasthouden = aan",
            "Live effects on the right column of your Launchpad: echo, build-up, stutter and more. Hold = on"
        );
        if bar_button(ui, icon::SLIDERS, fx, self.cfg.stage_fx, true) {
            self.cfg.stage_fx ^= true;
        }
        if self.stage_record_button(ui, small, now) {
            self.video_record();
        }
        if bar_button(ui, icon::RESTART, t!("Opnieuw beginnen: alles stil en donker (spatie)", "Start over: everything silent and dark (space)"), false, self.stage.source.is_some()) {
            self.stage_restart(now);
        }
        bar_line(ui);

        // Links: terug, wat er speelt, en de covers ernaast in dezelfde map.
        let left = Rect::from_min_max(pos2(rect.left() + 8.0, rect.top()), pos2(ui.min_rect().left() - 6.0, rect.bottom()));
        let mut ui = ui.new_child(egui::UiBuilder::new().max_rect(left).layout(egui::Layout::left_to_right(egui::Align::Center)).id_salt("stage_bar_left"));
        let ui = &mut ui;
        ui.spacing_mut().item_spacing.x = 4.0;
        if bar_button(ui, icon::BACK, t!("Terug (Esc)", "Back (Esc)"), false, true) {
            self.tab = self.stage.back;
        }
        let set = self.stage_set().filter(|s| s.0.len() > 1);
        self.stage_now(ui, small, if set.is_some() { 80.0 } else { 0.0 });
        if let Some((set, at)) = set {
            let near = |i: Option<usize>| i.and_then(|i| set.get(i)).map(|c| c.2.clone());
            for (dir, ic, key, name) in [(-1, icon::PREV, "Page Up", near(at.checked_sub(1))), (1, icon::NEXT, "Page Down", near(Some(at + 1)))] {
                let tip = name.as_ref().map_or(String::new(), |n| tf!("{n} ({key})\nCovers uit dezelfde map, op naam", "{n} ({key})\nCovers from the same folder, by name"));
                if bar_button(ui, ic, &tip, false, name.is_some()) {
                    self.stage_step(dir);
                }
            }
        }
    }

    /// Hoesje en naam van wat er klaarstaat; klikken opent de kiezer.
    fn stage_now(&mut self, ui: &mut egui::Ui, small: bool, keep: f32) {
        let title = self.stage_title();
        let art = match self.stage.source {
            Some(Source::Cover) if self.cfg.show_covers => self.current_path.clone().and_then(|p| self.covers.get(&self.ctx, &p)),
            _ => None,
        };
        let (name, sub) = title.clone().unwrap_or_else(|| (t!("Kiezen wat je speelt", "Choose what to play").to_string(), String::new()));
        let (font, below) = (FontId::new(13.5, theme::semibold()), FontId::proportional(11.5));
        let pic = if title.is_some() { 46.0 } else { 8.0 };
        let room = (ui.available_width() - keep - pic - 28.0).max(40.0);
        let name = super::library::fit(ui, &name, &font, room);
        let sub = if small { String::new() } else { super::library::fit(ui, &sub, &below, room) };
        let (a, b) = (ui.painter().layout_no_wrap(name, font, INK), ui.painter().layout_no_wrap(sub, below, SOFT));
        let text = a.size().x.max(b.size().x);
        let (r, resp) = ui.allocate_exact_size(Vec2::new(pic + text + 28.0, 42.0), Sense::click());
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::ComboBox, true, t!("Kiezen", "Choose")));
        let p = ui.painter();
        if resp.hovered() {
            p.rect_filled(r, CornerRadius::same(10), HOT);
        }
        if title.is_some() {
            let at = Rect::from_center_size(pos2(r.left() + 22.0, r.center().y), Vec2::splat(34.0));
            match &art {
                Some(t) => theme::paint_cover(p, at, Some(t), SOFT),
                None => {
                    p.rect_filled(at, CornerRadius::same(5), HOT);
                    p.text(at.center(), Align2::CENTER_CENTER, if self.stage.source == Some(Source::Project) { icon::GRID } else { icon::MUSIC }, FontId::proportional(14.0), SOFT);
                }
            }
        }
        let x = r.left() + pic;
        let single = b.size().x < 1.0;
        let mid = a.size().y / 2.0;
        p.galley(pos2(x, r.center().y - if single { mid } else { 17.0 }), a, INK);
        p.galley(pos2(x, r.center().y + 2.0), b, SOFT);
        p.text(pos2(x + text + 14.0, r.center().y), Align2::CENTER_CENTER, icon::CHEVRON_DOWN, FontId::proportional(9.5), SOFT);
        if resp.on_hover_text(t!("Een andere cover, een ander liedje of een project", "Another cover, another song or a project")).clicked() {
            self.open_stage_picker();
        }
    }

    fn stage_record_button(&self, ui: &mut egui::Ui, small: bool, now: f64) -> bool {
        let rec = self.video_rec_time();
        let text = match rec {
            Some(t) => crate::util::fmt_time(t),
            None if small => String::new(),
            None => t!("Opnemen", "Record").to_string(),
        };
        let g = ui.painter().layout_no_wrap(text, FontId::new(12.5, theme::semibold()), INK);
        let (r, resp) = ui.allocate_exact_size(Vec2::new(if g.size().x > 1.0 { g.size().x + 40.0 } else { 34.0 }, 34.0), Sense::click());
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, t!("Opnemen", "Record")));
        let p = ui.painter();
        if rec.is_some() {
            p.rect_filled(r, CornerRadius::same(10), theme::REC.gamma_multiply(0.65 + 0.35 * ((now * 4.0).sin() as f32).abs()));
        } else if resp.hovered() {
            p.rect_filled(r, CornerRadius::same(10), HOT);
        }
        p.circle_filled(pos2(r.left() + 17.0, r.center().y), 5.0, if rec.is_some() { INK } else { theme::REC });
        p.galley(pos2(r.left() + 29.0, r.center().y - g.size().y / 2.0), g, INK);
        let tip = if rec.is_some() {
            t!("Klaar: de opname als video bewaren", "Done: save the recording as a video")
        } else {
            t!("Neem op wat je speelt, en bewaar het als video", "Record what you play and save it as a video")
        };
        resp.on_hover_text(tip).clicked()
    }

    fn stage_volume(&mut self, ui: &mut egui::Ui, small: bool) {
        let muted = self.cfg.muted || self.cfg.volume <= 0.0;
        let mut v = self.cfg.volume;
        let (ic, tip) = if muted { (icon::MUTE, t!("Geluid aan (Ctrl+M)", "Sound on (Ctrl+M)")) } else { (icon::VOLUME, t!("Geluid uit (Ctrl+M)", "Sound off (Ctrl+M)")) };
        let help = t!(
            "Volume van alles in PadPlay (Ctrl+pijl omhoog of omlaag)\nBoven 100% wordt het harder dan normaal",
            "Volume of everything in PadPlay (Ctrl+arrow up or down)\nAbove 100% is louder than normal"
        );
        let clicked = bar_slider(ui, (ic, tip), &mut v, 0.0..=crate::config::VOLUME_MAX, help, small);
        if clicked {
            if muted && v <= 0.0 {
                self.cfg.volume = 0.5;
            }
            self.cfg.muted = !muted;
        } else if v != self.cfg.volume {
            self.cfg.volume = v;
            self.cfg.muted = false;
        }
    }

    /// Hoe fel de lichten op het Podium zijn; op het zonnetje klikken = 100%.
    fn stage_brightness_control(&mut self, ui: &mut egui::Ui, small: bool) {
        let mut level = self.cfg.stage_brightness;
        let help = t!(
            "Hoe fel de lichten zijn, hier en op je Launchpad (Shift+pijl omhoog of omlaag)\nBoven 100% worden zwakke kleuren feller; wat al vol brandt blijft gelijk",
            "How bright the lights are, here and on your Launchpad (Shift+arrow up or down)\nAbove 100% faint colours get brighter; what is already at full stays the same"
        );
        if bar_slider(ui, (icon::BRIGHTNESS, t!("Weer normaal (100%)", "Back to normal (100%)")), &mut level, crate::config::STAGE_BRIGHTNESS, help, small) {
            level = 1.0;
        }
        if level != self.cfg.stage_brightness {
            self.cfg.set_stage_brightness(level);
        }
    }

    pub(super) fn open_stage_picker(&mut self) {
        self.stage.picking = true;
        self.stage.query.clear();
        // Nieuwe covers en projecten meteen laten zien.
        self.profiles = None;
    }

    /// Venster: kies een eigen cover, een liedje of een project.
    fn stage_picker(&mut self, ctx: &egui::Context) {
        if !self.stage.picking {
            return;
        }
        self.load_profiles();
        self.load_projects();
        let words: Vec<String> = self.stage.query.split_whitespace().map(str::to_lowercase).collect();
        let hit = |text: &str| {
            let t = text.to_lowercase();
            words.iter().all(|w| t.contains(w.as_str()))
        };
        let covers: Vec<&ProfileCard> = self.profiles.iter().flatten().filter(|c| hit(&format!("{} {}", c.song, c.name))).collect();
        let songs = self.library.search(&self.stage.query);
        let projects: Vec<&Summary> = self.projects.list().iter().filter(|s| s.status.can_play() && hit(&s.meta.title)).collect();
        let mut tab = self.stage.tab;
        let mut query = self.stage.query.clone();
        let mut pick: Option<Pick> = None;
        let mut close = false;
        let height = (ctx.content_rect().height() - 240.0).clamp(160.0, 480.0);
        let (show_art, art_ctx, art) = (self.cfg.show_covers, self.ctx.clone(), &mut self.covers);
        let mut art_of = |p: &std::path::Path| if show_art { art.get(&art_ctx, p) } else { None };
        let resp = theme::modal(ctx, "padplay_stage_pick").show(ctx, |ui| {
            ui.set_width(540.0);
            ui.horizontal(|ui| {
                ui.label(theme::title(t!("Wat wil je spelen?", "What do you want to play?")));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    close = theme::icon_button(ui, icon::CLOSE, t!("Sluiten (Esc)", "Close (Esc)")).clicked();
                });
            });
            ui.add_space(12.0);
            let sel = PickTab::ALL.iter().position(|t| *t == tab).unwrap_or(0);
            if let Some(i) = theme::split_tabs(ui, &["Covers", t!("Liedjes", "Songs"), t!("Projecten", "Projects")], sel) {
                tab = PickTab::ALL[i];
            }
            ui.add_space(8.0);
            theme::search_field(ui, &mut query, t!("Zoeken", "Search"));
            ui.add_space(8.0);
            let n = match tab {
                PickTab::Covers => covers.len(),
                PickTab::Songs => songs.len(),
                PickTab::Projects => projects.len(),
            };
            ui.spacing_mut().item_spacing.y = 0.0;
            egui::ScrollArea::vertical().id_salt(("stage_pick", sel)).min_scrolled_height(height).max_height(height).auto_shrink([false, false]).show_rows(ui, ROW_H, n, |ui, range| {
                for i in range {
                    match tab {
                        PickTab::Covers => {
                            let c = covers[i];
                            let tex = art_of(&c.path);
                            if pick_row(ui, Thumb::Art(tex.as_ref(), &c.song), &c.head, &c.sub, &c.preview).clicked() {
                                pick = Some(Pick::Cover(c.path.clone(), c.version));
                            }
                        }
                        PickTab::Songs => {
                            let t = &self.library.tracks[songs[i]];
                            let artist = if t.artist.is_empty() { t!("Onbekende artiest", "Unknown artist") } else { &t.artist };
                            let tex = art_of(&t.path);
                            if pick_row(ui, Thumb::Art(tex.as_ref(), &t.title), &t.title, artist, &[]).clicked() {
                                pick = Some(Pick::Song(songs[i]));
                            }
                        }
                        PickTab::Projects => {
                            let s = projects[i];
                            let sub = format!("{:.0} BPM", s.bpm);
                            if pick_row(ui, Thumb::Icon(icon::GRID), &s.meta.title, &sub, &[]).clicked() {
                                pick = Some(Pick::Project(s.id.clone()));
                            }
                        }
                    }
                }
                if n == 0 {
                    ui.add_space(24.0);
                    let text = match (words.is_empty(), tab) {
                        (false, _) => t!("Niets gevonden.", "Nothing found."),
                        (true, PickTab::Covers) => t!(
                            "Je hebt nog geen eigen covers. Kies een liedje of een project, of maak een cover in de Studio.",
                            "You have no covers of your own yet. Choose a song or a project, or make a cover in the Studio."
                        ),
                        (true, PickTab::Songs) => t!("Je bibliotheek is nog leeg.", "Your library is still empty."),
                        (true, PickTab::Projects) => t!("Je hebt nog geen projecten. Importeer er een bij Projecten.", "You have no projects yet. Import one in Projects."),
                    };
                    ui.vertical_centered(|ui| ui.add(egui::Label::new(theme::dim(text)).wrap()));
                }
            });
        });
        let dismissed = close || resp.should_close();
        self.stage.tab = tab;
        self.stage.query = query;
        if let Some(p) = pick {
            self.stage.picking = false;
            self.stage_open(p);
        } else if dismissed {
            self.stage.picking = false;
        }
    }

    fn stage_open(&mut self, p: Pick) {
        match p {
            Pick::Cover(path, version) => {
                self.stage.source = Some(Source::Cover);
                self.game.stop();
                self.start_profile(path, ProfileAction::Open { version, tab: Tab::Stage });
            }
            Pick::Song(i) => {
                self.stage.source = Some(Source::Cover);
                self.game.stop();
                self.selected = Some(i);
                if self.library.tracks.get(i).map(|t| &t.path) != self.current_path.as_ref() || self.game.song.is_none() {
                    self.load_track(i, false);
                }
            }
            Pick::Project(id) => {
                // Openen springt naar Projecten; hier blijven we op het Podium.
                let before = self.stage.source;
                self.open_project(&id);
                let ok = self.projects.open_id() == Some(id.as_str()) && self.projects.has_player();
                self.stage.source = if ok { Some(Source::Project) } else { before };
                self.tab = Tab::Stage;
            }
        }
    }
}

/// Een cover in de setlist: liedje, cover en naam.
type SetItem = (PathBuf, usize, String);

/// Sorteersleutel waarin getallen als getal tellen: "2 Intro" komt voor "10 Slot".
fn natural(s: &str) -> Vec<(u64, String)> {
    let mut out: Vec<(u64, String)> = Vec::new();
    let mut rest = s.trim();
    while !rest.is_empty() {
        let digits = rest.find(|c: char| !c.is_ascii_digit()).unwrap_or(rest.len());
        let (num, tail) = rest.split_at(digits);
        let text = tail.find(|c: char| c.is_ascii_digit()).unwrap_or(tail.len());
        // Zonder getal vooraan: na alles wat wel een nummer heeft.
        out.push((num.parse().unwrap_or(u64::MAX), tail[..text].to_lowercase()));
        rest = &tail[text..];
    }
    out
}

/// Knop in de zwevende balk.
fn bar_button(ui: &mut egui::Ui, ic: &str, tip: &str, on: bool, enabled: bool) -> bool {
    let (r, resp) = ui.allocate_exact_size(Vec2::splat(34.0), if enabled { Sense::click() } else { Sense::hover() });
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, tip));
    let fill = if on {
        INK
    } else if resp.hovered() && enabled {
        HOT
    } else {
        Color32::TRANSPARENT
    };
    ui.painter().rect_filled(r, CornerRadius::same(10), fill);
    let ink = match (enabled, on) {
        (false, _) => FAINT,
        (_, true) => BAR,
        _ if resp.hovered() => INK,
        _ => SOFT,
    };
    ui.painter().text(r.center(), Align2::CENTER_CENTER, ic, FontId::proportional(15.0), ink);
    if tip.is_empty() { resp } else { resp.on_hover_text(tip) }.clicked()
}

fn bar_line(ui: &mut egui::Ui) {
    let (r, _) = ui.allocate_exact_size(Vec2::new(13.0, 22.0), Sense::hover());
    ui.painter().vline(r.center().x, r.y_range(), Stroke::new(1.0, LINE));
}

/// Pictogram met een schuif en het percentage. Scrollen erboven werkt ook; dubbelklik op de schuif = 100%.
/// Geeft terug of er op het pictogram geklikt is.
fn bar_slider(ui: &mut egui::Ui, (ic, tip): (&str, &str), value: &mut f32, range: std::ops::RangeInclusive<f32>, help: &str, small: bool) -> bool {
    let w = if small { 46.0 } else { 84.0 };
    // De balk loopt van rechts naar links: eerst het percentage, dan de schuif, dan het pictogram.
    if !small {
        let (r, _) = ui.allocate_exact_size(Vec2::new(36.0, 34.0), Sense::hover());
        ui.painter().text(pos2(r.left() + 4.0, r.center().y), Align2::LEFT_CENTER, format!("{:.0}%", *value * 100.0), FontId::proportional(11.5), SOFT);
    }
    let (r, resp) = ui.allocate_exact_size(Vec2::new(w, 34.0), Sense::click_and_drag());
    let (lo, hi) = (*range.start(), *range.end());
    if let Some(q) = resp.interact_pointer_pos().filter(|_| resp.dragged() || resp.clicked()) {
        *value = lo + ((q.x - r.left() - 6.0) / (w - 12.0)).clamp(0.0, 1.0) * (hi - lo);
        // Rond 100% klikt hij vast.
        if (*value - 1.0).abs() < 0.03 {
            *value = 1.0;
        }
    }
    if resp.double_clicked() {
        *value = 1.0;
    }
    if resp.contains_pointer() {
        *value = (*value + ui.input(|i| i.smooth_scroll_delta().y) * 0.0015).clamp(lo, hi);
    }
    let x = r.left() + 6.0 + (*value - lo) / (hi - lo) * (w - 12.0);
    let line = |a: f32, b: f32| Rect::from_min_max(pos2(a, r.center().y - 2.0), pos2(b, r.center().y + 2.0));
    ui.painter().rect_filled(line(r.left(), r.right()), CornerRadius::same(2), LINE);
    ui.painter().rect_filled(line(r.left(), x), CornerRadius::same(2), SOFT);
    ui.painter().circle_filled(pos2(x, r.center().y), if resp.hovered() || resp.dragged() { 7.0 } else { 6.0 }, INK);
    resp.on_hover_text(help);
    bar_button(ui, ic, tip, false, true)
}

const ROW_H: f32 = 56.0;

enum Thumb<'a> {
    /// Hoesje; zonder hoesje een vlak met de naam van het liedje.
    Art(Option<&'a egui::TextureHandle>, &'a str),
    Icon(&'static str),
}

/// Rij in de kiezer: hoesje, titel en ondertitel, en rechts hoe de pads van een cover eruitzien.
fn pick_row(ui: &mut egui::Ui, thumb: Thumb, title: &str, sub: &str, pads: &[(u8, u8, crate::device::Rgb)]) -> egui::Response {
    let (r, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), ROW_H), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, format!("{title} – {sub}")));
    let p = ui.painter();
    if resp.hovered() {
        p.rect_filled(r.shrink2(Vec2::new(0.0, 1.0)), CornerRadius::same(theme::PILL), theme::HOVER());
    }
    let t = Rect::from_center_size(pos2(r.left() + 30.0, r.center().y), Vec2::splat(42.0));
    match thumb {
        Thumb::Art(Some(tex), _) => theme::paint_cover(p, t, Some(tex), theme::FAINT()),
        Thumb::Art(None, name) => super::library::placeholder(p, t, name),
        Thumb::Icon(i) => {
            p.rect_filled(t, CornerRadius::same(5), theme::DEVICE());
            p.text(t.center(), Align2::CENTER_CENTER, i, FontId::proportional(15.0), theme::DEVICE_TEXT);
        }
    }
    let mut end = r.right() - 10.0;
    if !pads.is_empty() {
        let q = Rect::from_center_size(pos2(r.right() - 28.0, r.center().y), Vec2::splat(36.0));
        p.rect_filled(q, CornerRadius::same(5), theme::DEVICE());
        let inner = q.shrink(3.0);
        let s = inner.width() / 8.0;
        for (c, row, col) in pads {
            let min = inner.min + Vec2::new(f32::from(*c) * s, f32::from(*row) * s);
            p.rect_filled(Rect::from_min_size(min, Vec2::splat(s - 0.8)), CornerRadius::same(1), theme::led_vivid(*col));
        }
        end = q.left() - 12.0;
    }
    let tf = FontId::new(13.5, theme::semibold());
    let sf = FontId::proportional(12.0);
    let x = t.right() + 12.0;
    let title = super::library::fit(ui, title, &tf, end - x);
    let sub = super::library::fit(ui, sub, &sf, end - x);
    let p = ui.painter();
    p.text(pos2(x, r.center().y - 8.5), Align2::LEFT_CENTER, title, tf, theme::TEXT());
    p.text(pos2(x, r.center().y + 9.5), Align2::LEFT_CENTER, sub, sf, theme::MUTED());
    resp
}

impl super::projects::ProjectsState {
    pub(super) fn list(&self) -> &[Summary] {
        self.list.as_deref().unwrap_or_default()
    }

    pub(super) fn has_player(&self) -> bool {
        self.player.is_some()
    }

    fn open_id(&self) -> Option<&str> {
        self.open_id.as_deref()
    }

    fn title(&self) -> Option<String> {
        self.player.as_ref().map(|p| p.project.meta.title.clone())
    }

    fn pad(&self, ev: PadEvent) {
        if let Some(p) = &self.player {
            p.pad(ev);
        }
    }

    /// Het project stil en donker maken (het blijft open).
    pub(super) fn silence(&self) {
        if let Some(p) = &self.player {
            p.stop();
        }
    }

    /// Vanaf het begin met een lege Launchpad: geen tutorial, niets brandt.
    fn play_empty(&self) {
        if let Some(p) = &self.player {
            p.start_mode(ProjectMode::Play);
        }
    }

    /// Beeld van de Launchpad, en hoe ver de klanken geladen zijn (als dat nog bezig is).
    fn picture(&self) -> Option<(Frame, Option<Option<f32>>)> {
        let v = self.player.as_ref()?.view();
        Some((v.frame, v.loading.map(Some)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_numbered_set_plays_in_order() {
        let mut v = ["10 Slot", "Zonder nummer", "2 Midden", "1 Begin", "2 Begin", "Deel 12", "Deel 3"];
        v.sort_by_cached_key(|s| natural(s));
        assert_eq!(v, ["1 Begin", "2 Begin", "2 Midden", "10 Slot", "Deel 3", "Deel 12", "Zonder nummer"]);
    }

    #[test]
    fn the_stage_opens_with_what_you_were_just_using() {
        let c = Some(Source::Cover);
        let p = Some(Source::Project);
        assert_eq!(source_after(Tab::Projects, c, true, true), p);
        assert_eq!(source_after(Tab::Play, p, true, true), c);
        // Instellingen: wat er het laatst op stond.
        assert_eq!(source_after(Tab::Settings, p, true, true), p);
        // Wat er niet (meer) is, telt niet mee.
        assert_eq!(source_after(Tab::Projects, p, true, false), c);
        assert_eq!(source_after(Tab::Library, None, false, true), p);
        assert_eq!(source_after(Tab::Library, p, false, false), None);
    }
}
