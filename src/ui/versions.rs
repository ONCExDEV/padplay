//! Versies van een liedje in de app: wisselen, bewaren, een nieuwe beginnen (leeg of automatisch)
//! en hernoemen. Een actieve versie wordt automatisch bijgewerkt als je iets aanpast.

use super::App;
use super::editor::StudioTab;
use super::theme::{self, icon};
use crate::song::{LayoutStyle, SongMap, map};
use eframe::egui;

impl App {
    pub(super) fn save_versions(&mut self) {
        if let Some(s) = &self.game.song {
            self.versions.save(&s.key);
        }
        self.versions_dirty = false;
        // Profielen-overzicht opnieuw opbouwen.
        self.profiles = None;
    }

    /// Naam van wat er nu gespeeld wordt.
    pub(super) fn version_name(&self) -> String {
        match self.versions.active.and_then(|i| self.versions.list.get(i)) {
            Some(v) => v.name.clone(),
            None if self.game.song.as_ref().is_some_and(|s| s.map.edited) => "Eigen indeling".into(),
            None => "Automatisch".into(),
        }
    }

    /// Eigen aanpassingen die nog geen versie zijn eerst bewaren, zodat er nooit iets verloren gaat.
    pub(super) fn protect_unsaved(&mut self) {
        let Some(s) = &self.game.song else { return };
        if self.versions.active.is_none() && s.map.edited && self.versions.find(&s.map).is_none() {
            let name = self.versions.next_name();
            let m = s.map.clone();
            self.versions.add(name.clone(), m);
            self.versions.active = None;
            self.toast_info(format!("Je aanpassingen staan bewaard als '{name}'"));
        }
    }

    /// Een indeling als de huidige zetten (spel, stukgrootte, opslag, drumgeluiden).
    pub(super) fn apply_map(&mut self, m: SongMap) {
        self.cfg.difficulty = m.difficulty;
        let mut need_stems = false;
        if let Some(s) = &mut self.game.song {
            if m.edited {
                map::save(&s.key, &m);
            } else {
                map::delete_saved(&s.key, m.difficulty);
            }
            s.samples = crate::game::loader::load_kit_samples(&m, s.rate);
            need_stems = m.kit.is_some() && s.stems.is_none();
        }
        self.game.set_map(m);
        self.game.refresh_buffers();
        let sub = self.editor.sub;
        self.editor = super::editor::EditorState::default();
        self.editor.sub = sub;
        if need_stems {
            // Drums moeten nog van de melodie gescheiden worden.
            self.save_versions();
            self.reload_current();
        }
    }

    /// Een versie gaan spelen (None = automatisch gemaakt).
    pub(super) fn activate_version(&mut self, i: Option<usize>) {
        if self.editor.rec.is_some() {
            let now = self.now();
            self.stop_recording(now);
        }
        self.protect_unsaved();
        let Some(s) = &self.game.song else { return };
        let m = match i.and_then(|i| self.versions.list.get(i)) {
            Some(v) => v.map.clone(),
            None => map::generate_with(&s.analysis, self.cfg.difficulty, self.cfg.layout_style, None),
        };
        self.versions.active = i.filter(|i| *i < self.versions.list.len());
        self.apply_map(m);
        self.save_versions();
    }

    /// De huidige indeling als nieuwe versie bewaren.
    pub(super) fn save_as_version(&mut self) {
        let Some(s) = &self.game.song else { return };
        let mut m = s.map.clone();
        m.edited = true;
        let name = self.versions.next_name();
        self.versions.add(name.clone(), m.clone());
        if let Some(s) = &mut self.game.song {
            s.map = m;
            map::save(&s.key, &s.map);
        }
        self.save_versions();
        self.toast_good(format!("Bewaard als '{name}'"));
    }

    /// Nieuwe versie vanaf een lege Launchpad: naar Opnemen, klaar om vanaf het begin in te spelen.
    pub(super) fn new_blank_version(&mut self) {
        if self.editor.rec.is_some() {
            let now = self.now();
            self.stop_recording(now);
        }
        self.protect_unsaved();
        self.save_versions();
        self.game.stop();
        self.tab = super::Tab::Studio;
        self.editor.sub = StudioTab::Record;
        self.editor.rec_blank = true;
        self.editor.rec_section = None;
        self.editor.rec_page = 0;
    }

    /// Nieuwe versie, automatisch ingedeeld in een andere stijl (andere volgorde).
    pub(super) fn new_auto_version(&mut self, style: LayoutStyle) {
        self.protect_unsaved();
        let Some(s) = &self.game.song else { return };
        let mut m = map::generate_with(&s.analysis, self.cfg.difficulty, style, None);
        m.edited = true;
        let name = format!("{} {}", style.name(), self.versions.list.iter().filter(|v| v.name.starts_with(style.name())).count() + 1);
        self.versions.add(name.clone(), m.clone());
        self.apply_map(m);
        self.save_versions();
        self.toast_good(format!("Nieuwe versie '{name}'"));
    }

