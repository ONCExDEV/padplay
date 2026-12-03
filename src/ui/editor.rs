//! Editor: alles wat automatisch gemaakt is met de hand aanpassen.
//! Knippunten slepen, stukjes op andere pads zetten, kleuren, effecten en tempo.

use super::pad_view::{self, PadOptions, PadState};
use super::{App, theme};
use crate::analysis::{self, TempoEdit};
use crate::device::{Frame, Pad, Rgb};
use crate::song::{Difficulty, Effect, map};
use crate::util::fmt_time;
use eframe::egui::{self, Align2, Color32, CursorIcon, FontId, Pos2, Rect, RichText, Sense, Stroke, Vec2};

#[derive(Default)]
pub struct EditorState {
    pub selected_slice: Option<usize>,
    pub selected_group: Option<usize>,
    pub page: u8,
    /// Pixels per seconde (0 = automatisch).
    pub zoom: f32,
    /// Tijd (s) aan de linkerkant van de tijdlijn.
    pub scroll: f64,
    drag_cut: Option<usize>,
    /// Klik op een pad koppelt het gekozen stukje aan die pad.
    pub link_mode: bool,
    pad_state: PadState,
    context_t: f64,
    /// (begin, eind, starttijd) van het voorbeeld dat nu speelt.
    preview: Option<(f64, f64, f64)>,
}

enum Edit {
    None,
    /// Alleen opslaan (kleur, effect, plek).
    Save,
    /// Indeling veranderd: opslaan en het spel resetten.
    Structure,
}

impl App {
    pub(super) fn editor_view(&mut self, ui: &mut egui::Ui) {
        if self.game.song.is_none() {
            ui.add_space(80.0);
            ui.vertical_centered(|ui| {
                ui.label(RichText::new("Laad eerst een liedje om het aan te passen.").size(20.0));
                ui.label(theme::small_label("Alles is automatisch gemaakt; hier kun je knippen, pads verplaatsen, kleuren en effecten kiezen."));
            });
            return;
        }
        let now = self.now();
        let mut edit = Edit::None;
        self.editor_toolbar(ui, &mut edit);
        ui.add_space(6.0);
        self.timeline(ui, now, &mut edit);
        ui.add_space(8.0);
        ui.horizontal_top(|ui| {
            let size = (ui.available_height() - 80.0).min(ui.available_width() * 0.45).clamp(220.0, 560.0);
            ui.vertical(|ui| {
                self.editor_pads(ui, size, &mut edit, now);
            });
            ui.add_space(12.0);
            ui.vertical(|ui| {
                ui.set_width(ui.available_width());
                egui::ScrollArea::vertical().id_salt("editor_side").show(ui, |ui| {
                    self.slice_panel(ui, &mut edit, now);
                    ui.add_space(6.0);
                    self.group_panel(ui, &mut edit, now);
                    ui.add_space(6.0);
                    self.section_colors(ui, &mut edit);
                });
            });
        });
        match edit {
            Edit::None => {}
            Edit::Save => self.save_map(),
            Edit::Structure => {
                self.save_map();
                self.game.reset();
            }
        }
    }

    fn save_map(&mut self) {
        if let Some(s) = &mut self.game.song {
            s.map.edited = true;
            map::save(&s.key, &s.map);
        }
    }

    fn preview(&mut self, start: f64, end: f64) {
        if let Some(a) = &self.game.audio {
            a.play_seconds(start, end, true);
        }
        self.editor.preview = Some((start, end, self.now()));
    }

