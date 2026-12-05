//! Speelscherm: virtuele Launchpad, modus, moeilijkheid, score, looper (Jam) en de baan met wat
//! er aankomt.

use super::App;
use super::pad_view::{self, Guide, PadOptions};
use super::theme::{self, icon};
use crate::device::Pad;
use crate::game::{ButtonAction, Judgement, LoopState, Mode, Quantize};
use crate::song::Difficulty;
use crate::util::fmt_time;
use eframe::egui::{self, Align2, Color32, CornerRadius, FontId, Pos2, Rect, RichText, Sense, Stroke, Vec2};

pub fn mode_icon(m: Mode) -> &'static str {
    match m {
        Mode::Song => icon::MUSIC,
        Mode::Rhythm => icon::TARGET,
        Mode::Follow => icon::EYE,
        Mode::Free => icon::GRID,
    }
}

/// Wat er op een knop boven/rechts op het scherm staat.
pub fn button_label(a: ButtonAction) -> String {
    match a {
        ButtonAction::None => String::new(),
        ButtonAction::Restart => icon::RESTART.into(),
        ButtonAction::PlayPause => icon::PLAY.into(),
        ButtonAction::Stop => icon::STOP.into(),
        ButtonAction::PrevSong => icon::PREV.into(),
        ButtonAction::NextSong => icon::NEXT.into(),
        ButtonAction::Mode(m) => mode_icon(m).into(),
        ButtonAction::NextMode => icon::SYNC.into(),
        ButtonAction::LoopsMute => icon::VOLUME.into(),
        ButtonAction::LoopsClear => icon::DELETE.into(),
        ButtonAction::Metronome => icon::METRONOME.into(),
        ButtonAction::Demo => icon::BOLT.into(),
        other => other.short(),
    }
}

impl App {
    pub(super) fn play_view(&mut self, ui: &mut egui::Ui) {
        let now = self.now();
        if self.game.song.is_none() && self.load_job.is_none() {
            theme::empty_state(ui, icon::GAME, "Nog geen liedje geladen", "Dubbelklik een liedje in de bibliotheek, of sleep er een in dit venster.");
            ui.add_space(14.0);
            ui.vertical_centered(|ui| {
                if theme::primary_button(ui, icon::LIBRARY, "Naar de bibliotheek").clicked() {
                    self.tab = super::Tab::Library;
                }
            });
            return;
        }
        let avail = ui.available_size();
        let lane_h = 116.0;
        let side_w = (avail.x * 0.4).clamp(330.0, 480.0);
        let pad_size = (avail.y - lane_h - 36.0).min(avail.x - side_w - 32.0).clamp(240.0, 720.0);

        ui.horizontal_top(|ui| {
            // ---- Virtuele Launchpad ----
            ui.vertical(|ui| {
                let guides = self.guides(now);
                let jam = self.game.mode == Mode::Free;
                let top: [String; 8] = std::array::from_fn(|i| button_label(self.game.buttons.top(jam)[i]));
                let right: [String; 8] = std::array::from_fn(|i| self.right_label(i));
                let top_refs: [&str; 8] = std::array::from_fn(|i| top[i].as_str());
                let right_refs: [&str; 8] = std::array::from_fn(|i| right[i].as_str());
                let opts = PadOptions { guides: &guides, top_icons: Some(top_refs), right_labels: Some(right_refs), ..Default::default() };
                let frame = self.screen_frame.clone();
                let r = pad_view::launchpad(ui, &frame, pad_size, &mut self.pad_state, &opts);
                self.feed_pad_response(&r);
                ui.add_space(6.0);
                // Alleen bij aanwijzen: wat deze knop/pad is.
                let help = r.hovered.map(|h| self.hover_help(h)).unwrap_or_default();
                ui.label(theme::small_label(if help.is_empty() { " ".to_string() } else { help }));
            });
            ui.add_space(24.0);
            // ---- Rechterkant ----
            ui.vertical(|ui| {
                ui.set_width(ui.available_width().min(side_w + 140.0));
                egui::ScrollArea::vertical().id_salt("play_side").max_height(pad_size + 24.0).auto_shrink([false, true]).show(ui, |ui| {
                    self.song_header(ui);
                    ui.add_space(18.0);
                    self.mode_picker(ui, now);
                    ui.add_space(14.0);
                    if self.game.finished && self.game.song.is_some() {
                        self.results(ui);
                    } else if self.game.mode == Mode::Free {
                        self.looper_card(ui, now);
                    } else {
                        self.stats_card(ui, now);
                    }
                });
            });
        });
        ui.add_space(12.0);
        self.note_lane(ui, now, lane_h);
    }

