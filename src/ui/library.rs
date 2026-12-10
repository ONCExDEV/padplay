//! Bibliotheek: mappen kiezen, zoeken, filteren (favorieten, recent, bewerkt), sorteren en kiezen.

use super::theme::{self, icon};
use super::{App, Tab};
use crate::config::{LibraryFilter, LibrarySort};
use crate::song::{Difficulty, map};
use crate::util::fmt_time;
use eframe::egui::{self, Align2, Color32, CornerRadius, FontId, RichText, Sense, Vec2};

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
/// Geluidsgroep voor beluisteren vanuit de bibliotheek.
const GROUP_PREVIEW: u8 = 91;
/// Zo lang speelt het fragment (s).
const LISTEN_SECS: f64 = 40.0;

type ClipRx = crossbeam_channel::Receiver<Option<crate::audio::engine::SongBuffer>>;

/// Liedje dat vanuit de bibliotheek beluisterd wordt: eerst inlezen, dan spelen.
pub(super) struct Preview {
    path: std::path::PathBuf,
    loading: Option<ClipRx>,
    /// Klok bij het begin van het spelen en de lengte (s), voor de voortgang en het automatisch stoppen.
    started: Option<(std::time::Instant, f64)>,
}

/// Een fragment uit het midden van een liedje inlezen (op de achtergrond).
fn load_listen_clip(path: std::path::PathBuf, rate: u32) -> ClipRx {
    load_clip(path, rate, false)
}