    fn editor_toolbar(&mut self, ui: &mut egui::Ui, edit: &mut Edit) {
        let Some(s) = &self.game.song else { return };
        let title = s.track.display();
        let bpm = s.analysis.bpm;
        let edited = s.map.edited;
        ui.horizontal(|ui| {
            ui.label(RichText::new(title).size(20.0).strong());
            ui.label(RichText::new(format!("{bpm:.1} BPM")).color(theme::ACCENT2));
            ui.label(theme::small_label(if edited { "✔ aangepast en bewaard" } else { "automatisch gemaakt" }));
        });
        ui.horizontal_wrapped(|ui| {
            ui.label("Stukjes:");
            let mut d = self.game.difficulty;
            egui::ComboBox::from_id_salt("ed_diff").selected_text(format!("{} ({})", d.name(), d.slice_description())).show_ui(ui, |ui| {
                for opt in Difficulty::ALL {
                    ui.selectable_value(&mut d, opt, format!("{} – {}", opt.name(), opt.slice_description()));
                }
            });
            if d != self.game.difficulty {
                self.set_difficulty(d);
                self.editor = EditorState::default();
            }
            if ui.button("↺ Automatisch opnieuw").on_hover_text("Gooi je aanpassingen weg en maak de indeling opnieuw").clicked() {
                if let Some(s) = &mut self.game.song {
                    map::delete_saved(&s.key, s.map.difficulty);
                    s.map = map::generate(&s.analysis, s.map.difficulty);
                }
                self.editor = EditorState::default();
                self.game.reset();
                self.toast("Indeling opnieuw automatisch gemaakt", theme::GOOD);
            }
            ui.separator();
            ui.label("Tempo:");
            let mut tempo: Option<TempoEdit> = None;
            if ui.button("×2").on_hover_text("Tempo verdubbelen (als het te traag gedetecteerd is)").clicked() {
                tempo = Some(TempoEdit::Double);
            }
            if ui.button("÷2").on_hover_text("Tempo halveren (als het te snel gedetecteerd is)").clicked() {
                tempo = Some(TempoEdit::Halve);
            }
            if ui.button("Maat ◀").on_hover_text("Maatstreep een tel naar voren").clicked() {
                tempo = Some(TempoEdit::ShiftDownbeat(-1));
            }
            if ui.button("Maat ▶").on_hover_text("Maatstreep een tel naar achteren").clicked() {
                tempo = Some(TempoEdit::ShiftDownbeat(1));
            }
            if ui.button("−10 ms").on_hover_text("Alle tellen iets eerder").clicked() {
                tempo = Some(TempoEdit::Nudge(-0.01));
            }
            if ui.button("+10 ms").on_hover_text("Alle tellen iets later").clicked() {
                tempo = Some(TempoEdit::Nudge(0.01));
            }
            if let Some(te) = tempo {
                if let Some(s) = &mut self.game.song {
                    s.analysis.edit_tempo(te);
                    analysis::save_cached(&s.key, &s.analysis);
                    map::delete_saved(&s.key, s.map.difficulty);
                    s.map = map::generate(&s.analysis, s.map.difficulty);
                }
                self.editor.selected_slice = None;
                self.editor.selected_group = None;
                *edit = Edit::Structure;
            }
        });
    }

