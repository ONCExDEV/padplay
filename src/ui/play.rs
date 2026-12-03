//! Speelscherm: virtuele Launchpad, modus, moeilijkheid, score en de baan met wat er aankomt.

use super::pad_view::{self, Guide, PadOptions};
use super::theme::{self, icon};
use super::App;
use crate::device::Pad;
use crate::game::{Judgement, Mode};
use crate::song::Difficulty;
use crate::util::fmt_time;
use eframe::egui::{self, Align2, Color32, CornerRadius, FontId, Pos2, Rect, RichText, Sense, Stroke, Vec2};

pub const TOP_ICONS: [&str; 8] = [icon::RESTART, icon::PLAY, icon::PREV, icon::NEXT, icon::MUSIC, icon::TARGET, icon::EYE, icon::GRID];

fn mode_icon(m: Mode) -> &'static str {
    match m {
        Mode::Song => icon::MUSIC,
        Mode::Rhythm => icon::TARGET,
        Mode::Follow => icon::EYE,
        Mode::Free => icon::GRID,
    }
}

impl App {
    pub(super) fn play_view(&mut self, ui: &mut egui::Ui) {
        let now = self.now();
        if self.game.song.is_none() && self.load_job.is_none() {
            theme::empty_state(ui, icon::GAME, "Nog geen liedje geladen", "Dubbelklik een liedje in de bibliotheek, of sleep er een in dit venster.");
            ui.add_space(14.0);
            ui.vertical_centered(|ui| {
                if theme::button(ui, icon::LIBRARY, "Naar de bibliotheek").clicked() {
                    self.tab = super::Tab::Library;
                }
            });
            return;
        }
        let avail = ui.available_size();
        let lane_h = 112.0;
        let side_w = (avail.x * 0.36).clamp(320.0, 440.0);
        let pad_size = (avail.y - lane_h - 30.0).min(avail.x - side_w - 32.0).clamp(240.0, 720.0);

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
                ui.add_space(4.0);
                let help = match r.hovered {
                    Some(h) => hover_help(h),
                    None => match self.game.mode {
                        Mode::Follow => "Volg de stip: de ring krimpt tot het moment daar is.".into(),
                        Mode::Song => "Druk op de witte pad. Zwak gekleurd = de pad daarna.".into(),
                        Mode::Rhythm => "Raak de pads op het moment dat ze fel oplichten.".into(),
                        Mode::Free => "Elke gekleurde pad speelt een stukje van het liedje.".into(),
                    },
                };
                ui.label(theme::small_label(help));
            });
            ui.add_space(24.0);
            // ---- Rechterkant ----
            ui.vertical(|ui| {
                ui.set_width(ui.available_width().min(side_w + 120.0));
                self.song_header(ui);
                ui.add_space(16.0);
                self.mode_picker(ui, now);
                ui.add_space(16.0);
                if self.game.finished && self.game.song.is_some() {
                    self.results(ui);
                } else {
                    self.stats_card(ui, now);
                }
            });
        });
        ui.add_space(12.0);
        self.note_lane(ui, now, lane_h);
    }

    fn right_labels(&self) -> [String; 8] {
        let mut out: [String; 8] = Default::default();
        if let Some(s) = &self.game.song
            && s.map.pages > 1
            && self.game.mode != Mode::Rhythm
        {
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
                ui.label(theme::title(&s.track.title).size(24.0));
                let artist = if s.track.artist.is_empty() { String::new() } else { format!("{} · ", s.track.artist) };
                ui.label(theme::dim(format!(
                    "{artist}{:.0} BPM · {} · {} stukjes op {} pads",
                    s.analysis.bpm,
                    fmt_time(s.analysis.duration),
                    s.map.slices.len(),
                    s.map.groups.len()
                )));
                ui.add_space(6.0);
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(6.0, 6.0);
                    let mut seen = Vec::new();
                    for sec in &s.analysis.sections {
                        if seen.contains(&sec.label) {
                            continue;
                        }
                        seen.push(sec.label);
                        let c = theme::led(s.map.label_colors.get(sec.label).copied().unwrap_or_default());
                        theme::chip(ui, c, &sec.name);
                    }
                });
            }
            None => {
                ui.horizontal(|ui| {
                    ui.add(egui::Spinner::new().color(theme::MUTED));
                    ui.label(theme::dim("Liedje wordt geladen en geanalyseerd…"));
                });
            }
        }
    }

    fn mode_picker(&mut self, ui: &mut egui::Ui, now: f64) {
        ui.label(theme::overline("Modus"));
        ui.add_space(4.0);
        let w = ((ui.available_width() - 8.0) / 2.0).max(140.0);
        let mut chosen = None;
        egui::Grid::new("modes").spacing(Vec2::new(8.0, 8.0)).show(ui, |ui| {
            for (k, m) in Mode::ALL.iter().enumerate() {
                let sel = self.game.mode == *m;
                if mode_card(ui, *m, sel, w).on_hover_text(format!("{} (F{})", m.description(), k + 1)).clicked() {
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
        ui.add_space(12.0);
        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                ui.label(theme::overline("Moeilijkheid"));
                ui.add_space(2.0);
                let names: Vec<&str> = Difficulty::ALL.iter().map(|d| d.name()).collect();
                let tips: Vec<&str> = Difficulty::ALL.iter().map(|d| d.slice_description()).collect();
                let cur = Difficulty::ALL.iter().position(|d| *d == self.game.difficulty).unwrap_or(0);
                if let Some(i) = theme::segmented(ui, &names, cur, &tips) {
                    self.set_difficulty(Difficulty::ALL[i]);
                }
            });
            ui.add_space(8.0);
            ui.vertical(|ui| {
                ui.label(theme::overline("Demo"));
                ui.add_space(2.0);
                let demo = self.game.autoplay;
                let enabled = self.game.song.is_some() && self.game.mode != Mode::Free;
                ui.add_enabled_ui(enabled, |ui| {
                    if theme::segmented(ui, &["Uit", "Aan"], demo as usize, &["", "Laat de computer het voordoen"]).is_some() {
                        self.game.autoplay = !demo;
                        if self.game.autoplay && !self.game.running {
                            self.game.start(now);
                        }
                    }
                });
            });
        });
    }

    fn stats_card(&mut self, ui: &mut egui::Ui, now: f64) {
        let g = &self.game;
        theme::card(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                let stat = |ui: &mut egui::Ui, label: &str, value: String| {
                    ui.vertical(|ui| {
                        ui.label(theme::overline(label));
                        ui.label(RichText::new(value).size(28.0).family(theme::semibold()).color(theme::TEXT));
                    });
                };
                stat(ui, "Score", format!("{}", g.stats.score));
                ui.add_space(18.0);
                stat(ui, "Combo", format!("{}×", g.stats.combo));
                ui.add_space(18.0);
                stat(ui, "Nauwkeurig", format!("{:.0}%", g.stats.accuracy() * 100.0));
                // Laatste oordeel.
                if let Some((j, t)) = g.last_judgement {
                    let age = (now - t) as f32;
                    if age < 0.8 {
                        let a = 1.0 - age / 0.8;
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.label(RichText::new(j.name()).size(18.0).family(theme::semibold()).color(theme::led(j.color()).gamma_multiply(a)));
                        });
                    }
                }
            });
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 14.0;
                for j in Judgement::ALL {
                    theme::dot_label(ui, theme::led(j.color()).gamma_multiply(0.8), format!("{} {}", cap(j.name()), g.stats.counts[j as usize]));
                }
                if matches!(g.mode, Mode::Song | Mode::Follow) {
                    theme::dot_label(ui, theme::FAINT, format!("Fout {}", g.stats.wrong));
                }
            });
            if let Some(s) = &g.song {
                let (done, total) = match g.mode {
                    Mode::Song | Mode::Follow => (g.cursor, s.map.slices.len()),
                    Mode::Rhythm => (g.targets.iter().filter(|t| t.judged.is_some()).count(), g.targets.len()),
                    Mode::Free => (0, 0),
                };
                if total > 0 {
                    ui.add_space(8.0);
                    ui.add(egui::ProgressBar::new(done as f32 / total as f32).desired_height(4.0).fill(theme::ACCENT));
                }
                if let Some(best) = self.scores.get(&s.key, g.mode, g.difficulty) {
                    ui.add_space(4.0);
                    ui.label(theme::small_label(format!("Beste: {} · {} · max combo {}", best.score, best.grade, best.max_combo)));
                }
            }
        });
    }

    fn results(&mut self, ui: &mut egui::Ui) {
        let g = &self.game;
        theme::card(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(theme::overline("Resultaat"));
            if g.stats.total() > 0 {
                ui.horizontal(|ui| {
                    let grade = g.stats.grade();
                    ui.label(RichText::new(grade).size(56.0).family(theme::semibold()).color(theme::TEXT));
                    ui.add_space(10.0);
                    ui.vertical(|ui| {
                        ui.add_space(10.0);
                        ui.label(theme::strong(format!("{} punten", g.stats.score)).size(18.0));
                        ui.label(theme::dim(format!("{:.1}% nauwkeurig · max combo {}", g.stats.accuracy() * 100.0, g.stats.max_combo)));
                        if self.new_record {
                            ui.label(RichText::new(theme::icon_text(icon::TROPHY, "Nieuw record")).color(theme::WARN));
                        }
                    });
                });
                if let Some(ms) = g.stats.mean_offset_ms() {
                    let hint = if ms < -25.0 {
                        format!("Je drukte gemiddeld {:.0} ms te vroeg.", -ms)
                    } else if ms > 25.0 {
                        format!("Je drukte gemiddeld {ms:.0} ms te laat.")
                    } else {
                        "Je timing zat netjes in het midden.".into()
                    };
                    ui.label(theme::small_label(hint));
                }
            } else if g.autoplay {
                ui.label(theme::dim("Demo afgelopen."));
            } else {
                ui.label(theme::dim("Liedje afgelopen."));
            }
        });
        let now = self.now();
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            if theme::primary_button(ui, icon::RESTART, "Nog een keer").clicked() {
                self.game.autoplay = false;
                self.game.start(now);
            }
            if theme::button(ui, icon::NEXT, "Volgend liedje").clicked() {
                self.next_song(1, false);
            }
        });
    }

    /// Baan onderaan: golfvorm met delen, plus de aankomende stippen/doelen die naar de lijn schuiven.
    fn note_lane(&mut self, ui: &mut egui::Ui, now: f64, height: f32) {
        let width = ui.available_width();
        let (rect, resp) = ui.allocate_exact_size(Vec2::new(width, height), Sense::click());
        let p = ui.painter_at(rect);
        p.rect(rect, CornerRadius::same(10), theme::RAISED, Stroke::new(1.0, theme::BORDER), egui::StrokeKind::Inside);
        let Some(s) = &self.game.song else { return };
        let dur = s.analysis.duration.max(0.1);
        let t = self.game.song_time(now);
        // Overzicht bovenin (hele liedje).
        let over = Rect::from_min_size(rect.min + Vec2::new(14.0, 10.0), Vec2::new(width - 28.0, 24.0));
        for sec in &s.analysis.sections {
            let a = s.analysis.bars.get(sec.start_bar).copied().unwrap_or(0.0);
            let b = s.analysis.bar_end(sec.end_bar.saturating_sub(1));
            let x0 = over.left() + (a / dur) as f32 * over.width();
            let x1 = over.left() + (b / dur) as f32 * over.width();
            let c = theme::led(s.map.label_colors.get(sec.label).copied().unwrap_or_default());
            p.rect_filled(Rect::from_min_max(Pos2::new(x0, over.bottom() + 1.0), Pos2::new(x1 - 1.0, over.bottom() + 3.0)), 1.0, c.gamma_multiply(0.7));
        }
        let wf = &s.analysis.waveform;
        let n = over.width() as usize / 2;
        for i in 0..n {
            let a = (i as f64 / n as f64 * wf.len() as f64) as usize;
            let b = (((i + 1) as f64 / n as f64) * wf.len() as f64) as usize;
            let v = wf[a.min(wf.len().saturating_sub(1))..b.min(wf.len()).max(a + 1).min(wf.len())].iter().cloned().fold(0.0f32, f32::max);
            let x = over.left() + i as f32 * 2.0;
            let h = (v * over.height() * 0.48).max(0.5);
            let played = (i as f64 / n as f64) * dur < t;
            let c = if played { theme::TEXT.gamma_multiply(0.85) } else { Color32::from_rgb(70, 73, 80) };
            p.line_segment([Pos2::new(x, over.center().y - h), Pos2::new(x, over.center().y + h)], Stroke::new(1.2, c));
        }
        let px = over.left() + (t.clamp(0.0, dur) / dur) as f32 * over.width();
        p.line_segment([Pos2::new(px, over.top() - 2.0), Pos2::new(px, over.bottom() + 3.0)], Stroke::new(1.5, theme::ACCENT));
        // Klik op het overzicht in vrije modus: dat stukje spelen.
        if resp.clicked()
            && self.game.mode == Mode::Free
            && let Some(pos) = resp.interact_pointer_pos()
            && over.contains(pos)
        {
            let tt = ((pos.x - over.left()) / over.width()) as f64 * dur;
            if let (Some(i), Some(a)) = (s.map.slice_at_time(tt), &self.game.audio) {
                let sl = &s.map.slices[i];
                a.play_seconds(sl.start, sl.end, true);
            }
        }

        // Noot-baan.
        let lane = Rect::from_min_max(Pos2::new(rect.left() + 14.0, over.bottom() + 14.0), Pos2::new(rect.right() - 14.0, rect.bottom() - 10.0));
        p.rect_filled(lane, CornerRadius::same(6), theme::SURFACE);
        let hit_x = lane.left() + lane.width() * 0.12;
        let pps = 260.0f32; // pixels per seconde
        p.line_segment([Pos2::new(hit_x, lane.top() + 3.0), Pos2::new(hit_x, lane.bottom() - 3.0)], Stroke::new(2.0, theme::TEXT.gamma_multiply(0.6)));
        let cy = lane.center().y;
        let r = (lane.height() * 0.36).min(15.0);
        let g = &self.game;
        match g.mode {
            Mode::Song | Mode::Follow => {
                if g.finished {
                    return;
                }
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
                    p.rect_filled(Rect::from_min_size(Pos2::new(x, cy - 2.0), Vec2::new(w - 2.0, 4.0)), 2.0, c.gamma_multiply(0.3));
                    let big = i == g.cursor;
                    let rr = if big { r } else { r * 0.8 };
                    p.circle_filled(Pos2::new(x, cy), rr, if big { Color32::WHITE } else { c });
                    if big {
                        p.circle_stroke(Pos2::new(x, cy), rr + 2.0, Stroke::new(1.5, c));
                    }
                    let label = if grp.page != g.page { format!("{}·{}", grp.page + 1, pad_view::pad_name(grp.pad)) } else { pad_view::pad_name(grp.pad) };
                    p.text(Pos2::new(x, cy), Align2::CENTER_CENTER, label, FontId::new(rr * 0.68, theme::semibold()), Color32::BLACK);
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
                    p.circle_filled(Pos2::new(x, cy), r * 0.85, c);
                    p.text(Pos2::new(x, cy), Align2::CENTER_CENTER, pad_view::pad_name(tg.pad), FontId::new(r * 0.6, theme::semibold()), Color32::BLACK);
                }
            }
            Mode::Free => {
                p.text(lane.center(), Align2::CENTER_CENTER, "Vrij spelen: klik op de golfvorm of op de pads om stukjes te horen", FontId::proportional(12.5), theme::FAINT);
            }
        }
    }
}