/// Inlezen op de achtergrond: het hele liedje (`whole`) of een fragment uit het midden.
fn load_clip(path: std::path::PathBuf, rate: u32, whole: bool) -> ClipRx {
    let (tx, rx) = crossbeam_channel::bounded(1);
    std::thread::spawn(move || {
        let clip = crate::audio::decode::decode_file(&path).ok().map(|a| {
            let frames = a.frames();
            let len = if whole { frames } else { (LISTEN_SECS * a.sample_rate as f64) as usize };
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
        self.poll_preview(ui.ctx());
        self.refresh_filter();
        let mut add_folder = false;
        let mut add_files = false;
        if self.library.tracks.is_empty() {
            self.empty_library(ui);
            return;
        }
        // Werkbalk: titel van de lijst, zoeken, sorteren, raster of lijst, meer.
        let title = match self.cfg.library_filter {
            LibraryFilter::All => "Alle liedjes",
            f => f.name(),
        };
        ui.allocate_ui_with_layout(egui::vec2(ui.available_width(), 34.0), egui::Layout::left_to_right(egui::Align::Center), |ui| {
            ui.label(RichText::new(title).size(18.0).family(theme::semibold()).color(theme::TEXT()));
            ui.add_space(6.0);
            ui.label(theme::small_label(format!("{}", self.filtered.len())));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.menu_button(RichText::new(icon::MORE).size(14.0), |ui| {
                    ui.set_min_width(220.0);
                    if ui.button(theme::icon_text(icon::ADD, "Losse liedjes toevoegen")).clicked() {
                        add_files = true;
                        ui.close();
                    }
                    if ui.button(theme::icon_text(icon::FOLDER, "Andere muziekmap kiezen")).clicked() {
                        add_folder = true;
                        ui.close();
                    }
                    ui.checkbox(&mut self.cfg.show_covers, "Hoesjes tonen");
                    if self.library.folder().is_some()
                        && ui.button(theme::icon_text(icon::CLOSE, "Muziekmap ontkoppelen")).on_hover_text("De bibliotheek wordt leeg; je bestanden blijven staan").clicked()
                    {
                        self.library.folders.clear();
                        self.library.tracks.clear();
                        self.filter_dirty = true;
                        self.library.save();
                        self.start_scan();
                        ui.close();
                    }
                });
                // Raster of lijst.
                if theme::icon_button_sized(ui, icon::LIST, "Als lijst", 28.0, !self.cfg.library_grid).clicked() {
                    self.cfg.library_grid = false;
                }
                if theme::icon_button_sized(ui, icon::GRID, "Als raster met hoesjes", 28.0, self.cfg.library_grid).clicked() {
                    self.cfg.library_grid = true;
                }
                let mut sort = self.cfg.library_sort;
                egui::ComboBox::from_id_salt("lib_sort").width(120.0).selected_text(sort.name()).show_ui(ui, |ui| {
                    for s in LibrarySort::ALL {
                        ui.selectable_value(&mut sort, s, s.name());
                    }
                });
                if sort != self.cfg.library_sort {
                    self.cfg.library_sort = sort;
                    self.filter_dirty = true;
                }
                ui.add_space(4.0);
                ui.allocate_ui(egui::vec2(240.0, 28.0), |ui| {
                    if theme::search_field(ui, &mut self.search, "Zoek titel of artiest").changed() {
                        self.filter_dirty = true;
                    }
                });
            });
        });
        ui.add_space(10.0);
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

        self.refresh_filter();
        let shown = self.filtered.len();
        if shown == 0 {
            let (heading, text) = match self.cfg.library_filter {
                _ if !self.search.is_empty() => ("Niets gevonden", "Probeer een ander woord."),
                LibraryFilter::Favorites => ("Nog geen favorieten", "Wijs een hoesje aan en klik op het hartje."),
                LibraryFilter::Recent => ("Nog niets gespeeld", "Wat je speelt, verschijnt hier."),
                LibraryFilter::Edited => ("Nog niets ingericht", "Liedjes die je in de Studio aanpast, verschijnen hier."),
                LibraryFilter::All => ("Niets gevonden", ""),
                LibraryFilter::Unnamed => ("Alles heeft een naam", ""),
            };
            theme::empty_hint(ui, icon::LIBRARY, heading, text);
            return;
        }
        if self.cfg.library_grid {
            self.library_grid(ui);
            return;
        }

        let row_h = 52.0;
        let width = ui.available_width();
        let covers = self.cfg.show_covers;
        let title_x = if covers { 60.0 } else { 16.0 };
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
        let mut load: Option<(usize, Tab)> = None;
        let mut toggle_fav: Option<std::path::PathBuf> = None;
        let mut listen: Option<std::path::PathBuf> = None;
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
                p.text(egui::pos2(r.left() + cols[1] * width, r.center().y), Align2::LEFT_CENTER, if t.duration > 0.0 { fmt_time(t.duration) } else { "–".into() }, mf.clone(), theme::MUTED());
                let key = t.key();
                let best = crate::game::Mode::ALL.iter().filter_map(|m| self.scores.get(&key, *m, self.cfg.difficulty).map(|b| (b.score, b.grade.clone()))).max_by_key(|b| b.0);
                if let Some((score, grade)) = best {
                    p.text(egui::pos2(r.left() + cols[2] * width, r.center().y), Align2::LEFT_CENTER, format!("{grade} · {score}"), mf, theme::MUTED());
                }
                // Hartje rechts.
                let heart = egui::Rect::from_center_size(egui::pos2(r.right() - 28.0, r.center().y), Vec2::splat(28.0));
                let over_heart = resp.hover_pos().is_some_and(|pp| heart.contains(pp));
                if fav || resp.hovered() {
                    let col = if fav {
                        theme::ACCENT()
                    } else if over_heart {
                        theme::TEXT()
                    } else {
                        theme::MUTED()
                    };
                    p.text(heart.center(), Align2::CENTER_CENTER, if fav { icon::HEART_FILL } else { icon::HEART }, FontId::proportional(15.0), col);
                }
                if resp.clicked() && over_heart {
                    toggle_fav = Some(t.path.clone());
                } else if resp.double_clicked() {
                    load = Some((idx, Tab::Play));
                } else if resp.clicked() {
                    self.selected = Some(idx);
                }
                let is_previewing = self.preview.as_ref().is_some_and(|pv| pv.path == t.path);
                resp.context_menu(|ui| {
                    if ui.button(theme::icon_text(icon::GRID, "Openen op de Launchpad")).clicked() {
                        load = Some((idx, Tab::Play));
                        ui.close();
                    }
                    let (ic, txt) = if is_previewing { (icon::STOP, "Stoppen met beluisteren") } else { (icon::PLAY, "Beluisteren") };
                    if ui.button(theme::icon_text(ic, txt)).clicked() {
                        listen = Some(t.path.clone());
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
        if let Some(p) = listen {
            self.toggle_preview(p);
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

    /// Hoesjesraster: vierkante hoesjes met titel en artiest. Bij aanwijzen verschijnen afspelen,
    /// het hartje en tempo en duur. Alleen de zichtbare rijen worden getekend.
    fn library_grid(&mut self, ui: &mut egui::Ui) {
        let gap = 18.0;
        let w = ui.available_width() - 4.0;
        let min_tile = 150.0;
        let cols = ((w + gap) / (min_tile + gap)).floor().clamp(1.0, 12.0) as usize;
        let tile = ((w - gap * (cols as f32 - 1.0)) / cols as f32).floor().min(230.0);
        let text_h = 44.0;
        let row_h = tile + text_h + gap;
        let rows = self.filtered.len().div_ceil(cols);
        let mut load: Option<(usize, Tab)> = None;
        let mut toggle_fav: Option<std::path::PathBuf> = None;
        let mut listen: Option<std::path::PathBuf> = None;
        let mut rename: Option<usize> = None;
        let current = self.current_path.clone();
        let ctx = ui.ctx().clone();
        let covers = self.cfg.show_covers;
        egui::ScrollArea::vertical().auto_shrink([false, false]).show_rows(ui, row_h, rows, |ui, range| {
            ui.spacing_mut().item_spacing = Vec2::ZERO;
            for row in range {
                let (row_rect, _) = ui.allocate_exact_size(Vec2::new(w, row_h), Sense::hover());
                for col in 0..cols {
                    let k = row * cols + col;
                    let Some(&idx) = self.filtered.get(k) else { break };
                    let t = &self.library.tracks[idx];
                    let path = t.path.clone();
                    let cell = egui::Rect::from_min_size(row_rect.min + Vec2::new(col as f32 * (tile + gap), 0.0), Vec2::new(tile, tile + text_h));
                    let art = egui::Rect::from_min_size(cell.min, Vec2::splat(tile));
                    let resp = ui.interact(cell, ui.scope_id().with(("lib_tile", idx)), Sense::click());
                    let hovered = resp.hovered();
                    let lift = ui.ctx().animate_bool_with_time(resp.id.with("h"), hovered, 0.12);
                    let playing = current.as_ref() == Some(&path);
                    let selected = self.selected == Some(idx);
                    let fav = self.cfg.favorites.contains(&path);
                    let p = ui.painter();
                    // Hoesje (of een rustige kleurvlak-variant als er geen is).
                    let tex = if covers { self.covers.get(&ctx, &path) } else { None };
                    match tex.as_ref() {
                        Some(_) => theme::paint_cover(p, art, tex.as_ref(), theme::FAINT()),
                        None => placeholder(p, art, &t.title),
                    }
                    if selected || playing {
                        p.rect_stroke(art, CornerRadius::same(6), egui::Stroke::new(2.0, if playing { theme::ACCENT() } else { theme::BORDER_STRONG() }), egui::StrokeKind::Outside);
                    }
                    // Overlay bij aanwijzen.
                    if lift > 0.01 {
                        p.rect_filled(art, CornerRadius::same(6), Color32::from_black_alpha((130.0 * lift) as u8));
                        let a = lift;
                        // Tempo en duur linksonder.
                        let info = format!(
                            "{}{}",
                            t.bpm.map(|b| format!("{b:.0} BPM")).unwrap_or_default(),
                            if t.duration > 0.0 { format!("{}{}", if t.bpm.is_some() { "  ·  " } else { "" }, fmt_time(t.duration)) } else { String::new() }
                        );
                        if !info.is_empty() {
                            p.text(art.left_bottom() + Vec2::new(10.0, -12.0), Align2::LEFT_CENTER, info, FontId::new(11.5, theme::semibold()), Color32::WHITE.gamma_multiply(a));
                        }
                    }
                    // Afspeelknop rechtsonder, hartje rechtsboven.
                    let play_r = egui::Rect::from_center_size(art.right_bottom() - Vec2::new(26.0, 26.0) + Vec2::new(0.0, 6.0 * (1.0 - lift)), Vec2::splat(38.0));
                    let heart_r = egui::Rect::from_center_size(art.right_top() + Vec2::new(-20.0, 20.0), Vec2::splat(28.0));
                    let hover_pos = resp.hover_pos();
                    let over_play = hover_pos.is_some_and(|pp| play_r.contains(pp));
                    let over_heart = hover_pos.is_some_and(|pp| heart_r.contains(pp));
                    // Beluisteren: de knop blijft zichtbaar (stop / laden) zolang dit liedje speelt.
                    let previewing = self.preview.as_ref().filter(|pv| pv.path == path);
                    let show = if previewing.is_some() { 1.0 } else { lift };
                    if show > 0.01 {
                        let a = show;
                        let fill = if over_play { theme::ACCENT().gamma_multiply(0.9) } else { theme::ACCENT() };
                        p.circle_filled(play_r.center(), 19.0 * (0.9 + 0.1 * a), fill.gamma_multiply(a));
                        let (ic, nudge) = match previewing {
                            Some(pv) if pv.loading.is_some() => (icon::SYNC, 0.0),
                            Some(_) => (icon::STOP, 0.0),
                            None => (icon::PLAY, 1.0),
                        };
                        p.text(play_r.center() + Vec2::new(nudge, 0.0), Align2::CENTER_CENTER, ic, FontId::proportional(14.0), theme::ON_ACCENT.gamma_multiply(a));
                        // Voortgang als dunne balk onderaan het hoesje.
                        if let Some((t0, secs)) = previewing.and_then(|pv| pv.started) {
                            let f = (t0.elapsed().as_secs_f64() / secs.max(0.1)).clamp(0.0, 1.0) as f32;
                            let bar = egui::Rect::from_min_max(art.left_bottom() - Vec2::new(0.0, 3.0), art.right_bottom());
                            p.rect_filled(bar, CornerRadius::ZERO, Color32::from_black_alpha(140));
                            p.rect_filled(egui::Rect::from_min_max(bar.min, egui::pos2(bar.left() + bar.width() * f, bar.bottom())), CornerRadius::ZERO, theme::ACCENT());
                        }
                    }
                    if fav || lift > 0.01 {
                        let col = if fav {
                            theme::ACCENT()
                        } else if over_heart {
                            Color32::WHITE
                        } else {
                            Color32::from_white_alpha(200)
                        };
                        if !fav {
                            p.circle_filled(heart_r.center(), 14.0, Color32::from_black_alpha((90.0 * lift) as u8));
                        } else {
                            p.circle_filled(heart_r.center(), 14.0, Color32::from_black_alpha(110));
                        }
                        p.text(heart_r.center(), Align2::CENTER_CENTER, if fav { icon::HEART_FILL } else { icon::HEART }, FontId::proportional(13.0), if fav { col } else { col.gamma_multiply(lift) });
                    }
                    // Titel en artiest onder het hoesje; groen met een luidspreker als het geladen is.
                    let tf = FontId::new(13.0, theme::semibold());
                    let af = FontId::proportional(12.0);
                    let tx = art.left();
                    let mut tw = tile - 2.0;
                    let ty = art.bottom() + 14.0;
                    if playing {
                        p.text(egui::pos2(tx, ty), Align2::LEFT_CENTER, icon::VOLUME, FontId::proportional(12.0), theme::ACCENT());
                        tw -= 18.0;
                    }
                    let title = fit(ui, &t.title, &tf, tw);
                    let artist = fit(ui, if t.artist.is_empty() { "Onbekende artiest" } else { &t.artist }, &af, tile - 2.0);
                    let p = ui.painter();
                    p.text(egui::pos2(tx + if playing { 18.0 } else { 0.0 }, ty), Align2::LEFT_CENTER, title, tf, if playing { theme::ACCENT() } else { theme::TEXT() });
                    p.text(egui::pos2(tx, ty + 18.0), Align2::LEFT_CENTER, artist, af, theme::MUTED());
                    if hovered {
                        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                    }
                    if resp.double_clicked() {
                        load = Some((idx, Tab::Play));
                    } else if resp.clicked() && over_heart {
                        toggle_fav = Some(path.clone());
                    } else if resp.clicked() && over_play {
                        listen = Some(path.clone());
                        self.selected = Some(idx);
                    } else if resp.clicked() {
                        self.selected = Some(idx);
                    }
                    let is_previewing = previewing.is_some();
                    resp.on_hover_text(format!("{}\nAfspeelknop = beluisteren · dubbelklik = openen op de Launchpad · rechtsklik = meer", t.display())).context_menu(|ui| {
                        if ui.button(theme::icon_text(icon::GRID, "Openen op de Launchpad")).clicked() {
                            load = Some((idx, Tab::Play));
                            ui.close();
                        }
                        let (ic, txt) = if is_previewing { (icon::STOP, "Stoppen met beluisteren") } else { (icon::PLAY, "Beluisteren") };
                        if ui.button(theme::icon_text(ic, txt)).clicked() {
                            listen = Some(path.clone());
                            ui.close();
                        }
                        if ui.button(theme::icon_text(icon::STUDIO, "Openen in Studio")).clicked() {
                            load = Some((idx, Tab::Studio));
                            ui.close();
                        }
                        let (ic, txt) = if fav { (icon::HEART_FILL, "Uit favorieten") } else { (icon::HEART, "Aan favorieten toevoegen") };
                        if ui.button(theme::icon_text(ic, txt)).clicked() {
                            toggle_fav = Some(path.clone());
                            ui.close();
                        }
                        if ui.button(theme::icon_text(icon::EDIT, "Naam aanpassen")).clicked() {
                            rename = Some(idx);
                            ui.close();
                        }
                    });
                }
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
        if let Some(p) = listen {
            self.toggle_preview(p);
        }
        if let Some((idx, tab)) = load {
            self.selected = Some(idx);
            self.load_track(idx, tab == Tab::Play);
            self.tab = tab;
        }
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

    /// Beluisteren starten, of stoppen als dit liedje al speelt.
    fn toggle_preview(&mut self, path: std::path::PathBuf) {
        let same = self.preview.as_ref().is_some_and(|p| p.path == path);
        self.stop_preview();
        if same {
            return;
        }
        let Some(rate) = self.game.audio.as_ref().map(|a| a.sample_rate) else {
            self.toast_bad("Geen geluidsuitgang: beluisteren lukt niet");
            return;
        };
        // Het spel zelf even stil, zodat je alleen het beluisterde liedje hoort.
        if self.game.running && !self.game.paused {
            let now = self.now();
            self.game.toggle_pause(now);
        }
        self.preview = Some(Preview { loading: Some(load_clip(path.clone(), rate, true)), path, started: None });
    }

    pub(super) fn stop_preview(&mut self) {
        if self.preview.take().is_some()
            && let Some(a) = &self.game.audio
        {
            a.release(GROUP_PREVIEW, 0.12);
        }
    }

    /// Ingelezen liedje starten en het einde bijhouden.
    fn poll_preview(&mut self, ctx: &egui::Context) {
        let Some(p) = &mut self.preview else { return };
        if let Some(rx) = &p.loading
            && let Ok(clip) = rx.try_recv()
        {
            p.loading = None;
            match (clip, &self.game.audio) {
                (Some(buf), Some(a)) => {
                    let frames = buf.len() / 2;
                    let secs = frames as f64 / f64::from(a.sample_rate.max(1));
                    let mut o = crate::audio::engine::PlayOpts::one_shot(crate::audio::engine::SLOT_USER, 0, frames, GROUP_PREVIEW);
                    o.choke = Some(GROUP_PREVIEW);
                    a.play_buffer(buf, o);
                    p.started = Some((std::time::Instant::now(), secs));
                }
                _ => {
                    self.preview = None;
                    self.toast_bad("Dit liedje kon niet ingelezen worden");
                    return;
                }
            }
        }
        if let Some((t0, secs)) = p.started
            && t0.elapsed().as_secs_f64() > secs + 0.2
        {
            self.preview = None;
            return;
        }
        ctx.request_repaint_after(std::time::Duration::from_millis(if p.loading.is_some() { 50 } else { 250 }));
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

/// Hoesje voor een liedje zonder afbeelding: een rustig verloop in een kleur die bij de titel hoort,
/// met de eerste letter. Zo blijft het raster herkenbaar en niet saai grijs.
fn placeholder(p: &egui::Painter, r: egui::Rect, title: &str) {
    let h = title.bytes().fold(2166136261u32, |h, b| (h ^ u32::from(b)).wrapping_mul(16777619));
    let hue = (h % 360) as f32 / 360.0;
    let top: Color32 = egui::ecolor::Hsva::new(hue, 0.45, 0.32, 1.0).into();
    let bottom: Color32 = egui::ecolor::Hsva::new((hue + 0.08) % 1.0, 0.55, 0.16, 1.0).into();
    let mut mesh = egui::Mesh::default();
    mesh.colored_vertex(r.left_top(), top);
    mesh.colored_vertex(r.right_top(), top);
    mesh.colored_vertex(r.right_bottom(), bottom);
    mesh.colored_vertex(r.left_bottom(), bottom);
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(0, 2, 3);
    p.add(mesh);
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
