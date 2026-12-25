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

fn deeds() -> [(Deed, &'static str, &'static str); 6] {
    [
        (Deed::Backup, icon::SAVE, t!("Back-up maken", "Make a backup")),
        (Deed::Scan, icon::SYNC, t!("Muziekmap opnieuw scannen", "Scan music folder again")),
        (Deed::Theme, icon::BRIGHTNESS, t!("Licht of donker thema", "Light or dark theme")),
        (Deed::Mute, icon::MUTE, t!("Geluid uit of aan", "Sound off or on")),
        (Deed::Shuffle, super::player::SHUFFLE, t!("Willekeurige volgorde aan of uit", "Shuffle on or off")),
        (Deed::NewList, icon::ADD, t!("Nieuwe afspeellijst", "New playlist")),
    ]
}

/// De resultaten staan in groepen, zodat je meteen ziet wat wat is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Group {
    Recent,
    Songs,
    Covers,
    Projects,
    Playlists,
    Screens,
    Actions,
}

impl Group {
    fn name(self) -> &'static str {
        match self {
            Group::Recent => t!("Onlangs gespeeld", "Recently played"),
            Group::Songs => t!("Liedjes", "Songs"),
            Group::Covers => "Covers",
            Group::Projects => t!("Projecten", "Projects"),
            Group::Playlists => t!("Afspeellijsten", "Playlists"),
            Group::Screens => t!("Ga naar", "Go to"),
            Group::Actions => t!("Handelingen", "Actions"),
        }
    }

    /// Hooguit zoveel tegelijk, zodat duizenden liedjes de rest niet wegdrukken.
    fn max(self) -> usize {
        match self {
            Group::Songs => 12,
            Group::Recent | Group::Covers => 6,
            _ => 5,
        }
    }
}

