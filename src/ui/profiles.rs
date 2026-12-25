//! Covers: al je eigen covers van liedjes op één plek, met eigen namen, mappen, favorieten en een
//! prullenbak. Een cover is jouw indeling van een liedje (pads, kleuren, lichten).

use super::editor::StudioTab;
use super::library::{TILE_TEXT, Tiles, bar, fit, list_name, menu_width, nothing_found, paint_check, paint_heart, paint_opening, search};
use super::shell::{Dragged, GroupEvent, NameOf, Undo};
use super::theme::{self, icon};
use super::{App, Tab};
use crate::config::CoverSort;
use crate::device::Rgb;
use crate::song::{SongMap, Versions};
use eframe::egui::{self, Align2, Color32, CornerRadius, FontId, Rect, Sense, Vec2, pos2};
use std::collections::HashSet;
use std::path::PathBuf;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ProfileAction {
    /// Lege Launchpad voor dit liedje.
    NewBlank,
    /// Ook leeg, maar een cover waar nog niets op staat wordt opnieuw gebruikt.
    Empty,
    /// Lege Launchpad, klaar om het liedje live in te spelen.
    Record,
    /// Een bestaande versie openen.
    Open { version: usize, tab: Tab },
}

/// Welke cover: het liedje en de plek in zijn lijst.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct CoverId {
    pub key: String,
    pub version: usize,
}

#[derive(Clone, Debug)]
pub struct ProfileCard {
    pub path: PathBuf,
    pub key: String,
    pub version: usize,
    pub name: String,
    pub song: String,
    /// Wat er op het kaartje staat: je eigen naam met het liedje eronder, of (zolang hij gewoon
    /// "Cover 1" heet) het liedje met "Cover 1" eronder.
    pub head: String,
    pub sub: String,
    pub created: u64,
    pub folder: Option<u32>,
    pub favorite: bool,
    /// Kleuren op de eerste pagina: (kolom, rij vanaf boven, kleur).
    pub preview: Vec<(u8, u8, Rgb)>,
    pub placed: usize,
    pub total: usize,
    /// De cover waar je bij dit liedje het laatst mee bezig was.
    pub active: bool,
}

impl ProfileCard {
    fn id(&self) -> CoverId {
        CoverId { key: self.key.clone(), version: self.version }
    }
}

/// Welke covers je nu ziet.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CoverView {
    #[default]
    All,
    Favorites,
    Folder(u32),
    /// Nog niet in een map.
    Loose,
    Trash,
}

/// Stand van het scherm Covers.
#[derive(Default)]
pub struct CoverScreen {
    view: CoverView,
    search: String,
    marked: HashSet<CoverId>,
    /// Krijgt nu een andere naam: welke, de tekst en of het veld net open is.
    naming: Option<(CoverId, String, bool)>,
    /// Onlangs verwijderd (nieuwste eerst).
    trash: Vec<ProfileCard>,
    /// "Prullenbak legen" vraagt het één keer na.
    confirm_empty: bool,
    /// Na het kiezen van een liedje meteen naar Opnemen, in plaats van naar de Indeling.
    pub(super) record: bool,
}

/// Wat je met een cover doet.
pub(super) enum Act {
    Open(Tab),
    Mark,
    Rename,
    Duplicate,
    Blank,
    Video,
    Favorite,
    /// Naar een map (None = uit de map).
    Move(Option<u32>),
    MoveNew,
    Delete,
    Restore,
    Purge,
}

impl App {
    /// Alle covers van alle liedjes in de bibliotheek, en wat er onlangs verwijderd is.
    fn build_profiles(&self) -> (Vec<ProfileCard>, Vec<ProfileCard>) {
        let dir = crate::util::sub_dir("versions");
        let Ok(rd) = std::fs::read_dir(&dir) else { return Default::default() };
        let keys: std::collections::HashMap<String, usize> = self.library.tracks.iter().enumerate().map(|(i, t)| (crate::util::key_from(&t.path, t.size, t.mtime), i)).collect();
        let (mut out, mut trash) = (Vec::new(), Vec::new());
        for e in rd.flatten() {
            let p = e.path();
            if p.extension().is_none_or(|x| x != "json") {
                continue;
            }
            let Some(key) = p.file_stem().map(|s| s.to_string_lossy().to_string()) else { continue };
            let Some(&ti) = keys.get(&key) else { continue };
            let track = &self.library.tracks[ti];
            let versions = Versions::load(&key);
            out.extend(versions.list.iter().enumerate().map(|(i, v)| ProfileCard { active: versions.active == Some(i), ..card(v, track, &key, i) }));
            trash.extend(versions.trash.iter().enumerate().map(|(i, v)| card(v, track, &key, i)));
        }
        for v in [&mut out, &mut trash] {
            v.sort_by(|a, b| b.created.cmp(&a.created).then(a.name.cmp(&b.name)));
        }
        (out, trash)
    }

    /// Het overzicht bijwerken als er iets veranderd is.
    pub(super) fn load_profiles(&mut self) {
        if self.profiles.is_none() {
            let (cards, trash) = self.build_profiles();
            self.profiles = Some(cards);
            self.cover_ui.trash = trash;
            // Plekken in de lijst kunnen verschoven zijn: oude keuzes kloppen dan niet meer.
            self.cover_ui.marked.clear();
        }
    }

