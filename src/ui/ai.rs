//! Instellingen › AI: je eigen AI met PadPlay verbinden, en overnemen wat hij voor je maakte.

use super::App;
use super::settings::{group, hero, note, row};
use super::theme::{self, icon};
use crate::mcp::env;
use crate::mcp::gifts::{self, Gift, Taken};
use eframe::egui;
use std::path::{Path, PathBuf};

#[derive(Default)]
pub struct AiPage {
    gifts: Vec<(PathBuf, Gift)>,
    files: Vec<PathBuf>,
    looked: Option<f64>,
}

fn kind(g: &Gift) -> &'static str {
    match g {
        Gift::Light { .. } => t!("Licht", "Light"),
        Gift::Cover { .. } => "Cover",
        Gift::Session(_) => t!("Looper-sessie", "Looper session"),
        Gift::Board(_) => "Samples",
    }
}

/// De instelling voor LM Studio en andere chatprogramma's.
fn setup(exe: &Path) -> String {
    let v = serde_json::json!({"mcpServers": {"padplay": {"command": exe.to_string_lossy(), "args": ["--mcp"]}}});
    serde_json::to_string_pretty(&v).unwrap_or_default()
}

impl App {
    pub(super) fn ai_settings(&mut self, ui: &mut egui::Ui) {
        let Some(ai) = gifts::ai_dir() else {
            ui.label(theme::dim(t!("Dit is de PadPlay van de AI.", "This is the AI's own PadPlay.")));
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
        let mut copy = false;
        let about = t!(
            "Verbind je eigen AI met PadPlay. Hij krijgt een kopie van alles en kan aan die van jou niets veranderen.",
            "Connect your own AI to PadPlay. It gets a copy of everything and cannot change yours."
        );
        hero(ui, icon::BOLT, theme::ACCENT(), t!("Laat een AI met je meewerken", "Let an AI work with you"), about, |ui| {
            copy = theme::primary_button(ui, icon::COPY, t!("Instelling kopiëren", "Copy setup")).clicked();
        });
        if copy && let Ok(exe) = std::env::current_exe() {
            ui.ctx().copy_text(setup(&exe));
            self.toast_good(t!("Gekopieerd · plak het in mcp.json", "Copied · paste it into mcp.json"));
        }
        group(ui, t!("Verbinden", "Connecting"), |ui| {
            note(
                ui,
                t!(
                    "In LM Studio: Program › Install › Edit mcp.json. Plak daar de gekopieerde instelling en bewaar. Voor andere programma's met MCP is het dezelfde tekst.",
                    "In LM Studio: Program › Install › Edit mcp.json. Paste the copied setup there and save. Other apps with MCP use the same text."
                ),
            );
        });
        self.ai_gifts(ui, &ai);
        if !self.ai_page.files.is_empty() {
            let files = self.ai_page.files.clone();
            group(ui, t!("Bestanden", "Files"), |ui| {
                for f in files.iter().take(12) {
                    row(ui, &f.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default(), "", |ui| {
                        if theme::icon_button_sized(ui, icon::FOLDER, t!("In de map tonen", "Show in folder"), 28.0, false).clicked() {
                            super::dialog::reveal(f);
                        }
                    });
                }
            });
        }
        if ai.is_dir() {
            group(ui, t!("Map van de AI", "The AI's folder"), |ui| {
                let help = t!("Zijn kopie en wat hij maakte. Haal je de map weg, dan begint hij opnieuw", "Its copy and what it made. Delete the folder and it starts fresh");
                row(ui, t!("Alles van de AI", "Everything from the AI"), help, |ui| {
                    if theme::button(ui, icon::FOLDER, t!("Openen", "Open")).clicked() {
                        super::dialog::show_folder(&ai);
                    }
                });
            });
        }
    }

    fn ai_gifts(&mut self, ui: &mut egui::Ui, ai: &Path) {
        let mut act = None;
        group(ui, t!("Voor jou gemaakt", "Made for you"), |ui| {
            if self.ai_page.gifts.is_empty() {
                note(ui, t!("Nog niets. Vraag je AI om iets met je te delen.", "Nothing yet. Ask your AI to share something with you."));
            }
            for (i, (_, g)) in self.ai_page.gifts.iter().enumerate() {
                ui.push_id(i, |ui| {
                    row(ui, &g.title(), kind(g), |ui| {
                        if theme::icon_button_sized(ui, icon::CLOSE, t!("Niet overnemen", "Don't add"), 28.0, false).clicked() {
                            act = Some((i, false));
                        }
                        let tip = t!("Komt naast wat je al hebt; er wordt niets vervangen", "Goes next to what you already have; nothing is replaced");
                        if theme::button(ui, icon::ADD, t!("Overnemen", "Add")).on_hover_text(tip).clicked() {
                            act = Some((i, true));
                        }
                    });
                });
            }
        });
        let Some((i, take)) = act else { return };
        let (file, gift) = self.ai_page.gifts.remove(i);
        if take && let Err(e) = self.take_gift(gift, ai) {
            self.ai_page.looked = None;
            self.toast_bad(tf!("Overnemen lukte niet: {e:#}", "Could not add it: {e:#}"));
            return;
        }
        if let Err(e) = gifts::done(&file) {
            self.toast_bad(tf!("Kan het niet uit de lijst halen: {e}", "Cannot remove it from the list: {e}"));
        }
    }

    pub(super) fn take_gift(&mut self, gift: Gift, ai: &Path) -> anyhow::Result<()> {
        let title = gift.title();
        if let Gift::Cover { key, song, .. } = &gift {
            anyhow::ensure!(self.library.tracks.iter().any(|t| t.key() == *key), "{}", tf!("'{song}' staat niet in je bibliotheek", "'{song}' is not in your library"));
        }
        let place = match gifts::take(gift, ai, &mut self.cfg)? {
            Taken::Lights => {
                self.cfg.save();
                t!("bij je lichten", "with your lights")
            }
            Taken::Cover { key, name, map } => {
                self.edit_covers(&key, |v| {
                    let active = v.active;
                    let name = crate::config::free_name(&name, v.list.iter().map(|x| x.name.as_str()));
                    v.add(name, *map);
                    // Wat je zelf aan had staan blijft aan.
                    v.active = active;
                });
                t!("bij je covers", "with your covers")
            }
            Taken::Session => t!("in de Looper", "in the Looper"),
            Taken::Board => t!("bij Samples", "in Samples"),
        };
        self.toast_good(tf!("'{title}' staat {place}", "'{title}' is now {place}"));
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