    fn right_label(&self, i: usize) -> String {
        let jam = self.game.mode == Mode::Free;
        let a = self.game.buttons.right(jam)[i];
        // In Ritme/Volg is de rechterkolom een VU-meter.
        if self.cfg.show.vu_meter && matches!(self.game.mode, Mode::Rhythm | Mode::Follow) {
            return String::new();
        }
        if let ButtonAction::Page(p) = a {
            let pages = self.game.song.as_ref().map(|s| s.map.pages).unwrap_or(1);
            if p >= pages || pages <= 1 {
                return String::new();
            }
        }
        button_label(a)
    }

    fn hover_help(&self, p: Pad) -> String {
        let jam = self.game.mode == Mode::Free;
        if let Some(i) = p.top_index() {
            return self.game.buttons.top(jam)[i as usize].name();
        }
        if let Some(i) = p.right_index() {
            return self.game.buttons.right(jam)[i as usize].name();
        }
        if p.is_grid() {
            if let Some(s) = &self.game.song
                && let Some(k) = s.map.kit_pad_at(p)
                && let Some(kp) = s.map.kit.as_ref().and_then(|kit| kit.pads.get(k))
            {
                return format!("Drum: {}", kp.name);
            }
            return format!("Pad {}", pad_view::pad_name(p));
        }
        "Logo".into()
    }

    /// Volg-stippen voor het scherm.
    fn guides(&self, now: f64) -> Vec<Guide> {
        let g = &self.game;
        let Some(s) = &g.song else { return Vec::new() };
        let mut out = Vec::new();
        if let Mode::Song | Mode::Follow = g.mode
            && !g.finished
        {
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
            // Drumklappen die eraan komen.
            for (pad, color, dt) in g.upcoming_kit(now) {
                out.push(Guide { pad, progress: 1.0 - (dt as f32 / 0.7).clamp(0.0, 1.0), color: theme::led(color) });
            }
        }
        out
    }