    /// De covers van een liedje aanpassen, ook als dat liedje niet geladen is.
    pub(super) fn edit_covers(&mut self, key: &str, f: impl FnOnce(&mut Versions)) {
        if self.game.song.as_ref().is_some_and(|s| s.key == key) {
            f(&mut self.versions);
            self.save_versions();
        } else {
            let mut v = Versions::load(key);
            f(&mut v);
            v.save(key);
        }
        self.profiles = None;
    }

    /// Een liedje laden (als dat nog niet zo is) en dan iets met zijn cover doen.
    pub(super) fn start_profile(&mut self, path: PathBuf, action: ProfileAction) {
        self.picked = Some(path.clone());
        self.player_pause();
        let loaded = self.load_job.is_none() && self.current_path.as_ref() == Some(&path) && self.game.song.is_some();
        if loaded {
            self.run_profile_action(action);
            return;
        }
        let Some(i) = self.library.find(&path) else {
            self.toast_bad(t!("Dit liedje staat niet meer in de bibliotheek", "This song is no longer in your music"));
            return;
        };
        self.pending_profile = Some((path, action));
        self.selected = Some(i);
        self.load_track(i, false);
    }

    pub(super) fn run_profile_action(&mut self, action: ProfileAction) {
        match action {
            ProfileAction::NewBlank => self.new_blank_profile(),
            ProfileAction::Record => self.new_blank_version(),
            ProfileAction::Empty => match self.versions.list.iter().position(|v| v.map.is_blank()) {
                Some(i) => {
                    let now = self.now();
                    self.settle_recording(now);
                    if self.versions.active != Some(i) {
                        self.protect_unsaved();
                        self.activate_version(Some(i));
                    }
                    self.game.stop();
                    self.tab = Tab::Studio;
                    self.editor.sub = StudioTab::Arrange;
                }
                None => self.new_blank_profile(),
            },
            ProfileAction::Open { version, tab } => {
                if self.versions.active != Some(version) && version < self.versions.list.len() {
                    self.activate_version(Some(version));
                }
                // Vanaf het kaartje meteen spelen, zonder eerst de kiezer.
                self.stage.direct = tab == Tab::Stage;
                self.tab = tab;
            }
        }
    }

    /// Lege Launchpad voor het geladen liedje: alle stukjes liggen klaar, nog op geen enkele pad.
    pub(super) fn new_blank_profile(&mut self) {
        let now = self.now();
        self.settle_recording(now);
        self.protect_unsaved();
        let Some(s) = &self.game.song else { return };
        let m = SongMap::blank(&s.analysis, self.cfg.difficulty);
        let name = self.versions.next_name();
        let i = self.versions.add(name.clone(), m.clone());
        // Begonnen vanuit een map? Dan hoort hij daar ook.
        if let (Tab::Profiles, CoverView::Folder(f)) = (self.tab, self.cover_ui.view) {
            self.versions.list[i].folder = Some(f);
        }
        self.apply_map(m);
        self.save_versions();
        self.game.stop();
        self.tab = Tab::Studio;
        self.editor.sub = StudioTab::Arrange;
        self.editor.selected_slice = Some(0);
        self.editor.selected_group = self.game.song.as_ref().and_then(|s| s.map.slices.first()).map(|s| s.group);
        self.toast_good(tf!("'{name}': lege Launchpad · kies een stukje en klik op een pad", "'{name}': empty Launchpad · pick a slice and click a pad"));
    }

    // ---------- browser ----------

    pub(super) fn covers_browser(&mut self, ui: &mut egui::Ui) {
        self.load_profiles();
        theme::browser_heading(ui, t!("Je covers", "Your covers"));
        let cards = self.profiles.as_deref().unwrap_or_default();
        let known = |f: Option<u32>| f.filter(|id| self.cfg.cover_folders.iter().any(|x| x.id == *id));
        let mut rows = vec![
            (CoverView::All, icon::LIBRARY, t!("Alle covers", "All covers"), cards.len()),
            (CoverView::Favorites, icon::HEART, t!("Favorieten", "Favourites"), cards.iter().filter(|c| c.favorite).count()),
        ];
        if !self.cfg.cover_folders.is_empty() {
            rows.push((CoverView::Loose, icon::INBOX, t!("Zonder map", "No folder"), cards.iter().filter(|c| known(c.folder).is_none()).count()));
        }
        let folders: Vec<(u32, String, usize)> = self.cfg.cover_folders.iter().map(|f| (f.id, f.name.clone(), cards.iter().filter(|c| c.folder == Some(f.id)).count())).collect();
        let mut act: Option<(Vec<CoverId>, Act)> = None;
        let mut view = self.cover_ui.view;
        for (v, ic, name, n) in rows {
            let r = theme::browser_row(ui, ic, name, Some(n), view == v);
            if r.clicked() {
                view = v;
            }
            if v != CoverView::All
                && let Some(d) = theme::dropped::<Dragged>(ui, &r)
                && let Dragged::Covers(ids) = &*d
            {
                act = Some((ids.clone(), if v == CoverView::Favorites { Act::Favorite } else { Act::Move(None) }));
            }
        }
        ui.add_space(10.0);
        let selected = if let CoverView::Folder(id) = view { Some(id) } else { None };
        match self.group_list(ui, NameOf::CoverFolder, &folders, selected) {
            Some(GroupEvent::Select(id)) => view = CoverView::Folder(id),
            Some(GroupEvent::Dropped(id, d)) => {
                if let Dragged::Covers(ids) = &*d {
                    act = Some((ids.clone(), Act::Move(Some(id))));
                }
            }
            None => {}
        }
        if !self.cover_ui.trash.is_empty() || view == CoverView::Trash {
            ui.add_space(10.0);
            let r = theme::browser_row(ui, icon::DELETE, t!("Onlangs verwijderd", "Recently deleted"), Some(self.cover_ui.trash.len()), view == CoverView::Trash);
            if r.clicked() {
                view = CoverView::Trash;
            }
            if let Some(d) = theme::dropped::<Dragged>(ui, &r)
                && let Dragged::Covers(ids) = &*d
            {
                act = Some((ids.clone(), Act::Delete));
            }
        }
        if view != self.cover_ui.view {
            self.cover_ui.view = view;
            self.cover_ui.marked.clear();
            self.cover_ui.confirm_empty = false;
        }
        if let Some((ids, a)) = act {
            self.cover_act(ids, a);
        }
    }

