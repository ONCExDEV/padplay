//! Bibliotheek: mappen kiezen, zoeken, liedjes kiezen.

use super::theme::{self, icon};
use super::{App, Tab};
use crate::util::fmt_time;
use eframe::egui::{self, Align2, Color32, CornerRadius, FontId, RichText, Sense, Stroke, Vec2};
use std::sync::atomic::Ordering;

impl App {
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
            if theme::primary_button(ui, icon::ADD, "Liedjes toevoegen").clicked() {
                add_files = true;
            }
            if theme::button(ui, icon::FOLDER, "Map toevoegen").clicked() {
                add_folder = true;
            }
            ui.menu_button(RichText::new(icon::SETTINGS), |ui| {
                ui.set_min_width(220.0);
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
                if !self.library.folders.is_empty() {
                    ui.separator();
                    ui.label(theme::overline("Mappen"));
                    let mut remove = None;
                    for (i, f) in self.library.folders.iter().enumerate() {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(short_path(&f.to_string_lossy(), 34)).size(12.5).color(theme::MUTED)).on_hover_text(f.to_string_lossy());
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                if theme::icon_button_sized(ui, icon::CLOSE, "Map uit de bibliotheek halen", 22.0, false).clicked() {
                                    remove = Some(i);
                                }
                            });
                        });
                    }
                    if let Some(i) = remove {
                        self.library.folders.remove(i);
                        self.library.save();
                        self.start_scan();
                    }
                }
            });
        });
        if add_folder && let Some(dir) = rfd::FileDialog::new().set_title("Kies je muziekmap").pick_folder() {
            if !self.library.folders.contains(&dir) {
                self.library.folders.push(dir);
                self.library.save();
            }
            self.start_scan();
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

        // Zoeken.
        egui::Frame::new().fill(theme::RAISED).stroke(Stroke::new(1.0, theme::BORDER)).corner_radius(8).inner_margin(egui::Margin::symmetric(10, 4)).show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new(icon::SEARCH).color(theme::FAINT));
                let search = egui::TextEdit::singleline(&mut self.search).hint_text("Zoek op titel of artiest").frame(egui::Frame::NONE).desired_width(ui.available_width() - 40.0);
                if ui.add(search).changed() {
                    self.filter_dirty = true;
                }
                if !self.search.is_empty() && theme::icon_button_sized(ui, icon::CLOSE, "Wissen", 22.0, false).clicked() {
                    self.search.clear();
                    self.filter_dirty = true;
                }
            });
        });
        ui.add_space(10.0);
        self.refresh_filter();
        let shown = self.filtered.len();

        let row_h = 44.0;
        let width = ui.available_width();
        let cols = [0.0, 0.44, 0.70, 0.79, 0.88];
        // Kop.
        {
            let (r, _) = ui.allocate_exact_size(egui::vec2(width, 26.0), Sense::hover());
            let p = ui.painter();
            for (x, t) in cols.iter().zip(["TITEL", "ARTIEST", "DUUR", "BPM", "BESTE"]) {
                p.text(egui::pos2(r.left() + 12.0 + x * width + if *x == 0.0 { 44.0 } else { 0.0 }, r.center().y), Align2::LEFT_CENTER, t, FontId::new(11.0, theme::semibold()), theme::FAINT);
            }
            p.line_segment([r.left_bottom(), r.right_bottom()], Stroke::new(1.0, theme::BORDER));
        }
        if shown == 0 {
            ui.add_space(30.0);
            ui.vertical_centered(|ui| ui.label(theme::dim("Niets gevonden.")));
            return;
        }
        let mut load: Option<(usize, Tab)> = None;
        let current = self.current_path.clone();
        egui::ScrollArea::vertical().auto_shrink([false, false]).show_rows(ui, row_h, shown, |ui, range| {
            ui.spacing_mut().item_spacing.y = 0.0;
            for row in range {
                let idx = self.filtered[row];
                let t = &self.library.tracks[idx];
                let (r, resp) = ui.allocate_exact_size(egui::vec2(width, row_h), Sense::click());
                let selected = self.selected == Some(idx);
                let playing = current.as_ref() == Some(&t.path);
                let p = ui.painter();
                let bg = if selected {
                    theme::HOVER
                } else if resp.hovered() {
                    theme::RAISED
                } else {
                    Color32::TRANSPARENT
                };
                p.rect_filled(r.shrink2(egui::vec2(0.0, 1.0)), CornerRadius::same(6), bg);
                // Pictogram: speelt nu (accent) of muzieknoot.
                let ic = egui::Rect::from_center_size(egui::pos2(r.left() + 30.0, r.center().y), Vec2::splat(30.0));
                p.rect_filled(ic, CornerRadius::same(5), if playing { theme::ACCENT_DIM } else { theme::RAISED });
                p.text(ic.center(), Align2::CENTER_CENTER, if playing { icon::PLAY } else { icon::MUSIC }, FontId::proportional(13.0), if playing { theme::ACCENT } else { theme::FAINT });
                let y = r.center().y;
                let x = |k: usize| r.left() + 12.0 + cols[k] * width + if k == 0 { 44.0 } else { 0.0 };
                let clip = |k: usize| -> f32 { if k + 1 < cols.len() { (cols[k + 1] - cols[k]) * width - 24.0 - if k == 0 { 44.0 } else { 0.0 } } else { 120.0 } };
                let text = |k: usize, s: &str, font: FontId, color: Color32| {
                    let shown = fit(ui, s, &font, clip(k));
                    ui.painter().text(egui::pos2(x(k), y), Align2::LEFT_CENTER, shown, font, color);
                };
                text(0, &t.title, FontId::new(14.0, theme::semibold()), if playing { theme::ACCENT } else { theme::TEXT });
                text(1, &t.artist, FontId::proportional(13.5), theme::MUTED);
                text(2, &if t.duration > 0.0 { fmt_time(t.duration) } else { "–".into() }, FontId::proportional(13.5), theme::MUTED);
                text(3, &t.bpm.map(|b| format!("{b:.0}")).unwrap_or_else(|| "–".into()), FontId::proportional(13.5), theme::MUTED);
                let key = t.key();
                let best = crate::game::Mode::ALL
                    .iter()
                    .filter_map(|m| self.scores.get(&key, *m, self.cfg.difficulty).map(|b| (b.score, b.grade.clone())))
                    .max_by_key(|b| b.0);
                if let Some((score, grade)) = best {
                    text(4, &format!("{grade} · {score}"), FontId::proportional(13.5), theme::MUTED);
                }
                if resp.double_clicked() {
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
                });
            }
        });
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

    fn empty_library(&mut self, ui: &mut egui::Ui) {
        if self.scan_job.is_some() {
            ui.add_space(ui.available_height() * 0.3);
            ui.vertical_centered(|ui| {
                ui.add(egui::Spinner::new().size(22.0).color(theme::MUTED));
                ui.add_space(8.0);
                ui.label(theme::dim("Je muziek wordt gezocht…"));
            });
            return;
        }
        theme::empty_state(ui, icon::MUSIC, "Voeg je muziek toe", "Sleep liedjes of een map in dit venster, of kies hieronder je muziekmap.");
        ui.add_space(16.0);
        ui.vertical_centered(|ui| {
            if theme::primary_button(ui, icon::FOLDER, "Muziekmap kiezen").clicked()
                && let Some(dir) = rfd::FileDialog::new().set_title("Kies je muziekmap").pick_folder()
            {
                self.library.folders.push(dir);
                self.library.save();
                self.start_scan();
            }
            ui.add_space(10.0);
            ui.label(theme::small_label("mp3 · flac · wav · ogg · m4a · aiff"));
        });
    }
}

/// Tekst inkorten met … zodat hij binnen `max_w` pixels past.
fn fit(ui: &egui::Ui, s: &str, font: &FontId, max_w: f32) -> String {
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
