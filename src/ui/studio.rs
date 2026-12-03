//! Studio, deel 2: live opnemen op de Launchpad, de drumkit inrichten en ongedaan maken.

use super::App;
use super::pad_view::{self, PadOptions};
use super::theme::{self, icon};
use crate::analysis::stems::DrumKind;
use crate::device::{Frame, Pad, Rgb};
use crate::game::record::{RecQuantize, Recording};
use crate::lights::presets::{self, Category};
use crate::song::kit::{KitSource, Zone};
use crate::song::map;
use crate::util::fmt_time;
use eframe::egui::{self, Align2, Color32, CornerRadius, FontId, Pos2, Rect, RichText, Sense, Stroke, Vec2};

/// Kleur voor een pad die tijdens het opnemen nieuw is.
fn rec_color(pad: Pad) -> Rgb {
    let (c, r) = pad.grid_pos().unwrap_or((0, 0));
    Rgb::hsv(((c as f32 * 0.125 + r as f32 * 0.37) % 1.0).abs(), 0.85, 1.0)
}

impl App {
    // =====================================================================
    // Ongedaan maken
    // =====================================================================

    pub(super) fn studio_undo(&mut self) {
        let Some(prev) = self.editor.undo.pop() else { return };
        if let Some(s) = &mut self.game.song {
            let cur = std::mem::replace(&mut s.map, prev);
            self.editor.redo.push(cur);
            map::save(&s.key, &s.map);
        }
        self.editor.changing = false;
        self.game.reset();
        self.toast_info("Ongedaan gemaakt");
    }

    pub(super) fn studio_redo(&mut self) {
        let Some(next) = self.editor.redo.pop() else { return };
        if let Some(s) = &mut self.game.song {
            let cur = std::mem::replace(&mut s.map, next);
            self.editor.undo.push(cur);
            map::save(&s.key, &s.map);
        }
        self.editor.changing = false;
        self.game.reset();
        self.toast_info("Opnieuw gedaan");
    }

    // =====================================================================
    // Opnemen
    // =====================================================================

    fn start_recording(&mut self, now: f64) {
        let Some(s) = &self.game.song else { return };
        let section = if self.editor.rec_blank { None } else { self.editor.rec_section };
        let from = section.and_then(|i| s.analysis.sections.get(i)).and_then(|sec| s.analysis.bars.get(sec.start_bar)).copied().unwrap_or(0.0);
        let count_in = if self.cfg.rec_count_in { s.analysis.beat_period() * 4.0 } else { 0.0 };
        self.game.stop();
        self.editor.rec = Some(Recording::new(from, now, count_in));
        self.editor.rec_last_beat = None;
        self.editor.rec_page = 0;
        self.editor.fx_engine.clear();
    }

    /// Songtijd van de opname (negatief tijdens het aftellen).
    fn rec_time(&self, now: f64) -> Option<f64> {
        let r = self.editor.rec.as_ref()?;
        Some(r.from + (now - r.play_at))
    }

    pub(super) fn stop_recording(&mut self, now: f64) {
        let t = self.rec_time(now);
        let Some(rec) = self.editor.rec.take() else { return };
        if let Some(a) = &self.game.audio {
            a.stop_all();
        }
        let n = rec.presses.len();
        if !rec.started || n == 0 {
            self.toast_info("Geen drukken opgenomen");
            return;
        }
        if self.editor.rec_blank {
            // Lege Launchpad: de opname wordt een nieuwe versie.
            let built = self.game.song.as_ref().and_then(|s| {
                let end = t.unwrap_or(s.analysis.duration).min(s.analysis.duration);
                crate::song::SongMap::from_recording(&s.analysis, self.cfg.difficulty, &rec.presses, end)
            });
            if let Some(m) = built {
                self.editor.rec_blank = false;
                let name = self.versions.next_name();
                self.versions.add(name.clone(), m.clone());
                self.apply_map(m);
                self.save_versions();
                self.game.reset();
                self.toast_good(format!("Nieuwe versie '{name}' · {n} drukken"));
            }
            return;
        }
        let ok = match &mut self.game.song {
            Some(s) => {
                let end = t.unwrap_or(s.analysis.duration).min(s.analysis.duration);
                s.map.apply_recording(&rec.presses, end, &s.analysis)
            }
            None => false,
        };
        if ok {
            self.save_map();
            self.game.reset();
            self.toast_good(format!("Opname toegepast · {n} drukken"));
        }
    }

