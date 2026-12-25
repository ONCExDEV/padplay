//! Projecten: Launchpad-projecten (Ableton, UniPack, Apollo) importeren en zelfstandig spelen.
//!
//! Twee schermen: de bibliotheek (tegels, mappen, zoeken, importeren) en de speler (een grote
//! Launchpad met ernaast afspelen, leren en pagina's; de rest is ingeklapt). Een hardwaretest
//! controleert knoppen en paletkleuren op de echte Launchpad; PadPlay meldt alleen wat de gebruiker
//! zelf bevestigt. Teksten uit het project zelf gaan door `project::shown` voor de taal.

use super::pad_view::{self, PadOptions, PadState};
use super::panes::{self, Pane};
use super::shell::{Dragged, GroupEvent, NameOf};
use super::theme::{self, icon};
use super::{App, Tab};
use crate::config::ProjectSort;
use crate::device::palette::palette_rgb;
use crate::device::{Frame, LinkState, Pad, PadEvent, PaletteLayer};
use crate::project::importer::{self, ImportJob, Msg, Request};
use crate::project::model::{Compat, Level, Project, Severity, SourceFormat, Support, TimelineKind};
use crate::project::runtime::{LearnOptions, Mode, Player, View};
use crate::project::shown;
use crate::project::store::{self, Summary};
use eframe::egui::{self, Align2, Color32, CornerRadius, FontId, Rect, RichText, Sense, Vec2, pos2};
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::Arc;

/// Welke projecten de bibliotheek toont.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum ProjectView {
    #[default]
    All,
    Favorites,
    Folder(u32),
}

/// Wat je met een project doet.
enum Act {
    Open(Tab),
    /// Aangeklikt terwijl het niet kan spelen: zeggen waarom.
    Why,
    Favorite,
    Rename,
    /// Nieuwe naam (leeg = de oorspronkelijke).
    Named(String),
    Move(Option<u32>),
    MoveNew,
    Delete,
}

/// Wat je in de bibliotheek kiest (na het tekenen uitgevoerd).
enum Wish {
    Files,
    Folder,
    Refresh,
    DeleteAll,
    Hardware,
}

/// Wat je in het spelerscherm kiest (na het tekenen uitgevoerd).
enum PlayerAction {
    Start(Mode),
    Stop,
    Reset,
    Page(usize),
    /// Andere lichtset (`None` = de hoofdlichten).
    Lights(Option<usize>),
}

/// Hoogte van een projecttegel.
const TILE_H: f32 = 88.0;

#[derive(Default)]
pub struct ProjectsState {
    pub(super) list: Option<Vec<Summary>>,
    import: Option<ImportJob>,
    /// Nog te importeren bronnen. Eén import tegelijk: twee imports van hetzelfde project
    /// zouden in dezelfde projectmap schrijven.
    queue: std::collections::VecDeque<Request>,
    /// Lopende reeks van meer dan één import (voor één samenvatting aan het eind).
    batch: Option<Batch>,
    import_error: Option<String>,
    /// Herimport miste bestanden: titel en ontbrekende bestanden (vorige versie behouden).
    import_kept: Option<(String, Vec<String>)>,
    pub(super) player: Option<Player>,
    pad_state: PadState,
    confirm_delete: Option<String>,
    confirm_delete_all: bool,
    deleting: Option<crossbeam_channel::Receiver<Vec<String>>>,
    search_folder: Option<PathBuf>,
    hw: Option<HwTest>,
    /// Krijgt de speler de knoppen nu rechtstreeks?
    tapped: bool,
    /// Laatst naar de speler gestuurde instellingen voor Leren en Automatisch.
    sent_learn: Option<LearnOptions>,
    /// Zoekterm in de projectbibliotheek.
    search: String,
    view: ProjectView,
    /// Krijgt nu een andere naam: id, de tekst en of het veld net open is.
    naming: Option<(String, String, bool)>,
    /// Open project: id en de lichtsets voor andere Launchpads (naam, uitgang).
    pub(super) open_id: Option<String>,
    light_sets: Vec<(String, String)>,
    /// Gekozen lichtset in plaats van de hoofdlichten (`None` = hoofdlichten).
    light_set: Option<usize>,
}

/// Zijpaneel van de projectspeler (afspelen, pagina's, instellingen).
const PROJECT_SIDE: Pane = Pane { id: "project_side", min: 260.0, max: 760.0, on_right: true };

/// Welke projecten (indexen in `list`) de bibliotheek toont: elk woord van de zoekterm moet in de
/// titel, bron of bestandsnaam staan (hoofdletters maken niet uit), en `keep` kiest de map. De
/// volgorde van de lijst blijft.
fn visible_projects(list: &[Summary], query: &str, keep: impl Fn(&Summary) -> bool) -> Vec<usize> {
    let words: Vec<String> = query.split_whitespace().map(|w| w.to_lowercase()).collect();
    list.iter()
        .enumerate()
        .filter(|(_, s)| keep(s))
        .filter(|(_, s)| {
            let hay = format!("{} {} {}", s.meta.title, s.meta.source, s.meta.source_file).to_lowercase();
            words.iter().all(|w| hay.contains(w.as_str()))
        })
        .map(|(i, _)| i)
        .collect()
}

/// Een reeks imports: hoeveel er in totaal zijn, wat lukte en wat niet.
#[derive(Default)]
struct Batch {
    refreshing: bool,
    total: usize,
    imported: usize,
    already: usize,
    cancelled: usize,
    failed: Vec<String>,
    kept: Vec<String>,
}

/// Bronnen zonder dubbele en zonder bronnen die al wachten of lopen.
fn new_sources(paths: Vec<PathBuf>, queued: &std::collections::VecDeque<Request>, running: Option<&PathBuf>) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = Vec::new();
    for p in paths {
        if !out.contains(&p) && !queued.iter().any(|r| r.import_source() == Some(&p)) && running != Some(&p) {
            out.push(p);
        }
    }
    out
}

/// Hardwaretest: welke knoppen de gebruiker heeft ingedrukt, en de paletkleuren.
#[derive(Default)]
struct HwTest {
    pressed: HashSet<Pad>,
    /// Paletkleuren tonen: 0 = uit, 1 = kleuren 0–63, 2 = kleuren 64–127.
    palette_page: u8,
}

fn hw_pads() -> Vec<Pad> {
    Pad::all_grid().chain((0..8).map(Pad::top)).chain((0..8).map(Pad::right)).collect()
}

impl App {
    /// Neemt de speler of de hardwaretest de Launchpad nu over?
    pub(super) fn project_owns_device(&self) -> bool {
        self.stage_project() || self.tab == Tab::Projects && (self.projects.player.is_some() || self.projects.hw.is_some())
    }

    /// Elke frame: import volgen, knoppen naar de speler leiden, hardwaretest tekenen.
    pub(super) fn projects_tick(&mut self) {
        if let Some(rx) = &self.projects.deleting {
            match rx.try_recv() {
                Ok(failed) => {
                    self.projects.deleting = None;
                    self.projects.list = None;
                    if failed.is_empty() {
                        self.toast_info(t!("Alle projecten verwijderd", "All projects deleted"));
                    } else {
                        self.toast_bad(t!("Sommige projecten konden niet worden verwijderd", "Some projects could not be deleted"));
                        self.projects.import_error = Some(failed.join("\n"));
                    }
                }
                Err(crossbeam_channel::TryRecvError::Disconnected) => {
                    self.projects.deleting = None;
                    self.projects.list = None;
                    self.toast_bad(t!("Verwijderen is onderbroken", "Deleting was interrupted"));
                }
                Err(crossbeam_channel::TryRecvError::Empty) => {}
            }
        }
        let mut done: Option<Result<importer::Outcome, String>> = None;
        if let Some(job) = &mut self.projects.import {
            for m in job.rx.try_iter() {
                match m {
                    Msg::Step(s, f) => {
                        job.step = s;
                        job.frac = f;
                    }
                    Msg::Done(r) => done = Some(r),
                }
            }
        }
        if let Some(r) = done {
            let label = self.projects.import.take().map(|j| j.request.label()).unwrap_or_default();
            self.projects.list = None;
            if self.projects.batch.is_some() {
                self.batch_result(&label, r);
                return;
            }
            match r {
                Ok(o) => {
                    self.projects.import_error = None;
                    self.projects.import_kept = None;
                    if !o.kept_previous.is_empty() {
                        let n = o.kept_previous.len();
                        let files = crate::i18n::count(n, t!("bestand ontbrak", "file was missing"), t!("bestanden ontbraken", "files were missing"));
                        self.toast_info(tf!("'{}': {files}, vorige versie behouden", "'{}': {files}, kept the previous version", o.title));
                        self.projects.import_kept = Some((o.title.clone(), o.kept_previous.clone()));
                    } else if o.already {
                        self.toast_info(tf!("'{}' was al geïmporteerd", "'{}' was already imported", o.title));
                    } else {
                        self.toast_good(tf!("'{}' geïmporteerd · {}", "'{}' imported · {}", o.title, shown::status(o.status)));
                    }
                    if o.status.can_play() {
                        self.open_project(&o.id);
                    }
                }
                Err(e) => {
                    if e == importer::CANCELLED {
                        self.toast_info(t!("Importeren geannuleerd", "Import cancelled"));
                    } else {
                        self.toast_bad(t!("Importeren lukte niet", "Import did not work"));
                        self.projects.import_error = Some(e);
                    }
                }
            }
        }
        // Knoppen rechtstreeks naar de speler, alleen zolang het spelerscherm of het Podium open is.
        let want_tap = self.stage_project() || self.tab == Tab::Projects && self.projects.player.is_some() && self.projects.hw.is_none();
        if want_tap != self.projects.tapped {
            self.projects.tapped = want_tap;
            match (&self.projects.player, want_tap) {
                (Some(p), true) => {
                    self.device.set_tap(Some(p.tap()));
                    // Stil beginnen en het beeld opnieuw naar de Launchpad sturen.
                    p.stop();
                }
                _ => {
                    self.device.set_tap(None);
                    if let Some(p) = &self.projects.player {
                        p.stop();
                    }
                }
            }
        }
        if self.tab == Tab::Projects
            && let Some(hw) = &self.projects.hw
        {
            let (frame, pal) = hw_frame(hw);
            self.device.link().set(&frame, &pal);
        }
    }

