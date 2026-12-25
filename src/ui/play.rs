//! Speelscherm: virtuele Launchpad, modus, moeilijkheid, score, looper (Jam) en de baan met wat
//! er aankomt.

use super::App;
use super::pad_view::{self, Guide, PadOptions};
use super::panes::{self, Pane};
use super::theme::{self, icon};
use crate::device::{Pad, Rgb};
use crate::game::{Judgement, LoopState, Mode, Quantize};
use crate::song::Difficulty;
use crate::util::fmt_time;
use eframe::egui::{self, Align2, Color32, CornerRadius, FontId, Pos2, Rect, RichText, Sense, Stroke, Vec2};

/// Rechterkolom van het speelscherm.
const PLAY_SIDE: Pane = Pane { id: "play_side", min: 320.0, max: 760.0, on_right: true };

pub fn mode_icon(m: Mode) -> &'static str {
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
            theme::empty_state(
                ui,
                icon::GAME,
                t!("Nog geen liedje geladen", "No song loaded yet"),
                t!("Dubbelklik een liedje in de bibliotheek, of sleep er een in dit venster.", "Double-click a song in Music, or drag one onto this window."),
            );
            ui.add_space(14.0);
            ui.vertical_centered(|ui| {
                if theme::primary_button(ui, icon::LIBRARY, t!("Naar de bibliotheek", "Go to Music")).clicked() {
                    self.tab = super::Tab::Library;
                }
            });
            return;
        }
        let avail = ui.available_size();
        let lane_h = 116.0;
        let side_w = (avail.x * 0.4).clamp(330.0, 480.0);
        // Rechterkolom: verschuifbaar en inklapbaar; standaard zoals voorheen.
        let pane = PLAY_SIDE;
        let room = avail.x - 240.0 - panes::STRIP_W;
        let panel_w = pane.width(&self.cfg, side_w + 140.0, room);
        let open = pane.is_open(&self.cfg);
        let pad_size =
            if open { (avail.y - lane_h - 36.0).min(avail.x - (panel_w - 140.0).max(0.0) - 32.0) } else { (avail.y - lane_h - 36.0).min(avail.x - panes::STRIP_W - 32.0) }.clamp(240.0, 720.0);

        ui.horizontal_top(|ui| {
            // ---- Virtuele Launchpad ----
            ui.vertical(|ui| {
                let guides = self.guides(now);
                let opts = PadOptions { guides: &guides, ..Default::default() };
                let frame = self.screen_frame.clone();
                let r = pad_view::launchpad(ui, &frame, pad_size, &mut self.pad_state, &opts);
                self.feed_pad_response(&r);
                ui.add_space(6.0);
                // Alleen bij aanwijzen: wat deze knop/pad is.
                let help = r.hovered.map(|h| self.hover_help(h)).unwrap_or_default();
                ui.label(theme::small_label(if help.is_empty() { " ".to_string() } else { help }));
            });
            // Scheiding: slepen, dubbelklik = standaard, pijltje = in-/uitklappen.
            let shown_w = panel_w.min((ui.available_width() - panes::STRIP_W).max(0.0));
            pane.splitter(ui, &mut self.cfg, pad_size + 24.0, shown_w, room);
            // ---- Rechterkant ----
            if open {
                ui.vertical(|ui| {
                    ui.set_width(ui.available_width().min(panel_w));
                    if self.game.song.is_none() {
                        ui.horizontal(|ui| {
                            ui.add(egui::Spinner::new().color(theme::MUTED()));
                            ui.label(theme::dim(t!("Liedje wordt geladen en geanalyseerd…", "Loading and analysing the song…")));
                        });
                        return;
                    }
                    // Inspector met tabs: wat er nu gebeurt (Sessie of Looper) en de Opties.
                    let jam = self.game.mode == Mode::Free;
                    let (session, options) = (t!("Sessie", "Session"), t!("Opties", "Options"));
                    let tabs: &[&str] = if jam { &["Looper", session, options] } else { &[session, options] };
                    let id = egui::Id::unique("play_inspector_tab");
                    let mut tab: usize = ui.data_mut(|d| *d.get_persisted_mut_or_default::<usize>(id.with(jam)));
                    tab = tab.min(tabs.len() - 1);
                    if let Some(i) = theme::tab_strip(ui, tabs, tab, 13.0) {
                        tab = i;
                        ui.data_mut(|d| d.insert_persisted(id.with(jam), i));
                    }
                    theme::hairline(ui);
                    ui.add_space(12.0);
                    egui::ScrollArea::vertical().id_salt(("play_side", jam, tab)).max_height(pad_size - 20.0).auto_shrink([false, true]).show(ui, |ui| match tab + usize::from(!jam) {
                        0 => self.looper_card(ui, now),
                        1 => {
                            self.session_panel(ui, now);
                        }
                        _ => self.play_options(ui, now),
                    });
                });
            }
        });
        ui.add_space(12.0);
        self.note_lane(ui, now, lane_h);
    }

    fn hover_help(&self, p: Pad) -> String {
        let jam = self.game.mode == Mode::Free;
        let action = p.top_index().map(|i| self.game.buttons.top(jam)[i as usize]).or_else(|| p.right_index().map(|i| self.game.buttons.right(jam)[i as usize]));
        if let Some(a) = action {
            let vu = p.right_index().is_some() && self.cfg.show.vu_meter && matches!(self.game.mode, Mode::Rhythm | Mode::Follow);
            let what = if vu { t!("volumemeter", "volume meter").to_string() } else { a.name() };
            return format!("{}: {}", pad_view::edge_name(p), what);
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
            for (k, (si, grp, dt)) in g.upcoming(2, now).into_iter().enumerate() {
                // Bij een akkoord krijgen alle pads die samen gedrukt worden een stip.
                let with = s.map.slices.get(si).map(|sl| sl.with.clone()).unwrap_or_default();
                for grp in std::iter::once(grp).chain(with) {
                    let group = &s.map.groups[grp];
                    if group.page != g.page || !group.placed() {
                        continue;
                    }
                    if k == 1 && g.mode == Mode::Song {
                        break;
                    }
                    let progress = match dt {
                        Some(d) => (1.0 - d / g.approach_time()).clamp(0.0, 1.0) as f32,
                        None => 0.85 + 0.15 * ((now * 4.0).sin() as f32),
                    };
                    let colors = g.settings.guide_colors;
                    let dt = dt.unwrap_or(g.approach_time() * (1.0 - f64::from(progress)));
                    let color = theme::led(colors.color(dt, g.approach_time(), group.color, group.color.lerp(Rgb::WHITE, 0.6)));
                    if k == 0 {
                        out.push(Guide { pad: group.pad, progress, color });
                    } else if g.mode == Mode::Follow {
                        out.push(Guide { pad: group.pad, progress: progress * 0.4, color: color.gamma_multiply(0.5) });
                    }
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

    /// Sessie: afspelen met voortgang, score (of de uitslag) en je spel opnemen als WAV.
    fn session_panel(&mut self, ui: &mut egui::Ui, now: f64) {
        self.transport(ui, now);
        ui.add_space(12.0);
        if self.game.finished {
            self.results(ui);
        } else if self.game.mode != Mode::Free {
            self.stats_card(ui, now);
        }
        ui.add_space(12.0);
        // Alles wat je speelt opnemen en als WAV bewaren.
        let rec = self.game.session_running();
        let mut toggle = false;
        theme::prop_row(ui, t!("Opnemen", "Record"), |ui| {
            if self.wav_job.is_some() {
                ui.add(egui::Spinner::new().size(14.0).color(theme::MUTED()));
                ui.label(theme::small_label(t!("WAV wordt gemaakt…", "Making the WAV…")));
            } else if let Some(t0) = rec {
                if theme::record_button(ui, &format!("Stop · {}", fmt_time(now - t0)), true, now).clicked() {
                    toggle = true;
                }
            } else if theme::button(ui, icon::RECORD, t!("Mijn spel opnemen", "Record my playing"))
                .on_hover_text(t!("Alles wat je speelt opnemen en als WAV bewaren", "Record everything you play and save it as WAV"))
                .clicked()
            {
                toggle = true;
            }
        });
        if toggle {
            if rec.is_some() {
                self.finish_session(now);
            } else {
                self.game.start_session(now);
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
                if theme::round_button(ui, if playing { icon::PAUSE } else { icon::PLAY }, if playing { t!("Pauze (spatie)", "Pause (space)") } else { t!("Start (spatie)", "Start (space)") }, 38.0)
                    .clicked()
                {
                    self.game.toggle_pause(now);
                }
                if theme::icon_button(ui, icon::RESTART, t!("Opnieuw (R)", "Restart (R)")).clicked() {
                    self.game.start(now);
                }
                if theme::icon_button(ui, icon::STOP, "Stop (Esc)").clicked() {
                    self.game.stop();
                }
                if let Some(p) = self.current_path.clone() {
                    let fav = self.cfg.is_favorite(&p);
                    if theme::icon_button_sized(
                        ui,
                        if fav { icon::HEART_FILL } else { icon::HEART },
                        if fav { t!("Uit favorieten", "Remove from favourites") } else { t!("Aan favorieten toevoegen", "Add to favourites") },
                        32.0,
                        fav,
                    )
                    .clicked()
                    {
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

    /// Opties bij het spelen. Modus en niveau staan in de browser links; is die verborgen (klein
    /// venster), dan staan ze hier ook.
    fn play_options(&mut self, ui: &mut egui::Ui, now: f64) {
        let browser_visible = !self.cfg.browser_hidden && ui.ctx().content_rect().width() >= 1000.0;
        // Uitleg van de gekozen modus, in één zin.
        ui.label(RichText::new(self.game.mode.name()).size(13.0).family(theme::semibold()).color(theme::TEXT()));
        ui.label(theme::small_label(self.game.mode.description()));
        ui.add_space(10.0);
        let mut changed = false;
        ui.vertical(|ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 4.0;
            if !browser_visible {
                let mut chosen = None;
                opt_row(ui, t!("Modus", "Mode"), |ui| {
                    egui::ComboBox::from_id_salt("play_mode").icon(theme::caret).width(160.0).selected_text(self.game.mode.name()).show_ui(ui, |ui| {
                        for m in Mode::ALL {
                            if ui.selectable_label(self.game.mode == m, m.name()).clicked() {
                                chosen = Some(m);
                            }
                        }
                    });
                });
                if let Some(m) = chosen {
                    self.game.set_mode(m);
                    self.cfg.mode = m;
                }
            }
            if !browser_visible {
                opt_row(ui, t!("Niveau", "Level"), |ui| {
                    let names: Vec<&str> = Difficulty::ALL.iter().map(|d| d.name()).collect();
                    let tips: Vec<&str> = Difficulty::ALL.iter().map(|d| d.slice_description()).collect();
                    let cur = Difficulty::ALL.iter().position(|d| *d == self.game.difficulty).unwrap_or(0);
                    if let Some(i) = theme::segmented(ui, &names, cur, &tips) {
                        self.set_difficulty(Difficulty::ALL[i]);
                    }
                });
            }
            if self.game.mode != Mode::Free {
                opt_row(ui, t!("Hulp op de Launchpad", "Help on the Launchpad"), |ui| {
                    theme::toggle(ui, &mut self.cfg.game.pad_hints).on_hover_text(t!("Je Launchpad blijft donker; alleen de pad die eraan komt wordt steeds feller. Druk als hij het felst is.", "Your Launchpad stays dark; only the next pad gets brighter and brighter. Press when it is brightest."));
                });
                opt_row(ui, "Demo", |ui| {
                    let mut demo = self.game.autoplay;
                    if theme::toggle(ui, &mut demo).on_hover_text(t!("De computer speelt het voor", "The computer plays it for you")).changed() {
                        self.game.autoplay = demo;
                        if demo && !self.game.running {
                            self.game.start(now);
                        }
                    }
                });
                // Begin bij een deel (oefenen); staat ook in de browser.
                if let Some(s) = &self.game.song
                    && !browser_visible
                {
                    let secs: Vec<(usize, String)> =
                        s.analysis.sections.iter().enumerate().map(|(i, sec)| (i, format!("{} · {}", super::deck::section_label(&sec.name), fmt_time(s.analysis.bars.get(sec.start_bar).copied().unwrap_or(0.0))))).collect();
                    let mut pick: Option<Option<usize>> = None;
                    let cur = self.game.section;
                    let cur_name = cur.and_then(|c| secs.iter().find(|(i, _)| *i == c)).map(|(_, n)| n.clone()).unwrap_or_else(|| t!("Hele liedje", "Whole song").into());
                    opt_row(ui, t!("Oefenen", "Practise"), |ui| {
                        egui::ComboBox::from_id_salt("start_from").icon(theme::caret).width(180.0).selected_text(cur_name).show_ui(ui, |ui| {
                            if ui.selectable_label(cur.is_none(), t!("Hele liedje", "Whole song")).clicked() {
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
                }
                if self.game.section.is_some() {
                    opt_row(ui, t!("Deel herhalen", "Repeat part"), |ui| {
                        theme::toggle(ui, &mut self.game.loop_section).on_hover_text(t!("Na het deel meteen weer vanaf het begin ervan", "After the part, straight back to its start"));
                    });
                }
            }
            // Randlicht: laat zien of deze cover er iets voor de rand in heeft.
            if let Some(s) = &self.game.song {
                let pads = s.map.groups.iter().filter(|g| g.placed() && g.lights.iter().any(|l| l.lights_edges())).count();
                let own = s.map.edge.looks.len();
                let text = match (own, pads) {
                    (0, 0) => t!("Geen in deze cover", "None in this cover").to_string(),
                    (0, p) => tf!("{} met randlicht", "{} with edge light", crate::i18n::count(p, "pad", "pads")),
                    (o, 0) => tf!("{o} randknoppen", "{o} edge buttons"),
                    (o, p) => tf!("{o} randknoppen · {p} pads", "{o} edge buttons · {p} pads"),
                };
                let mut open_studio = false;
                opt_row(ui, t!("Randlicht", "Edge light"), |ui| {
                    if own == 0 && pads == 0 && theme::button(ui, icon::EDIT, t!("Maken", "Create")).on_hover_text(t!("Naar Studio › Licht: kies randknoppen en geef ze een look, of zet bij een laag 'Ook op de randknoppen' aan", "Go to Studio › Lights: choose edge buttons and give them a look, or turn on 'Also on the edge buttons' for a layer")).clicked() {
                        open_studio = true;
                    }
                    ui.label(theme::small_label(text)).on_hover_text(
                        t!("Wat jij voor de rand gemaakt hebt (randknoppen in de Studio, lagen met de vorm Rand, 'Ook op de randknoppen' of tekeningen met randlicht) brandt tijdens het spelen op je Launchpad", "What you made for the edge (edge buttons in the Studio, layers with the Edge shape, 'Also on the edge buttons' or drawings with edge light) lights up on your Launchpad while you play"),
                    );
                });
                if open_studio {
                    self.tab = super::Tab::Studio;
                    self.editor.sub = super::editor::StudioTab::Light;
                }
            }
            // Drumkit-opties direct bij het spelen.
            if let Some(kit) = self.game.song.as_mut().and_then(|s| s.map.kit.as_mut())
                && self.game.mode != Mode::Rhythm
            {
                opt_row(ui, t!("Ik speel de drums", "I play the drums"), |ui| {
                    let mut me = !kit.auto_drums;
                    if theme::toggle(ui, &mut me).on_hover_text(t!("Uit = de computer speelt de drums mee", "Off = the computer plays the drums along")).changed() {
                        kit.auto_drums = !me;
                        changed = true;
                    }
                });
                opt_row(ui, t!("Drums aanwijzen", "Show the drum hits"), |ui| {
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
                        ui.label(theme::small_label(label));
                        ui.label(RichText::new(value).size(28.0).family(theme::semibold()).color(theme::TEXT()));
                    });
                };
                stat(ui, "Score", format!("{}", g.stats.score));
                ui.add_space(18.0);
                stat(ui, "Combo", format!("{}×", g.stats.combo));
                ui.add_space(18.0);
                stat(ui, t!("Nauwkeurig", "Accuracy"), format!("{:.0}%", g.stats.accuracy() * 100.0));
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
                    theme::room_for(ui, 76.0);
                    theme::dot_label(ui, theme::led(j.color()).gamma_multiply(0.8), format!("{} {}", cap(j.name()), g.stats.counts[j as usize]));
                }
                if matches!(g.mode, Mode::Song | Mode::Follow) {
                    theme::room_for(ui, 76.0);
                    theme::dot_label(ui, theme::FAINT(), tf!("Fout {}", "Wrong {}", g.stats.wrong));
                }
            });
            if let Some(s) = &g.song {
                if s.map.kit.as_ref().is_some_and(|k| !k.auto_drums) && g.mode != Mode::Rhythm {
                    let (hit, miss) = g.drum_stats;
                    let pct = if hit + miss > 0 { hit as f32 / (hit + miss) as f32 * 100.0 } else { 0.0 };
                    ui.add_space(4.0);
                    theme::dot_label(ui, theme::WARN, tf!("Drums: {hit} raak · {miss} gemist · {pct:.0}%", "Drums: {hit} hit · {miss} missed · {pct:.0}%"));
                }
                let (done, total) = match g.mode {
                    Mode::Song | Mode::Follow => (g.cursor, s.map.slices.len()),
                    Mode::Rhythm => (g.targets.iter().filter(|t| t.judged.is_some()).count(), g.targets.len()),
                    Mode::Free => (0, 0),
                };
                if total > 0 && done > 0 {
                    ui.add_space(8.0);
                    ui.add(egui::ProgressBar::new(done as f32 / total as f32).desired_height(4.0).fill(theme::ACCENT()));
                }
                if let Some(best) = self.scores.get(&s.key, g.mode, g.difficulty) {
                    ui.add_space(4.0);
                    ui.label(theme::small_label(tf!("Beste: {} · {} · max combo {}", "Best: {} · {} · max combo {}", best.score, best.grade, best.max_combo)));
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
                theme::info(
                    ui,
                    t!(
                        "Op de Launchpad: knoppen rechts = loop 1–4, dempen en metronoom (aan te passen in Instellingen → Knoppen)",
                        "On the Launchpad: buttons on the right = loop 1–4, mute and metronome (change them in Settings → Buttons)"
                    ),
                );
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
                        LoopState::Empty => (icon::RECORD, theme::REC, t!("Opnemen (start direct of op de volgende maat)", "Record (starts right away or on the next bar)")),
                        LoopState::Armed => (icon::RECORD, theme::WARN, t!("Wacht op de maat… klik om te annuleren", "Waiting for the bar… click to cancel")),
                        LoopState::Recording => (icon::STOP, theme::REC, t!("Stop opnemen: de loop speelt meteen", "Stop recording: the loop plays right away")),
                        LoopState::Playing => (icon::VOLUME, theme::ACCENT(), t!("Dempen", "Mute")),
                        LoopState::Muted => (icon::PLAY, theme::MUTED(), t!("Weer aan", "Turn back on")),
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
                            LoopState::Empty => t!("Leeg", "Empty").to_string(),
                            LoopState::Armed => t!("Klaar om op te nemen", "Ready to record").to_string(),
                            LoopState::Recording => tf!("Opnemen… {}", "Recording… {}", crate::i18n::count(n, t!("druk", "press"), t!("drukken", "presses"))),
                            LoopState::Playing => {
                                format!("{} · {}", crate::i18n::count(bars as usize, t!("maat", "bar"), t!("maten", "bars")), crate::i18n::count(n, t!("druk", "press"), t!("drukken", "presses")))
                            }
                            LoopState::Muted => t!("Gedempt", "Muted").to_string(),
                        };
                        ui.label(theme::small_label(desc));
                    });
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.add_enabled_ui(state != LoopState::Empty, |ui| {
                            if theme::icon_button_sized(ui, icon::DELETE, t!("Loop wissen", "Clear loop"), 28.0, false).clicked() {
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
                if theme::pill(ui, &theme::icon_text(icon::METRONOME, t!("Metronoom", "Metronome")), met).clicked() {
                    self.game.looper.toggle_metronome(now);
                }
                let any = self.game.looper.tracks.iter().any(|t| t.state != LoopState::Empty);
                ui.add_enabled_ui(any, |ui| {
                    if theme::button(ui, icon::VOLUME, t!("Alles dempen", "Mute all")).clicked() {
                        self.game.looper.toggle_all();
                    }
                    if theme::button(ui, icon::DELETE, t!("Alles wissen", "Clear all")).clicked() {
                        self.game.looper.clear_all();
                        if let Some(a) = &self.game.audio {
                            a.stop_all();
                        }
                    }
                });
            });
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.label(theme::small_label(t!("Op de maat leggen", "Snap to the beat")));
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
                    ui.label(theme::small_label("Tempo"));
                    let mut bpm = self.game.looper.bpm;
                    if ui.add(egui::DragValue::new(&mut bpm).range(40.0..=260.0).speed(0.5).suffix(" BPM")).changed() {
                        self.game.looper.set_tempo(bpm);
                    }
                    if let Some(s) = &self.game.song
                        && ui.small_button(t!("Liedje", "Song")).on_hover_text(t!("Tempo van het liedje", "Tempo of the song")).clicked()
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
            ui.label(theme::small_label(t!("Resultaat", "Result")));
            if g.stats.total() > 0 {
                ui.horizontal(|ui| {
                    let grade = g.stats.grade();
                    ui.label(RichText::new(grade).size(56.0).family(theme::semibold()).color(theme::ACCENT()));
                    ui.add_space(10.0);
                    ui.vertical(|ui| {
                        ui.add_space(10.0);
                        ui.label(theme::strong(tf!("{} punten", "{} points", g.stats.score)).size(18.0));
                        ui.label(theme::dim(tf!("{:.1}% nauwkeurig · max combo {}", "{:.1}% accurate · max combo {}", g.stats.accuracy() * 100.0, g.stats.max_combo)));
                        if self.new_record {
                            ui.label(RichText::new(theme::icon_text(icon::TROPHY, t!("Nieuw record", "New record"))).color(theme::WARN));
                        }
                    });
                });
                if let Some(ms) = g.stats.mean_offset_ms() {
                    let hint = if ms < -25.0 {
                        tf!("Je drukte gemiddeld {:.0} ms te vroeg.", "On average you pressed {:.0} ms early.", -ms)
                    } else if ms > 25.0 {
                        tf!("Je drukte gemiddeld {ms:.0} ms te laat.", "On average you pressed {ms:.0} ms late.")
                    } else {
                        t!("Je timing zat netjes in het midden.", "Your timing was right on.").into()
                    };
                    ui.label(theme::small_label(hint));
                }
                let (hit, miss) = g.drum_stats;
                if hit + miss > 0 {
                    ui.label(theme::small_label(tf!("Drums: {hit} van de {} geraakt.", "Drums: hit {hit} of {}.", hit + miss)));
                }
            } else if g.autoplay {
                ui.label(theme::dim(t!("Demo afgelopen.", "Demo finished.")));
            } else {
                ui.label(theme::dim(t!("Liedje afgelopen.", "Song finished.")));
            }
        });
        let now = self.now();
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            if theme::primary_button(ui, icon::RESTART, t!("Nog een keer", "Play again")).clicked() {
                self.game.autoplay = false;
                self.game.start(now);
            }
            if theme::button(ui, icon::NEXT, t!("Volgend liedje", "Next song")).clicked() {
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
                    p.text(
                        lane.center(),
                        Align2::CENTER_CENTER,
                        t!("Speel vrij · loops met de knoppen rechts", "Play freely · loops with the buttons on the right"),
                        FontId::proportional(12.5),
                        theme::FAINT(),
                    );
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