    /// De covers van deze weergave: gefilterd, gezocht en gesorteerd.
    fn shown_covers(&self) -> Vec<ProfileCard> {
        let ui = &self.cover_ui;
        let words: Vec<String> = ui.search.split_whitespace().map(str::to_lowercase).collect();
        let folders = &self.cfg.cover_folders;
        let all: &[ProfileCard] = if ui.view == CoverView::Trash { &ui.trash } else { self.profiles.as_deref().unwrap_or_default() };
        let mut v: Vec<ProfileCard> = all
            .iter()
            .filter(|c| match ui.view {
                CoverView::All | CoverView::Trash => true,
                CoverView::Favorites => c.favorite,
                CoverView::Folder(id) => c.folder == Some(id),
                CoverView::Loose => !folders.iter().any(|f| c.folder == Some(f.id)),
            })
            .filter(|c| {
                let t = format!("{} {}", c.name, c.song).to_lowercase();
                words.iter().all(|w| t.contains(w.as_str()))
            })
            .cloned()
            .collect();
        match self.cfg.cover_sort {
            _ if ui.view == CoverView::Trash => {}
            CoverSort::Newest => {}
            CoverSort::Name => v.sort_by_cached_key(|c| c.head.to_lowercase()),
            CoverSort::Song => v.sort_by_cached_key(|c| (c.song.to_lowercase(), c.name.to_lowercase())),
        }
        v
    }

    // ---------- scherm ----------

