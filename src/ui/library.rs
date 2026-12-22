//! Bibliotheek: je muziekmap als raster of lijst, met zoeken, sorteren, favorieten en eigen
//! afspeellijsten. Dubbelklikken (of de knop op het hoesje) speelt af in de balk onderaan.

use super::shell::{Dragged, NameOf};
use super::theme::{self, icon};
use super::{App, Tab};
use crate::audio::engine::{GROUP_LISTEN, SLOT_NONE};
use crate::config::{LibraryFilter, LibrarySort};
use crate::util::fmt_time;
use eframe::egui::{self, Align2, Color32, CornerRadius, FontId, Rect, Sense, Vec2, pos2};
use std::path::PathBuf;
use std::sync::atomic::Ordering;

/// Open venster "Naam aanpassen".
pub(super) struct Rename {
    path: PathBuf,
    title: String,
    artist: String,
    focus: bool,
    /// Fragment dat ingelezen wordt om te luisteren.
    loading: Option<ClipRx>,
    playing: bool,
}

/// Zo lang speelt het fragment (s).
const LISTEN_SECS: f64 = 40.0;

type ClipRx = crossbeam_channel::Receiver<Option<crate::audio::engine::SongBuffer>>;

/// Een fragment uit het midden van een liedje inlezen (op de achtergrond).
fn load_listen_clip(path: PathBuf, rate: u32) -> ClipRx {
    let (tx, rx) = crossbeam_channel::bounded(1);
    std::thread::spawn(move || {
        let clip = crate::audio::decode::decode_file(&path).ok().map(|a| {
            let frames = a.frames();
            let len = (LISTEN_SECS * a.sample_rate as f64) as usize;
            // Vanaf ongeveer een derde: daar zit meestal het herkenbare deel.
            let start = if frames > len { (frames / 3).min(frames - len) } else { 0 };
            let end = (start + len).min(frames);
            let part = &a.samples[start * 2..end * 2];
            std::sync::Arc::new(crate::audio::resample::resample_stereo(part, a.sample_rate, rate))
        });
        let _ = tx.send(clip);
    });
    rx
}

/// Wat je met een liedje doet (uit het raster, de lijst of het menu).
enum Act {
    Play,
    Open(Tab),
    Favorite,
    Rename,
    /// Aan een bestaande lijst toevoegen (nummer), of aan een nieuwe.
    AddTo(Option<u32>),
    /// Uit de lijst halen die nu openstaat.
    RemoveFromList,
    /// Meteen hierna spelen, of achteraan in de wachtrij.
    Next,
    Queue,
}

impl App {
    /// Zoekresultaat opnieuw berekenen (zoekterm, filter of afspeellijst, en sortering).
    pub(super) fn refresh_filter(&mut self) {
        if !self.filter_dirty {
            return;
        }
        self.filter_dirty = false;
        self.marked.clear();
        let tracks = &self.library.tracks;
        let mut v = self.library.search(&self.search);
        // Afspeellijsten en "onlangs gespeeld" hebben hun eigen volgorde.
        let own_order = match self.playlist.and_then(|id| self.cfg.playlist(id)) {
            Some(p) => Some(&p.tracks),
            None if self.cfg.library_filter == LibraryFilter::Recent => Some(&self.cfg.recent),
            None => None,
        };
        if let Some(order) = own_order {
            let place: std::collections::HashMap<&PathBuf, usize> = order.iter().enumerate().map(|(k, p)| (p, k)).collect();
            v.retain(|&i| place.contains_key(&tracks[i].path));
            v.sort_by_key(|&i| place[&tracks[i].path]);
            self.filtered = v;
            return;
        }
        match self.cfg.library_filter {
            LibraryFilter::All | LibraryFilter::Recent | LibraryFilter::Edited => {}
            LibraryFilter::Favorites => v.retain(|&i| self.cfg.favorites.contains(&tracks[i].path)),
            LibraryFilter::Unnamed => v.retain(|&i| tracks[i].unnamed()),
        }
        let lower = |s: &str| s.to_lowercase();
        match self.cfg.library_sort {
            LibrarySort::Title => v.sort_by_cached_key(|&i| lower(&tracks[i].title)),
            LibrarySort::Artist => v.sort_by_cached_key(|&i| (lower(&tracks[i].artist), lower(&tracks[i].title))),
            LibrarySort::Bpm => v.sort_by(|&a, &b| tracks[a].bpm.unwrap_or(f32::MAX).total_cmp(&tracks[b].bpm.unwrap_or(f32::MAX))),
            LibrarySort::Duration => v.sort_by(|&a, &b| tracks[a].duration.total_cmp(&tracks[b].duration)),
            LibrarySort::Added => v.sort_by_key(|&i| std::cmp::Reverse(tracks[i].mtime)),
            LibrarySort::Played => v.sort_by_cached_key(|&i| (std::cmp::Reverse(self.cfg.plays.get(&tracks[i].path).copied().unwrap_or(0)), lower(&tracks[i].title))),
        }
        self.filtered = v;
    }

    /// Laat de lijst een eigen volgorde zien (dan heeft sorteren geen zin)?
    fn own_order(&self) -> bool {
        self.playlist.is_some() || self.cfg.library_filter == LibraryFilter::Recent
    }

