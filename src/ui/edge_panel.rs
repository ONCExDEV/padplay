//! Studio: randlicht voor de knoppen boven en rechts en het logo.
//!
//! Klik in de Studio op een randknop (Ctrl+klik voor meer) en geef hem een eigen look: een preset,
//! een animatie, een kleurenlijst, tempo en helderheid. De knop blijft gewoon zijn functie doen.
//! Naast de ingebouwde looks zijn er getekende randanimaties: uit de lichtclips van geïmporteerde
//! projecten (alleen hun randlicht) en zelf getekend in de teken-editor.

use super::App;
use super::designer::{color_list_editor, switch};
use super::editor::{card_frame, paint_full};
use super::pad_view;
use super::theme::{self, icon};
use crate::device::Pad;
use crate::lights::drawing::edge_slot_at;
use crate::lights::edge::{self, EdgeAnim, EdgeCtx, EdgeLook, EdgeStay};
use eframe::egui::{self, Color32, CornerRadius, FontId, Rect, Sense, Stroke, Vec2};

/// Eén randpreset in een lijst.
pub(super) struct EdgeChoice {
    pub name: String,
    pub look: EdgeLook,
    pub group: &'static str,
    /// Eigen preset (te verwijderen).
    pub mine: bool,
}

/// Volgorde van de groepen.
const GROUPS: [&str; 7] = ["Mijn presets", "Mijn tekeningen", "Rustig", "Op de muziek", "Bewegend", "Bij indrukken", "Uit projecten"];

/// Klein voorbeeld van de hele Launchpad met alleen de rand in deze look (in het voorbeeld
/// brandt hij altijd, ook als hij pas na een druk start).
pub(super) fn paint_edge_preview(p: &egui::Painter, rect: Rect, look: &EdgeLook, ctx: &EdgeCtx) {
    let look = EdgeLook { stay: EdgeStay::Always, ..*look };
    paint_full(p, rect, |c, r| match edge_slot_at(c, r) {
        Some(s) => look.color(s, ctx),
        None => crate::device::Rgb::BLACK,
    });
}

/// Een preset op een knop zetten zonder diens "wanneer" kwijt te raken: een preset zonder eigen
/// startmoment ("Altijd") houdt het blijven en de startpads die de knop al had.
pub(super) fn keep_timing(new: EdgeLook, old: Option<&EdgeLook>) -> EdgeLook {
    match old {
        Some(o) if new.stay == EdgeStay::Always => EdgeLook { stay: o.stay, stay_secs: o.stay_secs, trigger: o.trigger, fade_out: o.fade_out, ..new },
        _ => new,
    }
}

/// 8×8 knopjes om startpads aan en uit te zetten (bit rij × 8 + kolom).
fn trigger_grid(ui: &mut egui::Ui, mask: &mut u64) {
    let cell = 20.0;
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(cell * 8.0 + 8.0), Sense::click());
    let p = ui.painter();
    p.rect_filled(rect, CornerRadius::same(8), theme::DEVICE());
    let inner = rect.shrink(4.0);
    for r in 0..8u32 {
        for c in 0..8u32 {
            let on = *mask >> (r * 8 + c) & 1 == 1;
            let cr = Rect::from_min_size(inner.min + Vec2::new(c as f32 * cell + 1.5, r as f32 * cell + 1.5), Vec2::splat(cell - 3.0));
            let hover = resp.hover_pos().is_some_and(|q| cr.contains(q));
            let fill = if on {
                theme::ACCENT()
            } else if hover {
                theme::HOVER()
            } else {
                theme::DEVICE_PAD
            };
            p.rect_filled(cr, CornerRadius::same(3), fill);
            if resp.clicked() && resp.interact_pointer_pos().is_some_and(|q| cr.contains(q)) {
                *mask ^= 1u64 << (r * 8 + c);
            }
        }
    }
}

/// Dezelfde look, los van wanneer hij brandt.
fn same_look(preset: &EdgeLook, on_button: &EdgeLook) -> bool {
    keep_timing(*preset, Some(on_button)) == *on_button
}

/// Wat er gesleept wordt: een randlook, naar één randknop.
#[derive(Clone)]
pub(super) struct EdgeDrag(pub EdgeLook);

