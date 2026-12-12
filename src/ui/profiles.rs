//! Mijn covers: al je eigen covers van liedjes als kaartjes. Een cover is jouw indeling van een
//! liedje (pads, kleuren, lichten). Met de plus kies je eerst een liedje en krijg je een lege
//! Launchpad: de stukjes liggen klaar en jij bepaalt wat er op welke pad komt.

use super::editor::StudioTab;
use super::theme::{self, icon};
use super::{App, Tab};
use crate::device::Rgb;
use crate::song::{SongMap, Versions};
use eframe::egui::{self, Align2, Color32, CornerRadius, FontId, Pos2, Rect, Sense, Vec2};
use std::path::PathBuf;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ProfileAction {
    /// Lege Launchpad voor dit liedje.
    NewBlank,
    /// Een bestaande versie openen.
    Open { version: usize, tab: Tab },
}

#[derive(Clone, Debug)]
pub struct ProfileCard {
    pub path: PathBuf,
    pub key: String,
    pub version: usize,
    pub name: String,
    pub song: String,
    pub created: u64,
    /// Kleuren op de eerste pagina: (kolom, rij vanaf boven, kleur).
    pub preview: Vec<(u8, u8, Rgb)>,
    pub placed: usize,
    pub total: usize,
}

const CARD_W: f32 = 184.0;

impl App {
    /// Alle versies van alle liedjes in de bibliotheek, nieuwste eerst.
    pub(super) fn build_profiles(&self) -> Vec<ProfileCard> {
        let dir = crate::util::sub_dir("versions");
        let Ok(rd) = std::fs::read_dir(&dir) else { return Vec::new() };
        let keys: std::collections::HashMap<String, usize> = self.library.tracks.iter().enumerate().map(|(i, t)| (crate::util::key_from(&t.path, t.size, t.mtime), i)).collect();
        let mut out = Vec::new();
        for e in rd.flatten() {
            let p = e.path();
            if p.extension().is_none_or(|x| x != "json") {
                continue;
            }
            let Some(key) = p.file_stem().map(|s| s.to_string_lossy().to_string()) else { continue };
            let Some(&ti) = keys.get(&key) else { continue };
            let track = &self.library.tracks[ti];
            let versions = Versions::load(&key);
            for (vi, v) in versions.list.iter().enumerate() {
                out.push(card(&v.map, track.path.clone(), key.clone(), vi, crate::song::versions::display_name(&v.name), track.display(), v.created));
            }
        }
        out.sort_by(|a, b| b.created.cmp(&a.created).then(a.name.cmp(&b.name)));
        out
    }

    /// Een liedje laden (als dat nog niet zo is) en dan iets met zijn profiel doen.
    pub(super) fn start_profile(&mut self, path: PathBuf, action: ProfileAction) {
        let loaded = self.load_job.is_none() && self.current_path.as_ref() == Some(&path) && self.game.song.is_some();
        if loaded {
            self.run_profile_action(action);
            return;
        }
        let Some(i) = self.library.find(&path) else {
            self.toast_bad("Dit liedje staat niet meer in de bibliotheek");
            return;
        };
        self.pending_profile = Some((path, action));
        self.selected = Some(i);
        self.load_track(i, false);
        self.toast_info("Liedje wordt geladen…");
    }

    pub(super) fn run_profile_action(&mut self, action: ProfileAction) {
        match action {
            ProfileAction::NewBlank => self.new_blank_profile(),
            ProfileAction::Open { version, tab } => {
                if self.versions.active != Some(version) && version < self.versions.list.len() {
                    self.activate_version(Some(version));
                }
                // Vanaf het kaartje meteen spelen, zonder eerst de kiezer.
                self.stage.direct = tab == Tab::Stage;
                self.tab = tab;
            }
        }
    }

