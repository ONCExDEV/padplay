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

/// Wat je met een liedje doet (uit het raster, de lijst, het menu of het startscherm).
pub(super) enum Act {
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
        ui.add_space(12.0);
        if self.filtered.is_empty() {
            let (heading, text) = match self.cfg.library_filter {
                _ if !self.search.is_empty() => nothing_found(),
                _ if self.playlist.is_some() => {
                    (t!("Deze lijst is nog leeg", "This playlist is empty"), t!("Sleep er liedjes naartoe, of klik met rechts op een liedje.", "Drag songs onto it, or right-click a song."))
                }
                LibraryFilter::Favorites => (t!("Nog geen favorieten", "No favourites yet"), t!("Wijs een hoesje aan en klik op het hartje.", "Point at a song and click the heart.")),
                LibraryFilter::Recent => (t!("Nog niets gespeeld", "Nothing played yet"), t!("Wat je speelt, verschijnt hier.", "Songs you play show up here.")),
                LibraryFilter::Unnamed => (t!("Alles heeft een naam", "Every song has a name"), ""),
                LibraryFilter::All | LibraryFilter::Edited => nothing_found(),
            };
            theme::empty_hint(ui, icon::MUSIC, heading, text);
            return;
        }
        let act = if self.cfg.library_grid { self.library_grid(ui) } else { self.library_list(ui) };
        if let Some((idx, a)) = act {
            self.library_act(idx, a);
        }
        let typing = theme::typing(ui.ctx()) || self.rename.is_some();
        if !typing && ui.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::A)) {
            self.marked = self.shown_paths().into_iter().collect();
        }
        if !typing
            && ui.input(|i| i.key_pressed(egui::Key::Enter))
            && let Some(i) = self.selected.filter(|i| self.filtered.contains(i))
        {
            self.library_act(i, Act::Play);
        }
    }

    /// Kop: boven zoeken, sorteren en de weergave; daaronder welke lijst je ziet, met afspelen. Heb je
    /// liedjes gekozen, dan staat daar wat je ermee kunt.
    fn library_header(&mut self, ui: &mut egui::Ui) {
        let (mut left, mut right) = bar(ui);
        self.library_menu(&mut right);
        let mut grid = self.cfg.library_grid;
        theme::view_switch(&mut right, &mut grid);
        self.cfg.library_grid = grid;
        let sorted = !self.own_order();
        let sort_w = menu_width(&left, LibrarySort::ALL.map(LibrarySort::name));
        let room = right.min_rect().left() - left.min_rect().left() - if sorted { sort_w + 24.0 } else { 16.0 };
        if search(&mut left, room, &mut self.search, t!("Zoek titel of artiest", "Search title or artist")) {
            self.filter_dirty = true;
        }
        if sorted {
            let mut sort = self.cfg.library_sort;
            theme::dropdown(&mut left, "lib_sort", sort.name(), sort_w, |ui| {
                for s in LibrarySort::ALL {
                    ui.selectable_value(&mut sort, s, s.name());
                }
            });
            if sort != self.cfg.library_sort {
                self.cfg.library_sort = sort;
                self.filter_dirty = true;
            }
        }
        // Zoeken of anders sorteren haalt de keuze weg; de regel hieronder moet dat meteen weten.
        self.refresh_filter();
        ui.add_space(8.0);
        let (left, mut right) = bar(ui);
        let shown = if self.marked.is_empty() { 0 } else { self.filtered.iter().filter(|i| self.marked.contains(&self.library.tracks[**i].path)).count() };
        if shown > 0 {
            let what = tf!("{shown} gekozen", "{shown} selected");
            self.selection_buttons(&mut right);
            list_name(&left, &right, &what, "");
            return;
        }
        if !self.filtered.is_empty() {
            let tip = t!("Deze lijst in willekeurige volgorde", "Play this list in random order");
            if theme::button(&mut right, super::player::SHUFFLE, t!("Willekeurig", "Shuffle")).on_hover_text(tip).clicked() {
                let list = self.shown_paths();
                self.player_shuffle_all(list);
            }
            if theme::button(&mut right, icon::PLAY, t!("Afspelen", "Play")).on_hover_text(t!("Deze lijst vanaf het begin", "Play this list from the start")).clicked() {
                let list = self.shown_paths();
                if let Some(first) = list.first().cloned() {
                    self.player_play_from(&first, list);
                }
            }
        }
        let name = match (self.playlist.and_then(|id| self.cfg.playlist(id)), self.cfg.library_filter) {
            (Some(p), _) => p.name.as_str(),
            (None, LibraryFilter::Edited) => LibraryFilter::All.name(),
            (None, f) => f.name(),
        };
        list_name(&left, &right, name, &songs(self.filtered.len()));
    }

    /// Wat je met de gekozen liedjes kunt doen (van rechts naar links).
    fn selection_buttons(&mut self, ui: &mut egui::Ui) {
        // Welke van de gekozen liedjes maakt niet uit: een handeling geldt voor allemaal.
        let Some(idx) = self.filtered.iter().copied().find(|i| self.library.tracks.get(*i).is_some_and(|t| self.marked.contains(&t.path))) else { return };
        let mut act = None;
        if theme::icon_button_sized(ui, icon::CLOSE, t!("Klaar (Esc)", "Done (Esc)"), theme::CONTROL_H, false).clicked() || !theme::typing(ui.ctx()) && ui.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.marked.clear();
            return;
        }
        let compact = ui.available_width() < 560.0;
        let label = |s: &'static str| if compact { "" } else { s };
        if theme::button(ui, icon::HEART, label(t!("Favoriet", "Favourite"))).on_hover_text(t!("Bij favorieten zetten of eruit halen", "Add to or remove from favourites")).clicked() {
            act = Some(Act::Favorite);
        }
        let b = theme::button(ui, icon::LIST, label(t!("Aan lijst toevoegen", "Add to playlist"))).on_hover_text(t!("Aan lijst toevoegen", "Add to playlist"));
        egui::Popup::menu(&b).show(|ui| act = self.lists_menu(ui).or(act.take()));
        if theme::button(ui, icon::NEXT, label(t!("Hierna spelen", "Play next"))).on_hover_text(t!("Meteen na dit liedje", "Right after the current song")).clicked() {
            act = Some(Act::Next);
        }
        if theme::button(ui, icon::PLAY, t!("Afspelen", "Play")).clicked() {
            let list: Vec<PathBuf> = self.shown_paths().into_iter().filter(|p| self.marked.contains(p)).collect();
            if let Some(first) = list.first().cloned() {
                self.player_play_from(&first, list);
            }
        }
        if let Some(a) = act {
            self.library_act(idx, a);
        }
    }

    /// Menu met je afspeellijsten, om liedjes aan toe te voegen.
    fn lists_menu(&self, ui: &mut egui::Ui) -> Option<Act> {
        let mut out = None;
        ui.set_min_width(180.0);
        for p in &self.cfg.playlists {
            if ui.button(theme::icon_text(icon::LIST, &p.name)).clicked() {
                out = Some(Act::AddTo(Some(p.id)));
            }
        }
        if ui.button(theme::icon_text(icon::ADD, t!("Nieuwe lijst", "New playlist"))).clicked() {
            out = Some(Act::AddTo(None));
        }
        if out.is_some() {
            ui.close();
        }
        out
    }

    /// Het menu "…": alles over je muziekmap.
    fn library_menu(&mut self, ui: &mut egui::Ui) {
        let (mut folder, mut files, mut lists) = (false, false, false);
        let b = theme::icon_button_sized(ui, icon::MORE, t!("Muziekmap en meer", "Music folder and more"), theme::CONTROL_H, false);
        egui::Popup::menu(&b).show(|ui| {
            ui.set_min_width(230.0);
            match self.library.folder().map(|f| f.to_path_buf()) {
                Some(f) => {
                    let name = f.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
                    ui.label(theme::overline(t!("Muziekmap", "Music folder")));
                    ui.label(theme::small_label(name)).on_hover_text(f.to_string_lossy());
                    ui.add_space(4.0);
                    folder = ui.button(theme::icon_text(icon::FOLDER, t!("Andere map kiezen", "Choose another folder"))).clicked();
                    ui.add_enabled_ui(self.scan_job.is_none(), |ui| {
                        if ui.button(theme::icon_text(icon::SYNC, t!("Opnieuw scannen", "Scan again"))).clicked() {
                            self.start_scan();
                        }
                    });
                    if ui
                        .button(theme::icon_text(icon::CLOSE, t!("Map ontkoppelen", "Unlink folder")))
                        .on_hover_text(t!("De bibliotheek wordt leeg; je bestanden blijven staan", "Your music list becomes empty; your files stay where they are"))
                        .clicked()
                    {
                        self.library.folders.clear();
                        self.library.tracks.clear();
                        self.filter_dirty = true;
                        self.library.save();
                        self.start_scan();
                    }
                }
                None => folder = ui.button(theme::icon_text(icon::FOLDER, t!("Muziekmap kiezen", "Choose music folder"))).clicked(),
            }
            ui.separator();
            files = ui.button(theme::icon_text(icon::ADD, t!("Losse liedjes toevoegen", "Add single songs"))).clicked();
            lists = ui.button(theme::icon_text(icon::IMPORT, t!("Afspeellijst openen (M3U)", "Open playlist (M3U)"))).clicked();
            match &self.analyze_job {
                Some(job) => {
                    if ui.button(theme::icon_text(icon::STOP, t!("Analyse stoppen", "Stop analysing"))).clicked() {
                        job.cancel.store(true, Ordering::Relaxed);
                    }
                }
                None => {
                    if ui
                        .button(theme::icon_text(icon::BOLT, t!("Alles vooraf analyseren", "Analyse everything now")))
                        .on_hover_text(t!(
                            "Tempo en indeling van alle liedjes alvast berekenen; dan opent de Studio sneller",
                            "Work out the tempo and layout of every song in advance, so the Studio opens faster"
                        ))
                        .clicked()
                    {
                        self.start_analyze_all();
                    }
                }
            }
        });
        if folder && let Some(dir) = super::dialog::folder(t!("Kies je muziekmap", "Choose your music folder"), None) {
            self.link_folder(dir);
        }
        if lists && let Some(f) = super::dialog::open(t!("Afspeellijst openen", "Open playlist"), &[(t!("Afspeellijst", "Playlist"), &["m3u", "m3u8"])]) {
            self.import_playlist(&f);
        }
        if files && let Some(files) = super::dialog::open_many(t!("Liedjes kiezen", "Choose songs"), &[(t!("Muziek", "Music"), &crate::audio::decode::AUDIO_EXTENSIONS)]) {
            self.add_loose_files(files);
        }
    }

    /// Is dit liedje gekozen? Kiezen hoort bij het scherm Muziek; op Start telt het niet.
    fn is_marked(&self, path: &PathBuf) -> bool {
        self.tab == Tab::Library && self.marked.contains(path)
    }

    pub(super) fn library_act(&mut self, idx: usize, a: Act) {
        let Some(path) = self.library.tracks.get(idx).map(|t| t.path.clone()) else { return };
        self.selected = Some(idx);
        // Meerdere liedjes gekozen? Dan geldt het voor allemaal (als dit er een van is).
        let all: Vec<PathBuf> = if self.is_marked(&path) { self.shown_paths().into_iter().filter(|p| self.marked.contains(p)).collect() } else { vec![path.clone()] };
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
                let id = self.cfg.add_playlist(t!("Nieuwe lijst", "New playlist"), all);
                // De naam typ je in de lijst links; vanaf een ander scherm gaan we daar eerst heen.
                if self.tab != Tab::Library {
                    self.tab = Tab::Library;
                    self.playlist = Some(id);
                    self.filter_dirty = true;
                }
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
            Err(e) => return self.toast_bad(tf!("De lijst kon niet gelezen worden: {e}", "This playlist can't be read: {e}")),
        };
        let files = crate::song::m3u::read(&bytes, file.parent().unwrap_or(std::path::Path::new("")));
        let (tracks, missing) = crate::song::m3u::find(&files, &self.library.tracks);
        if tracks.is_empty() {
            return self.toast_bad(t!("Geen van deze liedjes staat in je bibliotheek", "None of these songs are in your music"));
        }
        let n = tracks.len();
        let name = file.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| t!("Nieuwe lijst", "New playlist").into());
        let id = self.cfg.add_playlist(&name, tracks);
        self.tab = Tab::Library;
        self.playlist = Some(id);
        self.filter_dirty = true;
        let rest = if missing > 0 { tf!(" · {missing} niet gevonden", " · {missing} not found") } else { String::new() };
        self.toast_good(tf!("'{name}' toegevoegd · {}{rest}", "'{name}' added · {}{rest}", songs(n)));
    }

    /// Een afspeellijst bewaren voor een ander programma.
    pub(super) fn export_playlist(&mut self, id: u32) {
        let Some(p) = self.cfg.playlist(id) else { return };
        let tracks: Vec<&crate::song::Track> = p.tracks.iter().filter_map(|t| self.library.find(t)).map(|i| &self.library.tracks[i]).collect();
        if tracks.is_empty() {
            return self.toast_info(t!("Deze lijst is nog leeg", "This playlist is empty"));
        }
        let Some(to) = super::dialog::save(t!("Afspeellijst bewaren", "Export playlist"), &format!("{}.m3u8", super::safe_file_name(&p.name)), &[("M3U", "m3u8")]) else { return };
        let text = crate::song::m3u::write(&tracks, to.parent().unwrap_or(std::path::Path::new("")));
        match std::fs::write(&to, text) {
            Ok(()) => self.toast_good(t!("Afspeellijst bewaard", "Playlist exported")),
            Err(e) => self.toast_bad(tf!("Bewaren mislukt: {e}", "Couldn't save: {e}")),
        }
    }

    /// Liedjes achteraan in een afspeellijst zetten.
    pub(super) fn add_to_list(&mut self, id: u32, paths: &[PathBuf]) {
        let n = paths.iter().filter(|p| self.cfg.add_to_playlist(id, p)).count();
        let name = self.cfg.playlist(id).map(|p| p.name.clone()).unwrap_or_default();
        match n {
            0 => self.toast_info(tf!("Staat al in '{name}'", "Already in '{name}'")),
            1 => self.toast_good(tf!("Toegevoegd aan '{name}'", "Added to '{name}'")),
            n => self.toast_good(tf!("{n} liedjes toegevoegd aan '{name}'", "{n} songs added to '{name}'")),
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
        let many = self.marked.len() > 1 && self.is_marked(path);
        if many {
            ui.label(theme::overline(&songs(self.marked.len())));
        } else {
            let on = self.player.is_current(path) && self.player.playing();
            item(ui, if on { icon::PAUSE } else { icon::PLAY }, if on { t!("Pauze", "Pause") } else { t!("Afspelen", "Play") }, Act::Play);
            item(ui, icon::STUDIO, t!("Openen in Studio", "Open in Studio"), Act::Open(Tab::Studio));
            item(ui, icon::STAGE, t!("Op het Podium", "On stage"), Act::Open(Tab::Stage));
            if self.cfg.play_tab {
                item(ui, icon::GAME, t!("Openen in Spelen", "Open in Play"), Act::Open(Tab::Play));
            }
            ui.separator();
        }
        item(ui, icon::NEXT, t!("Hierna spelen", "Play next"), Act::Next);
        item(ui, icon::LIST, t!("In de wachtrij", "Add to queue"), Act::Queue);
        let fav = self.cfg.favorites.contains(path);
        let text = if fav { t!("Uit favorieten", "Remove from favourites") } else { t!("Aan favorieten toevoegen", "Add to favourites") };
        item(ui, if fav { icon::HEART_FILL } else { icon::HEART }, text, Act::Favorite);
        if self.playlist.is_some() && self.tab == Tab::Library {
            item(ui, icon::CLOSE, t!("Uit deze lijst halen", "Remove from this playlist"), Act::RemoveFromList);
        }
        if !many {
            item(ui, icon::EDIT, t!("Naam aanpassen", "Edit name"), Act::Rename);
        }
        ui.menu_button(theme::icon_text(icon::LIST, t!("Aan lijst toevoegen", "Add to playlist")), |ui| self.lists_menu(ui)).inner.flatten().or(out)
    }

    /// Wat er meegaat als je een liedje sleept.
    fn dragged_tracks(&self, path: &PathBuf) -> Dragged {
        Dragged::Tracks(if self.is_marked(path) { self.marked.iter().cloned().collect() } else { vec![path.clone()] })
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
            let (r, _) = ui.allocate_exact_size(egui::vec2(width, 26.0), Sense::hover());
            ui.painter().line_segment([r.left_bottom(), r.right_bottom()], egui::Stroke::new(1.0, theme::BORDER()));
            // Klikken op een kop sorteert daarop.
            let f = FontId::new(11.5, theme::semibold());
            let heads = [(title_x, LibrarySort::Title), (bpm_x, LibrarySort::Bpm), (dur_x, LibrarySort::Duration)];
            for (x, s) in heads {
                let on = !self.own_order() && self.cfg.library_sort == s;
                let g = ui.painter().layout_no_wrap(s.name().to_string(), f.clone(), theme::FAINT());
                let at = Rect::from_min_size(pos2(r.left() + x, r.top()), Vec2::new(g.size().x + 18.0, r.height() - 4.0));
                let head = ui.interact(at.expand2(Vec2::new(6.0, 0.0)), ui.scope_id().with(("lib_head", s.name())), if self.own_order() { Sense::hover() } else { Sense::click() });
                let col = if on || head.hovered() && !self.own_order() { theme::TEXT() } else { theme::MUTED() };
                ui.painter().text(pos2(at.left(), at.center().y), Align2::LEFT_CENTER, s.name(), f.clone(), col);
                if on {
                    ui.painter().text(pos2(at.left() + g.size().x + 10.0, at.center().y), Align2::CENTER_CENTER, icon::CHEVRON_DOWN, FontId::proportional(8.0), col);
                }
                if head.clicked() && !on {
                    self.cfg.library_sort = s;
                    self.filter_dirty = true;
                }
            }
        }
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
                    self.paint_art(ui, cr, &t.path, &t.title);
                    if resp.hovered() || playing {
                        ui.painter().rect_filled(cr, CornerRadius::same(4), Color32::from_black_alpha(120));
                        theme::paint_play(ui.painter(), cr.center(), 7.0, playing, Color32::WHITE);
                    }
                }
                let tw = bpm_x - title_x - 20.0;
                let tf = FontId::new(14.0, theme::semibold());
                let af = FontId::proportional(12.5);
                let title = fit(ui, &t.title, &tf, tw);
                let artist = fit(ui, artist_of(&t), &af, tw);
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

    /// Het hoesje van een liedje, of een vlak met de eerste letter als het er geen heeft.
    pub(super) fn paint_art(&mut self, ui: &egui::Ui, r: Rect, path: &std::path::Path, title: &str) {
        let tex = if self.cfg.show_covers { self.covers.get(ui.ctx(), path) } else { None };
        match tex.as_ref() {
            Some(_) => theme::paint_cover(ui.painter(), r, tex.as_ref(), theme::FAINT()),
            None => placeholder(ui.painter(), r, title),
        }
        // Een dun randje, zodat een wit hoesje op een lichte achtergrond een vorm houdt.
        ui.painter().rect_stroke(r, CornerRadius::same((r.width() * 0.04).clamp(3.0, 6.0) as u8), egui::Stroke::new(1.0, theme::TEXT().gamma_multiply(0.1)), egui::StrokeKind::Inside);
    }

    /// Wordt dit liedje nu ingelezen om een cover te openen?
    pub(super) fn opening(&self, path: &std::path::Path) -> bool {
        self.pending_profile.as_ref().is_some_and(|p| p.0 == path) && self.load_job.is_some()
    }

    /// Hoesjesraster. Alleen de zichtbare rijen worden getekend.
    fn library_grid(&mut self, ui: &mut egui::Ui) -> Option<(usize, Act)> {
        let mut act: Option<(usize, Act)> = None;
        let w = ui.available_width() - 4.0;
        let g = Tiles::fit(w, 148.0, 220.0);
        let row_h = g.size + TILE_TEXT + 18.0;
        let rows = self.filtered.len().div_ceil(g.cols);
        let mut area = egui::ScrollArea::vertical().id_salt("lib_grid").auto_shrink([false, false]);
        ui.spacing_mut().item_spacing = Vec2::ZERO;
        if let Some(k) = self.scroll_to.take().and_then(|i| self.filtered.iter().position(|x| *x == i)) {
            area = area.vertical_scroll_offset(((k / g.cols) as f32 * row_h - (ui.available_height() - row_h) / 2.0).max(0.0));
        }
        area.show_rows(ui, row_h, rows, |ui, range| {
            for row in range {
                let (row_rect, _) = ui.allocate_exact_size(Vec2::new(w, row_h), Sense::hover());
                for col in 0..g.cols {
                    let k = row * g.cols + col;
                    let Some(&idx) = self.filtered.get(k) else { break };
                    let (clicked, a) = self.track_tile(ui, g.cell(row_rect.min, col, TILE_TEXT), idx, self.selected == Some(idx));
                    if clicked {
                        let m = ui.input(|i| i.modifiers);
                        self.library_click(k, idx, m);
                    }
                    act = a.map(|a| (idx, a)).or(act.take());
                }
            }
        });
        act
    }

    /// Eén hoesje met titel en artiest. Bij aanwijzen verschijnen afspelen, het hartje en de duur.
    /// Geeft of er (naast de knoppen) op geklikt is, en wat er met het liedje moet gebeuren.
    pub(super) fn track_tile(&mut self, ui: &mut egui::Ui, cell: Rect, idx: usize, chosen: bool) -> (bool, Option<Act>) {
        let Some(t) = self.library.tracks.get(idx).cloned() else { return (false, None) };
        let art = Rect::from_min_size(cell.min, Vec2::splat(cell.width()));
        let resp = ui.interact(cell, ui.scope_id().with(("lib_tile", idx)), Sense::click_and_drag());
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, t.display()));
        let hovered = resp.hovered();
        let lift = ui.ctx().animate_bool_with_time(resp.id.with("h"), hovered, 0.12);
        let current = self.player.is_current(&t.path);
        let playing = current && self.player.playing();
        let marked = self.is_marked(&t.path);
        let fav = self.cfg.favorites.contains(&t.path);
        let round = CornerRadius::same(6);
        self.paint_art(ui, art, &t.path, &t.title);
        let p = ui.painter();
        if chosen || playing || marked {
            p.rect_stroke(art, round, egui::Stroke::new(2.0, if playing || marked { theme::ACCENT() } else { theme::BORDER_STRONG() }), egui::StrokeKind::Outside);
        }
        if lift > 0.01 {
            p.rect_filled(art, round, Color32::from_black_alpha((120.0 * lift) as u8));
            if t.duration > 0.0 {
                p.text(art.left_bottom() + Vec2::new(12.0, -26.0), Align2::LEFT_CENTER, fmt_time(t.duration), FontId::new(12.0, theme::semibold()), Color32::WHITE.gamma_multiply(lift));
            }
        }
        // Afspeelknop rechtsonder (blijft staan zolang dit liedje speelt), hartje rechtsboven.
        let show = if playing { 1.0 } else { lift };
        let play_r = Rect::from_center_size(art.right_bottom() - Vec2::new(26.0, 26.0) + Vec2::new(0.0, 6.0 * (1.0 - show)), Vec2::splat(38.0));
        let over = |q: Rect| resp.hover_pos().is_some_and(|pp| q.contains(pp));
        if show > 0.01 {
            paint_round_play(p, play_r, show, playing, over(play_r));
        }
        let heart_r = paint_heart(p, art, fav, lift, &resp);
        if marked {
            paint_check(p, art);
        }
        if self.opening(&t.path) {
            paint_opening(ui, art);
        }
        let (tf, af) = (FontId::new(13.0, theme::semibold()), FontId::proportional(12.0));
        let (title, artist) = (fit(ui, &t.title, &tf, art.width()), fit(ui, artist_of(&t), &af, art.width()));
        let p = ui.painter();
        p.text(pos2(art.left(), art.bottom() + 16.0), Align2::LEFT_CENTER, title, tf, if current { theme::ACCENT() } else { theme::TEXT() });
        p.text(pos2(art.left(), art.bottom() + 34.0), Align2::LEFT_CENTER, artist, af, theme::MUTED());
        if hovered {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        let mut act = None;
        let mut clicked = false;
        if resp.clicked() && over(heart_r) {
            act = Some(Act::Favorite);
        } else if resp.double_clicked() || resp.clicked() && over(play_r) {
            act = Some(Act::Play);
        } else {
            clicked = resp.clicked();
        }
        if resp.drag_started() {
            resp.dnd_set_drag_payload(self.dragged_tracks(&t.path));
        }
        resp.context_menu(|ui| act = self.track_menu(ui, &t.path).or(act.take()));
        (clicked, act)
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
            self.toast_info(t!("Zet het liedje in je muziekmap, dan verschijnt het vanzelf", "Put the song in your music folder and it shows up by itself"));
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
            t!(
                "Muziekmap gekoppeld · namen komen uit de database ernaast · nieuwe liedjes verschijnen vanzelf",
                "Music folder linked · names come from the database next to it · new songs show up by themselves"
            )
        } else {
            t!("Muziekmap gekoppeld · nieuwe en verwijderde liedjes verschijnen vanzelf", "Music folder linked · new and removed songs are followed by themselves")
        });
        self.filter_dirty = true;
        self.start_scan();
    }

    fn open_rename(&mut self, idx: usize) {
        self.open_rename_with(idx, false);
    }

    fn open_rename_with(&mut self, idx: usize, listen: bool) {
        let Some(t) = self.library.tracks.get(idx) else { return };
        let title = if t.unnamed() && t.nameless_code().is_some() { String::new() } else { t.title.clone() };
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
    pub(super) fn rename_window(&mut self, ctx: &egui::Context) {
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
                    ui.label(theme::strong(t!("Naam aanpassen", "Edit name")));
                    let file = r.path.file_name().map(|f| f.to_string_lossy().to_string()).unwrap_or_default();
                    ui.label(theme::small_label(fit(ui, &file, &FontId::proportional(12.5), 240.0))).on_hover_text(r.path.to_string_lossy());
                });
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let (ic, txt) = if r.loading.is_some() {
                        (icon::SYNC, t!("Laden…", "Loading…"))
                    } else if r.playing {
                        (icon::STOP, "Stop")
                    } else {
                        (icon::PLAY, t!("Luisteren", "Listen"))
                    };
                    ui.add_enabled_ui(can_listen && r.loading.is_none(), |ui| {
                        if theme::button(ui, ic, txt).on_hover_text(t!("40 seconden uit het midden van het liedje", "40 seconds from the middle of the song")).clicked() {
                            listen = true;
                        }
                    });
                });
            });
            ui.add_space(10.0);
            ui.label(theme::overline(t!("Titel", "Title")));
            let t = ui.add(egui::TextEdit::singleline(&mut r.title).hint_text(t!("Titel van het liedje", "Song title")).desired_width(f32::INFINITY));
            if r.focus {
                t.request_focus();
                r.focus = false;
            }
            ui.add_space(6.0);
            ui.label(theme::overline(t!("Artiest", "Artist")));
            ui.add(egui::TextEdit::singleline(&mut r.artist).hint_text(t!("Artiest", "Artist")).desired_width(f32::INFINITY));
            ui.add_space(6.0);
            ui.label(theme::small_label(t!("Alleen in PadPlay: het bestand en je muziekserver blijven zoals ze zijn.", "Only in PadPlay: the file itself stays as it is.")));
            ui.add_space(12.0);
            let ok = !r.title.trim().is_empty();
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.add_enabled_ui(ok, |ui| {
                    if theme::primary_button(ui, icon::CHECK, t!("Opslaan", "Save")).clicked() {
                        save = true;
                    }
                    if unnamed_left > 0 && theme::button(ui, icon::NEXT, t!("Opslaan en volgende zonder naam", "Save and next unnamed song")).clicked() {
                        save = true;
                        next = true;
                    }
                });
                if theme::button(ui, icon::CLOSE, t!("Annuleren", "Cancel")).clicked() {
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
            self.toast_good(tf!("Naam bewaard: {}", "Name saved: {}", r.title.trim()));
            if next && let Some(i) = self.library.tracks.iter().position(|t| t.unnamed() && t.path != r.path) {
                self.selected = Some(i);
                // Het volgende liedje meteen laten horen, zodat je weet welk het is.
                self.open_rename_with(i, true);
            }
        } else if cancel || resp.should_close() {
            self.rename = None;
        }
    }

    /// Je muziekmap kiezen (opent een Windows-venster).
    pub(super) fn pick_music_folder(&mut self) {
        if let Some(dir) = super::dialog::folder(t!("Kies je muziekmap", "Choose your music folder"), None) {
            self.link_folder(dir);
        }
    }

    fn empty_library(&mut self, ui: &mut egui::Ui) {
        if self.scan_job.is_some() {
            ui.add_space(ui.available_height() * 0.3);
            ui.vertical_centered(|ui| {
                ui.add(egui::Spinner::new().size(22.0).color(theme::MUTED()));
                ui.add_space(8.0);
                ui.label(theme::dim(t!("Je muziek wordt gezocht…", "Looking for your music…")));
            });
            return;
        }
        theme::empty_state(
            ui,
            icon::MUSIC,
            t!("Voeg je muziek toe", "Add your music"),
            t!("Sleep liedjes of een map in dit venster, of kies je muziekmap.", "Drag songs or a folder into this window, or choose your music folder."),
        );
        ui.add_space(16.0);
        ui.vertical_centered(|ui| {
            if theme::primary_button(ui, icon::FOLDER, t!("Muziekmap kiezen", "Choose music folder")).clicked() {
                self.pick_music_folder();
            }
            ui.add_space(10.0);
            ui.label(theme::small_label("mp3 · flac · wav · ogg · m4a · aiff"));
        });
    }
}

