//! De app: bovenbalk, tabbladen, achtergrondtaken en de koppeling tussen Launchpad, spel en scherm.

mod editor;
mod library;
mod pad_view;
mod play;
mod settings;
mod theme;

use crate::audio::{AudioEngine, engine::output_device_names};
use crate::config::Config;
use crate::device::{DeviceManager, DeviceStatus, Frame, Pad, PadEvent, Rgb};
use crate::game::{self, Action, Game, LoadedSong, Mode, scores::Scores};
use crate::song::{Library, ScanProgress, Track};
use crossbeam_channel::{Receiver, bounded, unbounded};
use eframe::egui::{self, Color32, RichText};
use pad_view::PadState;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Instant;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tab {
    Library,
    Play,
    Editor,
    Settings,
}

impl Tab {
    const ALL: [Tab; 4] = [Tab::Library, Tab::Play, Tab::Editor, Tab::Settings];

    fn name(self) -> &'static str {
        match self {
            Tab::Library => "🎵  Bibliotheek",
            Tab::Play => "▶  Spelen",
            Tab::Editor => "✏  Editor",
            Tab::Settings => "⚙  Instellingen",
        }
    }
}

struct LoadJob {
    path: PathBuf,
    rx: Receiver<Result<LoadedSong, String>>,
    autostart: bool,
}

struct ScanJob {
    progress: ScanProgress,
    rx: Receiver<Vec<Track>>,
}

struct AnalyzeJob {
    done: Arc<AtomicUsize>,
    total: usize,
    cancel: Arc<AtomicBool>,
    rx: Receiver<(PathBuf, Option<(f32, f64)>)>,
}