    /// Lege Launchpad voor het geladen liedje: alle stukjes liggen klaar, nog op geen enkele pad.
    pub(super) fn new_blank_profile(&mut self) {
        let now = self.now();
        self.settle_recording(now);
        self.protect_unsaved();
        let Some(s) = &self.game.song else { return };
        let m = SongMap::blank(&s.analysis, self.cfg.difficulty);
        let name = self.versions.next_name();
        self.versions.add(name.clone(), m.clone());
        self.apply_map(m);
        self.save_versions();
        self.game.stop();
        self.tab = Tab::Studio;
        self.editor.sub = StudioTab::Arrange;
        self.editor.selected_slice = Some(0);
        self.editor.selected_group = self.game.song.as_ref().and_then(|s| s.map.slices.first()).map(|s| s.group);
        self.toast_good(format!("'{name}': lege Launchpad · kies een stukje en klik op een pad"));
    }

    fn delete_profile(&mut self, c: &ProfileCard) {
        let loaded = self.game.song.as_ref().is_some_and(|s| s.key == c.key);
        if loaded {
            self.delete_cover(c.version);
        } else {
            let mut v = Versions::load(&c.key);
            v.remove(c.version);
            v.save(&c.key);
        }
        self.profiles = None;
        self.toast_info(format!("'{}' verwijderd", c.name));
    }

    pub(super) fn profiles_view(&mut self, ui: &mut egui::Ui) {
        if self.profiles.is_none() {
            self.profiles = Some(self.build_profiles());
        }
        let cards = self.profiles.clone().unwrap_or_default();
        let subtitle = match cards.len() {
            0 => "Jouw eigen indelingen van liedjes".to_string(),
            1 => "1 cover".into(),
            n => format!("{n} covers"),
        };
        let mut new_profile = false;
        theme::page_header(ui, "Mijn covers", &subtitle, |ui| {
            if theme::primary_button(ui, icon::ADD, "Nieuwe cover").clicked() {
                new_profile = true;
            }
        });
        let mut action: Option<(PathBuf, ProfileAction)> = None;
        let mut delete: Option<ProfileCard> = None;
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = Vec2::splat(14.0);
                if new_card(ui).clicked() {
                    new_profile = true;
                }
                for c in &cards {
                    let r = profile_card(ui, c);
                    if r.clicked() {
                        action = Some((c.path.clone(), ProfileAction::Open { version: c.version, tab: Tab::Studio }));
                    }
                    r.context_menu(|ui| {
                        if ui.button(theme::icon_text(icon::PLAY, "Spelen")).clicked() {
                            action = Some((c.path.clone(), ProfileAction::Open { version: c.version, tab: Tab::Play }));
                            ui.close();
                        }
                        if ui.button(theme::icon_text(icon::GRID, "Op het Podium")).on_hover_text("Alleen de Launchpad, donker tot je drukt").clicked() {
                            action = Some((c.path.clone(), ProfileAction::Open { version: c.version, tab: Tab::Stage }));
                            ui.close();
                        }
                        if ui.button(theme::icon_text(icon::STUDIO, "Openen in Studio")).clicked() {
                            action = Some((c.path.clone(), ProfileAction::Open { version: c.version, tab: Tab::Studio }));
                            ui.close();
                        }
                        if ui.button(theme::icon_text(icon::ADD, "Nog een lege Launchpad")).on_hover_text("Nieuwe cover van hetzelfde liedje").clicked() {
                            action = Some((c.path.clone(), ProfileAction::NewBlank));
                            ui.close();
                        }
                        if ui.button(theme::icon_text(icon::DELETE, "Verwijderen")).clicked() {
                            delete = Some(c.clone());
                            ui.close();
                        }
                    });
                }
            });
            if cards.is_empty() {
                ui.add_space(18.0);
                ui.label(theme::dim("Klik op de plus, kies een liedje en maak je eigen Launchpad-cover vanaf een lege Launchpad."));
            }
        });
        if new_profile {
            if self.library.tracks.is_empty() {
                self.toast_info("Voeg eerst muziek toe in de Bibliotheek");
            } else {
                self.profile_pick = Some(String::new());
            }
        }
        if let Some(c) = delete {
            self.delete_profile(&c);
        }
        if let Some((p, a)) = action {
            self.start_profile(p, a);
        }
        self.song_picker(ui.ctx());
    }

    /// Venster: eerst een liedje kiezen voor een nieuwe cover.
    fn song_picker(&mut self, ctx: &egui::Context) {
        let Some(query) = &mut self.profile_pick else { return };
        let library = &self.library;
        let mut chosen: Option<usize> = None;
        let mut cancel = false;
        let resp = egui::Modal::new(egui::Id::unique("padplay_profile_pick")).show(ctx, |ui| {
            ui.set_width(460.0);
            ui.label(theme::strong("Kies een liedje"));
            ui.label(theme::small_label("Je krijgt een lege Launchpad. De stukjes van het liedje liggen klaar; jij zet ze op de pads."));
            ui.add_space(10.0);
            let search = ui.add(egui::TextEdit::singleline(query).hint_text("Zoek op titel of artiest").desired_width(f32::INFINITY));
            if !search.has_focus() && query.is_empty() {
                search.request_focus();
            }
            let hits = library.search(query);
            ui.add_space(8.0);
            let row_h = 44.0;
            egui::ScrollArea::vertical().max_height(380.0).auto_shrink([false, true]).show_rows(ui, row_h, hits.len(), |ui, range| {
                ui.spacing_mut().item_spacing.y = 0.0;
                let w = ui.available_width();
                for row in range {
                    let t = &library.tracks[hits[row]];
                    let (r, resp) = ui.allocate_exact_size(Vec2::new(w, row_h), Sense::click());
                    if resp.hovered() {
                        ui.painter().rect_filled(r, CornerRadius::same(8), theme::RAISED());
                    }
                    let tf = FontId::new(14.0, theme::semibold());
                    let af = FontId::proportional(12.0);
                    let title = super::library::fit(ui, &t.title, &tf, w - 24.0);
                    let artist = super::library::fit(ui, if t.artist.is_empty() { "Onbekende artiest" } else { &t.artist }, &af, w - 24.0);
                    ui.painter().text(Pos2::new(r.left() + 12.0, r.center().y - 8.0), Align2::LEFT_CENTER, title, tf, theme::TEXT());
                    ui.painter().text(Pos2::new(r.left() + 12.0, r.center().y + 10.0), Align2::LEFT_CENTER, artist, af, theme::MUTED());
                    if resp.clicked() {
                        chosen = Some(hits[row]);
                    }
                }
            });
            if hits.is_empty() {
                ui.label(theme::dim("Niets gevonden."));
            }
            if ui.input(|i| i.key_pressed(egui::Key::Enter))
                && let Some(&first) = hits.first()
            {
                chosen = Some(first);
            }
            ui.add_space(10.0);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if theme::button(ui, icon::CLOSE, "Annuleren").clicked() {
                    cancel = true;
                }
            });
        });
        if resp.should_close() || cancel {
            self.profile_pick = None;
        }
        if let Some(i) = chosen {
            self.profile_pick = None;
            let path = self.library.tracks[i].path.clone();
            self.start_profile(path, ProfileAction::NewBlank);
        }
    }
}

