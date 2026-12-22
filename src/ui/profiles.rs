//! Covers: al je eigen covers van liedjes op één plek, met eigen namen, mappen, favorieten en een
//! prullenbak. Een cover is jouw indeling van een liedje (pads, kleuren, lichten).

use super::editor::StudioTab;
use super::shell::{Dragged, GroupEvent, NameOf, Undo};
use super::theme::{self, icon};
use super::{App, Tab};
use crate::config::CoverSort;
use crate::device::Rgb;
use crate::song::{SongMap, Versions};
use eframe::egui::{self, Align2, Color32, CornerRadius, FontId, Pos2, Rect, Sense, Vec2};
use std::collections::HashSet;
use std::path::PathBuf;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ProfileAction {
    /// Lege Launchpad voor dit liedje.
    NewBlank,
    /// Ook leeg, maar een cover waar nog niets op staat wordt opnieuw gebruikt.
    Empty,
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
}

/// Wat je met een cover doet.
enum Act {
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
            for (list, to) in [(&versions.list, &mut out), (&versions.trash, &mut trash)] {
                to.extend(list.iter().enumerate().map(|(i, v)| card(v, track, &key, i)));
            }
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
        self.player_pause();
        let loaded = self.load_job.is_none() && self.current_path.as_ref() == Some(&path) && self.game.song.is_some();
        if loaded {
            self.run_profile_action(action);
            return;
        }
        let Some(i) = self.library.find(&path) else {
            self.toast_bad("Dit liedje staat niet meer in de bibliotheek");
            return;
        };
        self.pending_profile = Some((path, action));
        self.selected = Some(i);
        self.load_track(i, false);
    }

    pub(super) fn run_profile_action(&mut self, action: ProfileAction) {
        match action {
            ProfileAction::NewBlank => self.new_blank_profile(),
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
        self.toast_good(format!("'{name}': lege Launchpad · kies een stukje en klik op een pad"));
    }

    // ---------- browser ----------

    pub(super) fn covers_browser(&mut self, ui: &mut egui::Ui) {
        self.load_profiles();
        theme::browser_heading(ui, "Covers");
        let cards = self.profiles.as_deref().unwrap_or_default();
        let known = |f: Option<u32>| f.filter(|id| self.cfg.cover_folders.iter().any(|x| x.id == *id));
        let mut rows = vec![(CoverView::All, icon::LIBRARY, "Alle covers", cards.len()), (CoverView::Favorites, icon::HEART, "Favorieten", cards.iter().filter(|c| c.favorite).count())];
        if !self.cfg.cover_folders.is_empty() {
            rows.push((CoverView::Loose, icon::INBOX, "Zonder map", cards.iter().filter(|c| known(c.folder).is_none()).count()));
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
            let r = theme::browser_row(ui, icon::DELETE, "Onlangs verwijderd", Some(self.cover_ui.trash.len()), view == CoverView::Trash);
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
        ui.add_space(14.0);
        let trash = self.cover_ui.view == CoverView::Trash;
        let empty = self.profiles.as_ref().is_none_or(|p| p.is_empty());
        if cards.is_empty() {
            let (head, text) = match self.cover_ui.view {
                _ if !self.cover_ui.search.is_empty() => ("Niets gevonden", "Probeer een ander woord."),
                CoverView::Trash => ("Prullenbak is leeg", ""),
                _ if empty => ("Nog geen covers", "Maak je eerste cover met 'Nieuwe cover': kies een liedje en zet de stukjes op de pads."),
                CoverView::Favorites => ("Nog geen favorieten", "Wijs een cover aan en klik op het hartje."),
                CoverView::Folder(_) => ("Deze map is nog leeg", "Sleep er covers naartoe, of klik met rechts op een cover."),
                CoverView::All | CoverView::Loose => ("Alles staat in een map", ""),
            };
            theme::empty_hint(ui, icon::LIBRARY, head, text);
        }
        let mut act: Option<(ProfileCard, Act)> = None;
        if !cards.is_empty() {
            act = self.cover_grid(ui, &cards, trash);
        }
        if new_cover {
            if self.library.tracks.is_empty() {
                self.toast_info("Voeg eerst muziek toe in de Bibliotheek");
            } else {
                self.profile_pick = Some(String::new());
            }
        }
        if let Some((c, a)) = act {
            // Meerdere gekozen? Dan geldt het voor allemaal, als dit er een van is.
            let id = c.id();
            let many = !trash && self.cover_ui.marked.contains(&id) && matches!(a, Act::Favorite | Act::Move(_) | Act::MoveNew | Act::Delete);
            let ids = if many { self.cover_ui.marked.iter().cloned().collect() } else { vec![id] };
            self.cover_act(ids, a);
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

    /// Kop van het scherm; true = er moet een nieuwe cover komen.
    fn covers_header(&mut self, ui: &mut egui::Ui, n: usize) -> bool {
        let mut new_cover = false;
        let marked = self.cover_ui.marked.len();
        if marked > 0 {
            // Meerdere gekozen: de kop toont wat je ermee kunt.
            let mut act = None;
            theme::toolbar(ui, &if marked == 1 { "1 gekozen".to_string() } else { format!("{marked} gekozen") }, "", |ui| {
                if theme::icon_button_sized(ui, icon::CLOSE, "Klaar (Esc)", theme::CONTROL_H, false).clicked() {
                    self.cover_ui.marked.clear();
                }
                if theme::button(ui, icon::DELETE, "Verwijderen").clicked() {
                    act = Some(Act::Delete);
                }
                let b = theme::button(ui, icon::FOLDER, "Verplaatsen");
                egui::Popup::menu(&b).show(|ui| act = move_menu(ui, &self.cfg.cover_folders, None).or(act.take()));
                if theme::button(ui, icon::HEART, "Favoriet").clicked() {
                    act = Some(Act::Favorite);
                }
            });
            if let Some(a) = act {
                let ids = self.cover_ui.marked.iter().cloned().collect();
                self.cover_act(ids, a);
            }
            return false;
        }
        let title = match self.cover_ui.view {
            CoverView::All => "Covers".to_string(),
            CoverView::Favorites => "Favorieten".into(),
            CoverView::Loose => "Zonder map".into(),
            CoverView::Trash => "Onlangs verwijderd".into(),
            CoverView::Folder(id) => self.cfg.cover_folders.iter().find(|f| f.id == id).map(|f| f.name.clone()).unwrap_or_default(),
        };
        let sub = if n == 1 { "1 cover".to_string() } else { format!("{n} covers") };
        let trash = self.cover_ui.view == CoverView::Trash;
        let mut empty = false;
        theme::toolbar(ui, &title, &sub, |ui| {
            if trash {
                if n > 0 {
                    let sure = self.cover_ui.confirm_empty;
                    if theme::button(ui, icon::DELETE, if sure { "Zeker weten?" } else { "Prullenbak legen" }).on_hover_text("Deze covers zijn daarna echt weg").clicked() {
                        empty = sure;
                        self.cover_ui.confirm_empty = !sure;
                    }
                }
                return;
            }
            new_cover = theme::header_button(ui, icon::ADD, "Nieuwe cover").on_hover_text("Kies een liedje en begin met een lege Launchpad").clicked();
            let mut sort = self.cfg.cover_sort;
            theme::dropdown(ui, "cover_sort", sort.name(), 106.0, |ui| {
                for s in CoverSort::ALL {
                    ui.selectable_value(&mut sort, s, s.name());
                }
            });
            self.cfg.cover_sort = sort;
            theme::search_box(ui, &mut self.cover_ui.search, "Zoek cover of liedje");
        });
        if empty {
            let keys: HashSet<String> = self.cover_ui.trash.iter().map(|c| c.key.clone()).collect();
            for k in keys {
                self.edit_covers(&k, |v| v.trash.clear());
            }
            self.toast_info("Prullenbak geleegd");
        }
        new_cover
    }

    /// Raster met covers: een kleine Launchpad, de naam en het liedje.
    fn cover_grid(&mut self, ui: &mut egui::Ui, cards: &[ProfileCard], trash: bool) -> Option<(ProfileCard, Act)> {
        let mut act: Option<(ProfileCard, Act)> = None;
        let gap = 18.0;
        let w = ui.available_width() - 4.0;
        let cols = ((w + gap) / (176.0 + gap)).floor().clamp(1.0, 12.0) as usize;
        let tile = ((w - gap * (cols as f32 - 1.0)) / cols as f32).floor().min(240.0);
        let text_h = 46.0;
        let row_h = tile + text_h + gap;
        let typing = theme::typing(ui.ctx());
        let f2 = !typing && !trash && ui.input(|i| i.key_pressed(egui::Key::F2));
        ui.spacing_mut().item_spacing = Vec2::ZERO;
        egui::ScrollArea::vertical().id_salt("cover_grid").auto_shrink([false, false]).show_rows(ui, row_h, cards.len().div_ceil(cols), |ui, range| {
            for row in range {
                let (row_rect, _) = ui.allocate_exact_size(Vec2::new(w, row_h), Sense::hover());
                for col in 0..cols {
                    let Some(c) = cards.get(row * cols + col) else { break };
                    let id = c.id();
                    let cell = Rect::from_min_size(row_rect.min + Vec2::new(col as f32 * (tile + gap) + 2.0, 2.0), Vec2::new(tile - 2.0, tile + text_h - 2.0));
                    let dev = Rect::from_min_size(cell.min, Vec2::splat(cell.width()));
                    let resp = ui.interact(cell, ui.scope_id().with(("cover", trash, &id)), Sense::click_and_drag());
                    let hovered = resp.hovered();
                    let lift = ui.ctx().animate_bool_with_time(resp.id.with("h"), hovered, 0.12);
                    let marked = self.cover_ui.marked.contains(&id);
                    let p = ui.painter();
                    paint_device(p, dev, &c.preview, if trash { 0.45 } else { 1.0 });
                    if marked {
                        p.rect_stroke(dev, CornerRadius::same(10), egui::Stroke::new(2.0, theme::ACCENT()), egui::StrokeKind::Outside);
                    }
                    let over = |q: Rect| resp.hover_pos().is_some_and(|pp| q.contains(pp));
                    let play_r = Rect::from_center_size(dev.right_bottom() - Vec2::new(28.0, 28.0) + Vec2::new(0.0, 6.0 * (1.0 - lift)), Vec2::splat(38.0));
                    let heart_r = Rect::from_center_size(dev.right_top() + Vec2::new(-22.0, 22.0), Vec2::splat(28.0));
                    if !trash {
                        if lift > 0.01 {
                            let fill = if over(play_r) { theme::ACCENT().gamma_multiply(0.9) } else { theme::ACCENT() };
                            p.circle_filled(play_r.center(), 19.0 * (0.9 + 0.1 * lift), fill.gamma_multiply(lift));
                            theme::paint_play(p, play_r.center(), 7.0, false, theme::ON_ACCENT.gamma_multiply(lift));
                        }
                        if c.favorite || lift > 0.01 {
                            let a = if c.favorite { 1.0 } else { lift };
                            p.circle_filled(heart_r.center(), 14.0, Color32::from_black_alpha((170.0 * a) as u8));
                            let col = if c.favorite { theme::ACCENT() } else { Color32::from_white_alpha(if over(heart_r) { 255 } else { 200 }) };
                            p.text(heart_r.center(), Align2::CENTER_CENTER, if c.favorite { icon::HEART_FILL } else { icon::HEART }, FontId::proportional(13.0), col.gamma_multiply(a));
                        }
                    }
                    if c.placed < c.total && lift > 0.01 {
                        // Nog niet alles geplaatst: hoeveel er al staan.
                        let g = p.layout_no_wrap(format!("{} van {} geplaatst", c.placed, c.total), FontId::new(11.0, theme::semibold()), Color32::WHITE.gamma_multiply(lift));
                        let pill = Rect::from_min_size(Pos2::new(dev.left() + 12.0, dev.bottom() - g.size().y - 16.0), g.size() + Vec2::new(12.0, 6.0));
                        p.rect_filled(pill, CornerRadius::same(8), Color32::from_black_alpha((190.0 * lift) as u8));
                        p.galley(pill.min + Vec2::new(6.0, 3.0), g, Color32::WHITE);
                    }
                    let tf = FontId::new(13.5, theme::semibold());
                    let sf = FontId::proportional(12.0);
                    let song = super::library::fit(ui, &c.sub, &sf, dev.width() - 4.0);
                    ui.painter().text(Pos2::new(dev.left() + 2.0, dev.bottom() + 33.0), Align2::LEFT_CENTER, song, sf, theme::MUTED());
                    // De naam, of het veld waarin je hem wijzigt.
                    let name_r = Rect::from_min_size(Pos2::new(dev.left(), dev.bottom() + 3.0), Vec2::new(dev.width(), 24.0));
                    if let Some((nid, text, fresh)) = self.cover_ui.naming.as_mut().filter(|n| n.0 == id && !trash) {
                        match theme::name_field_at(ui, name_r, "", text, fresh) {
                            theme::Naming::Busy => {}
                            theme::Naming::Cancel => self.cover_ui.naming = None,
                            theme::Naming::Done => {
                                let (key, v, text) = (nid.key.clone(), nid.version, text.clone());
                                self.cover_ui.naming = None;
                                self.edit_covers(&key, |x| x.rename(v, &text));
                            }
                        }
                        continue;
                    }
                    let name = super::library::fit(ui, &c.head, &tf, dev.width() - 4.0);
                    ui.painter().text(Pos2::new(dev.left() + 2.0, name_r.center().y), Align2::LEFT_CENTER, name, tf, theme::TEXT());
                    if hovered {
                        ui.ctx().set_cursor_icon(if over(name_r) && !trash { egui::CursorIcon::Text } else { egui::CursorIcon::PointingHand });
                        if f2 {
                            act = Some((c.clone(), Act::Rename));
                        }
                    }
                    if resp.clicked() {
                        let m = ui.input(|i| i.modifiers);
                        let a = if trash {
                            Act::Restore
                        } else if m.command || m.shift || !self.cover_ui.marked.is_empty() {
                            Act::Mark
                        } else if over(heart_r) {
                            Act::Favorite
                        } else if over(play_r) {
                            Act::Open(Tab::Stage)
                        } else if over(name_r) {
                            Act::Rename
                        } else {
                            Act::Open(Tab::Studio)
                        };
                        act = Some((c.clone(), a));
                    }
                    if !trash && resp.drag_started() {
                        resp.dnd_set_drag_payload(Dragged::Covers(if marked { self.cover_ui.marked.iter().cloned().collect() } else { vec![id.clone()] }));
                    }
                    let resp = if trash {
                        resp.on_hover_text("Klik om terug te zetten")
                    } else if over(play_r) {
                        resp.on_hover_text("Op het Podium spelen")
                    } else if over(name_r) {
                        resp.on_hover_text("Naam wijzigen (F2)")
                    } else {
                        resp
                    };
                    resp.context_menu(|ui| act = self.cover_menu(ui, c, trash).map(|a| (c.clone(), a)).or(act.take()));
                }
            }
        });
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
            item(ui, icon::UNDO, "Terugzetten", Act::Restore);
            item(ui, icon::DELETE, "Voorgoed verwijderen", Act::Purge);
            return out;
        }
        let many = self.cover_ui.marked.len() > 1 && self.cover_ui.marked.contains(&c.id());
        if many {
            ui.label(theme::overline(&format!("{} covers", self.cover_ui.marked.len())));
        } else {
            item(ui, icon::STUDIO, "Openen in de Studio", Act::Open(Tab::Studio));
            item(ui, icon::GRID, "Op het Podium spelen", Act::Open(Tab::Stage));
            if self.cfg.play_tab {
                item(ui, icon::GAME, "Openen in Spelen", Act::Open(Tab::Play));
            }
            ui.separator();
            item(ui, icon::EDIT, "Naam wijzigen  (F2)", Act::Rename);
            item(ui, icon::COPY, "Dupliceren", Act::Duplicate);
            item(ui, icon::ADD, "Nieuwe cover van dit liedje", Act::Blank);
            item(ui, icon::EXPORT, "Als video bewaren", Act::Video);
        }
        item(ui, if c.favorite { icon::HEART_FILL } else { icon::HEART }, if c.favorite { "Uit favorieten" } else { "Aan favorieten toevoegen" }, Act::Favorite);
        let mut moved = None;
        ui.menu_button(theme::icon_text(icon::FOLDER, "Verplaatsen naar"), |ui| moved = move_menu(ui, &self.cfg.cover_folders, c.folder));
        if !many {
            item(ui, icon::CHECK, "Selecteren", Act::Mark);
        }
        ui.separator();
        item(ui, icon::DELETE, "Verwijderen", Act::Delete);
        moved.or(out)
    }

    fn cover_act(&mut self, ids: Vec<CoverId>, a: Act) {
        let find = |app: &App, id: &CoverId| app.profiles.iter().flatten().find(|c| c.id() == *id).cloned();
        let Some(first) = ids.first().cloned() else { return };
        let count = |n: usize| if n == 1 { "1 cover".to_string() } else { format!("{n} covers") };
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
                let name = to.and_then(|id| self.cfg.cover_folders.iter().find(|f| f.id == id)).map(|f| format!("naar '{}'", f.name)).unwrap_or_else(|| "uit de map".into());
                self.toast_good(format!("{} {name} verplaatst", count(ids.len())));
            }
            Act::MoveNew => {
                let id = crate::config::add_folder(&mut self.cfg.cover_folders, "Nieuwe map");
                self.change_covers(&ids, |v| v.folder = Some(id));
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
                self.toast_good(if back { "Teruggezet" } else { "Voorgoed verwijderd" });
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
        let text = if ids.len() == 1 { format!("'{name}' verwijderd") } else { format!("{} covers verwijderd", ids.len()) };
        self.toast_undo(text, Undo::Covers(ids.into_iter().map(|i| i.key).collect()));
    }

    /// Venster: eerst een liedje kiezen voor een nieuwe cover.
    fn song_picker(&mut self, ctx: &egui::Context) {
        let Some(query) = &mut self.profile_pick else { return };
        let library = &self.library;
        let mut chosen: Option<usize> = None;
        let mut cancel = false;
        let resp = theme::modal(ctx, "padplay_profile_pick").show(ctx, |ui| {
            ui.set_width(460.0);
            ui.label(theme::strong("Kies een liedje"));
            ui.label(theme::small_label("Je krijgt een lege Launchpad. De stukjes van het liedje liggen klaar; jij zet ze op de pads."));
            ui.add_space(10.0);
            let search = theme::search_field(ui, query, "Zoek titel of artiest");
            if !search.has_focus() && query.is_empty() {
                search.request_focus();
            }
            let hits = library.search(query);
            ui.add_space(8.0);
            let row_h = 44.0;
            egui::ScrollArea::vertical().max_height(380.0).auto_shrink([false, true]).show_rows(ui, row_h, hits.len(), |ui, range| {
                ui.spacing_mut().item_spacing.y = 0.0;
                let w = ui.available_width();
                for row in range {
                    let t = &library.tracks[hits[row]];
                    let (r, resp) = ui.allocate_exact_size(Vec2::new(w, row_h), Sense::click());
                    if resp.hovered() {
                        ui.painter().rect_filled(r, CornerRadius::same(8), theme::RAISED());
                    }
                    let tf = FontId::new(14.0, theme::semibold());
                    let af = FontId::proportional(12.0);
                    let title = super::library::fit(ui, &t.title, &tf, w - 24.0);
                    let artist = super::library::fit(ui, if t.artist.is_empty() { "Onbekende artiest" } else { &t.artist }, &af, w - 24.0);
                    ui.painter().text(Pos2::new(r.left() + 12.0, r.center().y - 8.0), Align2::LEFT_CENTER, title, tf, theme::TEXT());
                    ui.painter().text(Pos2::new(r.left() + 12.0, r.center().y + 10.0), Align2::LEFT_CENTER, artist, af, theme::MUTED());
                    if resp.clicked() {
                        chosen = Some(hits[row]);
                    }
                }
            });
            if hits.is_empty() {
                ui.label(theme::dim("Niets gevonden."));
            }
            if ui.input(|i| i.key_pressed(egui::Key::Enter))
                && let Some(&first) = hits.first()
            {
                chosen = Some(first);
            }
            ui.add_space(10.0);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if theme::button(ui, icon::CLOSE, "Annuleren").clicked() {
                    cancel = true;
                }
            });
        });
        if resp.should_close() || cancel {
            self.profile_pick = None;
        }
        if let Some(i) = chosen {
            self.profile_pick = None;
            let path = self.library.tracks[i].path.clone();
            self.start_profile(path, ProfileAction::NewBlank);
        }
    }
}