    fn timeline(&mut self, ui: &mut egui::Ui, now: f64, edit: &mut Edit) {
        let width = ui.available_width();
        let height = 170.0;
        let (rect, resp) = ui.allocate_exact_size(Vec2::new(width, height), Sense::click_and_drag());
        let Some(song) = self.game.song.as_mut() else { return };
        let dur = song.analysis.duration.max(0.1);
        let ed = &mut self.editor;
        if ed.zoom <= 0.0 {
            ed.zoom = (width / 40.0).max(width / dur as f32);
        }
        let min_zoom = width / dur as f32;
        // Zoomen (Ctrl+wiel) en scrollen (wiel).
        if resp.hovered() {
            let (scroll, zoom_delta, ptr) = ui.input(|i| (i.smooth_scroll_delta, i.zoom_delta(), i.pointer.hover_pos()));
            if zoom_delta != 1.0 {
                let anchor_t = ptr.map(|p| ed.scroll + ((p.x - rect.left()) / ed.zoom) as f64).unwrap_or(ed.scroll);
                ed.zoom = (ed.zoom * zoom_delta).clamp(min_zoom, 2000.0);
                if let Some(p) = ptr {
                    ed.scroll = anchor_t - ((p.x - rect.left()) / ed.zoom) as f64;
                }
            }
            let d = if scroll.x.abs() > scroll.y.abs() { scroll.x } else { scroll.y };
            ed.scroll -= (d / ed.zoom) as f64;
        }
        let view = (width / ed.zoom) as f64;
        ed.scroll = ed.scroll.clamp(0.0, (dur - view).max(0.0));
        let t0 = ed.scroll;
        let zoom = ed.zoom;
        let x_of = |t: f64| rect.left() + ((t - t0) as f32) * zoom;
        let t_of = |x: f32| t0 + ((x - rect.left()) / zoom) as f64;

        let p = ui.painter_at(rect);
        p.rect_filled(rect, 10.0, Color32::from_rgb(14, 15, 20));
        let sec_band = Rect::from_min_size(rect.min, Vec2::new(width, 20.0));
        let wave = Rect::from_min_max(Pos2::new(rect.left(), rect.top() + 22.0), Pos2::new(rect.right(), rect.bottom() - 40.0));
        let slice_band = Rect::from_min_max(Pos2::new(rect.left(), rect.bottom() - 36.0), Pos2::new(rect.right(), rect.bottom() - 4.0));

        let a = &song.analysis;
        let m = &song.map;
        // Delen.
        for sec in &a.sections {
            let s0 = a.bars.get(sec.start_bar).copied().unwrap_or(0.0);
            let s1 = a.bar_end(sec.end_bar.saturating_sub(1));
            let (x0, x1) = (x_of(s0), x_of(s1));
            if x1 < rect.left() || x0 > rect.right() {
                continue;
            }
            let c = theme::led(m.label_colors.get(sec.label).copied().unwrap_or_default());
            let r = Rect::from_x_y_ranges(x0.max(rect.left())..=x1.min(rect.right()) - 1.0, sec_band.y_range());
            p.rect_filled(r, 4.0, c.gamma_multiply(0.35));
            p.text(Pos2::new(r.left() + 4.0, r.center().y), Align2::LEFT_CENTER, &sec.name, FontId::proportional(11.0), Color32::WHITE);
        }
        // Tellen en maten.
        for (i, &b) in a.beats.iter().enumerate() {
            let x = x_of(b);
            if x < rect.left() || x > rect.right() {
                continue;
            }
            let is_bar = i >= a.downbeat_phase && (i - a.downbeat_phase) % 4 == 0;
            let c = if is_bar { Color32::from_white_alpha(45) } else { Color32::from_white_alpha(14) };
            p.line_segment([Pos2::new(x, wave.top()), Pos2::new(x, wave.bottom())], Stroke::new(1.0, c));
        }
        // Golfvorm.
        let wf = &a.waveform;
        let wf_rate = 100.0;
        let step = 2.0f32;
        let mut x = rect.left();
        while x < rect.right() {
            let ta = t_of(x);
            let tb = t_of(x + step);
            let ia = ((ta * wf_rate) as isize).max(0) as usize;
            let ib = ((tb * wf_rate).ceil() as usize).min(wf.len());
            if ia < ib {
                let v = wf[ia..ib].iter().cloned().fold(0.0f32, f32::max);
                let h = v * wave.height() * 0.48;
                p.line_segment([Pos2::new(x, wave.center().y - h), Pos2::new(x, wave.center().y + h)], Stroke::new(step - 0.5, Color32::from_rgb(120, 110, 170)));
            }
            x += step;
        }
        // Stukjes.
        let pointer = ui.input(|i| i.pointer.hover_pos());
        let mut hover_cut: Option<usize> = None;
        for (i, sl) in m.slices.iter().enumerate() {
            let (x0, x1) = (x_of(sl.start), x_of(sl.end));
            if x1 < rect.left() || x0 > rect.right() {
                continue;
            }
            let g = &m.groups[sl.group];
            let c = theme::led(g.color);
            let r = Rect::from_x_y_ranges(x0 + 1.0..=x1 - 1.0, slice_band.y_range());
            let sel = self.editor.selected_slice == Some(i);
            p.rect_filled(r, 4.0, if sel { c } else { c.gamma_multiply(0.55) });
            if sel {
                p.rect_stroke(r, 4.0, Stroke::new(2.0, Color32::WHITE), egui::StrokeKind::Outside);
                p.rect_filled(Rect::from_x_y_ranges(x0..=x1, wave.y_range()), 0.0, Color32::from_white_alpha(14));
            }
            if r.width() > 26.0 {
                let label = if m.pages > 1 { format!("{}·{}", g.page + 1, pad_view::pad_name(g.pad)) } else { pad_view::pad_name(g.pad) };
                p.text(r.center(), Align2::CENTER_CENTER, label, FontId::proportional(11.0), Color32::BLACK);
            }
            // Knippunt.
            if i > 0 {
                let near = pointer.is_some_and(|pp| rect.contains(pp) && (pp.x - x0).abs() < 5.0);
                if near {
                    hover_cut = Some(i);
                }
                let active = near || self.editor.drag_cut == Some(i);
                p.line_segment(
                    [Pos2::new(x0, wave.top()), Pos2::new(x0, slice_band.bottom())],
                    Stroke::new(if active { 2.5 } else { 1.0 }, if active { theme::WARN } else { Color32::from_white_alpha(70) }),
                );
            }
        }
        // Afspeelpositie van het voorbeeld.
        if let (Some((s0, s1, _)), Some(audio)) = (self.editor.preview, &self.game.audio) {
            if let Some(pos) = audio.position() {
                let pos = pos - audio.output_latency();
                if pos >= s0 - 0.05 && pos <= s1 + 0.05 {
                    let x = x_of(pos);
                    p.line_segment([Pos2::new(x, rect.top()), Pos2::new(x, rect.bottom())], Stroke::new(2.0, Color32::WHITE));
                }
            } else {
                self.editor.preview = None;
            }
        }
        // Tijd-labels.
        p.text(Pos2::new(rect.left() + 4.0, rect.bottom() - 38.0), Align2::LEFT_BOTTOM, fmt_time(t0), FontId::proportional(10.0), theme::MUTED);
        p.text(Pos2::new(rect.right() - 4.0, rect.bottom() - 38.0), Align2::RIGHT_BOTTOM, fmt_time(t0 + view), FontId::proportional(10.0), theme::MUTED);
        let _ = now;

        // ---- Interactie ----
        if hover_cut.is_some() || self.editor.drag_cut.is_some() {
            ui.ctx().set_cursor_icon(CursorIcon::ResizeHorizontal);
        }
        if resp.drag_started() {
            self.editor.drag_cut = hover_cut;
        }
        if let (Some(i), Some(pp)) = (self.editor.drag_cut, resp.interact_pointer_pos())
            && resp.dragged() {
                let mut t = t_of(pp.x);
                // Vastklikken op tellen (Alt = vrij).
                if !ui.input(|i| i.modifiers.alt) {
                    let a = &song.analysis;
                    let b = a.beat_at(t);
                    for cand in [a.beats.get(b), a.beats.get(b + 1)].into_iter().flatten() {
                        if ((cand - t) as f32 * zoom).abs() < 8.0 {
                            t = *cand;
                        }
                    }
                }
                song.map.move_cut(i, t);
            }
        if resp.drag_stopped() && self.editor.drag_cut.take().is_some() {
            *edit = Edit::Structure;
        }
        if resp.drag_started() && hover_cut.is_none() {
            // Slepen over de golf zonder knippunt: scrollen.
        }
        if resp.dragged() && self.editor.drag_cut.is_none() {
            self.editor.scroll -= (resp.drag_delta().x / zoom) as f64;
        }
        let mut play: Option<(f64, f64)> = None;
        if resp.clicked()
            && let Some(pp) = resp.interact_pointer_pos() {
                let t = t_of(pp.x);
                if let Some(i) = song.map.slice_at_time(t) {
                    self.editor.selected_slice = Some(i);
                    let g = song.map.slices[i].group;
                    self.editor.selected_group = Some(g);
                    self.editor.page = song.map.groups[g].page;
                    play = Some((song.map.slices[i].start, song.map.slices[i].end));
                }
            }
        if resp.secondary_clicked()
            && let Some(pp) = resp.interact_pointer_pos() {
                self.editor.context_t = t_of(pp.x);
            }
        let ct = self.editor.context_t;
        let mut structure = false;
        resp.context_menu(|ui| {
            let Some(i) = song.map.slice_at_time(ct) else {
                ui.close();
                return;
            };
            ui.label(theme::small_label(format!("Stukje {} · {}", i + 1, fmt_time(ct))));
            if ui.button("✂ Hier knippen").clicked() {
                if song.map.split_slice(i, ct) {
                    structure = true;
                }
                ui.close();
            }
            if ui.button("Samenvoegen met volgende").clicked() {
                if song.map.merge_with_next(i) {
                    structure = true;
                }
                ui.close();
            }
            if ui.button("⭐ Eigen pad geven").clicked() {
                if song.map.detach_slice(i).is_some() {
                    structure = true;
                }
                ui.close();
            }
            if ui.button("▶ Afspelen").clicked() {
                play = Some((song.map.slices[i].start, song.map.slices[i].end));
                ui.close();
            }
        });
        if structure {
            self.editor.selected_slice = None;
            *edit = Edit::Structure;
        }
        ui.horizontal(|ui| {
            ui.label(theme::small_label("Wiel = scrollen · Ctrl+wiel = zoomen · sleep een gele lijn om een knippunt te verplaatsen (Alt = niet vastklikken) · rechtsklik = knippen/samenvoegen"));
            let mut z = self.editor.zoom;
            ui.add(egui::Slider::new(&mut z, min_zoom..=800.0).logarithmic(true).show_value(false).text("zoom"));
            self.editor.zoom = z;
        });
        if let Some((a, b)) = play {
            self.preview(a, b);
        }
    }