struct Hit {
    group: Group,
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

/// Het beste eerst, en daarna per groep bij elkaar: de groep met het beste resultaat staat bovenaan.
fn grouped(mut found: Vec<(u32, Hit)>) -> Vec<Hit> {
    found.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.title.chars().count().cmp(&b.1.title.chars().count())));
    let mut groups: Vec<(Group, Vec<Hit>)> = Vec::new();
    for (_, h) in found {
        let k = groups.iter().position(|g| g.0 == h.group).unwrap_or_else(|| {
            groups.push((h.group, Vec::new()));
            groups.len() - 1
        });
        if groups[k].1.len() < h.group.max() {
            groups[k].1.push(h);
        }
    }
    groups.into_iter().flat_map(|g| g.1).collect()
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
            let recent = self.cfg.recent.iter().filter_map(|p| self.library.find(p)).take(5).map(|i| Hit { group: Group::Recent, ..self.track_hit(i) });
            return recent.chain(self.screen_hits()).collect();
        }
        let mut found: Vec<(u32, Hit)> = Vec::new();
        let mut add = |h: Hit| {
            if let Some(s) = fit(&words, &h.title, &h.sub) {
                found.push((s, h));
            }
        };
        self.screen_hits().for_each(&mut add);
        for (d, ic, name) in deeds() {
            add(Hit { group: Group::Actions, go: Go::Do(d), icon: ic, title: name.into(), sub: String::new() });
        }
        for p in SettingsPage::ALL.into_iter().filter(|p| self.cfg.play_tab || !p.only_play()) {
            add(Hit { group: Group::Screens, go: Go::Settings(p), icon: icon::SETTINGS, title: p.name().into(), sub: t!("Instellingen", "Settings").into() });
        }
        for p in &self.cfg.playlists {
            add(Hit { group: Group::Playlists, go: Go::Playlist(p.id), icon: icon::LIST, title: p.name.clone(), sub: super::library::songs(p.tracks.len()) });
        }
        for c in self.profiles.iter().flatten() {
            add(Hit { group: Group::Covers, go: Go::Cover(c.path.clone(), c.version), icon: icon::GRID, title: c.head.clone(), sub: c.sub.clone() });
        }
        for s in self.projects.list().iter().filter(|s| s.status.can_play()) {
            let title = self.cfg.project_names.get(&s.id).unwrap_or(&s.meta.title).clone();
            add(Hit { group: Group::Projects, go: Go::Project(s.id.clone()), icon: icon::FOLDER, title, sub: String::new() });
        }
        // `search` is snel en kijkt al naar titel, artiest en bestandsnaam.
        for i in self.library.search(text) {
            let h = self.track_hit(i);
            let s = fit(&words, &h.title, &h.sub).unwrap_or(9);
            found.push((s, h));
        }
        grouped(found)
    }

    fn track_hit(&self, i: usize) -> Hit {
        let t = &self.library.tracks[i];
        Hit { group: Group::Songs, go: Go::Track(t.path.clone()), icon: icon::MUSIC, title: t.title.clone(), sub: super::library::artist_of(t).into() }
    }

    fn screen_hits(&self) -> impl Iterator<Item = Hit> {
        super::shell::main_tabs().into_iter().filter(|t| self.tab_on(t.0)).map(|(t, ic, name)| Hit { group: Group::Screens, go: Go::Tab(t), icon: ic, title: name.into(), sub: String::new() })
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
        // Een los paneel bovenin, met een groot zoekveld zonder kader en onderaan de toetsen.
        let screen = ctx.content_rect();
        let width = 620.0f32.min(screen.width() - 48.0);
        let frame = egui::Frame::new()
            .fill(theme::PANEL())
            .stroke(egui::Stroke::new(1.0, theme::BORDER_STRONG()))
            .corner_radius(CornerRadius::same(theme::PANEL_RADIUS))
            .shadow(egui::epaint::Shadow { offset: [0, 16], blur: 48, spread: 0, color: egui::Color32::from_black_alpha(110) });
        let id = egui::Id::unique("padplay_quick");
        let place = egui::Modal::default_area(id).anchor(Align2::CENTER_TOP, Vec2::new(0.0, (screen.height() * 0.12).max(24.0)));
        let resp = egui::Modal::new(id).frame(frame).area(place).show(ctx, |ui| {
            ui.set_width(width);
            ui.spacing_mut().item_spacing.y = 0.0;
            search_line(ui, &mut q.text);
            theme::hairline(ui);
            let height = (screen.height() * 0.76 - 130.0).clamp(ROW_H * 3.0, ROW_H * 10.5);
            egui::ScrollArea::vertical().id_salt("quick").max_height(height).min_scrolled_height(height).auto_shrink([false, false]).show(ui, |ui| {
                egui::Frame::new().inner_margin(egui::Margin::symmetric(8, 8)).show(ui, |ui| {
                    if n == 0 {
                        let (head, text) = super::library::nothing_found();
                        theme::empty_hint(ui, icon::SEARCH, head, text);
                    }
                    let mut group = None;
                    for (i, h) in q.hits.iter().enumerate() {
                        let first = group != Some(h.group);
                        if first {
                            if group.is_some() {
                                ui.add_space(8.0);
                            }
                            theme::browser_heading(ui, h.group.name());
                            group = Some(h.group);
                        }
                        let r = self.hit_row(ui, h, i == q.at);
                        if i == q.at && (up || down) {
                            // De kop van de groep komt mee in beeld.
                            r.scroll_to_me(None);
                            if i == 0 {
                                ui.scroll_to_rect(r.rect.translate(Vec2::new(0.0, -40.0)), None);
                            }
                        }
                        if r.clicked() {
                            chosen = Some(i);
                        }
                    }
                });
            });
            theme::hairline(ui);
            let now = q.hits.get(q.at).map(|h| &h.go);
            egui::Frame::new().inner_margin(egui::Margin::symmetric(16, 10)).show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    key_hint(
                        ui,
                        "Enter",
                        match now {
                            Some(Go::Track(_)) => t!("afspelen", "play"),
                            Some(Go::Cover(..)) => t!("op het Podium", "on stage"),
                            Some(Go::Do(_)) => t!("doen", "run"),
                            _ => t!("openen", "open"),
                        },
                    );
                    if matches!(now, Some(Go::Track(_) | Go::Cover(..))) {
                        key_hint(ui, "Ctrl + Enter", t!("openen in Studio", "open in Studio"));
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        key_hint_rtl(ui, "Esc", t!("sluiten", "close"));
                        key_hint_rtl(ui, "↑ ↓", t!("kiezen", "select"));
                    });
                });
            });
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
                None => self.toast_bad(t!("Dit liedje staat niet meer in de bibliotheek", "This song is no longer in your music")),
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
                Deed::Theme => self.cfg.theme = if theme::is_dark() { ThemeMode::Daylight } else { ThemeMode::Night },
                Deed::Mute => self.cfg.muted = !self.cfg.muted,
                Deed::Shuffle => {
                    let on = !self.cfg.player_shuffle;
                    self.set_shuffle(on);
                    self.toast_info(if on { t!("Willekeurige volgorde aan", "Shuffle on") } else { t!("Willekeurige volgorde uit", "Shuffle off") });
                }
                Deed::NewList => {
                    self.tab = Tab::Library;
                    let id = self.cfg.add_playlist(t!("Nieuwe lijst", "New playlist"), Vec::new());
                    self.start_naming(super::shell::NameOf::Playlist, id);
                }
            },
        }
    }

    /// Eén resultaat: hoesje of pictogram, de naam en wat erbij hoort.
    fn hit_row(&mut self, ui: &mut egui::Ui, h: &Hit, on: bool) -> egui::Response {
        let (r, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), ROW_H), Sense::click());
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, format!("{} – {}", h.title, h.sub)));
        if on || resp.hovered() {
            ui.painter().rect_filled(r, CornerRadius::same(theme::PILL), if on { theme::PRESSED() } else { theme::HOVER() });
        }
        let pic = egui::Rect::from_center_size(pos2(r.left() + 26.0, r.center().y), Vec2::splat(32.0));
        if let Go::Track(p) | Go::Cover(p, _) = &h.go {
            self.paint_art(ui, pic, p, &h.title);
        } else {
            ui.painter().rect_filled(pic, CornerRadius::same(6), theme::RAISED());
            ui.painter().text(pic.center(), Align2::CENTER_CENTER, h.icon, FontId::proportional(14.0), if on { theme::TEXT() } else { theme::MUTED() });
        }
        let x = r.left() + 54.0;
        let w = r.right() - x - if on { 40.0 } else { 12.0 };
        let (tf, sf) = (FontId::new(13.5, theme::semibold()), FontId::proportional(12.0));
        let (title, sub) = (super::library::fit(ui, &h.title, &tf, w), super::library::fit(ui, &h.sub, &sf, w));
        let p = ui.painter();
        let dy = if sub.is_empty() { 0.0 } else { 8.0 };
        p.text(pos2(x, r.center().y - dy), Align2::LEFT_CENTER, title, tf, theme::TEXT());
        p.text(pos2(x, r.center().y + 9.0), Align2::LEFT_CENTER, sub, sf, theme::MUTED());
        if on {
            p.text(pos2(r.right() - 18.0, r.center().y), Align2::CENTER_CENTER, icon::CHEVRON_RIGHT, FontId::proportional(10.0), theme::MUTED());
        }
        resp
    }
}

