//! Podium: een eigen plek met alleen de Launchpad, op een zwart scherm.
//!
//! Je kiest een cover, een liedje of een geïmporteerd project en speelt. Alles is donker tot je
//! drukt: geen knopkleuren, aanwijzingen of indeling, ook niet op de echte Launchpad; alleen de
//! lichten van de cover of het project zelf. De balk bovenaan verschijnt als je er met de muis
//! naartoe gaat.

use super::pad_view::{self, PadOptions};
use super::profiles::{ProfileAction, ProfileCard};
use super::theme::{self, icon};
use super::{App, Tab};
use crate::device::{Frame, PadEvent};
use crate::project::runtime::Mode as ProjectMode;
use crate::project::store::Summary;
use eframe::egui::{self, Align2, Color32, CornerRadius, FontId, Key, Modifiers, Rect, Sense, Vec2, pos2};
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

/// Hoogte van de balk bovenaan.
const BAR_H: f32 = 46.0;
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
            Source::Project => self.projects.title().map(|t| (t, "Project".to_string())),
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
        let room = Rect::from_min_max(pos2(full.left() + 20.0, full.top() + BAR_H + 10.0), pos2(full.right() - 20.0, full.bottom() - 18.0));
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
                Some(f) => format!("Klanken laden… {:.0}%", f * 100.0),
                None => "Laden…".to_string(),
            };
            ui.painter().text(pos2(full.center().x, full.top() + BAR_H / 2.0), Align2::CENTER_CENTER, text, FontId::proportional(13.0), Color32::from_gray(150));
        }
        // Tijdens het opnemen altijd te zien, ook als de balk weg is.
        if let Some(t) = self.video_rec_time() {
            let at = pos2(full.right() - 16.0, full.top() + BAR_H / 2.0);
            let r = ui.painter().text(at, Align2::RIGHT_CENTER, crate::util::fmt_time(t), FontId::monospace(12.5), Color32::from_gray(190));
            ui.painter().circle_filled(pos2(r.left() - 11.0, at.y), 4.5, theme::REC.gamma_multiply(0.6 + 0.4 * (t * 3.0).sin().abs() as f32));
        }
        self.stage_bar(ui, full, now);
        self.stage_picker(ui.ctx());
    }

    /// De balk bovenaan: terug, wat er speelt, kiezen, opnieuw, volume en volledig scherm.
    fn stage_bar(&mut self, ui: &mut egui::Ui, full: Rect, now: f64) {
        let near = ui.input(|i| i.pointer.latest_pos()).is_some_and(|p| full.contains(p) && p.y < full.top() + BAR_H + 24.0);
        // Tijdens het schuiven van het volume blijft de balk staan.
        let held = ui.input(|i| i.pointer.any_down()) && ui.ctx().data(|d| d.get_temp::<bool>(egui::Id::unique("stage_bar_held")).unwrap_or(false));
        let show = near || held || self.stage.source.is_none() || now - self.stage.entered < BAR_INTRO;
        ui.ctx().data_mut(|d| d.insert_temp(egui::Id::unique("stage_bar_held"), show && (near || held)));
        let a = ui.ctx().animate_bool_with_time(egui::Id::unique("stage_bar"), show, 0.18);
        if a < 0.02 {
            return;
        }
        let rect = Rect::from_min_size(full.min, Vec2::new(full.width(), BAR_H));
        let mut bar = ui.new_child(egui::UiBuilder::new().max_rect(rect.shrink2(Vec2::new(12.0, 0.0))).layout(egui::Layout::left_to_right(egui::Align::Center)).id_salt("stage_bar"));
        bar.set_opacity(a);
        bar.painter().with_clip_rect(full).rect_filled(rect, 0.0, theme::PANEL());
        let title = self.stage_title();
        let ui = &mut bar;
        ui.spacing_mut().item_spacing.x = 8.0;
        // Smal venster: kortere schuiven zonder percentage.
        let small = full.width() < 860.0;
        if theme::icon_button_sized(ui, icon::BACK, "Terug (Esc)", 30.0, false).clicked() {
            self.tab = self.stage.back;
        }
        if theme::button(ui, icon::LIST, "Kiezen").on_hover_text("Een andere cover, een ander liedje of een project").clicked() {
            self.open_stage_picker();
        }
        if let Some((set, at)) = self.stage_set().filter(|s| s.0.len() > 1) {
            let near = |i: Option<usize>| i.and_then(|i| set.get(i)).map(|c| c.2.clone());
            for (dir, ic, key, name) in [(-1, icon::PREV, "Page Up", near(at.checked_sub(1))), (1, icon::NEXT, "Page Down", near(Some(at + 1)))] {
                let tip = name.as_ref().map_or(String::new(), |n| format!("{n} ({key})\nCovers uit dezelfde map, op naam"));
                if ui.add_enabled_ui(name.is_some(), |ui| theme::icon_button_sized(ui, ic, &tip, 30.0, false)).inner.clicked() {
                    self.stage_step(dir);
                }
            }
        }
        if let Some((name, sub)) = title {
            let font = FontId::new(13.5, theme::semibold());
            let w = (ui.available_width() - if small { 400.0 } else { 610.0 }).max(60.0);
            let name = super::library::fit(ui, &name, &font, w);
            ui.add_space(4.0);
            ui.label(egui::RichText::new(name).font(font).color(theme::TEXT()));
            if ui.available_width() > if small { 490.0 } else { 710.0 } {
                ui.label(theme::small_label(sub));
            }
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let fs = self.stage_fullscreen();
            if theme::icon_button_sized(ui, if fs { icon::SMALLER } else { icon::LARGER }, if fs { "Venster (F11)" } else { "Volledig scherm (F11)" }, 30.0, false).clicked() {
                self.toggle_stage_fullscreen();
            }
            if theme::icon_button_sized(ui, icon::RESTART, "Opnieuw beginnen: alles stil en donker (spatie)", 30.0, false).clicked() {
                self.stage_restart(now);
            }
            let rec = self.video_rec_time();
            let text = rec.map_or("Opnemen".to_string(), crate::util::fmt_time);
            if theme::record_button(ui, if small && rec.is_none() { "" } else { &text }, rec.is_some(), now)
                .on_hover_text(if rec.is_some() { "Klaar: de opname als video bewaren" } else { "Neem op wat je speelt, en bewaar het als video" })
                .clicked()
            {
                self.video_record();
            }
            if theme::icon_button_sized(ui, icon::SLIDERS, "Live effecten op de rechterrij van je Launchpad: echo, opbouw, stotter en meer. Vasthouden = aan", 30.0, self.cfg.stage_fx).clicked() {
                self.cfg.stage_fx ^= true;
            }
            super::shell::vsep(ui);
            self.volume_control(ui, small);
            super::shell::vsep(ui);
            self.stage_brightness_control(ui, small);
        });
    }

    /// Hoe fel de lichten op het Podium zijn. Scrollen erboven werkt ook; dubbelklikken op het
    /// percentage (of klikken op het zonnetje) = 100%.
    fn stage_brightness_control(&mut self, ui: &mut egui::Ui, small: bool) {
        let mut level = self.cfg.stage_brightness;
        let r = ui.allocate_ui_with_layout(Vec2::new(if small { 92.0 } else { 156.0 }, 30.0), egui::Layout::left_to_right(egui::Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            ui.spacing_mut().slider_width = if small { 56.0 } else { 82.0 };
            if theme::icon_button_sized(ui, icon::BRIGHTNESS, "Weer normaal (100%)", 28.0, false).clicked() {
                level = 1.0;
            }
            ui.add(egui::Slider::new(&mut level, crate::config::STAGE_BRIGHTNESS).show_value(false).step_by(0.01))
                .on_hover_text("Hoe fel de lichten zijn, hier en op je Launchpad (Shift+pijl omhoog of omlaag)\nBoven 100% worden zwakke kleuren feller; wat al vol brandt blijft gelijk");
            if small {
                return;
            }
            let (rect, resp) = ui.allocate_exact_size(Vec2::new(36.0, 28.0), Sense::click());
            ui.painter().text(rect.left_center() + Vec2::new(2.0, 0.0), Align2::LEFT_CENTER, format!("{:.0}%", level * 100.0), FontId::proportional(11.5), theme::MUTED());
            if resp.on_hover_text("Dubbelklik = 100%").double_clicked() {
                level = 1.0;
            }
        });
        if r.response.contains_pointer() {
            level += ui.input(|i| i.smooth_scroll_delta().y) * 0.0015;
        }
        if level != self.cfg.stage_brightness {
            self.cfg.stage_brightness = level.clamp(*crate::config::STAGE_BRIGHTNESS.start(), *crate::config::STAGE_BRIGHTNESS.end());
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
        let height = (ctx.content_rect().height() - 260.0).clamp(160.0, 460.0);
        let resp = theme::modal(ctx, "padplay_stage_pick").show(ctx, |ui| {
            ui.set_width(520.0);
            ui.horizontal(|ui| {
                ui.label(theme::title("Wat wil je spelen?"));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    close = theme::icon_button(ui, icon::CLOSE, "Sluiten (Esc)").clicked();
                });
            });
            ui.add_space(8.0);
            let sel = PickTab::ALL.iter().position(|t| *t == tab).unwrap_or(0);
            let tips = ["Je eigen covers", "Elk liedje uit je bibliotheek, met de cover die er het laatst op stond", "Geïmporteerde Launchpad-projecten"];
            if let Some(i) = theme::segmented(ui, &["Covers", "Liedjes", "Projecten"], sel, &tips) {
                tab = PickTab::ALL[i];
            }
            ui.add_space(8.0);
            theme::search_field(ui, &mut query, "Zoeken");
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
                            if pick_row(ui, Thumb::Pads(&c.preview), &c.head, &c.sub).clicked() {
                                pick = Some(Pick::Cover(c.path.clone(), c.version));
                            }
                        }
                        PickTab::Songs => {
                            let t = &self.library.tracks[songs[i]];
                            let artist = if t.artist.is_empty() { "Onbekende artiest" } else { &t.artist };
                            if pick_row(ui, Thumb::Icon(icon::MUSIC), &t.title, artist).clicked() {
                                pick = Some(Pick::Song(songs[i]));
                            }
                        }
                        PickTab::Projects => {
                            let s = projects[i];
                            let sub = format!("{:.0} BPM", s.bpm);
                            if pick_row(ui, Thumb::Icon(icon::GRID), &s.meta.title, &sub).clicked() {
                                pick = Some(Pick::Project(s.id.clone()));
                            }
                        }
                    }
                }
                if n == 0 {
                    ui.add_space(16.0);
                    let text = match (words.is_empty(), tab) {
                        (false, _) => "Niets gevonden.",
                        (true, PickTab::Covers) => "Je hebt nog geen eigen covers. Kies een liedje of een project, of maak een cover in de Studio.",
                        (true, PickTab::Songs) => "Je bibliotheek is nog leeg.",
                        (true, PickTab::Projects) => "Je hebt nog geen projecten. Importeer er een bij Projecten.",
                    };
                    ui.add(egui::Label::new(theme::dim(text)).wrap());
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

const ROW_H: f32 = 50.0;

enum Thumb<'a> {
    Pads(&'a [(u8, u8, crate::device::Rgb)]),
    Icon(&'static str),
}

/// Rij in de kiezer: klein beeld, titel en ondertitel.
fn pick_row(ui: &mut egui::Ui, thumb: Thumb, title: &str, sub: &str) -> egui::Response {
    let w = ui.available_width();
    let (r, resp) = ui.allocate_exact_size(Vec2::new(w, ROW_H), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, format!("{title} – {sub}")));
    if resp.hovered() {
        ui.painter().rect_filled(r, CornerRadius::same(theme::PILL), theme::HOVER());
    }
    let t = Rect::from_center_size(pos2(r.left() + 27.0, r.center().y), Vec2::splat(38.0));
    let p = ui.painter();
    p.rect_filled(t, CornerRadius::same(5), theme::DEVICE());
    match thumb {
        Thumb::Pads(colors) => {
            let inner = t.shrink(3.0);
            let s = inner.width() / 8.0;
            for (c, row, col) in colors {
                let min = inner.min + Vec2::new(f32::from(*c) * s, f32::from(*row) * s);
                p.rect_filled(Rect::from_min_size(min, Vec2::splat(s - 0.8)), CornerRadius::same(1), theme::led_vivid(*col));
            }
        }
        Thumb::Icon(i) => {
            p.text(t.center(), Align2::CENTER_CENTER, i, FontId::proportional(15.0), theme::DEVICE_TEXT);
        }
    }
    let tf = FontId::new(13.5, theme::semibold());
    let sf = FontId::proportional(12.0);
    let x = t.right() + 12.0;
    let tw = r.right() - x - 10.0;
    let title = super::library::fit(ui, title, &tf, tw);
    let sub = super::library::fit(ui, sub, &sf, tw);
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
