//! Snel zoeken (Ctrl+K): vanaf elk scherm naar een liedje, cover, project, lijst, scherm of handeling.

use super::profiles::ProfileAction;
use super::settings::SettingsPage;
use super::theme::{self, icon};
use super::{App, Tab};
use crate::config::ThemeMode;
use eframe::egui::{self, Align2, CornerRadius, FontId, Key, Sense, Vec2, pos2};
use std::path::PathBuf;

#[derive(Clone, Debug, PartialEq)]
enum Go {
    Track(PathBuf),
    Cover(PathBuf, usize),
    Project(String),
    Playlist(u32),
    Tab(Tab),
    Settings(SettingsPage),
    Do(Deed),
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Deed {
    Backup,
    Scan,
    Theme,
    Mute,
    Shuffle,
    NewList,
}

const DEEDS: [(Deed, &str, &str); 6] = [
    (Deed::Backup, icon::SAVE, "Back-up maken"),
    (Deed::Scan, icon::SYNC, "Muziekmap opnieuw scannen"),
    (Deed::Theme, icon::BRIGHTNESS, "Licht of donker thema"),
    (Deed::Mute, icon::MUTE, "Geluid uit of aan"),
    (Deed::Shuffle, icon::DICE, "Willekeurige volgorde aan of uit"),
    (Deed::NewList, icon::ADD, "Nieuwe afspeellijst"),
];

const TABS: [(Tab, &str, &str); 8] = [
    (Tab::Library, icon::MUSIC, "Bibliotheek"),
    (Tab::Profiles, icon::LIBRARY, "Covers"),
    (Tab::Play, icon::GAME, "Spelen"),
    (Tab::Studio, icon::STUDIO, "Studio"),
    (Tab::Samples, icon::CUT, "Samples"),
    (Tab::Looper, icon::LOOP, "Looper"),
    (Tab::Stage, icon::GRID, "Podium"),
    (Tab::Projects, icon::FOLDER, "Projecten"),
];

struct Hit {
    go: Go,
    icon: &'static str,
    title: String,
    sub: String,
}

pub(super) struct Quick {
    text: String,
    /// Waarvoor `hits` gemaakt is.
    found: Option<String>,
    hits: Vec<Hit>,
    at: usize,
}

/// Zoveel resultaten staan er hooguit.
const MAX: usize = 30;
const ROW_H: f32 = 44.0;

/// Hoe goed past dit bij wat er getypt is? Lager = beter, `None` = niet. Elk woord moet voorkomen;
/// aan het begin van de titel telt het zwaarst, dan aan het begin van een woord.
fn fit(words: &[String], title: &str, sub: &str) -> Option<u32> {
    let (title, sub) = (title.to_lowercase(), sub.to_lowercase());
    let starts = |t: &str, w: &str| t.match_indices(w).any(|(i, _)| !t[..i].chars().next_back().is_some_and(char::is_alphanumeric));
    let mut total = 0;
    for (k, w) in words.iter().enumerate() {
        total += if k == 0 && title.starts_with(w.as_str()) {
            0
        } else if starts(&title, w) {
            1
        } else if title.contains(w.as_str()) {
            3
        } else if starts(&sub, w) {
            4
        } else if sub.contains(w.as_str()) {
            6
        } else {
            return None;
        };
    }
    Some(total)
}

impl App {
    pub(super) fn quick_open(&mut self) {
        self.quick = Some(Quick { text: String::new(), found: None, hits: Vec::new(), at: 0 });
        self.profiles = None;
        self.load_profiles();
        self.load_projects();
    }

