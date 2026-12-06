//! Studio: randlicht voor de knoppen boven en rechts en het logo.
//!
//! Klik in de Studio op een randknop (Ctrl+klik voor meer) en geef hem een eigen look: een preset,
//! een animatie, een kleurenlijst, tempo en helderheid. De knop blijft gewoon zijn functie doen.

use super::App;
use super::designer::{color_list_editor, switch};
use super::pad_view;
use super::theme::{self, icon};
use crate::device::Pad;
use crate::lights::edge::{self, EdgeAnim, EdgeCtx, EdgeLook};
use eframe::egui::{self, Color32, CornerRadius, RichText, Sense, Stroke, Vec2};

/// Knop met een klein, levend lichtje van de look ervoor.
fn look_chip(ui: &mut egui::Ui, name: &str, look: &EdgeLook, slot: usize, ctx: &EdgeCtx, on: bool) -> egui::Response {
    // Ruimte links in de tekst voor het lichtje.
    let label = format!("     {name}");
    let txt = if on { RichText::new(label).color(theme::ON_ACCENT).family(theme::semibold()) } else { RichText::new(label).color(theme::TEXT()) };
    let resp =
        ui.add(egui::Button::new(txt).fill(if on { theme::ACCENT() } else { theme::PRESSED() }).stroke(Stroke::NONE).corner_radius(CornerRadius::same(theme::PILL)).min_size(Vec2::new(0.0, 32.0)));
    let c = look.color(slot, ctx);
    let dot = egui::pos2(resp.rect.left() + 17.0, resp.rect.center().y);
    ui.painter().circle_filled(dot, 5.0, Color32::from_rgb(20, 20, 24));
    if !c.is_off() {
        ui.painter().circle_filled(dot, 4.0, theme::led(c));
    }
    resp
}

impl App {
    pub(super) fn edge_inspector(&mut self, ui: &mut egui::Ui) {
        let now = self.now();
        let level = self.game.audio.as_ref().map(|a| a.level()).unwrap_or(0.0);
        let mut ctx = self.game.edge_ctx(now, level);
        ctx.presses = self.editor.edge_presses;
        let sel = self.editor.sel_edges.clone();
        let recent = self.cfg.recent_colors.clone();
        let Some(song) = self.game.song.as_mut() else { return };
        let lights = &mut song.map.edge;
        let first = sel[0];
        let slot = edge::slot(first).unwrap_or(0);
        let current = lights.get(first).copied();
        let mut look = current.unwrap_or_default();
        let before = look;
        let mut set_none = false;
        let mut apply_to: Option<Vec<Pad>> = None;
        let mut stagger = false;
        let mut spill = lights.spill;
        let mut clear_all = false;

        // ---- Kop ----
        ui.horizontal(|ui| {
            let (r, _) = ui.allocate_exact_size(Vec2::splat(36.0), Sense::hover());
            let c = look.color(slot, &ctx);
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
                    "De knoppen boven en rechts en het logo kunnen hun eigen licht krijgen.\nDe knop blijft gewoon werken (pagina's, modus...), alleen het lampje doet wat jij kiest.\nKlik op het logo rechtsboven om alleen het logo te bewerken.\nCtrl+klik = meer randknoppen tegelijk.\nLichtclips uit projecten met randlicht laten de randknoppen en het logo vanzelf meedoen.",
                );
            });
        });
        ui.add_space(14.0);

        // ---- Presets ----
        let presets = edge::presets();
        let own = &mut self.cfg.edge_presets;
        let preset_name = presets
            .iter()
            .map(|(n, p)| (n.to_string(), *p))
            .chain(own.iter().cloned())
            .find(|(_, p)| current == Some(*p))
            .map(|(n, _)| n)
            .unwrap_or_else(|| if current.is_some() { "eigen".to_string() } else { "geen".to_string() });
        let mut own_changed = false;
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
                let mut remove = None;
                for (i, (n, p)) in own.iter().enumerate() {
                    let r = look_chip(ui, n, p, slot, &ctx, current == Some(*p)).on_hover_text(format!("{}\nRechtsklik = verwijderen", p.anim.hint()));
                    if r.clicked() {
                        look = *p;
                    }
                    if r.secondary_clicked() {
                        remove = Some(i);
                    }
                }
                if let Some(i) = remove {
                    own.remove(i);
                    own_changed = true;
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
                    let n = name.trim().to_string();
                    own.retain(|(m, _)| *m != n);
                    own.push((n, look));
                    own_changed = true;
                    name.clear();
                }
            });
            ui.data_mut(|d| d.insert_temp(id, name));
            for group in edge::PRESET_GROUPS {
                ui.add_space(8.0);
                ui.label(theme::small_label(group));
                ui.add_space(2.0);
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(6.0, 6.0);
                    for (name, p) in presets.iter().filter(|(_, p)| edge::preset_group(p.anim) == group) {
                        if look_chip(ui, name, p, slot, &ctx, current == Some(*p)).on_hover_text(p.anim.hint()).clicked() {
                            look = *p;
                        }
                    }
                });
            }
        });
        if own_changed {
            self.cfg.save();
        }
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
        });
        ui.add_space(8.0);

        // ---- Kleuren ----
        if look.anim.uses_colors() {
            let summary = format!("{} kleur{}", look.stops.n.max(1), if look.stops.n > 1 { "en" } else { "" });
            theme::fold(ui, "edge_colors", "Kleuren", &summary, true, |ui| {
                color_list_editor(ui, &mut look.stops, &mut look.hard, &recent);
            });
            ui.add_space(8.0);
        }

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
        let n_looks = lights.looks.len();
        theme::fold(ui, "edge_all", "Hele rand", &format!("{n_looks} met eigen licht"), false, |ui| {
            switch(ui, "Effecten lopen door over de rand", "Lichteffecten van de pads gaan verder over de knoppen boven en rechts en het logo.", &mut spill);
            ui.add_space(4.0);
            ui.add_enabled_ui(n_looks > 0, |ui| {
                if theme::button(ui, icon::DELETE, "Al het randlicht weghalen").clicked() {
                    clear_all = true;
                }
            });
        });

        // ---- Toepassen ----
        let mut changed = false;
        if set_none {
            for p in &sel {
                lights.set(*p, None);
            }
            changed = true;
        } else if look != before || (current.is_none() && look != EdgeLook::default()) {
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