    /// Nieuwe versie: dezelfde stukjes, kleuren en lichten, maar de pads in een willekeurige volgorde.
    pub(super) fn new_shuffled_version(&mut self) {
        self.protect_unsaved();
        let Some(s) = &self.game.song else { return };
        let mut m = s.map.clone();
        let seed = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos() as u64).unwrap_or(7);
        m.shuffle_pads(seed);
        let name = format!("Verrassing {}", self.versions.list.iter().filter(|v| v.name.starts_with("Verrassing")).count() + 1);
        self.versions.add(name.clone(), m.clone());
        self.apply_map(m);
        self.save_versions();
        self.toast_good(format!("Nieuwe versie '{name}'"));
    }

    /// Rij met versies: Automatisch, bewaarde versies en een plus voor een nieuwe.
    pub(super) fn versions_bar(&mut self, ui: &mut egui::Ui) {
        let Some(s) = &self.game.song else { return };
        let edited = s.map.edited;
        let unsaved = self.versions.active.is_none() && edited;
        let mut pick: Option<Option<usize>> = None;
        let mut save = false;
        let mut dup: Option<usize> = None;
        let mut delete: Option<usize> = None;
        let mut rename_done: Option<(usize, String)> = None;
        let mut new_blank = false;
        let mut new_empty = false;
        let mut new_shuffle = false;
        let mut new_auto: Option<LayoutStyle> = None;
        let names: Vec<String> = self.versions.list.iter().map(|v| v.name.clone()).collect();
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = egui::vec2(6.0, 6.0);
            if theme::pill(ui, "Automatisch", self.versions.active.is_none() && !edited).on_hover_text("Door PadPlay ingedeeld").clicked() {
                pick = Some(None);
            }
            if unsaved {
                theme::pill(ui, "Niet bewaard", true);
                if theme::icon_button_sized(ui, icon::SAVE, "Bewaren als versie", 28.0, false).clicked() {
                    save = true;
                }
            }
            for (i, name) in names.iter().enumerate() {
                if let Some((ri, text)) = &mut self.version_rename
                    && *ri == i
                {
                    let r = ui.add(egui::TextEdit::singleline(text).desired_width(120.0));
                    r.request_focus();
                    if r.lost_focus() {
                        rename_done = Some((i, text.clone()));
                    }
                    continue;
                }
                let on = self.versions.active == Some(i);
                let r = theme::pill(ui, name, on);
                if r.clicked() && !on {
                    pick = Some(Some(i));
                }
                if r.double_clicked() {
                    self.version_rename = Some((i, name.clone()));
                }
                r.context_menu(|ui| {
                    if ui.button(theme::icon_text(icon::EDIT, "Naam wijzigen")).clicked() {
                        self.version_rename = Some((i, name.clone()));
                        ui.close();
                    }
                    if ui.button(theme::icon_text(icon::COPY, "Dupliceren")).clicked() {
                        dup = Some(i);
                        ui.close();
                    }
                    if ui.button(theme::icon_text(icon::DELETE, "Verwijderen")).clicked() {
                        delete = Some(i);
                        ui.close();
                    }
                });
            }
            let add = theme::add_button(ui, "Nieuwe versie", 30.0);
            egui::Popup::menu(&add).show(|ui| {
                ui.set_min_width(220.0);
                if ui.button(theme::icon_text(icon::GRID, "Lege Launchpad")).on_hover_text("Alle stukjes liggen klaar; jij zet ze op de pads").clicked() {
                    new_empty = true;
                    ui.close();
                }
                if ui.button(theme::icon_text(icon::RECORD, "Leeg inspelen")).on_hover_text("Lege Launchpad, live inspelen vanaf het begin").clicked() {
                    new_blank = true;
                    ui.close();
                }
                if ui.button(theme::icon_text(icon::DICE, "Verrassing")).on_hover_text("Deze versie, maar de pads in een willekeurige volgorde").clicked() {
                    new_shuffle = true;
                    ui.close();
                }
                ui.add_space(4.0);
                ui.label(theme::overline("Automatisch"));
                for st in LayoutStyle::ALL {
                    if ui.button(st.name()).on_hover_text(st.description()).clicked() {
                        new_auto = Some(st);
                        ui.close();
                    }
                }
            });
        });
        if let Some((i, text)) = rename_done {
            self.version_rename = None;
            self.versions.rename(i, &text);
            self.save_versions();
        }
        if save {
            self.save_as_version();
        }
        if let Some(i) = dup
            && let Some(j) = self.versions.duplicate(i)
        {
            let m = self.versions.list[j].map.clone();
            self.apply_map(m);
            self.save_versions();
        }
        if let Some(i) = delete {
            let was_active = self.versions.active == Some(i);
            let name = self.versions.list.get(i).map(|v| v.name.clone()).unwrap_or_default();
            self.versions.remove(i);
            self.save_versions();
            if was_active {
                // De huidige indeling blijft staan, maar hoort nergens meer bij.
                if let Some(s) = &mut self.game.song {
                    s.map.edited = true;
                }
            }
            self.toast_info(format!("'{name}' verwijderd"));
        }
        if let Some(p) = pick {
            self.activate_version(p);
        }
        if new_blank {
            self.new_blank_version();
        }
        if new_empty {
            self.new_blank_profile();
        }
        if new_shuffle {
            self.new_shuffled_version();
        }
        if let Some(st) = new_auto {
            self.new_auto_version(st);
        }
    }
}
