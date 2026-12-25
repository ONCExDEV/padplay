//! Startscherm: verder waar je was, en snel iets nieuws beginnen. Alles hier is echt: je laatste
//! cover, je eigen covers en wat je het laatst speelde.

use super::library::{Act, TILE_TEXT, Tiles, fit, songs};
use super::profiles::{ProfileAction, pads_of, paint_device};
use super::theme::{self, icon};
use super::{App, Tab};
use crate::device::{LinkState, Pad, Rgb};
use eframe::egui::{self, Align2, Color32, CornerRadius, FontId, Rect, RichText, Sense, Stroke, StrokeKind, Vec2, pos2};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::Ordering;

/// Onthoudt waar liedjes in de bibliotheek staan, zodat dat niet elk beeld opnieuw in duizenden
/// liedjes gezocht wordt.
#[derive(Default)]
pub(super) struct HomeState {
    /// Waarvoor `recent` en `favorites` gemaakt zijn: de lijst, en hoeveel favorieten en liedjes er zijn.
    from: (Vec<PathBuf>, usize, usize),
    recent: Vec<usize>,
    /// Hoeveel favorieten er echt in je muziek staan.
    favorites: usize,
    /// Plek van het liedje in de grote kaart.
    last: usize,
}

/// Waar je het laatst mee bezig was.
struct Last {
    path: PathBuf,
    title: String,
    artist: String,
    /// Naam van de cover (of van de automatische indeling), en welke het is.
    cover: String,
    version: Option<usize>,
    preview: Vec<(u8, u8, Rgb)>,
    placed: usize,
    total: usize,
    bpm: Option<f32>,
    /// Staat al klaar: meteen openen.
    loaded: bool,
}

const HERO_H: f32 = 204.0;
const PAD: f32 = 20.0;

impl App {
    pub(super) fn home_view(&mut self, ui: &mut egui::Ui) {
        self.rename_window(ui.ctx());
        self.song_picker(ui.ctx());
        if self.library.tracks.is_empty() {
            self.welcome(ui);
            return;
        }
        self.load_profiles();
        let recent = self.recent_songs();
        egui::ScrollArea::vertical().id_salt("home").auto_shrink([false, false]).show(ui, |ui| {
            ui.spacing_mut().item_spacing = Vec2::ZERO;
            let w = ui.available_width() - 4.0;
            // Boven: waar je was, met de Launchpad ernaast.
            let (row, _) = ui.allocate_exact_size(Vec2::new(w, HERO_H), Sense::hover());
            let side = if w >= 1000.0 { 272.0 } else { 232.0 };
            let hero = Rect::from_min_max(row.min, pos2(row.right() - side - 16.0, row.bottom()));
            match self.last_work(&recent) {
                Some(last) => self.hero(ui, hero, &last),
                None => self.first_cover(ui, hero),
            }
            self.launchpad_card(ui, Rect::from_min_max(pos2(hero.right() + 16.0, row.top()), row.max));
            ui.add_space(16.0);
            self.quick_starts(ui, w);
            // Twee rijen met even grote tegels, zodat ze onder elkaar uitlijnen.
            let tiles = Tiles::fit(w - 4.0, 150.0, 210.0);
            self.covers_shelf(ui, w, tiles);
            self.recent_shelf(ui, w, tiles, &recent);
            ui.add_space(8.0);
        });
    }

    /// De liedjes van "Onlangs gespeeld" die er nog zijn, nieuwste eerst.
    pub(super) fn recent_songs(&mut self) -> Vec<usize> {
        let (favorites, n) = (self.cfg.favorites.len(), self.library.tracks.len());
        let h = &self.home;
        let same = h.from.1 == favorites && h.from.2 == n && h.from.0 == self.cfg.recent && h.recent.iter().all(|i| self.library.tracks.get(*i).is_some_and(|t| h.from.0.contains(&t.path)));
        if !same {
            let place: HashMap<&PathBuf, usize> = self.library.tracks.iter().enumerate().map(|(i, t)| (&t.path, i)).collect();
            self.home.recent = self.cfg.recent.iter().filter_map(|p| place.get(p).copied()).collect();
            self.home.favorites = self.cfg.favorites.iter().filter(|p| place.contains_key(p)).count();
            self.home.from = (self.cfg.recent.clone(), favorites, n);
        }
        self.home.recent.clone()
    }

