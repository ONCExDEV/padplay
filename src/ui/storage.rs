//! Instellingen › Opslag: wat er op schijf staat, met de naam van het liedje, en opruimen met één knop.

use super::App;
use super::settings::{SettingsPage, confirm, group, note, row};
use super::theme::{self, icon};
use crate::download::{Extra, fmt_size};
use crate::mix::source::Source;
use crate::project::store;
use crate::song::parts;
use crate::song::versions::{Versions, display_name};
use crossbeam_channel::{Receiver, bounded};
use eframe::egui::{self, CornerRadius, Rect, Sense, Stroke, pos2, vec2};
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
            Split { title: parts::info(&key).map(|i| i.title).filter(|t| !t.is_empty()).unwrap_or_else(|| t!("Liedje zonder naam", "Unnamed song").into()), size: parts::size(&key), used, key }
        })
        .collect();
    splits.sort_by_key(|s| s.title.to_lowercase());
    let mut projects: Vec<Project> = store::list().into_iter().filter_map(|s| Some(Project { size: dir_size(&store::dir(&s.id)?), id: s.id, title: s.meta.title })).collect();
    projects.sort_by_key(|p| std::cmp::Reverse(p.size));
    Overview { splits, projects, analysis: dir_size(&crate::util::data_dir().join("analysis")) }
}

/// Een deel van de balk: (naam, grootte).
type Slice = (&'static str, u64);

/// Hoeveel PadPlay inneemt, als balk met wat waar bij hoort. Rustige grijstinten; de namen staan eronder.
fn usage(ui: &mut egui::Ui, slices: &[Slice]) {
    let total: u64 = slices.iter().map(|s| s.1).sum();
    let shades = [1.0, 0.62, 0.4, 0.22];
    egui::Frame::new().fill(theme::RAISED()).stroke(Stroke::new(1.0, theme::BORDER())).corner_radius(CornerRadius::same(theme::CARD_RADIUS)).inner_margin(16.0).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.spacing_mut().item_spacing.y = 0.0;
        ui.horizontal(|ui| {
            ui.label(theme::title(fmt_size(total)));
            ui.label(theme::dim(t!("in gebruik door PadPlay", "used by PadPlay")));
        });
        ui.add_space(12.0);
        let (bar, _) = ui.allocate_exact_size(vec2(ui.available_width(), 10.0), Sense::hover());
        ui.painter().rect_filled(bar, CornerRadius::same(5), theme::PRESSED());
        let shown: Vec<(usize, &Slice)> = slices.iter().enumerate().filter(|(_, s)| s.1 > 0).collect();
        let room = bar.width() - 2.0 * shown.len().saturating_sub(1) as f32;
        let mut x = bar.left();
        for (n, (i, s)) in shown.iter().enumerate() {
            // Ook een klein deel blijft zichtbaar; het laatste loopt tot de rand.
            let w = (room * (s.1 as f64 / total.max(1) as f64) as f32).max(4.0);
            let end = if n + 1 == shown.len() { bar.right() } else { (x + w).min(bar.right() - 4.0) };
            let (left, right) = (if n == 0 { 5 } else { 1 }, if n + 1 == shown.len() { 5 } else { 1 });
            let part = Rect::from_min_max(pos2(x, bar.top()), pos2(end, bar.bottom()));
            ui.painter().rect_filled(part, CornerRadius { nw: left, sw: left, ne: right, se: right }, theme::PRESSED().lerp_to_gamma(theme::TEXT(), shades[i % shades.len()] * 0.8));
            x = end + 2.0;
        }
        ui.add_space(12.0);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(20.0, 6.0);
            for (i, (name, size)) in shown {
                theme::dot_label(ui, theme::PRESSED().lerp_to_gamma(theme::TEXT(), shades[i % shades.len()] * 0.8), format!("{} · {}", name, fmt_size(*size)));
            }
        });
    });
    ui.add_space(24.0);
}