/// Het grote zoekveld bovenin; houdt altijd de aandacht.
fn search_line(ui: &mut egui::Ui, text: &mut String) {
    let (r, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 56.0), Sense::hover());
    ui.painter().text(pos2(r.left() + 26.0, r.center().y), Align2::CENTER_CENTER, icon::SEARCH, FontId::proportional(16.0), theme::MUTED());
    let field = egui::Rect::from_min_max(pos2(r.left() + 50.0, r.top()), pos2(r.right() - 16.0, r.bottom()));
    let mut inner = ui.new_child(egui::UiBuilder::new().max_rect(field).id_salt("quick_field"));
    let edit = egui::TextEdit::singleline(text)
        .hint_text(t!("Zoek een liedje, cover, project of scherm", "Search songs, covers, projects and screens"))
        .font(FontId::proportional(17.0))
        .frame(egui::Frame::NONE)
        .margin(egui::Margin::ZERO)
        .align(Align2::LEFT_CENTER)
        .background_color(egui::Color32::TRANSPARENT);
    let resp = inner.put(field, edit);
    if !resp.has_focus() {
        resp.request_focus();
    }
}

/// Een toets, als klein vlakje.
fn key_cap(ui: &mut egui::Ui, key: &str) {
    egui::Frame::new().fill(theme::RAISED()).stroke(egui::Stroke::new(1.0, theme::BORDER())).corner_radius(CornerRadius::same(5)).inner_margin(egui::Margin::symmetric(6, 2)).show(ui, |ui| {
        ui.label(theme::small_label(key));
    });
}

fn key_hint(ui: &mut egui::Ui, key: &str, what: &str) {
    key_cap(ui, key);
    ui.label(theme::small_label(what));
    ui.add_space(8.0);
}

/// Hetzelfde, in een rij van rechts naar links.
fn key_hint_rtl(ui: &mut egui::Ui, key: &str, what: &str) {
    ui.label(theme::small_label(what));
    key_cap(ui, key);
    ui.add_space(8.0);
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

    #[test]
    fn results_stay_together_per_group_with_the_best_group_first() {
        let hit = |group, title: &str| Hit { group, go: Go::Do(Deed::Scan), icon: "", title: title.into(), sub: String::new() };
        let mut found = vec![(1, hit(Group::Covers, "b")), (0, hit(Group::Songs, "a")), (3, hit(Group::Covers, "c"))];
        found.extend((0..40).map(|i| (2, hit(Group::Songs, &format!("lied {i:02}")))));
        let got = grouped(found);
        assert_eq!(got.iter().filter(|h| h.group == Group::Songs).count(), Group::Songs.max());
        assert_eq!((got[0].title.as_str(), got[Group::Songs.max()].title.as_str()), ("a", "b"));
        assert_eq!(got.iter().map(|h| h.group).collect::<Vec<_>>().windows(2).filter(|w| w[0] != w[1]).count(), 1, "elke groep staat bij elkaar");
    }
}