/// "1 liedje", "12 liedjes".
pub(super) fn songs(n: usize) -> String {
    crate::i18n::count(n, t!("liedje", "song"), t!("liedjes", "songs"))
}

/// De artiest zoals hij getoond wordt.
pub(super) fn artist_of(t: &crate::song::Track) -> &str {
    if t.artist.is_empty() { t!("Onbekende artiest", "Unknown artist") } else { &t.artist }
}

pub(super) fn nothing_found() -> (&'static str, &'static str) {
    (t!("Niets gevonden", "Nothing found"), t!("Probeer een ander woord.", "Try another word."))
}

/// Eén regel van een kop, 32 hoog: links van links naar rechts, rechts van rechts naar links.
pub(super) fn bar(ui: &mut egui::Ui) -> (egui::Ui, egui::Ui) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), theme::CONTROL_H), Sense::hover());
    let mut side = |layout: egui::Layout, id: &str| {
        let mut s = ui.new_child(egui::UiBuilder::new().max_rect(rect).layout(layout).id_salt(id));
        s.spacing_mut().item_spacing.x = 8.0;
        s
    };
    (side(egui::Layout::left_to_right(egui::Align::Center), "bar_left"), side(egui::Layout::right_to_left(egui::Align::Center), "bar_right"))
}