pub struct App {
    ctx: egui::Context,
    cfg: Config,
    saved_cfg: Config,
    library: Library,
    scores: Scores,
    game: Game,
    device: DeviceManager,
    clock: Instant,
    tab: Tab,
    search: String,
    filtered: Vec<usize>,
    filter_dirty: bool,
    selected: Option<usize>,
    current_path: Option<PathBuf>,
    load_job: Option<LoadJob>,
    scan_job: Option<ScanJob>,
    analyze_job: Option<AnalyzeJob>,
    toast: Option<(String, Color32, f64)>,
    device_frame: Frame,
    screen_frame: Frame,
    pad_state: PadState,
    status: DeviceStatus,
    status_time: f64,
    audio_error: Option<String>,
    result_handled: bool,
    new_record: bool,
    finished_at: Option<f64>,
    test_lights_until: f64,
    audio_devices: Vec<String>,
    editor: editor::EditorState,
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        theme::apply(&cc.egui_ctx);
        let ctx = cc.egui_ctx.clone();
        let cfg = Config::load();
        let waker_ctx = ctx.clone();
        let device = DeviceManager::start(Arc::new(move || waker_ctx.request_repaint()), cfg.manual_ports.clone(), cfg.preferred_model);
        device.set_brightness(cfg.brightness);
        let (audio, audio_error) = match AudioEngine::start(cfg.audio_device.as_deref()) {
            Ok(a) => {
                a.set_volume(cfg.volume);
                (Some(a), None)
            }
            Err(e) => (None, Some(format!("Geen geluid: {e}"))),
        };
        let mut game = Game::new(audio);
        game.mode = cfg.mode;
        game.difficulty = cfg.difficulty;
        let library = Library::load();
        let mut app = Self {
            ctx,
            saved_cfg: cfg.clone(),
            cfg,
            library,
            scores: Scores::load(),
            game,
            device,
            clock: Instant::now(),
            tab: Tab::Library,
            search: String::new(),
            filtered: Vec::new(),
            filter_dirty: true,
            selected: None,
            current_path: None,
            load_job: None,
            scan_job: None,
            analyze_job: None,
            toast: None,
            device_frame: Frame::default(),
            screen_frame: Frame::default(),
            pad_state: PadState::default(),
            status: DeviceStatus::default(),
            status_time: -10.0,
            audio_error,
            result_handled: false,
            new_record: false,
            finished_at: None,
            test_lights_until: 0.0,
            audio_devices: output_device_names(),
            editor: editor::EditorState::default(),
        };
        // Eerste keer: standaard muziekmap voorstellen en direct scannen.
        if app.library.folders.is_empty() && app.library.tracks.is_empty() {
            if let Some(dirs) = directories::UserDirs::new()
                && let Some(music) = dirs.audio_dir()
                    && music.is_dir() {
                        app.library.folders.push(music.to_path_buf());
                        app.start_scan();
                    }
        } else if !app.library.folders.is_empty() {
            // Op de achtergrond kijken of er nieuwe liedjes zijn.
            app.start_scan();
        }
        if let Some(last) = app.cfg.last_track.clone()
            && let Some(i) = app.library.find(&last) {
                app.selected = Some(i);
                app.load_track(i, false);
            }
        app
    }

    fn now(&self) -> f64 {
        self.clock.elapsed().as_secs_f64()
    }

    fn toast(&mut self, text: impl Into<String>, color: Color32) {
        self.toast = Some((text.into(), color, self.now()));
    }

    // ---------- achtergrondtaken ----------

    fn start_scan(&mut self) {
        if self.scan_job.is_some() {
            return;
        }
        let progress = ScanProgress::default();
        let (tx, rx) = bounded(1);
        let folders = self.library.folders.clone();
        let extra = self.library.extra_files.clone();
        let old = self.library.tracks.clone();
        let p = progress.clone();
        let ctx = self.ctx.clone();
        std::thread::spawn(move || {
            let tracks = Library::scan(&folders, &extra, &old, &p);
            let _ = tx.send(tracks);
            ctx.request_repaint();
        });
        self.scan_job = Some(ScanJob { progress, rx });
    }

    fn start_analyze_all(&mut self) {
        if self.analyze_job.is_some() {
            return;
        }
        let todo: Vec<Track> = self.library.tracks.iter().filter(|t| t.bpm.is_none()).cloned().collect();
        if todo.is_empty() {
            self.toast("Alle liedjes zijn al geanalyseerd ✔", theme::GOOD);
            return;
        }
        let total = todo.len();
        let done = Arc::new(AtomicUsize::new(0));
        let cancel = Arc::new(AtomicBool::new(false));
        let next = Arc::new(AtomicUsize::new(0));
        let todo = Arc::new(todo);
        let (tx, rx) = unbounded();
        let workers = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(2).clamp(1, 6) / 2;
        for _ in 0..workers.max(1) {
            let (todo, done, cancel, next, tx, ctx) = (todo.clone(), done.clone(), cancel.clone(), next.clone(), tx.clone(), self.ctx.clone());
            std::thread::spawn(move || {
                loop {
                    if cancel.load(Ordering::Relaxed) {
                        break;
                    }
                    let i = next.fetch_add(1, Ordering::Relaxed);
                    let Some(t) = todo.get(i) else { break };
                    let bpm = game::loader::analyze_only(t).ok();
                    done.fetch_add(1, Ordering::Relaxed);
                    let _ = tx.send((t.path.clone(), bpm));
                    ctx.request_repaint();
                }
            });
        }
        self.analyze_job = Some(AnalyzeJob { done, total, cancel, rx });
    }

    fn load_track(&mut self, idx: usize, autostart: bool) {
        let Some(track) = self.library.tracks.get(idx).cloned() else { return };
        let rate = self.game.audio_rate();
        let d = self.cfg.difficulty;
        let (tx, rx) = bounded(1);
        let ctx = self.ctx.clone();
        let path = track.path.clone();
        std::thread::spawn(move || {
            let r = game::load_song(&track, rate, d).map_err(|e| format!("{e:#}"));
            let _ = tx.send(r);
            ctx.request_repaint();
        });
        self.load_job = Some(LoadJob { path, rx, autostart });
    }

    fn reload_current(&mut self) {
        if let Some(p) = self.current_path.clone()
            && let Some(i) = self.library.find(&p) {
                self.load_track(i, false);
            }
    }

    fn poll_jobs(&mut self) {
        if let Some(job) = &self.load_job
            && let Ok(res) = job.rx.try_recv() {
                let job = self.load_job.take().unwrap();
                match res {
                    Ok(song) => {
                        let title = song.track.display();
                        let bpm = song.analysis.bpm;
                        if let Some(i) = self.library.find(&job.path) {
                            self.library.tracks[i].bpm = Some(bpm as f32);
                            self.library.tracks[i].duration = song.analysis.duration;
                        }
                        self.current_path = Some(job.path.clone());
                        self.cfg.last_track = Some(job.path.clone());
                        self.game.mode = self.cfg.mode;
                        self.game.difficulty = song.map.difficulty;
                        self.game.set_song(song);
                        self.editor = editor::EditorState::default();
                        self.result_handled = false;
                        self.finished_at = None;
                        if self.cfg.scroll_title && !job.autostart {
                            self.device.scroll_text(&title, Rgb::CYAN, false, 6);
                        }
                        if job.autostart {
                            let now = self.now();
                            self.game.start(now);
                        }
                        self.toast(format!("Geladen: {title}  ({bpm:.0} BPM)"), theme::GOOD);
                    }
                    Err(e) => {
                        self.toast(format!("Kan liedje niet laden: {e}"), theme::BAD);
                    }
                }
            }
        if let Some(job) = &self.scan_job
            && let Ok(mut tracks) = job.rx.try_recv() {
                let n_old = self.library.tracks.len();
                // Tempo's die tijdens het scannen bekend werden niet kwijtraken.
                for t in tracks.iter_mut().filter(|t| t.bpm.is_none()) {
                    if let Some(old) = self.library.tracks.iter().find(|o| o.path == t.path && o.bpm.is_some()) {
                        t.bpm = old.bpm;
                        t.duration = old.duration;
                    }
                }
                self.library.tracks = tracks;
                self.library.save();
                self.scan_job = None;
                self.filter_dirty = true;
                let n = self.library.tracks.len();
                if n != n_old {
                    self.toast(format!("{n} liedjes in je bibliotheek"), theme::GOOD);
                }
                // Selectie herstellen.
                if let Some(p) = &self.current_path {
                    self.selected = self.library.find(p);
                }
            }
        if let Some(job) = &self.analyze_job {
            let mut changed = false;
            while let Ok((path, res)) = job.rx.try_recv() {
                if let (Some(i), Some((b, d))) = (self.library.find(&path), res) {
                    self.library.tracks[i].bpm = Some(b);
                    self.library.tracks[i].duration = d;
                    changed = true;
                }
            }
            let finished = job.done.load(Ordering::Relaxed) >= job.total || job.cancel.load(Ordering::Relaxed) && job.rx.is_empty();
            if changed && job.done.load(Ordering::Relaxed) % 25 == 0 {
                self.library.save();
            }
            if finished {
                self.library.save();
                let total = job.total;
                self.analyze_job = None;
                self.toast(format!("Analyse klaar ({total} liedjes)"), theme::GOOD);
            }
        }
    }

    // ---------- elke frame ----------

    fn tick(&mut self) {
        let now = self.now();
        // Instellingen doorgeven.
        self.game.settings = self.cfg.game;
        self.game.lights.settings = self.cfg.show;
        for ev in self.device.poll_events() {
            self.game.handle(ev, now);
        }
        self.handle_actions();
        self.game.update(now);
        let level = self.game.audio.as_ref().map(|a| a.level()).unwrap_or(0.0);
        let (mut dev, scr) = self.game.render(now, (level * 1.6).min(1.0));
        if now < self.test_lights_until {
            test_pattern(&mut dev, now);
        }
        self.device.set_frame(&dev);
        self.device_frame = dev;
        self.screen_frame = scr;
        // Status van de Launchpad af en toe ophalen.
        if now - self.status_time > 0.5 {
            self.status = self.device.status();
            self.status_time = now;
        }
        // Liedje klaar: score opslaan.
        if self.game.finished && !self.result_handled {
            self.result_handled = true;
            self.finished_at = Some(now);
            if !self.game.autoplay {
                if let Some(s) = &self.game.song {
                    self.new_record = self.scores.submit(&s.key, self.game.mode, self.game.difficulty, &self.game.stats);
                    self.scores.save();
                }
            } else {
                self.new_record = false;
            }
            if self.status.connected.is_some() && self.cfg.scroll_title {
                let grade = self.game.stats.grade();
                let txt = if self.game.stats.total() > 0 { format!("{grade} {}", self.game.stats.score) } else { "Klaar!".into() };
                self.device.scroll_text(&txt, Rgb::PINK, false, 5);
            }
        }
        if !self.game.finished {
            self.result_handled = false;
            self.finished_at = None;
        }
        if self.cfg.auto_next && self.load_job.is_none()
            && let Some(f) = self.finished_at
                && now - f > 4.0 {
                    self.finished_at = None;
                    self.next_song(1, true);
                }
        self.poll_jobs();
        // Instellingen bewaren als ze veranderd zijn (niet tijdens slepen).
        if self.cfg != self.saved_cfg && !self.ctx.input(|i| i.pointer.any_down()) {
            self.cfg.save();
            self.saved_cfg = self.cfg.clone();
        }
    }

    fn handle_actions(&mut self) {
        let actions = std::mem::take(&mut self.game.actions);
        for a in actions {
            match a {
                Action::NextSong => self.next_song(1, false),
                Action::PrevSong => self.next_song(-1, false),
            }
        }
        if self.game.mode != self.cfg.mode {
            self.cfg.mode = self.game.mode;
        }
    }

    /// Volgende/vorige liedje in de (gefilterde) lijst.
    fn next_song(&mut self, dir: i32, autostart: bool) {
        self.refresh_filter();
        if self.filtered.is_empty() {
            return;
        }
        let cur = self.current_path.as_ref().and_then(|p| self.library.find(p)).and_then(|i| self.filtered.iter().position(|x| *x == i));
        let n = self.filtered.len() as i32;
        let pos = match cur {
            Some(p) => (p as i32 + dir).rem_euclid(n),
            None => 0,
        } as usize;
        let idx = self.filtered[pos];
        self.selected = Some(idx);
        self.load_track(idx, autostart);
    }

    fn refresh_filter(&mut self) {
        if self.filter_dirty {
            self.filtered = self.library.search(&self.search);
            self.filter_dirty = false;
        }
    }

    fn set_difficulty(&mut self, d: crate::song::Difficulty) {
        self.cfg.difficulty = d;
        self.game.difficulty = d;
        if let Some(s) = &self.game.song {
            let m = crate::song::map::load_or_generate(&s.key, &s.analysis, d);
            self.game.set_map(m);
        } else {
            self.game.reset();
        }
    }

    fn handle_dropped_files(&mut self, ctx: &egui::Context) {
        let dropped: Vec<PathBuf> = ctx.input(|i| i.raw.dropped_files.iter().map(|f| f.path().to_path_buf()).filter(|p| !p.as_os_str().is_empty()).collect());
        if dropped.is_empty() {
            return;
        }
        let mut first: Option<usize> = None;
        let mut added_folder = false;
        for p in dropped {
            if p.is_dir() {
                if !self.library.folders.contains(&p) {
                    self.library.folders.push(p);
                    added_folder = true;
                }
            } else if let Some(i) = self.library.add_file(&p) {
                first.get_or_insert(i);
            }
        }
        self.library.save();
        self.filter_dirty = true;
        if added_folder {
            self.start_scan();
            self.toast("Map toegevoegd, liedjes worden gezocht…", theme::ACCENT2);
        }
        if let Some(i) = first {
            self.selected = Some(i);
            self.load_track(i, false);
            self.tab = Tab::Play;
        }
    }

    fn keyboard(&mut self, ctx: &egui::Context) {
        if ctx.memory(|m| m.focused().is_some()) {
            return;
        }
        let now = self.now();
        let events = ctx.input(|i| i.events.clone());
        for e in events {
            let egui::Event::Key { key, pressed: true, repeat: false, modifiers, .. } = e else { continue };
            use egui::Key;
            match key {
                Key::Space => self.game.toggle_pause(now),
                Key::Escape => self.game.stop(),
                Key::R if !modifiers.ctrl => self.game.start(now),
                Key::ArrowRight if modifiers.ctrl => self.next_song(1, false),
                Key::ArrowLeft if modifiers.ctrl => self.next_song(-1, false),
                Key::F1 => self.game.set_mode(Mode::Song),
                Key::F2 => self.game.set_mode(Mode::Rhythm),
                Key::F3 => self.game.set_mode(Mode::Follow),
                Key::F4 => self.game.set_mode(Mode::Free),
                _ if self.cfg.keyboard_pads && self.tab == Tab::Play => {
                    let name = key.name();
                    if name.len() == 1 && name.chars().all(|c| c.is_ascii_alphabetic()) {
                        self.game.tap(now);
                    }
                }
                _ => {}
            }
        }
    }

    // ---------- tekenen ----------

    fn top_bar(&mut self, ui: &mut egui::Ui) {
        let t = self.now();
        ui.horizontal(|ui| {
            ui.add_space(6.0);
            theme::rainbow_text(ui, "PadPlay", 24.0, t);
            ui.add_space(18.0);
            for tab in Tab::ALL {
                let sel = self.tab == tab;
                let txt = RichText::new(tab.name()).size(15.0);
                let txt = if sel { txt.strong().color(Color32::WHITE) } else { txt.color(theme::MUTED) };
                let b = egui::Button::new(txt).fill(if sel { theme::CARD_HOVER } else { Color32::TRANSPARENT }).min_size(egui::vec2(0.0, 34.0));
                if ui.add(b).clicked() {
                    self.tab = tab;
                }
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.add_space(6.0);
                // Geluid.
                let (txt, col) = match (&self.game.audio, &self.audio_error) {
                    (Some(a), _) => (format!("🔊 {}", short(&a.device_name, 22)), theme::MUTED),
                    (None, Some(e)) => (short(e, 30), theme::BAD),
                    _ => ("🔇 geen geluid".into(), theme::BAD),
                };
                ui.label(RichText::new(txt).size(12.0).color(col));
                ui.add_space(10.0);
                // Launchpad.
                let (dot, text) = match &self.status.connected {
                    Some(c) => (theme::GOOD, format!("{} verbonden", c.model.name())),
                    None => (theme::WARN, "Geen Launchpad – speel met muis/toetsen".to_string()),
                };
                egui::Frame::new().fill(theme::CARD).corner_radius(14).inner_margin(egui::Margin::symmetric(10, 4)).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        let (r, _) = ui.allocate_exact_size(egui::vec2(10.0, 10.0), egui::Sense::hover());
                        let pulse = if self.status.connected.is_some() { 1.0 } else { 0.5 + 0.5 * ((t * 3.0).sin() as f32).abs() };
                        ui.painter().circle_filled(r.center(), 5.0, dot.gamma_multiply(pulse));
                        ui.label(RichText::new(text).size(13.0));
                    });
                });
            });
        });
    }

    fn bottom_bar(&mut self, ui: &mut egui::Ui) {
        let now = self.now();
        ui.horizontal(|ui| {
            if let Some(job) = &self.load_job {
                ui.spinner();
                let name = job.path.file_name().map(|f| f.to_string_lossy().to_string()).unwrap_or_default();
                ui.label(RichText::new(format!("Laden en analyseren: {name}")).size(13.0).color(theme::MUTED));
            } else if let Some(s) = &self.game.song {
                ui.label(RichText::new(format!("♪ {}", s.track.display())).size(13.0));
                ui.label(theme::small_label(format!("{:.0} BPM · {} · {}", s.analysis.bpm, crate::util::fmt_time(s.analysis.duration), self.game.difficulty.name())));
            } else {
                ui.label(theme::small_label("Geen liedje geladen – kies er een in de bibliotheek of sleep een bestand hierheen."));
            }
            if let Some(job) = &self.scan_job {
                ui.separator();
                ui.spinner();
                let f = job.progress.found.load(Ordering::Relaxed);
                let d = job.progress.done.load(Ordering::Relaxed);
                ui.label(theme::small_label(format!("Bibliotheek scannen: {d}/{f}")));
            }
            if let Some(job) = &self.analyze_job {
                ui.separator();
                let d = job.done.load(Ordering::Relaxed);
                ui.add(egui::ProgressBar::new(d as f32 / job.total.max(1) as f32).desired_width(160.0).text(format!("Analyse {d}/{}", job.total)));
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if let Some((txt, col, t)) = &self.toast {
                    let age = now - t;
                    if age < 5.0 {
                        let a = if age > 4.0 { (5.0 - age) as f32 } else { 1.0 };
                        ui.label(RichText::new(txt).size(13.0).color(col.gamma_multiply(a)));
                    }
                }
            });
        });
    }

    fn drop_overlay(&self, ctx: &egui::Context) {
        let hovering = ctx.input(|i| !i.raw.hovered_files.is_empty());
        if !hovering {
            return;
        }
        let rect = ctx.content_rect();
        let painter = ctx.layer_painter(egui::LayerId::new(egui::Order::Foreground, egui::Id::unique("padplay-drop-overlay")));
        painter.rect_filled(rect, 0.0, Color32::from_black_alpha(190));
        painter.rect_stroke(rect.shrink(20.0), 20.0, egui::Stroke::new(3.0, theme::ACCENT), egui::StrokeKind::Inside);
        painter.text(rect.center(), egui::Align2::CENTER_CENTER, "Laat los om toe te voegen 🎵", egui::FontId::proportional(32.0), Color32::WHITE);
    }

    /// Muisklikken op de virtuele Launchpad doorgeven aan het spel.
    fn feed_pad_response(&mut self, r: &pad_view::PadResponse) {
        let now = self.now();
        if !r.pressed.is_empty() && self.cfg.scroll_title {
            // Spelen op het scherm onderbreekt lopende tekst op de Launchpad.
            self.device.stop_text();
        }
        for p in &r.pressed {
            self.game.handle(PadEvent { pad: *p, pressed: true, velocity: 100 }, now);
        }
        for p in &r.released {
            self.game.handle(PadEvent { pad: *p, pressed: false, velocity: 0 }, now);
        }
    }
}

