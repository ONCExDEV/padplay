//! Instellingen › Back-up: met één klik bewaren, en terugzetten.

use super::App;
use super::settings::{confirm, group, hero, progress, row, switch};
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
    /// De automatische back-up die nu loopt.
    auto: Option<Receiver<anyhow::Result<()>>>,
}

fn unix_now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

/// Is het tijd voor de volgende automatische back-up? (Ook als de klok ooit verkeerd stond.)
fn due(last: u64, now: u64) -> bool {
    now.abs_diff(last) >= 24 * 3600
}

/// Waar back-ups komen als je zelf niets koos.
fn default_dir() -> PathBuf {
    if let Some(home) = crate::util::ai_home() {
        return home.join(backup::AUTO);
    }
    let base = directories::UserDirs::new().and_then(|d| d.document_dir().map(Path::to_path_buf)).unwrap_or_else(crate::util::data_dir);
    // Staat er al een map (ook uit de andere taal), dan blijft het die.
    let names = ["PadPlay back-ups", "PadPlay backups"].map(|n| base.join(n));
    names.iter().find(|d| d.is_dir()).cloned().unwrap_or_else(|| names[usize::from(crate::i18n::english())].clone())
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

    pub(super) fn backup_now(&mut self) {
        if self.backup.job.is_none() {
            self.toast_info(t!("Back-up wordt gemaakt…", "Making a backup…"));
            self.backup_save();
        }
    }

    /// Elke dag dat je PadPlay gebruikt één keer, stil op de achtergrond. Niet tijdens een optreden.
    fn backup_auto_tick(&mut self) {
        if let Some(rx) = &self.backup.auto {
            let r = match rx.try_recv() {
                Ok(r) => r,
                Err(crossbeam_channel::TryRecvError::Empty) => return,
                Err(_) => Err(anyhow::anyhow!(t!("onverwacht gestopt", "stopped unexpectedly"))),
            };
            self.backup.auto = None;
            if let Err(e) = r {
                self.toast_bad(tf!("De automatische back-up is niet gelukt: {e:#}", "The automatic backup failed: {e:#}"));
            }
            return;
        }
        let now = unix_now();
        if !self.cfg.backup_auto || !due(self.cfg.backup_auto_at, now) || self.now() < 60.0 || self.backup.job.is_some() || self.tab == super::Tab::Stage {
            return;
        }
        // Ook na een fout pas morgen weer: niet elke minuut dezelfde melding.
        self.cfg.backup_auto_at = now;
        self.save_versions();
        self.cfg.save();
        let root = crate::util::data_dir();
        let dir = self.cfg.backup_dir.clone().unwrap_or_else(|| root.join(backup::AUTO));
        let (tx, rx) = bounded(1);
        std::thread::spawn(move || {
            let _ = tx.send(backup::save_auto(&root, &dir));
        });
        self.backup.auto = Some(rx);
    }

    pub(super) fn backup_tick(&mut self) {
        self.backup_auto_tick();
        if !self.backup.told {
            self.backup.told = true;
            match backup::outcome() {
                Some(Ok(())) => self.toast_good(t!("Je back-up staat terug", "Your backup has been restored")),
                Some(Err(e)) => self.toast_bad(tf!("Terugzetten is niet gelukt, alles is nog zoals het was: {e}", "Restoring failed, everything is still as it was: {e}")),
                None => {}
            }
            if crate::crash::take_news() {
                self.toast_bad(t!(
                    "PadPlay is de vorige keer vastgelopen. Je werk is bewaard; het rapport staat bij Instellingen › Back-up",
                    "PadPlay crashed last time. Your work is saved; the report is in Settings › Backup"
                ));
            }
        }
        let Some(job) = &self.backup.job else { return };
        let Some(r) = super::answer(&job.rx, || Err(anyhow::anyhow!(t!("onverwacht gestopt", "stopped unexpectedly")))) else { return };
        let (saving, stopped) = (job.saving, job.stop.load(Ordering::Relaxed));
        self.backup.job = None;
        match r {
            Ok(Done::Saved(path, m)) => {
                self.cfg.last_backup = Some(m.when);
                self.toast_good(tf!("Back-up bewaard: {}", "Backup saved: {}", path.file_name().map(|f| f.to_string_lossy().to_string()).unwrap_or_default()));
            }
            Ok(Done::Ready) => {
                let start = std::env::current_exe().map_err(Into::into).and_then(|exe| crate::update::relaunch(&exe));
                match start {
                    Ok(()) => self.ctx.send_viewport_cmd(egui::ViewportCommand::Close),
                    Err(_) => self.toast_info(t!("Sluit PadPlay en start het opnieuw. Dan staat je back-up terug", "Close PadPlay and start it again. Then your backup is back")),
                }
            }
            Err(_) if stopped => self.toast_info(t!("Gestopt", "Stopped")),
            Err(e) if saving => self.toast_bad(tf!("Back-up maken mislukt: {e:#}", "Making the backup failed: {e:#}")),
            Err(e) => self.toast_bad(tf!("Terugzetten kan niet: {e:#}", "Cannot restore: {e:#}")),
        }
    }

    pub(super) fn backup_settings(&mut self, ui: &mut egui::Ui) {
        let mut save = false;
        let about = t!(
            "Je covers, lichten, samples, projecten, lijsten en instellingen in één bestand. Je muziek zelf blijft in je muziekmap.",
            "Your covers, lights, samples, projects, playlists and settings in one file. Your music itself stays in your music folder."
        );
        let done = self.cfg.last_backup.as_ref();
        let title = match (&self.backup.job, done) {
            (Some(j), _) if j.saving => t!("Back-up maken…", "Making a backup…").to_string(),
            (Some(_), _) => t!("Back-up controleren…", "Checking the backup…").to_string(),
            (None, Some(w)) => tf!("Laatste back-up: {}", "Last backup: {}", backup::shown_when(w)),
            (None, None) => t!("Nog geen back-up", "No backup yet").to_string(),
        };
        hero(ui, icon::SAVE, if done.is_some() { theme::GOOD } else { theme::MUTED() }, &title, about, |ui| match &self.backup.job {
            Some(job) => {
                if progress(ui, f32::from_bits(job.progress.load(Ordering::Relaxed))) {
                    job.stop.store(true, Ordering::Relaxed);
                }
            }
            None => save = theme::primary_button(ui, icon::SAVE, t!("Back-up maken", "Back up now")).clicked(),
        });
        if save {
            self.backup_save();
        }
        let dir = self.cfg.backup_dir.clone().unwrap_or_else(default_dir);
        let open = |ui: &mut egui::Ui, dir: &Path| {
            if theme::button(ui, icon::EYE, t!("Openen", "Open")).clicked() {
                super::dialog::show_folder(dir);
            }
        };
        group(ui, t!("Bewaren", "Saving"), |ui| {
            let help = t!("Een kleine back-up zonder projecten. De laatste zeven blijven staan", "A small backup without projects. The last seven are kept");
            switch(ui, t!("Elke dag vanzelf", "Every day by itself"), help, &mut self.cfg.backup_auto);
            if self.cfg.backup_auto && self.cfg.backup_dir.is_none() {
                let auto = crate::util::data_dir().join(backup::AUTO);
                if auto.is_dir() {
                    let help = t!("Bij de gegevens van PadPlay, tot je zelf een map kiest", "With PadPlay's own data, until you choose a folder");
                    row(ui, t!("Automatische back-ups", "Automatic backups"), help, |ui| open(ui, &auto));
                }
            }
            row(ui, t!("Map", "Folder"), &dir.display().to_string(), |ui| {
                if theme::button(ui, icon::FOLDER, t!("Kiezen", "Choose"))
                    .on_hover_text(t!("Bijvoorbeeld een map die ook online bewaard wordt, of een usb-stick", "For example a folder that is also stored online, or a USB stick"))
                    .clicked()
                    && let Some(d) = super::dialog::folder(t!("Map voor back-ups", "Folder for backups"), None)
                {
                    self.cfg.backup_dir = Some(d);
                }
                if dir.is_dir() {
                    open(ui, &dir);
                }
            });
            let help = t!("Geïmporteerde projecten met hun klanken. Dat maakt de back-up veel groter", "Imported projects with their sounds. This makes the backup much bigger");
            switch(ui, t!("Projecten meenemen", "Include projects"), help, &mut self.cfg.backup_projects);
        });
        let idle = self.backup.job.is_none();
        let mut pick = false;
        group(ui, t!("Terugzetten", "Restoring"), |ui| {
            let help = t!("Komt in plaats van wat er nu staat. PadPlay start daarna opnieuw", "Replaces what is there now. PadPlay restarts afterwards");
            row(ui, t!("Back-up terugzetten", "Restore a backup"), help, |ui| {
                pick = ui.add_enabled_ui(idle, |ui| theme::button(ui, icon::HISTORY, t!("Bestand kiezen", "Choose file"))).inner.clicked();
            });
            if backup::can_undo(&crate::util::data_dir()) {
                let help = t!("Terug naar hoe alles was vóór je een back-up terugzette", "Back to how everything was before you restored a backup");
                row(ui, t!("Laatste keer terugdraaien", "Undo the last restore"), help, |ui| {
                    if ui.add_enabled_ui(idle, |ui| theme::button(ui, icon::UNDO, t!("Terugdraaien", "Undo"))).inner.clicked() {
                        self.backup.ask = Some((None, Manifest::default()));
                    }
                });
            }
        });
        if crate::crash::any() {
            group(ui, t!("Vastgelopen", "Crashes"), |ui| {
                let help = t!("Ze blijven op deze computer. Stuur er een mee als je een fout meldt", "They stay on this computer. Attach one when you report a problem");
                row(ui, t!("Rapporten", "Reports"), help, |ui| open(ui, &crate::crash::dir()));
            });
        }
        if pick && let Some(zip) = ask_open(&dir) {
            match backup::read_manifest(&zip) {
                Ok(m) => self.backup.ask = Some((Some(zip), m)),
                Err(e) => self.toast_bad(tf!("Terugzetten kan niet: {e:#}", "Cannot restore: {e:#}")),
            }
        }
        let ctx = ui.ctx().clone();
        self.backup_confirm(&ctx);
    }

    fn backup_confirm(&mut self, ctx: &egui::Context) {
        let Some((zip, m)) = &self.backup.ask else { return };
        let (title, lines, button) = if zip.is_some() {
            let mut what = crate::i18n::count(m.covers, "cover", "covers");
            if let Some(n) = m.projects.filter(|n| *n > 0) {
                what = format!("{what} · {}", crate::i18n::count(n, t!("project", "project"), t!("projecten", "projects")));
            }
            let info = t!(
                "Dit komt in plaats van wat er nu staat. Je kunt het daarna nog terugdraaien. PadPlay start opnieuw.",
                "This replaces what is there now. You can still undo it afterwards. PadPlay restarts."
            );
            (t!("Back-up terugzetten?", "Restore this backup?"), vec![format!("{}\n{what}", backup::shown_when(&m.when)), info.to_string()], t!("Terugzetten", "Restore"))
        } else {
            let info = t!("Alles wordt weer zoals vóór het terugzetten. PadPlay start opnieuw.", "Everything goes back to how it was before restoring. PadPlay restarts.");
            (t!("Terugdraaien?", "Undo the restore?"), vec![info.to_string()], t!("Terugdraaien", "Undo"))
        };
        let Some(yes) = confirm(ctx, "padplay_backup", title, &lines, (icon::CHECK, button)) else { return };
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
        } else {
            self.backup.ask = None;
        }
    }
}

fn ask_open(dir: &Path) -> Option<PathBuf> {
    super::dialog::open_from(t!("Back-up kiezen", "Choose a backup"), &[(t!("Back-up van PadPlay", "PadPlay backup"), &["zip"])], Some(dir))
}

#[cfg(test)]
mod tests {
    use super::due;

    #[test]
    fn once_a_day_even_after_a_wrong_clock() {
        let day = 24 * 3600;
        assert!(due(0, 1_800_000_000));
        assert!(!due(1_800_000_000, 1_800_000_000 + day - 1));
        assert!(due(1_800_000_000, 1_800_000_000 + day));
        assert!(due(1_900_000_000, 1_800_000_000), "de vorige staat in de toekomst");
    }
}
