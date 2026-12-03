//! Bibliotheek: mappen kiezen, zoeken, liedjes kiezen.

use super::{App, Tab, theme};
use crate::util::fmt_time;
use eframe::egui::{self, Align2, Color32, FontId, RichText, Sense};
use std::sync::atomic::Ordering;

impl App {
    pub(super) fn library_view(&mut self, ui: &mut egui::Ui) {
        // Bovenste rij: zoeken en knoppen.
        ui.horizontal(|ui| {
            let search = egui::TextEdit::singleline(&mut self.search).hint_text("🔍  Zoek op titel of artiest…").desired_width(320.0);
            if ui.add(search).changed() {
                self.filter_dirty = true;
            }
            if !self.search.is_empty() && ui.button("✖").on_hover_text("Zoekopdracht wissen").clicked() {
                self.search.clear();
                self.filter_dirty = true;
            }
            ui.separator();
            if ui.button("📁 Map toevoegen").clicked()
                && let Some(dir) = rfd::FileDialog::new().set_title("Kies je muziekmap").pick_folder() {
                    if !self.library.folders.contains(&dir) {
                        self.library.folders.push(dir);
                        self.library.save();
                    }
                    self.start_scan();
                }
            if ui.button("🎵 Bestanden…").clicked() {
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
                    }
                }
            }
            let scanning = self.scan_job.is_some();
            if ui.add_enabled(!scanning && !self.library.folders.is_empty(), egui::Button::new("⟳ Opnieuw scannen")).clicked() {
                self.start_scan();
            }
            match &self.analyze_job {
                Some(job) => {
                    if ui.button("⏹ Analyse stoppen").clicked() {
                        job.cancel.store(true, Ordering::Relaxed);
                    }
                }
                None => {
                    if ui
                        .add_enabled(!self.library.tracks.is_empty(), egui::Button::new("⚡ Alles analyseren"))
                        .on_hover_text("Bereken tempo en indeling van alle liedjes vooraf, zodat laden direct gaat.")
                        .clicked()
                    {
                        self.start_analyze_all();
                    }
                }
            }
        });
        // Mappen.
        if !self.library.folders.is_empty() {
            ui.horizontal_wrapped(|ui| {
                ui.label(theme::small_label("Mappen:"));
                let mut remove = None;
                for (i, f) in self.library.folders.iter().enumerate() {
                    egui::Frame::new().fill(theme::CARD).corner_radius(10).inner_margin(egui::Margin::symmetric(8, 2)).show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(f.to_string_lossy()).size(12.0));
                            if ui.small_button("✖").on_hover_text("Map verwijderen uit de bibliotheek").clicked() {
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
            });
        }
        ui.add_space(4.0);
        self.refresh_filter();

        if self.library.tracks.is_empty() {
            self.empty_library(ui);
            return;
        }

        // Kolommen.
        let total = self.library.tracks.len();
        let shown = self.filtered.len();
        ui.horizontal(|ui| {
            ui.label(theme::small_label(if shown == total { format!("{total} liedjes") } else { format!("{shown} van {total} liedjes") }));
            ui.label(theme::small_label("· dubbelklik = laden en spelen"));
        });
        let row_h = 36.0;
        let width = ui.available_width();
        let cols = [0.0, 0.46, 0.74, 0.82, 0.89];
        let header = |ui: &mut egui::Ui| {
            let (r, _) = ui.allocate_exact_size(egui::vec2(width, 22.0), Sense::hover());
            let p = ui.painter();
            for (x, t) in cols.iter().zip(["Titel", "Artiest", "Duur", "BPM", "Beste score"]) {
                p.text(egui::pos2(r.left() + 12.0 + x * width, r.center().y), Align2::LEFT_CENTER, t, FontId::proportional(12.0), theme::MUTED);
            }
        };
        header(ui);
        let mut load: Option<(usize, bool)> = None;
        let current = self.current_path.clone();
        egui::ScrollArea::vertical().auto_shrink([false, false]).show_rows(ui, row_h, shown, |ui, range| {
            for row in range {
                let idx = self.filtered[row];
                let t = &self.library.tracks[idx];
                let (r, resp) = ui.allocate_exact_size(egui::vec2(width, row_h), Sense::click());
                let selected = self.selected == Some(idx);
                let playing = current.as_ref() == Some(&t.path);
                let p = ui.painter();
                let bg = if selected {
                    Color32::from_rgb(50, 36, 78)
                } else if resp.hovered() {
                    theme::CARD_HOVER
                } else if row % 2 == 0 {
                    theme::CARD
                } else {
                    theme::PANEL
                };
                p.rect_filled(r.shrink2(egui::vec2(0.0, 1.0)), 8.0, bg);
                if playing {
                    let bar = egui::Rect::from_min_size(r.min + egui::vec2(2.0, 6.0), egui::vec2(4.0, row_h - 12.0));
                    p.rect_filled(bar, 2.0, theme::hue((idx as f32 * 0.13) % 1.0));
                }
                let y = r.center().y;
                let x = |k: usize| r.left() + 12.0 + cols[k] * width;
                let clip = |k: usize| -> f32 { if k + 1 < cols.len() { (cols[k + 1] - cols[k]) * width - 16.0 } else { 200.0 } };
                let text = |k: usize, s: &str, color: Color32, size: f32| {
                    let galley = ui.painter().layout(s.to_string(), FontId::proportional(size), color, f32::INFINITY);
                    let max_w = clip(k);
                    let shown = if galley.size().x > max_w {
                        let mut s2: String = s.chars().take(((max_w / galley.size().x) * s.chars().count() as f32) as usize).collect();
                        s2.push('…');
                        s2
                    } else {
                        s.to_string()
                    };
                    ui.painter().text(egui::pos2(x(k), y), Align2::LEFT_CENTER, shown, FontId::proportional(size), color);
                };
                text(0, &t.title, if playing { Color32::WHITE } else { theme::TEXT }, 15.0);
                text(1, &t.artist, theme::MUTED, 14.0);
                text(2, &if t.duration > 0.0 { fmt_time(t.duration) } else { "–".into() }, theme::MUTED, 14.0);
                text(3, &t.bpm.map(|b| format!("{b:.0}")).unwrap_or_else(|| "–".into()), theme::MUTED, 14.0);
                let key = t.key();
                let best = crate::game::Mode::ALL
                    .iter()
                    .filter_map(|m| self.scores.get(&key, *m, self.cfg.difficulty).map(|b| (b.score, b.grade.clone())))
                    .max_by_key(|b| b.0);
                if let Some((score, grade)) = best {
                    text(4, &format!("{grade}  {score}"), theme::WARN, 14.0);
                }
                if resp.double_clicked() {
                    load = Some((idx, true));
                } else if resp.clicked() {
                    self.selected = Some(idx);
                }
            }
        });
        if let Some((idx, go)) = load {
            self.selected = Some(idx);
            self.load_track(idx, false);
            if go {
                self.tab = Tab::Play;
            }
        }
        // Enter laadt de geselecteerde.
        if ui.input(|i| i.key_pressed(egui::Key::Enter))
            && let Some(i) = self.selected {
                self.load_track(i, false);
                self.tab = Tab::Play;
            }
    }

    fn empty_library(&mut self, ui: &mut egui::Ui) {
        ui.add_space(60.0);
        ui.vertical_centered(|ui| {
            theme::rainbow_text(ui, "Welkom bij PadPlay", 34.0, self.now());
            ui.add_space(10.0);
            if self.scan_job.is_some() {
                ui.spinner();
                ui.label("Je muziek wordt gezocht…");
                return;
            }
            ui.label(RichText::new("Sleep liedjes of een hele map hierheen,").size(18.0));
            ui.label(RichText::new("of kies je muziekmap:").size(18.0));
            ui.add_space(16.0);
            if theme::big_button(ui, "📁  Muziekmap kiezen", theme::ACCENT, true, 260.0).clicked()
                && let Some(dir) = rfd::FileDialog::new().set_title("Kies je muziekmap").pick_folder() {
                    self.library.folders.push(dir);
                    self.library.save();
                    self.start_scan();
                }
            ui.add_space(24.0);
            ui.label(theme::small_label("Ondersteund: mp3, flac, wav, ogg, m4a/aac, aiff"));
            ui.label(theme::small_label("Elk liedje wordt automatisch omgezet naar pads, een volgorde en een lichtshow."));
        });
    }
}
