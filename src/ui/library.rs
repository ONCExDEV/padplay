//! Bibliotheek: mappen kiezen, zoeken, filteren (favorieten, recent, bewerkt), sorteren en kiezen.

use super::theme::{self, icon};
use super::{App, Tab};
use crate::config::{LibraryFilter, LibrarySort};
use crate::song::{Difficulty, map};
use crate::util::fmt_time;
use eframe::egui::{self, Align2, Color32, CornerRadius, FontId, Margin, RichText, Sense, Vec2};
use std::sync::atomic::Ordering;

/// Open venster "Naam aanpassen".
pub(super) struct Rename {
    path: std::path::PathBuf,
    title: String,
    artist: String,
    focus: bool,
    /// Fragment dat ingelezen wordt om te luisteren.
    loading: Option<crossbeam_channel::Receiver<Option<crate::audio::engine::SongBuffer>>>,
    playing: bool,
}

/// Geluidsgroep voor het luisterfragment bij "Naam aanpassen".
const GROUP_LISTEN: u8 = 90;
/// Zo lang speelt het fragment (s).
const LISTEN_SECS: f64 = 40.0;

/// Een fragment uit het midden van een liedje inlezen (op de achtergrond).
fn load_listen_clip(path: std::path::PathBuf, rate: u32) -> crossbeam_channel::Receiver<Option<crate::audio::engine::SongBuffer>> {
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

impl App {
    /// Zoekresultaat opnieuw berekenen (zoekterm, filter en sortering).
    pub(super) fn refresh_filter(&mut self) {
        if !self.filter_dirty {
            return;
        }
        self.filter_dirty = false;
        let tracks = &self.library.tracks;
        let mut v = self.library.search(&self.search);
        if let Some(f) = &self.folder_filter {
            v.retain(|&i| tracks[i].path.starts_with(f));
        }
        match self.cfg.library_filter {
            LibraryFilter::All => {}
            LibraryFilter::Favorites => v.retain(|&i| self.cfg.favorites.contains(&tracks[i].path)),
            LibraryFilter::Recent => {
                let pos = |i: usize| self.cfg.recent.iter().position(|p| *p == tracks[i].path);
                v.retain(|&i| pos(i).is_some());
                v.sort_by_key(|&i| pos(i));
                self.filtered = v;
                return;
            }
            LibraryFilter::Edited => v.retain(|&i| {
                let key = tracks[i].key();
                Difficulty::ALL.iter().any(|d| map::map_path(&key, *d).exists())
            }),
            LibraryFilter::Unnamed => v.retain(|&i| tracks[i].unnamed()),
        }
        let lower = |s: &str| s.to_lowercase();
        match self.cfg.library_sort {
            LibrarySort::Title => v.sort_by_cached_key(|&i| lower(&tracks[i].title)),
            LibrarySort::Artist => v.sort_by_cached_key(|&i| (lower(&tracks[i].artist), lower(&tracks[i].title))),
            LibrarySort::Bpm => v.sort_by(|&a, &b| tracks[a].bpm.unwrap_or(f32::MAX).total_cmp(&tracks[b].bpm.unwrap_or(f32::MAX))),
            LibrarySort::Duration => v.sort_by(|&a, &b| tracks[a].duration.total_cmp(&tracks[b].duration)),
            LibrarySort::Added => v.sort_by_key(|&i| std::cmp::Reverse(tracks[i].mtime)),
        }
        self.filtered = v;
    }

    pub(super) fn library_view(&mut self, ui: &mut egui::Ui) {
        self.rename_window(ui.ctx());
        self.refresh_filter();
        let total = self.library.tracks.len();
        let shown = self.filtered.len();
        let subtitle = if total == 0 {
            String::new()
        } else if shown == total {
            format!("{total} liedjes")
        } else {
            format!("{shown} van {total} liedjes")
        };
        let mut add_folder = false;
        let mut add_files = false;
        theme::page_header(ui, "Bibliotheek", &subtitle, |ui| {
            ui.menu_button(RichText::new(icon::SETTINGS).size(16.0), |ui| {
                ui.set_min_width(240.0);
                let scanning = self.scan_job.is_some();
                if ui.add_enabled(!scanning && !self.library.folders.is_empty(), egui::Button::new(theme::icon_text(icon::SYNC, "Opnieuw scannen"))).clicked() {
                    self.start_scan();
                    ui.close();
                }
                match &self.analyze_job {
                    Some(job) => {
                        if ui.button(theme::icon_text(icon::STOP, "Analyse stoppen")).clicked() {
                            job.cancel.store(true, Ordering::Relaxed);
                            ui.close();
                        }
                    }
                    None => {
                        if ui
                            .add_enabled(total > 0, egui::Button::new(theme::icon_text(icon::BOLT, "Alles vooraf analyseren")))
                            .on_hover_text("Bereken tempo en indeling van alle liedjes vooraf, zodat laden direct gaat.")
                            .clicked()
                        {
                            self.start_analyze_all();
                            ui.close();
                        }
                    }
                }
                ui.checkbox(&mut self.cfg.show_covers, "Hoesjes tonen");
                if let Some(f) = self.library.folder().map(|f| f.to_path_buf()) {
                    ui.add_space(8.0);
                    ui.label(theme::overline("Muziekmap"));
                    let mut unlink = false;
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(short_path(&f.to_string_lossy(), 34)).size(12.5).color(theme::MUTED())).on_hover_text(f.to_string_lossy());
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if theme::icon_button_sized(ui, icon::CLOSE, "Map ontkoppelen (de bibliotheek wordt leeg)", 22.0, false).clicked() {
                                unlink = true;
                            }
                        });
                    });
                    if ui.button(theme::icon_text(icon::FOLDER, "Andere map kiezen")).clicked() {
                        add_folder = true;
                        ui.close();
                    }
                    if unlink {
                        self.library.folders.clear();
                        self.library.tracks.clear();
                        self.filter_dirty = true;
                        self.library.save();
                        self.start_scan();
                        ui.close();
                    }
                }
            });
            match self.library.folder().map(|f| f.to_path_buf()) {
                Some(f) => {
                    let name = f.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| f.to_string_lossy().to_string());
                    if theme::button(ui, icon::FOLDER, &name)
                        .on_hover_text(format!(
                            "Je muziekmap: {}\nAlles wat erin staat, staat in de bibliotheek; wat eruit gaat, verdwijnt vanzelf.\nKlik om een andere map te kiezen.",
                            f.to_string_lossy()
                        ))
                        .clicked()
                    {
                        add_folder = true;
                    }
                }
                None => {
                    if theme::button(ui, icon::ADD, "Liedjes toevoegen").clicked() {
                        add_files = true;
                    }
                    if theme::primary_button(ui, icon::FOLDER, "Muziekmap kiezen")
                        .on_hover_text("Kies de map met je liedjes: precies wat erin staat, staat in de bibliotheek. Niets wordt gekopieerd.")
                        .clicked()
                    {
                        add_folder = true;
                    }
                }
            }
        });
        if add_folder && let Some(dir) = rfd::FileDialog::new().set_title("Kies je muziekmap").pick_folder() {
            self.link_folder(dir);
        }
        if add_files {
            let exts: Vec<&str> = crate::audio::decode::AUDIO_EXTENSIONS.to_vec();
            if let Some(files) = rfd::FileDialog::new().add_filter("Muziek", &exts).pick_files() {
                let mut first = None;
                for f in files {
                    if let Some(i) = self.library.add_file(&f) {
                        first.get_or_insert(i);
                    }
                }
                self.library.save();
                self.filter_dirty = true;
                if let Some(i) = first {
                    self.selected = Some(i);
                    self.load_track(i, false);
                    self.tab = Tab::Studio;
                }
            }
        }

        if self.library.tracks.is_empty() {
            self.empty_library(ui);
            return;
        }

        // Zoeken, filters en sortering.
        ui.horizontal(|ui| {
            egui::Frame::new().fill(theme::RAISED()).corner_radius(theme::PILL + 2).inner_margin(Margin::symmetric(14, 5)).show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(icon::SEARCH).color(theme::FAINT()));
                    let search = egui::TextEdit::singleline(&mut self.search).hint_text("Wat wil je spelen?").frame(egui::Frame::NONE).desired_width(260.0);
                    if ui.add(search).changed() {
                        self.filter_dirty = true;
                    }
                    if !self.search.is_empty() && theme::icon_button_sized(ui, icon::CLOSE, "Wissen", 22.0, false).clicked() {
                        self.search.clear();
                        self.filter_dirty = true;
                    }
                });
            });
            ui.add_space(8.0);
            let unnamed = self.library.tracks.iter().filter(|t| t.unnamed()).count();
            for f in LibraryFilter::ALL {
                let n = match f {
                    LibraryFilter::Favorites => format!("{} · {}", f.name(), self.cfg.favorites.len()),
                    // Alleen tonen als er liedjes zonder naam zijn.
                    LibraryFilter::Unnamed if unnamed == 0 && self.cfg.library_filter != f => continue,
                    LibraryFilter::Unnamed => format!("{} · {unnamed}", f.name()),
                    _ => f.name().to_string(),
                };
                if theme::pill(ui, &n, self.cfg.library_filter == f).clicked() {
                    self.cfg.library_filter = f;
                    self.filter_dirty = true;
                }
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let mut sort = self.cfg.library_sort;
                egui::ComboBox::from_id_salt("lib_sort").width(130.0).selected_text(theme::icon_text(icon::SORT, sort.name())).show_ui(ui, |ui| {
                    for s in LibrarySort::ALL {
                        ui.selectable_value(&mut sort, s, s.name());
                    }
                });
                if sort != self.cfg.library_sort {
                    self.cfg.library_sort = sort;
                    self.filter_dirty = true;
                }
            });
        });
        ui.add_space(12.0);
        self.refresh_filter();
        let shown = self.filtered.len();

        let row_h = 56.0;
        let width = ui.available_width();
        let covers = self.cfg.show_covers;
        let title_x = if covers { 64.0 } else { 16.0 };
        // Kolommen (fractie van de breedte) voor BPM, duur en beste score.
        let cols = [0.60, 0.70, 0.80];
        {
            let (r, _) = ui.allocate_exact_size(egui::vec2(width, 24.0), Sense::hover());
            let p = ui.painter();
            let f = FontId::new(11.0, theme::semibold());
            p.text(egui::pos2(r.left() + title_x, r.center().y), Align2::LEFT_CENTER, "TITEL", f.clone(), theme::FAINT());
            for (x, t) in cols.iter().zip(["BPM", "DUUR", "BESTE"]) {
                p.text(egui::pos2(r.left() + x * width, r.center().y), Align2::LEFT_CENTER, t, f.clone(), theme::FAINT());
            }
            p.line_segment([r.left_bottom(), r.right_bottom()], egui::Stroke::new(1.0, theme::BORDER()));
        }
        if shown == 0 {
            ui.add_space(30.0);
            ui.vertical_centered(|ui| {
                ui.label(theme::dim(match self.cfg.library_filter {
                    LibraryFilter::Favorites => "Nog geen favorieten. Klik op het hartje bij een liedje.",
                    LibraryFilter::Recent => "Nog niets gespeeld.",
                    LibraryFilter::Edited => "Nog geen liedjes zelf ingericht in de Studio.",
                    LibraryFilter::All => "Niets gevonden.",
                    LibraryFilter::Unnamed => "Alle liedjes hebben een naam.",
                }))
            });
            return;
        }
        let mut load: Option<(usize, Tab)> = None;
        let mut toggle_fav: Option<std::path::PathBuf> = None;
        let mut rename: Option<usize> = None;
        let current = self.current_path.clone();
        let ctx = ui.ctx().clone();
        egui::ScrollArea::vertical().auto_shrink([false, false]).show_rows(ui, row_h, shown, |ui, range| {
            ui.spacing_mut().item_spacing.y = 0.0;
            for row in range {
                let idx = self.filtered[row];
                let t = self.library.tracks[idx].clone();
                let (r, resp) = ui.allocate_exact_size(egui::vec2(width, row_h), Sense::click());
                let selected = self.selected == Some(idx);
                let playing = current.as_ref() == Some(&t.path);
                let fav = self.cfg.favorites.contains(&t.path);
                let bg = if selected {
                    theme::HOVER()
                } else if resp.hovered() {
                    theme::RAISED()
                } else {
                    Color32::TRANSPARENT
                };
                ui.painter().rect_filled(r.shrink2(egui::vec2(0.0, 2.0)), CornerRadius::same(10), bg);
                if covers {
                    let tex = self.covers.get(&ctx, &t.path);
                    let cr = egui::Rect::from_center_size(egui::pos2(r.left() + 32.0, r.center().y), Vec2::splat(40.0));
                    theme::paint_cover(ui.painter(), cr, tex.as_ref(), if playing { theme::ACCENT() } else { theme::FAINT() });
                    if resp.hovered() || playing {
                        ui.painter().rect_filled(cr, CornerRadius::same(6), Color32::from_black_alpha(70));
                        ui.painter().text(cr.center(), Align2::CENTER_CENTER, icon::PLAY, FontId::proportional(15.0), if playing { theme::ACCENT() } else { Color32::WHITE });
                    }
                }
                let x0 = r.left() + title_x;
                let tw = cols[0] * width - title_x - 20.0;
                let tf = FontId::new(14.5, theme::semibold());
                let af = FontId::proportional(12.5);
                let title = fit(ui, &t.title, &tf, tw);
                let artist = fit(ui, if t.artist.is_empty() { "Onbekende artiest" } else { &t.artist }, &af, tw);
                let p = ui.painter();
                p.text(egui::pos2(x0, r.center().y - 9.0), Align2::LEFT_CENTER, title, tf, if playing { theme::ACCENT() } else { theme::TEXT() });
                p.text(egui::pos2(x0, r.center().y + 10.0), Align2::LEFT_CENTER, artist, af, theme::MUTED());
                let mf = FontId::proportional(13.5);
                p.text(egui::pos2(r.left() + cols[0] * width, r.center().y), Align2::LEFT_CENTER, t.bpm.map(|b| format!("{b:.0}")).unwrap_or_else(|| "–".into()), mf.clone(), theme::MUTED());
                p.text(
                    egui::pos2(r.left() + cols[1] * width, r.center().y),
                    Align2::LEFT_CENTER,
                    if t.duration > 0.0 { fmt_time(t.duration) } else { "–".into() },
                    mf.clone(),
                    theme::MUTED(),
                );
                let key = t.key();
                let best = crate::game::Mode::ALL
                    .iter()
                    .filter_map(|m| self.scores.get(&key, *m, self.cfg.difficulty).map(|b| (b.score, b.grade.clone())))
                    .max_by_key(|b| b.0);
                if let Some((score, grade)) = best {
                    p.text(egui::pos2(r.left() + cols[2] * width, r.center().y), Align2::LEFT_CENTER, format!("{grade} · {score}"), mf, theme::MUTED());
                }
                // Hartje rechts.
                let heart = egui::Rect::from_center_size(egui::pos2(r.right() - 28.0, r.center().y), Vec2::splat(28.0));
                let over_heart = resp.hover_pos().is_some_and(|pp| heart.contains(pp));
                if fav || resp.hovered() {
                    let col = if fav { theme::ACCENT() } else if over_heart { theme::TEXT() } else { theme::MUTED() };
                    p.text(heart.center(), Align2::CENTER_CENTER, if fav { icon::HEART_FILL } else { icon::HEART }, FontId::proportional(15.0), col);
                }
                if resp.clicked() && over_heart {
                    toggle_fav = Some(t.path.clone());
                } else if resp.double_clicked() {
                    load = Some((idx, Tab::Play));
                } else if resp.clicked() {
                    self.selected = Some(idx);
                }
                resp.context_menu(|ui| {
                    if ui.button(theme::icon_text(icon::PLAY, "Spelen")).clicked() {
                        load = Some((idx, Tab::Play));
                        ui.close();
                    }
                    if ui.button(theme::icon_text(icon::STUDIO, "Openen in Studio")).clicked() {
                        load = Some((idx, Tab::Studio));
                        ui.close();
                    }
                    let (ic, txt) = if fav { (icon::HEART_FILL, "Uit favorieten") } else { (icon::HEART, "Aan favorieten toevoegen") };
                    if ui.button(theme::icon_text(ic, txt)).clicked() {
                        toggle_fav = Some(t.path.clone());
                        ui.close();
                    }
                    if ui.button(theme::icon_text(icon::EDIT, "Naam aanpassen")).clicked() {
                        rename = Some(idx);
                        ui.close();
                    }
                });
            }
        });
        if let Some(p) = toggle_fav {
            self.cfg.toggle_favorite(&p);
            if self.cfg.library_filter == LibraryFilter::Favorites {
                self.filter_dirty = true;
            }
        }
        if let Some(i) = rename {
            self.open_rename(i);
        }
        if let Some((idx, tab)) = load {
            self.selected = Some(idx);
            self.load_track(idx, false);
            self.tab = tab;
        }
        // Enter laadt de geselecteerde.
        if ui.input(|i| i.key_pressed(egui::Key::Enter))
            && let Some(i) = self.selected
        {
            self.load_track(i, false);
            self.tab = Tab::Play;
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
        self.folder_filter = None;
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
            && let Ok(clip) = rx.try_recv()
        {
            r.loading = None;
            if let (Some(buf), Some(a)) = (clip, &self.game.audio) {
                let frames = buf.len() / 2;
                let mut o = crate::audio::engine::PlayOpts::one_shot(crate::audio::engine::SLOT_USER, 0, frames, GROUP_LISTEN);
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
        let resp = egui::Modal::new(egui::Id::unique("padplay_rename")).show(ctx, |ui| {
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
                && let Some(dir) = rfd::FileDialog::new().set_title("Kies een map om te volgen").pick_folder()
            {
                self.link_folder(dir);
            }
            ui.add_space(10.0);
            ui.label(theme::small_label("mp3 · flac · wav · ogg · m4a · aiff"));
        });
    }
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

fn short_path(s: &str, n: usize) -> String {
    let count = s.chars().count();
    if count <= n { s.to_string() } else { format!("…{}", s.chars().skip(count - n + 1).collect::<String>()) }
}