    fn update_recording(&mut self, now: f64) {
        let Some(s) = &self.game.song else { return };
        let dur = s.analysis.duration;
        let beat = s.analysis.beat_period().max(0.1);
        let Some(rec) = &mut self.editor.rec else { return };
        // Aftellen met tikken, daarna het liedje starten.
        if !rec.started {
            let bi = ((now - rec.play_at) / beat).floor() as i64;
            if bi < 0 && self.editor.rec_last_beat != Some(bi) {
                self.editor.rec_last_beat = Some(bi);
                if let Some(a) = &self.game.audio {
                    a.click(bi == -4);
                }
            }
            if now >= rec.play_at {
                rec.started = true;
                if let Some(a) = &self.game.audio {
                    a.play_seconds(rec.from, dur, true);
                }
            }
        }
        if rec.started && rec.from + (now - rec.play_at) >= dur - 0.05 {
            self.stop_recording(now);
        }
    }

    fn rec_press(&mut self, pad: Pad, now: f64) {
        if let Some(i) = pad.right_index() {
            self.editor.rec_page = i.min(map::MAX_PAGES - 1);
            return;
        }
        let blank = self.editor.rec_blank;
        let kit_hit = self.game.song.as_ref().filter(|_| !blank).and_then(|s| {
            let k = s.map.kit_pad_at(pad)?;
            Some((k, s.map.kit.as_ref()?.pads.get(k)?.lights.clone()))
        });
        if let Some((k, layers)) = kit_hit {
            // Drums klinken mee maar worden niet opgenomen.
            self.game.play_kit_sound(k, 0.9);
            self.editor.fx_engine.trigger_layers(&layers, pad, now, 1.0);
            return;
        }
        let Some(s) = &self.game.song else { return };
        if (!blank && s.map.in_kit_zone(pad)) || !pad.is_grid() {
            return;
        }
        let Some(t) = self.rec_time(now) else { return };
        let page = self.editor.rec_page;
        let existing = if blank { None } else { s.map.group_at(page, pad).map(|g| s.map.groups[g].color) };
        let color = existing.unwrap_or_else(|| rec_color(pad));
        let q = self.cfg.rec_quantize;
        let started = self.editor.rec.as_ref().is_some_and(|r| r.started);
        if started && let Some(rec) = &mut self.editor.rec {
            rec.press(&s.analysis, t, page, pad, q);
        }
        let fx = crate::lights::LightFx::new(crate::lights::Shape::Ripple, color);
        self.editor.fx_engine.trigger(&fx, pad, now, 1.0);
    }

