//! Instellingen › Opslag: wat er op schijf staat, met de naam van het liedje, en opruimen met één knop.

use super::App;
use super::settings::{SettingsPage, group, row};
use super::theme::{self, icon};
use crate::download::{Extra, fmt_size};
use crate::mix::source::Source;
use crate::project::store;
use crate::song::parts;
use crate::song::versions::{Versions, display_name};
use crossbeam_channel::{Receiver, bounded};
use eframe::egui::{self, RichText};
use std::path::Path;

/// Zoveel projecten staan er meteen in de lijst; de rest achter een knop.
const FEW: usize = 5;

struct Split {
    key: String,
    title: String,
    size: u64,
    /// Wat stil wordt of minder schoon klinkt zonder deze sporen.
    used: Vec<String>,
}

struct Project {
    id: String,
    title: String,
    size: u64,
}

struct Overview {
    splits: Vec<Split>,
    projects: Vec<Project>,
    analysis: u64,
}

#[derive(Default)]
pub struct Storage {
    data: Option<Overview>,
    rx: Option<Receiver<Overview>>,
    /// Bij welke stand de lijst hoort; verandert er iets, dan wordt hij opnieuw gemaakt.
    stamp: Option<(u64, u64)>,
    seen: f64,
    /// Eerst vragen: deze sporen (sleutels) weghalen.
    ask: Option<Vec<String>>,
    all_projects: bool,
}

fn dir_size(dir: &Path) -> u64 {
    walkdir::WalkDir::new(dir).into_iter().flatten().filter(|e| e.file_type().is_file()).filter_map(|e| e.metadata().ok()).map(|m| m.len()).sum()
}

fn uses(source: &Source, key: &str) -> bool {
    matches!(source, Source::Song { key: k, parts, .. } if k == key && !parts.is_empty())
}

/// Alles op schijf nalopen. Kan even duren, dus op de achtergrond.
fn look() -> Overview {
    let boards = crate::samples::list();
    let mut sessions = crate::mix::list();
    let mut splits: Vec<Split> = parts::all()
        .into_iter()
        .map(|key| {
            let covers = Versions::load(&key).list.into_iter().filter(|v| v.map.kit.as_ref().is_some_and(|k| k.needs_stems())).map(|v| format!("cover '{}'", display_name(&v.name)));
            let boards = boards.iter().filter(|b| b.pads.iter().any(|p| uses(&p.source, &key))).map(|b| format!("Samples '{}'", b.name));
            let mut used: Vec<String> = covers.chain(boards).collect();
            let loops: Vec<String> = sessions
                .iter_mut()
                .filter_map(|s| {
                    let hit = s.sources_mut().any(|x| uses(x, &key));
                    hit.then(|| format!("Looper '{}'", s.name))
                })
                .collect();
            used.extend(loops);
            used.dedup();
            Split { title: parts::info(&key).map(|i| i.title).filter(|t| !t.is_empty()).unwrap_or_else(|| "Liedje zonder naam".into()), size: parts::size(&key), used, key }
        })
        .collect();
    splits.sort_by_key(|s| s.title.to_lowercase());
    let mut projects: Vec<Project> = store::list().into_iter().filter_map(|s| Some(Project { size: dir_size(&store::dir(&s.id)?), id: s.id, title: s.meta.title })).collect();
    projects.sort_by_key(|p| std::cmp::Reverse(p.size));
    Overview { splits, projects, analysis: dir_size(&crate::util::data_dir().join("analysis")) }
}

/// Naam links (met een regel eronder), grootte en knoppen rechts.
fn item(ui: &mut egui::Ui, name: &str, under: &str, size: u64, buttons: impl FnOnce(&mut egui::Ui)) {
    ui.horizontal(|ui| {
        ui.set_min_height(34.0);
        ui.vertical(|ui| {
            ui.set_width((ui.available_width() - 170.0).max(140.0));
            if under.is_empty() {
                // Eén regel: op dezelfde hoogte als de knoppen.
                ui.add_space(8.0);
            }
            ui.add(egui::Label::new(RichText::new(name).size(13.0).color(theme::TEXT())).truncate());
            if !under.is_empty() {
                ui.add(egui::Label::new(theme::small_label(under)).truncate()).on_hover_text(under);
            }
        });
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            buttons(ui);
            ui.label(theme::dim(fmt_size(size)));
        });
    });
}