    /// Een knop van de echte Launchpad tijdens de hardwaretest.
    pub(super) fn project_hw_event(&mut self, ev: PadEvent) -> bool {
        if self.tab != Tab::Projects {
            return false;
        }
        let Some(hw) = &mut self.projects.hw else { return false };
        if ev.pressed {
            hw.pressed.insert(ev.pad);
        }
        true
    }

    /// Eén of meer projecten importeren, na elkaar. Komt er tijdens een import iets bij, dan
    /// sluit het achter in de rij aan.
    pub(super) fn import_projects(&mut self, paths: Vec<PathBuf>) {
        if self.projects.deleting.is_some() || self.projects.batch.as_ref().is_some_and(|b| b.refreshing) {
            self.toast_info(t!("Wacht tot de huidige projectbewerking klaar is", "Wait until the current task is done"));
            return;
        }
        self.projects.confirm_delete_all = false;
        let st = &mut self.projects;
        let new = new_sources(paths, &st.queue, st.import.as_ref().and_then(|j| j.request.import_source()));
        if new.is_empty() {
            return;
        }
        self.tab = Tab::Projects;
        let running = st.import.is_some();
        if running || new.len() > 1 {
            // Een reeks: per bron geen eigen melding, aan het eind één samenvatting.
            let batch = st.batch.get_or_insert_with(|| Batch { total: usize::from(running), ..Batch::default() });
            batch.total += new.len();
        }
        st.queue.extend(new.into_iter().map(Request::Import));
        if !running {
            st.import_error = None;
            st.import_kept = None;
            self.start_next_import();
        }
    }

    fn start_next_import(&mut self) {
        if let Some(next) = self.projects.queue.pop_front() {
            self.projects.import = Some(importer::start(next));
        }
    }

    /// Uitkomst van één import in een reeks; daarna de volgende, of de samenvatting.
    fn batch_result(&mut self, label: &str, r: Result<importer::Outcome, String>) {
        let Some(batch) = self.projects.batch.as_mut() else { return };
        match r {
            Ok(o) if !o.kept_previous.is_empty() => batch.kept.push(o.title),
            Ok(o) if o.already => batch.already += 1,
            Ok(_) => batch.imported += 1,
            Err(e) if e == importer::CANCELLED => batch.cancelled += 1,
            Err(e) => batch.failed.push(format!("{label}: {e}")),
        }
        if !self.projects.queue.is_empty() {
            self.start_next_import();
            return;
        }
        let Some(b) = self.projects.batch.take() else { return };
        let operation = if b.refreshing { t!("opnieuw omgezet", "converted again") } else { t!("geïmporteerd", "imported") };
        let mut parts = vec![tf!("{} van {} {operation}", "{} of {} {operation}", b.imported, b.total)];
        if b.already > 0 {
            parts.push(tf!("{} al aanwezig", "{} already there", b.already));
        }
        if !b.kept.is_empty() {
            parts.push(tf!("{} met vorige versie behouden", "{} kept their previous version", b.kept.len()));
        }
        if b.cancelled > 0 {
            parts.push(tf!("{} geannuleerd", "{} cancelled", b.cancelled));
        }
        if !b.failed.is_empty() {
            parts.push(tf!("{} mislukt", "{} failed", b.failed.len()));
        }
        let summary = parts.join(" · ");
        if b.failed.is_empty() {
            self.toast_good(summary);
        } else {
            self.toast_bad(summary);
            self.projects.import_error = Some(b.failed.join("\n"));
        }
        if !b.kept.is_empty() {
            self.toast_info(tf!(
                "Bestanden ontbraken bij: {}. De vorige versie is behouden; importeer ze los voor de details",
                "Files were missing for: {}. The previous version was kept; import them one by one for details",
                b.kept.join(", ")
            ));
        }
    }

    pub(super) fn import_project(&mut self, path: PathBuf) {
        self.import_projects(vec![path]);
    }

    fn refresh_projects(&mut self, list: Vec<Summary>) {
        let search = if list.iter().any(|s| !s.meta.source_path.as_ref().is_some_and(|p| p.exists())) {
            let Some(folder) =
                super::dialog::folder(t!("Kies de map met je oorspronkelijke Launchpad-projecten", "Choose the folder with your original Launchpad projects"), self.projects.search_folder.as_deref())
            else {
                return;
            };
            self.projects.search_folder = Some(folder.clone());
            Some(folder)
        } else {
            None
        };
        self.projects.batch = Some(Batch { refreshing: true, total: list.len(), ..Batch::default() });
        self.projects.import_error = None;
        self.projects.import_kept = None;
        self.projects.confirm_delete = None;
        self.projects.queue.extend(list.into_iter().map(|project| Request::Refresh { project: Box::new(project), search: search.clone() }));
        self.start_next_import();
    }

    fn delete_all_projects(&mut self, list: Vec<Summary>) {
        self.projects.confirm_delete = None;
        self.projects.import_error = None;
        self.projects.import_kept = None;
        let (tx, rx) = crossbeam_channel::bounded(1);
        let spawned = std::thread::Builder::new().name("project-delete".into()).spawn(move || {
            let failed = list.into_iter().filter_map(|s| store::delete(&s.id).err().map(|e| format!("{}: {e}", s.meta.title))).collect();
            let _ = tx.send(failed);
        });
        match spawned {
            Ok(_) => self.projects.deleting = Some(rx),
            Err(e) => self.toast_bad(tf!("Kan verwijderen niet starten: {e}", "Could not start deleting: {e}")),
        }
    }

    pub(super) fn open_project(&mut self, id: &str) {
        self.open_project_with_lights(id, None);
    }

    /// Project openen; met `light_set` de lichten van die lichtset (een spoor voor een andere
    /// Launchpad) in plaats van de hoofdlichten.
    fn open_project_with_lights(&mut self, id: &str, light_set: Option<usize>) {
        let project = match store::load(id) {
            Ok(mut p) => {
                // Je eigen naam voor dit project.
                if let Some(n) = self.cfg.project_names.get(id) {
                    p.meta.title = n.clone();
                }
                p
            }
            Err(e) => {
                self.toast_bad(tf!("Kan het project niet openen: {e}", "Could not open the project: {e}"));
                return;
            }
        };
        let sets: Vec<(String, String)> = project.light_sets.iter().map(|s| (s.name.clone(), s.port.clone())).collect();
        let (project, light_set) = match light_set.and_then(|i| project.with_light_set(i).map(|p| (p, i))) {
            Some((p, i)) => (p, Some(i)),
            None => (project, None),
        };
        let Some(dir) = store::dir(id) else { return };
        self.game.stop();
        self.player_pause();
        self.close_player();
        let engine = self.game.audio.as_ref().map(|a| a.remote());
        let ctx = self.ctx.clone();
        let waker: Arc<dyn Fn() + Send + Sync> = Arc::new(move || ctx.request_repaint());
        self.projects.player = Some(Player::start(project, dir, engine, Some(self.device.link()), waker));
        self.projects.open_id = Some(id.to_string());
        self.projects.light_sets = sets;
        self.projects.light_set = light_set;
        // De instellingen voor Leren en Automatisch gaan bij de eerste frame naar de nieuwe speler.
        self.projects.sent_learn = None;
        self.tab = Tab::Projects;
        // Laatst geopend bovenaan in de browser.
        self.cfg.recent_projects.retain(|r| r != id);
        self.cfg.recent_projects.insert(0, id.to_string());
        self.cfg.recent_projects.truncate(6);
    }

    /// De lijst met projecten inlezen als dat nog moet, met je eigen namen erin.
    pub(super) fn load_projects(&mut self) {
        if self.projects.list.is_none() {
            let mut list = store::list();
            for s in &mut list {
                if let Some(n) = self.cfg.project_names.get(&s.id) {
                    s.meta.title = n.clone();
                }
            }
            self.projects.list = Some(list);
        }
    }

    /// Browserkolom. In de bibliotheek: je mappen. Speelt er een project, dan de lijst, om snel te
    /// wisselen.
    pub(super) fn projects_browser(&mut self, ui: &mut egui::Ui) {
        self.load_projects();
        if self.projects.player.is_some() {
            self.project_switcher(ui);
        } else {
            self.project_folders(ui);
        }
    }

    fn project_folders(&mut self, ui: &mut egui::Ui) {
        theme::browser_heading(ui, t!("Bibliotheek", "Library"));
        let list = self.projects.list.as_deref().unwrap_or_default();
        let favorites = list.iter().filter(|s| self.cfg.is_project_favorite(&s.id)).count();
        let mut view = self.projects.view;
        let mut drop: Option<(Vec<String>, ProjectView)> = None;
        for (v, ic, name, n) in [(ProjectView::All, icon::GRID, t!("Alle projecten", "All projects"), list.len()), (ProjectView::Favorites, icon::HEART, t!("Favorieten", "Favourites"), favorites)] {
            let r = theme::browser_row(ui, ic, name, Some(n), view == v);
            if r.clicked() {
                view = v;
            }
            if v == ProjectView::Favorites
                && let Some(d) = theme::dropped::<Dragged>(ui, &r)
                && let Dragged::Projects(ids) = &*d
            {
                drop = Some((ids.clone(), v));
            }
        }
        ui.add_space(10.0);
        let folders: Vec<(u32, String, usize)> =
            self.cfg.project_folders.iter().map(|f| (f.id, f.name.clone(), list.iter().filter(|s| self.cfg.project_folder.get(&s.id) == Some(&f.id)).count())).collect();
        let selected = if let ProjectView::Folder(id) = view { Some(id) } else { None };
        match self.group_list(ui, NameOf::ProjectFolder, &folders, selected) {
            Some(GroupEvent::Select(id)) => view = ProjectView::Folder(id),
            Some(GroupEvent::Dropped(id, d)) => {
                if let Dragged::Projects(ids) = &*d {
                    drop = Some((ids.clone(), ProjectView::Folder(id)));
                }
            }
            None => {}
        }
        self.projects.view = view;
        if let Some((ids, to)) = drop {
            for id in ids {
                match to {
                    ProjectView::Folder(f) => self.move_project(&id, Some(f)),
                    _ if !self.cfg.is_project_favorite(&id) => self.cfg.toggle_project_favorite(&id),
                    _ => {}
                }
            }
        }
    }