/// Kaart voor één speelmodus.
fn mode_card(ui: &mut egui::Ui, m: Mode, selected: bool, width: f32) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(width, 54.0), Sense::click());
    let p = ui.painter();
    let fill = if selected {
        theme::ACCENT_DIM
    } else if resp.hovered() {
        theme::HOVER
    } else {
        theme::RAISED
    };
    let stroke = if selected { Stroke::new(1.0, theme::ACCENT) } else { Stroke::new(1.0, theme::BORDER) };
    p.rect(rect, CornerRadius::same(8), fill, stroke, egui::StrokeKind::Inside);
    p.text(rect.left_center() + Vec2::new(18.0, 0.0), Align2::CENTER_CENTER, mode_icon(m), FontId::proportional(17.0), if selected { theme::ACCENT } else { theme::MUTED });
    p.text(rect.left_top() + Vec2::new(38.0, 10.0), Align2::LEFT_TOP, m.name(), FontId::new(14.0, theme::semibold()), theme::TEXT);
    let sub = match m {
        Mode::Song => "Jij bepaalt het tempo",
        Mode::Rhythm => "Op de maat, met score",
        Mode::Follow => "Aanwijzingen op scherm",
        Mode::Free => "Elke pad een stukje",
    };
    p.text(rect.left_top() + Vec2::new(38.0, 29.0), Align2::LEFT_TOP, sub, FontId::proportional(12.0), theme::MUTED);
    resp
}

fn cap(s: &str) -> String {
    if s.len() <= 2 {
        return s.to_string();
    }
    let lower = s.to_lowercase();
    let mut c = lower.chars();
    match c.next() {
        Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
        None => String::new(),
    }
}

fn hover_help(p: Pad) -> String {
    if let Some(i) = p.top_index() {
        return match i {
            0 => "Opnieuw beginnen".into(),
            1 => "Start / pauze".into(),
            2 => "Vorig liedje".into(),
            3 => "Volgend liedje".into(),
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