    pub(super) fn profiles_view(&mut self, ui: &mut egui::Ui) {
        self.load_profiles();
        // De map waarin je keek kan weg zijn.
        if let CoverView::Folder(id) = self.cover_ui.view
            && !self.cfg.cover_folders.iter().any(|f| f.id == id)
        {
            self.cover_ui.view = CoverView::All;
        }
        let cards = self.shown_covers();
        let new_cover = self.covers_header(ui, cards.len());
        ui.add_space(12.0);
        let trash = self.cover_ui.view == CoverView::Trash;
        let empty = self.profiles.as_ref().is_none_or(|p| p.is_empty());
        if cards.is_empty() {
            let (head, text) = match self.cover_ui.view {
                _ if !self.cover_ui.search.is_empty() => nothing_found(),
                CoverView::Trash => (t!("Niets verwijderd", "Nothing deleted"), t!("Verwijderde covers kun je hier terughalen.", "Covers you delete can be restored here.")),
                _ if empty => {
                    (t!("Nog geen covers", "No covers yet"), t!("Kies een liedje bij Nieuwe cover en zet de stukjes op je pads.", "Choose New cover, pick a song and put its slices on your pads."))
                }
                CoverView::Favorites => (t!("Nog geen favorieten", "No favourites yet"), t!("Wijs een cover aan en klik op het hartje.", "Point at a cover and click the heart.")),
                CoverView::Folder(_) => {
                    (t!("Deze map is nog leeg", "This folder is empty"), t!("Sleep er covers naartoe, of klik met rechts op een cover.", "Drag covers onto it, or right-click a cover."))
                }
                CoverView::All | CoverView::Loose => (t!("Alles staat in een map", "Everything is in a folder"), ""),
            };
            theme::empty_hint(ui, icon::GRID, head, text);
        }
        let mut act: Option<(ProfileCard, Act)> = None;
        if !cards.is_empty() {
            act = self.cover_grid(ui, &cards, trash);
        }
        if new_cover {
            self.ask_song(false);
        }
        if let Some((c, a)) = act {
            self.cover_do(&c, a);
        }
        let typing = theme::typing(ui.ctx());
        if !typing && !self.cover_ui.marked.is_empty() {
            if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                self.cover_ui.marked.clear();
            } else if ui.input(|i| i.key_pressed(egui::Key::Delete)) {
                let ids = self.cover_ui.marked.iter().cloned().collect();
                self.cover_act(ids, Act::Delete);
            }
        }
        self.song_picker(ui.ctx());
    }

    /// Een cover beginnen: eerst kiezen welk liedje. `record` = daarna meteen inspelen.
    pub(super) fn ask_song(&mut self, record: bool) {
        if self.library.tracks.is_empty() {
            self.toast_info(t!("Kies eerst je muziekmap", "Choose your music folder first"));
        } else {
            self.cover_ui.record = record;
            self.profile_pick = Some(String::new());
        }
    }

    /// Een handeling op een kaartje. Meerdere gekozen? Dan geldt het voor allemaal, als dit er een van is.
    pub(super) fn cover_do(&mut self, c: &ProfileCard, a: Act) {
        let id = c.id();
        let many = self.cover_ui.marked.contains(&id) && matches!(a, Act::Favorite | Act::Move(_) | Act::MoveNew | Act::Delete);
        let ids = if many { self.cover_ui.marked.iter().cloned().collect() } else { vec![id] };
        self.cover_act(ids, a);
    }

    /// Kop van het scherm; true = er moet een nieuwe cover komen.
    fn covers_header(&mut self, ui: &mut egui::Ui, n: usize) -> bool {
        let trash = self.cover_ui.view == CoverView::Trash;
        let (mut left, mut right) = bar(ui);
        let tip = t!("Kies een liedje en begin met een lege Launchpad", "Pick a song and start with an empty Launchpad");
        let new_cover = theme::header_button(&mut right, icon::ADD, t!("Nieuwe cover", "New cover")).on_hover_text(tip).clicked();
        let sort_w = menu_width(&left, CoverSort::ALL.map(CoverSort::name));
        let room = right.min_rect().left() - left.min_rect().left() - if trash { 16.0 } else { sort_w + 24.0 };
        search(&mut left, room, &mut self.cover_ui.search, t!("Zoek cover of liedje", "Search cover or song"));
        if !trash {
            let mut sort = self.cfg.cover_sort;
            theme::dropdown(&mut left, "cover_sort", sort.name(), sort_w, |ui| {
                for s in CoverSort::ALL {
                    ui.selectable_value(&mut sort, s, s.name());
                }
            });
            self.cfg.cover_sort = sort;
        }
        ui.add_space(8.0);
        let (left, mut right) = bar(ui);
        let marked = self.cover_ui.marked.len();
        if marked > 0 {
            // Meerdere gekozen: wat je ermee kunt.
            let mut act = None;
            if theme::icon_button_sized(&mut right, icon::CLOSE, t!("Klaar (Esc)", "Done (Esc)"), theme::CONTROL_H, false).clicked() {
                self.cover_ui.marked.clear();
            }
            if theme::button(&mut right, icon::DELETE, t!("Verwijderen", "Delete")).clicked() {
                act = Some(Act::Delete);
            }
            let b = theme::button(&mut right, icon::FOLDER, t!("Verplaatsen", "Move"));
            egui::Popup::menu(&b).show(|ui| act = move_menu(ui, &self.cfg.cover_folders, None).or(act.take()));
            if theme::button(&mut right, icon::HEART, t!("Favoriet", "Favourite")).clicked() {
                act = Some(Act::Favorite);
            }
            list_name(&left, &right, &tf!("{marked} gekozen", "{marked} selected"), "");
            if let Some(a) = act {
                let ids = self.cover_ui.marked.iter().cloned().collect();
                self.cover_act(ids, a);
            }
            return new_cover;
        }
        let mut empty = false;
        if trash && n > 0 {
            let sure = self.cover_ui.confirm_empty;
            let text = if sure { t!("Zeker weten?", "Are you sure?") } else { t!("Alles voorgoed verwijderen", "Delete all for good") };
            if theme::button(&mut right, icon::DELETE, text).on_hover_text(t!("Deze covers zijn daarna echt weg", "These covers can't be brought back after this")).clicked() {
                empty = sure;
                self.cover_ui.confirm_empty = !sure;
            }
        }
        let title = match self.cover_ui.view {
            CoverView::All => t!("Alle covers", "All covers").to_string(),
            CoverView::Favorites => t!("Favorieten", "Favourites").into(),
            CoverView::Loose => t!("Zonder map", "No folder").into(),
            CoverView::Trash => t!("Onlangs verwijderd", "Recently deleted").into(),
            CoverView::Folder(id) => self.cfg.cover_folders.iter().find(|f| f.id == id).map(|f| f.name.clone()).unwrap_or_default(),
        };
        list_name(&left, &right, &title, &covers(n));
        if empty {
            let keys: HashSet<String> = self.cover_ui.trash.iter().map(|c| c.key.clone()).collect();
            for k in keys {
                self.edit_covers(&k, |v| v.trash.clear());
            }
            self.cover_ui.confirm_empty = false;
            self.toast_info(t!("Verwijderde covers zijn nu echt weg", "Deleted covers are gone for good"));
        }
        new_cover
    }

    /// Raster met covers.
    fn cover_grid(&mut self, ui: &mut egui::Ui, cards: &[ProfileCard], trash: bool) -> Option<(ProfileCard, Act)> {
        let mut act: Option<(ProfileCard, Act)> = None;
        let w = ui.available_width() - 4.0;
        let g = Tiles::fit(w, 168.0, 236.0);
        let row_h = g.size + TILE_TEXT + 18.0;
        ui.spacing_mut().item_spacing = Vec2::ZERO;
        egui::ScrollArea::vertical().id_salt("cover_grid").auto_shrink([false, false]).show_rows(ui, row_h, cards.len().div_ceil(g.cols), |ui, range| {
            for row in range {
                let (row_rect, _) = ui.allocate_exact_size(Vec2::new(w, row_h), Sense::hover());
                for col in 0..g.cols {
                    let Some(c) = cards.get(row * g.cols + col) else { break };
                    if let Some(a) = self.cover_tile(ui, g.cell(row_rect.min, col, TILE_TEXT), c, trash) {
                        act = Some((c.clone(), a));
                    }
                }
            }
        });
        act
    }

    /// Eén cover: het hoesje met een kleine Launchpad erop, de naam en het liedje. Klikken opent de
    /// Studio; bij aanwijzen staan er twee knoppen: Studio en Podium.
    pub(super) fn cover_tile(&mut self, ui: &mut egui::Ui, cell: Rect, c: &ProfileCard, trash: bool) -> Option<Act> {
        let id = c.id();
        // Alleen op het scherm Covers kun je kiezen, slepen en op de naam klikken.
        let here = self.tab == Tab::Profiles && !trash;
        let art = Rect::from_min_size(cell.min, Vec2::splat(cell.width()));
        let resp = ui.interact(cell, ui.scope_id().with(("cover", trash, &id)), Sense::click_and_drag());
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, format!("{} – {}", c.head, c.sub)));
        let hovered = resp.hovered();
        let lift = ui.ctx().animate_bool_with_time(resp.id.with("h"), hovered, 0.12);
        let marked = here && self.cover_ui.marked.contains(&id);
        let round = CornerRadius::same(6);
        self.paint_art(ui, art, &c.path, &c.song);
        let p = ui.painter();
        let dim = if trash { 130.0 } else { 0.0 };
        p.rect_filled(art, round, Color32::from_black_alpha((dim + (120.0 - dim * 0.6) * lift) as u8));
        if marked {
            p.rect_stroke(art, round, egui::Stroke::new(2.0, theme::ACCENT()), egui::StrokeKind::Outside);
        }
        // De kleine Launchpad schuift omhoog om plaats te maken voor de knoppen.
        let buttons = if trash { 0.0 } else { lift };
        let mini = (art.width() * 0.42).round();
        let at = art.right_bottom() - Vec2::splat(10.0 + mini) - Vec2::new(0.0, 38.0 * buttons);
        paint_device(p, Rect::from_min_size(at, Vec2::splat(mini)), &c.preview, if trash { 0.5 } else { 1.0 });
        let over = |q: Rect| resp.hover_pos().is_some_and(|pp| q.contains(pp));
        let bw = (art.width() - 28.0) / 2.0;
        let button = |k: f32| Rect::from_min_size(pos2(art.left() + 10.0 + k * (bw + 8.0), art.bottom() - 40.0 + 6.0 * (1.0 - buttons)), Vec2::new(bw, 30.0));
        let (studio_r, stage_r) = (button(0.0), button(1.0));
        let mut heart_r = Rect::NOTHING;
        if !trash {
            if buttons > 0.01 {
                for (r, name, main) in [(studio_r, "Studio", true), (stage_r, t!("Podium", "Stage"), false)] {
                    let (fill, text) =
                        if main { (Color32::from_gray(if over(r) { 255 } else { 235 }), Color32::from_gray(20)) } else { (Color32::from_black_alpha(if over(r) { 235 } else { 190 }), Color32::WHITE) };
                    let r = if over(r) { r.expand(1.0) } else { r };
                    p.rect_filled(r, CornerRadius::same(theme::PILL), fill.gamma_multiply(buttons));
                    p.text(r.center(), Align2::CENTER_CENTER, name, FontId::new(12.5, theme::semibold()), text.gamma_multiply(buttons));
                }
            }
            heart_r = paint_heart(p, art, c.favorite, lift, &resp);
        } else if lift > 0.01 {
            p.text(art.center(), Align2::CENTER_CENTER, icon::UNDO, FontId::proportional(22.0), Color32::WHITE.gamma_multiply(lift));
        }
        if marked {
            paint_check(p, art);
        } else if c.placed < c.total && buttons > 0.01 {
            // Nog niet alles geplaatst: hoeveel er al staan.
            let g = p.layout_no_wrap(format!("{} / {}", c.placed, c.total), FontId::new(11.0, theme::semibold()), Color32::WHITE.gamma_multiply(buttons));
            let pill = Rect::from_min_size(art.min + Vec2::splat(8.0), g.size() + Vec2::new(14.0, 8.0));
            p.rect_filled(pill, CornerRadius::same(8), Color32::from_black_alpha((150.0 * buttons) as u8));
            p.galley(pill.center() - g.size() / 2.0, g, Color32::WHITE);
        }
        if self.opening(&c.path) {
            paint_opening(ui, art);
        }
        let (tf, sf) = (FontId::new(13.0, theme::semibold()), FontId::proportional(12.0));
        ui.painter().text(pos2(art.left(), art.bottom() + 34.0), Align2::LEFT_CENTER, fit(ui, &c.sub, &sf, art.width()), sf, theme::MUTED());
        // De naam, of het veld waarin je hem wijzigt.
        let name_r = Rect::from_min_size(pos2(art.left(), art.bottom() + 5.0), Vec2::new(art.width(), 22.0));
        if let Some((nid, text, fresh)) = self.cover_ui.naming.as_mut().filter(|n| n.0 == id && !trash) {
            match theme::name_field_at(ui, name_r.expand2(Vec2::new(0.0, 2.0)), "", text, fresh) {
                theme::Naming::Busy => {}
                theme::Naming::Cancel => self.cover_ui.naming = None,
                theme::Naming::Done => {
                    let (key, v, text) = (nid.key.clone(), nid.version, text.clone());
                    self.cover_ui.naming = None;
                    self.edit_covers(&key, |x| x.rename(v, &text));
                }
            }
            return None;
        }
        let name = fit(ui, &c.head, &tf, art.width());
        ui.painter().text(pos2(art.left(), art.bottom() + 16.0), Align2::LEFT_CENTER, name, tf, theme::TEXT());
        let mut act = None;
        if hovered {
            ui.ctx().set_cursor_icon(if over(name_r) && here { egui::CursorIcon::Text } else { egui::CursorIcon::PointingHand });
            if !trash && !theme::typing(ui.ctx()) && ui.input(|i| i.key_pressed(egui::Key::F2)) {
                act = Some(Act::Rename);
            }
        }
        if resp.clicked() {
            let m = ui.input(|i| i.modifiers);
            act = Some(if trash {
                Act::Restore
            } else if here && (m.command || m.shift || !self.cover_ui.marked.is_empty()) {
                Act::Mark
            } else if over(heart_r) {
                Act::Favorite
            } else if over(stage_r) {
                Act::Open(Tab::Stage)
            } else if over(name_r) && here {
                Act::Rename
            } else {
                Act::Open(Tab::Studio)
            });
        }
        if here && resp.drag_started() {
            resp.dnd_set_drag_payload(Dragged::Covers(if marked { self.cover_ui.marked.iter().cloned().collect() } else { vec![id] }));
        }
        let resp = if trash {
            resp.on_hover_text(t!("Klik om terug te zetten", "Click to restore"))
        } else if over(name_r) && here {
            resp.on_hover_text(t!("Naam wijzigen (F2)", "Rename (F2)"))
        } else {
            resp
        };
        resp.context_menu(|ui| act = self.cover_menu(ui, c, trash).or(act.take()));
        act
    }

    fn cover_menu(&self, ui: &mut egui::Ui, c: &ProfileCard, trash: bool) -> Option<Act> {
        let mut out = None;
        let mut item = |ui: &mut egui::Ui, ic: &str, text: &str, a: Act| {
            if ui.button(theme::icon_text(ic, text)).clicked() {
                out = Some(a);
                ui.close();
            }
        };
        ui.set_min_width(200.0);
        if trash {
            item(ui, icon::UNDO, t!("Terugzetten", "Restore"), Act::Restore);
            item(ui, icon::DELETE, t!("Voorgoed verwijderen", "Delete for good"), Act::Purge);
            return out;
        }
        let many = self.cover_ui.marked.len() > 1 && self.cover_ui.marked.contains(&c.id());
        if many {
            ui.label(theme::overline(&covers(self.cover_ui.marked.len())));
        } else {
            item(ui, icon::STUDIO, t!("Openen in Studio", "Open in Studio"), Act::Open(Tab::Studio));
            item(ui, icon::STAGE, t!("Op het Podium", "On stage"), Act::Open(Tab::Stage));
            if self.cfg.play_tab {
                item(ui, icon::GAME, t!("Openen in Spelen", "Open in Play"), Act::Open(Tab::Play));
            }
            ui.separator();
            item(ui, icon::EDIT, t!("Naam wijzigen  (F2)", "Rename  (F2)"), Act::Rename);
            item(ui, icon::COPY, t!("Dupliceren", "Duplicate"), Act::Duplicate);
            item(ui, icon::ADD, t!("Nieuwe cover van dit liedje", "New cover of this song"), Act::Blank);
            item(ui, icon::EXPORT, t!("Als video bewaren", "Save as video"), Act::Video);
            ui.separator();
        }
        let text = if c.favorite { t!("Uit favorieten", "Remove from favourites") } else { t!("Aan favorieten toevoegen", "Add to favourites") };
        item(ui, if c.favorite { icon::HEART_FILL } else { icon::HEART }, text, Act::Favorite);
        let mut moved = None;
        ui.menu_button(theme::icon_text(icon::FOLDER, t!("Verplaatsen naar", "Move to")), |ui| moved = move_menu(ui, &self.cfg.cover_folders, c.folder));
        if !many && self.tab == Tab::Profiles {
            item(ui, icon::CHECK, t!("Selecteren", "Select"), Act::Mark);
        }
        ui.separator();
        item(ui, icon::DELETE, t!("Verwijderen", "Delete"), Act::Delete);
        moved.or(out)
    }

    fn cover_act(&mut self, ids: Vec<CoverId>, a: Act) {
        let find = |app: &App, id: &CoverId| app.profiles.iter().flatten().find(|c| c.id() == *id).cloned();
        let Some(first) = ids.first().cloned() else { return };
        match a {
            Act::Open(tab) => {
                if let Some(c) = find(self, &first) {
                    self.start_profile(c.path, ProfileAction::Open { version: c.version, tab });
                }
            }
            Act::Blank => {
                if let Some(c) = find(self, &first) {
                    self.start_profile(c.path, ProfileAction::NewBlank);
                }
            }
            Act::Video => {
                if let Some(c) = find(self, &first) {
                    self.video_of_cover(&c.path, c.version);
                }
            }
            Act::Mark => {
                if !self.cover_ui.marked.remove(&first) {
                    self.cover_ui.marked.insert(first);
                }
            }
            Act::Rename => {
                if let Some(c) = find(self, &first) {
                    self.cover_ui.naming = Some((first, c.name, true));
                }
            }
            Act::Duplicate => self.edit_covers(&first.key, |v| {
                // De kopie is er, maar wat je aan het maken was blijft open.
                let active = v.active;
                v.duplicate(first.version);
                v.active = active;
            }),
            Act::Favorite => {
                let on = ids.iter().any(|id| find(self, id).is_some_and(|c| !c.favorite));
                self.change_covers(&ids, |v| v.favorite = on);
            }
            Act::Move(to) => {
                self.change_covers(&ids, |v| v.folder = to);
                let name = to.and_then(|id| self.cfg.cover_folders.iter().find(|f| f.id == id)).map(|f| f.name.clone());
                let what = covers(ids.len());
                self.toast_good(match name {
                    Some(f) => tf!("{what} naar '{f}' verplaatst", "{what} moved to '{f}'"),
                    None => tf!("{what} uit de map gehaald", "{what} taken out of the folder"),
                });
            }
            Act::MoveNew => {
                let id = crate::config::add_folder(&mut self.cfg.cover_folders, t!("Nieuwe map", "New folder"));
                self.change_covers(&ids, |v| v.folder = Some(id));
                // De naam typ je in de lijst links van Covers.
                self.tab = Tab::Profiles;
                self.start_naming(NameOf::CoverFolder, id);
            }
            Act::Delete => self.discard_covers(ids),
            Act::Restore | Act::Purge => {
                let back = matches!(a, Act::Restore);
                self.edit_covers(&first.key, |v| {
                    if back {
                        v.restore(first.version);
                    } else if first.version < v.trash.len() {
                        v.trash.remove(first.version);
                    }
                });
                self.toast_good(if back { t!("Teruggezet", "Restored") } else { t!("Voorgoed verwijderd", "Deleted for good") });
            }
        }
    }

    /// Iets aan een aantal covers veranderen (map, favoriet).
    fn change_covers(&mut self, ids: &[CoverId], f: impl Fn(&mut crate::song::versions::Version)) {
        for id in ids {
            self.edit_covers(&id.key, |v| {
                if let Some(c) = v.list.get_mut(id.version) {
                    f(c);
                }
            });
        }
    }

    /// Covers naar de prullenbak, met een knop om het terug te draaien.
    fn discard_covers(&mut self, mut ids: Vec<CoverId>) {
        // Van achter naar voren, zodat de plekken van de rest blijven kloppen.
        ids.sort_by(|a, b| b.version.cmp(&a.version).then(a.key.cmp(&b.key)));
        let name = self.profiles.iter().flatten().find(|c| Some(c.id()) == ids.first().cloned()).map(|c| c.name.clone()).unwrap_or_default();
        for id in &ids {
            if self.game.song.as_ref().is_some_and(|s| s.key == id.key) {
                self.delete_cover(id.version);
            } else {
                self.edit_covers(&id.key, |v| v.discard(id.version));
            }
        }
        self.profiles = None;
        let text = if ids.len() == 1 { tf!("'{name}' verwijderd", "'{name}' deleted") } else { tf!("{} covers verwijderd", "{} covers deleted", ids.len()) };
        self.toast_undo(text, Undo::Covers(ids.into_iter().map(|i| i.key).collect()));
    }

    /// Venster: eerst een liedje kiezen voor een nieuwe cover.
    pub(super) fn song_picker(&mut self, ctx: &egui::Context) {
        let Some(mut query) = self.profile_pick.take() else { return };
        let record = self.cover_ui.record;
        let mut chosen: Option<usize> = None;
        let mut cancel = false;
        let resp = theme::modal(ctx, "padplay_profile_pick").show(ctx, |ui| {
            ui.set_width(480.0);
            ui.label(theme::strong(t!("Van welk liedje maak je een cover?", "Which song do you want to cover?")).size(16.0));
            ui.add_space(2.0);
            ui.label(theme::small_label(if record {
                t!("Daarna speel je het live in op een lege Launchpad.", "Then you play it live on an empty Launchpad.")
            } else {
                t!("Je begint met een lege Launchpad en zet de stukjes zelf op de pads.", "You start with an empty Launchpad and put the slices on the pads yourself.")
            }));
            ui.add_space(12.0);
            let search = theme::search_field(ui, &mut query, t!("Zoek titel of artiest", "Search title or artist"));
            if !search.has_focus() && query.is_empty() {
                search.request_focus();
            }
            let hits = self.library.search(&query);
            ui.add_space(8.0);
            let row_h = 48.0;
            let height = (ctx.content_rect().height() - 280.0).clamp(150.0, 400.0);
            egui::ScrollArea::vertical().max_height(height).min_scrolled_height(height).auto_shrink([false, false]).show_rows(ui, row_h, hits.len(), |ui, range| {
                ui.spacing_mut().item_spacing.y = 0.0;
                let w = ui.available_width();
                for row in range {
                    let t = self.library.tracks[hits[row]].clone();
                    let (r, resp) = ui.allocate_exact_size(Vec2::new(w, row_h), Sense::click());
                    if resp.hovered() {
                        ui.painter().rect_filled(r, CornerRadius::same(theme::PILL), theme::HOVER());
                    }
                    self.paint_art(ui, Rect::from_center_size(pos2(r.left() + 26.0, r.center().y), Vec2::splat(36.0)), &t.path, &t.title);
                    let (tf, af) = (FontId::new(13.5, theme::semibold()), FontId::proportional(12.0));
                    let title = fit(ui, &t.title, &tf, w - 66.0);
                    let artist = fit(ui, super::library::artist_of(&t), &af, w - 66.0);
                    ui.painter().text(pos2(r.left() + 54.0, r.center().y - 8.0), Align2::LEFT_CENTER, title, tf, theme::TEXT());
                    ui.painter().text(pos2(r.left() + 54.0, r.center().y + 9.0), Align2::LEFT_CENTER, artist, af, theme::MUTED());
                    if resp.clicked() {
                        chosen = Some(hits[row]);
                    }
                }
            });
            if hits.is_empty() {
                ui.label(theme::dim(nothing_found().0));
            }
            if ui.input(|i| i.key_pressed(egui::Key::Enter))
                && let Some(&first) = hits.first()
            {
                chosen = Some(first);
            }
            ui.add_space(12.0);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                cancel = theme::button(ui, icon::CLOSE, t!("Annuleren", "Cancel")).clicked();
            });
        });
        if let Some(path) = chosen.map(|i| self.library.tracks[i].path.clone()) {
            self.start_profile(path, if record { ProfileAction::Record } else { ProfileAction::NewBlank });
        } else if !resp.should_close() && !cancel {
            self.profile_pick = Some(query);
        }
    }
}