fn card(m: &SongMap, path: PathBuf, key: String, version: usize, name: String, song: String, created: u64) -> ProfileCard {
    let preview = m.groups_on_page(0).filter_map(|(_, g)| g.pad.grid_pos().map(|(c, r)| (c, r, g.color))).collect();
    let placed = m.groups.iter().filter(|g| g.placed()).count();
    ProfileCard { path, key, version, name, song, created, preview, placed, total: m.groups.len() }
}

/// Mini-Launchpad op een kaartje.
fn paint_device(p: &egui::Painter, r: Rect, colors: &[(u8, u8, Rgb)], plus: bool) {
    p.rect_filled(r, CornerRadius::same(10), theme::DEVICE());
    let inner = r.shrink(10.0);
    let gap = 3.0;
    let s = (inner.width() - gap * 7.0) / 8.0;
    for row in 0..8u8 {
        for col in 0..8u8 {
            let min = inner.min + Vec2::new(col as f32 * (s + gap), row as f32 * (s + gap));
            let pr = Rect::from_min_size(min, Vec2::splat(s));
            let c = colors.iter().find(|(c, rr, _)| *c == col && *rr == row).map(|(_, _, c)| theme::led(*c)).unwrap_or(theme::DEVICE_PAD);
            p.rect_filled(pr, CornerRadius::same(3), c);
        }
    }
    if plus {
        // De plus linksboven, zoals een pad die je als eerste indrukt.
        let pr = Rect::from_min_size(inner.min, Vec2::splat(s * 2.0 + gap));
        p.rect_filled(pr, CornerRadius::same(5), theme::ACCENT());
        // Getekend (geen letterteken): zo staat de plus altijd precies in het midden.
        let (c, arm, w) = (pr.center(), pr.width() * 0.24, (pr.width() * 0.09).max(1.5));
        let stroke = egui::Stroke::new(w, theme::ON_ACCENT);
        p.line_segment([c - Vec2::new(arm, 0.0), c + Vec2::new(arm, 0.0)], stroke);
        p.line_segment([c - Vec2::new(0.0, arm), c + Vec2::new(0.0, arm)], stroke);
    }
}