    /// Een project in een map zetten, of eruit halen.
    fn move_project(&mut self, id: &str, to: Option<u32>) {
        match to {
            Some(f) => {
                self.cfg.project_folder.insert(id.to_string(), f);
                let name = self.cfg.project_folders.iter().find(|x| x.id == f).map(|x| x.name.clone()).unwrap_or_default();
                self.toast_good(tf!("Verplaatst naar '{name}'", "Moved to '{name}'"));
            }
            None => {
                self.cfg.project_folder.remove(id);
                self.toast_good(t!("Uit de map gehaald", "Removed from the folder"));
            }
        }
    }

    /// Lijst om tijdens het spelen van project te wisselen.
    fn project_switcher(&mut self, ui: &mut egui::Ui) {
        let list = self.projects.list.clone().unwrap_or_default();
        theme::search_field(ui, &mut self.projects.search, t!("Zoek een project", "Search projects"));
        ui.add_space(6.0);
        let open_id = self.projects.open_id.clone();
        let mut open: Option<String> = None;
        let row = |ui: &mut egui::Ui, s: &Summary, fav: bool, open: &mut Option<String>| {
            let ic = if !s.status.can_play() {
                icon::INFO
            } else if fav {
                icon::HEART_FILL
            } else {
                icon::MUSIC
            };
            let r = theme::browser_row(ui, ic, &s.meta.title, None, open_id.as_deref() == Some(s.id.as_str()));
            if r.clicked() && s.status.can_play() {
                *open = Some(s.id.clone());
            }
            r.on_hover_text(&s.meta.title);
        };
        egui::ScrollArea::vertical().id_salt("projects_browser").auto_shrink([false, false]).show(ui, |ui| {
            if self.projects.search.trim().is_empty() {
                let recent: Vec<&Summary> = self.cfg.recent_projects.iter().filter(|id| self.projects.open_id.as_ref() != Some(id)).filter_map(|id| list.iter().find(|s| s.id == *id)).collect();
                if !recent.is_empty() && list.len() > 12 {
                    theme::browser_heading(ui, t!("Laatst geopend", "Recently opened"));
                    for s in recent {
                        row(ui, s, self.cfg.is_project_favorite(&s.id), &mut open);
                    }
                    ui.add_space(6.0);
                }
            }
            theme::browser_heading(ui, t!("Alle projecten", "All projects"));
            for i in visible_projects(&list, &self.projects.search, |_| true) {
                row(ui, &list[i], self.cfg.is_project_favorite(&list[i].id), &mut open);
            }
        });
        if let Some(id) = open.filter(|id| self.projects.open_id.as_ref() != Some(id)) {
            self.open_project(&id);
        }
    }

    fn close_player(&mut self) {
        if self.projects.tapped {
            self.device.set_tap(None);
            self.projects.tapped = false;
        }
        self.projects.player = None;
        self.projects.hw = None;
    }

    pub(super) fn projects_view(&mut self, ui: &mut egui::Ui) {
        if self.projects.player.is_some() || self.projects.hw.is_some() {
            if self.projects.hw.is_some() {
                self.hw_view(ui);
            } else {
                self.player_view(ui);
            }
            return;
        }
        self.project_library(ui);
    }

    // ---------- bibliotheek ----------

    fn project_library(&mut self, ui: &mut egui::Ui) {
        self.load_projects();
        let list = self.projects.list.clone().unwrap_or_default();
        let busy = self.projects.import.is_some() || self.projects.deleting.is_some();
        if let ProjectView::Folder(id) = self.projects.view
            && !self.cfg.project_folders.iter().any(|f| f.id == id)
        {
            self.projects.view = ProjectView::All;
        }
        self.confirm_delete_project(ui.ctx());
        self.confirm_delete_all(ui.ctx(), &list, busy);
        let mut wish: Option<Wish> = None;
        if list.is_empty() && !busy && self.projects.import_error.is_none() {
            self.no_projects(ui, &mut wish);
        } else {
            self.library_toolbar(ui, &list, busy, &mut wish);
            ui.add_space(16.0);
            self.import_cards(ui);
            self.project_overview(ui, &list);
        }
        match wish {
            Some(Wish::Files) => {
                let ending = &["zip", "uni", "als", "approj", "aptrk"];
                if let Some(files) = super::dialog::open_many(t!("Launchpad-projecten importeren", "Import Launchpad projects"), &[(t!("Launchpad-projecten", "Launchpad projects"), ending)]) {
                    self.import_projects(files);
                }
            }
            Some(Wish::Folder) => {
                if let Some(p) = super::dialog::folder(t!("Projectmap kiezen", "Choose a project folder"), None) {
                    self.import_project(p);
                }
            }
            Some(Wish::Refresh) => self.refresh_projects(list),
            Some(Wish::DeleteAll) => self.projects.confirm_delete_all = true,
            Some(Wish::Hardware) => {
                self.game.stop();
                self.projects.hw = Some(HwTest::default());
            }
            None => {}
        }
    }

