//! Optionele onderdelen (downloads) en het splitsen van liedjes met AI. Beide draaien op de
//! achtergrond; elk scherm kan erom vragen en laat dezelfde voortgang zien.

use super::App;
use super::theme::{self, icon};
use crate::analysis::split::{self, Progress};
use crate::download::{self, Extra};
use crate::song::parts;
use crossbeam_channel::{Receiver, bounded};
use eframe::egui::{self, RichText, Vec2};
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::Ordering;

struct SplitJob {
    path: PathBuf,
    key: String,
    title: String,
    progress: Arc<Progress>,
    rx: Receiver<Result<(), String>>,
}

#[derive(Default)]
pub struct Extras {
    downloads: Vec<download::Job>,
    split: Option<SplitJob>,
    queue: VecDeque<(PathBuf, String)>,
    /// Splitsen zodra de AI gedownload is.
    after_download: Vec<(PathBuf, String)>,
    /// Pas gesplitste liedjes (sleutel), voor schermen die erop wachten.
    pub finished: Vec<String>,
    /// Neemt toe als er iets gesplitst of weggehaald is.
    pub generation: u64,
}

/// Hoe ver een liedje is met splitsen.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SplitState {
    /// Nog niet gesplitst.
    None,
    Waiting,
    Busy(f32),
}

impl Extras {
    pub fn split_state(&self, path: &Path) -> SplitState {
        match &self.split {
            Some(j) if j.path == path => SplitState::Busy(j.progress.permille.load(Ordering::Relaxed) as f32 / 1000.0),
            _ if self.queue.iter().chain(&self.after_download).any(|(p, _)| p == path) => SplitState::Waiting,
            _ => SplitState::None,
        }
    }

    pub fn downloading(&self, extra: Extra) -> Option<f32> {
        self.downloads.iter().find(|j| j.extra == extra).map(|j| j.fraction())
    }

    pub fn splitting(&self) -> bool {
        self.split.is_some()
    }
}

/// Al gesplitst, en met de AI van nu.
fn done(key: &str) -> bool {
    parts::exists(key) && !parts::dated(key)
}

impl App {
    /// Een onderdeel ophalen.
    pub(super) fn download_extra(&mut self, extra: Extra) {
        if extra.ready() || self.extras.downloading(extra).is_some() {
            return;
        }
        let ctx = self.ctx.clone();
        self.extras.downloads.push(download::Job::start(extra, move || ctx.request_repaint()));
    }

    /// Een liedje splitsen. Is de AI er nog niet, dan wordt die eerst opgehaald.
    pub(super) fn split_song(&mut self, path: &Path, title: &str) {
        if self.extras.split_state(path) != SplitState::None || done(&crate::util::file_key(path)) {
            return;
        }
        let item = (path.to_path_buf(), title.to_string());
        if Extra::Split.ready() {
            self.extras.queue.push_back(item);
        } else {
            self.extras.after_download.push(item);
            self.download_extra(Extra::Split);
        }
    }

    pub(super) fn cancel_split(&mut self, path: &Path) {
        self.extras.queue.retain(|(p, _)| p != path);
        let waiting = self.extras.after_download.len();
        self.extras.after_download.retain(|(p, _)| p != path);
        if waiting > 0 && self.extras.after_download.is_empty() {
            for j in self.extras.downloads.iter().filter(|j| j.extra == Extra::Split) {
                j.cancel();
            }
        }
        if let Some(j) = self.extras.split.as_ref().filter(|j| j.path == path) {
            j.progress.cancel.store(true, Ordering::Relaxed);
        }
    }

    /// Elke frame: downloads en splitsen bijhouden.
    pub(super) fn extras_tick(&mut self) {
        self.extras.finished.clear();
        let done: Vec<(Extra, anyhow::Result<()>)> = self.extras.downloads.iter().filter_map(|j| j.poll().map(|r| (j.extra, r))).collect();
        for (extra, r) in done {
            self.extras.downloads.retain(|j| j.extra != extra);
            match r {
                Ok(()) => {
                    self.toast_good(format!("{} staat klaar", extra.name()));
                    if extra == Extra::Split {
                        let next = std::mem::take(&mut self.extras.after_download);
                        self.extras.queue.extend(next);
                    }
                }
                Err(e) => {
                    if extra == Extra::Split {
                        self.extras.after_download.clear();
                    }
                    if !e.to_string().is_empty() {
                        self.toast_bad(format!("{}: {e:#}", extra.name()));
                    }
                }
            }
        }
        if let Some(j) = &self.extras.split
            && let Some(r) = super::answer(&j.rx, || Err("onverwacht gestopt".into()))
        {
            let j = self.extras.split.take().unwrap();
            match r {
                Ok(()) => {
                    self.toast_good(format!("'{}' is gesplitst", j.title));
                    self.song_split(&j.key, &j.path);
                    self.extras.finished.push(j.key);
                }
                Err(e) if e.is_empty() => {}
                Err(e) => self.toast_bad(format!("Splitsen lukte niet: {e}")),
            }
        }
        if self.extras.split.is_none()
            && let Some((path, title)) = self.extras.queue.pop_front()
        {
            let key = crate::util::file_key(&path);
            if key.is_empty() || self::done(&key) {
                return;
            }
            let progress = Arc::new(Progress::default());
            let (tx, rx) = bounded(1);
            let (p, k, t, pr, ctx) = (path.clone(), key.clone(), title.clone(), progress.clone(), self.ctx.clone());
            let _ = std::thread::Builder::new().name("splitsen".into()).spawn(move || {
                let r = split::split_file(&p, &pr).and_then(|s| parts::save(&k, &t, &s)).map(|_| ()).map_err(|e| format!("{e:#}"));
                let _ = tx.send(r);
                ctx.request_repaint();
            });
            self.extras.split = Some(SplitJob { path, key, title, progress, rx });
        }
    }

