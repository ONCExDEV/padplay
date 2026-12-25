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
            self.toast_info(tf!("Je aanpassingen staan bewaard als '{name}'", "Your changes are saved as '{name}'"));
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
            self.toast_good(tf!("Bewaard als '{name}' · elke aanpassing wordt vanzelf bewaard", "Saved as '{name}' · every change saves itself"));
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
        self.toast_good(tf!("Alles is bewaard in '{name}'", "Everything is saved in '{name}'"));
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
            need_stems = m.kit.is_some() && s.stems.is_none();
        }
        self.game.set_map(m);
        if let Some(s) = &mut self.game.song {
            s.load_sounds();
        }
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
        self.toast_good(tf!("Bewaard als '{name}'", "Saved as '{name}'"));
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
        self.toast_good(tf!("Nieuwe cover '{name}'", "New cover '{name}'"));
    }

    /// Nieuwe versie: dezelfde stukjes, kleuren en lichten, maar de pads in een willekeurige volgorde.
    pub(super) fn new_shuffled_version(&mut self) {
        self.protect_unsaved();
        let Some(s) = &self.game.song else { return };
        let mut m = s.map.clone();
        let seed = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos() as u64).unwrap_or(7);
        m.shuffle_pads(seed);
        let base = t!("Verrassing", "Surprise");
        let name = format!("{base} {}", self.versions.list.iter().filter(|v| v.name.starts_with(base)).count() + 1);
        self.versions.add(name.clone(), m.clone());
        self.apply_map(m);
        self.save_versions();
        self.toast_good(tf!("Nieuwe cover '{name}'", "New cover '{name}'"));
    }

    /// Naam van wat er nu gespeeld wordt: de PadPlay-cover, een eigen cover of "niet bewaard".
    pub(super) fn current_cover_name(&self) -> String {
        let edited = self.game.song.as_ref().is_some_and(|s| s.map.edited);
        match self.versions.active.and_then(|i| self.versions.list.get(i)) {
            Some(v) => crate::song::versions::display_name(&v.name),
            None if edited => t!("Niet bewaard", "Not saved").into(),
            None => auto_name().into(),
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
        let label = ui.painter().layout_no_wrap("Cover".into(), egui::FontId::proportional(11.5), theme::MUTED());
        let galley = ui.painter().layout_no_wrap(current.clone(), font.clone(), theme::TEXT());
        let extra = label.size().x + 50.0;
        // Ruimte voor het liedje ernaast vrijhouden; een lange naam wordt afgekapt.
        let w = (galley.size().x + extra).min((ui.available_width() - if ui.available_width() > 236.0 { 126.0 } else { 6.0 }).clamp(110.0, 220.0));
        let (rect, btn) = ui.allocate_exact_size(egui::vec2(w, theme::CONTROL_H), egui::Sense::click());
        let open = egui::Popup::is_id_open(ui.ctx(), egui::Popup::default_response_id(&btn));
        let shown = super::library::fit(ui, &current, &font, w - extra + 1.0);
        let p = ui.painter();
        p.rect(rect, egui::CornerRadius::same(theme::PILL), if btn.hovered() || open { theme::HOVER() } else { theme::RAISED() }, egui::Stroke::new(1.0, theme::BORDER()), egui::StrokeKind::Inside);
        let x = rect.left() + 12.0 + label.size().x + 8.0;
        p.galley(egui::pos2(rect.left() + 12.0, rect.center().y - label.size().y / 2.0), label, theme::MUTED());
        p.text(egui::pos2(x, rect.center().y), egui::Align2::LEFT_CENTER, shown, font, theme::TEXT());
        p.text(egui::pos2(rect.right() - 14.0, rect.center().y), egui::Align2::CENTER_CENTER, icon::CHEVRON_DOWN, egui::FontId::proportional(9.0), theme::MUTED());
        if unsaved {
            p.circle_filled(egui::pos2(rect.right() - 4.0, rect.top() + 4.0), 3.5, theme::WARN);
        }
        btn.widget_info(|| egui::WidgetInfo::labeled(egui::Role::ComboBox, true, format!("Cover: {current}")));
        let btn = if open {
            btn
        } else {
            btn.on_hover_text(t!(
                "Een cover is jouw indeling van dit liedje: welk stukje op welke pad, met kleuren en lichten",
                "A cover is your version of this song: which slice goes on which pad, with colours and lights"
            ))
        };
        // Blijft open na een klik erin: een naam wijzig je op de plek zelf.
        egui::Popup::menu(&btn).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
            ui.set_width(272.0);
            ui.label(theme::overline(t!("Covers van dit liedje", "Covers of this song")));
            ui.add_space(2.0);
            let (r, _) = check_row(ui, auto_name(), self.versions.active.is_none() && !edited, false);
            if r.on_hover_text(t!("Automatisch ingedeeld door PadPlay", "Laid out automatically by PadPlay")).clicked() {
                pick = Some(None);
                ui.close();
            }
            // Bij heel veel covers schuift de lijst, zodat "Nieuwe cover" in beeld blijft.
            egui::ScrollArea::vertical().id_salt("cover_picker").max_height(300.0).auto_shrink([false, true]).show(ui, |ui| {
                for (i, name) in names.iter().enumerate() {
                    if let Some((ri, text)) = &mut self.version_rename
                        && *ri == i
                    {
                        let mut fresh = rename_fresh(ui.ctx(), i);
                        match theme::name_field(ui, "", text, &mut fresh) {
                            theme::Naming::Busy => {}
                            theme::Naming::Done => rename_done = Some((i, text.clone())),
                            theme::Naming::Cancel => rename_done = Some((i, String::new())),
                        }
                        continue;
                    }
                    let on = self.versions.active == Some(i);
                    let (r, more) = check_row(ui, name, on, true);
                    if r.clicked() {
                        if !on {
                            pick = Some(Some(i));
                        }
                        ui.close();
                    }
                    let edit = |ui: &mut egui::Ui| {
                        if ui.button(theme::icon_text(icon::EDIT, t!("Naam wijzigen", "Rename"))).clicked() {
                            self.version_rename = Some((i, name.clone()));
                            ui.close();
                        }
                        let tip = t!("Verder werken in een kopie; deze cover blijft zoals hij is (Ctrl+Shift+S)", "Carry on in a copy; this cover stays as it is (Ctrl+Shift+S)");
                        if ui.button(theme::icon_text(icon::COPY, t!("Dupliceren", "Duplicate"))).on_hover_text(tip).clicked() {
                            dup = Some(i);
                            ui.close();
                        }
                        if ui.button(theme::icon_text(icon::DELETE, t!("Verwijderen", "Delete"))).clicked() {
                            delete = Some(i);
                            ui.close();
                        }
                    };
                    if let Some(m) = more {
                        egui::containers::menu::SubMenu::new().show(ui, &m, edit);
                    }
                }
            });
            if unsaved && ui.button(theme::icon_text(icon::SAVE, t!("Aanpassingen bewaren als cover", "Save changes as a cover"))).clicked() {
                save = true;
                ui.close();
            }
            ui.separator();
            ui.menu_button(theme::icon_text(icon::ADD, t!("Nieuwe cover", "New cover")), |ui| {
                let item = |ui: &mut egui::Ui, ic: &str, text: &str, tip: &str| {
                    let hit = ui.button(theme::icon_text(ic, text)).on_hover_text(tip).clicked();
                    if hit {
                        ui.close();
                    }
                    hit
                };
                new_empty = item(ui, icon::GRID, t!("Lege Launchpad", "Empty Launchpad"), t!("Alle stukjes liggen klaar; jij zet ze op de pads", "All slices are ready; you put them on the pads"));
                new_blank = item(
                    ui,
                    icon::RECORD,
                    t!("Zelf inspelen", "Record it yourself"),
                    t!("Lege Launchpad: speel het liedje live in, vanaf het begin", "Empty Launchpad: play the song live, from the start"),
                );
                new_shuffle = item(ui, icon::DICE, t!("Verrassing", "Surprise"), t!("Deze cover, maar de pads in een willekeurige volgorde", "This cover, but with the pads in a random order"));
                ui.menu_button(theme::icon_text(icon::BOLT, t!("Automatisch in een stijl", "Automatic, in a style")), |ui| {
                    for st in LayoutStyle::ALL {
                        if ui.button(st.name()).on_hover_text(st.description()).clicked() {
                            new_auto = Some(st);
                            ui.close();
                        }
                    }
                });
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
            self.toast_undo(tf!("'{name}' verwijderd", "'{name}' deleted"), super::shell::Undo::Covers(vec![key]));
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

/// Hoe de automatische indeling heet; alleen om te tonen, hij wordt nergens bewaard.
fn auto_name() -> &'static str {
    t!("PadPlay-cover", "PadPlay cover")
}

/// Is het naamveld van cover `i` net open? Dan staat de hele naam geselecteerd.
fn rename_fresh(ctx: &egui::Context, i: usize) -> bool {
    let id = egui::Id::unique("cover_picker_rename");
    let pass = ctx.cumulative_pass_nr();
    let last = ctx.data_mut(|d| d.get_temp::<(usize, u64)>(id).filter(|l| l.0 == i).map(|l| l.1));
    ctx.data_mut(|d| d.insert_temp(id, (i, pass)));
    last.is_none_or(|l| pass > l + 1)
}

/// Menuregel met een vinkje als hij gekozen is. `more` = met een knop "…" ernaast.
fn check_row(ui: &mut egui::Ui, text: &str, on: bool, more: bool) -> (egui::Response, Option<egui::Response>) {
    let (r, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 30.0), egui::Sense::click());
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::MenuItem, true, on, text));
    let over = ui.rect_contains_pointer(r);
    if on || over {
        ui.painter().rect_filled(r, egui::CornerRadius::same(theme::PILL), if on { theme::PRESSED() } else { theme::HOVER() });
    }
    if on {
        ui.painter().text(egui::pos2(r.left() + 14.0, r.center().y), egui::Align2::CENTER_CENTER, icon::CHECK, egui::FontId::proportional(12.0), theme::ACCENT());
    }
    let font = if on { egui::FontId::new(13.0, theme::semibold()) } else { egui::FontId::proportional(13.0) };
    let shown = super::library::fit(ui, text, &font, r.width() - if more { 66.0 } else { 38.0 });
    ui.painter().text(egui::pos2(r.left() + 30.0, r.center().y), egui::Align2::LEFT_CENTER, shown, font, theme::TEXT());
    let dots = more.then(|| {
        let spot = egui::Rect::from_center_size(egui::pos2(r.right() - 17.0, r.center().y), egui::Vec2::splat(24.0));
        theme::icon_at(ui, spot, icon::MORE, 12.0, t!("Naam, dupliceren, verwijderen", "Rename, duplicate, delete"))
    });
    (resp, dots)
}