    pub(super) fn library_view(&mut self, ui: &mut egui::Ui) {
        self.rename_window(ui.ctx());
        if self.playlist.is_some_and(|id| self.cfg.playlist(id).is_none()) {
            self.playlist = None;
            self.filter_dirty = true;
        }
        if self.library.tracks.is_empty() {
            self.empty_library(ui);
            return;
        }
        self.refresh_filter();
        self.library_header(ui);
        self.refresh_filter();
        ui.add_space(14.0);
        if self.filtered.is_empty() {
            let (heading, text) = match self.cfg.library_filter {
                _ if !self.search.is_empty() => ("Niets gevonden", "Probeer een ander woord."),
                _ if self.playlist.is_some() => ("Deze lijst is nog leeg", "Sleep er liedjes naartoe, of klik met rechts op een liedje."),
                LibraryFilter::Favorites => ("Nog geen favorieten", "Wijs een hoesje aan en klik op het hartje."),
                LibraryFilter::Recent => ("Nog niets gespeeld", "Wat je speelt, verschijnt hier."),
                LibraryFilter::Unnamed => ("Alles heeft een naam", ""),
                LibraryFilter::All | LibraryFilter::Edited => ("Niets gevonden", ""),
            };
            theme::empty_hint(ui, icon::MUSIC, heading, text);
            return;
        }
        let act = if self.cfg.library_grid { self.library_grid(ui) } else { self.library_list(ui) };
        if let Some((idx, a)) = act {
            self.library_act(idx, a);
        }
        let typing = theme::typing(ui.ctx()) || self.rename.is_some();
        if !typing
            && ui.input(|i| i.key_pressed(egui::Key::Enter))
            && let Some(i) = self.selected.filter(|i| self.filtered.contains(i))
        {
            self.library_act(i, Act::Play);
        }
    }

    /// Kop: titel en aantal links; rechts zoeken, sorteren, weergave en het menu, allemaal op één lijn.
    fn library_header(&mut self, ui: &mut egui::Ui) {
        let title = match (self.playlist.and_then(|id| self.cfg.playlist(id)), self.cfg.library_filter) {
            (Some(p), _) => p.name.clone(),
            (None, LibraryFilter::Edited) => LibraryFilter::All.name().to_string(),
            (None, f) => f.name().to_string(),
        };
        let n = self.filtered.len();
        let sub = if n == 1 { "1 liedje".to_string() } else { format!("{n} liedjes") };
        theme::toolbar(ui, &title, &sub, |ui| {
            self.library_menu(ui);
            let mut grid = self.cfg.library_grid;
            theme::view_switch(ui, &mut grid);
            self.cfg.library_grid = grid;
            if !self.own_order() {
                let mut sort = self.cfg.library_sort;
                theme::dropdown(ui, "lib_sort", sort.name(), 118.0, |ui| {
                    for s in LibrarySort::ALL {
                        ui.selectable_value(&mut sort, s, s.name());
                    }
                });
                if sort != self.cfg.library_sort {
                    self.cfg.library_sort = sort;
                    self.filter_dirty = true;
                }
            }
            if theme::search_box(ui, &mut self.search, "Zoek titel of artiest").changed() {
                self.filter_dirty = true;
            }
        });
    }

    /// Het menu "…": alles over je muziekmap.
    fn library_menu(&mut self, ui: &mut egui::Ui) {
        let (mut folder, mut files, mut lists) = (false, false, false);
        let b = theme::icon_button_sized(ui, icon::MORE, "Muziekmap en meer", theme::CONTROL_H, false);
        egui::Popup::menu(&b).show(|ui| {
            ui.set_min_width(230.0);
            match self.library.folder().map(|f| f.to_path_buf()) {
                Some(f) => {
                    let name = f.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
                    ui.label(theme::overline("Muziekmap"));
                    ui.label(theme::small_label(name)).on_hover_text(f.to_string_lossy());
                    ui.add_space(4.0);
                    folder = ui.button(theme::icon_text(icon::FOLDER, "Andere map kiezen")).clicked();
                    ui.add_enabled_ui(self.scan_job.is_none(), |ui| {
                        if ui.button(theme::icon_text(icon::SYNC, "Opnieuw scannen")).clicked() {
                            self.start_scan();
                        }
                    });
                    if ui.button(theme::icon_text(icon::CLOSE, "Map ontkoppelen")).on_hover_text("De bibliotheek wordt leeg; je bestanden blijven staan").clicked() {
                        self.library.folders.clear();
                        self.library.tracks.clear();
                        self.filter_dirty = true;
                        self.library.save();
                        self.start_scan();
                    }
                }
                None => folder = ui.button(theme::icon_text(icon::FOLDER, "Muziekmap kiezen")).clicked(),
            }
            ui.separator();
            files = ui.button(theme::icon_text(icon::ADD, "Losse liedjes toevoegen")).clicked();
            lists = ui.button(theme::icon_text(icon::IMPORT, "Afspeellijst openen (M3U)")).clicked();
            match &self.analyze_job {
                Some(job) => {
                    if ui.button(theme::icon_text(icon::STOP, "Analyse stoppen")).clicked() {
                        job.cancel.store(true, Ordering::Relaxed);
                    }
                }
                None => {
                    if ui.button(theme::icon_text(icon::BOLT, "Alles vooraf analyseren")).on_hover_text("Tempo en indeling van alle liedjes alvast berekenen; dan opent de Studio sneller").clicked() {
                        self.start_analyze_all();
                    }
                }
            }
        });
        if folder && let Some(dir) = super::dialog::folder("Kies je muziekmap", None) {
            self.link_folder(dir);
        }
        if lists && let Some(f) = super::dialog::open("Afspeellijst openen", &[("Afspeellijst", &["m3u", "m3u8"])]) {
            self.import_playlist(&f);
        }
        if files && let Some(files) = super::dialog::open_many("Liedjes kiezen", &[("Muziek", &crate::audio::decode::AUDIO_EXTENSIONS)]) {
            self.add_loose_files(files);
        }
    }