impl App {
    /// De losse sporen van gesplitste liedjes weghalen. Liedjes en covers blijven.
    fn remove_splits(&mut self, keys: &[String]) {
        let failed = keys.iter().filter(|k| parts::remove(k).is_err()).count();
        self.extras.generation += 1;
        self.deck.sources.clear();
        if failed > 0 {
            self.toast_bad("Nog in gebruik. Sluit PadPlay, start opnieuw en probeer het dan.");
        } else {
            self.toast_info(if keys.len() == 1 { "Losse sporen weggehaald · opnieuw splitsen kan altijd" } else { "Alle losse sporen weggehaald · opnieuw splitsen kan altijd" });
        }
    }

    pub(super) fn storage_settings(&mut self, ui: &mut egui::Ui) {
        let now = self.now();
        let stamp = (self.extras.generation, store::generation());
        let st = &mut self.storage;
        if let Some(o) = st.rx.as_ref().and_then(|rx| rx.try_recv().ok()) {
            (st.data, st.rx) = (Some(o), None);
        }
        // Net geopend of iets weggehaald: opnieuw kijken.
        if st.rx.is_none() && (now - st.seen > 1.0 || st.stamp != Some(stamp)) {
            let (tx, rx) = bounded(1);
            let ctx = self.ctx.clone();
            std::thread::spawn(move || {
                let _ = tx.send(look());
                ctx.request_repaint();
            });
            (st.rx, st.stamp) = (Some(rx), Some(stamp));
        }
        st.seen = now;

        let dir = crate::util::data_dir();
        let (mut clear, mut remove, mut remove_all, mut project, mut show_all) = (false, None, false, None, false);
        match &self.storage.data {
            None => {
                ui.horizontal(|ui| {
                    ui.add(egui::Spinner::new().size(16.0).color(theme::ACCENT()));
                    ui.label(theme::dim("Kijken wat er staat…"));
                });
                ui.add_space(20.0);
            }
            Some(o) => {
                let total: u64 = o.splits.iter().map(|s| s.size).sum();
                group(ui, &if o.splits.is_empty() { "Gesplitste liedjes".to_string() } else { format!("Gesplitste liedjes · {}", fmt_size(total)) }, |ui| {
                    if o.splits.is_empty() {
                        ui.label(theme::small_label("Nog geen. Drums, bas, zang en rest van een gesplitst liedje komen hier te staan."));
                    }
                    for s in &o.splits {
                        let under = if s.used.is_empty() { String::new() } else { format!("Gebruikt door {}", s.used.join(", ")) };
                        item(ui, &s.title, &under, s.size, |ui| {
                            if theme::icon_button_sized(ui, icon::DELETE, "Losse sporen weghalen. Het liedje en je covers blijven", 28.0, false).clicked() {
                                remove = Some((s.key.clone(), !s.used.is_empty()));
                            }
                            if theme::icon_button_sized(ui, icon::FOLDER, "Map openen met drums, bas, zang en rest", 28.0, false).clicked() {
                                let _ = std::process::Command::new("explorer").arg(parts::dir(&s.key)).spawn();
                            }
                        });
                    }
                    if o.splits.len() > 1 {
                        ui.add_space(6.0);
                        remove_all = theme::button(ui, icon::DELETE, "Allemaal weghalen").clicked();
                    }
                });
                if !o.projects.is_empty() {
                    let total: u64 = o.projects.iter().map(|p| p.size).sum();
                    group(ui, &format!("Projecten · {}", fmt_size(total)), |ui| {
                        let n = if self.storage.all_projects { o.projects.len() } else { FEW };
                        for p in o.projects.iter().take(n) {
                            let name = self.cfg.project_names.get(&p.id).unwrap_or(&p.title);
                            item(ui, name, "", p.size, |ui| {
                                if theme::icon_button_sized(ui, icon::DELETE, "Project verwijderen. Je originele bestand blijft", 28.0, false).clicked() {
                                    project = Some(p.id.clone());
                                }
                            });
                        }
                        if o.projects.len() > n {
                            ui.add_space(6.0);
                            show_all = theme::button(ui, icon::DOWN, &format!("Nog {} tonen", o.projects.len() - n)).clicked();
                        }
                    });
                }
            }
        }
        let analysis = self.storage.data.as_ref().map(|o| o.analysis);
        group(ui, "Overig", |ui| {
            let extras: u64 = Extra::ALL.into_iter().filter(|e| e.ready()).map(|e| e.size()).sum();
            if extras > 0 {
                row(ui, "Downloads", "De AI en de instrumenten", |ui| {
                    if theme::button(ui, icon::IMPORT, "Onderdelen").clicked() {
                        self.settings_page = SettingsPage::Extras;
                    }
                    ui.label(theme::dim(fmt_size(extras)));
                });
            }
            row(ui, "Analyse", "Tempo en maten van je liedjes. Na wissen wordt alles opnieuw geanalyseerd; je covers blijven", |ui| {
                clear = theme::button(ui, icon::DELETE, "Wissen").clicked();
                if let Some(a) = analysis.filter(|a| *a > 0) {
                    ui.label(theme::dim(fmt_size(a)));
                }
            });
            row(ui, "Map op je computer", &dir.to_string_lossy(), |ui| {
                if theme::button(ui, icon::FOLDER, "Openen").clicked() {
                    let _ = std::process::Command::new("explorer").arg(&dir).spawn();
                }
            });
            row(ui, "Liedjes in de bibliotheek", "Je muziek blijft in je eigen map; PadPlay maakt geen kopie", |ui| {
                ui.label(theme::dim(format!("{}", self.library.tracks.len())));
            });
            row(ui, "Versie", "", |ui| {
                ui.label(theme::dim(format!("PadPlay {}", env!("CARGO_PKG_VERSION"))));
            });
        });

        if clear {
            let _ = std::fs::remove_dir_all(crate::util::sub_dir("analysis"));
            for t in self.library.tracks.iter_mut() {
                t.bpm = None;
            }
            self.library.save();
            self.storage.stamp = None;
            self.toast_good("Analyse gewist");
        }
        self.storage.all_projects |= show_all;
        if project.is_some() {
            self.ask_delete_project(project);
        }
        self.confirm_delete_project(ui.ctx());
        match remove {
            Some((key, true)) => self.storage.ask = Some(vec![key]),
            Some((key, false)) => self.remove_splits(&[key]),
            None if remove_all => self.storage.ask = self.storage.data.as_ref().map(|o| o.splits.iter().map(|s| s.key.clone()).collect()),
            None => {}
        }
        self.ask_remove_splits(ui.ctx());
    }