impl App {
    /// De losse sporen van gesplitste liedjes weghalen. Liedjes en covers blijven.
    fn remove_splits(&mut self, keys: &[String]) {
        let failed = keys.iter().filter(|k| parts::remove(k).is_err()).count();
        self.extras.generation += 1;
        self.deck.sources.clear();
        if failed > 0 {
            self.toast_bad(super::extras::still_in_use());
        } else {
            self.toast_info(t!("Losse sporen weggehaald · opnieuw splitsen kan altijd", "Separate parts removed · you can always split again"));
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
        let extras: u64 = Extra::ALL.into_iter().filter(|e| e.ready()).map(|e| e.size()).sum();
        match &self.storage.data {
            None => {
                ui.horizontal(|ui| {
                    ui.set_min_height(60.0);
                    ui.add(egui::Spinner::new().size(16.0).color(theme::ACCENT()));
                    ui.label(theme::dim(t!("Kijken wat er staat…", "Looking at what is stored…")));
                });
            }
            Some(o) => {
                let songs: u64 = o.splits.iter().map(|s| s.size).sum();
                let projects: u64 = o.projects.iter().map(|p| p.size).sum();
                usage(ui, &[(t!("Gesplitste liedjes", "Split songs"), songs), (t!("Projecten", "Projects"), projects), (t!("Onderdelen", "Add-ons"), extras), (t!("Analyse", "Analysis"), o.analysis)]);
                group(ui, t!("Gesplitste liedjes", "Split songs"), |ui| {
                    if o.splits.is_empty() {
                        note(ui, t!("Nog geen. De losse drums, bas en zang van een liedje komen hier te staan.", "None yet. The separate drums, bass and vocals of a song end up here."));
                    }
                    for s in &o.splits {
                        let under = if s.used.is_empty() { String::new() } else { tf!("Gebruikt door {}", "Used by {}", s.used.join(", ")) };
                        row(ui, &s.title, &under, |ui| {
                            let tip = t!("Losse sporen weghalen. Het liedje en je covers blijven", "Remove the separate parts. The song and your covers stay");
                            if theme::icon_button_sized(ui, icon::DELETE, tip, 28.0, false).clicked() {
                                remove = Some((s.key.clone(), !s.used.is_empty()));
                            }
                            if theme::icon_button_sized(ui, icon::FOLDER, t!("Map openen", "Open folder"), 28.0, false).clicked() {
                                super::dialog::show_folder(&parts::dir(&s.key));
                            }
                            ui.label(theme::dim(fmt_size(s.size)));
                        });
                    }
                    if o.splits.len() > 1 {
                        row(ui, t!("Alles opruimen", "Clean up everything"), "", |ui| {
                            remove_all = theme::button(ui, icon::DELETE, t!("Allemaal weghalen", "Remove all")).clicked();
                        });
                    }
                });
                if !o.projects.is_empty() {
                    group(ui, t!("Projecten", "Projects"), |ui| {
                        let n = if self.storage.all_projects { o.projects.len() } else { FEW };
                        for p in o.projects.iter().take(n) {
                            let name = self.cfg.project_names.get(&p.id).unwrap_or(&p.title);
                            // Twee projecten mogen dezelfde naam hebben.
                            ui.push_id(&p.id, |ui| {
                                row(ui, name, "", |ui| {
                                    let tip = t!("Project verwijderen. Je originele bestand blijft", "Delete the project. Your original file stays");
                                    if theme::icon_button_sized(ui, icon::DELETE, tip, 28.0, false).clicked() {
                                        project = Some(p.id.clone());
                                    }
                                    ui.label(theme::dim(fmt_size(p.size)));
                                });
                            });
                        }
                        if o.projects.len() > n {
                            row(ui, &tf!("Nog {} projecten", "{} more projects", o.projects.len() - n), "", |ui| {
                                show_all = theme::button(ui, icon::CHEVRON_DOWN, t!("Tonen", "Show")).clicked();
                            });
                        }
                    });
                }
            }
        }
        let analysis = self.storage.data.as_ref().map(|o| o.analysis);
        group(ui, t!("Overig", "Other"), |ui| {
            if extras > 0 {
                row(ui, t!("Onderdelen", "Add-ons"), t!("De AI en de instrumenten", "The AI and the instruments"), |ui| {
                    if theme::button(ui, icon::IMPORT, t!("Bekijken", "View")).clicked() {
                        self.settings_page = SettingsPage::Extras;
                    }
                    ui.label(theme::dim(fmt_size(extras)));
                });
            }
            let about = t!("Tempo en maten van je liedjes. Wis je dit, dan zoekt PadPlay ze opnieuw uit", "Tempo and bars of your songs. If you clear this, PadPlay works them out again");
            row(ui, t!("Analyse", "Analysis"), about, |ui| {
                clear = theme::button(ui, icon::DELETE, t!("Wissen", "Clear")).clicked();
                if let Some(a) = analysis.filter(|a| *a > 0) {
                    ui.label(theme::dim(fmt_size(a)));
                }
            });
            row(ui, t!("Map met al je gegevens", "Folder with all your data"), &dir.to_string_lossy(), |ui| {
                if theme::button(ui, icon::FOLDER, t!("Openen", "Open")).clicked() {
                    super::dialog::show_folder(&dir);
                }
            });
            let about = t!("Je muziek blijft in je eigen map; PadPlay maakt geen kopie", "Your music stays in your own folder; PadPlay makes no copy");
            row(ui, t!("Liedjes in je bibliotheek", "Songs in your library"), about, |ui| {
                ui.label(theme::dim(self.library.tracks.len().to_string()));
            });
            row(ui, t!("Versie", "Version"), "", |ui| {
                ui.label(theme::dim(concat!("PadPlay ", env!("CARGO_PKG_VERSION"))));
            });
        });

        if clear {
            let _ = std::fs::remove_dir_all(crate::util::sub_dir("analysis"));
            for t in self.library.tracks.iter_mut() {
                t.bpm = None;
            }
            self.library.save();
            self.storage.stamp = None;
            self.toast_good(t!("Analyse gewist", "Analysis cleared"));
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
        let title = if keys.len() == 1 {
            tf!("Losse sporen van '{title}' weghalen?", "Remove the separate parts of '{title}'?")
        } else {
            tf!("Losse sporen van {} liedjes weghalen?", "Remove the separate parts of {} songs?", keys.len())
        };
        let mut lines = vec![t!("De liedjes en je covers blijven. Opnieuw splitsen kan altijd.", "The songs and your covers stay. You can always split again.").to_string()];
        if !used.is_empty() {
            lines.push(tf!(
                "Nog gebruikt door {}. Samples en loops zijn stil tot je het liedje opnieuw splitst; bij covers gaan de drums er minder schoon uit.",
                "Still used by {}. Samples and loops stay silent until you split the song again; in covers the drums come out less cleanly.",
                used.join(", ")
            ));
        }
        let Some(yes) = confirm(ctx, "splits_remove", &title, &lines, (icon::DELETE, t!("Weghalen", "Remove"))) else { return };
        self.storage.ask = None;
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
