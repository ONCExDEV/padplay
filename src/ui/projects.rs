//! Projecten: Launchpad-projecten (Ableton, UniPack, Apollo) importeren en zelfstandig spelen.
//!
//! Twee schermen: de projectbibliotheek (importeren, kaartjes) en de speler (virtuele Launchpad,
//! Spelen / Leren / Automatisch, status en diagnose). Een hardwaretest controleert knoppen en
//! paletkleuren op de echte Launchpad; PadPlay meldt alleen wat de gebruiker zelf bevestigt.

use super::pad_view::{self, PadOptions, PadState};
use super::panes::{self, Pane};
use super::shell::{Dragged, GroupEvent, NameOf};
use super::theme::{self, icon};
use super::{App, Tab};
use crate::config::ProjectSort;
use crate::device::palette::palette_rgb;
use crate::device::{Frame, LinkState, Pad, PadEvent, PaletteLayer};
use crate::project::importer::{self, ImportJob, Msg, Request};
use crate::project::model::{Compat, Level, Origin, Project, Severity, Support, TimelineKind};
use crate::project::runtime::{LearnOptions, Mode, Player, View};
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

/// Een knop in het spelerscherm die iets met de speler doet (na het tekenen uitgevoerd).
type PlayerAction = Box<dyn FnOnce(&Player)>;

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
    show_diag: bool,
    confirm_delete: Option<String>,
    confirm_delete_all: bool,
    deleting: Option<crossbeam_channel::Receiver<Vec<String>>>,
    search_folder: Option<PathBuf>,
    hw: Option<HwTest>,
    /// Krijgt de speler de knoppen nu rechtstreeks?
    tapped: bool,
    /// Laatst naar de speler gestuurde instellingen voor Leren en Automatisch.
    sent_learn: Option<LearnOptions>,
    /// Kaart met instellingen voor Leren en Automatisch uitgeklapt.
    show_learn: bool,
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

/// Zijpaneel van de projectspeler (status en diagnose).
const PROJECT_SIDE: Pane = Pane { id: "project_side", min: 300.0, max: 760.0, on_right: true };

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

fn compat_color(c: Compat) -> Color32 {
    match c {
        Compat::FullySupported | Compat::Playable => theme::GOOD,
        Compat::PartiallySupported | Compat::MissingAssets | Compat::UnsupportedDevices => theme::WARN,
        Compat::UnsupportedProject | Compat::InvalidProject => theme::BAD,
    }
}

