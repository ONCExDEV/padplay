//! De schil van de app, in de stijl van een DAW: één bovenbalk (onderdelen, liedje, cover, afspelen,
//! Launchpad-status), links een browserkolom die bij het scherm hoort en in het midden het werkvlak.

use super::profiles::CoverId;
use super::theme::{self, icon};
use super::{App, Tab};
use crate::config::{Folder, LibraryFilter, Playlist};
use crate::device::LinkState;
use crate::game::Mode;
use crate::song::Difficulty;
use crate::util::fmt_time;
use eframe::egui::{self, Align2, CornerRadius, FontId, RichText, Sense, Vec2};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::Ordering;

/// De hoofdonderdelen in de bovenbalk. Instellingen zit rechts achter het tandwiel.
const MAIN_TABS: [(Tab, &str); 8] = [
    (Tab::Library, "Bibliotheek"),
    (Tab::Profiles, "Covers"),
    (Tab::Play, "Spelen"),
    (Tab::Studio, "Studio"),
    (Tab::Samples, "Samples"),
    (Tab::Looper, "Looper"),
    (Tab::Stage, "Podium"),
    (Tab::Projects, "Projecten"),
];

/// Wat je naar een map of lijst kunt slepen.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Dragged {
    Tracks(Vec<PathBuf>),
    Covers(Vec<CoverId>),
    Projects(Vec<String>),
}

/// Waar een naam bij hoort die je in de browser typt.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum NameOf {
    Playlist,
    CoverFolder,
    ProjectFolder,
}

pub(super) struct Naming {
    of: NameOf,
    id: u32,
    text: String,
    fresh: bool,
}

pub(super) enum GroupEvent {
    Select(u32),
    Dropped(u32, Arc<Dragged>),
}

/// Wat "Ongedaan maken" in een melding terugzet.
pub(super) enum Undo {
    Playlist(usize, Playlist),
    CoverFolder(usize, Folder),
    ProjectFolder(usize, Folder),
    /// Verwijderde covers: per cover het liedje (bovenste uit de prullenbak terug).
    Covers(Vec<String>),
    /// Sampleboard (nummer).
    Board(String),
    /// Looper-sessie (nummer).
    Session(String),
    /// De opname die je niet bewaarde.
    Video,
}

/// Standaardbreedte van de browserkolom (zelf te verschuiven tussen MIN en MAX).
pub const BROWSER_W: f32 = 232.0;
pub const BROWSER_MIN: f32 = 190.0;
pub const BROWSER_MAX: f32 = 720.0;
/// Zoveel breedte houdt het werkvlak minstens over naast de browser.
pub const CENTER_MIN: f32 = 640.0;