    /// Links zoeken en sorteren, rechts importeren en wat je minder vaak nodig hebt.
    fn library_toolbar(&mut self, ui: &mut egui::Ui, list: &[Summary], busy: bool, wish: &mut Option<Wish>) {
        ui.allocate_ui_with_layout(Vec2::new(ui.available_width(), theme::CONTROL_H), egui::Layout::left_to_right(egui::Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            let w = (ui.available_width() * 0.4).clamp(150.0, 280.0);
            ui.allocate_ui(Vec2::new(w, theme::CONTROL_H), |ui| theme::search_field(ui, &mut self.projects.search, t!("Zoek een project", "Search projects")));
            let mut sort = self.cfg.project_sort;
            theme::dropdown(ui, "project_sort", sort.name(), 112.0, |ui| {
                for s in ProjectSort::ALL {
                    ui.selectable_value(&mut sort, s, s.name());
                }
            });
            self.cfg.project_sort = sort;
            if ui.available_width() > 260.0 {
                let n = self.shown_projects(list).len();
                ui.add_space(4.0);
                ui.label(theme::small_label(crate::i18n::count(n, t!("project", "project"), t!("projecten", "projects"))));
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                more_menu(ui, !list.is_empty(), busy, wish);
                ui.add_enabled_ui(!busy, |ui| {
                    if theme::primary_button(ui, icon::ADD, t!("Importeren", "Import"))
                        .on_hover_text(t!(
                            "Ableton Live (.als, map of ZIP), UniPack of Apollo Studio (.approj).\nMeerdere tegelijk kan; slepen naar dit venster ook.",
                            "Ableton Live (.als, folder or ZIP), UniPack or Apollo Studio (.approj).\nYou can choose several, or drop them on this window."
                        ))
                        .clicked()
                    {
                        *wish = Some(Wish::Files);
                    }
                });
            });
        });
    }

    /// Nog niets geïmporteerd: wat hier hoort en wat je kunt openen.
    fn no_projects(&self, ui: &mut egui::Ui, wish: &mut Option<Wish>) {
        ui.allocate_ui_with_layout(Vec2::new(ui.available_width(), theme::CONTROL_H), egui::Layout::right_to_left(egui::Align::Center), |ui| more_menu(ui, false, false, wish));
        const CARD: Vec2 = Vec2::new(188.0, 92.0);
        let kinds = [
            ("Ableton Live", t!("Een .als-bestand, projectmap of ZIP. Ook Kaskobi.", "An .als file, project folder or ZIP. Kaskobi too.")),
            ("UniPack", t!("Een .uni- of ZIP-bestand uit UniPad.", "A .uni or ZIP file from UniPad.")),
            ("Apollo Studio", t!("Een .approj-bestand met een lichtshow.", "An .approj file with a light show.")),
        ];
        let need = 380.0;
        ui.add_space(((ui.available_height() - need) * 0.42).max(8.0));
        ui.vertical_centered(|ui| {
            let (r, _) = ui.allocate_exact_size(Vec2::splat(64.0), Sense::hover());
            ui.painter().rect_filled(r, CornerRadius::same(theme::CARD_RADIUS + 4), theme::RAISED());
            ui.painter().text(r.center(), Align2::CENTER_CENTER, icon::GRID, FontId::proportional(26.0), theme::ACCENT());
            ui.add_space(16.0);
            ui.label(theme::title(t!("Speel projecten van anderen", "Play projects made by others")));
            ui.add_space(4.0);
            ui.label(theme::dim(t!(
                "Klanken, pagina's en lichten komen mee. Sleep een project naar dit venster, of kies het zelf.",
                "Sounds, pages and lights come along. Drop a project on this window, or choose one."
            )));
            ui.add_space(20.0);
            let gap = 8.0;
            let (row, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), theme::CONTROL_H), Sense::hover());
            // Twee knoppen samen in het midden; hun breedte hangt van de taal af.
            let id = ui.scope_id().with("no_projects_buttons");
            let w: f32 = ui.data(|d| d.get_temp(id)).unwrap_or(330.0);
            let area = Rect::from_center_size(row.center(), Vec2::new(w, theme::CONTROL_H));
            let mut inner = ui.new_child(egui::UiBuilder::new().max_rect(area).layout(egui::Layout::left_to_right(egui::Align::Center)));
            inner.spacing_mut().item_spacing.x = gap;
            if theme::primary_button(&mut inner, icon::ADD, t!("Project importeren", "Import a project")).clicked() {
                *wish = Some(Wish::Files);
            }
            if theme::button(&mut inner, icon::FOLDER, t!("Map importeren", "Import a folder")).clicked() {
                *wish = Some(Wish::Folder);
            }
            let used = inner.min_rect().width();
            if (used - w).abs() > 0.5 {
                ui.data_mut(|d| d.insert_temp(id, used));
                ui.ctx().request_repaint();
            }
            ui.add_space(32.0);
            let total = CARD.x * 3.0 + 12.0 * 2.0;
            let (row, _) = ui.allocate_exact_size(Vec2::new(total.min(ui.available_width()), CARD.y), Sense::hover());
            let cw = (row.width() - 24.0) / 3.0;
            for (k, (name, text)) in kinds.into_iter().enumerate() {
                let r = Rect::from_min_size(row.min + Vec2::new((cw + 12.0) * k as f32, 0.0), Vec2::new(cw, CARD.y));
                ui.painter().rect(r, CornerRadius::same(theme::CARD_RADIUS), theme::RAISED(), egui::Stroke::new(1.0, theme::BORDER()), egui::StrokeKind::Inside);
                ui.painter().text(r.min + Vec2::new(12.0, 20.0), Align2::LEFT_CENTER, name, FontId::new(13.0, theme::semibold()), theme::TEXT());
                let g = ui.painter().layout(text.to_string(), FontId::proportional(12.0), theme::MUTED(), cw - 24.0);
                ui.painter().galley(r.min + Vec2::new(12.0, 34.0), g, theme::MUTED());
            }
        });
    }

    fn confirm_delete_all(&mut self, ctx: &egui::Context, list: &[Summary], busy: bool) {
        if !self.projects.confirm_delete_all {
            return;
        }
        let text = t!(
            "De projecten verdwijnen uit PadPlay en dat kun je niet terugdraaien. Je originele bestanden blijven staan.",
            "The projects are removed from PadPlay and you cannot undo this. Your original files stay where they are."
        );
        let answer = ask_delete(ctx, "projects_delete_all", t!("Alle projecten verwijderen?", "Delete all projects?"), text, t!("Alles verwijderen", "Delete all"));
        if answer.is_some() {
            self.projects.confirm_delete_all = false;
        }
        if answer == Some(true) && !busy {
            self.delete_all_projects(list.to_vec());
        }
    }

    /// Wat er nu bezig is (importeren, verwijderen) en wat er de vorige keer misging.
    fn import_cards(&mut self, ui: &mut egui::Ui) {
        if self.projects.deleting.is_some() {
            ui.horizontal(|ui| {
                ui.add(egui::Spinner::new().size(14.0).color(theme::MUTED()));
                ui.label(theme::dim(t!("Projecten verwijderen…", "Deleting projects…")));
            });
            ui.add_space(12.0);
        }
        if let Some(job) = &self.projects.import {
            let mut cancel = false;
            // In een reeks: welke van hoeveel.
            let position = self.projects.batch.as_ref().map(|b| tf!(" ({} van {})", " ({} of {})", b.total - self.projects.queue.len(), b.total)).unwrap_or_default();
            theme::card(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.add(egui::Spinner::new().size(14.0).color(theme::MUTED()));
                    let operation = if self.projects.batch.as_ref().is_some_and(|b| b.refreshing) { t!("Opnieuw omzetten", "Converting again") } else { t!("Importeren", "Importing") };
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        cancel = theme::button(ui, icon::CLOSE, t!("Annuleren", "Cancel")).clicked();
                        ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                            ui.add(egui::Label::new(theme::strong(format!("{operation}{position}: {}", job.request.label()))).truncate());
                        });
                    });
                });
                ui.add_space(4.0);
                ui.label(theme::small_label(&job.step));
                thin_bar(ui, job.frac);
            });
            if cancel {
                job.cancel.store(true, std::sync::atomic::Ordering::Relaxed);
                // Annuleren stopt ook de rest van de rij.
                let waiting = self.projects.queue.len();
                self.projects.queue.clear();
                if let Some(b) = self.projects.batch.as_mut() {
                    b.cancelled += waiting;
                }
            }
            ui.add_space(12.0);
        }
        if let Some(err) = self.projects.import_error.clone() {
            if notice(ui, theme::BAD, t!("Dat lukte niet", "That did not work"), &err, &[]) {
                self.projects.import_error = None;
            }
            ui.add_space(12.0);
        }
        if let Some((title, missing)) = self.projects.import_kept.clone() {
            let head = tf!("Vorige versie van '{title}' behouden", "Kept the previous version of '{title}'");
            let text = t!(
                "In deze import missen bestanden die je project al wel had. Daarom is er niets veranderd. Dit ontbreekt:",
                "This import is missing files your project already had, so nothing was changed. Missing:"
            );
            if notice(ui, theme::WARN, &head, text, &missing) {
                self.projects.import_kept = None;
            }
            ui.add_space(12.0);
        }
    }

    /// De tegels, of waarom er geen te zien zijn.
    fn project_overview(&mut self, ui: &mut egui::Ui, list: &[Summary]) {
        let visible = self.shown_projects(list);
        if visible.is_empty() {
            let (head, text) = match self.projects.view {
                _ if !self.projects.search.trim().is_empty() => (t!("Niets gevonden", "Nothing found"), t!("Probeer een ander woord.", "Try another word.")),
                ProjectView::Favorites => (t!("Nog geen favorieten", "No favourites yet"), t!("Wijs een project aan en klik op het hartje.", "Point at a project and click the heart.")),
                ProjectView::Folder(_) => {
                    (t!("Deze map is nog leeg", "This folder is empty"), t!("Sleep er projecten naartoe, of klik met rechts op een project.", "Drag projects here, or right-click a project."))
                }
                ProjectView::All => return,
            };
            theme::empty_hint(ui, icon::GRID, head, text);
            return;
        }
        if let Some((i, a)) = self.project_tiles(ui, list, &visible) {
            self.project_act(&list[i], a);
        }
    }

    /// Welke projecten je nu ziet, in de gekozen volgorde.
    fn shown_projects(&self, list: &[Summary]) -> Vec<usize> {
        let mut v = visible_projects(list, &self.projects.search, |s| match self.projects.view {
            ProjectView::All => true,
            ProjectView::Favorites => self.cfg.is_project_favorite(&s.id),
            ProjectView::Folder(f) => self.cfg.project_folder.get(&s.id) == Some(&f),
        });
        match self.cfg.project_sort {
            ProjectSort::Newest => {}
            ProjectSort::Name => v.sort_by_cached_key(|&i| list[i].meta.title.to_lowercase()),
            ProjectSort::Bpm => v.sort_by(|&a, &b| list[a].bpm.total_cmp(&list[b].bpm)),
        }
        v
    }

    /// Een tegel per project, zoveel naast elkaar als er passen.
    fn project_tiles(&mut self, ui: &mut egui::Ui, list: &[Summary], visible: &[usize]) -> Option<(usize, Act)> {
        const GAP: f32 = 12.0;
        let mut act = None;
        let width = ui.available_width();
        let columns = (((width + GAP) / (272.0 + GAP)) as usize).max(1);
        let w = (width - GAP * (columns - 1) as f32) / columns as f32;
        let f2 = !theme::typing(ui.ctx()) && ui.input(|i| i.key_pressed(egui::Key::F2));
        ui.spacing_mut().item_spacing.y = 0.0;
        egui::ScrollArea::vertical().id_salt("projects_list").auto_shrink([false, false]).show_rows(ui, TILE_H + GAP, visible.len().div_ceil(columns), |ui, rows| {
            for row in rows {
                let (line, _) = ui.allocate_exact_size(Vec2::new(width, TILE_H + GAP), Sense::hover());
                for (k, &i) in visible.iter().skip(row * columns).take(columns).enumerate() {
                    let r = Rect::from_min_size(line.min + Vec2::new((w + GAP) * k as f32, 0.0), Vec2::new(w, TILE_H));
                    if let Some(a) = self.project_tile(ui, r, &list[i], f2) {
                        act = Some((i, a));
                    }
                }
            }
        });
        act
    }

    fn project_tile(&mut self, ui: &mut egui::Ui, r: Rect, s: &Summary, f2: bool) -> Option<Act> {
        let mut act = None;
        let resp = ui.interact(r, ui.scope_id().with(("project", &s.id)), Sense::click_and_drag());
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &s.meta.title));
        let plays = s.status.can_play();
        let hovered = resp.hovered();
        let over = |q: Rect| resp.hover_pos().is_some_and(|p| q.contains(p));
        let stroke = egui::Stroke::new(1.0, if hovered { theme::BORDER_STRONG() } else { theme::BORDER() });
        ui.painter().rect(r, CornerRadius::same(theme::CARD_RADIUS), if hovered { theme::HOVER() } else { theme::RAISED() }, stroke, egui::StrokeKind::Inside);
        let art = Rect::from_min_size(r.min + Vec2::splat(12.0), Vec2::splat(TILE_H - 24.0));
        super::library::placeholder(ui.painter(), art, &s.meta.title);
        if hovered && plays {
            ui.painter().rect_filled(art, CornerRadius::same(4), Color32::from_black_alpha(120));
            theme::paint_play(ui.painter(), art.center(), 9.0, false, Color32::WHITE);
        }
        let x = art.right() + 14.0;
        let heart = Rect::from_center_size(pos2(r.right() - 22.0, r.top() + 24.0), Vec2::splat(26.0));
        let more = Rect::from_center_size(pos2(r.right() - 22.0, r.bottom() - 22.0), Vec2::splat(26.0));
        let text_w = heart.left() - x - 4.0;
        if let Some((_, text, fresh)) = self.projects.naming.as_mut().filter(|n| n.0 == s.id) {
            let field = Rect::from_min_max(pos2(x - 6.0, r.top() + 9.0), pos2(r.right() - 10.0, r.top() + 37.0));
            match theme::name_field_at(ui, field, "", text, fresh) {
                theme::Naming::Busy => {}
                theme::Naming::Cancel => self.projects.naming = None,
                theme::Naming::Done => {
                    act = Some(Act::Named(text.clone()));
                    self.projects.naming = None;
                }
            }
        } else {
            let font = FontId::new(14.0, theme::semibold());
            let title = super::library::fit(ui, &s.meta.title, &font, text_w);
            ui.painter().text(pos2(x, r.top() + 24.0), Align2::LEFT_CENTER, title, font, if plays { theme::TEXT() } else { theme::MUTED() });
        }
        let small = FontId::proportional(12.0);
        let pages = crate::i18n::count(s.pages, t!("pagina", "page"), t!("pagina's", "pages"));
        let lines = if plays {
            let pads = crate::i18n::count(s.pads, "pad", "pads");
            [format!("{} · {pages}", s.meta.source_format.name()), tempo(s.meta.source_format, s.bpm).map_or(pads.clone(), |t| format!("{t} · {pads}"))]
        } else {
            [s.meta.source_format.name().to_string(), shown::status(s.status).to_string()]
        };
        for (k, t) in lines.iter().enumerate() {
            let t = super::library::fit(ui, t, &small, text_w);
            ui.painter().text(pos2(x, r.top() + 47.0 + 18.0 * k as f32), Align2::LEFT_CENTER, t, small.clone(), theme::MUTED());
        }
        let fav = self.cfg.is_project_favorite(&s.id);
        let tint = |q: Rect| if over(q) { theme::TEXT() } else { theme::FAINT() };
        if fav || hovered {
            ui.painter().text(heart.center(), Align2::CENTER_CENTER, if fav { icon::HEART_FILL } else { icon::HEART }, FontId::proportional(14.0), if fav { theme::ACCENT() } else { tint(heart) });
        }
        if hovered {
            ui.painter().text(more.center(), Align2::CENTER_CENTER, icon::MORE, FontId::proportional(14.0), tint(more));
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            if f2 {
                act = Some(Act::Rename);
            }
        }
        let menu_click = resp.clicked() && over(more);
        if resp.clicked() && !menu_click {
            act = Some(if over(heart) {
                Act::Favorite
            } else if plays {
                Act::Open(Tab::Projects)
            } else {
                Act::Why
            });
        }
        if resp.drag_started() {
            resp.dnd_set_drag_payload(Dragged::Projects(vec![s.id.clone()]));
        }
        let menu = egui::Popup::context_menu(&resp).id(resp.id.with("menu"));
        let menu = if menu_click { menu.open_memory(Some(egui::SetOpenCommand::Bool(true))).at_pointer_fixed() } else { menu };
        menu.show(|ui| act = self.project_menu(ui, s).or(act.take()));
        act
    }

    fn project_menu(&self, ui: &mut egui::Ui, s: &Summary) -> Option<Act> {
        let mut out = None;
        let mut item = |ui: &mut egui::Ui, ic: &str, text: &str, a: Act| {
            if ui.button(theme::icon_text(ic, text)).clicked() {
                out = Some(a);
                ui.close();
            }
        };
        ui.set_min_width(210.0);
        if s.status.can_play() {
            item(ui, icon::PLAY, t!("Openen", "Open"), Act::Open(Tab::Projects));
            item(ui, icon::STAGE, t!("Op het Podium spelen", "Play on Stage"), Act::Open(Tab::Stage));
            ui.separator();
        }
        item(ui, icon::EDIT, t!("Naam wijzigen  (F2)", "Rename  (F2)"), Act::Rename);
        if self.cfg.project_names.contains_key(&s.id) {
            item(ui, icon::UNDO, t!("Oorspronkelijke naam", "Original name"), Act::Named(String::new()));
        }
        let fav = self.cfg.is_project_favorite(&s.id);
        let text = if fav { t!("Uit favorieten", "Remove from favourites") } else { t!("Aan favorieten toevoegen", "Add to favourites") };
        item(ui, if fav { icon::HEART_FILL } else { icon::HEART }, text, Act::Favorite);
        let now = self.cfg.project_folder.get(&s.id).copied().filter(|id| self.cfg.project_folders.iter().any(|f| f.id == *id));
        ui.menu_button(theme::icon_text(icon::FOLDER, t!("Verplaatsen naar", "Move to")), |ui| {
            for f in self.cfg.project_folders.iter().filter(|f| now != Some(f.id)) {
                item(ui, icon::FOLDER, &f.name, Act::Move(Some(f.id)));
            }
            item(ui, icon::ADD, t!("Nieuwe map", "New folder"), Act::MoveNew);
            if now.is_some() {
                item(ui, icon::CLOSE, t!("Uit de map halen", "Remove from folder"), Act::Move(None));
            }
        });
        ui.separator();
        item(ui, icon::DELETE, t!("Verwijderen", "Delete"), Act::Delete);
        ui.separator();
        ui.label(theme::small_label(shown::text(&s.meta.source)));
        let lights = crate::i18n::count(s.lights, t!("lichteffect", "light effect"), t!("lichteffecten", "light effects"));
        ui.label(theme::small_label(format!("{lights}{}", if s.has_tutorial { t!(" · met tutorial", " · with tutorial") } else { "" })));
        if s.status == Compat::MissingAssets {
            ui.label(theme::small_label(t!("Er missen een paar bestanden", "A few files are missing")));
        }
        if s.meta.converter < crate::project::model::CONVERTER_VERSION {
            ui.label(theme::small_label(t!("Omgezet met een oudere PadPlay", "Converted with an older PadPlay")))
                .on_hover_text(t!("Kies rechtsboven in het menu 'Alles opnieuw omzetten'", "Choose 'Convert all again' in the menu at the top right"));
        }
        out
    }

    fn project_act(&mut self, s: &Summary, a: Act) {
        match a {
            Act::Open(tab) => {
                self.open_project(&s.id);
                if tab == Tab::Stage && self.projects.has_player() {
                    self.stage.direct = true;
                    self.tab = Tab::Stage;
                }
            }
            Act::Why => self.toast_info(format!("{}: {}", s.meta.title, shown::status(s.status))),
            Act::Favorite => self.cfg.toggle_project_favorite(&s.id),
            Act::Rename => self.projects.naming = Some((s.id.clone(), s.meta.title.clone(), true)),
            Act::Named(name) => {
                let name = name.trim();
                if name.is_empty() {
                    self.cfg.project_names.remove(&s.id);
                } else if name != s.meta.title {
                    self.cfg.project_names.insert(s.id.clone(), name.to_string());
                }
                self.projects.list = None;
            }
            Act::Move(to) => self.move_project(&s.id, to),
            Act::MoveNew => {
                let f = crate::config::add_folder(&mut self.cfg.project_folders, t!("Nieuwe map", "New folder"));
                self.cfg.project_folder.insert(s.id.clone(), f);
                self.start_naming(NameOf::ProjectFolder, f);
            }
            Act::Delete => self.projects.confirm_delete = Some(s.id.clone()),
        }
    }

    /// Vanuit een ander scherm: de lijst kan nog niet (of niet meer goed) geladen zijn.
    pub(super) fn ask_delete_project(&mut self, id: Option<String>) {
        self.projects.list = None;
        self.load_projects();
        self.projects.confirm_delete = id;
    }

    /// Eén project verwijderen: eerst vragen, want dit is niet terug te draaien.
    pub(super) fn confirm_delete_project(&mut self, ctx: &egui::Context) {
        let Some(id) = self.projects.confirm_delete.clone() else { return };
        let title = self.projects.list().iter().find(|s| s.id == id).map(|s| s.meta.title.clone()).unwrap_or_default();
        let head = tf!("'{title}' verwijderen?", "Delete '{title}'?");
        let text = t!("Het project verdwijnt uit PadPlay. Je originele bestand blijft staan.", "The project is removed from PadPlay. Your original file stays where it is.");
        let answer = ask_delete(ctx, "project_delete", &head, text, t!("Verwijderen", "Delete"));
        if answer.is_some() {
            self.projects.confirm_delete = None;
        }
        if answer == Some(true) {
            match store::delete(&id) {
                Ok(()) => {
                    self.cfg.project_favorites.retain(|f| *f != id);
                    self.cfg.recent_projects.retain(|f| *f != id);
                    self.cfg.project_names.remove(&id);
                    self.cfg.project_folder.remove(&id);
                    self.toast_info(tf!("'{title}' verwijderd", "'{title}' deleted"));
                }
                Err(e) => self.toast_bad(tf!("Verwijderen lukte niet: {e}", "Could not delete it: {e}")),
            }
            self.projects.list = None;
        }
    }

    // ---------- speler ----------

    /// Het open project: links de Launchpad, rechts afspelen, pagina's en (ingeklapt) de rest.
    fn player_view(&mut self, ui: &mut egui::Ui) {
        let Some(player) = &self.projects.player else { return };
        let view: View = player.view();
        let project: Arc<Project> = player.project.clone();
        let mut back = false;
        let mut action: Option<PlayerAction> = None;

        // Kop.
        ui.allocate_ui_with_layout(Vec2::new(ui.available_width(), 40.0), egui::Layout::left_to_right(egui::Align::Center), |ui| {
            back = theme::icon_button_sized(ui, icon::BACK, t!("Terug naar de projecten", "Back to projects"), theme::CONTROL_H, false).clicked();
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if theme::button(ui, icon::STAGE, t!("Podium", "Stage"))
                    .on_hover_text(t!("Alleen de Launchpad, groot en donker tot je drukt", "Just the Launchpad, large and dark until you press"))
                    .clicked()
                {
                    self.stage.direct = true;
                    self.tab = Tab::Stage;
                }
                let (r, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 40.0), Sense::hover());
                let font = FontId::new(20.0, theme::semibold());
                let title = super::library::fit(ui, &project.meta.title, &font, r.width() - 12.0);
                ui.painter().text(pos2(r.left() + 4.0, r.top() + 12.0), Align2::LEFT_CENTER, title, font, theme::TEXT());
                let from = project.meta.source_format;
                let sub = tempo(from, project.bpm).map_or(from.name().to_string(), |t| format!("{} · {t}", from.name()));
                ui.painter().text(pos2(r.left() + 4.0, r.top() + 32.0), Align2::LEFT_CENTER, sub, FontId::proportional(12.0), theme::MUTED());
            });
        });
        ui.add_space(16.0);

        let avail = ui.available_size();
        let pane = PROJECT_SIDE;
        let default_side = (avail.x * 0.34).clamp(pane.min, 380.0);
        let room = avail.x - 260.0 - panes::STRIP_W;
        let side_w = pane.width(&self.cfg, default_side, room);
        let side_open = pane.is_open(&self.cfg);
        let pad_w = avail.x - panes::STRIP_W - if side_open { side_w } else { 0.0 };
        let pad_size = avail.y.min(pad_w - 8.0).clamp(220.0, 760.0);
        let mut pad_events: Vec<PadEvent> = Vec::new();
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            // De Launchpad in het midden van zijn ruimte, bovenaan gelijk met de kaarten ernaast.
            let (area, _) = ui.allocate_exact_size(Vec2::new(pad_w.max(pad_size), avail.y), Sense::hover());
            let rect = Rect::from_min_size(pos2(area.center().x - pad_size / 2.0, area.top()), Vec2::splat(pad_size));
            let guides: Vec<_> = view.guide_dots.iter().map(|&(pad, progress, color)| pad_view::Guide { pad, progress, color: theme::led(color) }).collect();
            let opts = PadOptions { guides: &guides, ..Default::default() };
            let mut inner = ui.new_child(egui::UiBuilder::new().max_rect(rect).id_salt("project_pads"));
            let r = pad_view::launchpad(&mut inner, &view.frame, pad_size, &mut self.projects.pad_state, &opts);
            pad_events.extend(r.pressed.into_iter().map(|pad| PadEvent { pad, pressed: true, velocity: 100 }));
            pad_events.extend(r.released.into_iter().map(|pad| PadEvent { pad, pressed: false, velocity: 0 }));
            pane.splitter(ui, &mut self.cfg, avail.y, side_w, room);
            if side_open {
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(8.0, 6.0);
                    ui.set_width(side_w.min(ui.available_width()));
                    egui::ScrollArea::vertical().id_salt("project_side").auto_shrink([false, false]).show(ui, |ui| {
                        ui.set_width(ui.available_width() - 6.0);
                        action = self.player_side(ui, &project, &view);
                    });
                });
            }
        });

        if let Some(p) = &self.projects.player {
            let learn = LearnOptions { guide_colors: self.cfg.game.guide_colors, ..self.cfg.learn };
            if self.projects.sent_learn != Some(learn) {
                p.set_learn(learn);
                self.projects.sent_learn = Some(learn);
            }
            for ev in pad_events {
                p.pad(ev);
            }
        }
        match action {
            _ if back => {
                self.close_player();
                self.projects.list = None;
            }
            Some(PlayerAction::Start(m)) => self.with_player(|p| p.start_mode(m)),
            Some(PlayerAction::Stop) => self.with_player(Player::stop),
            Some(PlayerAction::Reset) => self.with_player(Player::reset),
            Some(PlayerAction::Page(i)) => self.with_player(|p| p.go_page(i)),
            Some(PlayerAction::Lights(set)) => {
                // Opnieuw openen met de andere lichten; de speler begint dan opnieuw.
                if let Some(id) = self.projects.open_id.clone() {
                    self.open_project_with_lights(&id, set);
                }
            }
            None => {}
        }
    }

    fn with_player(&self, f: impl FnOnce(&Player)) {
        if let Some(p) = &self.projects.player {
            f(p);
        }
    }

    /// Alles naast de Launchpad.
    fn player_side(&mut self, ui: &mut egui::Ui, project: &Project, view: &View) -> Option<PlayerAction> {
        let mut action = None;
        theme::card(ui, |ui| {
            ui.set_width(ui.available_width());
            self.transport_card(ui, project, view, &mut action);
        });
        if project.pages.len() > 1 {
            ui.add_space(6.0);
            theme::card(ui, |ui| {
                ui.set_width(ui.available_width());
                pages_card(ui, project, view, &mut action);
            });
        }
        // Projecten voor meerdere Launchpads: kies welke lichten deze Launchpad toont.
        if !self.projects.light_sets.is_empty() {
            ui.add_space(6.0);
            theme::card(ui, |ui| {
                ui.set_width(ui.available_width());
                let label = |i: Option<usize>| match i.and_then(|i| self.projects.light_sets.get(i)) {
                    Some((name, port)) => tf!("{name} (voor {port})", "{name} (for {port})"),
                    None => t!("Hoofdlichten", "Main lights").to_string(),
                };
                let current = self.projects.light_set;
                let mut pick = current;
                ui.horizontal(|ui| {
                    ui.label(theme::strong(t!("Lichten", "Lights")));
                    theme::info(
                        ui,
                        t!(
                            "Dit project stuurt lichten naar meerdere Launchpads. Kies welke op die van jou komen; de klanken blijven gelijk.",
                            "This project sends lights to several Launchpads. Choose which ones yours shows; the sounds stay the same."
                        ),
                    );
                });
                ui.add_space(4.0);
                let w = ui.available_width();
                let text = super::library::fit(ui, &label(current), &FontId::proportional(13.0), w - 40.0);
                theme::dropdown(ui, "light_set", &text, w, |ui| {
                    ui.selectable_value(&mut pick, None, label(None));
                    for i in 0..self.projects.light_sets.len() {
                        ui.selectable_value(&mut pick, Some(i), label(Some(i)));
                    }
                });
                if pick != current {
                    action = Some(PlayerAction::Lights(pick));
                }
            });
        }
        ui.add_space(6.0);
        theme::fold(ui, "project_learn", t!("Leren en lichten", "Learning and lights"), "", false, |ui| {
            if learn_settings(ui, &mut self.cfg.learn, &mut self.cfg.game.guide_colors) {
                self.cfg.save();
            }
        });
        theme::fold(ui, "project_about", t!("Over dit project", "About this project"), shown::status(project.report.status), false, |ui| about(ui, project, view));
        theme::fold(ui, "project_details", t!("Technische details", "Technical details"), "", false, |ui| self.technical(ui, project, view));
        action
    }

    /// Zelf drukken kan altijd; hier laat je het project spelen of leer je het.
    fn transport_card(&self, ui: &mut egui::Ui, project: &Project, view: &View, action: &mut Option<PlayerAction>) {
        if let Some(f) = view.loading {
            ui.label(theme::strong(t!("Klanken laden…", "Loading sounds…")));
            ui.add_space(4.0);
            thin_bar(ui, f);
            return;
        }
        let has_auto = project.timeline(TimelineKind::Performance).or(project.timeline(TimelineKind::Tutorial)).is_some();
        let has_learn = project.timeline(TimelineKind::Tutorial).or(project.timeline(TimelineKind::Performance)).is_some_and(|t| !t.notes.is_empty());
        let time = view.running && view.learn_step.is_none() && view.length_beats > 0.0;
        ui.horizontal(|ui| {
            ui.label(theme::strong(if view.running { view.mode } else { Mode::Play }.label()));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if theme::icon_button(ui, icon::UNDO, t!("Alles stil, lichten uit, terug naar de eerste pagina", "Silence, lights off, back to the first page")).clicked() {
                    *action = Some(PlayerAction::Reset);
                }
                if time {
                    ui.label(theme::small_label(format!("{} / {}", crate::util::fmt_time(view.seconds), crate::util::fmt_time(view.length_seconds))));
                }
            });
        });
        if view.running {
            let (frac, text) = match view.learn_step {
                Some((step, total)) => (
                    if total > 0 { step as f32 / total as f32 } else { 0.0 },
                    Some(tf!("Stap {} van {total} · druk de pads die oplichten", "Step {} of {total} · press the pads that light up", (step + 1).min(total))),
                ),
                None if time => ((view.beat / view.length_beats).clamp(0.0, 1.0) as f32, None),
                None => (0.0, None),
            };
            thin_bar(ui, frac);
            if let Some(t) = text {
                ui.label(theme::small_label(t));
            }
        } else {
            let text = if has_auto || has_learn {
                t!("Druk op de pads, of kies hieronder.", "Press the pads, or choose below.")
            } else {
                t!("Druk op de pads op je Launchpad, of klik ze aan.", "Press the pads on your Launchpad, or click them.")
            };
            ui.add(egui::Label::new(theme::small_label(text)).wrap());
        }
        if view.running || has_auto || has_learn {
            ui.add_space(8.0);
        }
        ui.horizontal_wrapped(|ui| {
            if view.running {
                if theme::primary_button(ui, icon::STOP, "Stop").clicked() {
                    *action = Some(PlayerAction::Stop);
                }
                if theme::button(ui, icon::RESTART, t!("Opnieuw", "Start over")).clicked() {
                    *action = Some(PlayerAction::Start(view.mode));
                }
                return;
            }
            if has_auto
                && theme::primary_button(ui, icon::PLAY, t!("Afspelen", "Play"))
                    .on_hover_text(t!("Het project speelt zichzelf, met klanken en lichten", "The project plays itself, with sounds and lights"))
                    .clicked()
            {
                *action = Some(PlayerAction::Start(Mode::Autoplay));
            }
            if has_learn
                && theme::button(ui, icon::TARGET, t!("Leren", "Learn")).on_hover_text(t!("De pads lichten op wanneer je ze moet drukken", "The pads light up when you should press them")).clicked()
            {
                *action = Some(PlayerAction::Start(Mode::Learn));
            }
        });
        if self.game.audio.is_none() {
            ui.add_space(4.0);
            theme::dot_label(ui, theme::BAD, self.audio_error.clone().unwrap_or_else(|| t!("Geen geluid", "No sound").to_string()));
        }
    }

    /// Voor wie het precies wil weten: devices, meldingen en metingen.
    fn technical(&self, ui: &mut egui::Ui, project: &Project, view: &View) {
        let st = &self.status;
        let (col, text) = match st.state {
            LinkState::Ready => (theme::GOOD, tf!("{} klaar", "{} ready", st.device.as_ref().map(|d| d.model.name()).unwrap_or("Launchpad"))),
            LinkState::Searching => (theme::FAINT(), t!("Geen Launchpad · speel met de muis", "No Launchpad · play with the mouse").to_string()),
            s if s.is_usable() => (theme::ACCENT(), s.label().to_string()),
            s => (theme::WARN, s.label().to_string()),
        };
        theme::dot_label(ui, col, text);
        if !st.message.is_empty() && st.state != LinkState::Ready {
            ui.add(egui::Label::new(theme::small_label(&st.message)).wrap());
        }
        if let Some(a) = &self.game.audio {
            theme::dot_label(ui, theme::GOOD, format!("{} · {} Hz", a.device_name, a.sample_rate));
        }
        ui.add_space(12.0);
        numbers(ui, project, view);
        if !project.report.devices.is_empty() {
            ui.add_space(16.0);
            ui.label(theme::overline(t!("Onderdelen uit het project", "Devices in the project")));
            for d in &project.report.devices {
                let col = match d.support {
                    Support::Native | Support::NotNeeded => theme::GOOD,
                    Support::Approximated => theme::ACCENT(),
                    Support::Unsupported | Support::Unknown => theme::FAINT(),
                };
                point(ui, col, &format!("{} ×{} · {}", shown::text(&d.name), d.count, shown::support(d.support)), &shown::text(&d.note));
            }
        }
        if !project.report.issues.is_empty() || !view.samples_failed.is_empty() {
            ui.add_space(16.0);
            ui.label(theme::overline(t!("Opmerkingen", "Notes")));
            for i in &project.report.issues {
                point(ui, if i.severity == Severity::Error { theme::BAD } else { theme::FAINT() }, "", &shown::text(&i.text));
            }
            for f in view.samples_failed.iter().take(20) {
                point(ui, theme::WARN, "", &tf!("Niet geladen: {f}", "Not loaded: {f}"));
            }
        }
    }

    // ---------- hardwaretest ----------

    fn hw_view(&mut self, ui: &mut egui::Ui) {
        let mut back = false;
        let mut palette_page = self.projects.hw.as_ref().map(|h| h.palette_page).unwrap_or(0);
        let mut clear = false;
        ui.horizontal(|ui| {
            back = theme::icon_button_sized(ui, icon::BACK, t!("Terug", "Back"), theme::CONTROL_H, false).clicked();
            ui.vertical(|ui| {
                ui.label(theme::title(t!("Hardwaretest", "Hardware test")));
                ui.label(theme::dim(t!("Druk elke knop één keer in.", "Press every button once.")));
            });
        });
        ui.add_space(12.0);
        ui.horizontal(|ui| {
            let tips = ["", t!("Paletnummers 0–63 op het speelveld", "Palette numbers 0–63 on the grid"), t!("Paletnummers 64–127 op het speelveld", "Palette numbers 64–127 on the grid")];
            let names = [t!("Knoppen", "Buttons"), t!("Kleuren 0–63", "Colours 0–63"), t!("Kleuren 64–127", "Colours 64–127")];
            if let Some(i) = theme::segmented(ui, &names, palette_page as usize, &tips) {
                palette_page = i as u8;
            }
            clear = theme::button(ui, icon::RESTART, t!("Opnieuw", "Start over")).clicked();
        });
        ui.add_space(16.0);
        let Some(hw) = &mut self.projects.hw else { return };
        hw.palette_page = palette_page;
        if clear {
            hw.pressed.clear();
        }
        let (frame, _) = hw_frame(hw);
        let all = hw_pads();
        let done = all.iter().filter(|p| hw.pressed.contains(p)).count();
        let avail = ui.available_size();
        let side = (avail.x * 0.34).clamp(240.0, 320.0);
        let size = avail.y.min(avail.x - side - 24.0).clamp(220.0, 680.0);
        let mut st = std::mem::take(&mut self.projects.pad_state);
        ui.horizontal_top(|ui| {
            let text_fn = |p: Pad| -> Option<String> {
                if palette_page == 0 {
                    return None;
                }
                let (c, r) = p.grid_pos()?;
                Some(format!("{}", (palette_page as usize - 1) * 64 + r as usize * 8 + c as usize))
            };
            let opts = PadOptions { pad_text: Some(&text_fn), ..Default::default() };
            pad_view::launchpad(ui, &frame, size, &mut st, &opts);
            ui.add_space(16.0);
            ui.vertical(|ui| {
                theme::card(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.label(theme::strong(t!("Knoppen", "Buttons")));
                    ui.label(RichText::new(format!("{done} / {}", all.len())).size(26.0).family(theme::semibold()).color(theme::TEXT()));
                    thin_bar(ui, done as f32 / all.len().max(1) as f32);
                    ui.add_space(4.0);
                    ui.add(egui::Label::new(theme::small_label(t!("Een knop wordt groen zodra PadPlay hem voelt.", "A button turns green as soon as PadPlay feels it."))).wrap());
                    ui.add_space(12.0);
                    let st = &self.status;
                    ui.label(theme::strong(t!("Verbinding", "Connection")));
                    let state = if st.message.is_empty() { st.state.label().to_string() } else { format!("{} · {}", st.state.label(), st.message) };
                    ui.add(egui::Label::new(theme::small_label(state)).wrap());
                    if let Some(c) = &st.device {
                        ui.label(theme::small_label(tf!("Uitvoer: {}", "Output: {}", c.out_name)));
                        let inputs = if st.inputs_open.is_empty() { t!("geen open", "none open").to_string() } else { st.inputs_open.join(", ") };
                        ui.label(theme::small_label(tf!("Invoer: {inputs}", "Input: {inputs}")));
                    }
                    if palette_page > 0 {
                        ui.add_space(12.0);
                        let text = t!(
                            "Vergelijk de kleuren op je Launchpad met die op het scherm; het scherm benadert ze.",
                            "Compare the colours on your Launchpad with those on screen; the screen approximates them."
                        );
                        ui.add(egui::Label::new(theme::small_label(text)).wrap());
                    }
                });
            });
        });
        self.projects.pad_state = st;
        if back {
            self.projects.hw = None;
            self.device.stop_text();
        }
    }
}

