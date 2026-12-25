//! Balk "Update beschikbaar" bovenin: controle bij het opstarten, downloaden en herstarten.

use super::{App, theme, theme::icon};
use crate::update::{self, Release};
use crossbeam_channel::{Receiver, bounded};
use eframe::egui::{self, Align2, CornerRadius, FontId, Margin, Sense, Vec2};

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
                self.update.error = Some(tf!("Kan de eigen locatie niet bepalen: {e}", "Cannot find PadPlay's own location: {e}"));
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
            Err(e) => self.update.error = Some(tf!("Kan de download niet starten: {e}", "Cannot start the download: {e}")),
        }
    }

    fn poll_update(&mut self) {
        let Some(msg) = self.update.job.as_ref().and_then(|rx| super::answer(rx, || Msg::Failed(t!("onverwacht gestopt", "stopped unexpectedly").into()))) else { return };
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
                    Err(e) => {
                        self.update.error =
                            Some(tf!("Bijgewerkt, maar opnieuw starten lukte niet ({e}); start PadPlay zelf opnieuw", "Updated, but restarting failed ({e}); please start PadPlay again yourself"))
                    }
                }
            }
            Msg::Failed(e) => {
                self.update.downloading = false;
                self.update.error = Some(tf!("Update mislukt: {e}", "Update failed: {e}"));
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
        let (mut install, mut later) = (false, false);
        let gap = theme::GAP as i8;
        egui::Panel::top("update_bar").show_separator_line(false).frame(egui::Frame::new().fill(theme::BG()).inner_margin(Margin { left: gap, right: gap, top: gap, bottom: 0 })).show(ui, |ui| {
            theme::panel_frame(Margin::symmetric(16, 10)).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 12.0;
                    let (tile, _) = ui.allocate_exact_size(Vec2::splat(36.0), Sense::hover());
                    let (back, front) = if self.update.error.is_some() { (theme::RAISED(), theme::BAD) } else { (theme::ACCENT_DIM(), theme::ACCENT()) };
                    ui.painter().rect_filled(tile, CornerRadius::same(10), back);
                    ui.painter().text(tile.center(), Align2::CENTER_CENTER, icon::IMPORT, FontId::proportional(16.0), front);
                    // Eerst de knoppen, dan krijgt de tekst wat er overblijft.
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 8.0;
                        if self.update.downloading {
                            ui.add(egui::Spinner::new().size(18.0).color(theme::ACCENT()));
                        } else {
                            let text = if self.update.error.is_some() { t!("Opnieuw proberen", "Try again") } else { t!("Bijwerken", "Update") };
                            install = theme::primary_button(ui, icon::RESTART, text).clicked();
                            later = theme::button(ui, icon::HISTORY, t!("Later", "Later")).clicked();
                        }
                        ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                            ui.vertical(|ui| {
                                ui.spacing_mut().item_spacing.y = 1.0;
                                ui.label(theme::strong(tf!("PadPlay {} is er", "PadPlay {} is out", release.tag.trim_start_matches('v'))));
                                let detail = match &self.update.error {
                                    Some(e) => e.clone(),
                                    None if self.update.downloading => t!("Downloaden en controleren…", "Downloading and checking…").to_string(),
                                    None => tf!("Je hebt nu {}. PadPlay start daarna opnieuw.", "You now have {}. PadPlay restarts afterwards.", update::current()),
                                };
                                ui.add(egui::Label::new(theme::dim(&detail).size(12.5)).truncate()).on_hover_text(detail);
                            });
                        });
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