    fn song_header(&mut self, ui: &mut egui::Ui) {
        let tex = match (&self.current_path, self.cfg.show_covers) {
            (Some(p), true) => self.covers.get(&self.ctx, p),
            _ => None,
        };
        match &self.game.song {
            Some(s) => {
                let now = self.now();
                let rec = self.game.session_running();
                let mut toggle = false;
                let mixing = self.wav_job.is_some();
                ui.horizontal(|ui| {
                    theme::cover(ui, tex.as_ref(), 64.0, theme::FAINT());
                    ui.add_space(6.0);
                    ui.vertical(|ui| {
                        ui.add_space(6.0);
                        ui.label(theme::title(&s.track.title));
                        let artist = if s.track.artist.is_empty() { String::new() } else { format!("{} · ", s.track.artist) };
                        ui.label(theme::dim(format!("{artist}{:.0} BPM · {}", s.analysis.bpm, fmt_time(s.analysis.duration))));
                    });
                    // Alles wat je speelt opnemen en als WAV bewaren.
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if mixing {
                            ui.add(egui::Spinner::new().size(14.0).color(theme::MUTED()));
                        } else if let Some(t0) = rec {
                            if theme::record_button(ui, &format!("Stop · {}", fmt_time(now - t0)), true, now).clicked() {
                                toggle = true;
                            }
                        } else {
                            let (r, resp) = ui.allocate_exact_size(Vec2::splat(36.0), Sense::click());
                            ui.painter().circle_filled(r.center(), 18.0, if resp.hovered() { theme::PRESSED() } else { theme::HOVER() });
                            ui.painter().circle_filled(r.center(), 6.5, theme::REC);
                            if resp.on_hover_text("Sessie opnemen als WAV").clicked() {
                                toggle = true;
                            }
                        }
                    });
                });
                if toggle {
                    if rec.is_some() {
                        self.finish_session(now);
                    } else {
                        self.game.start_session(now);
                    }
                }
                ui.add_space(12.0);
                self.versions_bar(ui);
                ui.add_space(12.0);
                self.transport(ui, now);
            }
            None => {
                ui.horizontal(|ui| {
                    ui.add(egui::Spinner::new().color(theme::MUTED()));
                    ui.label(theme::dim("Liedje wordt geladen en geanalyseerd…"));
                });
            }
        }
    }

    /// Starten, pauzeren en stoppen, met de voortgang (klik = beginnen bij dat deel).
    fn transport(&mut self, ui: &mut egui::Ui, now: f64) {
        let Some(dur) = self.game.song.as_ref().map(|s| s.analysis.duration.max(0.1)) else { return };
        let t = self.game.song_time(now).max(0.0);
        theme::card(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                let playing = self.game.running && !self.game.paused;
                if theme::round_button(ui, if playing { icon::PAUSE } else { icon::PLAY }, if playing { "Pauze (spatie)" } else { "Start (spatie)" }, 38.0).clicked() {
                    self.game.toggle_pause(now);
                }
                if theme::icon_button(ui, icon::RESTART, "Opnieuw (R)").clicked() {
                    self.game.start(now);
                }
                if theme::icon_button(ui, icon::STOP, "Stop (Esc)").clicked() {
                    self.game.stop();
                }
                if let Some(p) = self.current_path.clone() {
                    let fav = self.cfg.is_favorite(&p);
                    if theme::icon_button_sized(ui, if fav { icon::HEART_FILL } else { icon::HEART }, if fav { "Uit favorieten" } else { "Aan favorieten toevoegen" }, 32.0, fav).clicked() {
                        self.cfg.toggle_favorite(&p);
                        self.filter_dirty = true;
                    }
                }
                ui.add_space(6.0);
                ui.label(RichText::new(fmt_time(t)).size(11.5).color(theme::FAINT()));
                let bar_w = (ui.available_width() - 52.0).max(60.0);
                let frac = (t / dur) as f32;
                let r = theme::progress_bar(ui, bar_w, frac, theme::TEXT());
                if r.clicked()
                    && self.game.mode != Mode::Free
                    && let Some(pos) = r.interact_pointer_pos()
                {
                    let tt = ((pos.x - r.rect.left()) / r.rect.width()) as f64 * dur;
                    let sec = self.game.song.as_ref().and_then(|s| s.analysis.section_at_bar(s.analysis.bar_at(tt)));
                    if let Some(sec) = sec {
                        self.game.start_from(sec, now);
                    }
                }
                ui.label(RichText::new(fmt_time(dur)).size(11.5).color(theme::FAINT()));
            });
        });
    }

    fn mode_picker(&mut self, ui: &mut egui::Ui, now: f64) {
        ui.label(theme::overline("Modus"));
        ui.add_space(4.0);
        let w = ((ui.available_width() - 8.0) / 2.0).max(150.0);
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
        ui.add_space(14.0);
        // ---- Opties: korte rijen, label links en bediening rechts ----
        let mut changed = false;
        theme::card(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 4.0;
            opt_row(ui, "Niveau", |ui| {
                let names: Vec<&str> = Difficulty::ALL.iter().map(|d| d.name()).collect();
                let tips: Vec<&str> = Difficulty::ALL.iter().map(|d| d.slice_description()).collect();
                let cur = Difficulty::ALL.iter().position(|d| *d == self.game.difficulty).unwrap_or(0);
                if let Some(i) = theme::segmented(ui, &names, cur, &tips) {
                    self.set_difficulty(Difficulty::ALL[i]);
                }
            });
            if self.game.mode != Mode::Free {
                opt_row(ui, "Hulp op de Launchpad", |ui| {
                    theme::toggle(ui, &mut self.cfg.game.pad_hints).on_hover_text("Je Launchpad blijft donker; alleen de pad die eraan komt wordt steeds feller. Druk als hij het felst is.");
                });
                opt_row(ui, "Demo", |ui| {
                    let mut demo = self.game.autoplay;
                    if theme::toggle(ui, &mut demo).on_hover_text("De computer speelt het voor").changed() {
                        self.game.autoplay = demo;
                        if demo && !self.game.running {
                            self.game.start(now);
                        }
                    }
                });
                // Begin bij een deel (oefenen).
                if let Some(s) = &self.game.song {
                    let secs: Vec<(usize, String)> =
                        s.analysis.sections.iter().enumerate().map(|(i, sec)| (i, format!("{} · {}", sec.name, fmt_time(s.analysis.bars.get(sec.start_bar).copied().unwrap_or(0.0))))).collect();
                    let mut pick: Option<Option<usize>> = None;
                    let cur = self.game.section;
                    let cur_name = cur.and_then(|c| secs.iter().find(|(i, _)| *i == c)).map(|(_, n)| n.clone()).unwrap_or_else(|| "Hele liedje".into());
                    opt_row(ui, "Oefenen", |ui| {
                        egui::ComboBox::from_id_salt("start_from").width(180.0).selected_text(cur_name).show_ui(ui, |ui| {
                            if ui.selectable_label(cur.is_none(), "Hele liedje").clicked() {
                                pick = Some(None);
                            }
                            for (i, name) in &secs {
                                if ui.selectable_label(cur == Some(*i), name).clicked() {
                                    pick = Some(Some(*i));
                                }
                            }
                        });
                    });
                    match pick {
                        Some(Some(i)) => self.game.start_from(i, now),
                        Some(None) => {
                            self.game.section = None;
                            self.game.loop_section = false;
                            self.game.stop();
                        }
                        None => {}
                    }
                    if self.game.section.is_some() {
                        opt_row(ui, "Deel herhalen", |ui| {
                            theme::toggle(ui, &mut self.game.loop_section).on_hover_text("Na het deel meteen weer vanaf het begin ervan");
                        });
                    }
                }
            }
            // Drumkit-opties direct bij het spelen.
            if let Some(kit) = self.game.song.as_mut().and_then(|s| s.map.kit.as_mut())
                && self.game.mode != Mode::Rhythm
            {
                opt_row(ui, "Ik speel de drums", |ui| {
                    let mut me = !kit.auto_drums;
                    if theme::toggle(ui, &mut me).on_hover_text("Uit = de computer speelt de drums mee").changed() {
                        kit.auto_drums = !me;
                        changed = true;
                    }
                });
                opt_row(ui, "Drums aanwijzen", |ui| {
                    if theme::toggle(ui, &mut kit.guide_hits).changed() {
                        changed = true;
                    }
                });
            }
        });
        if changed && let Some(s) = &self.game.song {
            crate::song::map::save(&s.key, &s.map);
        }
    }

    fn stats_card(&mut self, ui: &mut egui::Ui, now: f64) {
        let g = &self.game;
        theme::card(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                let stat = |ui: &mut egui::Ui, label: &str, value: String| {
                    ui.vertical(|ui| {
                        ui.label(theme::overline(label));
                        ui.label(RichText::new(value).size(28.0).family(theme::semibold()).color(theme::TEXT()));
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
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 14.0;
                for j in Judgement::ALL {
                    theme::dot_label(ui, theme::led(j.color()).gamma_multiply(0.8), format!("{} {}", cap(j.name()), g.stats.counts[j as usize]));
                }
                if matches!(g.mode, Mode::Song | Mode::Follow) {
                    theme::dot_label(ui, theme::FAINT(), format!("Fout {}", g.stats.wrong));
                }
            });
            if let Some(s) = &g.song {
                if s.map.kit.as_ref().is_some_and(|k| !k.auto_drums) && g.mode != Mode::Rhythm {
                    let (hit, miss) = g.drum_stats;
                    let pct = if hit + miss > 0 { hit as f32 / (hit + miss) as f32 * 100.0 } else { 0.0 };
                    ui.add_space(4.0);
                    theme::dot_label(ui, theme::WARN, format!("Drums: {hit} raak · {miss} gemist · {pct:.0}%"));
                }
                let (done, total) = match g.mode {
                    Mode::Song | Mode::Follow => (g.cursor, s.map.slices.len()),
                    Mode::Rhythm => (g.targets.iter().filter(|t| t.judged.is_some()).count(), g.targets.len()),
                    Mode::Free => (0, 0),
                };
                if total > 0 {
                    ui.add_space(8.0);
                    ui.add(egui::ProgressBar::new(done as f32 / total as f32).desired_height(4.0).fill(theme::ACCENT()));
                }
                if let Some(best) = self.scores.get(&s.key, g.mode, g.difficulty) {
                    ui.add_space(4.0);
                    ui.label(theme::small_label(format!("Beste: {} · {} · max combo {}", best.score, best.grade, best.max_combo)));
                }
            }
        });
    }

    /// Jam: vier loopsporen, metronoom en kwantiseren.
    fn looper_card(&mut self, ui: &mut egui::Ui, now: f64) {
        theme::card(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.label(theme::strong(theme::icon_text(icon::LOOP, "Looper")).size(15.0));
                theme::info(ui, "Op de Launchpad: knoppen rechts = loop 1–4, dempen en metronoom (aan te passen in Instellingen → Knoppen)");
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    // Maatteller: vier tellen.
                    let phase = self.game.looper.bar_phase(now);
                    for k in (0..4).rev() {
                        let (r, _) = ui.allocate_exact_size(Vec2::splat(12.0), Sense::hover());
                        let on = phase.is_some_and(|(_, b)| b == k);
                        let col = if on { if k == 0 { theme::ACCENT() } else { theme::TEXT() } } else { theme::HOVER() };
                        ui.painter().circle_filled(r.center(), 4.5, col);
                    }
                    ui.label(theme::small_label(format!("{:.0} BPM", self.game.looper.bpm)));
                });
            });
            ui.add_space(8.0);
            for i in 0..4 {
                let (state, prog, bars, n) = {
                    let t = &self.game.looper.tracks[i];
                    (t.state, t.progress(now), t.bars, t.events.len())
                };
                ui.horizontal(|ui| {
                    // Grote knop met de toestand.
                    let (icon_s, col, tip) = match state {
                        LoopState::Empty => (icon::RECORD, theme::REC, "Opnemen (start direct of op de volgende maat)"),
                        LoopState::Armed => (icon::RECORD, theme::WARN, "Wacht op de maat… klik om te annuleren"),
                        LoopState::Recording => (icon::STOP, theme::REC, "Stop opnemen: de loop speelt meteen"),
                        LoopState::Playing => (icon::VOLUME, theme::ACCENT(), "Dempen"),
                        LoopState::Muted => (icon::PLAY, theme::MUTED(), "Weer aan"),
                    };
                    let (r, resp) = ui.allocate_exact_size(Vec2::splat(36.0), Sense::click());
                    let blink = matches!(state, LoopState::Armed | LoopState::Recording) && ((now * 4.0).sin() > 0.0);
                    let fill = match state {
                        LoopState::Recording if blink => theme::REC,
                        LoopState::Playing => theme::ACCENT_DIM(),
                        _ if resp.hovered() => theme::HOVER(),
                        _ => theme::PANEL(),
                    };
                    ui.painter().circle_filled(r.center(), 18.0, fill);
                    if state == LoopState::Playing || state == LoopState::Muted {
                        // Voortgangsring.
                        let pts: Vec<Pos2> = (0..=48)
                            .map(|k| {
                                let a = -std::f32::consts::FRAC_PI_2 + prog * std::f32::consts::TAU * k as f32 / 48.0;
                                r.center() + Vec2::new(a.cos(), a.sin()) * 17.0
                            })
                            .collect();
                        ui.painter().add(egui::Shape::line(pts, Stroke::new(2.0, col)));
                    }
                    let icol = if state == LoopState::Recording && blink { Color32::WHITE } else { col };
                    ui.painter().text(r.center(), Align2::CENTER_CENTER, icon_s, FontId::proportional(14.0), icol);
                    if resp.on_hover_text(tip).clicked() {
                        self.game.looper.press(i, now);
                    }
                    ui.vertical(|ui| {
                        ui.add_space(2.0);
                        ui.label(theme::strong(format!("Loop {}", i + 1)));
                        let desc = match state {
                            LoopState::Empty => "Leeg".to_string(),
                            LoopState::Armed => "Klaar om op te nemen".to_string(),
                            LoopState::Recording => format!("Opnemen… {n} drukken"),
                            LoopState::Playing => format!("{bars} maat{} · {n} drukken", if bars == 1 { "" } else { "en" }),
                            LoopState::Muted => "Gedempt".to_string(),
                        };
                        ui.label(theme::small_label(desc));
                    });
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.add_enabled_ui(state != LoopState::Empty, |ui| {
                            if theme::icon_button_sized(ui, icon::DELETE, "Loop wissen", 28.0, false).clicked() {
                                self.game.looper.clear(i);
                            }
                        });
                    });
                });
                ui.add_space(4.0);
            }
            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                let met = self.game.looper.metronome;
                if theme::pill(ui, &theme::icon_text(icon::METRONOME, "Metronoom"), met).clicked() {
                    self.game.looper.toggle_metronome(now);
                }
                let any = self.game.looper.tracks.iter().any(|t| t.state != LoopState::Empty);
                ui.add_enabled_ui(any, |ui| {
                    if theme::button(ui, icon::VOLUME, "Alles dempen").clicked() {
                        self.game.looper.toggle_all();
                    }
                    if theme::button(ui, icon::DELETE, "Alles wissen").clicked() {
                        self.game.looper.clear_all();
                        if let Some(a) = &self.game.audio {
                            a.stop_all();
                        }
                    }
                });
            });
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.label(theme::overline("Op de maat leggen"));
                let names: Vec<&str> = Quantize::ALL.iter().map(|q| q.name()).collect();
                let cur = Quantize::ALL.iter().position(|q| *q == self.game.looper.quantize).unwrap_or(0);
                if let Some(i) = theme::segmented(ui, &names, cur, &[]) {
                    self.game.looper.quantize = Quantize::ALL[i];
                }
            });
            let any_empty = self.game.looper.tracks.iter().all(|t| t.state == LoopState::Empty);
            if any_empty {
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    ui.label(theme::overline("Tempo"));
                    let mut bpm = self.game.looper.bpm;
                    if ui.add(egui::DragValue::new(&mut bpm).range(40.0..=260.0).speed(0.5).suffix(" BPM")).changed() {
                        self.game.looper.set_tempo(bpm);
                    }
                    if let Some(s) = &self.game.song
                        && ui.small_button("Liedje").on_hover_text("Tempo van het liedje").clicked()
                    {
                        self.game.looper.set_tempo(s.analysis.bpm);
                    }
                });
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
                    ui.label(RichText::new(grade).size(56.0).family(theme::semibold()).color(theme::ACCENT()));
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
                let (hit, miss) = g.drum_stats;
                if hit + miss > 0 {
                    ui.label(theme::small_label(format!("Drums: {hit} van de {} geraakt.", hit + miss)));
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
        p.rect_filled(rect, CornerRadius::same(theme::CARD_RADIUS), theme::RAISED());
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
            let c = if played { theme::TEXT().gamma_multiply(0.85) } else { theme::BORDER_STRONG() };
            p.line_segment([Pos2::new(x, over.center().y - h), Pos2::new(x, over.center().y + h)], Stroke::new(1.2, c));
        }
        let px = over.left() + (t.clamp(0.0, dur) / dur) as f32 * over.width();
        p.line_segment([Pos2::new(px, over.top() - 2.0), Pos2::new(px, over.bottom() + 3.0)], Stroke::new(1.5, theme::ACCENT()));
        // Klik op het overzicht: in Jam dat stukje horen, anders vanaf dat deel beginnen.
        if resp.clicked()
            && let Some(pos) = resp.interact_pointer_pos()
            && over.expand(4.0).contains(pos)
        {
            let tt = ((pos.x - over.left()) / over.width()) as f64 * dur;
            if self.game.mode == Mode::Free {
                if let (Some(i), Some(a)) = (s.map.slice_at_time(tt), &self.game.audio) {
                    let sl = &s.map.slices[i];
                    a.play_seconds(sl.start, sl.end, true);
                }
            } else if let Some(sec) = s.analysis.section_at_bar(s.analysis.bar_at(tt)) {
                self.game.start_from(sec, now);
                return;
            }
        }

        // Noot-baan.
        let lane = Rect::from_min_max(Pos2::new(rect.left() + 14.0, over.bottom() + 14.0), Pos2::new(rect.right() - 14.0, rect.bottom() - 10.0));
        p.rect_filled(lane, CornerRadius::same(8), theme::PANEL());
        let hit_x = lane.left() + lane.width() * 0.12;
        let pps = 260.0f32; // pixels per seconde
        p.line_segment([Pos2::new(hit_x, lane.top() + 3.0), Pos2::new(hit_x, lane.bottom() - 3.0)], Stroke::new(2.0, theme::TEXT().gamma_multiply(0.6)));
        let cy = lane.center().y;
        let r = (lane.height() * 0.36).min(15.0);
        let g = &self.game;
        match g.mode {
            Mode::Song | Mode::Follow => {
                if g.finished {
                    return;
                }
                let base_start = s.map.slices.get(g.cursor).map(|x| x.start).unwrap_or(0.0);
                // Druk je niet, dan blijft het liedje stil: de volgende stip wacht dan op de lijn
                // in plaats van eroverheen te schuiven.
                let first_dt = g.expected_time(g.cursor).map(|e| (e - now).max(0.0)).unwrap_or(0.0);
                // Drumklappen als kleine streepjes onderin.
                if let Some(kit) = &s.map.kit
                    && kit.guide_hits
                    && !kit.auto_drums
                {
                    let st = g.song_time(now);
                    for h in kit.hits.iter().filter(|h| h.time >= st - 0.2).take(80) {
                        let x = hit_x + ((h.time - st) as f32) * pps;
                        if x > lane.right() {
                            break;
                        }
                        let c = kit.pads.get(h.pad).map(|k| theme::led(k.color)).unwrap_or(theme::MUTED());
                        p.rect_filled(Rect::from_center_size(Pos2::new(x, lane.bottom() - 6.0), Vec2::new(3.0, 6.0)), 1.0, c);
                    }
                }
                for i in g.cursor..(g.cursor + 40).min(s.map.slices.len()) {
                    let sl = &s.map.slices[i];
                    let dt = first_dt + (sl.start - base_start);
                    let x = hit_x + dt as f32 * pps;
                    if x > lane.right() + r {
                        break;
                    }
                    let grp = &s.map.groups[sl.group];
                    if !grp.placed() {
                        // Speelt vanzelf: geen noot om te raken.
                        continue;
                    }
                    let c = theme::led(grp.color);
                    let w = (sl.duration() as f32 * pps).max(4.0);
                    p.rect_filled(Rect::from_min_size(Pos2::new(x, cy - 2.0), Vec2::new(w - 2.0, 4.0)), 2.0, c.gamma_multiply(0.3));
                    let big = i == g.cursor;
                    let rr = if big { r } else { r * 0.8 };
                    p.circle_filled(Pos2::new(x, cy), rr, c);
                    if big {
                        p.circle_stroke(Pos2::new(x, cy), rr + 2.5, Stroke::new(2.0, theme::TEXT()));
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
                // Loops als balkjes met een loper.
                let lp = &g.looper;
                let rows: Vec<(usize, f32, LoopState)> = lp.tracks.iter().enumerate().filter(|(_, t)| t.state != LoopState::Empty).map(|(i, t)| (i, t.progress(now), t.state)).collect();
                if rows.is_empty() {
                    p.text(lane.center(), Align2::CENTER_CENTER, "Speel vrij · loops met de knoppen rechts", FontId::proportional(12.5), theme::FAINT());
                } else {
                    let h = (lane.height() - 8.0) / 4.0;
                    for (i, prog, state) in rows {
                        let y = lane.top() + 4.0 + i as f32 * h;
                        let bar = Rect::from_min_size(Pos2::new(lane.left() + 70.0, y + h * 0.3), Vec2::new(lane.width() - 84.0, h * 0.4));
                        p.text(Pos2::new(lane.left() + 10.0, y + h / 2.0), Align2::LEFT_CENTER, format!("Loop {}", i + 1), FontId::proportional(11.5), theme::MUTED());
                        p.rect_filled(bar, CornerRadius::same(4), theme::HOVER());
                        let col = match state {
                            LoopState::Playing => theme::ACCENT(),
                            LoopState::Recording | LoopState::Armed => theme::REC,
                            _ => theme::FAINT(),
                        };
                        let done = Rect::from_min_size(bar.min, Vec2::new(bar.width() * prog, bar.height()));
                        p.rect_filled(done, CornerRadius::same(4), col.gamma_multiply(0.6));
                    }
                }
            }
        }
    }
}