/// Minder vaak nodig, dus in een menu.
fn more_menu(ui: &mut egui::Ui, any: bool, busy: bool, wish: &mut Option<Wish>) {
    let more = theme::icon_button_sized(ui, icon::MORE, t!("Meer", "More"), theme::CONTROL_H, false);
    egui::Popup::menu(&more).show(|ui| {
        ui.set_min_width(230.0);
        let mut item = |ui: &mut egui::Ui, ic: &str, text: &str, tip: &str, w: Wish| {
            let r = ui.button(theme::icon_text(ic, text));
            let r = if tip.is_empty() { r } else { r.on_hover_text(tip) };
            if r.clicked() {
                *wish = Some(w);
                ui.close();
            }
        };
        ui.add_enabled_ui(!busy, |ui| {
            item(ui, icon::FOLDER, t!("Projectmap importeren", "Import a project folder"), "", Wish::Folder);
            if any {
                let tip = t!("Gebruik je originele bestanden met de nieuwste omzetter", "Use your original files with the latest converter");
                item(ui, icon::SYNC, t!("Alles opnieuw omzetten", "Convert all again"), tip, Wish::Refresh);
                item(ui, icon::DELETE, t!("Alles verwijderen", "Delete all"), "", Wish::DeleteAll);
            }
        });
        ui.separator();
        item(ui, icon::GRID, t!("Hardwaretest", "Hardware test"), t!("Knoppen en kleuren van je Launchpad controleren", "Check the buttons and colours of your Launchpad"), Wish::Hardware);
    });
}