    fn library_act(&mut self, idx: usize, a: Act) {
        let Some(path) = self.library.tracks.get(idx).map(|t| t.path.clone()) else { return };
        self.selected = Some(idx);
        // Meerdere liedjes gekozen? Dan geldt het voor allemaal (als dit er een van is).
        let all: Vec<PathBuf> = if self.marked.contains(&path) { self.shown_paths().into_iter().filter(|p| self.marked.contains(p)).collect() } else { vec![path.clone()] };
        match a {
            Act::Play => {
                let list = self.shown_paths();
                self.player_toggle_track(&path, list);
            }
            Act::Open(Tab::Studio) => self.open_empty(&path),
            Act::Open(tab) => self.open_track(idx, tab),
            Act::Favorite => {
                let on = !self.cfg.favorites.contains(&path);
                for p in &all {
                    if self.cfg.favorites.contains(p) != on {
                        self.cfg.toggle_favorite(p);
                    }
                }
                if self.cfg.library_filter == LibraryFilter::Favorites {
                    self.filter_dirty = true;
                }
            }
            Act::Rename => self.open_rename(idx),
            Act::Next => self.player_later(all, true),
            Act::Queue => self.player_later(all, false),
            Act::AddTo(Some(id)) => self.add_to_list(id, &all),
            Act::AddTo(None) => {
                let id = self.cfg.add_playlist("Nieuwe lijst", all);
                self.start_naming(NameOf::Playlist, id);
            }
            Act::RemoveFromList => {
                if let Some(p) = self.playlist.and_then(|id| self.cfg.playlists.iter_mut().find(|p| p.id == id)) {
                    p.tracks.retain(|t| !all.contains(t));
                    self.filter_dirty = true;
                }
            }
        }
    }