fn card_frame(ui: &mut egui::Ui) -> (Rect, egui::Response) {
    let (r, resp) = ui.allocate_exact_size(Vec2::new(CARD_W, CARD_W + 50.0), Sense::click());
    let bg = if resp.hovered() { theme::HOVER() } else { theme::PANEL() };
    ui.painter().rect_filled(r, CornerRadius::same(theme::CARD_RADIUS), bg);
    ui.painter().rect_stroke(r, CornerRadius::same(theme::CARD_RADIUS), egui::Stroke::new(1.0, theme::BORDER()), egui::StrokeKind::Inside);
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    (r, resp)
}

fn new_card(ui: &mut egui::Ui) -> egui::Response {
    let (r, resp) = card_frame(ui);
    let dev = Rect::from_min_size(r.min + Vec2::splat(12.0), Vec2::splat(CARD_W - 24.0));
    paint_device(ui.painter(), dev, &[], true);
    let p = ui.painter();
    p.text(Pos2::new(r.left() + 14.0, dev.bottom() + 16.0), Align2::LEFT_CENTER, "Nieuwe cover", FontId::new(13.0, theme::semibold()), theme::TEXT());
    p.text(Pos2::new(r.left() + 14.0, dev.bottom() + 34.0), Align2::LEFT_CENTER, "Kies een liedje", FontId::proportional(12.0), theme::MUTED());
    resp.on_hover_text("Kies een liedje en begin met een lege Launchpad")
}

fn profile_card(ui: &mut egui::Ui, c: &ProfileCard) -> egui::Response {
    let (r, resp) = card_frame(ui);
    let dev = Rect::from_min_size(r.min + Vec2::splat(12.0), Vec2::splat(CARD_W - 24.0));
    paint_device(ui.painter(), dev, &c.preview, false);
    let tf = FontId::new(14.0, theme::semibold());
    let sf = FontId::proportional(12.0);
    let w = CARD_W - 28.0;
    let name = super::library::fit(ui, &c.name, &tf, w);
    let song = super::library::fit(ui, &c.song, &sf, w);
    let p = ui.painter();
    p.text(Pos2::new(r.left() + 14.0, dev.bottom() + 16.0), Align2::LEFT_CENTER, name, tf, theme::TEXT());
    p.text(Pos2::new(r.left() + 14.0, dev.bottom() + 34.0), Align2::LEFT_CENTER, song, sf, theme::MUTED());
    if c.placed < c.total {
        // Nog niet alles geplaatst: klein bolletje met hoeveel er al staan.
        let t = format!("{}/{}", c.placed, c.total);
        let f = FontId::new(11.0, theme::semibold());
        let galley = p.layout_no_wrap(t, f, theme::TEXT());
        let pill = Rect::from_min_size(Pos2::new(dev.right() - galley.size().x - 18.0, dev.top() + 8.0), galley.size() + Vec2::new(10.0, 4.0));
        p.rect_filled(pill, CornerRadius::same(8), Color32::from_black_alpha(150));
        p.galley(pill.min + Vec2::new(5.0, 2.0), galley, Color32::WHITE);
    }
    resp.on_hover_text(format!("{} · {}\nKlik = openen in de Studio · rechtsklik = meer", c.name, c.song))
}