fn level_color(l: Level) -> Color32 {
    match l {
        Level::Full => theme::GOOD,
        Level::Partial => theme::WARN,
        Level::None => theme::BAD,
        Level::Absent => theme::FAINT(),
    }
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
                        self.toast_info("Alle projecten verwijderd");
                    } else {
                        self.toast_bad("Sommige projecten konden niet worden verwijderd");
                        self.projects.import_error = Some(failed.join("\n"));
                    }
                }
                Err(crossbeam_channel::TryRecvError::Disconnected) => {
                    self.projects.deleting = None;
                    self.projects.list = None;
                    self.toast_bad("Verwijderen is onderbroken");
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
                        self.toast_info(format!("'{}': {n} {} ontbrak, vorige versie behouden", o.title, if n == 1 { "bestand" } else { "bestanden" }));
                        self.projects.import_kept = Some((o.title.clone(), o.kept_previous.clone()));
                    } else if o.already {
                        self.toast_info(format!("'{}' was al geïmporteerd", o.title));
                    } else {
                        self.toast_good(format!("'{}' geïmporteerd · {}", o.title, o.status.label()));
                    }
                    if o.status.can_play() {
                        self.open_project(&o.id);
                    }
                }
                Err(e) => {
                    if e != "geannuleerd" {
                        self.toast_bad("Importeren mislukt");
                    }
                    self.projects.import_error = Some(e);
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
            self.toast_info("Wacht tot de huidige projectbewerking klaar is");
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
            Err(e) if e == "geannuleerd" => batch.cancelled += 1,
            Err(e) => batch.failed.push(format!("{label}: {e}")),
        }
        if !self.projects.queue.is_empty() {
            self.start_next_import();
            return;
        }
        let Some(b) = self.projects.batch.take() else { return };
        let operation = if b.refreshing { "opnieuw omgezet" } else { "geïmporteerd" };
        let mut parts = vec![format!("{} van {} {operation}", b.imported, b.total)];
        if b.already > 0 {
            parts.push(format!("{} al aanwezig", b.already));
        }
        if !b.kept.is_empty() {
            parts.push(format!("{} met vorige versie behouden", b.kept.len()));
        }
        if b.cancelled > 0 {
            parts.push(format!("{} geannuleerd", b.cancelled));
        }
        if !b.failed.is_empty() {
            parts.push(format!("{} mislukt", b.failed.len()));
        }
        let summary = parts.join(" · ");
        if b.failed.is_empty() {
            self.toast_good(summary);
        } else {
            self.toast_bad(summary);
            self.projects.import_error = Some(b.failed.join("\n"));
        }
        if !b.kept.is_empty() {
            self.toast_info(format!("Bestanden ontbraken bij: {}. De vorige versie is behouden; importeer ze los voor de details", b.kept.join(", ")));
        }
    }

    pub(super) fn import_project(&mut self, path: PathBuf) {
        self.import_projects(vec![path]);
    }

    fn refresh_projects(&mut self, list: Vec<Summary>) {
        let search = if list.iter().any(|s| !s.meta.source_path.as_ref().is_some_and(|p| p.exists())) {
            let mut dialog = rfd::FileDialog::new().set_title("Kies de map met je oorspronkelijke Launchpad-projecten");
            if let Some(dir) = &self.projects.search_folder {
                dialog = dialog.set_directory(dir);
            }
            let Some(folder) = dialog.pick_folder() else { return };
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
            Err(e) => self.toast_bad(format!("Kan verwijderen niet starten: {e}")),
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
                self.toast_bad(format!("Kan het project niet openen: {e}"));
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
        self.projects.show_diag = false;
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
        theme::browser_heading(ui, "Projecten");
        let list = self.projects.list.as_deref().unwrap_or_default();
        let favorites = list.iter().filter(|s| self.cfg.is_project_favorite(&s.id)).count();
        let mut view = self.projects.view;
        let mut drop: Option<(Vec<String>, ProjectView)> = None;
        for (v, ic, name, n) in [(ProjectView::All, icon::GRID, "Alle projecten", list.len()), (ProjectView::Favorites, icon::HEART, "Favorieten", favorites)] {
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
                self.toast_good(format!("Verplaatst naar '{name}'"));
            }
            None => {
                self.cfg.project_folder.remove(id);
                self.toast_good("Uit de map gehaald");
            }
        }
    }

    /// Lijst om tijdens het spelen van project te wisselen.
    fn project_switcher(&mut self, ui: &mut egui::Ui) {
        let list = self.projects.list.clone().unwrap_or_default();
        theme::search_field(ui, &mut self.projects.search, "Zoek een project");
        ui.add_space(6.0);
        let open_id = self.projects.open_id.clone();
        let mut open: Option<String> = None;
        let row = |ui: &mut egui::Ui, s: &Summary, fav: bool, open: &mut Option<String>| {
            let ic = if !s.status.can_play() {
                icon::WARNING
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
                let recent: Vec<&Summary> = self.cfg.recent_projects.iter().filter_map(|id| list.iter().find(|s| s.id == *id)).collect();
                if recent.len() > 1 {
                    theme::browser_heading(ui, "Laatst geopend");
                    for s in recent {
                        row(ui, s, self.cfg.is_project_favorite(&s.id), &mut open);
                    }
                    ui.add_space(6.0);
                }
            }
            theme::browser_heading(ui, "Alle projecten");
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
        let title = match self.projects.view {
            ProjectView::All => "Projecten".to_string(),
            ProjectView::Favorites => "Favorieten".into(),
            ProjectView::Folder(id) => self.cfg.project_folders.iter().find(|f| f.id == id).map(|f| f.name.clone()).unwrap_or_default(),
        };
        let n = self.shown_projects(&list).len();
        let sub = if n == 1 { "1 project".to_string() } else { format!("{n} projecten") };
        let mut pick_file = false;
        let mut pick_dir = false;
        let mut hw = false;
        let mut refresh = false;
        theme::toolbar(ui, &title, &sub, |ui| {
            ui.add_enabled_ui(!busy, |ui| {
                if theme::header_button(ui, icon::ADD, "Importeren").on_hover_text("ZIP, .als, UniPack of Apollo-project; meerdere tegelijk kiezen kan").clicked() {
                    pick_file = true;
                }
            });
            // Minder vaak nodig: in het menu.
            let mut delete_all = false;
            let more = theme::icon_button_sized(ui, icon::MORE, "Meer", theme::CONTROL_H, false);
            egui::Popup::menu(&more).show(|ui| {
                ui.set_min_width(230.0);
                ui.add_enabled_ui(!busy, |ui| {
                    if ui.button(theme::icon_text(icon::FOLDER, "Uitgepakte projectmap importeren")).clicked() {
                        pick_dir = true;
                        ui.close();
                    }
                    if !list.is_empty() {
                        if ui.button(theme::icon_text(icon::SYNC, "Alles opnieuw omzetten")).on_hover_text("Gebruik je originele bestanden met de huidige PadPlay-omzetter").clicked() {
                            refresh = true;
                            ui.close();
                        }
                        if ui.button(theme::icon_text(icon::DELETE, "Alles verwijderen")).clicked() {
                            delete_all = true;
                            ui.close();
                        }
                    }
                });
                ui.separator();
                if ui.button(theme::icon_text(icon::GRID, "Hardwaretest")).on_hover_text("Knoppen en kleuren van je Launchpad controleren").clicked() {
                    hw = true;
                    ui.close();
                }
            });
            if delete_all {
                self.projects.confirm_delete_all = true;
            }
            let mut sort = self.cfg.project_sort;
            theme::dropdown(ui, "project_sort", sort.name(), 106.0, |ui| {
                for s in ProjectSort::ALL {
                    ui.selectable_value(&mut sort, s, s.name());
                }
            });
            self.cfg.project_sort = sort;
            theme::search_box(ui, &mut self.projects.search, "Zoek een project");
        });
        ui.add_space(14.0);
        self.confirm_delete_project(ui.ctx());
        if self.projects.confirm_delete_all {
            let mut confirm = false;
            let mut cancel = false;
            let resp = theme::modal(ui.ctx(), "projects_delete_all").show(ui.ctx(), |ui| {
                ui.label(theme::title("Alle projecten verwijderen?"));
                ui.label(theme::dim("Hiermee verwijder je de geïmporteerde kopieën uit PadPlay. Je originele bestanden blijven staan."));
                ui.horizontal(|ui| {
                    cancel = theme::button(ui, icon::CLOSE, "Annuleren").clicked();
                    confirm = theme::button(ui, icon::DELETE, "Alles verwijderen").clicked();
                });
            });
            if confirm || cancel || resp.should_close() {
                self.projects.confirm_delete_all = false;
            }
            if confirm && !busy {
                self.delete_all_projects(list);
            }
            return;
        }
        if refresh {
            self.refresh_projects(list);
            return;
        }
        if pick_file && let Some(files) = rfd::FileDialog::new().set_title("Launchpad-projecten importeren").add_filter("Project", &["zip", "uni", "als", "approj", "aptrk"]).pick_files() {
            self.import_projects(files);
        }
        if pick_dir && let Some(p) = rfd::FileDialog::new().set_title("Projectmap kiezen").pick_folder() {
            self.import_project(p);
        }
        if hw {
            self.game.stop();
            self.projects.hw = Some(HwTest::default());
            return;
        }

        if self.projects.deleting.is_some() {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(theme::dim("Projecten verwijderen…"));
            });
            return;
        }
        if let Some(job) = &self.projects.import {
            let mut cancel = false;
            // In een reeks: welke van hoeveel.
            let position = self.projects.batch.as_ref().map(|b| format!(" ({} van {})", b.total - self.projects.queue.len(), b.total)).unwrap_or_default();
            theme::card(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.add(egui::Spinner::new().size(14.0).color(theme::MUTED()));
                    let operation = if self.projects.batch.as_ref().is_some_and(|b| b.refreshing) { "Opnieuw omzetten" } else { "Importeren" };
                    ui.label(theme::strong(format!("{operation}{position}: {}", job.request.label())));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if theme::button(ui, icon::CLOSE, "Annuleren").clicked() {
                            cancel = true;
                        }
                    });
                });
                ui.add_space(6.0);
                ui.label(theme::small_label(&job.step));
                ui.add(egui::ProgressBar::new(job.frac).desired_height(4.0).fill(theme::ACCENT()));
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
            ui.add_space(10.0);
        }
        if let Some(err) = self.projects.import_error.clone() {
            let mut close = false;
            theme::card(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.label(RichText::new(icon::WARNING).color(theme::BAD));
                    ui.label(theme::strong("Projectbewerking mislukt"));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if theme::icon_button(ui, icon::CLOSE, "Sluiten").clicked() {
                            close = true;
                        }
                    });
                });
                ui.label(theme::dim(err));
            });
            if close {
                self.projects.import_error = None;
            }
            ui.add_space(10.0);
        }
        if let Some((title, missing)) = self.projects.import_kept.clone() {
            let mut close = false;
            theme::card(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.label(RichText::new(icon::WARNING).color(theme::WARN));
                    ui.label(theme::strong(format!("Vorige versie van '{title}' behouden")));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if theme::icon_button(ui, icon::CLOSE, "Sluiten").clicked() {
                            close = true;
                        }
                    });
                });
                ui.label(theme::dim("Deze import mist bestanden die de bestaande versie wel heeft. Het bestaande project, met zijn samples en lichtbestanden, is niet gewijzigd. Ontbrekend:"));
                for m in &missing {
                    ui.label(theme::small_label(m));
                }
            });
            if close {
                self.projects.import_kept = None;
            }
            ui.add_space(10.0);
        }

        if list.is_empty() && !busy {
            theme::empty_state(ui, icon::IMPORT, "Nog geen projecten", "Sleep een Launchpad-project in dit venster: een ZIP, map, .als (Ableton), UniPack (UniPad) of .approj (Apollo).");
            return;
        }
        let visible = self.shown_projects(&list);
        if visible.is_empty() {
            let (head, text) = match self.projects.view {
                _ if !self.projects.search.trim().is_empty() => ("Niets gevonden", "Probeer een ander woord."),
                ProjectView::Favorites => ("Nog geen favorieten", "Wijs een project aan en klik op het hartje."),
                ProjectView::Folder(_) => ("Deze map is nog leeg", "Sleep er projecten naartoe, of klik met rechts op een project."),
                ProjectView::All => ("Nog geen projecten", ""),
            };
            theme::empty_hint(ui, icon::GRID, head, text);
            return;
        }
        let act = self.project_rows(ui, &list, &visible);
        if let Some((i, a)) = act {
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

    /// De rijen van de bibliotheek: naam met tempo en pads; de rest zie je bij aanwijzen.
    fn project_rows(&mut self, ui: &mut egui::Ui, list: &[Summary], visible: &[usize]) -> Option<(usize, Act)> {
        let mut act = None;
        let row_h = 58.0;
        let width = ui.available_width() - 6.0;
        let typing = theme::typing(ui.ctx());
        let f2 = !typing && ui.input(|i| i.key_pressed(egui::Key::F2));
        ui.spacing_mut().item_spacing.y = 0.0;
        egui::ScrollArea::vertical().id_salt("projects_list").auto_shrink([false, false]).show_rows(ui, row_h, visible.len(), |ui, range| {
            for &i in &visible[range] {
                let s = &list[i];
                let (r, resp) = ui.allocate_exact_size(Vec2::new(width, row_h), Sense::click_and_drag());
                let plays = s.status.can_play();
                let hovered = resp.hovered();
                let over = |q: Rect| resp.hover_pos().is_some_and(|p| q.contains(p));
                if hovered {
                    ui.painter().rect_filled(r.shrink2(Vec2::new(0.0, 2.0)), CornerRadius::same(theme::CARD_RADIUS), theme::HOVER());
                }
                let tile = Rect::from_center_size(pos2(r.left() + 32.0, r.center().y), Vec2::splat(42.0));
                super::library::placeholder(ui.painter(), tile, &s.meta.title);
                if hovered && plays {
                    ui.painter().rect_filled(tile, CornerRadius::same(4), Color32::from_black_alpha(120));
                    theme::paint_play(ui.painter(), tile.center(), 7.0, false, Color32::WHITE);
                }
                let x = r.left() + 68.0;
                let (bpm_x, pads_x) = (r.right() - 260.0, r.right() - 170.0);
                let name_r = Rect::from_min_max(pos2(x - 4.0, r.center().y - 22.0), pos2(bpm_x - 24.0, r.center().y + 2.0));
                if let Some((_, text, fresh)) = self.projects.naming.as_mut().filter(|n| n.0 == s.id) {
                    match theme::name_field_at(ui, name_r, "", text, fresh) {
                        theme::Naming::Busy => {}
                        theme::Naming::Cancel => self.projects.naming = None,
                        theme::Naming::Done => {
                            act = Some((i, Act::Named(text.clone())));
                            self.projects.naming = None;
                        }
                    }
                } else {
                    let tf = FontId::new(14.0, theme::semibold());
                    let title = super::library::fit(ui, &s.meta.title, &tf, name_r.width() - 4.0);
                    ui.painter().text(pos2(x, r.center().y - 10.0), Align2::LEFT_CENTER, title, tf, if plays { theme::TEXT() } else { theme::MUTED() });
                }
                let p = ui.painter();
                let small = FontId::proportional(12.5);
                // Alleen melden wat niet helemaal klopt; "speelbaar" spreekt vanzelf.
                let pages = if s.pages == 1 { "1 pagina".to_string() } else { format!("{} pagina's", s.pages) };
                let g = p.layout_no_wrap(pages, small.clone(), theme::MUTED());
                let gx = x + g.size().x;
                p.galley(pos2(x, r.center().y + 10.0 - g.size().y / 2.0), g, theme::MUTED());
                if !matches!(s.status, Compat::FullySupported | Compat::Playable) {
                    p.circle_filled(pos2(gx + 13.0, r.center().y + 11.0), 3.0, compat_color(s.status));
                    p.text(pos2(gx + 22.0, r.center().y + 10.0), Align2::LEFT_CENTER, s.status.label(), small.clone(), theme::MUTED());
                }
                p.text(pos2(bpm_x, r.center().y), Align2::LEFT_CENTER, format!("{:.0} BPM", s.bpm), small.clone(), theme::MUTED());
                p.text(pos2(pads_x, r.center().y), Align2::LEFT_CENTER, format!("{} pads", s.pads), small, theme::MUTED());
                let heart = Rect::from_center_size(pos2(r.right() - 64.0, r.center().y), Vec2::splat(30.0));
                let more = Rect::from_center_size(pos2(r.right() - 28.0, r.center().y), Vec2::splat(30.0));
                let fav = self.cfg.is_project_favorite(&s.id);
                let tint = |q: Rect| if over(q) { theme::TEXT() } else { theme::FAINT() };
                if fav || hovered {
                    p.text(heart.center(), Align2::CENTER_CENTER, if fav { icon::HEART_FILL } else { icon::HEART }, FontId::proportional(14.5), if fav { theme::ACCENT() } else { tint(heart) });
                }
                if hovered {
                    p.text(more.center(), Align2::CENTER_CENTER, icon::MORE, FontId::proportional(14.0), tint(more));
                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                    if f2 {
                        act = Some((i, Act::Rename));
                    }
                }
                let menu_click = resp.clicked() && over(more);
                if resp.clicked() && !menu_click {
                    if over(heart) {
                        act = Some((i, Act::Favorite));
                    } else if plays {
                        act = Some((i, Act::Open(Tab::Projects)));
                    } else {
                        act = Some((i, Act::Why));
                    }
                }
                if resp.drag_started() {
                    resp.dnd_set_drag_payload(Dragged::Projects(vec![s.id.clone()]));
                }
                let menu = egui::Popup::context_menu(&resp).id(resp.id.with("menu"));
                let menu = if menu_click { menu.open_memory(Some(egui::SetOpenCommand::Bool(true))).at_pointer_fixed() } else { menu };
                menu.show(|ui| act = self.project_menu(ui, s).map(|a| (i, a)).or(act.take()));
            }
        });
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
            item(ui, icon::PLAY, "Openen", Act::Open(Tab::Projects));
            item(ui, icon::GRID, "Op het Podium spelen", Act::Open(Tab::Stage));
            ui.separator();
        }
        item(ui, icon::EDIT, "Naam wijzigen  (F2)", Act::Rename);
        if self.cfg.project_names.contains_key(&s.id) {
            item(ui, icon::UNDO, "Oorspronkelijke naam", Act::Named(String::new()));
        }
        let fav = self.cfg.is_project_favorite(&s.id);
        item(ui, if fav { icon::HEART_FILL } else { icon::HEART }, if fav { "Uit favorieten" } else { "Aan favorieten toevoegen" }, Act::Favorite);
        let now = self.cfg.project_folder.get(&s.id).copied().filter(|id| self.cfg.project_folders.iter().any(|f| f.id == *id));
        ui.menu_button(theme::icon_text(icon::FOLDER, "Verplaatsen naar"), |ui| {
            for f in self.cfg.project_folders.iter().filter(|f| now != Some(f.id)) {
                item(ui, icon::FOLDER, &f.name, Act::Move(Some(f.id)));
            }
            item(ui, icon::ADD, "Nieuwe map", Act::MoveNew);
            if now.is_some() {
                item(ui, icon::CLOSE, "Uit de map halen", Act::Move(None));
            }
        });
        ui.separator();
        item(ui, icon::DELETE, "Verwijderen", Act::Delete);
        ui.separator();
        ui.label(theme::small_label(format!("{} · {} lichteffecten{}", s.meta.source, s.lights, if s.has_tutorial { " · met tutorial" } else { "" })));
        if s.meta.converter < crate::project::model::CONVERTER_VERSION {
            ui.label(theme::small_label("Omgezet met een oudere PadPlay")).on_hover_text("Kies rechtsboven bij het menu 'Alles opnieuw omzetten'");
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
            Act::Why => self.toast_info(format!("Kan niet spelen: {}", s.status.label())),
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
                let f = crate::config::add_folder(&mut self.cfg.project_folders, "Nieuwe map");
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
        let (mut yes, mut no) = (false, false);
        let resp = theme::modal(ctx, "project_delete").show(ctx, |ui| {
            ui.set_width(380.0);
            ui.label(theme::title(format!("'{title}' verwijderen?")));
            ui.add_space(4.0);
            ui.add(egui::Label::new(theme::dim("Het project verdwijnt uit PadPlay. Je originele bestand blijft staan.")).wrap());
            ui.add_space(14.0);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                yes = theme::button(ui, icon::DELETE, "Verwijderen").clicked();
                no = theme::button(ui, icon::CLOSE, "Annuleren").clicked();
            });
        });
        if yes || no || resp.should_close() {
            self.projects.confirm_delete = None;
        }
        if yes {
            match store::delete(&id) {
                Ok(()) => {
                    self.cfg.project_favorites.retain(|f| *f != id);
                    self.cfg.recent_projects.retain(|f| *f != id);
                    self.cfg.project_names.remove(&id);
                    self.cfg.project_folder.remove(&id);
                    self.toast_info(format!("'{title}' verwijderd"));
                }
                Err(e) => self.toast_bad(format!("Verwijderen mislukt: {e}")),
            }
            self.projects.list = None;
        }
    }

    // ---------- speler ----------

    fn player_view(&mut self, ui: &mut egui::Ui) {
        let Some(player) = &self.projects.player else { return };
        let view: View = player.view();
        let project: Arc<Project> = player.project.clone();
        let mut back = false;
        let mut action: Option<PlayerAction> = None;
        let mut relight: Option<Option<usize>> = None;

        // Kop.
        ui.horizontal(|ui| {
            if theme::icon_button(ui, icon::BACK, "Terug naar de projecten").clicked() {
                back = true;
            }
            ui.vertical(|ui| {
                ui.label(theme::title(&project.meta.title));
                ui.label(theme::dim(format!("{:.0} BPM", project.bpm))).on_hover_text(&project.meta.source);
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if theme::button(ui, icon::GRID, "Podium").on_hover_text("Alleen de Launchpad, groot en donker tot je drukt").clicked() {
                    self.stage.direct = true;
                    self.tab = Tab::Stage;
                }
                theme::chip(ui, compat_color(project.report.status), project.report.status.label());
                // Projecten voor meerdere Launchpads: kies welke lichten deze Launchpad toont.
                if !self.projects.light_sets.is_empty() {
                    let label = |i: Option<usize>| match i.and_then(|i| self.projects.light_sets.get(i)) {
                        Some((name, port)) => format!("{name} (voor {port})"),
                        None => "Hoofdlichten".to_string(),
                    };
                    let current = self.projects.light_set;
                    let mut pick = current;
                    egui::ComboBox::from_id_salt("light_set")
                        .selected_text(label(current))
                        .show_ui(ui, |ui| {
                            ui.selectable_value(&mut pick, None, label(None));
                            for i in 0..self.projects.light_sets.len() {
                                ui.selectable_value(&mut pick, Some(i), label(Some(i)));
                            }
                        })
                        .response
                        .on_hover_text("Dit project stuurt lichten naar meerdere Launchpads. Kies welke lichten op jouw Launchpad komen; de klanken blijven gelijk.");
                    ui.label(theme::dim("Lichten"));
                    if pick != current {
                        relight = Some(pick);
                    }
                }
            });
        });
        ui.add_space(12.0);

        let has_auto = project.timeline(TimelineKind::Performance).or(project.timeline(TimelineKind::Tutorial)).is_some();
        let has_learn = project.timeline(TimelineKind::Tutorial).or(project.timeline(TimelineKind::Performance)).is_some_and(|t| !t.notes.is_empty());
        let ready = view.ready;
        ui.horizontal(|ui| {
            let sel = match view.mode {
                Mode::Play => 0,
                Mode::Learn => 1,
                Mode::Autoplay => 2,
            };
            ui.add_enabled_ui(ready, |ui| {
                let tips = [
                    "Lege Launchpad: alles donker, licht en geluid alleen als jij drukt (op de Launchpad of met de muis)",
                    if has_learn { "De originele tutorial: de pads lichten op wanneer je moet drukken" } else { "Dit project heeft geen tutorial" },
                    if has_auto { "Het project speelt zichzelf af via dezelfde speler als je knoppen" } else { "Dit project heeft geen arrangement om af te spelen" },
                ];
                if let Some(i) = theme::segmented(ui, &["Lege Launchpad", "Leren", "Automatisch"], sel, &tips) {
                    let mode = [Mode::Play, Mode::Learn, Mode::Autoplay][i];
                    let ok = match mode {
                        Mode::Play => true,
                        Mode::Learn => has_learn,
                        Mode::Autoplay => has_auto,
                    };
                    if ok {
                        action = Some(Box::new(move |p: &Player| p.start_mode(mode)));
                    }
                }
            });
            ui.add_space(8.0);
            if view.running {
                if theme::button(ui, icon::STOP, "Stop").clicked() {
                    action = Some(Box::new(|p: &Player| p.stop()));
                }
                let mode = view.mode;
                if theme::button(ui, icon::RESTART, "Opnieuw").clicked() {
                    action = Some(Box::new(move |p: &Player| p.start_mode(mode)));
                }
            }
            if theme::button(ui, icon::UNDO, "Reset").on_hover_text("Alles stil, lichten uit, terug naar de eerste pagina").clicked() {
                action = Some(Box::new(|p: &Player| p.reset()));
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if theme::pill(ui, "Diagnose", self.projects.show_diag).clicked() {
                    self.projects.show_diag = !self.projects.show_diag;
                }
                if theme::pill(ui, "Instellingen", self.projects.show_learn).on_hover_text("Leren en Automatisch instellen").clicked() {
                    self.projects.show_learn = !self.projects.show_learn;
                }
            });
        });
        ui.add_space(12.0);
        if self.projects.show_learn {
            if learn_settings(ui, &mut self.cfg.learn, &mut self.cfg.game.guide_colors) {
                self.cfg.save();
            }
            ui.add_space(12.0);
        }

        let avail = ui.available_size();
        let default_side = (avail.x * 0.42).clamp(300.0, 520.0);
        let pane = PROJECT_SIDE;
        let room = avail.x - 220.0 - panes::STRIP_W;
        let side_w = pane.width(&self.cfg, default_side, room);
        let side_open = pane.is_open(&self.cfg);
        let pad_size = (avail.y - 10.0).min(if side_open { avail.x - side_w - 32.0 } else { avail.x - panes::STRIP_W - 32.0 }).clamp(220.0, 680.0);
        let mut pad_events: Vec<PadEvent> = Vec::new();
        ui.horizontal_top(|ui| {
            ui.vertical(|ui| {
                let guides: Vec<_> = view.guide_dots.iter().map(|&(pad, progress, color)| pad_view::Guide { pad, progress, color: theme::led(color) }).collect();
                let opts = PadOptions { guides: &guides, ..Default::default() };
                let r = pad_view::launchpad(ui, &view.frame, pad_size, &mut self.projects.pad_state, &opts);
                for p in r.pressed {
                    pad_events.push(PadEvent { pad: p, pressed: true, velocity: 100 });
                }
                for p in r.released {
                    pad_events.push(PadEvent { pad: p, pressed: false, velocity: 0 });
                }
            });
            pane.splitter(ui, &mut self.cfg, avail.y.min(pad_size + 10.0), side_w.min((ui.available_width() - panes::STRIP_W).max(0.0)), room);
            if side_open {
                ui.vertical(|ui| {
                    ui.set_width(side_w.min(ui.available_width()));
                    egui::ScrollArea::vertical().id_salt("project_side").auto_shrink([false, false]).show(ui, |ui| {
                        if let Some(pg) = self.player_status(ui, &project, &view) {
                            action = Some(Box::new(move |p: &Player| p.go_page(pg)));
                        }
                        if self.projects.show_diag {
                            ui.add_space(10.0);
                            diagnostics(ui, &project, &view);
                        }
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
            if let Some(a) = action {
                a(p);
            }
        }
        if back {
            self.close_player();
            self.projects.list = None;
        } else if let Some(set) = relight
            && let Some(id) = self.projects.open_id.clone()
        {
            // Opnieuw openen met de andere lichten; de speler begint dan opnieuw.
            self.open_project_with_lights(&id, set);
        }
    }

    /// Geeft een pagina terug als je er een aanklikt.
    fn player_status(&self, ui: &mut egui::Ui, project: &Project, view: &View) -> Option<usize> {
        let mut go = None;
        theme::card(ui, |ui| {
            ui.set_width(ui.available_width());
            if let Some(f) = view.loading {
                ui.label(theme::strong("Samples laden…"));
                ui.add(egui::ProgressBar::new(f).desired_height(4.0).fill(theme::ACCENT()));
                return;
            }
            let page_name = project.pages.get(view.page).map(|p| p.name.as_str()).unwrap_or("");
            ui.label(theme::overline("Pagina"));
            ui.label(RichText::new(format!("{} / {}", view.page + 1, project.pages.len())).size(26.0).family(theme::semibold()).color(theme::TEXT()));
            if !page_name.is_empty() {
                ui.label(theme::small_label(page_name));
            }
            // Alle pagina's om aan te klikken: ook die zonder paginaknop op de Launchpad (meer dan
            // 8, of de Mini MK3 met minder knoppen); het project wisselt er vaak ook zelf naartoe.
            if project.pages.len() > 1 {
                let buttons: std::collections::HashSet<usize> = project.page_buttons.iter().map(|b| b.page).collect();
                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = egui::vec2(4.0, 4.0);
                    for i in 0..project.pages.len() {
                        let tip = if buttons.contains(&i) {
                            "Naar deze pagina (ook met de knop in de rechterkolom)"
                        } else {
                            "Naar deze pagina. Er is geen paginaknop voor: het project wisselt er zelf naartoe als je bepaalde pads drukt"
                        };
                        if theme::pill(ui, &format!("{}", i + 1), view.page == i).on_hover_text(tip).clicked() {
                            go = Some(i);
                        }
                    }
                });
            }
            ui.add_space(8.0);
            ui.label(theme::overline("Modus"));
            ui.label(theme::strong(view.mode.label()));
            if let Some((step, total)) = view.learn_step {
                let frac = if total > 0 { step as f32 / total as f32 } else { 0.0 };
                ui.add(egui::ProgressBar::new(frac).desired_height(4.0).fill(theme::ACCENT()));
                ui.label(theme::small_label(format!("Stap {} / {total} · wacht op de juiste pads", (step + 1).min(total))));
            } else if view.running && view.length_beats > 0.0 {
                let frac = (view.beat / view.length_beats).clamp(0.0, 1.0) as f32;
                ui.add(egui::ProgressBar::new(frac).desired_height(4.0).fill(theme::ACCENT()));
                ui.label(theme::small_label(format!("{} / {}", crate::util::fmt_time(view.seconds), crate::util::fmt_time(view.length_seconds))));
            }
            if view.mode == Mode::Learn
                && let Some(t) = project.timeline(TimelineKind::Tutorial)
            {
                let guide = match t.guide_color {
                    Some(c) => format!("gidskleur {c} uit het project"),
                    None => "gidskleur van PadPlay (het project geeft er geen)".into(),
                };
                ui.label(theme::small_label(format!("Tutorial: {} · {guide}", t.origin.label())));
            }
        });
        ui.add_space(10.0);
        theme::card(ui, |ui| {
            ui.set_width(ui.available_width());
            let st = &self.status;
            let (col, text) = match st.state {
                LinkState::Ready => (theme::GOOD, format!("{} klaar", st.device.as_ref().map(|d| d.model.name()).unwrap_or("Launchpad"))),
                LinkState::Searching => (theme::FAINT(), "Geen Launchpad · speel met de muis".to_string()),
                s if s.is_usable() => (theme::ACCENT(), s.label().to_string()),
                s => (theme::WARN, s.label().to_string()),
            };
            ui.label(theme::overline("Launchpad"));
            theme::dot_label(ui, col, text);
            if !st.message.is_empty() && st.state != LinkState::Ready {
                ui.label(theme::small_label(&st.message));
            }
            ui.add_space(6.0);
            ui.label(theme::overline("Geluid"));
            match (&self.game.audio, &self.audio_error) {
                (Some(a), _) => theme::dot_label(ui, theme::GOOD, format!("{} · {} Hz", a.device_name, a.sample_rate)),
                (None, Some(e)) => theme::dot_label(ui, theme::BAD, e.clone()),
                (None, None) => theme::dot_label(ui, theme::BAD, "Geen geluid"),
            }
            if !view.samples_failed.is_empty() {
                ui.label(RichText::new(format!("{} samples konden niet laden", view.samples_failed.len())).size(12.0).color(theme::WARN));
            }
            ui.add_space(6.0);
            ui.label(theme::overline("Lichten"));
            let lights = if project.lights.is_empty() {
                "Geen originele lichteffecten in dit project".to_string()
            } else {
                format!("{} · {} originele lichtbestanden (paletkleuren)", Origin::Original.label(), project.lights.len())
            };
            ui.label(theme::small_label(lights));
        });
        go
    }

    // ---------- hardwaretest ----------

    fn hw_view(&mut self, ui: &mut egui::Ui) {
        let mut back = false;
        let mut palette_page = self.projects.hw.as_ref().map(|h| h.palette_page).unwrap_or(0);
        let mut clear = false;
        ui.horizontal(|ui| {
            if theme::icon_button(ui, icon::BACK, "Terug").clicked() {
                back = true;
            }
            ui.vertical(|ui| {
                ui.label(theme::title("Hardwaretest"));
                ui.label(theme::dim("Druk elke knop één keer in. Alleen wat je zelf indrukt telt als getest."));
            });
        });
        ui.add_space(12.0);
        ui.horizontal(|ui| {
            if let Some(i) =
                theme::segmented(ui, &["Knoppen", "Kleuren 0–63", "Kleuren 64–127"], palette_page as usize, &["", "Paletnummers 0–63 op het speelveld", "Paletnummers 64–127 op het speelveld"])
            {
                palette_page = i as u8;
            }
            if theme::button(ui, icon::RESTART, "Opnieuw").clicked() {
                clear = true;
            }
        });
        ui.add_space(12.0);
        let Some(hw) = &mut self.projects.hw else { return };
        hw.palette_page = palette_page;
        if clear {
            hw.pressed.clear();
        }
        let (frame, _) = hw_frame(hw);
        let all = hw_pads();
        let done = all.iter().filter(|p| hw.pressed.contains(p)).count();
        let avail = ui.available_size();
        let size = (avail.y - 10.0).min(avail.x - 360.0).clamp(220.0, 620.0);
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
            ui.add_space(24.0);
            ui.vertical(|ui| {
                theme::card(ui, |ui| {
                    ui.set_width(300.0);
                    ui.label(theme::overline("Knoppen bevestigd"));
                    ui.label(RichText::new(format!("{done} / {}", all.len())).size(26.0).family(theme::semibold()).color(theme::TEXT()));
                    ui.label(theme::small_label("Grijs = nog niet ingedrukt, groen = binnengekomen bij PadPlay."));
                    ui.add_space(8.0);
                    let st = &self.status;
                    ui.label(theme::overline("Verbinding"));
                    ui.label(theme::small_label(format!("{} · {}", st.state.label(), st.message)));
                    if let Some(c) = &st.device {
                        ui.label(theme::small_label(format!("Uitvoer: {}", c.out_name)));
                        ui.label(theme::small_label(format!("Invoer: {}", if st.inputs_open.is_empty() { "geen open".to_string() } else { st.inputs_open.join(", ") })));
                    }
                    if palette_page > 0 {
                        ui.add_space(8.0);
                        ui.label(theme::small_label("Op de Launchpad staan de echte paletkleuren; op het scherm een benadering. Vergelijk ze om te zien of het palet klopt."));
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
        if theme::pill(ui, none_label, value.is_none()).clicked() && value.is_some() {
            *value = None;
            changed = true;
        }
        for c in DOT_COLORS {
            let p = palette_rgb(c);
            if theme::swatch(ui, Color32::from_rgb(p.r, p.g, p.b), *value == Some(c), 22.0).clicked() && *value != Some(c) {
                *value = Some(c);
                changed = true;
            }
        }
    });
    changed
}

/// Eén regel met een schakelaar en uitleg.
fn toggle_row(ui: &mut egui::Ui, on: &mut bool, label: &str, tip: &str) -> bool {
    ui.horizontal(|ui| {
        let changed = theme::toggle(ui, on).on_hover_text(tip).changed();
        ui.label(theme::small_label(label)).on_hover_text(tip);
        changed
    })
    .inner
}

/// Instellingen voor Leren en Automatisch. Geeft `true` als er iets veranderde.
fn learn_settings(ui: &mut egui::Ui, o: &mut LearnOptions, colors: &mut crate::game::GuideColors) -> bool {
    let mut changed = false;
    theme::card(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.columns(3, |cols| {
            let ui = &mut cols[0];
            ui.label(theme::overline("Leren"));
            let tips = ["De stippen lopen mee op het tempo van het project", "Gaat pas verder als je de juiste pads drukt; bij twee tegelijk moeten beide"];
            if let Some(i) = theme::segmented(ui, &["Op tempo", "Wacht op mij"], usize::from(o.wait), &tips) {
                let wait = i == 1;
                changed |= wait != o.wait;
                o.wait = wait;
            }
            ui.add_space(6.0);
            changed |= toggle_row(ui, &mut o.lights_learn, "Lichteffecten", "Uit: alleen de stippen branden, zodat je de volgende goed ziet");
            changed |= toggle_row(ui, &mut o.wrong_flash, "Rood knipperen bij fout", "In de wachtstand knippert een verkeerde pad kort rood");
            if o.wait {
                ui.label(theme::small_label("Wachtstand geldt vanaf de volgende start"));
            }

            let ui = &mut cols[1];
            ui.label(theme::overline("Stip"));
            ui.label(theme::small_label("Kleur van de stip"));
            changed |= dot_color_row(ui, &mut o.guide_color, "Project");
            ui.add_space(6.0);
            ui.label(theme::small_label("Volgende stip"));
            changed |= dot_color_row(ui, &mut o.next_color, "Uit");
            ui.add_space(8.0);
            changed |= super::settings::guide_color_settings(ui, colors);

            let ui = &mut cols[2];
            ui.label(theme::overline("Automatisch"));
            changed |= toggle_row(ui, &mut o.guide_auto, "Stip tonen", "Laat zien welke pad het project nu en straks drukt");
            changed |= toggle_row(ui, &mut o.lights_auto, "Lichteffecten", "Uit: alleen de stip (als die aan staat)");
        });
    });
    changed
}

fn diagnostics(ui: &mut egui::Ui, project: &Project, view: &View) {
    theme::section(ui, "Compatibiliteit", |ui| {
        for a in &project.report.areas {
            ui.horizontal(|ui| {
                theme::dot_label(ui, level_color(a.level), format!("{} · {}", a.name, a.level.label()));
            });
            ui.label(theme::small_label(&a.detail));
            ui.add_space(2.0);
        }
    });
    ui.add_space(10.0);
    theme::section(ui, "Devices in het project", |ui| {
        for d in &project.report.devices {
            let col = match d.support {
                Support::Native | Support::NotNeeded => theme::GOOD,
                Support::Approximated => theme::ACCENT(),
                Support::Unsupported => theme::WARN,
                Support::Unknown => theme::BAD,
            };
            theme::dot_label(ui, col, format!("{} ×{} · {}", d.name, d.count, d.support.label()));
            ui.label(theme::small_label(&d.note));
        }
    });
    if !project.report.issues.is_empty() || !view.samples_failed.is_empty() {
        ui.add_space(10.0);
        theme::section(ui, "Meldingen", |ui| {
            for i in &project.report.issues {
                let col = match i.severity {
                    Severity::Info => theme::FAINT(),
                    Severity::Warning => theme::WARN,
                    Severity::Error => theme::BAD,
                };
                theme::dot_label(ui, col, &i.text);
            }
            for f in view.samples_failed.iter().take(20) {
                theme::dot_label(ui, theme::WARN, format!("Niet geladen: {f}"));
            }
        });
    }
    ui.add_space(10.0);
    theme::section(ui, "Speler", |ui| {
        let row = |ui: &mut egui::Ui, k: &str, v: String| {
            ui.horizontal(|ui| {
                ui.label(theme::small_label(k));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| ui.label(RichText::new(v).size(12.5).color(theme::TEXT())));
            });
        };
        row(ui, "Knop → verwerkt (gem. / max)", if view.input.count > 0 { format!("{:.2} / {:.2} ms", view.input.avg_ms, view.input.max_ms) } else { "nog geen knoppen".into() });
        row(ui, "Uitgangsvertraging geluid", format!("{:.1} ms", view.audio_latency_ms));
        row(ui, "Klanken gestart", view.sounds_started.to_string());
        row(ui, "Lichtgebeurtenissen", view.light_events.to_string());
        row(ui, "Samples geladen", format!("{} / {}", view.samples_loaded, project.samples.len()));
        row(ui, "Geheugen samples", format!("{:.0} MB", view.memory_mb));
        row(ui, "Laadtijd", format!("{:.0} ms", view.load_ms));
        row(ui, "Bron", format!("{} · {}", project.meta.source_format.name(), project.meta.source_file));
        ui.add_space(4.0);
        ui.label(theme::small_label(
            "Gemeten in PadPlay: van het binnenkomen van de knop tot de verwerking, en de buffer van de geluidskaart. Een fysieke meting (knop tot hoorbaar geluid) is niet gedaan.",
        ));
    });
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