    /// Hoeveel liedjes er bij Favorieten en bij Onlangs gespeeld staan.
    pub(super) fn song_counts(&mut self) -> (usize, usize) {
        let recent = self.recent_songs().len();
        (self.home.favorites, recent)
    }

    fn last_work(&mut self, recent: &[usize]) -> Option<Last> {
        let cards = self.profiles.as_deref().unwrap_or_default();
        let known = |p: &PathBuf| Some(self.home.last).filter(|i| self.library.tracks.get(*i).is_some_and(|t| t.path == *p)).or_else(|| self.library.find(p));
        let at = self.cfg.last_track.as_ref().and_then(known).or_else(|| cards.first().and_then(|c| known(&c.path))).or_else(|| recent.first().copied())?;
        self.home.last = at;
        let t = &self.library.tracks[at];
        let mut last = Last {
            path: t.path.clone(),
            title: t.title.clone(),
            artist: super::library::artist_of(t).to_string(),
            cover: String::new(),
            version: None,
            preview: Vec::new(),
            placed: 0,
            total: 0,
            bpm: t.bpm,
            loaded: self.load_job.is_none() && self.current_path.as_ref() == Some(&t.path),
        };
        if let Some(s) = self.game.song.as_ref().filter(|_| last.loaded) {
            last.cover = self.current_cover_name();
            last.version = self.versions.active;
            last.preview = pads_of(&s.map);
            last.placed = s.map.groups.iter().filter(|g| g.placed()).count();
            last.total = s.map.groups.len();
        } else if let Some(c) = cards.iter().find(|c| c.path == t.path && c.active) {
            last.cover = c.name.clone();
            last.version = Some(c.version);
            last.preview = c.preview.clone();
            (last.placed, last.total) = (c.placed, c.total);
        }
        Some(last)
    }

    fn open_last(&mut self, last: &Last, tab: Tab) {
        match (last.loaded, last.version) {
            (true, _) => {
                self.player_pause();
                self.stage.direct = tab == Tab::Stage;
                self.tab = tab;
            }
            (false, Some(version)) => self.start_profile(last.path.clone(), ProfileAction::Open { version, tab }),
            (false, None) => {
                if let Some(i) = self.library.find(&last.path) {
                    self.open_track(i, tab);
                }
            }
        }
    }