/// Optierij: label links, bediening rechts.
fn opt_row(ui: &mut egui::Ui, label: &str, control: impl FnOnce(&mut egui::Ui)) {
    ui.horizontal(|ui| {
        ui.set_min_height(34.0);
        ui.label(RichText::new(label).color(theme::TEXT()));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), control);
    });
}

/// Kaart voor één speelmodus.
fn mode_card(ui: &mut egui::Ui, m: Mode, selected: bool, width: f32) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(width, 58.0), Sense::click());
    let p = ui.painter();
    let fill = if selected {
        theme::ACCENT_DIM()
    } else if resp.hovered() {
        theme::HOVER()
    } else {
        theme::RAISED()
    };
    p.rect_filled(rect, CornerRadius::same(theme::CARD_RADIUS), fill);
    let ic = Rect::from_center_size(rect.left_center() + Vec2::new(24.0, 0.0), Vec2::splat(30.0));
    p.circle_filled(ic.center(), 15.0, if selected { theme::ACCENT() } else { theme::PANEL() });
    p.text(ic.center(), Align2::CENTER_CENTER, mode_icon(m), FontId::proportional(14.0), if selected { theme::ON_ACCENT } else { theme::MUTED() });
    p.text(rect.left_top() + Vec2::new(48.0, 11.0), Align2::LEFT_TOP, m.name(), FontId::new(14.0, theme::semibold()), theme::TEXT());
    let sub = match m {
        Mode::Song => "Jij bepaalt het tempo",
        Mode::Rhythm => "Op de maat, met score",
        Mode::Follow => "Aanwijzingen op scherm",
        Mode::Free => "Vrij spelen + looper",
    };
    p.text(rect.left_top() + Vec2::new(48.0, 31.0), Align2::LEFT_TOP, sub, FontId::proportional(12.0), theme::MUTED());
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
