//! De app: zijbalk, afspeelbalk, achtergrondtaken en de koppeling tussen Launchpad, spel en scherm.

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
use eframe::egui::{self, Color32, CornerRadius, RichText, Stroke, Vec2};
use pad_view::PadState;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Instant;
use theme::icon;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tab {
    Library,
    Play,
    Studio,
    Settings,
}

impl Tab {
    const ALL: [Tab; 4] = [Tab::Library, Tab::Play, Tab::Studio, Tab::Settings];

    fn name(self) -> &'static str {
        match self {
            Tab::Library => "Bibliotheek",
            Tab::Play => "Spelen",
            Tab::Studio => "Studio",
            Tab::Settings => "Instellingen",
        }
    }

    fn icon(self) -> &'static str {
        match self {
            Tab::Library => icon::LIBRARY,
            Tab::Play => icon::GAME,
            Tab::Studio => icon::STUDIO,
            Tab::Settings => icon::SETTINGS,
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

#[derive(Clone, Copy, PartialEq)]
enum ToastKind {
    Info,
    Good,
    Bad,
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
    toast: Option<(String, ToastKind, f64)>,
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
    /// Wat de Studio op de Launchpad wil laten zien (voorbeeld van de lichten).
    studio_frame: Option<Frame>,
    /// Drukken op de echte Launchpad terwijl de Studio open is.
    studio_events: Vec<PadEvent>,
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
            studio_frame: None,
            studio_events: Vec::new(),
        };
        // Eerste keer: standaard muziekmap voorstellen en direct scannen.
        if app.library.folders.is_empty() && app.library.tracks.is_empty() {
            if let Some(dirs) = directories::UserDirs::new()
                && let Some(music) = dirs.audio_dir()
                && music.is_dir()
            {
                app.library.folders.push(music.to_path_buf());
                app.start_scan();
            }
        } else if !app.library.folders.is_empty() {
            // Op de achtergrond kijken of er nieuwe liedjes zijn.
            app.start_scan();
        }
        if let Some(last) = app.cfg.last_track.clone()
            && let Some(i) = app.library.find(&last)
        {
            app.selected = Some(i);
            app.load_track(i, false);
        }
        app
    }

    fn now(&self) -> f64 {
        self.clock.elapsed().as_secs_f64()
    }

    fn toast_info(&mut self, text: impl Into<String>) {
        self.toast = Some((text.into(), ToastKind::Info, self.now()));
    }

    fn toast_good(&mut self, text: impl Into<String>) {
        self.toast = Some((text.into(), ToastKind::Good, self.now()));
    }

    fn toast_bad(&mut self, text: impl Into<String>) {
        self.toast = Some((text.into(), ToastKind::Bad, self.now()));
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
            self.toast_good("Alle liedjes zijn al geanalyseerd");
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
            && let Some(i) = self.library.find(&p)
        {
            self.load_track(i, false);
        }
    }

    fn poll_jobs(&mut self) {
        if let Some(job) = &self.load_job
            && let Ok(res) = job.rx.try_recv()
        {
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
                    self.toast_good(format!("Geladen: {title} · {bpm:.0} BPM"));
                }
                Err(e) => {
                    self.toast_bad(format!("Kan liedje niet laden: {e}"));
                }
            }
        }
        if let Some(job) = &self.scan_job
            && let Ok(mut tracks) = job.rx.try_recv()
        {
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
                self.toast_info(format!("{n} liedjes in je bibliotheek"));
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
                self.toast_good(format!("Analyse klaar · {total} liedjes"));
            }
        }
    }

    // ---------- elke frame ----------

    /// Laat de Studio de Launchpad overnemen (voorbeeld van lichten, pads kiezen)?
    fn studio_owns_device(&self) -> bool {
        self.tab == Tab::Studio && !self.game.running && self.game.song.is_some()
    }

    fn tick(&mut self) {
        let now = self.now();
        // Instellingen doorgeven.
        self.game.settings = self.cfg.game;
        self.game.lights.settings = self.cfg.show;
        let studio = self.studio_owns_device();
        for ev in self.device.poll_events() {
            if studio && ev.pad.is_grid() {
                self.studio_events.push(ev);
            } else {
                self.game.handle(ev, now);
            }
        }
        self.handle_actions();
        self.game.update(now);
        let level = self.game.audio.as_ref().map(|a| a.level()).unwrap_or(0.0);
        let (mut dev, scr) = self.game.render(now, (level * 1.6).min(1.0));
        if studio && let Some(f) = &self.studio_frame {
            // Bovenrij en logo van het spel houden, het speelveld uit de Studio.
            for p in Pad::all_grid() {
                dev.set(p, f.get(p));
            }
            for i in 0..8 {
                dev.set(Pad::right(i), f.get(Pad::right(i)));
            }
        }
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
        if self.cfg.auto_next
            && self.load_job.is_none()
            && let Some(f) = self.finished_at
            && now - f > 4.0
        {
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
            self.toast_info("Map toegevoegd, liedjes worden gezocht…");
        }
        if let Some(i) = first {
            // Een los liedje erin slepen: meteen in de Studio openen om het zelf in te richten.
            self.selected = Some(i);
            self.load_track(i, false);
            self.tab = Tab::Studio;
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

    fn sidebar(&mut self, ui: &mut egui::Ui) {
        ui.add_space(4.0);
        // Merk: klein 2×2-padje en de naam.
        ui.horizontal(|ui| {
            ui.add_space(8.0);
            let (r, _) = ui.allocate_exact_size(Vec2::splat(22.0), egui::Sense::hover());
            let p = ui.painter();
            let cell = 10.0;
            for (k, c) in [theme::ACCENT, theme::TEXT, theme::TEXT, theme::TEXT].iter().enumerate() {
                let x = r.left() + (k % 2) as f32 * (cell + 2.0);
                let y = r.top() + (k / 2) as f32 * (cell + 2.0);
                let col = if k == 0 { *c } else { c.gamma_multiply(0.35) };
                p.rect_filled(egui::Rect::from_min_size(egui::pos2(x, y), Vec2::splat(cell)), CornerRadius::same(2), col);
            }
            ui.add_space(4.0);
            ui.label(RichText::new("PadPlay").size(17.0).family(theme::semibold()).color(theme::TEXT));
        });
        ui.add_space(22.0);
        for tab in Tab::ALL {
            if theme::nav_item(ui, tab.icon(), tab.name(), self.tab == tab).clicked() {
                self.tab = tab;
            }
            ui.add_space(2.0);
        }

        // Onderaan: achtergrondtaken, Launchpad-status en geluid (van boven naar beneden).
        let mut h = 96.0;
        if self.analyze_job.is_some() {
            h += 30.0;
        }
        if self.scan_job.is_some() {
            h += 26.0;
        }
        ui.add_space((ui.available_height() - h).max(8.0));
        if let Some(job) = &self.scan_job {
            let f = job.progress.found.load(Ordering::Relaxed);
            let d = job.progress.done.load(Ordering::Relaxed);
            ui.horizontal(|ui| {
                ui.add(egui::Spinner::new().size(12.0).color(theme::MUTED));
                ui.label(theme::small_label(format!("Bibliotheek scannen {d}/{f}")));
            });
            ui.add_space(4.0);
        }
        if let Some(job) = &self.analyze_job {
            let d = job.done.load(Ordering::Relaxed);
            ui.label(theme::small_label(format!("Analyseren {d}/{}", job.total)));
            ui.add(egui::ProgressBar::new(d as f32 / job.total.max(1) as f32).desired_height(4.0).fill(theme::ACCENT));
            ui.add_space(6.0);
        }
        egui::Frame::new().fill(theme::RAISED).stroke(Stroke::new(1.0, theme::BORDER)).corner_radius(8).inner_margin(egui::Margin::symmetric(10, 8)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            match &self.status.connected {
                Some(c) => {
                    theme::dot_label(ui, theme::GOOD, "Verbonden");
                    ui.label(RichText::new(c.model.name()).size(13.0).color(theme::TEXT));
                }
                None => {
                    theme::dot_label(ui, theme::FAINT, "Geen Launchpad");
                    ui.label(RichText::new("Speel met muis of toetsen").size(12.0).color(theme::FAINT));
                }
            }
        });
        ui.add_space(6.0);
        let (txt, col) = match (&self.game.audio, &self.audio_error) {
            (Some(a), _) => (short(&a.device_name, 24), theme::FAINT),
            (None, Some(e)) => (short(e, 28), theme::BAD),
            _ => ("Geen geluid".into(), theme::BAD),
        };
        ui.horizontal(|ui| {
            ui.add_space(6.0);
            ui.label(RichText::new(icon::SPEAKER).size(12.0).color(theme::FAINT));
            ui.label(RichText::new(txt).size(12.0).color(col));
        });
    }
    /// Afspeelbalk onderaan: wat er geladen is, bediening, volume en meldingen.
    fn now_playing_bar(&mut self, ui: &mut egui::Ui) {
        let now = self.now();
        let full = ui.available_width();
        let side = (full * 0.3).clamp(220.0, 380.0);
        ui.horizontal(|ui| {
            ui.set_height(52.0);
            // ---- Links: liedje ----
            ui.allocate_ui_with_layout(Vec2::new(side, 52.0), egui::Layout::left_to_right(egui::Align::Center), |ui| {
                let (r, _) = ui.allocate_exact_size(Vec2::splat(40.0), egui::Sense::hover());
                let p = ui.painter();
                p.rect_filled(r, CornerRadius::same(6), theme::RAISED);
                let col = self
                    .game
                    .song
                    .as_ref()
                    .and_then(|s| s.map.label_colors.first().copied())
                    .map(theme::led)
                    .unwrap_or(theme::FAINT);
                p.text(r.center(), egui::Align2::CENTER_CENTER, icon::MUSIC, egui::FontId::proportional(18.0), col);
                ui.vertical(|ui| {
                    ui.add_space(6.0);
                    if let Some(job) = &self.load_job {
                        let name = job.path.file_stem().map(|f| f.to_string_lossy().to_string()).unwrap_or_default();
                        ui.label(theme::strong(short(&name, 40)));
                        ui.horizontal(|ui| {
                            ui.add(egui::Spinner::new().size(11.0).color(theme::MUTED));
                            ui.label(theme::small_label("Analyseren…"));
                        });
                    } else if let Some(s) = &self.game.song {
                        ui.label(theme::strong(short(&s.track.title, 40)));
                        let artist = if s.track.artist.is_empty() { String::new() } else { format!("{} · ", short(&s.track.artist, 24)) };
                        ui.label(theme::small_label(format!("{artist}{:.0} BPM · {}", s.analysis.bpm, self.game.difficulty.name())));
                    } else {
                        ui.label(theme::dim("Geen liedje geladen"));
                        ui.label(theme::small_label("Kies of sleep een liedje"));
                    }
                });
            });
            // ---- Midden: bediening + voortgang ----
            let mid = (full - 2.0 * side).max(200.0);
            ui.allocate_ui_with_layout(Vec2::new(mid, 52.0), egui::Layout::top_down(egui::Align::Center), |ui| {
                let has = self.game.song.is_some();
                ui.add_enabled_ui(has, |ui| {
                    ui.horizontal(|ui| {
                        let w = 30.0 * 4.0 + 34.0 + 8.0 * 4.0;
                        ui.add_space(((ui.available_width() - w) / 2.0).max(0.0));
                        if theme::icon_button(ui, icon::RESTART, "Opnieuw (R)").clicked() {
                            self.game.start(now);
                        }
                        if theme::icon_button(ui, icon::PREV, "Vorig liedje (Ctrl+←)").clicked() {
                            self.next_song(-1, false);
                        }
                        let playing = self.game.running && !self.game.paused;
                        if theme::round_button(ui, if playing { icon::PAUSE } else { icon::PLAY }, if playing { "Pauze (spatie)" } else { "Start (spatie)" }, 34.0).clicked() {
                            self.game.toggle_pause(now);
                        }
                        if theme::icon_button(ui, icon::NEXT, "Volgend liedje (Ctrl+→)").clicked() {
                            self.next_song(1, false);
                        }
                        if theme::icon_button(ui, icon::STOP, "Stop (Esc)").clicked() {
                            self.game.stop();
                        }
                    });
                });
                // Voortgang.
                let (t, dur) = match &self.game.song {
                    Some(s) => (self.game.song_time(now).max(0.0), s.analysis.duration.max(0.1)),
                    None => (0.0, 0.0),
                };
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    let bar_w = (ui.available_width() - 90.0).clamp(80.0, 520.0);
                    ui.add_space(((ui.available_width() - bar_w - 90.0) / 2.0).max(0.0));
                    ui.label(RichText::new(crate::util::fmt_time(t)).size(11.0).color(theme::FAINT));
                    let (r, _) = ui.allocate_exact_size(Vec2::new(bar_w, 12.0), egui::Sense::hover());
                    let y = r.center().y;
                    let track = egui::Rect::from_min_max(egui::pos2(r.left(), y - 1.5), egui::pos2(r.right(), y + 1.5));
                    ui.painter().rect_filled(track, CornerRadius::same(2), theme::HOVER);
                    if dur > 0.0 {
                        let f = (t / dur).clamp(0.0, 1.0) as f32;
                        let done = egui::Rect::from_min_max(track.min, egui::pos2(track.left() + track.width() * f, track.bottom()));
                        ui.painter().rect_filled(done, CornerRadius::same(2), theme::TEXT);
                    }
                    ui.label(RichText::new(crate::util::fmt_time(dur)).size(11.0).color(theme::FAINT));
                });
            });
            // ---- Rechts: melding + volume ----
            ui.allocate_ui_with_layout(Vec2::new(ui.available_width(), 52.0), egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.add_space(4.0);
                let mut v = self.cfg.volume;
                ui.spacing_mut().slider_width = 90.0;
                ui.spacing_mut().interact_size.y = 18.0;
                if ui.add(egui::Slider::new(&mut v, 0.0..=1.0).show_value(false)).changed() {
                    self.cfg.volume = v;
                    if let Some(a) = &self.game.audio {
                        a.set_volume(v);
                    }
                }
                ui.label(RichText::new(icon::VOLUME).size(14.0).color(theme::MUTED));
                ui.add_space(12.0);
                if let Some((txt, kind, t0)) = &self.toast {
                    let age = now - t0;
                    if age < 5.0 {
                        let a = if age > 4.2 { ((5.0 - age) / 0.8) as f32 } else { 1.0 };
                        let (ic, col) = match kind {
                            ToastKind::Info => (icon::INFO, theme::MUTED),
                            ToastKind::Good => (icon::CHECK, theme::GOOD),
                            ToastKind::Bad => (icon::WARNING, theme::BAD),
                        };
                        let max = (ui.available_width() / 7.0) as usize;
                        ui.label(RichText::new(short(txt, max.max(10))).size(12.5).color(theme::TEXT.gamma_multiply(a)));
                        ui.label(RichText::new(ic).size(12.0).color(col.gamma_multiply(a)));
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
        painter.rect_filled(rect, 0.0, Color32::from_black_alpha(200));
        let inner = rect.shrink(28.0);
        painter.rect_stroke(inner, 14.0, Stroke::new(1.5, theme::ACCENT), egui::StrokeKind::Inside);
        painter.text(inner.center() - Vec2::new(0.0, 28.0), egui::Align2::CENTER_CENTER, icon::ADD, egui::FontId::proportional(34.0), theme::ACCENT);
        painter.text(inner.center() + Vec2::new(0.0, 14.0), egui::Align2::CENTER_CENTER, "Laat los om toe te voegen", egui::FontId::new(20.0, theme::semibold()), theme::TEXT);
        painter.text(inner.center() + Vec2::new(0.0, 40.0), egui::Align2::CENTER_CENTER, "Een liedje opent direct in de Studio · een map wordt aan de bibliotheek toegevoegd", egui::FontId::proportional(13.0), theme::MUTED);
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
    if s.chars().count() <= n { s.to_string() } else { format!("{}…", s.chars().take(n.saturating_sub(1)).collect::<String>()) }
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
        egui::Panel::left("nav")
            .resizable(false)
            .exact_size(212.0)
            .frame(egui::Frame::new().fill(theme::BG).inner_margin(egui::Margin { left: 10, right: 10, top: 16, bottom: 10 }).stroke(Stroke::new(1.0, theme::BORDER)))
            .show(ui, |ui| {
                self.sidebar(ui);
            });
        egui::Panel::bottom("now_playing")
            .resizable(false)
            .frame(egui::Frame::new().fill(theme::BG).inner_margin(egui::Margin::symmetric(14, 8)).stroke(Stroke::new(1.0, theme::BORDER)))
            .show(ui, |ui| {
                self.now_playing_bar(ui);
            });
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(theme::SURFACE).inner_margin(egui::Margin { left: 28, right: 28, top: 22, bottom: 16 }))
            .show(ui, |ui| {
                if self.tab != Tab::Studio {
                    self.studio_frame = None;
                }
                match self.tab {
                    Tab::Library => self.library_view(ui),
                    Tab::Play => self.play_view(ui),
                    Tab::Studio => self.editor_view(ui),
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