    /// De grote kaart: hoesje, titel, cover en verder gaan.
    fn hero(&mut self, ui: &mut egui::Ui, r: Rect, last: &Last) {
        let round = CornerRadius::same(theme::CARD_RADIUS + 2);
        let p = ui.painter();
        p.rect_filled(r, round, theme::RAISED());
        // De kleuren van het hoesje, heel wazig achter het kaartvlak.
        if let Some(t) = self.covers.backdrop(&self.ctx, &last.path).filter(|_| self.cfg.show_covers) {
            let uv = Rect::from_min_max(pos2(0.0, 0.2), pos2(1.0, 0.8));
            p.add(egui::epaint::RectShape::filled(r, round, Color32::WHITE).with_texture(t.id(), uv));
            p.rect_filled(r, round, theme::RAISED().gamma_multiply(if theme::is_dark() { 0.74 } else { 0.7 }));
        }
        p.rect_stroke(r, round, Stroke::new(1.0, theme::BORDER()), StrokeKind::Inside);
        let inner = r.shrink(PAD);
        let side = inner.height();
        let art = Rect::from_min_size(inner.min, Vec2::splat(side));
        self.paint_art(ui, art, &last.path, &last.title);
        let mut text = Rect::from_min_max(pos2(art.right() + 24.0, inner.top()), inner.max);
        // Rechts de pads van deze cover, als er ruimte voor is.
        if text.width() > side + 24.0 + 330.0 && last.placed > 0 {
            paint_device(ui.painter(), Rect::from_min_size(pos2(inner.right() - side, inner.top()), Vec2::splat(side)), &last.preview, 1.0);
            text.max.x -= side + 24.0;
        }
        let font = FontId::new(28.0, theme::semibold());
        let sub = FontId::proportional(14.0);
        let (title, artist) = (fit(ui, &last.title, &font, text.width()), fit(ui, &last.artist, &sub, text.width()));
        let mut facts: Vec<String> = Vec::new();
        if !last.cover.is_empty() {
            facts.push(last.cover.clone());
        }
        if last.placed < last.total {
            facts.push(tf!("{} van {} stukjes geplaatst", "{} of {} slices placed", last.placed, last.total));
        } else if last.total > 0 {
            facts.push(crate::i18n::count(last.total, t!("stukje", "slice"), t!("stukjes", "slices")));
        }
        if let Some(b) = last.bpm {
            facts.push(format!("{b:.0} BPM"));
        }
        let small = FontId::proportional(12.5);
        let facts = fit(ui, &facts.join("  ·  "), &small, text.width());
        let p = ui.painter();
        let x = text.left();
        p.text(pos2(x, text.top() + 8.0), Align2::LEFT_CENTER, t!("Verder waar je was", "Pick up where you left off"), FontId::new(12.0, theme::semibold()), theme::MUTED());
        p.text(pos2(x, text.top() + 40.0), Align2::LEFT_CENTER, title, font, theme::TEXT());
        p.text(pos2(x, text.top() + 68.0), Align2::LEFT_CENTER, artist, sub, theme::MUTED());
        p.text(pos2(x, text.top() + 92.0), Align2::LEFT_CENTER, facts, small, theme::MUTED());
        let opening = self.opening(&last.path);
        let line = Rect::from_min_max(pos2(x, text.bottom() - theme::CONTROL_H), text.max);
        let mut b = ui.new_child(egui::UiBuilder::new().max_rect(line).layout(egui::Layout::left_to_right(egui::Align::Center)).id_salt("hero_buttons"));
        b.spacing_mut().item_spacing.x = 8.0;
        b.add_enabled_ui(!opening, |ui| {
            let started = last.version.is_some();
            let go = if started { t!("Verder in Studio", "Continue in Studio") } else { t!("Openen in Studio", "Open in Studio") };
            if theme::header_button(ui, icon::STUDIO, go).clicked() {
                self.open_last(last, Tab::Studio);
            }
            if theme::button(ui, icon::STAGE, t!("Op het Podium", "On stage")).clicked() {
                self.open_last(last, Tab::Stage);
            }
        });
        if opening {
            b.add(egui::Spinner::new().size(16.0).color(theme::MUTED()));
        }
    }

    /// Wel muziek, maar nog nooit iets gemaakt of gespeeld.
    fn first_cover(&mut self, ui: &mut egui::Ui, r: Rect) {
        let round = CornerRadius::same(theme::CARD_RADIUS + 2);
        ui.painter().rect(r, round, theme::RAISED(), Stroke::new(1.0, theme::BORDER()), StrokeKind::Inside);
        let inner = r.shrink(PAD + 4.0);
        let mut c = ui.new_child(egui::UiBuilder::new().max_rect(inner).layout(egui::Layout::top_down(egui::Align::Min)).id_salt("first_cover"));
        c.label(RichText::new(t!("Maak je eerste cover", "Make your first cover")).size(28.0).family(theme::semibold()).color(theme::TEXT()));
        c.add_space(8.0);
        c.add(
            egui::Label::new(theme::dim(t!("Kies een liedje. PadPlay knipt het in stukjes en jij speelt ze op je pads.", "Pick a song. PadPlay cuts it into slices, and you play them on your pads.")))
                .wrap(),
        );
        let line = Rect::from_min_max(pos2(inner.left(), inner.bottom() - theme::CONTROL_H), inner.max);
        let mut b = ui.new_child(egui::UiBuilder::new().max_rect(line).layout(egui::Layout::left_to_right(egui::Align::Center)).id_salt("first_buttons"));
        if theme::header_button(&mut b, icon::MUSIC, t!("Liedje kiezen", "Choose a song")).clicked() {
            self.ask_song(false);
        }
    }