fn short(s: &str, n: usize) -> String {
    if s.chars().count() <= n { s.to_string() } else { format!("{}…", s.chars().take(n).collect::<String>()) }
}

/// Testpatroon voor "Test lampjes": regenboog die rondloopt, ook over de randknoppen.
fn test_pattern(f: &mut Frame, now: f64) {
    for i in 0..100 {
        let Some(p) = Pad::from_index(i) else { continue };
        let h = ((p.x as f64 + p.y as f64) / 18.0 - now * 0.5).rem_euclid(1.0) as f32;
        f.set(p, Rgb::hsv(h, 1.0, 1.0));
    }
}

impl eframe::App for App {
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.tick();
        // ~60 beelden per seconde voor de lichten.
        ctx.request_repaint_after(std::time::Duration::from_millis(15));
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.handle_dropped_files(&ctx);
        self.keyboard(&ctx);
        egui::Panel::top("top")
            .frame(egui::Frame::new().fill(theme::BG).inner_margin(egui::Margin::symmetric(8, 8)))
            .show(ui, |ui| {
                self.top_bar(ui);
            });
        egui::Panel::bottom("bottom")
            .frame(egui::Frame::new().fill(theme::BG).inner_margin(egui::Margin::symmetric(12, 6)))
            .show(ui, |ui| {
                self.bottom_bar(ui);
            });
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(theme::PANEL).inner_margin(egui::Margin::same(14)))
            .show(ui, |ui| {
                // Regenboogrand bovenaan.
                let r = ui.max_rect();
                let bar = egui::Rect::from_min_size(egui::pos2(r.left() - 14.0, r.top() - 14.0), egui::vec2(r.width() + 28.0, 3.0));
                theme::rainbow_bar(ui.painter(), bar, self.now());
                match self.tab {
                    Tab::Library => self.library_view(ui),
                    Tab::Play => self.play_view(ui),
                    Tab::Editor => self.editor_view(ui),
                    Tab::Settings => self.settings_view(ui),
                }
            });
        self.drop_overlay(&ctx);
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.cfg.save();
        self.library.save();
        self.scores.save();
        if let Some(a) = &self.game.audio {
            a.stop_all();
        }
        self.device.shutdown();
    }
}
