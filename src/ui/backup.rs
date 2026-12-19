//! Instellingen › Back-up: met één klik bewaren, en terugzetten.

use super::App;
use super::settings::{group, row, switch};
use super::theme::{self, icon};
use crate::backup::{self, Manifest, Moment};
use crossbeam_channel::{Receiver, bounded};
use eframe::egui;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

enum Done {
    Saved(PathBuf, Manifest),
    /// Klaargezet: na opnieuw starten staat alles terug.
    Ready,
}

struct Job {
    saving: bool,
    progress: Arc<AtomicU32>,
    stop: Arc<AtomicBool>,
    rx: Receiver<anyhow::Result<Done>>,
}

#[derive(Default)]
pub(super) struct BackupState {
    job: Option<Job>,
    /// Gekozen back-up waarvoor nog "ja" gezegd moet worden (`None` als pad = terugdraaien).
    ask: Option<(Option<PathBuf>, Manifest)>,
    told: bool,
}

/// Waar back-ups komen als je zelf niets koos.
fn default_dir() -> PathBuf {
    directories::UserDirs::new().and_then(|d| d.document_dir().map(Path::to_path_buf)).unwrap_or_else(crate::util::data_dir).join("PadPlay back-ups")
}

impl App {
    fn backup_start(&mut self, saving: bool, work: impl FnOnce(&mut dyn FnMut(f32) -> bool) -> anyhow::Result<Done> + Send + 'static) {
        let (progress, stop) = (Arc::new(AtomicU32::new(0)), Arc::new(AtomicBool::new(false)));
        let (tx, rx) = bounded(1);
        let (p, s, ctx) = (progress.clone(), stop.clone(), self.ctx.clone());
        std::thread::spawn(move || {
            let mut last = -1;
            let r = work(&mut |f| {
                p.store(f.to_bits(), Ordering::Relaxed);
                if (f * 100.0) as i32 != last {
                    last = (f * 100.0) as i32;
                    ctx.request_repaint();
                }
                !s.load(Ordering::Relaxed)
            });
            let _ = tx.send(r);
            ctx.request_repaint();
        });
        self.backup.job = Some(Job { saving, progress, stop, rx });
    }

    fn backup_save(&mut self) {
        let dir = self.cfg.backup_dir.clone().unwrap_or_else(default_dir);
        let to = backup::free_name(&dir, &Moment::now().file_name());
        let projects = self.cfg.backup_projects;
        // Wat je net deed hoort er ook bij.
        self.save_versions();
        self.cfg.save();
        self.library.save();
        self.backup_start(true, move |tell| backup::save(&crate::util::data_dir(), &to, projects, tell).map(|m| Done::Saved(to, m)));
    }

    pub(super) fn backup_tick(&mut self) {
        if !self.backup.told {
            self.backup.told = true;
            match backup::outcome() {
                Some(Ok(())) => self.toast_good("Je back-up staat terug"),
                Some(Err(e)) => self.toast_bad(format!("Terugzetten is niet gelukt, alles is nog zoals het was: {e}")),
                None => {}
            }
        }
        let Some(job) = &self.backup.job else { return };
        let Ok(r) = job.rx.try_recv() else { return };
        let (saving, stopped) = (job.saving, job.stop.load(Ordering::Relaxed));
        self.backup.job = None;
        match r {
            Ok(Done::Saved(path, m)) => {
                self.cfg.last_backup = Some(m.when);
                self.toast_good(format!("Back-up bewaard: {}", path.file_name().map(|f| f.to_string_lossy().to_string()).unwrap_or_default()));
            }
            Ok(Done::Ready) => {
                let start = std::env::current_exe().map_err(Into::into).and_then(|exe| crate::update::relaunch(&exe));
                match start {
                    Ok(()) => self.ctx.send_viewport_cmd(egui::ViewportCommand::Close),
                    Err(_) => self.toast_info("Sluit PadPlay en start het opnieuw. Dan staat je back-up terug"),
                }
            }
            Err(_) if stopped => self.toast_info("Gestopt"),
            Err(e) if saving => self.toast_bad(format!("Back-up maken mislukt: {e:#}")),
            Err(e) => self.toast_bad(format!("Terugzetten kan niet: {e:#}")),
        }
    }