/// Zoekveld links in een kop, zo breed als er plaats is; true = er is iets anders getypt.
pub(super) fn search(ui: &mut egui::Ui, room: f32, text: &mut String, hint: &str) -> bool {
    let size = Vec2::new(room.clamp(120.0, 320.0), theme::CONTROL_H);
    ui.allocate_ui_with_layout(size, egui::Layout::left_to_right(egui::Align::Center), |ui| theme::search_field(ui, text, hint)).inner.changed()
}

/// Naam van wat je ziet, met het aantal erachter; vult wat de knoppen rechts overlaten.
pub(super) fn list_name(left: &egui::Ui, right: &egui::Ui, name: &str, count: &str) {
    let r = left.max_rect();
    let room = right.min_rect().left().min(r.right()) - r.left() - 16.0;
    let (font, small) = (FontId::new(15.0, theme::semibold()), FontId::proportional(12.5));
    let p = left.painter();
    let count_w = p.layout_no_wrap(count.to_string(), small.clone(), theme::MUTED()).size().x + 10.0;
    let g = p.layout_no_wrap(fit(left, name, &font, (room - count_w).max(40.0)), font, theme::TEXT());
    let x = r.left() + g.size().x + 10.0;
    p.galley(pos2(r.left(), r.center().y - g.size().y / 2.0), g, theme::TEXT());
    p.text(pos2(x, r.center().y + 1.0), Align2::LEFT_CENTER, count, small, theme::MUTED());
}