/// Vraag vóór iets dat niet terug te draaien is: `Some(true)` = doen, `Some(false)` = toch niet.
fn ask_delete(ctx: &egui::Context, id: &str, head: &str, text: &str, yes: &str) -> Option<bool> {
    let mut answer = None;
    let resp = theme::modal(ctx, id).show(ctx, |ui| {
        ui.set_width(380.0);
        ui.add(egui::Label::new(theme::title(head)).wrap());
        ui.add_space(4.0);
        ui.add(egui::Label::new(theme::dim(text)).wrap());
        ui.add_space(16.0);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if theme::primary_button(ui, icon::DELETE, yes).clicked() {
                answer = Some(true);
            }
            if theme::button(ui, "", t!("Annuleren", "Cancel")).clicked() {
                answer = Some(false);
            }
        });
    });
    answer.or(resp.should_close().then_some(false))
}

/// Melding boven de projecten; `true` als je hem wegklikt.
fn notice(ui: &mut egui::Ui, color: Color32, head: &str, text: &str, lines: &[String]) -> bool {
    let mut close = false;
    theme::card(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            ui.label(RichText::new(icon::INFO).color(color));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                close = theme::icon_button(ui, icon::CLOSE, t!("Sluiten", "Close")).clicked();
                ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| ui.add(egui::Label::new(theme::strong(head)).truncate()));
            });
        });
        ui.add(egui::Label::new(theme::dim(text)).wrap());
        for l in lines.iter().take(12) {
            ui.label(theme::small_label(l));
        }
        if lines.len() > 12 {
            ui.label(theme::small_label(tf!("en {} meer", "and {} more", lines.len() - 12)));
        }
    });
    close
}

