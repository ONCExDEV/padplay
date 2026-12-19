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

    /// Aanpassingen die nog bij geen enkele cover horen een eigen cover geven (en die actief maken).
    pub(super) fn adopt_edits(&mut self) {
        let Some(s) = &self.game.song else { return };
        if self.versions.active.is_some() || !s.map.edited || s.map.press_focused() {
            return;
        }
        if let Some(i) = self.versions.find(&s.map) {
            self.versions.active = Some(i);
        } else {
            let name = self.versions.next_name();
            let m = s.map.clone();
            self.versions.add(name.clone(), m);
            self.editor.history.renamed(&s.key, self.versions.active);
            self.toast_good(format!("Bewaard als '{name}' · elke aanpassing wordt vanzelf bewaard"));
        }
        self.save_versions();
    }

    /// Ctrl+S: alles staat al bewaard; zeggen waar.
    pub(super) fn confirm_saved(&mut self) {
        self.adopt_edits();
        if self.game.song.is_none() {
            return;
        }
        let name = self.current_cover_name();
        if let Some(s) = &self.game.song
            && self.versions.sync_active(&s.map)
        {
            self.save_versions();
        }
        self.toast_good(format!("Alles is bewaard in '{name}'"));
    }

    /// Een indeling als de huidige zetten (spel, stukgrootte, opslag, drumgeluiden).
    pub(super) fn apply_map(&mut self, m: SongMap) {
        self.settle_recording(self.now());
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

    /// Een cover van het geladen liedje naar de prullenbak. Was het de cover die nu speelt, dan gaat
    /// het liedje terug naar de PadPlay-cover. De indeling blijft niet als "niet bewaard" hangen:
    /// anders zou hij bij de volgende wissel automatisch opnieuw als cover bewaard worden.
    pub(super) fn delete_cover(&mut self, i: usize) {
        let was_active = self.versions.active == Some(i);
        self.versions.discard(i);
        self.save_versions();
        if was_active && let Some(s) = &self.game.song {
            let m = map::generate_with(&s.analysis, self.cfg.difficulty, self.cfg.layout_style, None);
            self.versions.active = None;
            self.apply_map(m);
            self.save_versions();
        }
    }

    /// Een versie gaan spelen (None = automatisch gemaakt).
    pub(super) fn activate_version(&mut self, i: Option<usize>) {
        let now = self.now();
        self.settle_recording(now);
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
        let now = self.now();
        self.settle_recording(now);
        self.protect_unsaved();
        self.save_versions();
        self.game.stop();
        self.tab = super::Tab::Studio;
        self.editor.sub = StudioTab::Record;
        self.editor.rec_blank = true;
        self.editor.rec_section = None;
        self.editor.rec_cursor = None;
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
        self.toast_good(format!("Nieuwe cover '{name}'"));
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
        self.toast_good(format!("Nieuwe cover '{name}'"));
    }

    /// Naam van wat er nu gespeeld wordt: de PadPlay-cover, een eigen cover of "niet bewaard".
    pub(super) fn current_cover_name(&self) -> String {
        let edited = self.game.song.as_ref().is_some_and(|s| s.map.edited);
        match self.versions.active.and_then(|i| self.versions.list.get(i)) {
            Some(v) => crate::song::versions::display_name(&v.name),
            None if edited => "Niet bewaard".into(),
            None => "PadPlay-cover".into(),
        }
    }

    /// Cover-kiezer: één knop met de huidige cover; het menu bevat de covers van dit liedje,
    /// bewaren, hernoemen, dupliceren, verwijderen en een nieuwe maken.
    pub(super) fn cover_picker(&mut self, ui: &mut egui::Ui) {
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
        let names: Vec<String> = self.versions.list.iter().map(|v| crate::song::versions::display_name(&v.name)).collect();
        let current = self.current_cover_name();
        // De knop: klein label "Cover", de naam en een pijltje; een stip als er iets niet bewaard is.
        let font = egui::FontId::new(12.5, theme::semibold());
        let galley = ui.painter().layout_no_wrap(current.clone(), font, theme::TEXT());
        // Ruimte voor het liedje ernaast vrijhouden; een lange naam wordt afgekapt.
        let w = (galley.size().x + 74.0).min((ui.available_width() - if ui.available_width() > 236.0 { 126.0 } else { 6.0 }).clamp(110.0, 220.0));
        let (rect, btn) = ui.allocate_exact_size(egui::vec2(w, 28.0), egui::Sense::click());
        let fill = if btn.hovered() { theme::HOVER() } else { theme::RAISED() };
        let p = ui.painter();
        p.rect_filled(rect, egui::CornerRadius::same(theme::PILL), fill);
        p.rect_stroke(rect, egui::CornerRadius::same(theme::PILL), egui::Stroke::new(1.0, theme::BORDER()), egui::StrokeKind::Inside);
        p.text(egui::pos2(rect.left() + 10.0, rect.center().y), egui::Align2::LEFT_CENTER, "Cover", egui::FontId::proportional(11.0), theme::FAINT());
        let clip = egui::Rect::from_min_max(egui::pos2(rect.left() + 48.0, rect.top()), egui::pos2(rect.right() - 22.0, rect.bottom()));
        p.with_clip_rect(clip).galley(egui::pos2(clip.left(), rect.center().y - galley.size().y / 2.0), galley, theme::TEXT());
        p.text(egui::pos2(rect.right() - 11.0, rect.center().y), egui::Align2::CENTER_CENTER, icon::CHEVRON_DOWN, egui::FontId::proportional(10.0), theme::MUTED());
        if unsaved {
            p.circle_filled(egui::pos2(rect.right() - 3.0, rect.top() + 3.0), 3.5, theme::WARN);
        }
        let btn = btn.on_hover_text("Een cover is jouw indeling van dit liedje: welk stukje op welke pad, met kleuren en lichten");
        egui::Popup::menu(&btn).show(|ui| {
            ui.set_min_width(260.0);
            ui.label(theme::overline("Covers van dit liedje"));
            if check_row(ui, "PadPlay-cover", self.versions.active.is_none() && !edited).on_hover_text("Automatisch ingedeeld door PadPlay").clicked() {
                pick = Some(None);
                ui.close();
            }
            for (i, name) in names.iter().enumerate() {
                if let Some((ri, text)) = &mut self.version_rename
                    && *ri == i
                {
                    let r = ui.add(egui::TextEdit::singleline(text).desired_width(f32::INFINITY));
                    r.request_focus();
                    if r.lost_focus() {
                        rename_done = Some((i, text.clone()));
                    }
                    continue;
                }
                let on = self.versions.active == Some(i);
                let r = check_row(ui, name, on);
                if r.clicked() {
                    if !on {
                        pick = Some(Some(i));
                    }
                    ui.close();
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
            if unsaved {
                ui.add_space(2.0);
                if ui.button(theme::icon_text(icon::SAVE, "Aanpassingen bewaren als cover")).clicked() {
                    save = true;
                    ui.close();
                }
            }
            ui.separator();
            if let Some(i) = self.versions.active {
                let name = names.get(i).cloned().unwrap_or_default();
                if ui.button(theme::icon_text(icon::EDIT, "Naam wijzigen")).clicked() {
                    self.version_rename = Some((i, name));
                }
                if ui.button(theme::icon_text(icon::COPY, "Dupliceren  (Ctrl+Shift+S)")).on_hover_text("Verder werken in een kopie; deze cover blijft zoals hij is").clicked() {
                    dup = Some(i);
                    ui.close();
                }
                if ui.button(theme::icon_text(icon::DELETE, "Verwijderen")).clicked() {
                    delete = Some(i);
                    ui.close();
                }
                ui.separator();
            }
            ui.label(theme::overline("Nieuwe cover"));
            if ui.button(theme::icon_text(icon::GRID, "Lege Launchpad")).on_hover_text("Alle stukjes liggen klaar; jij zet ze op de pads").clicked() {
                new_empty = true;
                ui.close();
            }
            if ui.button(theme::icon_text(icon::RECORD, "Leeg inspelen")).on_hover_text("Lege Launchpad, live inspelen vanaf het begin").clicked() {
                new_blank = true;
                ui.close();
            }
            if ui.button(theme::icon_text(icon::DICE, "Verrassing")).on_hover_text("Deze cover, maar de pads in een willekeurige volgorde").clicked() {
                new_shuffle = true;
                ui.close();
            }
            ui.menu_button(theme::icon_text(icon::BOLT, "Automatisch in een stijl"), |ui| {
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
            let name = self.versions.list.get(i).map(|v| crate::song::versions::display_name(&v.name)).unwrap_or_default();
            self.delete_cover(i);
            let key = self.game.song.as_ref().map(|s| s.key.clone()).unwrap_or_default();
            self.toast_undo(format!("'{name}' verwijderd"), super::shell::Undo::Covers(vec![key]));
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

/// Menuregel met een vinkje als hij gekozen is.
fn check_row(ui: &mut egui::Ui, text: &str, on: bool) -> egui::Response {
    let w = ui.available_width().max(200.0);
    let (r, resp) = ui.allocate_exact_size(egui::vec2(w, 26.0), egui::Sense::click());
    if resp.hovered() {
        ui.painter().rect_filled(r, egui::CornerRadius::same(4), theme::HOVER());
    }
    if on {
        ui.painter().text(egui::pos2(r.left() + 12.0, r.center().y), egui::Align2::CENTER_CENTER, icon::CHECK, egui::FontId::proportional(12.0), theme::ACCENT());
    }
    ui.painter().text(
        egui::pos2(r.left() + 26.0, r.center().y),
        egui::Align2::LEFT_CENTER,
        text,
        egui::FontId::proportional(13.0),
        if on { theme::TEXT() } else { theme::TEXT().gamma_multiply(0.85) },
    );
    resp
}
