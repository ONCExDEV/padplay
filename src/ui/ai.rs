//! Instellingen › AI: je eigen AI met PadPlay verbinden, en overnemen wat hij voor je maakte.

use super::App;
use super::settings::{group, row};
use super::theme::{self, icon};
use crate::mcp::env;
use crate::mcp::gifts::{self, Gift, Taken};
use eframe::egui::{self, RichText};
use std::path::{Path, PathBuf};

#[derive(Default)]
pub struct AiPage {
    gifts: Vec<(PathBuf, Gift)>,
    files: Vec<PathBuf>,
    looked: Option<f64>,
}

/// De instelling voor LM Studio en andere chatprogramma's.
fn setup(exe: &Path) -> String {
    let v = serde_json::json!({"mcpServers": {"padplay": {"command": exe.to_string_lossy(), "args": ["--mcp"]}}});
    serde_json::to_string_pretty(&v).unwrap_or_default()
}

impl App {
    pub(super) fn ai_settings(&mut self, ui: &mut egui::Ui) {
        let Some(ai) = gifts::ai_dir() else {
            ui.label(theme::small_label("Dit is de PadPlay van de AI."));
            return;
        };
        // Af en toe kijken of er iets bij kwam.
        let now = self.now();
        if self.ai_page.looked.is_none_or(|t| now - t > 2.0) {
            self.ai_page.looked = Some(now);
            self.ai_page.gifts = gifts::waiting(&ai);
            self.ai_page.files = env::files_in(&ai.join(env::EXPORT)).into_iter().filter(|p| p.extension().is_none_or(|e| e != "van-ai")).collect();
            ui.ctx().request_repaint_after(std::time::Duration::from_secs(2));
        }
        ui.label(theme::small_label("Laat een AI-model met PadPlay werken. Hij krijgt een eigen kopie van alles en kan aan die van jou niets veranderen."));
        ui.add_space(14.0);
        group(ui, "Verbinden", |ui| {
            row(ui, "Instelling voor LM Studio", "In LM Studio: Program, Install, Edit mcp.json. Plak dit erin en bewaar.\nVoor andere programma's met MCP is het dezelfde tekst.", |ui| {
                if theme::button(ui, icon::COPY, "Kopiëren").clicked()
                    && let Ok(exe) = std::env::current_exe()
                {
                    ui.ctx().copy_text(setup(&exe));
                    self.toast_good("Gekopieerd · plak het in mcp.json");
                }
            });
        });
        self.ai_gifts(ui, &ai);
        if !self.ai_page.files.is_empty() {
            let files = self.ai_page.files.clone();
            group(ui, "Bestanden", |ui| {
                for f in files.iter().take(12) {
                    row(ui, &f.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default(), "", |ui| {
                        if theme::icon_button_sized(ui, icon::FOLDER, "In de map tonen", 26.0, false).clicked() {
                            super::dialog::reveal(f);
                        }
                    });
                }
            });
        }
        if ai.is_dir() {
            group(ui, "Map van de AI", |ui| {
                row(ui, "Alles van de AI", "Zijn kopie en alles wat hij zelf maakte. Haal je deze map weg, dan begint hij de volgende keer opnieuw", |ui| {
                    if theme::button(ui, icon::FOLDER, "Openen").clicked() {
                        super::dialog::show_folder(&ai);
                    }
                });
            });
        }
    }

    fn ai_gifts(&mut self, ui: &mut egui::Ui, ai: &Path) {
        let mut act = None;
        group(ui, "Voor jou gemaakt", |ui| {
            if self.ai_page.gifts.is_empty() {
                ui.label(theme::small_label("Nog niets. Vraag je AI om iets met je te delen."));
            }
            for (i, (_, g)) in self.ai_page.gifts.iter().enumerate() {
                ui.horizontal(|ui| {
                    ui.set_min_height(34.0);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if theme::icon_button_sized(ui, icon::CLOSE, "Niet overnemen", 26.0, false).clicked() {
                            act = Some((i, false));
                        }
                        if theme::button(ui, icon::ADD, "Overnemen").on_hover_text("Komt naast wat je al hebt; er wordt niets vervangen").clicked() {
                            act = Some((i, true));
                        }
                        ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                            ui.add(egui::Label::new(RichText::new(g.title()).size(13.0).color(theme::TEXT())).truncate());
                            ui.label(theme::small_label(g.kind()));
                        });
                    });
                });
            }
        });
        let Some((i, take)) = act else { return };
        let (file, gift) = self.ai_page.gifts.remove(i);
        if take && let Err(e) = self.take_gift(gift, ai) {
            self.ai_page.looked = None;
            self.toast_bad(format!("Overnemen lukte niet: {e:#}"));
            return;
        }
        if let Err(e) = gifts::done(&file) {
            self.toast_bad(format!("Kan het niet uit de lijst halen: {e}"));
        }
    }

    pub(super) fn take_gift(&mut self, gift: Gift, ai: &Path) -> anyhow::Result<()> {
        let title = gift.title();
        if let Gift::Cover { key, song, .. } = &gift {
            anyhow::ensure!(self.library.tracks.iter().any(|t| t.key() == *key), "'{song}' staat niet in je bibliotheek");
        }
        let place = match gifts::take(gift, ai, &mut self.cfg)? {
            Taken::Lights => {
                self.cfg.save();
                "bij je lichten"
            }
            Taken::Cover { key, name, map } => {
                self.edit_covers(&key, |v| {
                    let active = v.active;
                    let name = crate::config::free_name(&name, v.list.iter().map(|x| x.name.as_str()));
                    v.add(name, *map);
                    // Wat je zelf aan had staan blijft aan.
                    v.active = active;
                });
                "bij je covers"
            }
            Taken::Session => "in de Looper",
            Taken::Board => "bij Samples",
        };
        self.toast_good(format!("'{title}' staat {place}"));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_setup_text_survives_backslashes() {
        let t = setup(Path::new(r"C:\Program Files\PadPlay\padplay.exe"));
        let v: serde_json::Value = serde_json::from_str(&t).unwrap();
        assert_eq!(v["mcpServers"]["padplay"]["command"], r"C:\Program Files\PadPlay\padplay.exe");
        assert_eq!(v["mcpServers"]["padplay"]["args"][0], "--mcp");
    }
}