/// Knop met een klein, levend voorbeeld van de rand ervoor.
fn look_chip(ui: &mut egui::Ui, name: &str, look: &EdgeLook, ctx: &EdgeCtx, on: bool) -> egui::Response {
    let font = FontId::new(13.0, if on { theme::semibold() } else { egui::FontFamily::Proportional });
    let text = if on { theme::ON_ACCENT } else { theme::TEXT() };
    let galley = ui.painter().layout_no_wrap(name.to_string(), font, text);
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(galley.size().x + 50.0, 32.0), Sense::click());
    if ui.is_rect_visible(rect) {
        let fill = if on {
            theme::ACCENT()
        } else if resp.hovered() {
            theme::HOVER()
        } else {
            theme::PRESSED()
        };
        ui.painter().rect_filled(rect, CornerRadius::same(theme::PILL), fill);
        let mini = Rect::from_center_size(egui::pos2(rect.left() + 20.0, rect.center().y), Vec2::splat(21.0));
        paint_edge_preview(ui.painter(), mini, look, ctx);
        ui.painter().galley(egui::pos2(rect.left() + 38.0, rect.center().y - galley.size().y / 2.0), galley, text);
    }
    resp
}

impl App {
    /// Alle randpresets, op groep: eigen presets, eigen tekeningen met randlicht, de ingebouwde
    /// looks en het randlicht uit de geïmporteerde projecten. Geeft ook of de projecten nog
    /// gelezen worden.
    pub(super) fn edge_choices(&mut self, search: &str) -> (Vec<EdgeChoice>, bool) {
        let q = search.trim().to_lowercase();
        let hit = |n: &str| q.is_empty() || n.to_lowercase().contains(&q);
        let mut out = Vec::new();
        for (n, l) in &self.cfg.edge_presets {
            if hit(n) || hit("mijn presets") {
                out.push(EdgeChoice { name: n.clone(), look: *l, group: "Mijn presets", mine: true });
            }
        }
        for d in self.cfg.drawings.iter().filter(|d| d.has_edge()) {
            if hit(&d.name) || hit("tekening") {
                out.push(EdgeChoice { name: d.name.clone(), look: EdgeLook::drawn(d.id), group: "Mijn tekeningen", mine: false });
            }
        }
        let presets = edge::presets();
        for g in edge::PRESET_GROUPS {
            for (n, l) in presets.iter().filter(|(_, l)| edge::preset_group(l.anim) == g) {
                if hit(n) || hit(g) || hit(l.anim.name()) {
                    out.push(EdgeChoice { name: n.to_string(), look: *l, group: g, mine: false });
                }
            }
        }
        let projects = self.project_edge_presets();
        let loading = projects.is_none();
        for (n, id) in projects.unwrap_or_default() {
            if hit(&n) || hit("uit projecten") {
                out.push(EdgeChoice { name: n, look: EdgeLook::drawn(id), group: "Uit projecten", mine: false });
            }
        }
        (out, loading)
    }

    /// Een randlook zetten. Een getekende randanimatie gaat naar alle randknoppen die hij laat
    /// branden (zo speelt de hele animatie); een andere look naar de gekozen randknoppen, of naar
    /// de hele rand als er geen gekozen is. Geeft het aantal knoppen.
    pub(super) fn apply_edge_look(&mut self, look: EdgeLook, selected: &[Pad]) -> usize {
        let mut targets: Vec<Pad> = look.drawn_slots().into_iter().map(|s| edge::all()[s]).collect();
        if targets.is_empty() {
            targets = if selected.is_empty() { edge::all().to_vec() } else { selected.to_vec() };
        }
        self.set_edge_looks(look, &targets)
    }

    /// Een randlook op precies deze knoppen zetten (met behoud van hun "wanneer").
    pub(super) fn set_edge_looks(&mut self, look: EdgeLook, targets: &[Pad]) -> usize {
        let n = targets.len();
        self.studio_undoable(|a| {
            if let Some(song) = a.game.song.as_mut() {
                for p in targets {
                    let l = keep_timing(look, song.map.edge.get(*p));
                    song.map.edge.set(*p, Some(l));
                }
            }
            a.save_map();
        });
        n
    }