/// Breedte van een keuzelijst waar elke keuze in past, in elke taal.
pub(super) fn menu_width<const N: usize>(ui: &egui::Ui, names: [&'static str; N]) -> f32 {
    let w = |n: &str| ui.painter().layout_no_wrap(n.to_string(), FontId::proportional(13.0), theme::TEXT()).size().x;
    names.into_iter().map(w).fold(0.0, f32::max).ceil() + 42.0
}

/// Hoogte van de twee regels onder een tegel.
pub(super) const TILE_TEXT: f32 = 44.0;

/// Tegels die precies de breedte vullen, met overal evenveel ruimte ertussen.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Tiles {
    pub cols: usize,
    pub size: f32,
    pub gap: f32,
}

impl Tiles {
    /// Zoveel tegels van minstens `min` als er in `w` passen; ze worden niet breder dan `max`.
    pub fn fit(w: f32, min: f32, max: f32) -> Self {
        let gap = 16.0;
        let cols = ((w + gap) / (min + gap)).floor().max(1.0);
        let size = ((w - gap * (cols - 1.0)) / cols).floor().clamp(1.0, max);
        // Wat door het afronden overblijft gaat naar de tussenruimte, zodat rechts ook aansluit.
        let gap = if cols > 1.0 && size < max { (w - cols * size) / (cols - 1.0) } else { gap };
        Self { cols: cols as usize, size, gap }
    }