    fn quick_find(&self, text: &str) -> Vec<Hit> {
        let words: Vec<String> = text.split_whitespace().map(str::to_lowercase).collect();
        // Nog niets getypt: waar je het laatst mee bezig was, en de schermen.
        if words.is_empty() {
            let recent = self.cfg.recent.iter().filter_map(|p| self.library.find(p)).take(6).map(|i| self.track_hit(i));
            return recent.chain(self.screen_hits()).collect();
        }
        let mut found: Vec<(u32, u8, Hit)> = Vec::new();
        let mut add = |kind: u8, h: Hit| {
            if let Some(s) = fit(&words, &h.title, &h.sub) {
                found.push((s, kind, h));
            }
        };
        self.screen_hits().for_each(|h| add(0, h));
        for (d, ic, name) in DEEDS {
            add(1, Hit { go: Go::Do(d), icon: ic, title: name.into(), sub: String::new() });
        }
        for p in SettingsPage::ALL.into_iter().filter(|p| self.cfg.play_tab || !p.only_play()) {
            add(1, Hit { go: Go::Settings(p), icon: icon::SETTINGS, title: p.name().into(), sub: "Instellingen".into() });
        }
        for p in &self.cfg.playlists {
            add(2, Hit { go: Go::Playlist(p.id), icon: icon::LIST, title: p.name.clone(), sub: format!("Afspeellijst · {} liedjes", p.tracks.len()) });
        }
        for c in self.profiles.iter().flatten() {
            add(3, Hit { go: Go::Cover(c.path.clone(), c.version), icon: icon::LIBRARY, title: c.head.clone(), sub: format!("Cover · {}", c.sub) });
        }
        for s in self.projects.list().iter().filter(|s| s.status.can_play()) {
            let title = self.cfg.project_names.get(&s.id).unwrap_or(&s.meta.title).clone();
            add(3, Hit { go: Go::Project(s.id.clone()), icon: icon::GRID, title, sub: "Project".into() });
        }
        // `search` is snel en kijkt al naar titel, artiest en bestandsnaam.
        for i in self.library.search(text) {
            let h = self.track_hit(i);
            let s = fit(&words, &h.title, &h.sub).unwrap_or(9);
            found.push((s, 2, h));
        }
        found.sort_by(|a, b| (a.0, a.1).cmp(&(b.0, b.1)).then_with(|| a.2.title.len().cmp(&b.2.title.len())));
        found.into_iter().take(MAX).map(|f| f.2).collect()
    }

    fn track_hit(&self, i: usize) -> Hit {
        let t = &self.library.tracks[i];
        Hit { go: Go::Track(t.path.clone()), icon: icon::MUSIC, title: t.title.clone(), sub: if t.artist.is_empty() { "Liedje".into() } else { t.artist.clone() } }
    }

    fn screen_hits(&self) -> impl Iterator<Item = Hit> {
        TABS.into_iter().filter(|t| self.tab_on(t.0)).map(|(t, ic, name)| Hit { go: Go::Tab(t), icon: ic, title: name.into(), sub: "Scherm".into() })
    }