    /// Een liedje heeft nieuwe sporen: alles wat de oude nog vasthoudt opnieuw ophalen.
    pub(super) fn song_split(&mut self, key: &str, path: &Path) {
        self.extras.generation += 1;
        self.deck.sources.forget(key);
        self.deck.forget(path);
        self.samples_resplit(key);
        // Staat het ook open met drums eruit, dan volgen die mee.
        if self.game.song.as_ref().is_some_and(|s| s.key == key && s.stems.as_ref().is_some_and(|t| t.apart.is_none())) {
            self.start_separation(None, true);
        }
    }

    /// Splitsknop of voortgang voor een liedje. `true` = dit liedje is al gesplitst.
    pub(super) fn split_control(&mut self, ui: &mut egui::Ui, path: &Path, title: &str) -> bool {
        let key = crate::util::file_key(path);
        if done(&key) {
            return true;
        }
        let again = parts::exists(&key);
        match self.extras.split_state(path) {
            SplitState::None => {
                if theme::primary_button(ui, icon::CUT, if again { "Opnieuw splitsen" } else { "Splitsen" })
                    .on_hover_text("Kick, snare, hi-hat, bas, zang en de rest uit elkaar halen. Ongeveer een minuut, zonder goede videokaart langer")
                    .clicked()
                {
                    self.split_song(path, title);
                }
                if !Extra::Split.ready() {
                    ui.label(theme::small_label(format!("Eenmalige download: {}", download::fmt_size(Extra::Split.size()))));
                }
            }
            state => {
                let (frac, text) = match (state, self.extras.downloading(Extra::Split)) {
                    (SplitState::Busy(f), _) => (f, format!("Splitsen… {:.0}%", f * 100.0)),
                    (_, Some(f)) => (f, format!("AI downloaden… {:.0}%", f * 100.0)),
                    _ => (0.0, "Wacht op het vorige liedje".to_string()),
                };
                ui.horizontal(|ui| {
                    theme::progress_bar(ui, 180.0, frac, theme::ACCENT());
                    ui.label(theme::small_label(text));
                    if theme::icon_button_sized(ui, icon::CLOSE, "Stoppen", 24.0, false).clicked() {
                        self.cancel_split(path);
                    }
                });
            }
        }
        false
    }

    /// Instellingen › Onderdelen.
    pub(super) fn extras_settings(&mut self, ui: &mut egui::Ui) {
        ui.label(theme::small_label("PadPlay werkt ook zonder. Alles draait op je eigen computer."));
        ui.add_space(14.0);
        for extra in Extra::ALL {
            let ready = extra.ready();
            let busy = self.extras.downloading(extra);
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.set_width((ui.available_width() - 190.0).max(200.0));
                    ui.label(RichText::new(extra.name()).family(theme::semibold()).size(13.5).color(theme::TEXT()));
                    ui.add(egui::Label::new(theme::small_label(extra.what())).wrap());
                    ui.label(RichText::new(format!("{} · {}", download::fmt_size(extra.size()), extra.origin())).size(11.0).color(theme::FAINT()));
                });
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| match busy {
                    Some(f) => {
                        if theme::icon_button_sized(ui, icon::CLOSE, "Stoppen", 26.0, false).clicked() {
                            for j in self.extras.downloads.iter().filter(|j| j.extra == extra) {
                                j.cancel();
                            }
                        }
                        ui.label(theme::small_label(format!("{:.0}%", f * 100.0)));
                        theme::progress_bar(ui, 100.0, f, theme::ACCENT());
                    }
                    None if ready => {
                        let in_use = extra == Extra::Split && self.extras.splitting();
                        if ui.add_enabled_ui(!in_use, |ui| theme::icon_button_sized(ui, icon::DELETE, "Weghalen om ruimte te maken", 28.0, false)).inner.clicked() {
                            match extra.remove() {
                                Ok(()) => self.toast_info(format!("{} is weggehaald", extra.name())),
                                Err(_) => self.toast_bad("Nog in gebruik. Sluit PadPlay, start opnieuw en probeer het dan."),
                            }
                        }
                        theme::dot_label(ui, theme::GOOD, "Klaar");
                    }
                    None => {
                        if theme::button(ui, icon::IMPORT, "Downloaden").clicked() {
                            self.download_extra(extra);
                        }
                    }
                });
            });
            ui.add_space(8.0);
            theme::hairline(ui);
            ui.add_space(10.0);
        }
        let songs = parts::all();
        if !songs.is_empty() {
            let size: u64 = songs.iter().map(|k| parts::size(k)).sum();
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.label(theme::small_label(format!("{} gesplitst · {}", if songs.len() == 1 { "1 liedje".into() } else { format!("{} liedjes", songs.len()) }, download::fmt_size(size))));
                if theme::button(ui, icon::FOLDER, "Bekijken en opruimen").clicked() {
                    self.settings_page = super::settings::SettingsPage::Data;
                }
            });
        }
        ui.allocate_space(Vec2::new(0.0, 4.0));
    }
}