    pub(super) fn record_view(&mut self, ui: &mut egui::Ui, now: f64) {
        self.update_recording(now);
        let events = std::mem::take(&mut self.studio_events);
        let recording = self.editor.rec.is_some();
        for ev in events.into_iter().filter(|e| e.pressed) {
            if recording {
                self.rec_press(ev.pad, now);
            }
        }
        let avail = ui.available_size();
        let grid = (avail.y - 150.0).min(avail.x * 0.5).clamp(240.0, 560.0);
        // ---- Kop: instellingen en knop ----
        let mut toggle = false;
        let mut cancel_blank = false;
        let blank = self.editor.rec_blank;
        theme::card(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal_wrapped(|ui| {
                let rec = self.editor.rec.is_some();
                if theme::record_button(ui, if rec { "Stop" } else { "Opnemen" }, rec, now).clicked() {
                    toggle = true;
                }
                ui.add_space(12.0);
                if blank {
                    theme::chip(ui, theme::ACCENT(), "Nieuwe versie · lege Launchpad");
                    ui.add_space(8.0);
                }
                ui.add_enabled_ui(!rec, |ui| {
                    if !blank {
                    ui.label(theme::overline("Vanaf"));
                    let secs: Vec<(Option<usize>, String)> = match &self.game.song {
                        Some(s) => std::iter::once((None, "Begin".to_string()))
                            .chain(s.analysis.sections.iter().enumerate().map(|(i, sec)| (Some(i), format!("{} · {}", sec.name, fmt_time(s.analysis.bars.get(sec.start_bar).copied().unwrap_or(0.0))))))
                            .collect(),
                        None => Vec::new(),
                    };
                    let cur = secs.iter().find(|(i, _)| *i == self.editor.rec_section).map(|(_, n)| n.clone()).unwrap_or_else(|| "Begin".into());
                    egui::ComboBox::from_id_salt("rec_from").width(170.0).selected_text(cur).show_ui(ui, |ui| {
                        for (i, name) in &secs {
                            ui.selectable_value(&mut self.editor.rec_section, *i, name);
                        }
                    });
                    ui.add_space(8.0);
                    }
                    ui.label(theme::overline("Op de tel"));
                    let names: Vec<&str> = RecQuantize::ALL.iter().map(|q| q.name()).collect();
                    let cur = RecQuantize::ALL.iter().position(|q| *q == self.cfg.rec_quantize).unwrap_or(0);
                    if let Some(i) = theme::segmented(ui, &names, cur, &["Precies wanneer je drukt", "Op de dichtstbijzijnde halve tel", "Op de dichtstbijzijnde tel"]) {
                        self.cfg.rec_quantize = RecQuantize::ALL[i];
                    }
                    ui.add_space(8.0);
                    if theme::pill(ui, "Aftellen", self.cfg.rec_count_in).on_hover_text("Eén maat tikken voordat het liedje begint").clicked() {
                        self.cfg.rec_count_in = !self.cfg.rec_count_in;
                    }
                    theme::info(ui, "Druk op de pad waar het liedje vanaf dat moment moet klinken: elke druk is een knip.\nRechterknoppen = pagina · Esc = stoppen · Ctrl+Z = ongedaan");
                });
                if blank && !rec {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if theme::button(ui, icon::CLOSE, "Annuleren").clicked() {
                            cancel_blank = true;
                        }
                    });
                }
            });
        });
        if cancel_blank {
            self.editor.rec_blank = false;
        }
        if toggle {
            if self.editor.rec.is_some() {
                self.stop_recording(now);
            } else {
                self.start_recording(now);
            }
        }
        ui.add_space(12.0);
        // ---- Raster ----
        let Some(s) = &self.game.song else { return };
        let page = self.editor.rec_page;
        let mut frame = Frame::default();
        let rec_pads: Vec<(u8, Pad)> = self.editor.rec.as_ref().map(|r| r.presses.iter().map(|p| (p.1, p.2)).collect()).unwrap_or_default();
        // Bestaande indeling zwak (niet bij een lege Launchpad), opgenomen pads helderder.
        if !blank {
            for (_, g) in s.map.groups_on_page(page) {
                frame.set(g.pad, g.color.scale(if self.editor.rec.is_some() { 0.08 } else { 0.25 }));
            }
        }
        for (pg, pad) in &rec_pads {
            if *pg == page {
                let existing = if blank { None } else { s.map.group_at(page, *pad).map(|g| s.map.groups[g].color) };
                frame.set(*pad, existing.unwrap_or_else(|| rec_color(*pad)).scale(0.45));
            }
        }
        if !blank && let Some(kit) = &s.map.kit {
            for kp in &kit.pads {
                frame.set(kp.pad, kp.color.scale(0.3));
            }
        }
        self.editor.fx_engine.render(&mut frame, now, None);
        let used_pages = if blank { rec_pads.iter().map(|p| p.0 + 1).max().unwrap_or(1) } else { s.map.pages };
        for p in 0..8u8 {
            frame.set(Pad::right(p), if p == page { Rgb::new(255, 40, 70).scale(0.8) } else if p < used_pages { Rgb::new(40, 40, 48) } else { Rgb::new(14, 14, 18) });
        }
        // Tijdens het aftellen knippert de logo-rij niet; tel zichtbaar op het scherm.
        let labels: [String; 8] = std::array::from_fn(|i| format!("{}", i + 1));
        let label_refs: [&str; 8] = std::array::from_fn(|i| labels[i].as_str());
        let opts = PadOptions { right_labels: Some(label_refs), ..Default::default() };
        let t = self.rec_time(now);
        let dur = s.analysis.duration;
        let presses: Vec<f64> = self.editor.rec.as_ref().map(|r| r.presses.iter().map(|p| p.0).collect()).unwrap_or_default();
        let started = self.editor.rec.as_ref().is_some_and(|r| r.started);
        let section_name = t.and_then(|tt| s.analysis.section_at_bar(s.analysis.bar_at(tt.max(0.0)))).and_then(|i| s.analysis.sections.get(i)).map(|x| x.name.clone()).unwrap_or_default();
        let beat = s.analysis.beat_period();
        let bands: Vec<(f64, f64, Color32)> = s
            .analysis
            .sections
            .iter()
            .map(|sec| {
                let a = s.analysis.bars.get(sec.start_bar).copied().unwrap_or(0.0);
                let b = s.analysis.bar_end(sec.end_bar.saturating_sub(1));
                (a, b, theme::led(s.map.label_colors.get(sec.label).copied().unwrap_or_default()))
            })
            .collect();
        ui.horizontal_top(|ui| {
            let r = pad_view::launchpad(ui, &frame, grid, &mut self.editor.rec_pad_state, &opts);
            self.studio_frame = Some(frame.clone());
            if self.editor.rec.is_some() {
                for p in r.pressed {
                    self.rec_press(p, now);
                }
            }
            ui.add_space(20.0);
            ui.vertical(|ui| {
                ui.set_width(ui.available_width());
                theme::card(ui, |ui| {
                    ui.set_width(ui.available_width());
                    match (t, started) {
                        (Some(tt), false) => {
                            let left = ((-(tt - self.editor.rec.as_ref().map(|r| r.from).unwrap_or(0.0))) / beat).ceil().max(1.0);
                            ui.label(RichText::new(format!("{left:.0}")).size(64.0).family(theme::semibold()).color(theme::REC));
                            ui.label(theme::dim("Aftellen…"));
                        }
                        (Some(tt), true) => {
                            ui.horizontal(|ui| {
                                let (rr, _) = ui.allocate_exact_size(Vec2::splat(14.0), Sense::hover());
                                let a = 0.5 + 0.5 * ((now * 4.0).sin() as f32).abs();
                                ui.painter().circle_filled(rr.center(), 6.0, theme::REC.gamma_multiply(a));
                                ui.label(RichText::new("OPNAME").family(theme::semibold()).color(theme::REC));
                            });
                            ui.label(RichText::new(fmt_time(tt.max(0.0))).size(40.0).family(theme::semibold()).color(theme::TEXT()));
                            ui.label(theme::dim(format!("{section_name} · pagina {} · {} drukken", page + 1, presses.len())));
                        }
                        _ => {
                            ui.label(theme::strong(if blank { "Lege Launchpad" } else { "Klaar" }).size(16.0));
                            ui.label(theme::small_label(if blank { "Vanaf het begin · wordt een nieuwe versie" } else { "Over je huidige indeling heen" }));
                        }
                    }
                });
                ui.add_space(12.0);
                // Tijdlijn met de drukken.
                let w = ui.available_width();
                let (rect, _) = ui.allocate_exact_size(Vec2::new(w, 54.0), Sense::hover());
                let p = ui.painter();
                p.rect_filled(rect, CornerRadius::same(theme::CARD_RADIUS), theme::RAISED());
                let inner = rect.shrink2(Vec2::new(12.0, 12.0));
                for &(a, b, c) in &bands {
                    let x0 = inner.left() + (a / dur) as f32 * inner.width();
                    let x1 = inner.left() + (b / dur) as f32 * inner.width();
                    p.rect_filled(Rect::from_min_max(Pos2::new(x0, inner.bottom() - 3.0), Pos2::new(x1 - 1.0, inner.bottom())), 1.0, c.gamma_multiply(0.7));
                }
                for pt in &presses {
                    let x = inner.left() + (*pt / dur) as f32 * inner.width();
                    p.line_segment([Pos2::new(x, inner.top()), Pos2::new(x, inner.bottom() - 6.0)], Stroke::new(1.5, theme::REC));
                }
                if let Some(tt) = t {
                    let x = inner.left() + (tt.clamp(0.0, dur) / dur) as f32 * inner.width();
                    p.line_segment([Pos2::new(x, rect.top() + 4.0), Pos2::new(x, rect.bottom() - 4.0)], Stroke::new(2.0, theme::TEXT()));
                }
                p.text(rect.right_top() + Vec2::new(-12.0, 10.0), Align2::RIGHT_TOP, fmt_time(dur), FontId::proportional(10.5), theme::FAINT());
            });
        });
    }

    // =====================================================================
    // Drums
    // =====================================================================

    pub(super) fn drums_view(&mut self, ui: &mut egui::Ui, now: f64) {
        let events = std::mem::take(&mut self.studio_events);
        if self.kit_job.is_some() {
            self.studio_frame = None;
            ui.add_space(ui.available_height() * 0.3);
            ui.vertical_centered(|ui| {
                ui.add(egui::Spinner::new().size(24.0).color(theme::ACCENT()));
                ui.add_space(10.0);
                ui.label(theme::strong("Drums worden gescheiden van de melodie…"));
            });
            return;
        }
        let has_kit = self.game.song.as_ref().is_some_and(|s| s.map.kit.is_some());
        if !has_kit {
            self.studio_frame = None;
            theme::card(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.label(theme::strong(theme::icon_text(icon::DRUM, "Drums apart spelen")).size(17.0));
                    theme::info(ui, "De drums gaan uit het liedje naar een eigen zone; de andere pads spelen de melodie zonder drums.");
                });
                ui.add_space(12.0);
                ui.label(theme::overline("Zone"));
                ui.add_space(2.0);
                let names: Vec<&str> = Zone::ALL.iter().map(|z| z.name()).collect();
                let cur = Zone::ALL.iter().position(|z| *z == self.cfg.kit_zone).unwrap_or(0);
                if let Some(i) = theme::segmented(ui, &names, cur, &[]) {
                    self.cfg.kit_zone = Zone::ALL[i];
                }
                ui.add_space(12.0);
                if theme::primary_button(ui, icon::DRUM, "Drumkit maken").clicked() {
                    let z = self.cfg.kit_zone;
                    self.make_kit(z);
                }
            });
            return;
        }
        // Drukken op de Launchpad: kitpad kiezen en horen.
        for ev in events.into_iter().filter(|e| e.pressed) {
            self.drum_press(ev.pad, now);
        }
        let avail = ui.available_size();
        let grid = (avail.y - 40.0).min(avail.x * 0.45).clamp(240.0, 560.0);
        let mut frame = Frame::default();
        let mut selected: Vec<Pad> = Vec::new();
        {
            let s = self.game.song.as_ref().unwrap();
            let kit = s.map.kit.as_ref().unwrap();
            for (_, g) in s.map.groups_on_page(0) {
                frame.set(g.pad, g.color.scale(0.1));
            }
            for (k, kp) in kit.pads.iter().enumerate() {
                frame.set(kp.pad, kp.color.scale(if self.editor.kit_sel == Some(k) { 0.8 } else { 0.4 }));
                if self.editor.kit_sel == Some(k) {
                    selected.push(kp.pad);
                }
            }
        }
        self.editor.fx_engine.render(&mut frame, now, None);
        let names: Vec<(Pad, String)> = {
            let kit = self.game.song.as_ref().unwrap().map.kit.as_ref().unwrap();
            kit.pads.iter().map(|k| (k.pad, k.kind.name().chars().take(2).collect())).collect()
        };
        let text_fn = |p: Pad| -> Option<String> { names.iter().find(|(pp, _)| *pp == p).map(|(_, n)| n.clone()) };
        let opts = PadOptions { selected: &selected, pad_text: Some(&text_fn), ..Default::default() };
        let mut pressed: Vec<Pad> = Vec::new();
        ui.horizontal_top(|ui| {
            ui.vertical(|ui| {
                let r = pad_view::launchpad(ui, &frame, grid, &mut self.editor.drum_pad_state, &opts);
                pressed = r.pressed;
            });
            self.studio_frame = Some(frame);
            ui.add_space(20.0);
            ui.vertical(|ui| {
                ui.set_width(ui.available_width());
                egui::ScrollArea::vertical().id_salt("drum_side").auto_shrink([false, false]).show(ui, |ui| {
                    self.kit_settings(ui);
                    ui.add_space(12.0);
                    self.kit_pad_editor(ui, now);
                });
            });
        });
        for p in pressed {
            self.drum_press(p, now);
        }
    }

    fn drum_press(&mut self, pad: Pad, now: f64) {
        let Some((k, layers)) = self.game.song.as_ref().and_then(|s| {
            let k = s.map.kit_pad_at(pad)?;
            Some((k, s.map.kit.as_ref()?.pads.get(k)?.lights.clone()))
        }) else {
            return;
        };
        self.editor.kit_sel = Some(k);
        self.game.play_kit_sound(k, 0.9);
        self.editor.fx_engine.trigger_layers(&layers, pad, now, 1.0);
    }

    fn kit_settings(&mut self, ui: &mut egui::Ui) {
        let mut save = false;
        let mut rebuild: Option<Zone> = None;
        let mut remove = false;
        {
            let Some(kit) = self.game.song.as_mut().and_then(|s| s.map.kit.as_mut()) else { return };
            theme::section(ui, "Drumkit", |ui| {
                ui.label(theme::dim(format!("{} klanken · {} klappen in het liedje · {}", kit.pads.len(), kit.hits.len(), kit.zone.name())));
                ui.add_space(8.0);
                ui.horizontal_wrapped(|ui| {
                    if theme::pill(ui, "Melodie zonder drums", kit.melody_only).on_hover_text("De melodie-pads spelen het liedje zonder drums, zodat jij de drums speelt").clicked() {
                        kit.melody_only = !kit.melody_only;
                        save = true;
                    }
                    if theme::pill(ui, "Drums aanwijzen", kit.guide_hits).on_hover_text("Drumpads lichten op vlak voordat een klap komt").clicked() {
                        kit.guide_hits = !kit.guide_hits;
                        save = true;
                    }
                    if theme::pill(ui, "Computer speelt drums", kit.auto_drums).on_hover_text("Jij speelt alleen de melodie, de drums gaan vanzelf").clicked() {
                        kit.auto_drums = !kit.auto_drums;
                        save = true;
                    }
                });
                ui.add_space(10.0);
                ui.horizontal_wrapped(|ui| {
                    ui.label(theme::overline("Zone"));
                    let mut z = self.cfg.kit_zone;
                    egui::ComboBox::from_id_salt("kit_zone").width(170.0).selected_text(z.name()).show_ui(ui, |ui| {
                        for zz in Zone::ALL {
                            ui.selectable_value(&mut z, zz, zz.name());
                        }
                    });
                    self.cfg.kit_zone = z;
                    if theme::button(ui, icon::SYNC, "Opnieuw maken").on_hover_text("Kit en indeling opnieuw maken in deze zone").clicked() {
                        rebuild = Some(z);
                    }
                    if theme::button(ui, icon::DELETE, "Verwijderen").clicked() {
                        remove = true;
                    }
                });
            });
        }
        if save {
            self.save_map();
            self.game.reset();
        }
        if let Some(z) = rebuild {
            self.make_kit(z);
        }
        if remove {
            self.remove_kit();
        }
    }

    fn kit_pad_editor(&mut self, ui: &mut egui::Ui, now: f64) {
        let Some(k) = self.editor.kit_sel else {
            theme::card(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(theme::strong("Kies een drumpad"));
                ui.label(theme::small_label("Stel naam, soort, volume, kleur, lichteffect en geluid per pad in."));
            });
            return;
        };
        let mut save = false;
        let mut audition = false;
        let mut new_file: Option<std::path::PathBuf> = None;
        let mut new_fx: Option<crate::lights::LightFx> = None;
        let drum_presets: Vec<&presets::Preset> = presets::all().iter().filter(|p| matches!(p.category, Category::Drums | Category::Rings | Category::Lines)).collect();
        {
            let Some(s) = self.game.song.as_mut() else { return };
            let dur = s.analysis.duration;
            let Some(kp) = s.map.kit.as_mut().and_then(|kit| kit.pads.get_mut(k)) else {
                self.editor.kit_sel = None;
                return;
            };
            theme::card(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    let (r, _) = ui.allocate_exact_size(Vec2::splat(36.0), Sense::hover());
                    ui.painter().circle_filled(r.center(), 18.0, theme::led(kp.color));
                    ui.vertical(|ui| {
                        ui.label(theme::strong(format!("{} · pad {}", kp.name, pad_view::pad_name(kp.pad))).size(16.0));
                        ui.label(theme::small_label(kp.kind.name()));
                    });
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if theme::button(ui, icon::PLAY, "Horen").clicked() {
                            audition = true;
                        }
                    });
                });
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    ui.label(theme::overline("Naam"));
                    if ui.add(egui::TextEdit::singleline(&mut kp.name).desired_width(160.0)).changed() {
                        save = true;
                    }
                    ui.add_space(8.0);
                    ui.label(theme::overline("Soort"));
                    let before = kp.kind;
                    egui::ComboBox::from_id_salt("kit_kind").width(110.0).selected_text(kp.kind.name()).show_ui(ui, |ui| {
                        for kind in DrumKind::ALL {
                            ui.selectable_value(&mut kp.kind, kind, kind.name());
                        }
                    });
                    if kp.kind != before {
                        save = true;
                    }
                });
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    ui.label(theme::overline("Volume"));
                    if ui.add(egui::Slider::new(&mut kp.gain, 0.0..=1.5).custom_formatter(|v, _| format!("{:.0}%", v * 100.0))).changed() {
                        save = true;
                    }
                });
                ui.add_space(6.0);
                ui.label(theme::overline("Kleur"));
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(3.0, 3.0);
                    for kind in DrumKind::ALL {
                        let c = crate::song::kit::kind_color(kind);
                        if theme::swatch(ui, theme::led(c), kp.color == c, 22.0).on_hover_text(kind.name()).clicked() {
                            kp.color = c;
                            save = true;
                        }
                    }
                    let mut arr = [kp.color.r, kp.color.g, kp.color.b];
                    if egui::color_picker::color_edit_button_srgb(ui, &mut arr).changed() {
                        kp.color = Rgb::new(arr[0], arr[1], arr[2]);
                        save = true;
                    }
                });
                ui.add_space(8.0);
                ui.label(theme::overline("Geluid"));
                match &mut kp.source {
                    KitSource::Stem { start, end } => {
                        ui.label(theme::small_label(format!("Uit het liedje · {} · {:.0} ms", fmt_time(*start), (*end - *start) * 1000.0)));
                        ui.horizontal(|ui| {
                            if ui.small_button("◀ 10 ms").clicked() {
                                *start = (*start - 0.01).max(0.0);
                                *end = (*end - 0.01).max(*start + 0.03);
                                save = true;
                                audition = true;
                            }
                            if ui.small_button("10 ms ▶").clicked() {
                                *start = (*start + 0.01).min(dur - 0.05);
                                *end = (*end + 0.01).min(dur);
                                save = true;
                                audition = true;
                            }
                            let mut len = (*end - *start) as f32;
                            ui.label(theme::small_label("Lengte"));
                            if ui.add(egui::Slider::new(&mut len, 0.03..=1.5).custom_formatter(|v, _| format!("{:.0} ms", v * 1000.0))).drag_stopped() {
                                audition = true;
                            }
                            let ne = (*start + len as f64).min(dur);
                            if (ne - *end).abs() > 1e-6 {
                                *end = ne;
                                save = true;
                            }
                        });
                    }
                    KitSource::File { path } => {
                        ui.label(theme::small_label(format!("Eigen geluid · {}", path.file_name().map(|f| f.to_string_lossy().to_string()).unwrap_or_default())));
                    }
                }
                if theme::button(ui, icon::FOLDER, "Eigen geluid kiezen…").on_hover_text("wav, mp3, flac… (max. 12 s)").clicked() {
                    let exts: Vec<&str> = crate::audio::decode::AUDIO_EXTENSIONS.to_vec();
                    new_file = rfd::FileDialog::new().add_filter("Geluid", &exts).pick_file();
                }
                ui.add_space(8.0);
                ui.label(theme::overline("Lichteffect"));
                let cur = kp.lights.first().and_then(presets::matching).map(|p| p.name.clone()).unwrap_or_else(|| kp.lights.first().map(|f| f.summary()).unwrap_or_else(|| "Geen".into()));
                egui::ComboBox::from_id_salt("kit_fx").width(ui.available_width().min(260.0)).height(360.0).selected_text(cur).show_ui(ui, |ui| {
                    for p in &drum_presets {
                        if ui.selectable_label(false, &p.name).clicked() {
                            new_fx = Some(p.apply(kp.color));
                        }
                    }
                });
            });
            if let Some(fx) = new_fx {
                kp.lights = vec![fx];
                save = true;
                audition = true;
            }
            if let Some(p) = &new_file {
                kp.source = KitSource::File { path: p.clone() };
                if kp.name.is_empty() || kp.name.starts_with(kp.kind.name()) {
                    kp.name = p.file_stem().map(|f| f.to_string_lossy().to_string()).unwrap_or_default();
                }
                save = true;
            }
        }
        if new_file.is_some()
            && let Some(s) = self.game.song.as_mut()
        {
            s.samples = crate::game::loader::load_kit_samples(&s.map, s.rate);
            if s.samples.get(k).is_none_or(|x| x.is_none()) {
                self.toast_bad("Kan dit geluid niet lezen");
            }
            self.game.refresh_buffers();
            audition = true;
        }
        if save {
            self.save_map();
        }
        if audition && let Some(pad) = self.game.song.as_ref().and_then(|s| s.map.kit.as_ref()).and_then(|kit| kit.pads.get(k)).map(|kp| kp.pad) {
            self.drum_press(pad, now);
        }
    }
}