    fn editor_pads(&mut self, ui: &mut egui::Ui, size: f32, edit: &mut Edit, now: f64) {
        let Some(song) = self.game.song.as_mut() else { return };
        let m = &mut song.map;
        self.editor.page = self.editor.page.min(m.pages.saturating_sub(1));
        let page = self.editor.page;
        let mut frame = Frame::default();
        for (_, g) in m.groups_on_page(page) {
            frame.set(g.pad, g.color.scale(0.85));
        }
        for p in 0..m.pages.min(8) {
            frame.set(Pad::right(p), if p == page { Rgb::WHITE.scale(0.8) } else { Rgb::new(50, 50, 70) });
        }
        let sel_pad = self.editor.selected_group.and_then(|g| m.groups.get(g)).filter(|g| g.page == page).map(|g| g.pad);
        let counts: Vec<(Pad, usize)> = m.groups_on_page(page).map(|(gi, g)| (g.pad, m.slices.iter().filter(|s| s.group == gi).count())).collect();
        let text_fn = |p: Pad| -> Option<String> { counts.iter().find(|(pp, _)| *pp == p).map(|(_, c)| format!("×{c}")) };
        let labels: [String; 8] = std::array::from_fn(|i| if (i as u8) < m.pages { format!("{}", i + 1) } else { String::new() });
        let label_refs: [&str; 8] = std::array::from_fn(|i| labels[i].as_str());
        let opts = PadOptions { selected: sel_pad, right_labels: Some(label_refs), pad_text: Some(&text_fn), ..Default::default() };
        let r = pad_view::launchpad(ui, &frame, size, &mut self.editor.pad_state, &opts);
        let mut play: Option<(f64, f64)> = None;
        if let Some((from, to)) = r.dragged
            && from.is_grid() && to.is_grid()
                && let Some(g) = m.group_at(page, from) {
                    m.move_group(g, page, to);
                    *edit = Edit::Save;
                }
        if let Some(p) = r.clicked {
            if let Some(i) = p.right_index() {
                if i < m.pages {
                    self.editor.page = i;
                }
            } else if p.is_grid() {
                let existing = m.group_at(page, p);
                if self.editor.link_mode {
                    if let Some(si) = self.editor.selected_slice {
                        match existing {
                            Some(g) => m.assign_slice(si, g),
                            None => {
                                if let Some(newg) = m.detach_slice(si) {
                                    m.move_group(newg, page, p);
                                }
                            }
                        }
                        self.editor.selected_group = m.slices.get(si).map(|s| s.group);
                        *edit = Edit::Structure;
                    }
                } else if let Some(g) = existing {
                    self.editor.selected_group = Some(g);
                    if let Some(si) = m.representative_slice(g) {
                        play = Some((m.slices[si].start, m.slices[si].end));
                        let grp = &m.groups[g];
                        let (eff, pad, color) = (grp.effect, grp.pad, grp.color);
                        self.game.lights.trigger(eff, pad, color, now, 1.0);
                    }
                }
            }
        }
        ui.horizontal(|ui| {
            if m.pages < map::MAX_PAGES && ui.button("➕ Pagina").on_hover_text("Extra pagina met lege pads").clicked() {
                m.pages += 1;
                self.editor.page = m.pages - 1;
                *edit = Edit::Save;
            }
            ui.toggle_value(&mut self.editor.link_mode, "🔗 Koppel-modus").on_hover_text(
                "Aan: kies een stukje in de tijdlijn en klik daarna op een pad om het stukje daar te laten klinken. Lege pad = nieuwe pad.",
            );
        });
        ui.label(theme::small_label("Sleep een pad naar een andere plek om te verplaatsen. Klik = luisteren. Rechts = pagina's."));
        if let Some((a, b)) = play {
            self.preview(a, b);
        }
    }