/// "1 cover", "12 covers".
fn covers(n: usize) -> String {
    crate::i18n::count(n, "cover", "covers")
}

/// De gekleurde pads op de eerste pagina.
pub(super) fn pads_of(m: &SongMap) -> Vec<(u8, u8, Rgb)> {
    m.groups_on_page(0).filter_map(|(_, g)| g.pad.grid_pos().map(|(c, r)| (c, r, g.color))).collect()
}

/// Menu met je mappen, om iets in een map te zetten.
fn move_menu(ui: &mut egui::Ui, folders: &[crate::config::Folder], now: Option<u32>) -> Option<Act> {
    let mut out = None;
    for f in folders {
        if ui.add_enabled(now != Some(f.id), egui::Button::new(theme::icon_text(icon::FOLDER, &f.name))).clicked() {
            out = Some(Act::Move(Some(f.id)));
        }
    }
    if ui.button(theme::icon_text(icon::ADD, t!("Nieuwe map", "New folder"))).clicked() {
        out = Some(Act::MoveNew);
    }
    if now.is_some() && ui.button(theme::icon_text(icon::CLOSE, t!("Uit de map halen", "Take out of folder"))).clicked() {
        out = Some(Act::Move(None));
    }
    if out.is_some() {
        ui.close();
    }
    out
}