impl App {
    /// Bovenbalk: merk, onderdelen, en rechts volume, Launchpad en instellingen.
    pub(super) fn topbar(&mut self, ui: &mut egui::Ui) {
        let now = self.now();
        // In een smaller venster eerst de bijzaken weg, zodat niets over elkaar valt.
        // In de Studio staan ook de cover en de bediening erbij: daar is het eerder vol.
        let extra = if matches!(self.tab, Tab::Studio | Tab::Play) { 140.0 } else { 0.0 };
        let compact = ui.available_width() < 1200.0 + extra;
        let narrow = ui.available_width() < 1000.0 + extra * 0.5;
        ui.horizontal_centered(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            // Browser in- en uitklappen.
            let open = ui.ctx().animate_bool_with_time(egui::Id::unique("browser_open_anim"), !self.cfg.browser_hidden, 0.18);
            if self.has_browser() {
                if theme::sidebar_toggle(ui, open, if self.cfg.browser_hidden { "Browser tonen (Ctrl+B)" } else { "Browser verbergen (Ctrl+B)" }).clicked() {
                    self.cfg.browser_hidden = !self.cfg.browser_hidden;
                }
            } else {
                ui.add_space(30.0);
            }
            // Merk: klein 2×2-padje.
            ui.add_space(4.0);
            let (r, _) = ui.allocate_exact_size(Vec2::splat(16.0), Sense::hover());
            for k in 0..4 {
                let cell = 7.0;
                let x = r.left() + (k % 2) as f32 * (cell + 2.0);
                let y = r.top() + (k / 2) as f32 * (cell + 2.0);
                let col = if k == 0 { theme::ACCENT() } else { theme::TEXT().gamma_multiply(0.35) };
                ui.painter().rect_filled(egui::Rect::from_min_size(egui::pos2(x, y), Vec2::splat(cell)), CornerRadius::same(2), col);
            }
            if !narrow {
                ui.label(RichText::new("PadPlay").size(14.0).family(theme::semibold()).color(theme::TEXT()));
            }
            ui.add_space(if narrow { 6.0 } else { 14.0 });
            let tabs: Vec<(Tab, &str)> = MAIN_TABS.into_iter().filter(|t| self.tab_on(t.0)).collect();
            let names: Vec<&str> = tabs.iter().map(|t| t.1).collect();
            let cur = tabs.iter().position(|t| t.0 == self.tab).unwrap_or(usize::MAX);
            if let Some(i) = theme::tab_strip(ui, &names, cur, 13.0) {
                self.tab = tabs[i].0;
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                if theme::icon_button_sized(ui, icon::SETTINGS, "Instellingen", 30.0, self.tab == Tab::Settings).clicked() {
                    self.tab = if self.tab == Tab::Settings { Tab::Library } else { Tab::Settings };
                }
                if theme::icon_button_sized(ui, icon::SEARCH, "Snel zoeken (Ctrl+K)", 30.0, false).clicked() {
                    self.quick_open();
                }
                self.device_badge(ui, !compact);
                self.video_badge(ui);
                vsep(ui);
                self.volume_control(ui, narrow);
                // In de Studio (en Spelen) hoort erbij aan welk liedje je werkt.
                if !matches!(self.tab, Tab::Studio | Tab::Play) {
                    return;
                }
                vsep(ui);
                if self.game.song.is_some() {
                    self.mini_transport(ui, now, !compact);
                    vsep(ui);
                    self.cover_picker(ui);
                    if ui.available_width() >= 110.0 {
                        self.song_chip(ui);
                    }
                } else if self.load_job.is_some() {
                    ui.add(egui::Spinner::new().size(14.0).color(theme::MUTED()));
                    ui.label(theme::small_label("Liedje laden…"));
                }
            });
        });
        if ui.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::B)) {
            self.cfg.browser_hidden = !self.cfg.browser_hidden;
        }
    }

    /// Hoesje, titel en tempo van het geladen liedje (klik = opzoeken in de bibliotheek).
    fn song_chip(&mut self, ui: &mut egui::Ui) {
        let Some(s) = &self.game.song else { return };
        let title = s.track.title.clone();
        let sub = format!("{}{:.0} BPM", if s.track.artist.is_empty() { String::new() } else { format!("{} · ", s.track.artist) }, s.analysis.bpm);
        let tex = match (&self.current_path, self.cfg.show_covers) {
            (Some(p), true) => self.covers.get(&self.ctx, p),
            _ => None,
        };
        let font = FontId::new(12.5, theme::semibold());
        let small = FontId::proportional(11.0);
        let w = ui.available_width().min(220.0);
        let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, 34.0), Sense::click());
        let p = ui.painter();
        if resp.hovered() {
            p.rect_filled(rect, CornerRadius::same(theme::PILL), theme::HOVER());
        }
        let cr = egui::Rect::from_min_size(rect.left_top() + Vec2::new(4.0, 4.0), Vec2::splat(26.0));
        theme::paint_cover(p, cr, tex.as_ref(), theme::FAINT());
        let tw = rect.width() - 40.0;
        let t = super::library::fit(ui, &title, &font, tw);
        let st = super::library::fit(ui, &sub, &small, tw);
        p.text(egui::pos2(cr.right() + 8.0, rect.center().y - 7.0), Align2::LEFT_CENTER, t, font, theme::TEXT());
        p.text(egui::pos2(cr.right() + 8.0, rect.center().y + 8.0), Align2::LEFT_CENTER, st, small, theme::MUTED());
        if resp.on_hover_text("In de bibliotheek laten zien").clicked()
            && let Some(p) = self.current_path.clone()
        {
            self.show_in_library(&p);
        }
    }

    /// Afspelen/pauze en stoppen, met de tijd.
    fn mini_transport(&mut self, ui: &mut egui::Ui, now: f64, time: bool) {
        let dur = self.game.song.as_ref().map(|s| s.analysis.duration).unwrap_or(0.0);
        let t = self.game.song_time(now).clamp(0.0, dur.max(0.0));
        if time {
            ui.label(RichText::new(format!("{} / {}", fmt_time(t), fmt_time(dur))).size(11.5).monospace().color(theme::MUTED()));
        }
        if theme::icon_button_sized(ui, icon::STOP, "Stop (Esc)", 28.0, false).clicked() {
            self.game.stop();
        }
        let playing = self.game.running && !self.game.paused;
        let (rect, resp) = ui.allocate_exact_size(Vec2::splat(28.0), Sense::click());
        let fill = if resp.hovered() { theme::ACCENT().gamma_multiply(0.85) } else { theme::ACCENT() };
        ui.painter().rect_filled(rect, CornerRadius::same(theme::PILL), fill);
        ui.painter().text(rect.center(), Align2::CENTER_CENTER, if playing { icon::PAUSE } else { icon::PLAY }, FontId::proportional(12.0), theme::ON_ACCENT);
        if resp.on_hover_text(if playing { "Pauze (spatie)" } else { "Start (spatie)" }).clicked() {
            self.game.toggle_pause(now);
        }
    }

    /// Volume van alles wat PadPlay laat horen: luidspreker (klik = dempen), schuif en percentage.
    /// Scrollen boven de regelaar werkt ook; dubbelklikken op het percentage = 100%.
    /// `small` = smalle schuif zonder percentage.
    pub(super) fn volume_control(&mut self, ui: &mut egui::Ui, small: bool) {
        let muted = self.cfg.muted || self.cfg.volume <= 0.0;
        let r = ui.allocate_ui_with_layout(Vec2::new(if small { 92.0 } else { 156.0 }, 30.0), egui::Layout::left_to_right(egui::Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            ui.spacing_mut().slider_width = if small { 56.0 } else { 82.0 };
            if theme::icon_button_sized(ui, if muted { icon::MUTE } else { icon::VOLUME }, if muted { "Geluid aan (Ctrl+M)" } else { "Geluid uit (Ctrl+M)" }, 28.0, false).clicked() {
                if muted && self.cfg.volume <= 0.0 {
                    self.cfg.volume = 0.5;
                }
                self.cfg.muted = !muted;
            }
            let s = ui.add(egui::Slider::new(&mut self.cfg.volume, 0.0..=crate::config::VOLUME_MAX).show_value(false).step_by(0.01));
            if s.changed() {
                self.cfg.muted = false;
            }
            s.on_hover_text("Volume van alles in PadPlay (Ctrl+pijl omhoog of omlaag)\nBoven 100% wordt het harder dan normaal");
            if small {
                return;
            }
            let (rect, resp) = ui.allocate_exact_size(Vec2::new(36.0, 28.0), Sense::click());
            let text = if self.cfg.muted { "uit".to_string() } else { format!("{:.0}%", self.cfg.volume * 100.0) };
            ui.painter().text(rect.left_center() + Vec2::new(2.0, 0.0), Align2::LEFT_CENTER, text, FontId::proportional(11.5), if muted { theme::FAINT() } else { theme::MUTED() });
            if resp.on_hover_text("Dubbelklik = 100%").double_clicked() {
                self.cfg.volume = 1.0;
                self.cfg.muted = false;
            }
        });
        if r.response.contains_pointer() {
            let dy = ui.input(|i| i.smooth_scroll_delta().y);
            if dy != 0.0 {
                self.cfg.volume = (self.cfg.volume + dy * 0.0015).clamp(0.0, crate::config::VOLUME_MAX);
                self.cfg.muted = false;
            }
        }
    }

    /// Stip en naam van de Launchpad; uitleg bij aanwijzen, klik = Instellingen › Launchpad.
    fn device_badge(&mut self, ui: &mut egui::Ui, named: bool) {
        let (col, name, tip) = match (&self.status.device, self.status.state) {
            (Some(c), LinkState::Ready) => (theme::GOOD, c.model.name().to_string(), "Verbonden".to_string()),
            (Some(c), LinkState::Testing | LinkState::Unverified | LinkState::Initializing) => (theme::ACCENT(), c.model.name().to_string(), self.status.state.label().to_string()),
            (Some(c), _) => (theme::WARN, c.model.name().to_string(), format!("{} · {}", self.status.state.label(), self.status.message)),
            _ => (theme::FAINT(), "Geen Launchpad".to_string(), "Sluit je Launchpad aan via USB; speel intussen met muis of toetsen".to_string()),
        };
        let font = FontId::proportional(12.0);
        // Smal venster: alleen de stip, de naam staat dan in de uitleg.
        let tip = if named { tip } else { format!("{name} · {tip}") };
        let galley = ui.painter().layout_no_wrap(if named { name } else { String::new() }, font, theme::MUTED());
        let (rect, resp) = ui.allocate_exact_size(Vec2::new(galley.size().x + if named { 26.0 } else { 20.0 }, 28.0), Sense::click());
        if resp.hovered() {
            ui.painter().rect_filled(rect, CornerRadius::same(theme::PILL), theme::HOVER());
        }
        ui.painter().circle_filled(egui::pos2(rect.left() + 10.0, rect.center().y), 3.5, col);
        ui.painter().galley(egui::pos2(rect.left() + 20.0, rect.center().y - galley.size().y / 2.0), galley, theme::MUTED());
        if resp.on_hover_text(tip).clicked() {
            self.tab = Tab::Settings;
            self.settings_page = super::settings::SettingsPage::Launchpad;
        }
    }

    /// Heeft dit scherm een browserkolom?
    pub(super) fn has_browser(&self) -> bool {
        match self.tab {
            Tab::Library | Tab::Profiles | Tab::Settings => true,
            Tab::Play => self.game.song.is_some(),
            Tab::Studio => self.game.song.is_some() && matches!(self.editor.sub, super::editor::StudioTab::Light | super::editor::StudioTab::Arrange),
            Tab::Projects | Tab::Samples | Tab::Looper => true,
            Tab::Stage => false,
        }
    }

    /// De browserkolom van het huidige scherm.
    pub(super) fn browser(&mut self, ui: &mut egui::Ui) {
        match self.tab {
            Tab::Library => self.library_browser(ui),
            Tab::Profiles => self.covers_browser(ui),
            Tab::Play => self.play_browser(ui),
            // Een preset kiezen in de lijst is ook één stap om ongedaan te maken.
            Tab::Studio => self.studio_undoable(|a| a.studio_browser(ui)),
            Tab::Settings => self.settings_browser(ui),
            Tab::Projects => self.projects_browser(ui),
            Tab::Samples => self.samples_browser(ui),
            Tab::Looper => self.looper_browser(ui),
            Tab::Stage => {}
        }
    }

    fn library_browser(&mut self, ui: &mut egui::Ui) {
        theme::browser_heading(ui, "Bibliotheek");
        let unnamed = self.library.tracks.iter().filter(|t| t.unnamed()).count();
        for f in LibraryFilter::ALL {
            let (ic, n) = match f {
                LibraryFilter::All | LibraryFilter::Edited => (icon::MUSIC, self.library.tracks.len()),
                LibraryFilter::Favorites => (icon::HEART, self.cfg.favorites.len()),
                LibraryFilter::Recent => (icon::HISTORY, self.cfg.recent.len()),
                LibraryFilter::Unnamed if unnamed == 0 => continue,
                LibraryFilter::Unnamed => (icon::INFO, unnamed),
            };
            let r =
                theme::browser_row(ui, ic, f.name(), Some(n), self.playlist.is_none() && (self.cfg.library_filter == f || f == LibraryFilter::All && self.cfg.library_filter == LibraryFilter::Edited));
            if r.clicked() {
                self.playlist = None;
                self.cfg.library_filter = f;
                self.filter_dirty = true;
            }
            if f == LibraryFilter::Favorites
                && let Some(d) = theme::dropped::<Dragged>(ui, &r)
                && let Dragged::Tracks(paths) = &*d
            {
                for p in paths {
                    if !self.cfg.favorites.contains(p) {
                        self.cfg.favorites.push(p.clone());
                    }
                }
                self.filter_dirty = true;
            }
        }
        ui.add_space(10.0);
        let items: Vec<(u32, String, usize)> = self.cfg.playlists.iter().map(|p| (p.id, p.name.clone(), p.tracks.len())).collect();
        match self.group_list(ui, NameOf::Playlist, &items, self.playlist) {
            Some(GroupEvent::Select(id)) => {
                self.playlist = Some(id);
                self.filter_dirty = true;
            }
            Some(GroupEvent::Dropped(id, d)) => {
                if let Dragged::Tracks(paths) = &*d {
                    self.add_to_list(id, paths);
                }
            }
            None => {}
        }
        self.background_jobs(ui);
    }

    // ---------- mappen en lijsten ----------

    /// Eigen mappen of lijsten in de browser: kiezen, maken, hernoemen (dubbelklik), verwijderen en er
    /// iets naartoe slepen. Werkt voor afspeellijsten, covers en projecten hetzelfde.
    pub(super) fn group_list(&mut self, ui: &mut egui::Ui, of: NameOf, items: &[(u32, String, usize)], selected: Option<u32>) -> Option<GroupEvent> {
        let (heading, tip, ic, empty) = match of {
            NameOf::Playlist => ("Afspeellijsten", "Nieuwe afspeellijst", icon::LIST, "Maak een lijst met de plus en sleep er liedjes naartoe."),
            NameOf::CoverFolder => ("Mappen", "Nieuwe map", icon::FOLDER, "Maak een map met de plus en sleep er covers naartoe."),
            NameOf::ProjectFolder => ("Mappen", "Nieuwe map", icon::FOLDER, "Maak een map met de plus en sleep er projecten naartoe."),
        };
        let mut event = None;
        if theme::browser_heading_action(ui, heading, icon::ADD, tip) {
            let id = match of {
                NameOf::Playlist => self.cfg.add_playlist("Nieuwe lijst", Vec::new()),
                NameOf::CoverFolder => crate::config::add_folder(&mut self.cfg.cover_folders, "Nieuwe map"),
                NameOf::ProjectFolder => crate::config::add_folder(&mut self.cfg.project_folders, "Nieuwe map"),
            };
            self.start_naming(of, id);
        }
        if items.is_empty() {
            ui.horizontal(|ui| {
                ui.add_space(8.0);
                ui.add(egui::Label::new(theme::small_label(empty)).wrap());
            });
        }
        let (mut delete, mut export) = (None, None);
        for (id, name, n) in items {
            if self.naming.as_ref().is_some_and(|x| x.of == of && x.id == *id) {
                self.naming_row(ui, ic);
                continue;
            }
            let r = theme::browser_row(ui, ic, name, Some(*n), selected == Some(*id));
            if r.double_clicked() {
                self.start_naming(of, *id);
            } else if r.clicked() {
                event = Some(GroupEvent::Select(*id));
            }
            if let Some(d) = theme::dropped::<Dragged>(ui, &r) {
                event = Some(GroupEvent::Dropped(*id, d));
            }
            r.context_menu(|ui| {
                if ui.button(theme::icon_text(icon::EDIT, "Naam wijzigen")).clicked() {
                    self.start_naming(of, *id);
                }
                if of == NameOf::Playlist && ui.button(theme::icon_text(icon::EXPORT, "Bewaren als M3U")).on_hover_text("Voor een ander muziekprogramma").clicked() {
                    export = Some(*id);
                }
                if ui.button(theme::icon_text(icon::DELETE, "Verwijderen")).clicked() {
                    delete = Some(*id);
                }
            });
        }
        if let Some(id) = export {
            self.export_playlist(id);
        }
        if let Some(id) = delete {
            self.delete_group(of, id);
        }
        event
    }

    pub(super) fn start_naming(&mut self, of: NameOf, id: u32) {
        let text = match of {
            NameOf::Playlist => self.cfg.playlist(id).map(|p| p.name.clone()),
            NameOf::CoverFolder => self.cfg.cover_folders.iter().find(|f| f.id == id).map(|f| f.name.clone()),
            NameOf::ProjectFolder => self.cfg.project_folders.iter().find(|f| f.id == id).map(|f| f.name.clone()),
        };
        if let Some(text) = text {
            self.cfg.browser_hidden = false;
            self.naming = Some(Naming { of, id, text, fresh: true });
        }
    }

    /// Rij waarin je de naam typt. Enter of ergens anders klikken = klaar, Esc = laten zoals het was.
    fn naming_row(&mut self, ui: &mut egui::Ui, ic: &str) {
        let Some(n) = &mut self.naming else { return };
        match theme::name_field(ui, ic, &mut n.text, &mut n.fresh) {
            theme::Naming::Busy => {}
            theme::Naming::Cancel => self.naming = None,
            theme::Naming::Done => {
                let Some(n) = self.naming.take() else { return };
                let name = n.text.trim().to_string();
                if name.is_empty() {
                    return;
                }
                let slot = match n.of {
                    NameOf::Playlist => self.cfg.playlists.iter_mut().find(|p| p.id == n.id).map(|p| &mut p.name),
                    NameOf::CoverFolder => self.cfg.cover_folders.iter_mut().find(|f| f.id == n.id).map(|f| &mut f.name),
                    NameOf::ProjectFolder => self.cfg.project_folders.iter_mut().find(|f| f.id == n.id).map(|f| &mut f.name),
                };
                if let Some(s) = slot {
                    *s = name;
                }
            }
        }
    }

    /// Map of lijst weg. Wat erin zat, blijft bestaan; de map zelf kun je terughalen.
    fn delete_group(&mut self, of: NameOf, id: u32) {
        match of {
            NameOf::Playlist => {
                if let Some(i) = self.cfg.playlists.iter().position(|p| p.id == id) {
                    let p = self.cfg.playlists.remove(i);
                    self.filter_dirty = true;
                    self.toast_undo(format!("Lijst '{}' verwijderd", p.name), Undo::Playlist(i, p));
                }
            }
            NameOf::CoverFolder => {
                if let Some(i) = self.cfg.cover_folders.iter().position(|f| f.id == id) {
                    // De covers houden hun nummer: zonder map staan ze bij "Zonder map", en na
                    // terughalen weer op hun plek.
                    let f = self.cfg.cover_folders.remove(i);
                    self.toast_undo(format!("Map '{}' verwijderd · de covers blijven", f.name), Undo::CoverFolder(i, f));
                }
            }
            NameOf::ProjectFolder => {
                if let Some(i) = self.cfg.project_folders.iter().position(|f| f.id == id) {
                    let f = self.cfg.project_folders.remove(i);
                    self.toast_undo(format!("Map '{}' verwijderd · de projecten blijven", f.name), Undo::ProjectFolder(i, f));
                }
            }
        }
    }

    /// De knop "Ongedaan maken" in een melding.
    pub(super) fn run_undo(&mut self, u: Undo) {
        match u {
            Undo::Playlist(i, p) => {
                let i = i.min(self.cfg.playlists.len());
                self.cfg.playlists.insert(i, p);
                self.filter_dirty = true;
            }
            Undo::CoverFolder(i, f) => {
                let i = i.min(self.cfg.cover_folders.len());
                self.cfg.cover_folders.insert(i, f);
            }
            Undo::ProjectFolder(i, f) => {
                let i = i.min(self.cfg.project_folders.len());
                self.cfg.project_folders.insert(i, f);
            }
            Undo::Board(id) => self.samples_restored(&id),
            Undo::Session(id) => self.looper_restored(&id),
            Undo::Video => self.video_restore(),
            Undo::Covers(keys) => {
                for k in keys {
                    self.edit_covers(&k, |v| v.restore(0));
                }
            }
        }
    }

    /// Wat je sleept, als klein label bij de muis.
    pub(super) fn drag_overlay(&self, ctx: &egui::Context) {
        let Some(d) = egui::DragAndDrop::payload::<Dragged>(ctx) else { return };
        let Some(p) = ctx.input(|i| i.pointer.latest_pos()) else { return };
        let (n, one, many) = match &*d {
            Dragged::Tracks(v) => (v.len(), "liedje", "liedjes"),
            Dragged::Covers(v) => (v.len(), "cover", "covers"),
            Dragged::Projects(v) => (v.len(), "project", "projecten"),
        };
        let top = ctx.layer_painter(egui::LayerId::new(egui::Order::Tooltip, egui::Id::unique("padplay_drag")));
        let g = top.layout_no_wrap(format!("{n} {}", if n == 1 { one } else { many }), FontId::new(12.5, theme::semibold()), theme::ON_ACCENT);
        let r = egui::Rect::from_min_size(p + Vec2::new(14.0, 10.0), g.size() + Vec2::new(18.0, 10.0));
        top.rect_filled(r, CornerRadius::same(theme::PILL), theme::ACCENT());
        top.galley(r.center() - g.size() / 2.0, g, theme::ON_ACCENT);
        ctx.set_cursor_icon(egui::CursorIcon::Grabbing);
    }

    /// Lopende taken onderaan de browser.
    fn background_jobs(&mut self, ui: &mut egui::Ui) {
        let mut lines: Vec<(String, Option<f32>)> = Vec::new();
        if let Some(job) = &self.scan_job {
            let f = job.progress.found.load(Ordering::Relaxed);
            let d = job.progress.done.load(Ordering::Relaxed);
            lines.push((format!("Scannen {d}/{f}"), None));
        }
        if self.kit_job.is_some() {
            lines.push(("Drums scheiden…".into(), None));
        }
        if let Some(job) = &self.analyze_job {
            let d = job.done.load(Ordering::Relaxed);
            lines.push((format!("Analyseren {d}/{}", job.total), Some(d as f32 / job.total.max(1) as f32)));
        }
        if lines.is_empty() {
            return;
        }
        ui.add_space((ui.available_height() - 30.0 * lines.len() as f32).max(12.0));
        for (txt, frac) in lines {
            ui.horizontal(|ui| {
                ui.add_space(8.0);
                ui.add(egui::Spinner::new().size(11.0).color(theme::MUTED()));
                ui.label(theme::small_label(txt));
            });
            if let Some(f) = frac {
                ui.add(egui::ProgressBar::new(f).desired_height(3.0).fill(theme::ACCENT()));
            }
        }
    }

    fn play_browser(&mut self, ui: &mut egui::Ui) {
        let now = self.now();
        theme::browser_heading(ui, "Modus");
        let mut chosen = None;
        for (k, m) in Mode::ALL.iter().enumerate() {
            if theme::browser_row(ui, super::play::mode_icon(*m), m.name(), None, self.game.mode == *m).on_hover_text(format!("{} (F{})", m.description(), k + 1)).clicked() {
                chosen = Some(*m);
            }
        }
        if let Some(m) = chosen {
            self.game.set_mode(m);
            self.cfg.mode = m;
        }
        ui.add_space(8.0);
        theme::browser_heading(ui, "Niveau");
        let mut diff = None;
        for d in Difficulty::ALL {
            if theme::browser_row(ui, "", d.name(), None, self.game.difficulty == d).on_hover_text(d.slice_description()).clicked() {
                diff = Some(d);
            }
        }
        if let Some(d) = diff {
            self.set_difficulty(d);
        }
        if self.game.mode == Mode::Free {
            return;
        }
        ui.add_space(8.0);
        theme::browser_heading(ui, "Oefenen");
        let secs: Vec<(usize, String, String)> = self
            .game
            .song
            .as_ref()
            .map(|s| s.analysis.sections.iter().enumerate().map(|(i, sec)| (i, sec.name.clone(), fmt_time(s.analysis.bars.get(sec.start_bar).copied().unwrap_or(0.0)))).collect())
            .unwrap_or_default();
        let cur = self.game.section;
        let mut pick: Option<Option<usize>> = None;
        egui::ScrollArea::vertical().id_salt("play_sections").auto_shrink([false, true]).max_height((ui.available_height() - 8.0).max(80.0)).show(ui, |ui| {
            if theme::browser_row(ui, icon::MUSIC, "Hele liedje", None, cur.is_none()).clicked() {
                pick = Some(None);
            }
            for (i, name, at) in &secs {
                let r = theme::browser_row(ui, "", &format!("{name}  ·  {at}"), None, cur == Some(*i));
                if r.on_hover_text("Begin bij dit deel").clicked() {
                    pick = Some(Some(*i));
                }
            }
        });
        match pick {
            Some(Some(i)) => self.game.start_from(i, now),
            Some(None) => {
                self.game.section = None;
                self.game.loop_section = false;
                self.game.stop();
            }
            None => {}
        }
    }

    fn studio_browser(&mut self, ui: &mut egui::Ui) {
        // De onderdelen van de Studio staan als tabs boven het werkvlak; hier alleen de presets.
        match self.editor.sub {
            super::editor::StudioTab::Light => self.preset_tree(ui),
            super::editor::StudioTab::Arrange => self.unplaced_browser(ui),
            _ => {}
        }
    }

    /// Indeling: de stukjes die nog op geen pad staan. Klik = kiezen en horen; daarna een lege
    /// pad aanklikken om het te plaatsen.
    fn unplaced_browser(&mut self, ui: &mut egui::Ui) {
        let Some(s) = &self.game.song else { return };
        let m = &s.map;
        let a = &s.analysis;
        let items: Vec<(usize, f64, f64, String)> = m
            .slices
            .iter()
            .enumerate()
            .filter(|(_, sl)| !m.groups[sl.group].placed())
            .map(|(i, sl)| {
                let sec = a.section_at_bar(a.bar_at(sl.start)).and_then(|k| a.sections.get(k)).map(|x| x.name.clone()).unwrap_or_default();
                (i, sl.start, sl.end, sec)
            })
            .collect();
        let chosen = self.editor.selected_slice;
        theme::browser_heading(ui, &format!("Niet geplaatst · {}", items.len()));
        if items.is_empty() {
            ui.add_space(6.0);
            ui.add(egui::Label::new(theme::small_label("Alle stukjes staan op een pad.")).wrap());
            return;
        }
        ui.add(egui::Label::new(theme::small_label("Klik een stukje om het te horen, en daarna een lege pad om het daar te zetten. Niet geplaatste stukjes spelen vanzelf.")).wrap());
        ui.add_space(6.0);
        let mut pick: Option<(usize, f64, f64)> = None;
        egui::ScrollArea::vertical().id_salt("unplaced_list").auto_shrink([false, false]).show(ui, |ui| {
            for (i, a0, b0, sec) in &items {
                let text = format!("{}  {}{}", crate::util::fmt_time(*a0), if sec.is_empty() { "" } else { "· " }, sec);
                let r = theme::browser_row(ui, icon::MUSIC, &text, None, chosen == Some(*i)).on_hover_text(format!("Stukje {} · {:.1} s", i + 1, b0 - a0));
                if r.clicked() {
                    pick = Some((*i, *a0, *b0));
                }
            }
        });
        if let Some((i, a0, b0)) = pick {
            self.editor.selected_slice = Some(i);
            self.editor.selected_group = self.game.song.as_ref().map(|s| s.map.slices[i].group);
            self.preview(a0, b0);
        }
    }

    fn settings_browser(&mut self, ui: &mut egui::Ui) {
        theme::browser_heading(ui, "Instellingen");
        for p in super::settings::SettingsPage::ALL.into_iter().filter(|p| self.cfg.play_tab || !p.only_play()) {
            if theme::browser_row(ui, p.icon(), p.name(), None, self.settings_page == p).clicked() {
                self.settings_page = p;
            }
        }
    }
}

/// Korte verticale scheidingslijn in een werkbalk.
pub fn vsep(ui: &mut egui::Ui) {
    let (r, _) = ui.allocate_exact_size(Vec2::new(9.0, 20.0), Sense::hover());
    ui.painter().line_segment([r.center_top(), r.center_bottom()], egui::Stroke::new(1.0, theme::BORDER_STRONG()));
}