/// Alle pagina's om aan te klikken: ook die zonder paginaknop op de Launchpad (meer dan 8, of de Mini
/// MK3 met minder knoppen); het project wisselt er vaak ook zelf naartoe.
fn pages_card(ui: &mut egui::Ui, project: &Project, view: &View, action: &mut Option<PlayerAction>) {
    let buttons: HashSet<usize> = project.page_buttons.iter().map(|b| b.page).collect();
    let n = project.pages.len();
    ui.horizontal(|ui| {
        ui.label(theme::strong(t!("Pagina", "Page")));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| ui.label(theme::small_label(tf!("{} van {n}", "{} of {n}", view.page + 1))));
    });
    ui.add_space(4.0);
    // Even brede vakjes, zoveel als er op een rij passen.
    const GAP: f32 = 4.0;
    let width = ui.available_width();
    let columns = (((width + GAP) / (34.0 + GAP)) as usize).clamp(1, 8);
    // Liever twee gelijke rijen van vier dan zes en twee.
    let columns = if columns < 8 && n > columns { columns.min(4) } else { columns };
    let w = (width - GAP * (columns - 1) as f32) / columns as f32;
    let (area, _) = ui.allocate_exact_size(Vec2::new(width, n.div_ceil(columns) as f32 * (theme::CONTROL_H + GAP) - GAP), Sense::hover());
    for (i, page) in project.pages.iter().enumerate() {
        let r = Rect::from_min_size(area.min + Vec2::new((i % columns) as f32 * (w + GAP), (i / columns) as f32 * (theme::CONTROL_H + GAP)), Vec2::new(w, theme::CONTROL_H));
        let resp = ui.interact(r, ui.scope_id().with(("page", i)), Sense::click());
        let on = view.page == i;
        let fill = match (on, resp.hovered()) {
            (true, _) => theme::ACCENT_DIM(),
            (_, true) => theme::PRESSED(),
            _ => theme::HOVER(),
        };
        ui.painter().rect_filled(r, CornerRadius::same(theme::PILL), fill);
        let font = if on { FontId::new(13.0, theme::semibold()) } else { FontId::proportional(13.0) };
        ui.painter().text(r.center(), Align2::CENTER_CENTER, (i + 1).to_string(), font, if on { theme::ACCENT() } else { theme::TEXT() });
        resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, on, (i + 1).to_string()));
        let how = if buttons.contains(&i) {
            t!("Kan ook met de knop rechts op je Launchpad", "Also with the button on the right of your Launchpad")
        } else {
            t!("Het project wisselt hier zelf naartoe bij bepaalde pads", "The project goes here by itself on certain pads")
        };
        if resp.on_hover_text(format!("{}\n{how}", shown::text(&page.name))).clicked() {
            *action = Some(PlayerAction::Page(i));
        }
    }
}

/// Dunne balk die alleen laat zien hoe ver het is.
fn thin_bar(ui: &mut egui::Ui, frac: f32) {
    let (r, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 8.0), Sense::hover());
    let r = Rect::from_center_size(r.center(), Vec2::new(r.width(), 4.0));
    ui.painter().rect_filled(r, CornerRadius::same(2), theme::PRESSED());
    ui.painter().rect_filled(Rect::from_min_size(r.min, Vec2::new(r.width() * frac.clamp(0.0, 1.0), r.height())), CornerRadius::same(2), theme::ACCENT());
}