    /// Is je Launchpad er, en zo niet: wat doe je dan?
    fn launchpad_card(&mut self, ui: &mut egui::Ui, r: Rect) {
        let linked = self.status.device.is_some();
        let name = self.status.device.as_ref().map_or(t!("Geen Launchpad", "No Launchpad").to_string(), |d| d.model.name().to_string());
        let (dot, state, help) = match self.status.state {
            _ if !linked => (
                theme::FAINT(),
                t!("Niet verbonden", "Not connected").to_string(),
                t!("Sluit hem aan met USB. Zonder Launchpad speel je met je muis.", "Plug it in with USB. Without one, you can play with your mouse.").to_string(),
            ),
            LinkState::Ready | LinkState::Unverified => (theme::GOOD, t!("Verbonden", "Connected").to_string(), t!("Klaar om te spelen.", "Ready to play.").to_string()),
            s => (theme::WARN, s.label().to_string(), self.status.message.clone()),
        };
        ui.painter().rect(r, CornerRadius::same(theme::CARD_RADIUS + 2), theme::RAISED(), Stroke::new(1.0, theme::BORDER()), StrokeKind::Inside);
        let inner = r.shrink(16.0);
        // Aangesloten: precies de lichten die je Launchpad nu laat zien.
        let lit: Vec<(u8, u8, Rgb)> =
            if linked { Pad::all_grid().filter_map(|q| q.grid_pos().map(|(c, row)| (c, row, self.device_frame.get(q)))).filter(|x| x.2 != Rgb::BLACK).collect() } else { Vec::new() };
        let mini = Rect::from_min_size(inner.min, Vec2::splat(72.0));
        paint_device(ui.painter(), mini, &lit, if linked { 1.0 } else { 0.7 });
        let x = mini.right() + 14.0;
        let w = inner.right() - x;
        let mut t = ui.new_child(egui::UiBuilder::new().max_rect(Rect::from_min_size(pos2(x, inner.top() + 10.0), Vec2::new(w, 62.0))).id_salt("launchpad_name"));
        t.spacing_mut().item_spacing.y = 4.0;
        t.add(egui::Label::new(theme::strong(name).size(13.5)).wrap());
        theme::dot_label(&mut t, dot, state);
        let below = Rect::from_min_max(pos2(inner.left(), mini.bottom() + 12.0), pos2(inner.right(), inner.bottom() - theme::CONTROL_H - 8.0));
        let mut h = ui.new_child(egui::UiBuilder::new().max_rect(below).id_salt("launchpad_help"));
        h.add(egui::Label::new(theme::small_label(help)).wrap());
        let line = Rect::from_min_max(pos2(inner.left(), inner.bottom() - theme::CONTROL_H), inner.max);
        let mut b = ui.new_child(egui::UiBuilder::new().max_rect(line).id_salt("launchpad_button"));
        let text = if linked { t!("Launchpad instellen", "Launchpad settings") } else { t!("Hulp bij aansluiten", "Help connecting") };
        if theme::wide_button(&mut b, if linked { icon::SETTINGS } else { icon::INFO }, text, line.width()).clicked() {
            self.tab = Tab::Settings;
            self.settings_page = super::settings::SettingsPage::Launchpad;
        }
    }