    /// Een M3U-lijst uit een ander programma: de liedjes die in de bibliotheek staan komen in een
    /// nieuwe afspeellijst.
    pub(super) fn import_playlist(&mut self, file: &std::path::Path) {
        let bytes = match std::fs::read(file) {
            Ok(b) => b,
            Err(e) => return self.toast_bad(format!("De lijst kon niet gelezen worden: {e}")),
        };
        let files = crate::song::m3u::read(&bytes, file.parent().unwrap_or(std::path::Path::new("")));
        let (tracks, missing) = crate::song::m3u::find(&files, &self.library.tracks);
        if tracks.is_empty() {
            return self.toast_bad("Geen van deze liedjes staat in je bibliotheek");
        }
        let n = tracks.len();
        let name = file.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| "Nieuwe lijst".into());
        let id = self.cfg.add_playlist(&name, tracks);
        self.tab = Tab::Library;
        self.playlist = Some(id);
        self.filter_dirty = true;
        let rest = if missing > 0 { format!(" · {missing} niet gevonden") } else { String::new() };
        self.toast_good(format!("'{name}' toegevoegd · {n} {}{rest}", if n == 1 { "liedje" } else { "liedjes" }));
    }

    /// Een afspeellijst bewaren voor een ander programma.
    pub(super) fn export_playlist(&mut self, id: u32) {
        let Some(p) = self.cfg.playlist(id) else { return };
        let tracks: Vec<&crate::song::Track> = p.tracks.iter().filter_map(|t| self.library.find(t)).map(|i| &self.library.tracks[i]).collect();
        if tracks.is_empty() {
            return self.toast_info("Deze lijst is nog leeg");
        }
        let Some(to) = super::dialog::save("Afspeellijst bewaren", &format!("{}.m3u8", super::safe_file_name(&p.name)), &[("M3U", "m3u8")]) else { return };
        let text = crate::song::m3u::write(&tracks, to.parent().unwrap_or(std::path::Path::new("")));
        match std::fs::write(&to, text) {
            Ok(()) => self.toast_good("Afspeellijst bewaard"),
            Err(e) => self.toast_bad(format!("Bewaren mislukt: {e}")),
        }
    }

    /// Liedjes achteraan in een afspeellijst zetten.
    pub(super) fn add_to_list(&mut self, id: u32, paths: &[PathBuf]) {
        let n = paths.iter().filter(|p| self.cfg.add_to_playlist(id, p)).count();
        let name = self.cfg.playlist(id).map(|p| p.name.clone()).unwrap_or_default();
        match n {
            0 => self.toast_info(format!("Staat al in '{name}'")),
            1 => self.toast_good(format!("Toegevoegd aan '{name}'")),
            n => self.toast_good(format!("{n} liedjes toegevoegd aan '{name}'")),
        }
        if self.playlist == Some(id) {
            self.filter_dirty = true;
        }
    }

    /// Klik op een liedje: kiezen; met Ctrl erbij of eraf, met Shift een hele reeks.
    fn library_click(&mut self, row: usize, idx: usize, m: egui::Modifiers) {
        let path = self.library.tracks[idx].path.clone();
        if m.command {
            // Het liedje waar je al op stond hoort erbij, maar alleen als je het ook ziet staan.
            if self.marked.is_empty()
                && let Some(s) = self.selected.filter(|s| *s != idx && self.picked.as_ref() == self.library.tracks.get(*s).map(|t| &t.path) && self.filtered.contains(s))
            {
                self.marked.insert(self.library.tracks[s].path.clone());
            }
            if !self.marked.remove(&path) {
                self.marked.insert(path);
            }
        } else if m.shift {
            let from = self.selected.and_then(|s| self.filtered.iter().position(|i| *i == s)).unwrap_or(row);
            self.marked = self.filtered[from.min(row)..=from.max(row)].iter().map(|i| self.library.tracks[*i].path.clone()).collect();
            return;
        } else {
            self.marked.clear();
        }
        self.selected = Some(idx);
        self.picked = self.library.tracks.get(idx).map(|t| t.path.clone());
    }

    /// Rechtsklikmenu van een liedje, hetzelfde in het raster en de lijst.
    fn track_menu(&self, ui: &mut egui::Ui, path: &PathBuf) -> Option<Act> {
        let mut out = None;
        let mut item = |ui: &mut egui::Ui, ic: &str, text: &str, a: Act| {
            if ui.button(theme::icon_text(ic, text)).clicked() {
                out = Some(a);
                ui.close();
            }
        };
        ui.set_min_width(210.0);
        let many = self.marked.len() > 1 && self.marked.contains(path);
        if many {
            ui.label(theme::overline(&format!("{} liedjes", self.marked.len())));
        } else {
            let on = self.player.is_current(path) && self.player.playing();
            item(ui, if on { icon::PAUSE } else { icon::PLAY }, if on { "Pauze" } else { "Afspelen" }, Act::Play);
            item(ui, icon::STUDIO, "Openen in de Studio", Act::Open(Tab::Studio));
            item(ui, icon::GRID, "Op het Podium", Act::Open(Tab::Stage));
            if self.cfg.play_tab {
                item(ui, icon::GAME, "Openen in Spelen", Act::Open(Tab::Play));
            }
            ui.separator();
        }
        item(ui, icon::NEXT, "Hierna spelen", Act::Next);
        item(ui, icon::LIST, "In de wachtrij", Act::Queue);
        let fav = self.cfg.favorites.contains(path);
        item(ui, if fav { icon::HEART_FILL } else { icon::HEART }, if fav { "Uit favorieten" } else { "Aan favorieten toevoegen" }, Act::Favorite);
        ui.menu_button(theme::icon_text(icon::LIST, "Aan lijst toevoegen"), |ui| {
            for p in &self.cfg.playlists {
                item(ui, icon::LIST, &p.name, Act::AddTo(Some(p.id)));
            }
            item(ui, icon::ADD, "Nieuwe lijst", Act::AddTo(None));
        });
        if self.playlist.is_some() {
            item(ui, icon::CLOSE, "Uit deze lijst halen", Act::RemoveFromList);
        }
        if !many {
            item(ui, icon::EDIT, "Naam aanpassen", Act::Rename);
        }
        out
    }

    /// Wat er meegaat als je een liedje sleept.
    fn dragged_tracks(&self, path: &PathBuf) -> Dragged {
        Dragged::Tracks(if self.marked.contains(path) { self.marked.iter().cloned().collect() } else { vec![path.clone()] })
    }

    fn library_list(&mut self, ui: &mut egui::Ui) -> Option<(usize, Act)> {
        let mut act: Option<(usize, Act)> = None;
        let row_h = 54.0;
        let width = ui.available_width() - 6.0;
        let covers = self.cfg.show_covers;
        let title_x = if covers { 66.0 } else { 16.0 };
        // Kolommen voor tempo en duur, gerekend vanaf rechts; het hartje staat helemaal rechts.
        let (bpm_x, dur_x, heart_x) = (width - 190.0, width - 100.0, width - 28.0);
        {
            let (r, _) = ui.allocate_exact_size(egui::vec2(width, 22.0), Sense::hover());
            let p = ui.painter();
            let f = FontId::new(11.0, theme::semibold());
            for (x, t) in [(title_x, "TITEL"), (bpm_x, "TEMPO"), (dur_x, "DUUR")] {
                p.text(pos2(r.left() + x, r.center().y - 2.0), Align2::LEFT_CENTER, t, f.clone(), theme::FAINT());
            }
            p.line_segment([r.left_bottom(), r.right_bottom()], egui::Stroke::new(1.0, theme::BORDER()));
        }
        let ctx = ui.ctx().clone();
        let mut area = egui::ScrollArea::vertical().id_salt("lib_list").auto_shrink([false, false]);
        ui.spacing_mut().item_spacing.y = 0.0;
        if let Some(row) = self.scroll_to.take().and_then(|i| self.filtered.iter().position(|x| *x == i)) {
            area = area.vertical_scroll_offset((row as f32 * row_h - ui.available_height() / 2.0).max(0.0));
        }
        area.show_rows(ui, row_h, self.filtered.len(), |ui, range| {
            for row in range {
                let idx = self.filtered[row];
                let t = self.library.tracks[idx].clone();
                let (r, resp) = ui.allocate_exact_size(egui::vec2(width, row_h), Sense::click_and_drag());
                let current = self.player.is_current(&t.path);
                let playing = current && self.player.playing();
                let chosen = self.selected == Some(idx) || self.marked.contains(&t.path);
                let fav = self.cfg.favorites.contains(&t.path);
                let bg = if chosen {
                    theme::PRESSED()
                } else if resp.hovered() {
                    theme::HOVER()
                } else {
                    Color32::TRANSPARENT
                };
                ui.painter().rect_filled(r.shrink2(egui::vec2(0.0, 1.0)), CornerRadius::same(theme::CARD_RADIUS), bg);
                let cr = Rect::from_center_size(pos2(r.left() + 32.0, r.center().y), Vec2::splat(40.0));
                if covers {
                    let tex = self.covers.get(&ctx, &t.path);
                    match tex.as_ref() {
                        Some(_) => theme::paint_cover(ui.painter(), cr, tex.as_ref(), theme::FAINT()),
                        None => placeholder(ui.painter(), cr, &t.title),
                    }
                    if resp.hovered() || playing {
                        ui.painter().rect_filled(cr, CornerRadius::same(4), Color32::from_black_alpha(120));
                        theme::paint_play(ui.painter(), cr.center(), 7.0, playing, Color32::WHITE);
                    }
                }
                let tw = bpm_x - title_x - 20.0;
                let tf = FontId::new(14.0, theme::semibold());
                let af = FontId::proportional(12.5);
                let title = fit(ui, &t.title, &tf, tw);
                let artist = fit(ui, if t.artist.is_empty() { "Onbekende artiest" } else { &t.artist }, &af, tw);
                let p = ui.painter();
                p.text(pos2(r.left() + title_x, r.center().y - 9.0), Align2::LEFT_CENTER, title, tf, if current { theme::ACCENT() } else { theme::TEXT() });
                p.text(pos2(r.left() + title_x, r.center().y + 10.0), Align2::LEFT_CENTER, artist, af, theme::MUTED());
                let mf = FontId::proportional(13.0);
                p.text(pos2(r.left() + bpm_x, r.center().y), Align2::LEFT_CENTER, t.bpm.map(|b| format!("{b:.0}")).unwrap_or_else(|| "–".into()), mf.clone(), theme::MUTED());
                p.text(pos2(r.left() + dur_x, r.center().y), Align2::LEFT_CENTER, if t.duration > 0.0 { fmt_time(t.duration) } else { "–".into() }, mf, theme::MUTED());
                let heart = Rect::from_center_size(pos2(r.left() + heart_x, r.center().y), Vec2::splat(28.0));
                let over = |q: Rect| resp.hover_pos().is_some_and(|pp| q.contains(pp));
                if fav || resp.hovered() {
                    let col = if fav {
                        theme::ACCENT()
                    } else if over(heart) {
                        theme::TEXT()
                    } else {
                        theme::FAINT()
                    };
                    p.text(heart.center(), Align2::CENTER_CENTER, if fav { icon::HEART_FILL } else { icon::HEART }, FontId::proportional(14.5), col);
                }
                let m = ui.input(|i| i.modifiers);
                if resp.clicked() && over(heart) {
                    act = Some((idx, Act::Favorite));
                } else if resp.clicked() && covers && over(cr) && m.is_none() || resp.double_clicked() {
                    act = Some((idx, Act::Play));
                } else if resp.clicked() {
                    self.library_click(row, idx, m);
                }
                if resp.drag_started() {
                    resp.dnd_set_drag_payload(self.dragged_tracks(&t.path));
                }
                resp.context_menu(|ui| act = self.track_menu(ui, &t.path).map(|a| (idx, a)).or(act.take()));
            }
        });
        act
    }

    /// Hoesjesraster: vierkante hoesjes met titel en artiest. Bij aanwijzen verschijnen afspelen,
    /// het hartje en de duur. Alleen de zichtbare rijen worden getekend.
    fn library_grid(&mut self, ui: &mut egui::Ui) -> Option<(usize, Act)> {
        let mut act: Option<(usize, Act)> = None;
        let gap = 18.0;
        let w = ui.available_width() - 4.0;
        let cols = ((w + gap) / (150.0 + gap)).floor().clamp(1.0, 12.0) as usize;
        let tile = ((w - gap * (cols as f32 - 1.0)) / cols as f32).floor().min(230.0);
        let text_h = 44.0;
        let row_h = tile + text_h + gap;
        let rows = self.filtered.len().div_ceil(cols);
        let ctx = ui.ctx().clone();
        let covers = self.cfg.show_covers;
        let mut area = egui::ScrollArea::vertical().id_salt("lib_grid").auto_shrink([false, false]);
        ui.spacing_mut().item_spacing = Vec2::ZERO;
        if let Some(k) = self.scroll_to.take().and_then(|i| self.filtered.iter().position(|x| *x == i)) {
            area = area.vertical_scroll_offset(((k / cols) as f32 * row_h - (ui.available_height() - row_h) / 2.0).max(0.0));
        }
        area.show_rows(ui, row_h, rows, |ui, range| {
            for row in range {
                let (row_rect, _) = ui.allocate_exact_size(Vec2::new(w, row_h), Sense::hover());
                for col in 0..cols {
                    let k = row * cols + col;
                    let Some(&idx) = self.filtered.get(k) else { break };
                    let t = self.library.tracks[idx].clone();
                    // Twee punten ruimte boven, zodat de rand om een gekozen hoesje niet wegvalt.
                    let cell = Rect::from_min_size(row_rect.min + Vec2::new(col as f32 * (tile + gap) + 2.0, 2.0), Vec2::new(tile - 2.0, tile + text_h - 2.0));
                    let art = Rect::from_min_size(cell.min, Vec2::splat(cell.width()));
                    let resp = ui.interact(cell, ui.scope_id().with(("lib_tile", idx)), Sense::click_and_drag());
                    let hovered = resp.hovered();
                    let lift = ui.ctx().animate_bool_with_time(resp.id.with("h"), hovered, 0.12);
                    let current = self.player.is_current(&t.path);
                    let playing = current && self.player.playing();
                    let chosen = self.selected == Some(idx) || self.marked.contains(&t.path);
                    let fav = self.cfg.favorites.contains(&t.path);
                    let p = ui.painter();
                    let tex = if covers { self.covers.get(&ctx, &t.path) } else { None };
                    match tex.as_ref() {
                        Some(_) => theme::paint_cover(p, art, tex.as_ref(), theme::FAINT()),
                        None => placeholder(p, art, &t.title),
                    }
                    if chosen || playing {
                        p.rect_stroke(
                            art,
                            CornerRadius::same(6),
                            egui::Stroke::new(2.0, if playing || self.marked.contains(&t.path) { theme::ACCENT() } else { theme::BORDER_STRONG() }),
                            egui::StrokeKind::Outside,
                        );
                    }
                    if lift > 0.01 {
                        p.rect_filled(art, CornerRadius::same(6), Color32::from_black_alpha((120.0 * lift) as u8));
                        if t.duration > 0.0 {
                            p.text(art.left_bottom() + Vec2::new(12.0, -26.0), Align2::LEFT_CENTER, fmt_time(t.duration), FontId::new(12.0, theme::semibold()), Color32::WHITE.gamma_multiply(lift));
                        }
                    }
                    // Afspeelknop rechtsonder (blijft staan zolang dit liedje speelt), hartje rechtsboven.
                    let show = if playing { 1.0 } else { lift };
                    let play_r = Rect::from_center_size(art.right_bottom() - Vec2::new(26.0, 26.0) + Vec2::new(0.0, 6.0 * (1.0 - show)), Vec2::splat(38.0));
                    let heart_r = Rect::from_center_size(art.right_top() + Vec2::new(-20.0, 20.0), Vec2::splat(28.0));
                    let over = |q: Rect| resp.hover_pos().is_some_and(|pp| q.contains(pp));
                    if show > 0.01 {
                        let fill = if over(play_r) { theme::ACCENT().gamma_multiply(0.9) } else { theme::ACCENT() };
                        p.circle_filled(play_r.center(), 19.0 * (0.9 + 0.1 * show), fill.gamma_multiply(show));
                        theme::paint_play(p, play_r.center(), 7.0, playing, theme::ON_ACCENT.gamma_multiply(show));
                    }
                    if fav || lift > 0.01 {
                        let a = if fav { 1.0 } else { lift };
                        p.circle_filled(heart_r.center(), 14.0, Color32::from_black_alpha((110.0 * a) as u8));
                        let col = if fav { theme::ACCENT() } else { Color32::from_white_alpha(if over(heart_r) { 255 } else { 200 }) };
                        p.text(heart_r.center(), Align2::CENTER_CENTER, if fav { icon::HEART_FILL } else { icon::HEART }, FontId::proportional(13.0), col.gamma_multiply(a));
                    }
                    let tf = FontId::new(13.0, theme::semibold());
                    let af = FontId::proportional(12.0);
                    let title = fit(ui, &t.title, &tf, art.width());
                    let artist = fit(ui, if t.artist.is_empty() { "Onbekende artiest" } else { &t.artist }, &af, art.width());
                    let p = ui.painter();
                    p.text(pos2(art.left(), art.bottom() + 14.0), Align2::LEFT_CENTER, title, tf, if current { theme::ACCENT() } else { theme::TEXT() });
                    p.text(pos2(art.left(), art.bottom() + 32.0), Align2::LEFT_CENTER, artist, af, theme::MUTED());
                    if hovered {
                        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                    }
                    let m = ui.input(|i| i.modifiers);
                    if resp.clicked() && over(heart_r) {
                        act = Some((idx, Act::Favorite));
                    } else if resp.double_clicked() || resp.clicked() && over(play_r) {
                        act = Some((idx, Act::Play));
                    } else if resp.clicked() {
                        self.library_click(k, idx, m);
                    }
                    if resp.drag_started() {
                        resp.dnd_set_drag_payload(self.dragged_tracks(&t.path));
                    }
                    resp.context_menu(|ui| act = self.track_menu(ui, &t.path).map(|a| (idx, a)).or(act.take()));
                }
            }
        });
        act
    }

    /// Losse bestanden toevoegen; het eerste gaat meteen open in de Studio.
    fn add_loose_files(&mut self, files: Vec<PathBuf>) {
        let mut first = None;
        let mut outside = false;
        for f in files {
            match self.library.add_file(&f) {
                Some(i) => first = first.or(Some(i)),
                None => outside |= !self.library.allows(&f),
            }
        }
        self.library.save();
        self.filter_dirty = true;
        if let Some(p) = first.and_then(|i| self.library.tracks.get(i)).map(|t| t.path.clone()) {
            self.open_empty(&p);
        } else if outside {
            self.toast_info("Zet het liedje in je muziekmap, dan verschijnt het vanzelf");
        }
    }

    /// Je muziekmap koppelen: precies wat erin staat, staat in de bibliotheek. Komt er iets bij of
    /// gaat er iets uit, dan volgt de bibliotheek vanzelf. Een eerder gekoppelde map vervalt.
    pub(super) fn link_folder(&mut self, dir: std::path::PathBuf) {
        self.library.set_folder(dir.clone());
        self.library.save();
        self.selected = None;
        let named = crate::song::names::find_db(&dir).is_some();
        self.toast_good(if named {
            "Muziekmap gekoppeld · namen komen uit de database ernaast · nieuwe liedjes verschijnen vanzelf"
        } else {
            "Muziekmap gekoppeld · nieuwe en verwijderde liedjes verschijnen vanzelf"
        });
        self.filter_dirty = true;
        self.start_scan();
    }

    fn open_rename(&mut self, idx: usize) {
        self.open_rename_with(idx, false);
    }

    fn open_rename_with(&mut self, idx: usize, listen: bool) {
        let Some(t) = self.library.tracks.get(idx) else { return };
        let title = if t.unnamed() && t.title.starts_with("Naamloos liedje") { String::new() } else { t.title.clone() };
        let path = t.path.clone();
        let loading = if listen { self.game.audio.as_ref().map(|a| load_listen_clip(path.clone(), a.sample_rate)) } else { None };
        self.rename = Some(Rename { path, title, artist: t.artist.clone(), focus: true, loading, playing: false });
    }

    fn stop_listening(&mut self) {
        if let Some(a) = &self.game.audio {
            a.release(GROUP_LISTEN, 0.15);
        }
    }

    /// Venster: titel en artiest zelf invullen. Bewaard in PadPlay, het bestand blijft onaangeroerd.
    fn rename_window(&mut self, ctx: &egui::Context) {
        let Some(r) = &mut self.rename else { return };
        let (mut save, mut next, mut cancel, mut listen) = (false, false, false, false);
        // Fragment klaar: meteen spelen.
        if let Some(rx) = &r.loading
            && let Some(clip) = super::answer(rx, || None)
        {
            r.loading = None;
            if let (Some(buf), Some(a)) = (clip, &self.game.audio) {
                let frames = buf.len() / 2;
                let mut o = crate::audio::engine::PlayOpts::one_shot(SLOT_NONE, 0, frames, GROUP_LISTEN);
                o.choke = Some(GROUP_LISTEN);
                a.play_buffer(buf, o);
                r.playing = true;
            }
        }
        if r.loading.is_some() {
            ctx.request_repaint_after(std::time::Duration::from_millis(50));
        }
        let unnamed_left = self.library.tracks.iter().filter(|t| t.unnamed() && t.path != r.path).count();
        let can_listen = self.game.audio.is_some();
        let resp = theme::modal(ctx, "padplay_rename").show(ctx, |ui| {
            ui.set_width(420.0);
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.label(theme::strong("Naam aanpassen"));
                    let file = r.path.file_name().map(|f| f.to_string_lossy().to_string()).unwrap_or_default();
                    ui.label(theme::small_label(fit(ui, &file, &FontId::proportional(12.5), 240.0))).on_hover_text(r.path.to_string_lossy());
                });
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let (ic, txt) = if r.loading.is_some() {
                        (icon::SYNC, "Laden…")
                    } else if r.playing {
                        (icon::STOP, "Stop")
                    } else {
                        (icon::PLAY, "Luisteren")
                    };
                    ui.add_enabled_ui(can_listen && r.loading.is_none(), |ui| {
                        if theme::button(ui, ic, txt).on_hover_text("40 seconden uit het midden van het liedje").clicked() {
                            listen = true;
                        }
                    });
                });
            });
            ui.add_space(10.0);
            ui.label(theme::overline("Titel"));
            let t = ui.add(egui::TextEdit::singleline(&mut r.title).hint_text("Titel van het liedje").desired_width(f32::INFINITY));
            if r.focus {
                t.request_focus();
                r.focus = false;
            }
            ui.add_space(6.0);
            ui.label(theme::overline("Artiest"));
            ui.add(egui::TextEdit::singleline(&mut r.artist).hint_text("Artiest").desired_width(f32::INFINITY));
            ui.add_space(6.0);
            ui.label(theme::small_label("Alleen in PadPlay: het bestand en je muziekserver blijven zoals ze zijn."));
            ui.add_space(12.0);
            let ok = !r.title.trim().is_empty();
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.add_enabled_ui(ok, |ui| {
                    if theme::primary_button(ui, icon::CHECK, "Opslaan").clicked() {
                        save = true;
                    }
                    if unnamed_left > 0 && theme::button(ui, icon::NEXT, "Opslaan en volgende zonder naam").clicked() {
                        save = true;
                        next = true;
                    }
                });
                if theme::button(ui, icon::CLOSE, "Annuleren").clicked() {
                    cancel = true;
                }
            });
            if ok && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                save = true;
            }
        });
        if listen {
            self.player_pause();
            let playing = self.rename.as_ref().is_some_and(|r| r.playing);
            if playing {
                self.stop_listening();
                if let Some(r) = &mut self.rename {
                    r.playing = false;
                }
            } else if let (Some(r), Some(a)) = (&mut self.rename, &self.game.audio) {
                r.loading = Some(load_listen_clip(r.path.clone(), a.sample_rate));
            }
        }
        if save || cancel || resp.should_close() {
            self.stop_listening();
        }
        if save && let Some(r) = self.rename.take() {
            let mut own = crate::song::library::OwnNames::load();
            own.set(&r.path, &r.title, &r.artist);
            own.save();
            if let Some(t) = self.library.tracks.iter_mut().find(|t| t.path == r.path) {
                own.apply(t);
            }
            if let Some(s) = &mut self.game.song
                && s.track.path == r.path
            {
                own.apply(&mut s.track);
            }
            self.library.save();
            self.filter_dirty = true;
            self.toast_good(format!("Naam bewaard: {}", r.title.trim()));
            if next && let Some(i) = self.library.tracks.iter().position(|t| t.unnamed() && t.path != r.path) {
                self.selected = Some(i);
                // Het volgende liedje meteen laten horen, zodat je weet welk het is.
                self.open_rename_with(i, true);
            }
        } else if cancel || resp.should_close() {
            self.rename = None;
        }
    }

    fn empty_library(&mut self, ui: &mut egui::Ui) {
        if self.scan_job.is_some() {
            ui.add_space(ui.available_height() * 0.3);
            ui.vertical_centered(|ui| {
                ui.add(egui::Spinner::new().size(22.0).color(theme::MUTED()));
                ui.add_space(8.0);
                ui.label(theme::dim("Je muziek wordt gezocht…"));
            });
            return;
        }
        theme::empty_state(ui, icon::MUSIC, "Voeg je muziek toe", "Sleep liedjes of een map in dit venster, of kies hieronder je muziekmap.");
        ui.add_space(16.0);
        ui.vertical_centered(|ui| {
            if theme::primary_button(ui, icon::FOLDER, "Muziekmap kiezen").clicked()
                && let Some(dir) = super::dialog::folder("Kies een map om te volgen", None)
            {
                self.link_folder(dir);
            }
            ui.add_space(10.0);
            ui.label(theme::small_label("mp3 · flac · wav · ogg · m4a · aiff"));
        });
    }
}