    /// Vak van tegel `col`; twee punten ruimte rondom, zodat de rand om een gekozen tegel past.
    pub fn cell(&self, row: egui::Pos2, col: usize, text: f32) -> Rect {
        Rect::from_min_size(row + Vec2::new(col as f32 * (self.size + self.gap) + 2.0, 2.0), Vec2::new(self.size, self.size + text))
    }
}

/// Ronde afspeelknop op een hoesje. `show` (0..1) = hoe ver hij verschenen is.
pub(super) fn paint_round_play(p: &egui::Painter, r: Rect, show: f32, pause: bool, hot: bool) {
    let grow = if hot { 1.06 } else { 1.0 };
    p.circle_filled(r.center(), r.width() / 2.0 * (0.9 + 0.1 * show) * grow, theme::ACCENT().gamma_multiply(show));
    theme::paint_play(p, r.center(), 7.0, pause, theme::ON_ACCENT().gamma_multiply(show));
}

/// Hartje rechtsboven op een hoesje: altijd bij een favoriet, anders alleen bij aanwijzen. Geeft de plek.
pub(super) fn paint_heart(p: &egui::Painter, art: Rect, fav: bool, lift: f32, resp: &egui::Response) -> Rect {
    let r = Rect::from_center_size(art.right_top() + Vec2::new(-20.0, 20.0), Vec2::splat(28.0));
    if fav || lift > 0.01 {
        let a = if fav { 1.0 } else { lift };
        let over = resp.hover_pos().is_some_and(|q| r.contains(q));
        p.circle_filled(r.center(), 14.0, Color32::from_black_alpha((130.0 * a) as u8));
        p.text(
            r.center(),
            Align2::CENTER_CENTER,
            if fav { icon::HEART_FILL } else { icon::HEART },
            FontId::proportional(13.0),
            Color32::from_white_alpha(if fav || over { 255 } else { 200 }).gamma_multiply(a),
        );
    }
    r
}

