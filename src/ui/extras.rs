//! Optionele onderdelen (downloads) en het splitsen van liedjes met AI. Beide draaien op de
//! achtergrond; elk scherm kan erom vragen en laat dezelfde voortgang zien.

use super::App;
use super::settings::{SettingsPage, group, progress, row};
use super::theme::{self, icon};
use crate::analysis::split::{self, Progress};
use crate::download::{self, Extra};
use crate::song::parts;
use crossbeam_channel::{Receiver, bounded};
use eframe::egui;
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
                    self.toast_good(tf!("{} staat klaar", "{} is ready", extra.name()));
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
            && let Some(r) = super::answer(&j.rx, || Err(t!("onverwacht gestopt", "stopped unexpectedly").into()))
        {
            let j = self.extras.split.take().unwrap();
            match r {
                Ok(()) => {
                    self.toast_good(tf!("'{}' is gesplitst", "'{}' has been split", j.title));
                    self.song_split(&j.key, &j.path);
                    self.extras.finished.push(j.key);
                }
                Err(e) if e.is_empty() => {}
                Err(e) => self.toast_bad(tf!("Splitsen lukte niet: {e}", "Splitting failed: {e}")),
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
                if theme::primary_button(ui, icon::CUT, if again { t!("Opnieuw splitsen", "Split again") } else { t!("Splitsen", "Split") })
                    .on_hover_text(t!(
                        "Kick, snare, hi-hat, bas, zang en de rest uit elkaar halen. Ongeveer een minuut, zonder goede videokaart langer",
                        "Take kick, snare, hi-hat, bass, vocals and the rest apart. About a minute, longer without a good graphics card"
                    ))
                    .clicked()
                {
                    self.split_song(path, title);
                }
                if !Extra::Split.ready() {
                    ui.label(theme::small_label(tf!("Eenmalige download: {}", "One-time download: {}", download::fmt_size(Extra::Split.size()))));
                }
            }
            state => {
                let (frac, text) = match (state, self.extras.downloading(Extra::Split)) {
                    (SplitState::Busy(f), _) => (f, tf!("Splitsen… {:.0}%", "Splitting… {:.0}%", f * 100.0)),
                    (_, Some(f)) => (f, tf!("AI downloaden… {:.0}%", "Downloading the AI… {:.0}%", f * 100.0)),
                    _ => (0.0, t!("Wacht op het vorige liedje", "Waiting for the previous song").to_string()),
                };
                ui.horizontal(|ui| {
                    theme::progress_bar(ui, 180.0, frac, theme::ACCENT());
                    ui.label(theme::small_label(text));
                    if theme::icon_button_sized(ui, icon::CLOSE, t!("Stoppen", "Stop"), 24.0, false).clicked() {
                        self.cancel_split(path);
                    }
                });
            }
        }
        false
    }

    /// Instellingen › Onderdelen.
    pub(super) fn extras_settings(&mut self, ui: &mut egui::Ui) {
        ui.add(
            egui::Label::new(theme::dim(t!(
                "Handige extra's. PadPlay werkt ook zonder, en alles draait op je eigen computer.",
                "Handy extras. PadPlay works without them, and everything runs on your own computer."
            )))
            .wrap(),
        );
        ui.add_space(10.0);
        for extra in Extra::ALL {
            group(ui, "", |ui| self.extra_card(ui, extra));
        }
        let songs = parts::all();
        if !songs.is_empty() {
            let size: u64 = songs.iter().map(|k| parts::size(k)).sum();
            group(ui, t!("Gesplitste liedjes", "Split songs"), |ui| {
                let n = crate::i18n::count(songs.len(), t!("liedje", "song"), t!("liedjes", "songs"));
                row(ui, &n, &download::fmt_size(size), |ui| {
                    if theme::button(ui, icon::FOLDER, t!("Bekijken en opruimen", "View and clean up")).clicked() {
                        self.settings_page = SettingsPage::Data;
                    }
                });
            });
        }
    }

    fn extra_card(&mut self, ui: &mut egui::Ui, extra: Extra) {
        let ready = extra.ready();
        let busy = self.extras.downloading(extra);
        row(ui, extra.name(), extra.what(), |ui| match busy {
            Some(f) => {
                if progress(ui, f) {
                    for j in self.extras.downloads.iter().filter(|j| j.extra == extra) {
                        j.cancel();
                    }
                }
            }
            None if ready => {
                let in_use = extra == Extra::Split && self.extras.splitting();
                let tip = t!("Weghalen om ruimte te maken", "Remove to free up space");
                if ui.add_enabled_ui(!in_use, |ui| theme::icon_button_sized(ui, icon::DELETE, tip, 28.0, false)).inner.clicked() {
                    match extra.remove() {
                        Ok(()) => self.toast_info(tf!("{} is weggehaald", "{} removed", extra.name())),
                        Err(_) => self.toast_bad(still_in_use()),
                    }
                }
                ui.label(theme::dim(t!("Klaar", "Ready")));
                let (dot, _) = ui.allocate_exact_size(egui::Vec2::splat(8.0), egui::Sense::hover());
                ui.painter().circle_filled(dot.center(), 4.0, theme::GOOD);
            }
            None => {
                if theme::button(ui, icon::IMPORT, t!("Downloaden", "Download")).clicked() {
                    self.download_extra(extra);
                }
            }
        });
        row(ui, t!("Gemaakt met", "Made with"), extra.origin(), |ui| {
            ui.label(theme::dim(download::fmt_size(extra.size())));
        });
    }
}

/// Een bestand dat nog open is, kan Windows niet weghalen.
pub(super) fn still_in_use() -> &'static str {
    t!("Nog in gebruik. Sluit PadPlay, start opnieuw en probeer het dan.", "Still in use. Close PadPlay, start it again and then try once more.")
}