/// Het tempo, als het project er een heeft: een UniPack werkt met milliseconden.
fn tempo(from: SourceFormat, bpm: f64) -> Option<String> {
    (from != SourceFormat::UniPack).then(|| format!("{bpm:.0} BPM"))
}

/// Beeld van de hardwaretest: knoppen (grijs/groen) of paletkleuren.
fn hw_frame(hw: &HwTest) -> (Frame, PaletteLayer) {
    let mut frame = Frame::default();
    let mut pal: PaletteLayer = [0; 100];
    for p in hw_pads() {
        let idx = if hw.palette_page > 0 && p.is_grid() {
            let (c, r) = p.grid_pos().unwrap_or((0, 0));
            ((hw.palette_page as usize - 1) * 64 + r as usize * 8 + c as usize) as u8
        } else if hw.pressed.contains(&p) {
            21
        } else {
            1
        };
        pal[p.index()] = idx;
        frame.set(p, palette_rgb(idx));
    }
    (frame, pal)
}

/// Paletkleuren om uit te kiezen voor de stippen.
const DOT_COLORS: [u8; 10] = [3, 5, 9, 13, 21, 37, 45, 53, 57, 49];

/// Kleurkeuze voor een stip: eerst een eigen knop (`none_label`, waarde `None`), dan het palet.
fn dot_color_row(ui: &mut egui::Ui, value: &mut Option<u8>, none_label: &str) -> bool {
    let mut changed = false;
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = Vec2::new(4.0, 4.0);
        if theme::pill(ui, none_label, value.is_none()).clicked() && value.is_some() {
            *value = None;
            changed = true;
        }
        for c in DOT_COLORS {
            let p = palette_rgb(c);
            if theme::swatch(ui, Color32::from_rgb(p.r, p.g, p.b), *value == Some(c), 18.0).clicked() && *value != Some(c) {
                *value = Some(c);
                changed = true;
            }
        }
    });
    changed
}

/// Eén regel met links de naam en rechts een schakelaar.
fn toggle_row(ui: &mut egui::Ui, on: &mut bool, label: &str, tip: &str) -> bool {
    let mut changed = false;
    theme::row(ui, label, |ui| changed = theme::toggle(ui, on).on_hover_text(tip).changed());
    changed
}

/// Instellingen voor Leren en Afspelen. Geeft `true` als er iets veranderde.
fn learn_settings(ui: &mut egui::Ui, o: &mut LearnOptions, colors: &mut crate::game::GuideColors) -> bool {
    let mut changed = false;
    ui.label(theme::overline(t!("Leren", "Learn")));
    let tips = [
        t!("De stippen lopen mee op het tempo van het project", "The dots follow the tempo of the project"),
        t!("Gaat pas verder als je de juiste pads drukt; bij twee tegelijk moeten beide", "Waits until you press the right pads; for two at once, both are needed"),
    ];
    ui.horizontal(|ui| {
        if let Some(i) = theme::segmented(ui, &[t!("Op tempo", "In tempo"), t!("Wacht op mij", "Wait for me")], usize::from(o.wait), &tips) {
            o.wait = i == 1;
            changed = true;
        }
    });
    changed |= toggle_row(
        ui,
        &mut o.lights_learn,
        t!("Lichteffecten", "Light effects"),
        t!("Uit: alleen de stippen branden, zodat je de volgende goed ziet", "Off: only the dots light up, so the next one is easy to see"),
    );
    changed |= toggle_row(
        ui,
        &mut o.wrong_flash,
        t!("Rood knipperen bij fout", "Flash red when wrong"),
        t!("Bij 'Wacht op mij' knippert een verkeerde pad kort rood", "With 'Wait for me' a wrong pad briefly flashes red"),
    );
    ui.add_space(12.0);
    ui.label(theme::overline(t!("Afspelen", "Playback")));
    changed |= toggle_row(ui, &mut o.lights_auto, t!("Lichteffecten", "Light effects"), t!("Uit: alleen de stip (als die aan staat)", "Off: only the dot (if it is on)"));
    changed |= toggle_row(ui, &mut o.guide_auto, t!("Stip tonen", "Show dot"), t!("Laat zien welke pad het project nu en straks drukt", "Shows which pad the project presses now and next"));
    ui.add_space(12.0);
    ui.label(theme::overline(t!("Kleur van de stip", "Dot colour")));
    ui.label(theme::small_label(t!("Nu drukken", "Press now")));
    changed |= dot_color_row(ui, &mut o.guide_color, t!("Zoals project", "As project"));
    ui.label(theme::small_label(t!("Volgende", "Next")));
    changed |= dot_color_row(ui, &mut o.next_color, t!("Uit", "Off"));
    ui.add_space(4.0);
    changed |= super::settings::guide_color_settings(ui, colors);
    changed
}

/// Regel met een stip; de tekst loopt netjes door onder zichzelf.
fn point(ui: &mut egui::Ui, color: Color32, head: &str, text: &str) {
    ui.horizontal_top(|ui| {
        let (r, _) = ui.allocate_exact_size(Vec2::new(8.0, 16.0), Sense::hover());
        ui.painter().circle_filled(r.center() + Vec2::new(0.0, 1.0), 3.0, color);
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 1.0;
            if !head.is_empty() {
                ui.add(egui::Label::new(RichText::new(head).size(12.5).color(theme::TEXT())).wrap());
            }
            if !text.is_empty() {
                ui.add(egui::Label::new(theme::small_label(text)).wrap());
            }
        });
    });
}

/// Naam links, waarde rechts.
fn fact(ui: &mut egui::Ui, name: &str, value: &str) {
    ui.horizontal(|ui| {
        ui.label(theme::small_label(name));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| ui.add(egui::Label::new(RichText::new(value).size(12.0).color(theme::TEXT())).truncate()).on_hover_text(value));
    });
}

/// Waar het vandaan komt, wat erin zit en hoe goed elk onderdeel werkt.
fn about(ui: &mut egui::Ui, project: &Project, view: &View) {
    fact(ui, t!("Gemaakt met", "Made with"), &shown::text(&project.meta.source));
    if !project.meta.author.is_empty() {
        fact(ui, t!("Maker", "Author"), &project.meta.author);
    }
    fact(ui, t!("Bestand", "File"), &project.meta.source_file);
    if let Some(t) = project.timeline(TimelineKind::Tutorial) {
        fact(ui, "Tutorial", t.origin.label());
    }
    if !view.samples_failed.is_empty() {
        let n = view.samples_failed.len();
        fact(ui, t!("Klanken", "Sounds"), &tf!("{n} niet geladen", "{n} not loaded"));
    }
    ui.add_space(8.0);
    for a in project.report.areas.iter().filter(|a| a.level != Level::Absent) {
        let col = match a.level {
            Level::Full => theme::GOOD,
            Level::Partial => theme::ACCENT(),
            Level::None | Level::Absent => theme::FAINT(),
        };
        point(ui, col, &format!("{} · {}", shown::text(&a.name), shown::level(a.level)), &shown::text(&a.detail));
    }
}

fn numbers(ui: &mut egui::Ui, project: &Project, view: &View) {
    let input = if view.input.count > 0 { format!("{:.2} / {:.2} ms", view.input.avg_ms, view.input.max_ms) } else { "–".into() };
    fact(ui, t!("Knop verwerkt (gem. / max)", "Press handled (avg / max)"), &input);
    fact(ui, t!("Vertraging geluidskaart", "Sound card latency"), &format!("{:.1} ms", view.audio_latency_ms));
    fact(ui, t!("Klanken gestart", "Sounds started"), &view.sounds_started.to_string());
    fact(ui, t!("Lichtgebeurtenissen", "Light events"), &view.light_events.to_string());
    fact(ui, t!("Samples geladen", "Samples loaded"), &format!("{} / {} · {:.0} MB", view.samples_loaded, project.samples.len(), view.memory_mb));
    fact(ui, t!("Laadtijd", "Load time"), &format!("{:.0} ms", view.load_ms));
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Meerdere bronnen tegelijk: dubbele, al wachtende en de lopende import vallen weg.
    #[test]
    fn new_sources_skip_duplicates_and_running_imports() {
        let p = |s: &str| PathBuf::from(s);
        let queued = [Request::Import(p("b.zip"))].into();
        let running = p("a.zip");
        let new = new_sources(vec![p("a.zip"), p("b.zip"), p("c.als"), p("c.als"), p("d.zip")], &queued, Some(&running));
        assert_eq!(new, [p("c.als"), p("d.zip")]);
    }

    fn summary(id: &str, title: &str, source: &str) -> Summary {
        let meta = crate::project::model::Meta { title: title.into(), source: source.into(), source_file: format!("{id}.zip"), ..Default::default() };
        Summary { id: id.into(), meta, bpm: 120.0, pages: 1, pads: 1, lights: 0, status: Compat::default(), has_tutorial: false, has_autoplay: false }
    }

    #[test]
    fn project_search_and_favorites_filter() {
        let list = [summary("a", "Alone Marshmello", "Ableton Live 11"), summary("b", "Faded", "UniPack"), summary("c", "Lost Control", "Ableton Live 12")];
        assert_eq!(visible_projects(&list, "", |_| true), [0, 1, 2]);
        // Hoofdletters maken niet uit; zoeken op titel en op bron.
        assert_eq!(visible_projects(&list, "FADED", |_| true), [1]);
        assert_eq!(visible_projects(&list, "ableton", |_| true), [0, 2]);
        // Alle woorden moeten passen, in willekeurige volgorde.
        assert_eq!(visible_projects(&list, "live lost", |_| true), [2]);
        assert!(visible_projects(&list, "bestaat niet", |_| true).is_empty());
        // Favorieten, alleen of gecombineerd met zoeken.
        let favs = ["b".to_string(), "c".to_string()];
        assert_eq!(visible_projects(&list, "", |s| favs.contains(&s.id)), [1, 2]);
        assert_eq!(visible_projects(&list, "ableton", |s| favs.contains(&s.id)), [2]);
        // Bronbestand telt ook.
        assert_eq!(visible_projects(&list, "b.zip", |_| true), [1]);
    }
}