    /// Vier manieren om iets te beginnen.
    fn quick_starts(&mut self, ui: &mut egui::Ui, w: f32) {
        let items = [
            (icon::RECORD, t!("Nieuwe cover opnemen", "Record a new cover"), t!("Speel een liedje zelf in", "Play a song in yourself")),
            (icon::SAMPLES, "Samples", t!("Klanken uit je liedjes", "Sounds from your songs")),
            (icon::STAGE, t!("Podium", "Stage"), t!("Spelen in het groot", "Play full screen")),
            (icon::FOLDER, t!("Launchpad-project", "Launchpad project"), t!("Openen en spelen", "Open and play")),
        ];
        const GAP: f32 = 12.0;
        const H: f32 = 64.0;
        let cols = if w >= 800.0 { 4 } else { 2 };
        let one = (w - GAP * (cols as f32 - 1.0)) / cols as f32;
        let rows = items.len().div_ceil(cols);
        let (area, _) = ui.allocate_exact_size(Vec2::new(w, H * rows as f32 + GAP * (rows as f32 - 1.0)), Sense::hover());
        let mut hit = None;
        for (k, (ic, name, sub)) in items.into_iter().enumerate() {
            let min = area.min + Vec2::new((k % cols) as f32 * (one + GAP), (k / cols) as f32 * (H + GAP));
            let r = Rect::from_min_size(min, Vec2::new(one, H));
            let resp = ui.interact(r, ui.scope_id().with(("start", k)), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
            resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, name));
            let hot = resp.hovered();
            let (tf, sf) = (FontId::new(13.5, theme::semibold()), FontId::proportional(12.0));
            let room = one - 72.0;
            let (name, sub) = (fit(ui, name, &tf, room), fit(ui, sub, &sf, room));
            let p = ui.painter();
            p.rect(
                r,
                CornerRadius::same(theme::CARD_RADIUS),
                if hot { theme::HOVER() } else { theme::RAISED() },
                Stroke::new(1.0, if hot { theme::BORDER_STRONG() } else { theme::BORDER() }),
                StrokeKind::Inside,
            );
            let c = pos2(r.left() + 32.0, r.center().y);
            p.rect_filled(Rect::from_center_size(c, Vec2::splat(36.0)), CornerRadius::same(theme::PILL + 2), if hot { theme::PRESSED() } else { theme::HOVER() });
            p.text(c, Align2::CENTER_CENTER, ic, FontId::proportional(16.0), if ic == icon::RECORD { theme::REC } else { theme::TEXT() });
            p.text(pos2(r.left() + 62.0, r.center().y - 9.0), Align2::LEFT_CENTER, name, tf, theme::TEXT());
            p.text(pos2(r.left() + 62.0, r.center().y + 10.0), Align2::LEFT_CENTER, sub, sf, theme::MUTED());
            if resp.clicked() {
                hit = Some(k);
            }
        }
        match hit {
            Some(0) => self.ask_song(true),
            Some(1) => self.tab = Tab::Samples,
            Some(2) => self.tab = Tab::Stage,
            Some(_) => self.tab = Tab::Projects,
            None => {}
        }
    }

    fn covers_shelf(&mut self, ui: &mut egui::Ui, w: f32, g: Tiles) {
        let cards: Vec<_> = self.profiles.iter().flatten().take(g.cols).cloned().collect();
        if cards.is_empty() {
            return;
        }
        if shelf_head(ui, w, t!("Jouw covers", "Your covers"), t!("Alle covers", "All covers")) {
            self.tab = Tab::Profiles;
        }
        let (row, _) = ui.allocate_exact_size(Vec2::new(w, g.size + TILE_TEXT), Sense::hover());
        let mut act = None;
        for (k, c) in cards.iter().enumerate() {
            if let Some(a) = self.cover_tile(ui, g.cell(row.min, k, TILE_TEXT), c, false) {
                act = Some((k, a));
            }
        }
        if let Some((k, a)) = act {
            self.cover_do(&cards[k], a);
        }
    }

    fn recent_shelf(&mut self, ui: &mut egui::Ui, w: f32, g: Tiles, recent: &[usize]) {
        if recent.is_empty() {
            return;
        }
        if shelf_head(ui, w, t!("Onlangs gespeeld", "Recently played"), t!("Alle muziek", "All music")) {
            self.tab = Tab::Library;
        }
        let (row, _) = ui.allocate_exact_size(Vec2::new(w, g.size + TILE_TEXT), Sense::hover());
        let mut act = None;
        for (k, &i) in recent.iter().take(g.cols).enumerate() {
            let (clicked, a) = self.track_tile(ui, g.cell(row.min, k, TILE_TEXT), i, false);
            // Klikken op het hoesje speelt meteen; kiezen heeft hier geen zin.
            if let Some(a) = a.or(clicked.then_some(Act::Play)) {
                act = Some((i, a));
            }
        }
        match act {
            Some((i, Act::Play)) => {
                let path = self.library.tracks[i].path.clone();
                let list = recent.iter().map(|i| self.library.tracks[*i].path.clone()).collect();
                self.player_toggle_track(&path, list);
            }
            Some((i, a)) => self.library_act(i, a),
            None => {}
        }
    }

    /// De eerste keer: nog geen muziek.
    fn welcome(&mut self, ui: &mut egui::Ui) {
        egui::ScrollArea::vertical().id_salt("welcome").auto_shrink([false, false]).show(ui, |ui| {
            let w = ui.available_width().min(780.0);
            let tall = 470.0;
            ui.add_space(((ui.available_height() - tall) / 2.0).max(8.0));
            ui.vertical_centered(|ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                let (r, _) = ui.allocate_exact_size(Vec2::splat(80.0), Sense::hover());
                theme::paint_logo(ui.painter(), r, true);
                ui.add_space(20.0);
                ui.label(RichText::new(t!("Welkom bij PadPlay", "Welcome to PadPlay")).size(28.0).family(theme::semibold()).color(theme::TEXT()));
                ui.add_space(8.0);
                ui.label(theme::dim(t!("Speel je eigen muziek op je Launchpad.", "Play your own music on your Launchpad.")).size(14.0));
                ui.add_space(24.0);
                if let Some(job) = &self.scan_job {
                    let n = job.progress.found.load(Ordering::Relaxed);
                    ui.add(egui::Spinner::new().size(20.0).color(theme::MUTED()));
                    ui.add_space(10.0);
                    let found = songs(n);
                    ui.label(theme::dim(if n == 0 { t!("Je muziek wordt gezocht…", "Looking for your music…").to_string() } else { tf!("{found} gevonden…", "{found} found…") }));
                    ui.add_space(14.0);
                } else {
                    // Er is wel een map, maar er staat niets in.
                    let folder = self.library.folder().and_then(|f| f.file_name()).map(|f| f.to_string_lossy().to_string());
                    if theme::header_button(ui, icon::FOLDER, if folder.is_some() { t!("Andere map kiezen", "Choose another folder") } else { t!("Muziekmap kiezen", "Choose music folder") }).clicked()
                    {
                        self.pick_music_folder();
                    }
                    ui.add_space(10.0);
                    ui.label(theme::small_label(match folder {
                        Some(f) => tf!("In de map {f} staan geen liedjes.", "There are no songs in the folder {f}."),
                        None => t!("Of sleep een map in dit venster.", "Or drop a folder into this window.").to_string(),
                    }));
                }
                ui.add_space(32.0);
                steps(ui, w);
                ui.add_space(20.0);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    let id = ui.scope_id().with("w");
                    let last: f32 = ui.ctx().data(|d| d.get_temp(id)).unwrap_or(300.0);
                    ui.add_space(((ui.available_width() - last) / 2.0).max(0.0));
                    let from = ui.cursor().left();
                    if theme::button(ui, icon::SAMPLES, t!("Eerst Samples bekijken", "Look at Samples first")).clicked() {
                        self.tab = Tab::Samples;
                    }
                    if theme::button(ui, icon::FOLDER, t!("Launchpad-project openen", "Open a Launchpad project")).clicked() {
                        self.tab = Tab::Projects;
                    }
                    // De knoppen staan in het midden, hoe lang de tekst in deze taal ook is.
                    let now = ui.min_rect().right() - from;
                    ui.ctx().data_mut(|d| d.insert_temp(id, now));
                });
            });
        });
    }
}

