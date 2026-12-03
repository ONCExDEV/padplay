//! Speelscherm: virtuele Launchpad, modi, score en de "noot-baan" met de stip die je volgt.

use super::pad_view::{self, Guide, PadOptions};
use super::{App, theme};
use crate::device::Pad;
use crate::game::{Judgement, Mode};
use crate::song::Difficulty;
use crate::util::fmt_time;
use eframe::egui::{self, Align2, Color32, FontId, Pos2, Rect, RichText, Sense, Stroke, Vec2};

pub const TOP_ICONS: [&str; 8] = ["↺", "▶", "⏮", "⏭", "♪", "◎", "🎯", "★"];

impl App {
    pub(super) fn play_view(&mut self, ui: &mut egui::Ui) {
        let now = self.now();
        let avail = ui.available_size();
        let lane_h = 110.0;
        let pad_size = (avail.y - lane_h - 24.0).min(avail.x * 0.52).clamp(260.0, 760.0);

        ui.horizontal_top(|ui| {
            // ---- Virtuele Launchpad ----
            ui.vertical(|ui| {
                let guides = self.guides(now);
                let right_labels = self.right_labels();
                let labels: [&str; 8] = std::array::from_fn(|i| right_labels[i].as_str());
                let opts = PadOptions { guides: &guides, top_icons: Some(TOP_ICONS), right_labels: Some(labels), ..Default::default() };
                let frame = self.screen_frame.clone();
                let r = pad_view::launchpad(ui, &frame, pad_size, &mut self.pad_state, &opts);
                self.feed_pad_response(&r);
                if let Some(h) = r.hovered {
                    ui.label(theme::small_label(hover_help(h)));
                } else {
                    ui.label(theme::small_label(match self.game.mode {
                        Mode::Follow => "De stip laat zien waar je moet drukken. De ring krimpt tot het moment daar is.",
                        Mode::Song => "Druk op de witte pad. Zwak gekleurd = daarna.",
                        Mode::Rhythm => "Raak de pads als ze fel oplichten.",
                        Mode::Free => "Elke gekleurde pad speelt een stukje.",
                    }));
                }
            });
            ui.add_space(12.0);
            // ---- Rechterkant ----
            ui.vertical(|ui| {
                ui.set_width(ui.available_width());
                self.song_header(ui);
                ui.add_space(6.0);
                self.mode_buttons(ui);
                ui.add_space(6.0);
                self.transport(ui, now);
                ui.add_space(6.0);
                if self.game.finished && self.game.song.is_some() {
                    self.results(ui);
                } else {
                    self.stats_card(ui, now);
                }
            });
        });
        ui.add_space(8.0);
        self.note_lane(ui, now, lane_h);
    }

    fn right_labels(&self) -> [String; 8] {
        let mut out: [String; 8] = Default::default();
        if let Some(s) = &self.game.song
            && s.map.pages > 1 && self.game.mode != Mode::Rhythm {
                for p in 0..s.map.pages.min(8) {
                    out[p as usize] = format!("{}", p + 1);
                }
            }
        out
    }

    /// Volg-stippen voor het scherm.
    fn guides(&self, now: f64) -> Vec<Guide> {
        let g = &self.game;
        let Some(s) = &g.song else { return Vec::new() };
        match g.mode {
            Mode::Song | Mode::Follow if !g.finished => {
                let mut out = Vec::new();
                for (k, (_, grp, dt)) in g.upcoming(2, now).into_iter().enumerate() {
                    let group = &s.map.groups[grp];
                    if group.page != g.page {
                        continue;
                    }
                    if k == 1 && g.mode == Mode::Song {
                        break;
                    }
                    let progress = match dt {
                        Some(d) => 1.0 - (d as f32 / 1.2).clamp(0.0, 1.0),
                        None => 0.85 + 0.15 * ((now * 4.0).sin() as f32),
                    };
                    let color = theme::led(group.color);
                    if k == 0 {
                        out.push(Guide { pad: group.pad, progress, color });
                    } else if g.mode == Mode::Follow {
                        out.push(Guide { pad: group.pad, progress: progress * 0.4, color: color.gamma_multiply(0.5) });
                    }
                }
                out.reverse();
                out
            }
            _ => Vec::new(),
        }
    }