    fn slice_panel(&mut self, ui: &mut egui::Ui, edit: &mut Edit, _now: f64) {
        let Some(song) = self.game.song.as_mut() else { return };
        let m = &mut song.map;
        let mut play = None;
        theme::card(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new("Stukje").strong());
            let Some(i) = self.editor.selected_slice.filter(|i| *i < m.slices.len()) else {
                ui.label(theme::small_label("Klik op een stukje in de tijdlijn."));
                return;
            };
            let sl = m.slices[i].clone();
            let g = &m.groups[sl.group];
            ui.label(format!(
                "Nr. {} van {} · {} – {} ({:.2} s) · pad {} op pagina {}",
                i + 1,
                m.slices.len(),
                fmt_time(sl.start),
                fmt_time(sl.end),
                sl.duration(),
                pad_view::pad_name(g.pad),
                g.page + 1
            ));
            ui.horizontal_wrapped(|ui| {
                if ui.button("▶ Afspelen").clicked() {
                    play = Some((sl.start, sl.end));
                }
                if ui.button("◀ Vorige").clicked() && i > 0 {
                    self.editor.selected_slice = Some(i - 1);
                    play = Some((m.slices[i - 1].start, m.slices[i - 1].end));
                }
                if ui.button("Volgende ▶").clicked() && i + 1 < m.slices.len() {
                    self.editor.selected_slice = Some(i + 1);
                    play = Some((m.slices[i + 1].start, m.slices[i + 1].end));
                }
                if ui.button("✂ In tweeën").clicked() && m.split_slice(i, (sl.start + sl.end) / 2.0) {
                    *edit = Edit::Structure;
                }
                if ui.button("Samenvoegen").on_hover_text("Met het volgende stukje").clicked() && m.merge_with_next(i) {
                    *edit = Edit::Structure;
                }
                if ui.button("⭐ Eigen pad").clicked()
                    && let Some(g) = m.detach_slice(i) {
                        self.editor.selected_group = Some(g);
                        *edit = Edit::Structure;
                    }
            });
        });
        if let Some((a, b)) = play {
            self.preview(a, b);
        }
    }

    fn group_panel(&mut self, ui: &mut egui::Ui, edit: &mut Edit, now: f64) {
        let Some(song) = self.game.song.as_mut() else { return };
        let m = &mut song.map;
        theme::card(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new("Pad").strong());
            let Some(g) = self.editor.selected_group.filter(|g| *g < m.groups.len()) else {
                ui.label(theme::small_label("Klik op een pad om kleur en effect te kiezen."));
                return;
            };
            let n = m.slices.iter().filter(|s| s.group == g).count();
            let grp = &mut m.groups[g];
            ui.label(format!("{} op pagina {} · speelt {} stukje(s)", pad_view::pad_name(grp.pad), grp.page + 1, n));
            ui.horizontal(|ui| {
                ui.label("Kleur:");
                let mut c = [grp.color.r, grp.color.g, grp.color.b];
                if egui::color_picker::color_edit_button_srgb(ui, &mut c).changed() {
                    grp.color = Rgb::new(c[0], c[1], c[2]);
                    *edit = Edit::Save;
                }
                ui.label("Effect:");
                let mut eff = grp.effect;
                egui::ComboBox::from_id_salt("ed_eff").selected_text(eff.name()).show_ui(ui, |ui| {
                    for e in Effect::ALL {
                        ui.selectable_value(&mut eff, e, e.name());
                    }
                });
                if eff != grp.effect {
                    grp.effect = eff;
                    *edit = Edit::Save;
                }
                if ui.button("✨ Test").on_hover_text("Laat het effect zien (ook op de Launchpad in 'Speel het liedje' of 'Vrij')").clicked() {
                    let (e, p, c) = (grp.effect, grp.pad, grp.color);
                    self.game.lights.trigger(e, p, c, now, 1.0);
                }
            });
            ui.horizontal(|ui| {
                ui.label(theme::small_label("Zelfde effect voor alle pads:"));
                let mut all: Option<Effect> = None;
                egui::ComboBox::from_id_salt("ed_eff_all").selected_text("kies…").show_ui(ui, |ui| {
                    for e in Effect::ALL {
                        if ui.selectable_label(false, e.name()).clicked() {
                            all = Some(e);
                        }
                    }
                });
                if let Some(e) = all {
                    for grp in m.groups.iter_mut() {
                        grp.effect = e;
                    }
                    *edit = Edit::Save;
                }
            });
        });
    }

    fn section_colors(&mut self, ui: &mut egui::Ui, edit: &mut Edit) {
        let Some(song) = self.game.song.as_mut() else { return };
        theme::card(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new("Kleuren per deel").strong());
            let mut names: Vec<(usize, String)> = Vec::new();
            for s in &song.analysis.sections {
                if !names.iter().any(|(l, _)| *l == s.label) {
                    names.push((s.label, s.name.clone()));
                }
            }
            ui.horizontal_wrapped(|ui| {
                for (label, name) in names {
                    let cur = song.map.label_colors.get(label).copied().unwrap_or_default();
                    let mut c = [cur.r, cur.g, cur.b];
                    ui.label(name);
                    if egui::color_picker::color_edit_button_srgb(ui, &mut c).changed() {
                        song.map.set_label_color(label, Rgb::new(c[0], c[1], c[2]));
                        *edit = Edit::Save;
                    }
                    ui.add_space(8.0);
                }
            });
            ui.label(theme::small_label("Alle pads van een deel krijgen deze kleur (ook in de lichtshow en de ritme-modus)."));
        });
    }
}