    pub(super) fn backup_settings(&mut self, ui: &mut egui::Ui) {
        ui.add(egui::Label::new(theme::small_label("Al je covers, tekeningen, samples, looper-sessies, projecten, afspeellijsten en instellingen in één bestand.")).wrap());
        ui.add_space(14.0);
        let mut save = false;
        match &self.backup.job {
            Some(job) => {
                let f = f32::from_bits(job.progress.load(Ordering::Relaxed));
                ui.horizontal(|ui| {
                    ui.set_min_height(34.0);
                    theme::progress_bar(ui, 180.0, f, theme::ACCENT());
                    ui.label(theme::small_label(format!("{} {:.0}%", if job.saving { "Bewaren…" } else { "Controleren…" }, f * 100.0)));
                    if theme::icon_button_sized(ui, icon::CLOSE, "Stoppen", 26.0, false).clicked() {
                        job.stop.store(true, Ordering::Relaxed);
                    }
                });
            }
            None => {
                ui.horizontal(|ui| {
                    ui.set_min_height(34.0);
                    save = theme::primary_button(ui, icon::SAVE, "Back-up maken").clicked();
                    let last = self.cfg.last_backup.as_ref().map_or("Nog geen back-up gemaakt".to_string(), |w| format!("Laatste: {w}"));
                    ui.label(theme::small_label(last));
                });
            }
        }
        if save {
            self.backup_save();
        }
        ui.add_space(20.0);
        let dir = self.cfg.backup_dir.clone().unwrap_or_else(default_dir);
        group(ui, "Bewaren", |ui| {
            row(ui, "Map", "Kies bijvoorbeeld een map die ook online bewaard wordt, of een usb-stick", |ui| {
                if theme::button(ui, icon::FOLDER, "Kiezen").clicked()
                    && let Some(d) = rfd::FileDialog::new().set_title("Map voor back-ups").pick_folder()
                {
                    self.cfg.backup_dir = Some(d);
                }
                if dir.is_dir() && theme::button(ui, icon::EYE, "Openen").clicked() {
                    let _ = std::process::Command::new("explorer").arg(&dir).spawn();
                }
                ui.add(egui::Label::new(theme::small_label(dir.display().to_string())).truncate());
            });
            switch(ui, "Projecten meenemen", "Geïmporteerde Launchpad-projecten met hun klanken. Dat maakt de back-up veel groter", &mut self.cfg.backup_projects);
        });
        let idle = self.backup.job.is_none();
        let mut pick = false;
        group(ui, "Terugzetten", |ui| {
            row(ui, "Back-up terugzetten", "Vervangt wat er nu staat. PadPlay start daarna opnieuw", |ui| {
                pick = ui.add_enabled_ui(idle, |ui| theme::button(ui, icon::HISTORY, "Kies bestand")).inner.clicked();
            });
            if backup::can_undo(&crate::util::data_dir()) {
                row(ui, "Laatste keer terugdraaien", "Terug naar hoe alles was vóór je een back-up terugzette", |ui| {
                    if ui.add_enabled_ui(idle, |ui| theme::button(ui, icon::UNDO, "Terugdraaien")).inner.clicked() {
                        self.backup.ask = Some((None, Manifest::default()));
                    }
                });
            }
        });
        ui.add(egui::Label::new(theme::small_label("Je muziek zelf zit er niet in: die blijft in je muziekmap. Gesplitste liedjes en downloads zijn zo weer gemaakt.")).wrap());
        if pick && let Some(zip) = ask_open(&dir) {
            match backup::read_manifest(&zip) {
                Ok(m) => self.backup.ask = Some((Some(zip), m)),
                Err(e) => self.toast_bad(format!("Terugzetten kan niet: {e:#}")),
            }
        }
        let ctx = ui.ctx().clone();
        self.backup_confirm(&ctx);
    }

    fn backup_confirm(&mut self, ctx: &egui::Context) {
        let Some((zip, m)) = &self.backup.ask else { return };
        let (mut yes, mut no) = (false, false);
        let resp = theme::modal(ctx, "padplay_backup").show(ctx, |ui| {
            ui.set_width(400.0);
            ui.label(theme::title(if zip.is_some() { "Back-up terugzetten?" } else { "Terugdraaien?" }));
            ui.add_space(8.0);
            if zip.is_some() {
                let covers = if m.covers == 1 { "1 cover".to_string() } else { format!("{} covers", m.covers) };
                let projects = match m.projects {
                    Some(1) => " en 1 project".to_string(),
                    Some(n) if n > 0 => format!(" en {n} projecten"),
                    _ => String::new(),
                };
                ui.label(theme::strong(&m.when));
                ui.label(format!("{covers}{projects}"));
                ui.add_space(8.0);
                ui.add(egui::Label::new(theme::small_label("Dit komt in plaats van wat er nu staat. Je kunt het daarna nog terugdraaien. PadPlay start opnieuw.")).wrap());
            } else {
                ui.add(egui::Label::new(theme::small_label("Alles wordt weer zoals vóór het terugzetten. PadPlay start opnieuw.")).wrap());
            }
            ui.add_space(16.0);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                yes = theme::primary_button(ui, icon::CHECK, if zip.is_some() { "Terugzetten" } else { "Terugdraaien" }).clicked();
                no = theme::button(ui, icon::CLOSE, "Annuleren").clicked();
            });
        });
        if yes {
            let zip = zip.clone();
            self.backup.ask = None;
            self.backup_start(false, move |tell| {
                let root = crate::util::data_dir();
                match zip {
                    Some(z) => backup::prepare(&root, &z, tell)?,
                    None => backup::prepare_undo(&root)?,
                }
                Ok(Done::Ready)
            });
        } else if no || resp.should_close() {
            self.backup.ask = None;
        }
    }
}

fn ask_open(dir: &Path) -> Option<PathBuf> {
    // De testversie klikt niet in vensters van Windows.
    #[cfg(feature = "tour")]
    if std::env::var_os("PADPLAY_SAVE_DIR").is_some() {
        return std::fs::read_dir(dir).ok()?.flatten().map(|e| e.path()).find(|p| p.extension().is_some_and(|e| e == "zip"));
    }
    let d = rfd::FileDialog::new().set_title("Back-up kiezen").add_filter("Back-up van PadPlay", &["zip"]);
    if dir.is_dir() { d.set_directory(dir) } else { d }.pick_file()
}