/// Hoe het werkt, in drie stappen.
fn steps(ui: &mut egui::Ui, w: f32) {
    let items = [
        (t!("Kies je muziek", "Choose your music"), t!("PadPlay vindt al je liedjes.", "PadPlay finds all your songs.")),
        (t!("Maak een cover", "Make a cover"), t!("Het liedje wordt in stukjes geknipt voor je pads.", "The song is cut into slices for your pads.")),
        (t!("Speel", "Play"), t!("De lichten wijzen je de weg.", "The lights show you the way.")),
    ];
    const GAP: f32 = 12.0;
    let one = (w - GAP * 2.0) / 3.0;
    let (area, _) = ui.allocate_exact_size(Vec2::new(w, 100.0), Sense::hover());
    for (k, (head, text)) in items.into_iter().enumerate() {
        let r = Rect::from_min_size(area.min + Vec2::new(k as f32 * (one + GAP), 0.0), Vec2::new(one, area.height()));
        ui.painter().rect(r, CornerRadius::same(theme::CARD_RADIUS), theme::RAISED(), Stroke::new(1.0, theme::BORDER()), StrokeKind::Inside);
        let c = r.min + Vec2::new(28.0, 28.0);
        ui.painter().circle_filled(c, 12.0, theme::PRESSED());
        ui.painter().text(c, Align2::CENTER_CENTER, (k + 1).to_string(), FontId::new(12.5, theme::semibold()), theme::TEXT());
        ui.painter().text(pos2(r.left() + 48.0, c.y), Align2::LEFT_CENTER, head, FontId::new(13.5, theme::semibold()), theme::TEXT());
        let body = Rect::from_min_max(pos2(r.left() + 16.0, r.top() + 48.0), r.max - Vec2::new(14.0, 8.0));
        let mut b = ui.new_child(egui::UiBuilder::new().max_rect(body).layout(egui::Layout::top_down(egui::Align::Min)).id_salt(("step", k)));
        b.add(egui::Label::new(theme::small_label(text)).wrap());
    }
}

