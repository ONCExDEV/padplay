//! Bibliotheek: mappen kiezen, zoeken, filteren (favorieten, recent, bewerkt), sorteren en kiezen.

use super::theme::{self, icon};
use super::{App, Tab};
use crate::config::{LibraryFilter, LibrarySort};
use crate::song::{Difficulty, map};
use crate::util::fmt_time;
use eframe::egui::{self, Align2, Color32, CornerRadius, FontId, Margin, RichText, Sense, Vec2};
use std::sync::atomic::Ordering;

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
                if !self.library.folders.is_empty() {
                    ui.add_space(8.0);
                    ui.label(theme::overline("Mappen"));
                    let mut remove = None;
                    for (i, f) in self.library.folders.iter().enumerate() {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(short_path(&f.to_string_lossy(), 34)).size(12.5).color(theme::MUTED())).on_hover_text(f.to_string_lossy());
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                if theme::icon_button_sized(ui, icon::CLOSE, "Map uit de bibliotheek halen", 22.0, false).clicked() {
                                    remove = Some(i);
                                }
                            });
                        });
                    }
                    if let Some(i) = remove {
                        let gone = self.library.folders.remove(i);
                        if self.folder_filter.as_ref() == Some(&gone) {
                            self.folder_filter = None;
                        }
                        self.filter_dirty = true;
                        self.library.save();
                        self.start_scan();
                    }
                }
            });
            if theme::button(ui, icon::FOLDER, "Map volgen")
                .on_hover_text("Kies een map: alles wat erin komt of eruit gaat, staat vanzelf in de bibliotheek. Niets wordt gekopieerd.")
                .clicked()
            {
                add_folder = true;
            }
            if theme::primary_button(ui, icon::ADD, "Liedjes toevoegen").clicked() {
                add_files = true;
            }
        });
        if add_folder && let Some(dir) = rfd::FileDialog::new().set_title("Kies een map om te volgen").pick_folder() {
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
            for f in LibraryFilter::ALL {
                let n = match f {
                    LibraryFilter::Favorites => format!("{} · {}", f.name(), self.cfg.favorites.len()),
                    _ => f.name().to_string(),
                };
                if theme::pill(ui, &n, self.cfg.library_filter == f).clicked() {
                    self.cfg.library_filter = f;
                    self.filter_dirty = true;
                }
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                // Per map bekijken (alleen als er meer dan één bron is).
                if self.library.folders.len() > 1 || (!self.library.folders.is_empty() && !self.library.extra_files.is_empty()) {
                    let name = |p: &std::path::Path| p.file_name().map(|f| f.to_string_lossy().to_string()).unwrap_or_else(|| p.to_string_lossy().to_string());
                    let current = self.folder_filter.as_deref().map(name).unwrap_or_else(|| "Alle mappen".into());
                    let mut pick: Option<Option<std::path::PathBuf>> = None;
                    egui::ComboBox::from_id_salt("lib_folder").width(150.0).selected_text(theme::icon_text(icon::FOLDER, &current)).show_ui(ui, |ui| {
                        if ui.selectable_label(self.folder_filter.is_none(), "Alle mappen").clicked() {
                            pick = Some(None);
                        }
                        for f in &self.library.folders {
                            if ui.selectable_label(self.folder_filter.as_ref() == Some(f), name(f)).on_hover_text(f.to_string_lossy()).clicked() {
                                pick = Some(Some(f.clone()));
                            }
                        }
                    });
                    if let Some(p) = pick {
                        self.folder_filter = p;
                        self.filter_dirty = true;
                    }
                }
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
                }))
            });
            return;
        }
        let mut load: Option<(usize, Tab)> = None;
        let mut toggle_fav: Option<std::path::PathBuf> = None;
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
                });
            }
        });
        if let Some(p) = toggle_fav {
            self.cfg.toggle_favorite(&p);
            if self.cfg.library_filter == LibraryFilter::Favorites {
                self.filter_dirty = true;
            }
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

    /// Een map gaan volgen: alles wat erin komt of eruit gaat, staat vanzelf in de bibliotheek.
    pub(super) fn link_folder(&mut self, dir: std::path::PathBuf) {
        if !self.library.folders.contains(&dir) {
            self.library.folders.push(dir.clone());
            self.library.save();
        }
        let named = crate::song::names::find_db(&dir).is_some();
        self.toast_good(if named {
            "Map gekoppeld · namen komen uit de database ernaast · nieuwe liedjes verschijnen vanzelf"
        } else {
            "Map gekoppeld · nieuwe en verwijderde liedjes verschijnen vanzelf"
        });
        self.folder_filter = None;
        self.filter_dirty = true;
        self.start_scan();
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