    /// Wordt iets nog gebruikt, of gaat alles weg: eerst vragen.
    fn ask_remove_splits(&mut self, ctx: &egui::Context) {
        let Some(keys) = self.storage.ask.clone() else { return };
        let (mut title, mut used) = (String::new(), Vec::new());
        for s in self.storage.data.iter().flat_map(|o| &o.splits).filter(|s| keys.contains(&s.key)) {
            title.clone_from(&s.title);
            used.extend(s.used.iter().cloned());
        }
        used.dedup();
        let (mut yes, mut no) = (false, false);
        let resp = theme::modal(ctx, "splits_remove").show(ctx, |ui| {
            ui.set_width(400.0);
            ui.label(theme::title(if keys.len() == 1 { format!("Losse sporen van '{title}' weghalen?") } else { format!("Losse sporen van {} liedjes weghalen?", keys.len()) }));
            ui.add_space(4.0);
            ui.add(egui::Label::new(theme::dim("De liedjes en je covers blijven. Opnieuw splitsen kan altijd.")).wrap());
            if !used.is_empty() {
                ui.add_space(8.0);
                ui.add(
                    egui::Label::new(theme::dim(format!(
                        "Nog gebruikt door {}. Samples en loops zijn stil tot je het liedje opnieuw splitst; bij covers gaan de drums er minder schoon uit.",
                        used.join(", ")
                    )))
                    .wrap(),
                );
            }
            ui.add_space(14.0);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                yes = theme::button(ui, icon::DELETE, "Weghalen").clicked();
                no = theme::button(ui, icon::CLOSE, "Annuleren").clicked();
            });
        });
        if yes || no || resp.should_close() {
            self.storage.ask = None;
        }
        if yes {
            self.remove_splits(&keys);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::song::parts::Part;

    #[test]
    fn only_separate_parts_count_as_used() {
        let p = Path::new("a.mp3");
        assert!(uses(&Source::song("ab", p, &[Part::Drums]), "ab"));
        assert!(!uses(&Source::song("ab", p, &[Part::Drums]), "cd"));
        assert!(!uses(&Source::song("ab", p, &Part::ALL), "ab"), "het hele liedje heeft de sporen niet nodig");
    }
}