/// Kop boven een rij tegels, met rechts een doorklik; true = geklikt.
fn shelf_head(ui: &mut egui::Ui, w: f32, title: &str, link: &str) -> bool {
    ui.add_space(24.0);
    let (r, _) = ui.allocate_exact_size(Vec2::new(w, 24.0), Sense::hover());
    ui.painter().text(pos2(r.left() + 2.0, r.center().y), Align2::LEFT_CENTER, title, FontId::new(15.0, theme::semibold()), theme::TEXT());
    let g = ui.painter().layout_no_wrap(link.to_string(), FontId::proportional(12.5), theme::MUTED());
    let at = Rect::from_min_max(pos2(r.right() - g.size().x - 28.0, r.top()), r.max);
    let resp = ui.interact(at, ui.scope_id().with(("shelf", title)), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, link));
    let col = if resp.hovered() { theme::TEXT() } else { theme::MUTED() };
    if resp.hovered() {
        ui.painter().rect_filled(at, CornerRadius::same(theme::PILL), theme::HOVER());
    }
    ui.painter().text(pos2(at.left() + 8.0, at.center().y), Align2::LEFT_CENTER, link, FontId::proportional(12.5), col);
    ui.painter().text(pos2(at.right() - 10.0, at.center().y), Align2::CENTER_CENTER, icon::CHEVRON_RIGHT, FontId::proportional(8.0), col);
    ui.add_space(10.0);
    resp.clicked()
}
