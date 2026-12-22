//! Balk "Update beschikbaar" bovenin: controle bij het opstarten, downloaden en herstarten.

use super::{App, theme, theme::icon};
use crate::update::{self, Release};
use crossbeam_channel::{Receiver, bounded};
use eframe::egui::{self, Margin};

enum Msg {
    Checked(Result<Option<Release>, String>),
    /// De nieuwe exe staat op zijn plek.
    Installed(std::path::PathBuf),
    Failed(String),
}

#[derive(Default)]
pub struct UpdateState {
    job: Option<Receiver<Msg>>,
    available: Option<Release>,
    downloading: bool,
    error: Option<String>,
    /// "Later" gekozen: tot de volgende start niet meer tonen.
    dismissed: bool,
}

impl UpdateState {
    /// Bij het opstarten op de achtergrond kijken of er een nieuwere versie is.
    pub fn start_check(ctx: &egui::Context) -> Self {
        if std::env::var_os("PADPLAY_NO_UPDATE").is_some() || crate::util::ai_home().is_some() {
            return Self::default();
        }
        let (tx, rx) = bounded(1);
        let ctx = ctx.clone();
        let spawned = std::thread::Builder::new().name("update-check".into()).spawn(move || {
            let _ = tx.send(Msg::Checked(update::check().map_err(|e| e.to_string())));
            ctx.request_repaint();
        });
        Self { job: spawned.is_ok().then_some(rx), ..Self::default() }
    }
}

impl App {
    fn start_update(&mut self) {
        let Some(release) = self.update.available.clone() else { return };
        let exe = match std::env::current_exe() {
            Ok(p) => p,
            Err(e) => {
                self.update.error = Some(format!("Kan de eigen locatie niet bepalen: {e}"));
                return;
            }
        };
        let (tx, rx) = bounded(1);
        let ctx = self.ctx.clone();
        let spawned = std::thread::Builder::new().name("update-download".into()).spawn(move || {
            let result = update::download(&release, &exe).and_then(|new| update::swap(&exe, &new)).map(|_| exe);
            let _ = tx.send(match result {
                Ok(exe) => Msg::Installed(exe),
                Err(e) => Msg::Failed(format!("{e:#}")),
            });
            ctx.request_repaint();
        });
        match spawned {
            Ok(_) => {
                self.update.job = Some(rx);
                self.update.downloading = true;
                self.update.error = None;
            }
            Err(e) => self.update.error = Some(format!("Kan de download niet starten: {e}")),
        }
    }

    fn poll_update(&mut self) {
        let Some(msg) = self.update.job.as_ref().and_then(|rx| super::answer(rx, || Msg::Failed("onverwacht gestopt".into()))) else { return };
        self.update.job = None;
        match msg {
            // Een mislukte controle (geen internet) stoort niet; alleen een gevonden update telt.
            Msg::Checked(Ok(found)) => self.update.available = found,
            Msg::Checked(Err(_)) => {}
            Msg::Installed(exe) => {
                self.update.downloading = false;
                match update::relaunch(&exe) {
                    // Netjes afsluiten (instellingen en bibliotheek worden bewaard); de nieuwe
                    // versie wacht tot deze dicht is.
                    Ok(()) => self.ctx.send_viewport_cmd(egui::ViewportCommand::Close),
                    Err(e) => self.update.error = Some(format!("Bijgewerkt, maar opnieuw starten lukte niet ({e}); start PadPlay zelf opnieuw")),
                }
            }
            Msg::Failed(e) => {
                self.update.downloading = false;
                self.update.error = Some(format!("Update mislukt: {e}"));
            }
        }
    }

    /// Balk bovenin zolang er een update is (of een fout bij het bijwerken).
    pub(super) fn update_bar(&mut self, ui: &mut egui::Ui) {
        self.poll_update();
        let Some(release) = self.update.available.clone() else { return };
        if self.update.dismissed && !self.update.downloading && self.update.error.is_none() {
            return;
        }
        let mut install = false;
        let mut later = false;
        egui::Panel::top("update_bar").frame(egui::Frame::new().fill(theme::BG()).inner_margin(Margin { left: 12, right: 12, top: 12, bottom: 0 })).show(ui, |ui| {
            egui::Frame::new().fill(theme::RAISED()).stroke(egui::Stroke::new(1.0, theme::ACCENT())).corner_radius(8.0).inner_margin(Margin::symmetric(16, 10)).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.label(theme::strong(format!("Update beschikbaar: {}", release.tag)));
                        let detail = match &self.update.error {
                            Some(e) => e.clone(),
                            None if self.update.downloading => "Downloaden en controleren…".to_string(),
                            None => format!("Je hebt versie {}. PadPlay downloadt de nieuwe versie van GitHub en start opnieuw.", update::current()),
                        };
                        ui.label(theme::dim(detail));
                    });
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if self.update.downloading {
                            ui.spinner();
                        } else {
                            let text = if self.update.error.is_some() { "Opnieuw proberen" } else { "Bijwerken en herstarten" };
                            install = theme::primary_button(ui, icon::RESTART, text).clicked();
                            later = theme::button(ui, icon::STOP, "Later").clicked();
                        }
                    });
                });
            });
        });
        if install {
            self.start_update();
        }
        if later {
            self.update.dismissed = true;
            self.update.error = None;
        }
    }
}