fn card(v: &crate::song::versions::Version, t: &crate::song::library::Track, key: &str, version: usize) -> ProfileCard {
    let m = &v.map;
    let name = crate::song::versions::display_name(&v.name);
    let auto = name.strip_prefix("Cover ").is_some_and(|n| n.parse::<u32>().is_ok());
    let (head, sub) = match (auto, t.artist.is_empty()) {
        (true, true) => (t.title.clone(), name.clone()),
        (true, false) => (t.title.clone(), format!("{name} · {}", t.artist)),
        (false, _) => (name.clone(), t.display()),
    };
    ProfileCard {
        path: t.path.clone(),
        key: key.to_string(),
        version,
        name,
        song: t.display(),
        head,
        sub,
        created: v.created,
        folder: v.folder,
        favorite: v.favorite,
        preview: pads_of(m),
        placed: m.groups.iter().filter(|g| g.placed()).count(),
        total: m.groups.len(),
        active: false,
    }
}

/// Mini-Launchpad op een kaartje. `dim` < 1 = gedoofd (prullenbak).
pub(super) fn paint_device(p: &egui::Painter, r: Rect, colors: &[(u8, u8, Rgb)], dim: f32) {
    let s = r.width();
    p.rect(r, CornerRadius::same((s * 0.09).clamp(5.0, 14.0) as u8), theme::DEVICE(), egui::Stroke::new(1.0, Color32::from_white_alpha(28)), egui::StrokeKind::Inside);
    let inner = r.shrink(s * 0.07);
    let gap = (s * 0.018).max(1.0);
    let pad = (inner.width() - gap * 7.0) / 8.0;
    for row in 0..8u8 {
        for col in 0..8u8 {
            let min = inner.min + Vec2::new(f32::from(col), f32::from(row)) * (pad + gap);
            let c = colors.iter().find(|(c, rr, _)| *c == col && *rr == row).map(|(_, _, c)| theme::led(*c)).unwrap_or(theme::DEVICE_PAD);
            p.rect_filled(Rect::from_min_size(min, Vec2::splat(pad)), CornerRadius::same((pad * 0.2).round() as u8), c.gamma_multiply(dim));
        }
    }
}
