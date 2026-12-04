//! Projecten: Launchpad-projecten van anderen (Ableton/Kaskobi) importeren en zelfstandig spelen.
//!
//! Twee schermen: de projectbibliotheek (importeren, kaartjes) en de speler (virtuele Launchpad,
//! Spelen / Leren / Automatisch, status en diagnose). Een hardwaretest controleert knoppen en
//! paletkleuren op de echte Launchpad; PadPlay meldt alleen wat de gebruiker zelf bevestigt.

use super::pad_view::{self, PadOptions, PadState};
use super::theme::{self, icon};
use super::{App, Tab};
use crate::device::palette::palette_rgb;
use crate::device::{Frame, LinkState, Pad, PadEvent, PaletteLayer};
use crate::project::importer::{self, ImportJob, Msg};
use crate::project::model::{Compat, Level, Origin, Project, Severity, Support, TimelineKind};
use crate::project::runtime::{Mode, Player, View};
use crate::project::store::{self, Summary};
use eframe::egui::{self, Color32, RichText};
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::Arc;

/// Een knop in het spelerscherm die iets met de speler doet (na het tekenen uitgevoerd).
type PlayerAction = Box<dyn FnOnce(&Player)>;

#[derive(Default)]
pub struct ProjectsState {
    list: Option<Vec<Summary>>,
    import: Option<ImportJob>,
    import_error: Option<String>,
    /// Herimport miste bestanden: titel en ontbrekende bestanden (vorige versie behouden).
    import_kept: Option<(String, Vec<String>)>,
    player: Option<Player>,
    pad_state: PadState,
    show_diag: bool,
    confirm_delete: Option<String>,
    hw: Option<HwTest>,
    /// Krijgt de speler de knoppen nu rechtstreeks?
    tapped: bool,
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
        self.tab == Tab::Projects && (self.projects.player.is_some() || self.projects.hw.is_some())
    }

    /// Elke frame: import volgen, knoppen naar de speler leiden, hardwaretest tekenen.
    pub(super) fn projects_tick(&mut self) {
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
            self.projects.import = None;
            self.projects.list = None;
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
        // Knoppen rechtstreeks naar de speler, alleen zolang het spelerscherm open is.
        let want_tap = self.tab == Tab::Projects && self.projects.player.is_some() && self.projects.hw.is_none();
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

    pub(super) fn import_project(&mut self, path: PathBuf) {
        if self.projects.import.is_some() {
            self.toast_info("Er loopt al een import");
            return;
        }
        self.projects.import_error = None;
        self.projects.import_kept = None;
        self.projects.import = Some(importer::start(path));
        self.tab = Tab::Projects;
    }

    fn open_project(&mut self, id: &str) {
        let project = match store::load(id) {
            Ok(p) => p,
            Err(e) => {
                self.toast_bad(format!("Kan het project niet openen: {e}"));
                return;
            }
        };
        let Some(dir) = store::dir(id) else { return };
        self.game.stop();
        self.close_player();
        let engine = self.game.audio.as_ref().map(|a| a.remote());
        let ctx = self.ctx.clone();
        let waker: Arc<dyn Fn() + Send + Sync> = Arc::new(move || ctx.request_repaint());
        self.projects.player = Some(Player::start(project, dir, engine, Some(self.device.link()), waker));
        self.projects.show_diag = false;
        self.tab = Tab::Projects;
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
        if self.projects.list.is_none() {
            self.projects.list = Some(store::list());
        }
        let list = self.projects.list.clone().unwrap_or_default();
        let subtitle = match list.len() {
            0 => "Launchpad-projecten uit Ableton, zelfstandig gespeeld".to_string(),
            1 => "1 project".into(),
            n => format!("{n} projecten"),
        };
        let busy = self.projects.import.is_some();
        let mut pick_file = false;
        let mut pick_dir = false;
        let mut hw = false;
        theme::page_header(ui, "Projecten", &subtitle, |ui| {
            ui.add_enabled_ui(!busy, |ui| {
                if theme::primary_button(ui, icon::IMPORT, "Project importeren").on_hover_text("ZIP of .als van een Launchpad-project").clicked() {
                    pick_file = true;
                }
                if theme::button(ui, icon::FOLDER, "Map").on_hover_text("Een uitgepakte projectmap").clicked() {
                    pick_dir = true;
                }
            });
            if theme::button(ui, icon::GRID, "Hardwaretest").on_hover_text("Knoppen en kleuren van je Launchpad controleren").clicked() {
                hw = true;
            }
        });
        if pick_file && let Some(p) = rfd::FileDialog::new().set_title("Launchpad-project importeren").add_filter("Project", &["zip", "als"]).pick_file() {
            self.import_project(p);
        }
        if pick_dir && let Some(p) = rfd::FileDialog::new().set_title("Projectmap kiezen").pick_folder() {
            self.import_project(p);
        }
        if hw {
            self.game.stop();
            self.projects.hw = Some(HwTest::default());
            return;
        }

        if let Some(job) = &self.projects.import {
            let mut cancel = false;
            theme::card(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.add(egui::Spinner::new().size(14.0).color(theme::MUTED()));
                    let name = job.source.file_name().map(|f| f.to_string_lossy().into_owned()).unwrap_or_default();
                    ui.label(theme::strong(format!("Importeren: {name}")));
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
            }
            ui.add_space(10.0);
        }
        if let Some(err) = self.projects.import_error.clone() {
            let mut close = false;
            theme::card(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.label(RichText::new(icon::WARNING).color(theme::BAD));
                    ui.label(theme::strong("Importeren lukte niet"));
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
            theme::empty_state(ui, icon::IMPORT, "Nog geen projecten", "Sleep een ZIP, map of .als van een Launchpad-project in dit venster.");
            return;
        }
        let mut open: Option<String> = None;
        let mut delete: Option<String> = None;
        egui::ScrollArea::vertical().id_salt("projects_list").auto_shrink([false, false]).show(ui, |ui| {
            for s in &list {
                theme::card(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        ui.vertical(|ui| {
                            ui.label(theme::strong(&s.meta.title).size(16.0));
                            ui.label(theme::small_label(format!("{} · {:.0} BPM", s.meta.source, s.bpm)));
                            ui.add_space(6.0);
                            ui.horizontal_wrapped(|ui| {
                                theme::chip(ui, compat_color(s.status), s.status.label());
                                theme::chip(ui, theme::FAINT(), &format!("{} pagina's", s.pages));
                                theme::chip(ui, theme::FAINT(), &format!("{} pads", s.pads));
                                theme::chip(ui, theme::FAINT(), &format!("{} lichteffecten", s.lights));
                                if s.has_tutorial {
                                    theme::chip(ui, theme::ACCENT(), "Tutorial");
                                }
                            });
                            if s.meta.converter < crate::project::model::CONVERTER_VERSION {
                                ui.add_space(4.0);
                                ui.label(theme::small_label("Omgezet met een oudere PadPlay. Importeer het project opnieuw voor de verbeterde omzetting."));
                            }
                        });
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            let confirming = self.projects.confirm_delete.as_deref() == Some(s.id.as_str());
                            if confirming {
                                if theme::button(ui, icon::DELETE, "Echt verwijderen").clicked() {
                                    delete = Some(s.id.clone());
                                }
                                if theme::button(ui, icon::CLOSE, "Nee").clicked() {
                                    self.projects.confirm_delete = None;
                                }
                            } else {
                                if theme::icon_button(ui, icon::DELETE, "Verwijderen uit PadPlay (het origineel blijft staan)").clicked() {
                                    self.projects.confirm_delete = Some(s.id.clone());
                                }
                                let r = ui.add_enabled_ui(s.status.can_play(), |ui| theme::primary_button(ui, icon::PLAY, "Openen")).inner;
                                let r = if s.status.can_play() { r } else { r.on_disabled_hover_text(format!("Kan niet spelen: {}", s.status.label())) };
                                if r.clicked() {
                                    open = Some(s.id.clone());
                                }
                            }
                        });
                    });
                });
                ui.add_space(8.0);
            }
        });
        if let Some(id) = delete {
            self.projects.confirm_delete = None;
            match store::delete(&id) {
                Ok(()) => self.toast_info("Project verwijderd"),
                Err(e) => self.toast_bad(format!("Verwijderen mislukt: {e}")),
            }
            self.projects.list = None;
        }
        if let Some(id) = open {
            self.open_project(&id);
        }
    }

    // ---------- speler ----------

    fn player_view(&mut self, ui: &mut egui::Ui) {
        let Some(player) = &self.projects.player else { return };
        let view: View = player.view();
        let project: Arc<Project> = player.project.clone();
        let mut back = false;
        let mut action: Option<PlayerAction> = None;

        // Kop.
        ui.horizontal(|ui| {
            if theme::icon_button(ui, icon::PREV, "Terug naar de projecten").clicked() {
                back = true;
            }
            ui.vertical(|ui| {
                ui.label(theme::title(&project.meta.title));
                ui.label(theme::dim(format!("{:.0} BPM · {}", project.bpm, project.meta.source)));
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                theme::chip(ui, compat_color(project.report.status), project.report.status.label());
            });
        });
        ui.add_space(12.0);

        let has_auto = project.timeline(TimelineKind::Performance).or(project.timeline(TimelineKind::Tutorial)).is_some();
        let has_learn = project.timeline(TimelineKind::Tutorial).or(project.timeline(TimelineKind::Performance)).is_some();
        let ready = view.ready;
        ui.horizontal(|ui| {
            let sel = match view.mode {
                Mode::Play => 0,
                Mode::Learn => 1,
                Mode::Autoplay => 2,
            };
            ui.add_enabled_ui(ready, |ui| {
                let tips = [
                    "Zelf spelen op de Launchpad of met de muis",
                    if has_learn { "De originele tutorial: de pads lichten op wanneer je moet drukken" } else { "Dit project heeft geen tutorial" },
                    if has_auto { "Het project speelt zichzelf af via dezelfde speler als je knoppen" } else { "Dit project heeft geen arrangement om af te spelen" },
                ];
                if let Some(i) = theme::segmented(ui, &["Spelen", "Leren", "Automatisch"], sel, &tips) {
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
            });
        });
        ui.add_space(12.0);

        let avail = ui.available_size();
        let side_w = (avail.x * 0.42).clamp(300.0, 520.0);
        let pad_size = (avail.y - 10.0).min(avail.x - side_w - 32.0).clamp(220.0, 680.0);
        let mut pad_events: Vec<PadEvent> = Vec::new();
        ui.horizontal_top(|ui| {
            ui.vertical(|ui| {
                let labels: [String; 8] =
                    std::array::from_fn(|i| if i < project.pages.len().min(8) && project.page_buttons.iter().any(|b| b.page == i) { format!("{}", i + 1) } else { String::new() });
                let label_refs: [&str; 8] = std::array::from_fn(|i| labels[i].as_str());
                let opts = PadOptions { right_labels: Some(label_refs), ..Default::default() };
                let r = pad_view::launchpad(ui, &view.frame, pad_size, &mut self.projects.pad_state, &opts);
                for p in r.pressed {
                    pad_events.push(PadEvent { pad: p, pressed: true, velocity: 100 });
                }
                for p in r.released {
                    pad_events.push(PadEvent { pad: p, pressed: false, velocity: 0 });
                }
            });
            ui.add_space(24.0);
            ui.vertical(|ui| {
                ui.set_width(side_w);
                egui::ScrollArea::vertical().id_salt("project_side").auto_shrink([false, false]).show(ui, |ui| {
                    self.player_status(ui, &project, &view);
                    if self.projects.show_diag {
                        ui.add_space(10.0);
                        diagnostics(ui, &project, &view);
                    }
                });
            });
        });

        if let Some(p) = &self.projects.player {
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
        }
    }

    fn player_status(&self, ui: &mut egui::Ui, project: &Project, view: &View) {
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
            ui.add_space(8.0);
            ui.label(theme::overline("Modus"));
            ui.label(theme::strong(view.mode.label()));
            if view.running && view.length_beats > 0.0 {
                let frac = (view.beat / view.length_beats).clamp(0.0, 1.0) as f32;
                let spb = 60.0 / project.bpm.max(1.0);
                ui.add(egui::ProgressBar::new(frac).desired_height(4.0).fill(theme::ACCENT()));
                ui.label(theme::small_label(format!("{} / {}", crate::util::fmt_time(view.beat.max(0.0) * spb), crate::util::fmt_time(view.length_beats * spb))));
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
    }

    // ---------- hardwaretest ----------

    fn hw_view(&mut self, ui: &mut egui::Ui) {
        let mut back = false;
        let mut palette_page = self.projects.hw.as_ref().map(|h| h.palette_page).unwrap_or(0);
        let mut clear = false;
        ui.horizontal(|ui| {
            if theme::icon_button(ui, icon::PREV, "Terug").clicked() {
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