/// Menu met je mappen, om iets in een map te zetten.
fn move_menu(ui: &mut egui::Ui, folders: &[crate::config::Folder], now: Option<u32>) -> Option<Act> {
    let mut out = None;
    for f in folders {
        if ui.add_enabled(now != Some(f.id), egui::Button::new(theme::icon_text(icon::FOLDER, &f.name))).clicked() {
            out = Some(Act::Move(Some(f.id)));
        }
    }
    if ui.button(theme::icon_text(icon::ADD, "Nieuwe map")).clicked() {
        out = Some(Act::MoveNew);
    }
    if now.is_some() && ui.button(theme::icon_text(icon::CLOSE, "Uit de map halen")).clicked() {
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
        preview: m.groups_on_page(0).filter_map(|(_, g)| g.pad.grid_pos().map(|(c, r)| (c, r, g.color))).collect(),
        placed: m.groups.iter().filter(|g| g.placed()).count(),
        total: m.groups.len(),
    }
}

/// Mini-Launchpad op een kaartje. `dim` < 1 = gedoofd (prullenbak).
fn paint_device(p: &egui::Painter, r: Rect, colors: &[(u8, u8, Rgb)], dim: f32) {
    p.rect_filled(r, CornerRadius::same(10), theme::DEVICE());
    let inner = r.shrink(12.0);
    let gap = 3.0;
    let s = (inner.width() - gap * 7.0) / 8.0;
    for row in 0..8u8 {
        for col in 0..8u8 {
            let min = inner.min + Vec2::new(col as f32 * (s + gap), row as f32 * (s + gap));
            let c = colors.iter().find(|(c, rr, _)| *c == col && *rr == row).map(|(_, _, c)| theme::led(*c)).unwrap_or(theme::DEVICE_PAD);
            p.rect_filled(Rect::from_min_size(min, Vec2::splat(s)), CornerRadius::same(3), c.gamma_multiply(dim));
        }
    }
}