    /// Een randlook bij "Mijn presets" bewaren. Een getekende uit een project gaat ook naar
    /// "Mijn tekeningen", zodat hij na herstarten blijft werken.
    pub(super) fn save_edge_preset(&mut self, name: &str, look: EdgeLook) {
        let n = name.trim().to_string();
        if n.is_empty() {
            return;
        }
        if look.anim == EdgeAnim::Drawn
            && !self.cfg.drawings.iter().any(|d| d.id == look.drawing)
            && let Some(d) = crate::lights::drawing::get(look.drawing)
        {
            self.cfg.drawings.push((*d).clone());
        }
        self.cfg.edge_presets.retain(|(m, _)| *m != n);
        self.cfg.edge_presets.push((n, look));
        self.cfg.save();
    }

    /// Presetlijst "Randlicht" in de Studio: kaartjes met de hele Launchpad, alleen de rand brandt.
    pub(super) fn edge_preset_grid(&mut self, ui: &mut egui::Ui, now: f64, search: &str) {
        let (choices, loading) = self.edge_choices(search);
        let ctx = self.studio_edge_ctx(now);
        let selected = self.editor.sel_edges.clone();
        let current: Vec<EdgeLook> = self.game.song.as_ref().map(|s| selected.iter().filter_map(|p| s.map.edge.get(*p).copied()).collect()).unwrap_or_default();
        // Gekozen pads (en geen randknoppen): een klik maakt er een randlaag van die pad van.
        let to_pad = self.editor.sel_pads.first().copied().filter(|_| selected.is_empty());
        // Breedte vooraf vastleggen: niets in deze lijst mag de browserkolom breder duwen.
        let w = ui.available_width();
        {
            let text = if let Some(p) = to_pad {
                format!("Klik = als lichtlaag op pad {} (start bij een druk op die pad). Sleep een kaartje naar een pad, in de lagenlijst of naar één randknop.", super::pad_view::pad_name(p))
            } else {
                let who = if selected.is_empty() { "de hele rand".to_string() } else { format!("{} gekozen randknop{}", selected.len(), if selected.len() == 1 { "" } else { "pen" }) };
                format!("Klik = op {who}; getekende randanimaties gaan naar alle randknoppen die ze gebruiken. Sleep een kaartje naar een pad (als lichtlaag) of naar één randknop.")
            };
            ui.add(egui::Label::new(theme::small_label(text)).wrap());
        }
        ui.add_space(6.0);
        if choices.is_empty() {
            ui.add_space(20.0);
            ui.label(theme::dim(if loading { "Randlicht uit je geïmporteerde projecten wordt gelezen…" } else { "Niets gevonden" }));
            if loading {
                ui.ctx().request_repaint_after(std::time::Duration::from_millis(200));
            }
            return;
        }
        if loading {
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(200));
        }
        let card_w = if w > 520.0 { 112.0 } else { 100.0 };
        let per_row = ((w + 8.0) / (card_w + 8.0)).floor().max(1.0) as usize;
        let card_w = ((w - 8.0 * (per_row as f32 - 1.0)) / per_row as f32).floor() - 1.0;
        let mut apply = None;
        let mut save: Option<(String, EdgeLook)> = None;
        let mut remove: Option<String> = None;
        let mut edit: Option<(String, EdgeLook)> = None;
        egui::ScrollArea::vertical().id_salt("edge_preset_scroll").auto_shrink([false, false]).show(ui, |ui| {
            for g in GROUPS {
                let list: Vec<&EdgeChoice> = choices.iter().filter(|c| c.group == g).collect();
                if list.is_empty() {
                    if g == "Uit projecten" && loading {
                        ui.label(theme::overline(g));
                        ui.label(theme::small_label("Wordt gelezen…"));
                    }
                    continue;
                }
                ui.label(theme::overline(&format!("{g} · {}", list.len())));
                ui.add_space(4.0);
                for chunk in list.chunks(per_row) {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 8.0;
                        for c in chunk {
                            let on = current.iter().any(|l| same_look(&c.look, l));
                            let r = card_frame(ui, &c.name, on, card_w, Sense::click_and_drag(), |p, rect| paint_edge_preview(p, rect, &c.look, &ctx));
                            let r = r.on_hover_text(format!("{}\n{}\nKlik = zetten · sleep naar een pad, de lagenlijst of één randknop · rechtsklik voor meer", c.name, c.look.anim.hint()));
                            if r.clicked() {
                                apply = Some(c.look);
                            }
                            r.dnd_set_drag_payload(EdgeDrag(c.look));
                            if r.dragged()
                                && let Some(pos) = ui.ctx().pointer_interact_pos()
                            {
                                // Zwevend voorbeeldje onder de muis.
                                let layer = egui::LayerId::new(egui::Order::Tooltip, egui::Id::unique("edge_drag"));
                                let painter = ui.ctx().layer_painter(layer);
                                let rect = Rect::from_center_size(pos + Vec2::new(30.0, 30.0), Vec2::splat(52.0));
                                painter.rect_filled(rect, CornerRadius::same(10), theme::PANEL());
                                paint_edge_preview(&painter, rect.shrink(5.0), &c.look, &ctx);
                            }
                            r.context_menu(|ui| {
                                if c.look.anim == EdgeAnim::Drawn && ui.button(theme::icon_text(icon::EDIT, "Bewerken in de teken-editor")).clicked() {
                                    edit = Some((c.name.clone(), c.look));
                                    ui.close();
                                }
                                if !c.mine && ui.button(theme::icon_text(icon::SAVE, "Bewaren bij Mijn presets")).clicked() {
                                    save = Some((c.name.clone(), c.look));
                                    ui.close();
                                }
                                if c.mine && ui.button(theme::icon_text(icon::DELETE, "Preset verwijderen")).clicked() {
                                    remove = Some(c.name.clone());
                                    ui.close();
                                }
                            });
                        }
                    });
                    ui.add_space(8.0);
                }
                ui.add_space(6.0);
            }
        });
        if let Some(look) = apply {
            if self.game.song.is_none() {
                self.toast_info("Open eerst een liedje");
            } else if let Some(pad) = to_pad {
                self.add_edge_layer_on_pad(&look, pad, now);
            } else {
                let n = self.apply_edge_look(look, &selected);
                self.toast_good(format!("Randlicht op {n} {}", if n == 1 { "knop" } else { "knoppen" }));
            }
        }
        if let Some((n, look)) = save {
            self.save_edge_preset(&n, look);
            self.toast_good(format!("'{n}' bewaard bij Mijn presets (randlicht)"));
        }
        if let Some(n) = remove {
            self.cfg.edge_presets.retain(|(m, _)| *m != n);
            self.cfg.save();
        }
        if let Some((name, look)) = edit {
            self.open_drawer_edges(Some((name, look.drawing)));
        }
    }

    pub(super) fn edge_inspector(&mut self, ui: &mut egui::Ui) {
        let now = self.now();
        let ctx = self.studio_edge_ctx(now);
        let sel = self.editor.sel_edges.clone();
        let recent = self.cfg.recent_colors.clone();
        let search_id = ui.make_persistent_id("edge_project_search");
        let mut search: String = ui.data_mut(|d| d.get_temp(search_id)).unwrap_or_default();
        let (all_choices, loading) = self.edge_choices("");
        let Some(song) = self.game.song.as_ref() else { return };
        let lights = &song.map.edge;
        let first = sel[0];
        let current = lights.get(first).copied();
        let mut look = current.unwrap_or_default();
        let before = look;
        let mut spill = lights.spill;
        let n_looks = lights.looks.len();
        let mut set_none = false;
        let mut apply_to: Option<Vec<Pad>> = None;
        let mut stagger = false;
        let mut clear_all = false;
        let mut drawn_pick: Option<EdgeLook> = None;
        let mut save_own: Option<String> = None;
        let mut remove_own: Option<String> = None;
        let mut draw_new = false;
        let mut edit_drawn: Option<(String, u32)> = None;

        // ---- Kop ----
        ui.horizontal(|ui| {
            let (r, _) = ui.allocate_exact_size(Vec2::splat(36.0), Sense::hover());
            let c = EdgeLook { stay: EdgeStay::Always, ..look }.color(edge::slot(first).unwrap_or(0), &ctx);
            ui.painter().rect_filled(r, CornerRadius::same(7), theme::DEVICE());
            ui.painter().rect_stroke(r.shrink(2.0), CornerRadius::same(6), Stroke::new(2.0, if current.is_some() { theme::led(c) } else { Color32::from_gray(80) }), egui::StrokeKind::Inside);
            ui.vertical(|ui| {
                if sel.len() == 1 {
                    ui.label(theme::strong(pad_view::edge_name(first)).size(16.0));
                } else {
                    ui.label(theme::strong(format!("{} randknoppen", sel.len())).size(16.0));
                }
                let sub = if current.is_some() { format!("Eigen licht · {}", look.anim.name()) } else { "Brandt zoals zijn functie".to_string() };
                ui.label(theme::small_label(sub));
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                theme::info(
                    ui,
                    "De knoppen boven en rechts en het logo kunnen hun eigen licht krijgen.\nDe knop blijft gewoon werken (pagina's, modus...), alleen het lampje doet wat jij kiest.\nKlik op het logo rechtsboven om alleen het logo te bewerken.\nCtrl+klik = meer randknoppen tegelijk.\nGetekende randanimaties (uit projecten of zelf getekend) gaan naar alle randknoppen die ze gebruiken.\nAlle randpresets staan ook in de presetlijst onder 'Randlicht'.",
                );
            });
        });
        ui.add_space(14.0);

        // ---- Presets ----
        let preset_name = all_choices
            .iter()
            .find(|c| current.as_ref().is_some_and(|l| same_look(&c.look, l)))
            .map(|c| c.name.clone())
            .unwrap_or_else(|| if current.is_some() { "eigen".to_string() } else { "geen".to_string() });
        theme::fold(ui, "edge_presets", "Presets", &preset_name, true, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = Vec2::new(6.0, 6.0);
                if theme::pill(ui, "Geen eigen licht", current.is_none()).on_hover_text("De knop brandt weer in de kleur van wat hij doet").clicked() {
                    set_none = true;
                }
            });
            // Eigen presets: bewaard in de instellingen, voor elk liedje te gebruiken.
            let id = ui.make_persistent_id("edge_own_name");
            let mut name: String = ui.data_mut(|d| d.get_temp(id)).unwrap_or_default();
            ui.add_space(8.0);
            ui.label(theme::small_label("Mijn presets"));
            ui.add_space(2.0);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = Vec2::new(6.0, 6.0);
                let own: Vec<&EdgeChoice> = all_choices.iter().filter(|c| c.group == "Mijn presets").collect();
                for c in &own {
                    let r = look_chip(ui, &c.name, &c.look, &ctx, current.as_ref().is_some_and(|l| same_look(&c.look, l))).on_hover_text(format!("{}\nRechtsklik = verwijderen", c.look.anim.hint()));
                    if r.clicked() {
                        if c.look.anim == EdgeAnim::Drawn {
                            drawn_pick = Some(c.look);
                        } else {
                            look = keep_timing(c.look, current.as_ref());
                        }
                    }
                    if r.secondary_clicked() {
                        remove_own = Some(c.name.clone());
                    }
                }
                if own.is_empty() {
                    ui.label(theme::small_label("Nog geen. Maak een look en bewaar hem hieronder."));
                }
            });
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.add(egui::TextEdit::singleline(&mut name).hint_text("Naam van deze look").desired_width(150.0));
                let ok = !name.trim().is_empty() && current.is_some();
                if ui.add_enabled(ok, egui::Button::new(format!("{}  Bewaren", icon::SAVE))).on_hover_text("De look van deze knop bewaren als eigen preset").clicked() {
                    save_own = Some(name.trim().to_string());
                    name.clear();
                }
            });
            ui.data_mut(|d| d.insert_temp(id, name));

            // Zelf getekende randanimaties.
            ui.add_space(8.0);
            ui.label(theme::small_label("Mijn tekeningen"));
            ui.add_space(2.0);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = Vec2::new(6.0, 6.0);
                for c in all_choices.iter().filter(|c| c.group == "Mijn tekeningen") {
                    let r = look_chip(ui, &c.name, &c.look, &ctx, current.as_ref().is_some_and(|l| same_look(&c.look, l))).on_hover_text("Getekende randanimatie · rechtsklik = bewerken");
                    if r.clicked() {
                        drawn_pick = Some(c.look);
                    }
                    if r.secondary_clicked() {
                        edit_drawn = Some((c.name.clone(), c.look.drawing));
                    }
                }
                if theme::button(ui, icon::EDIT, "Randanimatie tekenen").on_hover_text("Zelf een animatie tekenen voor de bovenrij, de rechterkolom en het logo").clicked() {
                    draw_new = true;
                }
            });

            for group in edge::PRESET_GROUPS {
                ui.add_space(8.0);
                ui.label(theme::small_label(group));
                ui.add_space(2.0);
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(6.0, 6.0);
                    for c in all_choices.iter().filter(|c| c.group == group) {
                        if look_chip(ui, &c.name, &c.look, &ctx, current.as_ref().is_some_and(|l| same_look(&c.look, l))).on_hover_text(c.look.anim.hint()).clicked() {
                            look = keep_timing(c.look, current.as_ref());
                        }
                    }
                });
            }

            // Randlicht uit de geïmporteerde projecten.
            ui.add_space(8.0);
            let projects: Vec<&EdgeChoice> = all_choices.iter().filter(|c| c.group == "Uit projecten").collect();
            ui.label(theme::small_label(if loading { "Uit projecten (wordt gelezen…)".to_string() } else { format!("Uit projecten · {}", projects.len()) }));
            ui.add_space(2.0);
            if loading {
                ui.ctx().request_repaint_after(std::time::Duration::from_millis(200));
            } else if projects.is_empty() {
                ui.label(theme::small_label("Geen randlicht in je geïmporteerde projecten."));
            } else {
                ui.add(egui::TextEdit::singleline(&mut search).hint_text("Zoeken op project of clip").desired_width(ui.available_width().min(260.0)));
                ui.add_space(4.0);
                let q = search.trim().to_lowercase();
                egui::ScrollArea::vertical().id_salt("edge_projects").max_height(240.0).show(ui, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = Vec2::new(6.0, 6.0);
                        for c in projects.iter().filter(|c| q.is_empty() || c.name.to_lowercase().contains(&q)) {
                            let r = look_chip(ui, &c.name, &c.look, &ctx, current.as_ref().is_some_and(|l| same_look(&c.look, l)))
                                .on_hover_text("Randlicht uit een project · klik = op alle randknoppen die het gebruikt · rechtsklik = bewerken");
                            if r.clicked() {
                                drawn_pick = Some(c.look);
                            }
                            if r.secondary_clicked() {
                                edit_drawn = Some((c.name.clone(), c.look.drawing));
                            }
                        }
                    });
                });
            }
        });
        ui.data_mut(|d| d.insert_temp(search_id, search));
        ui.add_space(8.0);

        // ---- Animatie ----
        theme::fold(ui, "edge_anim", "Animatie", look.anim.name(), true, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = Vec2::new(6.0, 6.0);
                for a in EdgeAnim::ALL {
                    if theme::pill(ui, a.name(), current.is_some() && look.anim == a).on_hover_text(a.hint()).clicked() {
                        look.anim = a;
                    }
                }
            });
            ui.add_space(4.0);
            ui.label(theme::small_label(look.anim.hint()));
            if look.anim == EdgeAnim::Drawn && ui.button(theme::icon_text(icon::EDIT, "Deze randanimatie bewerken")).clicked() {
                edit_drawn = Some((crate::lights::drawing::get(look.drawing).map(|d| d.name.clone()).unwrap_or_else(|| "Randanimatie".into()), look.drawing));
            }
        });
        ui.add_space(8.0);

        // ---- Kleuren ----
        if look.anim.uses_colors() {
            let summary = format!("{} kleur{}", look.stops.n.max(1), if look.stops.n > 1 { "en" } else { "" });
            theme::fold(ui, "edge_colors", "Kleuren", &summary, true, |ui| {
                color_list_editor(ui, &mut look.stops, &mut look.hard, &recent);
            });
            ui.add_space(8.0);
        } else if look.anim == EdgeAnim::Drawn {
            let mode = if look.recolor {
                2
            } else if look.tint.is_some() {
                1
            } else {
                0
            };
            let summary = ["zoals getekend", "eigen kleur", "kleurenlijst"][mode];
            theme::fold(ui, "edge_tint", "Kleuren", summary, true, |ui| {
                if let Some(m) = theme::segmented(
                    ui,
                    &["Origineel", "Eigen kleur", "Kleurenlijst"],
                    mode,
                    &[
                        "De kleuren zoals getekend (of uit het project)",
                        "Eén kleur voor alle knoppen; de getekende helderheid blijft",
                        "Een verloop of regenboog rond de rand; de getekende helderheid blijft",
                    ],
                ) {
                    look.recolor = m == 2;
                    look.tint = (m == 1).then(|| look.tint.unwrap_or(crate::device::Rgb::WHITE));
                    if m == 2 && look.stops.n < 2 {
                        let rgb = crate::device::Rgb::new;
                        look.stops = crate::lights::fx::Stops::from_slice(&[rgb(255, 0, 60), rgb(255, 200, 0), rgb(0, 255, 120), rgb(0, 140, 255), rgb(170, 0, 255)]);
                    }
                }
                if let Some(mut c) = look.tint.filter(|_| !look.recolor) {
                    super::editor::color_row(ui, &mut c, &recent);
                    look.tint = Some(c);
                }
                if look.recolor {
                    color_list_editor(ui, &mut look.stops, &mut look.hard, &recent);
                }
            });
            ui.add_space(8.0);
        }

        // ---- Wanneer ----
        let when = match look.stay {
            EdgeStay::Always => "altijd".to_string(),
            EdgeStay::Seconds => format!("{} s na een druk", super::editor::fmt_num(look.stay_secs)),
            EdgeStay::UntilNext => "tot de volgende pad".to_string(),
        };
        theme::fold(ui, "edge_when", "Wanneer en hoe lang", &when, true, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = Vec2::new(6.0, 6.0);
                for s in EdgeStay::ALL {
                    if theme::pill(ui, s.name(), look.stay == s).on_hover_text(s.hint()).clicked() {
                        look.stay = s;
                    }
                }
            });
            ui.add_space(4.0);
            ui.label(theme::small_label(look.stay.hint()));
            if look.stay == EdgeStay::Seconds {
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(5.0, 5.0);
                    for s in [0.5, 1.0, 2.0, 4.0, 8.0, 16.0] {
                        if theme::pill(ui, &format!("{} s", super::editor::fmt_num(s)), (look.stay_secs - s).abs() < 0.01).clicked() {
                            look.stay_secs = s;
                        }
                    }
                });
                theme::row(ui, "Blijven", |ui| {
                    theme::number(ui, &mut look.stay_secs, 0.1..=edge::MAX_STAY, 2, " s");
                });
            }
            if look.stay != EdgeStay::Always {
                // Uitfaden: het licht verdwijnt rustig in plaats van in één keer.
                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(5.0, 5.0);
                    for (s, name) in [(0.0, "Meteen uit"), (0.25, "Snel"), (0.75, "Rustig"), (2.0, "Langzaam")] {
                        if theme::pill(ui, name, (look.fade_out - s).abs() < 0.01)
                            .on_hover_text(if s == 0.0 { "Geen uitfade".to_string() } else { format!("{} s uitfaden", super::editor::fmt_num(s)) })
                            .clicked()
                        {
                            look.fade_out = s;
                        }
                    }
                });
                theme::row(ui, "Uitfaden", |ui| {
                    theme::number(ui, &mut look.fade_out, 0.0..=edge::MAX_FADE, 2, " s");
                });
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    ui.label(theme::small_label("Startpads"));
                    theme::info(
                        ui,
                        "Klik pads aan die dit randlicht starten (op elke pagina). Niets gekozen = elke pad.\nBij 'Tot de volgende pad' gaat het uit zodra je een pad indrukt die geen startpad is.",
                    );
                });
                trigger_grid(ui, &mut look.trigger);
                ui.horizontal(|ui| {
                    if theme::pill(ui, "Elke pad", look.trigger == 0).clicked() {
                        look.trigger = 0;
                    }
                    let n = look.trigger.count_ones();
                    if n > 0 {
                        ui.label(theme::small_label(format!("{n} startpad{}", if n == 1 { "" } else { "s" })));
                    }
                });
                ui.label(theme::small_label("Klik in de Studio op een startpad om het te proberen."));
            }
        });
        ui.add_space(8.0);

        // ---- Tempo en helderheid ----
        let summary = format!("{}× · {} %", super::editor::fmt_num(look.speed), (look.brightness * 100.0).round());
        theme::fold(ui, "edge_timing", "Tempo en helderheid", &summary, true, |ui| {
            theme::row(ui, "Snelheid", |ui| {
                theme::number(ui, &mut look.speed, 0.1..=8.0, 2, "×");
            });
            let mut b = look.brightness * 100.0;
            theme::row(ui, "Helderheid", |ui| {
                if theme::number(ui, &mut b, 0.0..=100.0, 0, " %") {
                    look.brightness = b / 100.0;
                }
            });
            if look.anim.uses_low() {
                let mut l = look.low * 100.0;
                theme::row(ui, "Zwakste stand", |ui| {
                    if theme::number(ui, &mut l, 0.0..=100.0, 0, " %") {
                        look.low = l / 100.0;
                    }
                });
            }
            theme::row(ui, "Verschuiven", |ui| {
                theme::number(ui, &mut look.offset, 0.0..=1.0, 2, " tel");
            });
            ui.label(theme::small_label("Snelheid 1 = op de tel van het liedje, 2 = twee keer zo snel. Waardes met komma of punt."));
        });
        ui.add_space(8.0);

        // ---- Op meer knoppen ----
        theme::fold(ui, "edge_more", "Op meer knoppen", "", false, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = Vec2::new(6.0, 6.0);
                if theme::button(ui, icon::GRID, "Hele bovenrij").clicked() {
                    apply_to = Some((0..8).map(Pad::top).collect());
                }
                if theme::button(ui, icon::GRID, "Hele rechterkolom").clicked() {
                    apply_to = Some((0..8).map(Pad::right).collect());
                }
                if theme::button(ui, icon::GRID, "Alle randknoppen en logo").clicked() {
                    apply_to = Some(edge::all().to_vec());
                }
                if theme::button(ui, icon::GRID, "Ook het logo").on_hover_text("Het Novation-logo rechtsboven dezelfde look geven").clicked() {
                    apply_to = Some(vec![edge::LOGO]);
                }
            });
            ui.add_space(4.0);
            if theme::button(ui, icon::SYNC, "Na elkaar laten komen").on_hover_text("Geeft de gekozen knoppen elk een andere verschuiving, zodat het licht rondloopt").clicked() {
                stagger = true;
            }
        });
        ui.add_space(8.0);

        // ---- Hele rand ----
        theme::fold(ui, "edge_all", "Hele rand", &format!("{n_looks} met eigen licht"), false, |ui| {
            switch(ui, "Effecten lopen door over de rand", "Lichteffecten van de pads gaan verder over de knoppen boven en rechts en het logo.", &mut spill);
            ui.add_space(4.0);
            ui.add_enabled_ui(n_looks > 0, |ui| {
                if theme::button(ui, icon::DELETE, "Al het randlicht weghalen").clicked() {
                    clear_all = true;
                }
            });
        });

        // ---- Eigen presets en tekeningen ----
        if let Some(n) = save_own {
            self.save_edge_preset(&n, look);
        }
        if let Some(n) = remove_own {
            self.cfg.edge_presets.retain(|(m, _)| *m != n);
            self.cfg.save();
        }
        if let Some(l) = drawn_pick {
            self.apply_edge_look(l, &sel);
        }
        if draw_new {
            self.open_drawer_edges(None);
        }
        if let Some(e) = edit_drawn {
            self.open_drawer_edges(Some(e));
        }

        // ---- Toepassen ----
        let Some(song) = self.game.song.as_mut() else { return };
        let lights = &mut song.map.edge;
        let mut changed = false;
        if set_none {
            for p in &sel {
                lights.set(*p, None);
            }
            changed = true;
        } else if drawn_pick.is_none() && (look != before || (current.is_none() && look != EdgeLook::default())) {
            for p in &sel {
                lights.set(*p, Some(look));
            }
            changed = true;
        }
        if let Some(pads) = apply_to {
            for p in pads {
                lights.set(p, Some(look));
            }
            changed = true;
        }
        if stagger {
            let n = sel.len().max(1) as f32;
            for (i, p) in sel.iter().enumerate() {
                let mut l = lights.get(*p).copied().unwrap_or(look);
                l.offset = i as f32 / n;
                lights.set(*p, Some(l));
            }
            changed = true;
        }
        if spill != lights.spill {
            lights.spill = spill;
            changed = true;
        }
        if clear_all {
            lights.looks.clear();
            changed = true;
        }
        if changed {
            self.save_map();
        }
    }
}