    fn song_header(&mut self, ui: &mut egui::Ui) {
        match &self.game.song {
            Some(s) => {
                ui.label(RichText::new(&s.track.title).size(26.0).strong());
                let artist = if s.track.artist.is_empty() { String::new() } else { format!("{} · ", s.track.artist) };
                ui.label(
                    RichText::new(format!(
                        "{artist}{:.0} BPM · {} · {} stukjes op {} pads",
                        s.analysis.bpm,
                        fmt_time(s.analysis.duration),
                        s.map.slices.len(),
                        s.map.groups.len()
                    ))
                    .color(theme::MUTED),
                );
                // Delen van het liedje als gekleurde chips.
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(4.0, 4.0);
                    let mut seen = Vec::new();
                    for sec in &s.analysis.sections {
                        if seen.contains(&sec.label) {
                            continue;
                        }
                        seen.push(sec.label);
                        let c = theme::led(s.map.label_colors.get(sec.label).copied().unwrap_or_default());
                        egui::Frame::new().fill(c.gamma_multiply(0.25)).stroke(Stroke::new(1.0, c)).corner_radius(8).inner_margin(egui::Margin::symmetric(6, 1)).show(ui, |ui| {
                            ui.label(RichText::new(&sec.name).size(12.0).color(c));
                        });
                    }
                });
            }
            None => {
                ui.label(RichText::new("Geen liedje geladen").size(24.0).strong());
                ui.label(RichText::new("Kies een liedje in de bibliotheek (dubbelklik) of sleep een bestand in dit venster.").color(theme::MUTED));
                if self.load_job.is_some() {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label("Bezig met laden en analyseren…");
                    });
                }
            }
        }
    }

    fn mode_buttons(&mut self, ui: &mut egui::Ui) {
        let w = ((ui.available_width() - 8.0) / 2.0).max(120.0);
        let mut chosen = None;
        egui::Grid::new("modes").spacing(Vec2::new(8.0, 8.0)).show(ui, |ui| {
            for (k, m) in Mode::ALL.iter().enumerate() {
                let sel = self.game.mode == *m;
                let label = format!("{} {}", TOP_ICONS[4 + k], m.name());
                if theme::big_button(ui, &label, theme::led(m.color()), sel, w).on_hover_text(m.description()).clicked() {
                    chosen = Some(*m);
                }
                if k % 2 == 1 {
                    ui.end_row();
                }
            }
        });
        if let Some(m) = chosen {
            self.game.set_mode(m);
            self.cfg.mode = m;
        }
        ui.label(RichText::new(self.game.mode.description()).size(13.0).color(theme::MUTED));
        // Moeilijkheid.
        ui.horizontal(|ui| {
            ui.label("Moeilijkheid:");
            let mut d = self.game.difficulty;
            for opt in Difficulty::ALL {
                let txt = RichText::new(opt.name()).size(14.0);
                if ui.selectable_label(d == opt, txt).on_hover_text(opt.slice_description()).clicked() {
                    d = opt;
                }
            }
            if d != self.game.difficulty {
                self.set_difficulty(d);
            }
        });
    }

    fn transport(&mut self, ui: &mut egui::Ui, now: f64) {
        let has_song = self.game.song.is_some();
        ui.horizontal(|ui| {
            let (label, col) = if !self.game.running {
                ("▶  Start", theme::GOOD)
            } else if self.game.paused {
                ("▶  Verder", theme::GOOD)
            } else {
                ("⏸  Pauze", theme::WARN)
            };
            if ui.add_enabled(has_song, egui::Button::new(RichText::new(label).size(17.0).strong().color(col)).min_size(Vec2::new(130.0, 40.0))).clicked() {
                self.game.toggle_pause(now);
            }
            if ui.add_enabled(has_song, egui::Button::new(RichText::new("↺ Opnieuw").size(15.0)).min_size(Vec2::new(0.0, 40.0))).clicked() {
                self.game.start(now);
            }
            if ui.add_enabled(has_song, egui::Button::new(RichText::new("⏹ Stop").size(15.0)).min_size(Vec2::new(0.0, 40.0))).clicked() {
                self.game.stop();
            }
            let demo = self.game.autoplay;
            let txt = RichText::new(if demo { "💡 Demo aan" } else { "💡 Demo" }).size(15.0);
            let txt = if demo { txt.color(theme::ACCENT2).strong() } else { txt };
            if ui
                .add_enabled(has_song && self.game.mode != Mode::Free, egui::Button::new(txt).min_size(Vec2::new(0.0, 40.0)))
                .on_hover_text("Laat de computer het voordoen")
                .clicked()
            {
                self.game.autoplay = !demo;
                if self.game.autoplay && !self.game.running {
                    self.game.start(now);
                }
            }
            if ui.add(egui::Button::new(RichText::new("⏮").size(17.0)).min_size(Vec2::new(40.0, 40.0))).on_hover_text("Vorig liedje (Ctrl+←)").clicked() {
                self.next_song(-1, false);
            }
            if ui.add(egui::Button::new(RichText::new("⏭").size(17.0)).min_size(Vec2::new(40.0, 40.0))).on_hover_text("Volgend liedje (Ctrl+→)").clicked() {
                self.next_song(1, false);
            }
        });
        if self.cfg.keyboard_pads {
            ui.label(theme::small_label("Toetsen: spatie = start/pauze · R = opnieuw · Esc = stop · F1–F4 = modus · elke lettertoets = tik op de juiste pad"));
        }
    }

    fn stats_card(&mut self, ui: &mut egui::Ui, now: f64) {
        let g = &self.game;
        theme::card(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.label(theme::small_label("SCORE"));
                    ui.label(RichText::new(format!("{}", g.stats.score)).size(34.0).strong().color(Color32::WHITE));
                });
                ui.add_space(24.0);
                ui.vertical(|ui| {
                    ui.label(theme::small_label("COMBO"));
                    let c = if g.stats.combo >= 50 {
                        theme::hue((now * 0.5) as f32)
                    } else if g.stats.combo >= 10 {
                        theme::ACCENT2
                    } else {
                        theme::TEXT
                    };
                    ui.label(RichText::new(format!("{}×", g.stats.combo)).size(34.0).strong().color(c));
                });
                ui.add_space(24.0);
                ui.vertical(|ui| {
                    ui.label(theme::small_label("NAUWKEURIG"));
                    ui.label(RichText::new(format!("{:.0}%", g.stats.accuracy() * 100.0)).size(34.0).strong());
                });
                // Laatste oordeel als pop-up.
                if let Some((j, t)) = g.last_judgement {
                    let age = (now - t) as f32;
                    if age < 0.8 {
                        let a = 1.0 - age / 0.8;
                        ui.add_space(24.0);
                        ui.label(RichText::new(j.name()).size(30.0 + 10.0 * a).strong().color(theme::led(j.color()).gamma_multiply(a)));
                    }
                }
            });
            ui.horizontal(|ui| {
                for j in Judgement::ALL {
                    ui.label(RichText::new(format!("{} {}", j.name(), g.stats.counts[j as usize])).size(13.0).color(theme::led(j.color())));
                }
                if matches!(g.mode, Mode::Song | Mode::Follow) {
                    ui.label(RichText::new(format!("FOUT {}", g.stats.wrong)).size(13.0).color(theme::MUTED));
                }
            });
            if let Some(s) = &g.song {
                let (done, total) = match g.mode {
                    Mode::Song | Mode::Follow => (g.cursor, s.map.slices.len()),
                    Mode::Rhythm => (g.targets.iter().filter(|t| t.judged.is_some()).count(), g.targets.len()),
                    Mode::Free => (0, 0),
                };
                if total > 0 {
                    ui.add(egui::ProgressBar::new(done as f32 / total as f32).desired_height(8.0).fill(theme::led(g.mode.color()).gamma_multiply(0.8)));
                }
                if let Some(best) = self.scores.get(&s.key, g.mode, g.difficulty) {
                    ui.label(theme::small_label(format!("Beste: {} ({}) · max combo {}", best.score, best.grade, best.max_combo)));
                }
            }
        });
    }

    fn results(&mut self, ui: &mut egui::Ui) {
        let now = self.now();
        let g = &self.game;
        theme::card(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.vertical_centered(|ui| {
                theme::rainbow_text(ui, "Liedje uitgespeeld!", 26.0, now);
                if g.stats.total() > 0 {
                    let grade = g.stats.grade();
                    let col = match grade {
                        "S" => theme::hue((now * 0.4) as f32),
                        "A" => theme::GOOD,
                        "B" => theme::ACCENT2,
                        "C" => theme::WARN,
                        _ => theme::BAD,
                    };
                    ui.label(RichText::new(grade).size(72.0).strong().color(col));
                    ui.label(RichText::new(format!("{} punten · {:.1}% · max combo {}", g.stats.score, g.stats.accuracy() * 100.0, g.stats.max_combo)).size(18.0));
                    if self.new_record {
                        ui.label(RichText::new("🏆 Nieuw record!").size(20.0).color(theme::WARN).strong());
                    }
                    if let Some(ms) = g.stats.mean_offset_ms() {
                        let hint = if ms < -25.0 {
                            format!("Je drukte gemiddeld {:.0} ms te vroeg.", -ms)
                        } else if ms > 25.0 {
                            format!("Je drukte gemiddeld {ms:.0} ms te laat.")
                        } else {
                            "Je timing was netjes in het midden. 👌".into()
                        };
                        ui.label(theme::small_label(hint));
                    }
                } else if g.autoplay {
                    ui.label("Demo afgelopen.");
                }
            });
        });
        let now = self.now();
        ui.horizontal(|ui| {
            if ui.add(egui::Button::new(RichText::new("↺ Nog een keer").size(16.0)).min_size(Vec2::new(0.0, 38.0))).clicked() {
                self.game.autoplay = false;
                self.game.start(now);
            }
            if ui.add(egui::Button::new(RichText::new("⏭ Volgend liedje").size(16.0)).min_size(Vec2::new(0.0, 38.0))).clicked() {
                self.next_song(1, false);
            }
        });
    }

    /// Baan onderaan: golfvorm met delen, plus de aankomende stippen/doelen die naar de lijn schuiven.
    fn note_lane(&mut self, ui: &mut egui::Ui, now: f64, height: f32) {
        let width = ui.available_width();
        let (rect, resp) = ui.allocate_exact_size(Vec2::new(width, height), Sense::click());
        let p = ui.painter_at(rect);
        p.rect_filled(rect, 12.0, Color32::from_rgb(16, 17, 23));
        let Some(s) = &self.game.song else {
            p.text(rect.center(), Align2::CENTER_CENTER, "Hier verschijnt de tijdlijn van het liedje", FontId::proportional(14.0), theme::MUTED);
            return;
        };
        let dur = s.analysis.duration.max(0.1);
        let t = self.game.song_time(now);
        // Overzicht bovenin (hele liedje).
        let over = Rect::from_min_size(rect.min + Vec2::new(10.0, 8.0), Vec2::new(width - 20.0, 26.0));
        for sec in &s.analysis.sections {
            let a = s.analysis.bars.get(sec.start_bar).copied().unwrap_or(0.0);
            let b = s.analysis.bar_end(sec.end_bar.saturating_sub(1));
            let x0 = over.left() + (a / dur) as f32 * over.width();
            let x1 = over.left() + (b / dur) as f32 * over.width();
            let c = theme::led(s.map.label_colors.get(sec.label).copied().unwrap_or_default());
            p.rect_filled(Rect::from_x_y_ranges(x0..=x1 - 1.0, over.y_range()), 3.0, c.gamma_multiply(0.22));
        }
        let wf = &s.analysis.waveform;
        let n = over.width() as usize;
        for i in 0..n {
            let a = (i as f64 / n as f64 * wf.len() as f64) as usize;
            let b = (((i + 1) as f64 / n as f64) * wf.len() as f64) as usize;
            let v = wf[a.min(wf.len().saturating_sub(1))..b.min(wf.len()).max(a + 1).min(wf.len())].iter().cloned().fold(0.0f32, f32::max);
            let x = over.left() + i as f32;
            let h = v * over.height() * 0.48;
            let played = (i as f64 / n as f64) * dur < t;
            let c = if played { Color32::from_rgb(200, 170, 255) } else { Color32::from_rgb(80, 84, 104) };
            p.line_segment([Pos2::new(x, over.center().y - h), Pos2::new(x, over.center().y + h)], Stroke::new(1.0, c));
        }
        let px = over.left() + (t.clamp(0.0, dur) / dur) as f32 * over.width();
        p.line_segment([Pos2::new(px, over.top() - 2.0), Pos2::new(px, over.bottom() + 2.0)], Stroke::new(2.0, Color32::WHITE));
        p.text(Pos2::new(over.right(), over.bottom() + 2.0), Align2::RIGHT_TOP, format!("{} / {}", fmt_time(t.max(0.0)), fmt_time(dur)), FontId::proportional(11.0), theme::MUTED);
        // Klik op het overzicht in vrije modus: dat stukje spelen.
        if resp.clicked() && self.game.mode == Mode::Free
            && let Some(pos) = resp.interact_pointer_pos()
                && over.contains(pos) {
                    let tt = ((pos.x - over.left()) / over.width()) as f64 * dur;
                    if let (Some(i), Some(a)) = (s.map.slice_at_time(tt), &self.game.audio) {
                        let sl = &s.map.slices[i];
                        a.play_seconds(sl.start, sl.end, true);
                    }
                }

        // Noot-baan.
        let lane = Rect::from_min_max(Pos2::new(rect.left() + 10.0, over.bottom() + 18.0), Pos2::new(rect.right() - 10.0, rect.bottom() - 8.0));
        p.rect_filled(lane, 8.0, Color32::from_rgb(22, 24, 32));
        let hit_x = lane.left() + lane.width() * 0.12;
        let pps = 260.0f32; // pixels per seconde
        p.line_segment([Pos2::new(hit_x, lane.top() + 2.0), Pos2::new(hit_x, lane.bottom() - 2.0)], Stroke::new(3.0, Color32::from_white_alpha(160)));
        let cy = lane.center().y;
        let r = (lane.height() * 0.36).min(16.0);
        let g = &self.game;
        match g.mode {
            Mode::Song | Mode::Follow => {
                if g.finished {
                    return;
                }
                // Zonder lopend ritme: stippen op hun onderlinge afstand vanaf de lijn.
                let base_start = s.map.slices.get(g.cursor).map(|x| x.start).unwrap_or(0.0);
                let first_dt = g.expected_time(g.cursor).map(|e| e - now).unwrap_or(0.0);
                for i in g.cursor..(g.cursor + 40).min(s.map.slices.len()) {
                    let sl = &s.map.slices[i];
                    let dt = first_dt + (sl.start - base_start);
                    let x = hit_x + dt as f32 * pps;
                    if x > lane.right() + r {
                        break;
                    }
                    let grp = &s.map.groups[sl.group];
                    let c = theme::led(grp.color);
                    let w = (sl.duration() as f32 * pps).max(4.0);
                    p.rect_filled(Rect::from_min_size(Pos2::new(x, cy - 3.0), Vec2::new(w - 2.0, 6.0)), 3.0, c.gamma_multiply(0.35));
                    let big = i == g.cursor;
                    let rr = if big { r * 1.15 } else { r * 0.85 };
                    p.circle_filled(Pos2::new(x, cy), rr, if big { Color32::WHITE } else { c });
                    p.circle_stroke(Pos2::new(x, cy), rr, Stroke::new(2.0, c));
                    let label = if grp.page != g.page { format!("p{} {}", grp.page + 1, pad_view::pad_name(grp.pad)) } else { pad_view::pad_name(grp.pad) };
                    p.text(Pos2::new(x, cy), Align2::CENTER_CENTER, label, FontId::proportional(rr * 0.7), Color32::BLACK);
                }
            }
            Mode::Rhythm => {
                for tg in g.targets.iter().filter(|tg| tg.judged.is_none()) {
                    let dt = tg.time - t;
                    let x = hit_x + dt as f32 * pps;
                    if x < lane.left() - r {
                        continue;
                    }
                    if x > lane.right() + r {
                        break;
                    }
                    let c = theme::led(tg.color);
                    p.circle_filled(Pos2::new(x, cy), r * 0.9, c);
                    p.text(Pos2::new(x, cy), Align2::CENTER_CENTER, pad_view::pad_name(tg.pad), FontId::proportional(r * 0.6), Color32::BLACK);
                }
            }
            Mode::Free => {
                p.text(lane.center(), Align2::CENTER_CENTER, "Vrij spelen: klik op de golf of de pads om stukjes te horen", FontId::proportional(13.0), theme::MUTED);
            }
        }
    }
}

fn hover_help(p: Pad) -> String {
    if let Some(i) = p.top_index() {
        return match i {
            0 => "↺ Opnieuw beginnen".into(),
            1 => "▶ Start / pauze".into(),
            2 => "⏮ Vorig liedje".into(),
            3 => "⏭ Volgend liedje".into(),
            k => format!("Modus: {}", Mode::ALL[(k - 4) as usize].name()),
        };
    }
    if let Some(i) = p.right_index() {
        return format!("Pagina {}", i + 1);
    }
    if p.is_grid() {
        return format!("Pad {}", pad_view::pad_name(p));
    }
    "Logo".into()
}