/// Hoesje voor een liedje zonder afbeelding: een rustig vlak in een kleur die bij de titel hoort, met de
/// eerste letter. Zo blijft het raster herkenbaar en niet saai grijs.
pub(super) fn placeholder(p: &egui::Painter, r: Rect, title: &str) {
    let h = title.bytes().fold(2166136261u32, |h, b| (h ^ u32::from(b)).wrapping_mul(16777619));
    let fill: Color32 = egui::ecolor::Hsva::new((h % 360) as f32 / 360.0, 0.45, 0.3, 1.0).into();
    p.rect_filled(r, CornerRadius::same((r.width() * 0.04).clamp(3.0, 6.0) as u8), fill);
    let letter: String = title.chars().find(|c| c.is_alphanumeric()).map(|c| c.to_uppercase().collect()).unwrap_or_else(|| "♪".into());
    p.text(r.center(), Align2::CENTER_CENTER, letter, FontId::new(r.width() * 0.34, theme::semibold()), Color32::from_white_alpha(150));
}

/// Tekst inkorten met … zodat hij binnen `max_w` pixels past.
pub fn fit(ui: &egui::Ui, s: &str, font: &FontId, max_w: f32) -> String {
    let width = |t: &str| ui.painter().layout_no_wrap(t.to_string(), font.clone(), Color32::WHITE).size().x;
    if width(s) <= max_w {
        return s.to_string();
    }
    let chars: Vec<char> = s.chars().collect();
    let (mut lo, mut hi) = (0usize, chars.len());
    while lo < hi {
        let mid = (lo + hi).div_ceil(2);
        let t: String = chars[..mid].iter().collect::<String>() + "…";
        if width(&t) <= max_w { lo = mid } else { hi = mid - 1 }
    }
    chars[..lo].iter().collect::<String>() + "…"
}