    pub(super) fn quick_window(&mut self, ctx: &egui::Context) {
        let Some(mut q) = self.quick.take() else { return };
        if q.found.as_deref() != Some(q.text.as_str()) {
            q.hits = self.quick_find(&q.text);
            q.found = Some(q.text.clone());
            q.at = 0;
        }
        let (up, down, enter) = ctx.input(|i| {
            let enter = i.events.iter().find_map(|e| match e {
                egui::Event::Key { key: Key::Enter, pressed: true, modifiers, .. } => Some(modifiers.command),
                _ => None,
            });
            (i.key_pressed(Key::ArrowUp), i.key_pressed(Key::ArrowDown), enter)
        });
        let n = q.hits.len();
        if n > 0 {
            if down {
                q.at = (q.at + 1) % n;
            } else if up {
                q.at = (q.at + n - 1) % n;
            }
        }
        let mut chosen = enter.map(|_| q.at).filter(|i| *i < n);
        let resp = theme::modal(ctx, "padplay_quick").show(ctx, |ui| {
            ui.set_width(520.0);
            let field = theme::search_field(ui, &mut q.text, "Zoek een liedje, cover, project, scherm of handeling");
            if !field.has_focus() {
                field.request_focus();
            }
            ui.add_space(8.0);
            let height = (ctx.content_rect().height() - 240.0).clamp(ROW_H * 3.0, ROW_H * 9.0);
            egui::ScrollArea::vertical().id_salt("quick").min_scrolled_height(height).max_height(height).auto_shrink([false, false]).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                if n == 0 {
                    ui.add_space(12.0);
                    ui.label(theme::dim("Niets gevonden."));
                }
                for (i, h) in q.hits.iter().enumerate() {
                    let r = hit_row(ui, h, i == q.at);
                    if i == q.at && (up || down) {
                        r.scroll_to_me(None);
                    }
                    if r.clicked() {
                        chosen = Some(i);
                    }
                }
            });
            ui.add_space(6.0);
            ui.label(theme::small_label(match q.hits.get(q.at).map(|h| &h.go) {
                Some(Go::Track(_)) => "Enter = afspelen   ·   Ctrl + Enter = openen in de Studio",
                Some(Go::Cover(..)) => "Enter = op het Podium   ·   Ctrl + Enter = openen in de Studio",
                _ => "Enter = openen",
            }));
        });
        if let Some(h) = chosen.and_then(|i| q.hits.into_iter().nth(i)) {
            self.quick_go(h.go, enter == Some(true) || ctx.input(|i| i.modifiers.command));
        } else if !resp.should_close() {
            self.quick = Some(Quick { hits: Vec::new(), found: None, at: q.at, text: q.text });
        }
    }

    fn quick_go(&mut self, go: Go, studio: bool) {
        match go {
            Go::Track(p) => match self.library.find(&p) {
                Some(_) if studio => self.open_empty(&p),
                Some(_) => {
                    // Afspelen hoort bij de bibliotheek; op andere schermen is de balk er niet.
                    if !self.player_allowed() {
                        self.show_in_library(&p);
                    }
                    let mut list = self.shown_paths();
                    if !list.contains(&p) {
                        list = vec![p.clone()];
                    }
                    self.player_play_from(&p, list);
                }
                None => self.toast_bad("Dit liedje staat niet meer in de bibliotheek"),
            },
            Go::Cover(path, version) => self.start_profile(path, ProfileAction::Open { version, tab: if studio { Tab::Studio } else { Tab::Stage } }),
            Go::Project(id) => {
                self.tab = Tab::Projects;
                self.open_project(&id);
            }
            Go::Playlist(id) => {
                self.tab = Tab::Library;
                self.playlist = Some(id);
                self.search.clear();
                self.filter_dirty = true;
            }
            Go::Tab(t) => self.tab = t,
            Go::Settings(p) => {
                self.tab = Tab::Settings;
                self.settings_page = p;
            }
            Go::Do(d) => match d {
                Deed::Backup => self.backup_now(),
                Deed::Scan => self.start_scan(),
                Deed::Theme => self.cfg.theme = if theme::is_dark() { ThemeMode::Light } else { ThemeMode::Dark },
                Deed::Mute => self.cfg.muted = !self.cfg.muted,
                Deed::Shuffle => {
                    let on = !self.cfg.player_shuffle;
                    self.set_shuffle(on);
                    self.toast_info(if on { "Willekeurige volgorde aan" } else { "Willekeurige volgorde uit" });
                }
                Deed::NewList => {
                    self.tab = Tab::Library;
                    let id = self.cfg.add_playlist("Nieuwe lijst", Vec::new());
                    self.start_naming(super::shell::NameOf::Playlist, id);
                }
            },
        }
    }
}

fn hit_row(ui: &mut egui::Ui, h: &Hit, on: bool) -> egui::Response {
    let (r, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), ROW_H), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, format!("{} – {}", h.title, h.sub)));
    if on || resp.hovered() {
        ui.painter().rect_filled(r, CornerRadius::same(theme::PILL), if on { theme::PRESSED() } else { theme::HOVER() });
    }
    let x = r.left() + 42.0;
    let w = r.right() - x - 10.0;
    let (tf, sf) = (FontId::new(13.5, theme::semibold()), FontId::proportional(12.0));
    let (title, sub) = (super::library::fit(ui, &h.title, &tf, w), super::library::fit(ui, &h.sub, &sf, w));
    let p = ui.painter();
    p.text(pos2(r.left() + 21.0, r.center().y), Align2::CENTER_CENTER, h.icon, FontId::proportional(14.0), if on { theme::ACCENT() } else { theme::MUTED() });
    let dy = if sub.is_empty() { 0.0 } else { 8.0 };
    p.text(pos2(x, r.center().y - dy), Align2::LEFT_CENTER, title, tf, theme::TEXT());
    p.text(pos2(x, r.center().y + 9.0), Align2::LEFT_CENTER, sub, sf, theme::MUTED());
    resp
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_best_match_comes_first() {
        let w = |s: &str| s.split_whitespace().map(str::to_lowercase).collect::<Vec<_>>();
        assert_eq!(fit(&w("stu"), "Studio", "Scherm"), Some(0));
        assert!(fit(&w("pod"), "Podium", "") < fit(&w("pod"), "Tripod", ""));
        assert!(fit(&w("love"), "My Love", "") < fit(&w("love"), "Iets", "Lovers"));
        // Alle woorden tellen mee, ook over titel en artiest verdeeld.
        assert!(fit(&w("één kas"), "Één keer", "Kaskobi").is_some());
        assert_eq!(fit(&w("één zzz"), "Één keer", "Kaskobi"), None);
    }
}