/// Vinkje linksboven op een gekozen tegel.
pub(super) fn paint_check(p: &egui::Painter, art: Rect) {
    let c = art.left_top() + Vec2::new(20.0, 20.0);
    p.circle_filled(c, 11.0, theme::ACCENT());
    p.text(c, Align2::CENTER_CENTER, icon::CHECK, FontId::proportional(11.0), theme::ON_ACCENT());
}

/// Het liedje wordt ingelezen: donker, met een draaiend rondje.
pub(super) fn paint_opening(ui: &egui::Ui, art: Rect) {
    ui.painter().rect_filled(art, CornerRadius::same(6), Color32::from_black_alpha(150));
    egui::Spinner::new().color(Color32::WHITE).paint_at(ui, Rect::from_center_size(art.center(), Vec2::splat(28.0)));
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tiles_fill_the_width_without_a_half_one() {
        for w in [380.0, 640.0, 847.0, 1290.0, 2500.0] {
            let t = Tiles::fit(w, 148.0, 220.0);
            assert!(t.size >= 148.0 && t.size <= 220.0, "{w}: {t:?}");
            let used = t.cols as f32 * t.size + (t.cols as f32 - 1.0) * t.gap;
            assert!((used - w).abs() < 1.0 && t.gap >= 15.9, "{w}: {t:?}");
        }
        // Heel smal: één tegel, nooit nul.
        assert_eq!(Tiles::fit(100.0, 148.0, 220.0).cols, 1);
    }
}
