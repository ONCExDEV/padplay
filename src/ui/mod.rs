//! De app: zwevende panelen (zijbalk, hoofdvlak, spelerbalk), achtergrondtaken en de koppeling
//! tussen Launchpad, spel en scherm.

mod beatmaker;
mod covers;
mod editor;
mod fxview;
mod library;
mod pad_view;
mod piano;
mod play;
mod profiles;
mod projects;
mod settings;
mod studio;
mod theme;
mod versions;

use crate::audio::{AudioEngine, engine::output_device_names};
use crate::config::Config;
use crate::device::keys::MidiKeys;
use crate::device::{DeviceManager, DeviceStatus, Frame, LinkState, Pad, PadEvent, Rgb};
use crate::game::loader::Stems;
use crate::game::{self, Action, Game, LoadedSong, Mode, scores::Scores};
use crate::song::kit::Zone;
use crate::song::{Library, ScanProgress, Track, Versions, Watcher, map};
use crossbeam_channel::{Receiver, bounded, unbounded};
use eframe::egui::{self, Color32, CornerRadius, Margin, RichText, Stroke, Vec2};
use pad_view::PadState;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Instant;
use theme::icon;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tab {
    Library,
    Profiles,
    Play,
    Studio,
    Projects,
    Beat,
    Piano,
    Settings,
}

impl Tab {
    const ALL: [Tab; 8] = [Tab::Library, Tab::Profiles, Tab::Play, Tab::Studio, Tab::Projects, Tab::Beat, Tab::Piano, Tab::Settings];

    fn name(self) -> &'static str {
        match self {
            Tab::Library => "Bibliotheek",
            Tab::Profiles => "Profielen",
            Tab::Play => "Spelen",
            Tab::Studio => "Studio",
            Tab::Projects => "Projecten",
            Tab::Beat => "Beat maken",
            Tab::Piano => "Piano",
            Tab::Settings => "Instellingen",
        }
    }

    fn icon(self) -> &'static str {
        match self {
            Tab::Library => icon::LIBRARY,
            Tab::Profiles => icon::GRID,
            Tab::Play => icon::GAME,
            Tab::Studio => icon::STUDIO,
            Tab::Projects => icon::FOLDER,
            Tab::Beat => icon::DRUM,
            Tab::Piano => icon::KEYBOARD,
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

/// Melodie en drums scheiden en klappen zoeken (op de achtergrond). Daarna: een nieuwe kit in
/// `zone`, of (bij `None`) de bestaande kit houden en alleen de klappen/melodie bijwerken.
struct KitJob {
    key: String,
    zone: Option<Zone>,
    /// Daarna de melodie zonder drums laten spelen.
    melody_only: bool,
    rx: Receiver<Stems>,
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
    kit_job: Option<KitJob>,
    /// WAV-export op de achtergrond.
    wav_job: Option<Receiver<Result<PathBuf, String>>>,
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
    covers: covers::Covers,
    /// Bewaarde versies van het geladen liedje.
    versions: Versions,
    versions_dirty: bool,
    version_sync_time: f64,
    /// Versie die nu hernoemd wordt: (index, tekst).
    version_rename: Option<(usize, String)>,
    /// Venster "Naam aanpassen" in de bibliotheek.
    rename: Option<library::Rename>,
    /// Instellingen: gekozen categorie.
    settings_page: settings::SettingsPage,
    /// Volgt de muziekmappen: nieuwe en verwijderde liedjes verschijnen vanzelf.
    watcher: Watcher,
    rescan_pending: bool,
    /// Bibliotheek: alleen liedjes uit deze map tonen.
    folder_filter: Option<PathBuf>,
    /// Profielen: kaartjes (opnieuw opgebouwd als er iets verandert) en het liedjeskiezer-venster.
    profiles: Option<Vec<profiles::ProfileCard>>,
    profile_pick: Option<String>,
    /// Wat er moet gebeuren zodra het liedje geladen is.
    pending_profile: Option<(PathBuf, profiles::ProfileAction)>,
    /// Beat maken: project, sequencer, instrumenten.
    beat: beatmaker::BeatState,
    /// Was "Beat maken" het vorige beeldje open (om toetsen los te laten bij wisselen).
    beat_tab_was: bool,
    /// De piano: ingedrukte toetsen, opname, synthesizer.
    piano: piano::PianoState,
    piano_tab_was: bool,
    /// MIDI-keyboards via USB, en hun namen (af en toe opgehaald).
    midi_keys: MidiKeys,
    midi_names: Vec<String>,
    /// Geïmporteerde Launchpad-projecten: bibliotheek, import, speler.
    projects: projects::ProjectsState,
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        let cfg = Config::load();
        theme::apply(&cc.egui_ctx, theme::wants_dark(cfg.theme, &cc.egui_ctx));
        let ctx = cc.egui_ctx.clone();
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
        game.buttons = cfg.buttons.clone();
        game.idle = cfg.idle;
        game.looper.quantize = cfg.loop_quantize;
        let library = Library::load();
        let wake = ctx.clone();
        let watcher = Watcher::start(library.folders.clone(), move || wake.request_repaint());
        let beat = beatmaker::BeatState::new(&cfg);
        let keys_ctx = ctx.clone();
        let midi_keys = MidiKeys::start(Arc::new(move || keys_ctx.request_repaint()), cfg.midi_keys);
        let mut app = Self {
            beat,
            beat_tab_was: false,
            piano: piano::PianoState::default(),
            piano_tab_was: false,
            midi_keys,
            midi_names: Vec::new(),
            covers: covers::Covers::new(ctx.clone()),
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
            kit_job: None,
            wav_job: None,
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
            versions: Versions::default(),
            versions_dirty: false,
            version_sync_time: 0.0,
            version_rename: None,
            rename: None,
            settings_page: settings::SettingsPage::default(),
            watcher,
            rescan_pending: false,
            folder_filter: None,
            profiles: None,
            profile_pick: None,
            pending_profile: None,
            projects: projects::ProjectsState::default(),
        };
        app.covers.set_art(app.library.tracks.iter().filter_map(|t| t.art.clone().map(|a| (t.path.clone(), a))).collect());
        app.beat_init();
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
        self.watcher.set_folders(&self.library.folders);
        if self.scan_job.is_some() {
            self.rescan_pending = true;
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
        let style = self.cfg.layout_style;
        let (tx, rx) = bounded(1);
        let ctx = self.ctx.clone();
        let path = track.path.clone();
        std::thread::spawn(move || {
            let r = game::load_song(&track, rate, d, style).map_err(|e| format!("{e:#}"));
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

    /// Maak een drumkit met ingebouwde klanken. Met `separate` worden ook de drums uit het liedje
    /// gehaald (melodie zonder drums + aanwijzen wanneer je welke drum speelt); dat duurt even.
    fn make_kit(&mut self, zone: Zone, separate: bool) {
        if self.kit_job.is_some() {
            return;
        }
        let Some(s) = &self.game.song else { return };
        if separate && s.stems.is_none() {
            self.start_separation(Some(zone), true);
            return;
        }
        let hits = s.stems.as_ref().map(|x| x.hits.clone()).unwrap_or_default();
        self.install_kit(zone, &hits, separate);
    }

    /// Melodie en drums scheiden op de achtergrond.
    fn start_separation(&mut self, zone: Option<Zone>, melody_only: bool) {
        if self.kit_job.is_some() {
            return;
        }
        let Some(s) = &self.game.song else { return };
        let (buffer, rate, key) = (s.buffer.clone(), s.rate, s.key.clone());
        let (tx, rx) = bounded(1);
        let ctx = self.ctx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(game::loader::compute_stems(&buffer, rate));
            ctx.request_repaint();
        });
        self.kit_job = Some(KitJob { key, zone, melody_only, rx });
        self.toast_info("Drums worden uit het liedje gehaald… (een paar seconden)");
    }

    /// Nieuwe kit in `zone` zetten. Een eigen indeling blijft staan (pads in de zone verhuizen);
    /// een automatische indeling wordt opnieuw gemaakt rond de drumzone.
    fn install_kit(&mut self, zone: Zone, hits: &[crate::analysis::stems::DrumHit], melody_only: bool) {
        let style = self.cfg.layout_style;
        let Some(s) = &mut self.game.song else { return };
        let mut kit = crate::song::kit::build_kit(hits, zone);
        kit.melody_only = melody_only;
        kit.guide_hits = !kit.hits.is_empty();
        let n = kit.hits.len();
        if s.map.edited {
            s.map.set_kit(Some(kit));
        } else {
            s.map = map::generate_with(&s.analysis, s.map.difficulty, style, Some(kit));
            s.map.edited = true;
        }
        s.samples = game::loader::load_kit_samples(&s.map, s.rate);
        map::save(&s.key, &s.map);
        self.game.refresh_buffers();
        self.game.reset();
        self.editor.kit_sel = None;
        if melody_only && n == 0 {
            self.toast_info("Drumkit klaar · geen duidelijke drumklappen gevonden in dit liedje");
        } else if melody_only {
            self.toast_good(format!("Drumkit klaar · melodie zonder drums · {n} klappen aangewezen"));
        } else {
            self.toast_good("Drumkit klaar · druk op een pad om te spelen");
        }
    }

    /// Drumkit weghalen. Een eigen indeling blijft staan; een automatische wordt opnieuw gemaakt.
    fn remove_kit(&mut self) {
        let style = self.cfg.layout_style;
        if let Some(s) = &mut self.game.song {
            if s.map.edited {
                s.map.set_kit(None);
            } else {
                s.map = map::generate_with(&s.analysis, s.map.difficulty, style, None);
                s.map.edited = true;
            }
            map::save(&s.key, &s.map);
            s.samples.clear();
        }
        self.game.refresh_buffers();
        self.game.reset();
        self.editor.kit_sel = None;
        self.toast_good("Drumkit verwijderd");
    }

    /// Sessie stoppen en als WAV bewaren (mengen gebeurt op de achtergrond).
    fn finish_session(&mut self, now: f64) {
        let events = self.game.stop_session(now);
        if events.is_empty() {
            self.toast_info("Sessie gestopt: er is niets gespeeld");
            return;
        }
        let buffers = self.game.session_buffers();
        let rate = self.game.audio_rate();
        let name = self.game.song.as_ref().map(|s| format!("{} - PadPlay.wav", safe_file_name(&s.track.display()))).unwrap_or_else(|| "PadPlay.wav".into());
        let Some(path) = rfd::FileDialog::new().set_title("Sessie bewaren als WAV").set_file_name(name).add_filter("WAV", &["wav"]).save_file() else {
            self.toast_info("Sessie niet bewaard");
            return;
        };
        let (tx, rx) = bounded(1);
        let ctx = self.ctx.clone();
        std::thread::spawn(move || {
            let mix = crate::audio::engine::render_offline(rate, &buffers, &events, 2.0);
            let r = crate::audio::engine::write_wav(&path, rate, &mix).map(|_| path).map_err(|e| e.to_string());
            let _ = tx.send(r);
            ctx.request_repaint();
        });
        self.wav_job = Some(rx);
        self.toast_info("Sessie wordt gemengd…");
    }

    fn poll_jobs(&mut self) {
        if let Some(rx) = &self.wav_job
            && let Ok(r) = rx.try_recv()
        {
            self.wav_job = None;
            match r {
                Ok(p) => self.toast_good(format!("Bewaard: {}", p.file_name().map(|f| f.to_string_lossy().to_string()).unwrap_or_default())),
                Err(e) => self.toast_bad(format!("WAV bewaren mislukt: {e}")),
            }
        }
        if let Some(job) = &self.load_job
            && let Ok(res) = job.rx.try_recv()
        {
            let job = self.load_job.take().unwrap();
            match res {
                Ok(song) => {
                    // Versies van dit liedje (de loader zette de actieve versie al klaar).
                    if self.versions_dirty
                        && let Some(old) = &self.game.song
                    {
                        self.versions.save(&old.key);
                    }
                    self.versions = Versions::load(&song.key);
                    self.versions_dirty = false;
                    self.version_rename = None;
                    self.cfg.difficulty = song.map.difficulty;
                    let title = song.track.display();
                    let bpm = song.analysis.bpm;
                    if let Some(i) = self.library.find(&job.path) {
                        self.library.tracks[i].bpm = Some(bpm as f32);
                        self.library.tracks[i].duration = song.analysis.duration;
                    }
                    self.current_path = Some(job.path.clone());
                    self.cfg.last_track = Some(job.path.clone());
                    self.cfg.push_recent(&job.path);
                    self.game.mode = self.cfg.mode;
                    self.game.difficulty = song.map.difficulty;
                    self.game.set_song(song);
                    let sub = self.editor.sub;
                    self.editor = editor::EditorState::default();
                    self.editor.sub = sub;
                    self.result_handled = false;
                    self.finished_at = None;
                    if self.cfg.scroll_title && !job.autostart {
                        self.device.scroll_text(&title, Rgb::new(52, 211, 153), false, 6);
                    }
                    if job.autostart {
                        let now = self.now();
                        self.game.start(now);
                    }
                    self.toast_good(format!("Geladen: {title} · {bpm:.0} BPM"));
                    // Vanuit Profielen: nu pas de lege Launchpad maken of de versie openen.
                    if let Some((p, action)) = self.pending_profile.take()
                        && p == job.path
                    {
                        self.run_profile_action(action);
                    }
                }
                Err(e) => {
                    self.pending_profile = None;
                    self.toast_bad(format!("Kan liedje niet laden: {e}"));
                }
            }
        }
        if let Some(job) = &self.kit_job
            && let Ok(stems) = job.rx.try_recv()
        {
            let job = self.kit_job.take().unwrap();
            let hits = stems.hits.clone();
            let mine = self.game.song.as_ref().is_some_and(|s| s.key == job.key);
            if mine {
                if let Some(s) = &mut self.game.song {
                    s.stems = Some(stems);
                }
                match job.zone {
                    Some(z) => self.install_kit(z, &hits, job.melody_only),
                    None => {
                        let (mut n, mut melody) = (0, false);
                        if let Some(kit) = self.game.song.as_mut().and_then(|s| s.map.kit.as_mut()) {
                            kit.melody_only |= job.melody_only;
                            kit.hits = crate::song::kit::guide_hits(&hits, &kit.pads);
                            kit.guide_hits = !kit.hits.is_empty();
                            n = kit.hits.len();
                            melody = kit.melody_only;
                        }
                        self.save_map();
                        self.game.refresh_buffers();
                        self.game.reset();
                        let m = if melody { " · melodie zonder drums" } else { "" };
                        self.toast_good(format!("Drums uit het liedje gehaald{m} · {n} klappen aangewezen"));
                    }
                }
            }
        }
        // Map gevolgd: er kwam iets bij of ging iets weg.
        if self.watcher.changed() {
            self.start_scan();
        }
        if let Some(job) = &self.scan_job
            && let Ok(mut tracks) = job.rx.try_recv()
        {
            let old_paths: std::collections::HashSet<PathBuf> = self.library.tracks.iter().map(|t| t.path.clone()).collect();
            // Tempo's die tijdens het scannen bekend werden niet kwijtraken.
            for t in tracks.iter_mut().filter(|t| t.bpm.is_none()) {
                if let Some(old) = self.library.tracks.iter().find(|o| o.path == t.path && o.bpm.is_some()) {
                    t.bpm = old.bpm;
                    t.duration = old.duration;
                }
            }
            let added = tracks.iter().filter(|t| !old_paths.contains(&t.path)).count();
            let removed = old_paths.len() + added - tracks.len();
            self.library.tracks = tracks;
            self.library.save();
            self.covers.set_art(self.library.tracks.iter().filter_map(|t| t.art.clone().map(|a| (t.path.clone(), a))).collect());
            self.scan_job = None;
            self.filter_dirty = true;
            self.profiles = None;
            let n = self.library.tracks.len();
            match (added, removed) {
                (0, 0) => {}
                _ if old_paths.is_empty() => self.toast_info(format!("{n} liedjes in je bibliotheek")),
                (a, 0) => self.toast_good(format!("{a} {} erbij · {n} in totaal", if a == 1 { "liedje" } else { "liedjes" })),
                (0, r) => self.toast_info(format!("{r} {} weg · {n} in totaal", if r == 1 { "liedje" } else { "liedjes" })),
                (a, r) => self.toast_info(format!("{a} erbij, {r} weg · {n} in totaal")),
            }
            if std::mem::take(&mut self.rescan_pending) {
                self.start_scan();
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

    /// Laat de Studio de Launchpad overnemen (voorbeeld van lichten, pads kiezen, opnemen)?
    fn studio_owns_device(&self) -> bool {
        self.tab == Tab::Studio && !self.game.running && self.game.song.is_some()
    }

    fn tick(&mut self) {
        let now = self.now();
        // Instellingen doorgeven.
        self.game.settings = self.cfg.game;
        // Thema: direct wisselen bij een andere keuze, of als Windows wisselt (bij "Systeem").
        let dark = theme::wants_dark(self.cfg.theme, &self.ctx);
        if dark != theme::is_dark() {
            theme::set_dark(&self.ctx, dark);
        }
        self.game.lights.settings = self.cfg.show;
        if self.game.buttons != self.cfg.buttons {
            self.game.buttons = self.cfg.buttons.clone();
        }
        self.game.idle = self.cfg.idle;
        self.cfg.loop_quantize = self.game.looper.quantize;
        let studio = self.studio_owns_device();
        let beat = self.tab == Tab::Beat;
        if self.beat_tab_was && !beat {
            self.beat_release_all(now);
        }
        self.beat_tab_was = beat;
        let piano = self.tab == Tab::Piano;
        if self.piano_tab_was && !piano {
            self.piano_release_all(now);
        }
        self.piano_tab_was = piano;
        // MIDI-keyboard: in "Beat maken" op het gekozen spoor, anders de piano.
        for m in self.midi_keys.poll() {
            if beat {
                self.beat_midi(m, now);
            } else {
                self.piano_midi(m, now);
            }
        }
        self.projects_tick();
        for ev in self.device.poll_events() {
            if self.project_hw_event(ev) {
                continue;
            }
            if beat && (ev.pad.is_grid() || ev.pad.right_index().is_some() || ev.pad.top_index().is_some()) {
                self.beat_event(ev, now);
            } else if piano && (ev.pad.is_grid() || ev.pad.top_index().is_some()) {
                self.piano_event(ev, now);
            } else if studio && (ev.pad.is_grid() || ev.pad.right_index().is_some() || (self.editor.rec.is_some() && ev.pad.top_index().is_some())) {
                // Tijdens het opnemen hoort ook de bovenrij bij de opname (← = vorige druk weg).
                self.studio_events.push(ev);
            } else {
                self.game.handle(ev, now);
            }
        }
        self.handle_actions();
        self.game.update(now);
        self.beat_tick(now);
        self.piano_tick(now);
        let level = self.game.audio.as_ref().map(|a| a.level()).unwrap_or(0.0);
        let (mut dev, scr) = self.game.render(now, (level * 1.6).min(1.0));
        if beat {
            // Beat maken neemt de hele Launchpad over.
            dev = self.beat_frame(now);
        } else if piano {
            dev = self.piano_frame(now);
        }
        if studio && let Some(f) = &self.studio_frame {
            // Bovenrij en logo van het spel houden, het speelveld uit de Studio.
            for p in Pad::all_grid() {
                dev.set(p, f.get(p));
            }
            for i in 0..8 {
                dev.set(Pad::right(i), f.get(Pad::right(i)));
                // Knoppen die de Studio zelf gebruikt (zoals ← tijdens het opnemen).
                if !f.get(Pad::top(i)).is_off() {
                    dev.set(Pad::top(i), f.get(Pad::top(i)));
                }
            }
        }
        if now < self.test_lights_until {
            test_pattern(&mut dev, now);
        }
        // Een geopend project (of de hardwaretest) stuurt de lampjes zelf, met paletkleuren.
        if !self.project_owns_device() {
            self.device.set_frame(&dev);
        }
        self.device_frame = dev;
        self.screen_frame = scr;
        // Status van de Launchpad af en toe ophalen.
        if now - self.status_time > 0.5 {
            self.status = self.device.status();
            self.status_time = now;
            // De Launchpad zelf niet als keyboard openen.
            let lp: Vec<String> = self.status.device.as_ref().or(self.status.connected.as_ref()).map(|c| c.in_names.clone()).unwrap_or_default();
            self.midi_keys.set_exclude(&lp);
            self.midi_names = self.midi_keys.connected();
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
                self.device.scroll_text(&txt, Rgb::new(52, 211, 153), false, 5);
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
        let pointer_down = self.ctx.input(|i| i.pointer.any_down());
        // De actieve versie volgt elke aanpassing.
        if now - self.version_sync_time > 0.4 && self.editor.rec.is_none() {
            self.version_sync_time = now;
            if let Some(s) = &self.game.song
                && self.versions.sync_active(&s.map)
            {
                self.versions_dirty = true;
            }
        }
        if self.versions_dirty && !pointer_down {
            self.save_versions();
        }
        // Instellingen bewaren als ze veranderd zijn (niet tijdens slepen).
        if self.cfg != self.saved_cfg && !pointer_down {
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

    fn set_difficulty(&mut self, d: crate::song::Difficulty) {
        self.cfg.difficulty = d;
        self.game.difficulty = d;
        if let Some(s) = &self.game.song {
            let m = map::load_or_generate(&s.key, &s.analysis, d, self.cfg.layout_style);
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
        // Launchpad-projecten (ZIP, .als, projectmap) gaan naar Projecten, niet naar de muziek.
        if let Some(p) = dropped.iter().find(|p| crate::project::importer::is_project_drop(p)) {
            self.import_project(p.clone());
            return;
        }
        let mut first: Option<usize> = None;
        let mut outside = 0usize;
        for p in dropped {
            if p.is_dir() {
                // Een map erin slepen = dat wordt je muziekmap.
                self.link_folder(p);
                return;
            } else if p.extension().is_some_and(|e| e.eq_ignore_ascii_case("padplay")) {
                self.import_cover(&p);
            } else if let Some(i) = self.library.add_file(&p) {
                first.get_or_insert(i);
            } else if crate::audio::is_audio_file(&p) && !self.library.allows(&p) {
                outside += 1;
            }
        }
        self.library.save();
        self.filter_dirty = true;
        if outside > 0 {
            let folder = self.library.folder().and_then(|f| f.file_name()).map(|f| f.to_string_lossy().to_string()).unwrap_or_default();
            self.toast_info(format!("Staat niet in je muziekmap ({folder}): zet het liedje in die map, dan verschijnt het vanzelf"));
        }
        if let Some(i) = first {
            // Een los liedje erin slepen: meteen in de Studio openen om het zelf in te richten.
            self.selected = Some(i);
            self.load_track(i, false);
            self.tab = Tab::Studio;
        }
    }

    /// Een gedeelde cover (.padplay) toepassen op het geladen liedje.
    fn import_cover(&mut self, path: &std::path::Path) {
        let Some(cf) = crate::util::load_json::<map::CoverFile>(path) else {
            self.toast_bad("Dit is geen geldig PadPlay-coverbestand");
            return;
        };
        let Some(song_dur) = self.game.song.as_ref().map(|s| s.analysis.duration) else {
            self.toast_info(format!("Open eerst '{}' en importeer de cover dan opnieuw", cf.title));
            return;
        };
        let mismatch = (song_dur - cf.duration).abs() > 3.0;
        let Some(s) = &mut self.game.song else { return };
        let mut m = cf.map;
        m.edited = true;
        // Een gedeeld bestand kan beschadigd of met de hand aangepast zijn.
        let repairs = m.sanitize();
        if m.groups.is_empty() || m.slices.is_empty() {
            self.toast_bad("Dit coverbestand bevat geen bruikbare pads");
            return;
        }
        // Stukjes voorbij het einde van dit liedje weglaten.
        let dur = s.analysis.duration;
        m.slices.retain(|sl| sl.start < dur);
        if let Some(last) = m.slices.last_mut() {
            last.end = last.end.min(dur);
        }
        let had_kit = m.kit.is_some();
        self.cfg.difficulty = m.difficulty;
        self.game.difficulty = m.difficulty;
        s.map = m;
        map::save(&s.key, &s.map);
        s.samples = game::loader::load_kit_samples(&s.map, s.rate);
        let title = cf.title;
        // Een geïmporteerde cover wordt een eigen versie.
        let m = s.map.clone();
        self.versions.add(format!("Import: {title}"), m);
        self.save_versions();
        self.game.reset();
        if had_kit && self.game.song.as_ref().is_some_and(|s| s.stems.is_none()) {
            // Drums opnieuw scheiden voor deze kit.
            self.reload_current();
        }
        if !repairs.is_empty() {
            self.toast_info(format!("Cover '{title}' geïmporteerd, met reparaties: {}", repairs.join("; ")));
        } else if mismatch {
            self.toast_info(format!("Cover '{title}' geïmporteerd · let op: gemaakt voor een liedje van een andere lengte"));
        } else {
            self.toast_good(format!("Cover '{title}' geïmporteerd"));
        }
    }

    fn export_cover(&mut self) {
        let Some(s) = &self.game.song else { return };
        let cf = map::CoverFile { app: "PadPlay".into(), title: s.track.title.clone(), artist: s.track.artist.clone(), duration: s.analysis.duration, map: s.map.clone() };
        let name = format!("{}.padplay", safe_file_name(&s.track.display()));
        if let Some(p) = rfd::FileDialog::new().set_title("Cover bewaren").set_file_name(name).add_filter("PadPlay-cover", &["padplay"]).save_file() {
            match crate::util::save_json(&p, &cf) {
                Ok(()) => self.toast_good("Cover bewaard"),
                Err(e) => self.toast_bad(format!("Bewaren mislukt: {e}")),
            }
        }
    }

    fn keyboard(&mut self, ctx: &egui::Context) {
        // Op de piano en in "Beat maken" is het toetsenbord een instrument: een aangeklikte knop
        // mag de toetsen niet houden (spatie zou die knop anders nog eens indrukken).
        if matches!(self.tab, Tab::Beat | Tab::Piano)
            && !ctx.text_edit_focused()
            && let Some(id) = ctx.memory(|m| m.focused())
        {
            ctx.memory_mut(|m| m.surrender_focus(id));
        }
        if ctx.memory(|m| m.focused().is_some()) {
            return;
        }
        let now = self.now();
        let events = ctx.input(|i| i.events.clone());
        if self.tab == Tab::Beat {
            for e in &events {
                if let egui::Event::Key { key, pressed: true, repeat: false, modifiers, .. } = e
                    && modifiers.command
                {
                    match key {
                        egui::Key::Z if modifiers.shift => self.beat_redo(),
                        egui::Key::Z => self.beat_undo(),
                        egui::Key::Y => self.beat_redo(),
                        _ => {}
                    }
                }
            }
            self.beat_keyboard(&events, now);
            return;
        }
        if self.tab == Tab::Piano {
            self.piano_keyboard(&events, now);
            return;
        }
        for e in events {
            // Ctrl+C / Ctrl+V in de Studio: stijl (kleur + licht) van een pad kopiëren en plakken.
            match &e {
                egui::Event::Copy if self.tab == Tab::Studio => {
                    self.studio_copy_style();
                    continue;
                }
                egui::Event::Paste(text) if self.tab == Tab::Studio => {
                    self.studio_undoable(|a| a.studio_paste_style(Some(text)));
                    continue;
                }
                _ => {}
            }
            let egui::Event::Key { key, pressed: true, repeat: false, modifiers, .. } = e else { continue };
            use egui::Key;
            match key {
                // Tijdens het opnemen: verkeerde pad gedrukt → vorige druk weg en even terugspoelen.
                Key::Backspace | Key::Z if self.tab == Tab::Studio && self.editor.rec.is_some() && (key == Key::Backspace || (modifiers.command && !modifiers.shift)) => self.rec_back(now),
                Key::Z if modifiers.command && self.tab == Tab::Studio && self.editor.rec.is_none() => {
                    if modifiers.shift {
                        self.studio_redo();
                    } else {
                        self.studio_undo();
                    }
                }
                Key::Y if modifiers.command && self.tab == Tab::Studio => self.studio_redo(),
                Key::S if modifiers.command && self.game.song.is_some() => self.save_as_version(),
                Key::A if modifiers.command && self.tab == Tab::Studio => self.studio_select_all(),
                Key::Delete | Key::Backspace if self.tab == Tab::Studio => self.studio_undoable(|a| a.studio_clear_fx()),
                Key::Space => self.game.toggle_pause(now),
                Key::Escape => {
                    if self.editor.rec.is_some() {
                        self.stop_recording(now);
                    } else {
                        self.game.stop();
                    }
                }
                Key::R if !modifiers.command => self.game.start(now),
                Key::ArrowRight if modifiers.command => self.next_song(1, false),
                Key::ArrowLeft if modifiers.command => self.next_song(-1, false),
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
        // Merk: klein 2×2-padje en de naam.
        ui.horizontal(|ui| {
            ui.add_space(6.0);
            let (r, _) = ui.allocate_exact_size(Vec2::splat(22.0), egui::Sense::hover());
            let p = ui.painter();
            let cell = 10.0;
            for k in 0..4 {
                let x = r.left() + (k % 2) as f32 * (cell + 2.0);
                let y = r.top() + (k / 2) as f32 * (cell + 2.0);
                let col = if k == 0 { theme::ACCENT() } else { theme::TEXT().gamma_multiply(0.35) };
                p.rect_filled(egui::Rect::from_min_size(egui::pos2(x, y), Vec2::splat(cell)), CornerRadius::same(3), col);
            }
            ui.add_space(4.0);
            ui.label(RichText::new("PadPlay").size(18.0).family(theme::semibold()).color(theme::TEXT()));
        });
        ui.add_space(18.0);
        for tab in Tab::ALL {
            if theme::nav_item(ui, tab.icon(), tab.name(), self.tab == tab).clicked() {
                self.tab = tab;
            }
            ui.add_space(2.0);
        }

        // Onderaan: achtergrondtaken en Launchpad-status.
        let mut bottom_h = 78.0;
        if self.analyze_job.is_some() {
            bottom_h += 30.0;
        }
        if self.scan_job.is_some() {
            bottom_h += 26.0;
        }
        if self.kit_job.is_some() {
            bottom_h += 26.0;
        }

        // Recent gespeeld, zoals de bibliotheek in muziek-apps.
        ui.add_space(18.0);
        ui.horizontal(|ui| {
            ui.add_space(8.0);
            ui.label(theme::overline("Recent"));
        });
        ui.add_space(4.0);
        let list_h = (ui.available_height() - bottom_h - 8.0).max(0.0);
        let recent: Vec<(usize, PathBuf)> = self.cfg.recent.iter().filter_map(|p| self.library.find(p).map(|i| (i, p.clone()))).take(30).collect();
        let mut load: Option<usize> = None;
        egui::ScrollArea::vertical().id_salt("recent_side").max_height(list_h).auto_shrink([false, false]).show(ui, |ui| {
            if recent.is_empty() {
                ui.horizontal(|ui| {
                    ui.add_space(8.0);
                    ui.label(theme::small_label("Gespeelde liedjes komen hier"));
                });
            }
            for (i, p) in &recent {
                let (title, artist) = {
                    let t = &self.library.tracks[*i];
                    (t.title.clone(), if t.artist.is_empty() { "Onbekende artiest".to_string() } else { t.artist.clone() })
                };
                let playing = self.current_path.as_ref() == Some(p);
                let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 48.0), egui::Sense::click());
                if resp.hovered() || playing {
                    ui.painter().rect_filled(rect, CornerRadius::same(10), if playing { theme::HOVER() } else { theme::RAISED() });
                }
                let tex = if self.cfg.show_covers { self.covers.get(&self.ctx, p) } else { None };
                let cr = egui::Rect::from_min_size(rect.min + Vec2::new(6.0, 6.0), Vec2::splat(36.0));
                theme::paint_cover(ui.painter(), cr, tex.as_ref(), theme::FAINT());
                let x = cr.right() + 10.0;
                let w = rect.right() - x - 6.0;
                let tf = egui::FontId::new(13.5, theme::semibold());
                let af = egui::FontId::proportional(12.0);
                let title = library::fit(ui, &title, &tf, w);
                let artist = library::fit(ui, &artist, &af, w);
                ui.painter().text(egui::pos2(x, rect.top() + 15.0), egui::Align2::LEFT_CENTER, title, tf, if playing { theme::ACCENT() } else { theme::TEXT() });
                ui.painter().text(egui::pos2(x, rect.top() + 33.0), egui::Align2::LEFT_CENTER, artist, af, theme::MUTED());
                if resp.clicked() {
                    load = Some(*i);
                }
            }
        });
        if let Some(i) = load {
            self.selected = Some(i);
            self.load_track(i, false);
            if self.tab == Tab::Library || self.tab == Tab::Settings {
                self.tab = Tab::Play;
            }
        }

        ui.add_space((ui.available_height() - bottom_h).max(4.0));
        if let Some(job) = &self.scan_job {
            let f = job.progress.found.load(Ordering::Relaxed);
            let d = job.progress.done.load(Ordering::Relaxed);
            ui.horizontal(|ui| {
                ui.add_space(6.0);
                ui.add(egui::Spinner::new().size(12.0).color(theme::MUTED()));
                ui.label(theme::small_label(format!("Bibliotheek scannen {d}/{f}")));
            });
            ui.add_space(4.0);
        }
        if self.kit_job.is_some() {
            ui.horizontal(|ui| {
                ui.add_space(6.0);
                ui.add(egui::Spinner::new().size(12.0).color(theme::MUTED()));
                ui.label(theme::small_label("Drums scheiden…"));
            });
            ui.add_space(4.0);
        }
        if let Some(job) = &self.analyze_job {
            let d = job.done.load(Ordering::Relaxed);
            ui.label(theme::small_label(format!("Analyseren {d}/{}", job.total)));
            ui.add(egui::ProgressBar::new(d as f32 / job.total.max(1) as f32).desired_height(4.0).fill(theme::ACCENT()));
            ui.add_space(6.0);
        }
        egui::Frame::new().fill(theme::RAISED()).corner_radius(12).inner_margin(Margin::symmetric(12, 9)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            let st = self.status.state;
            match (&self.status.device, st) {
                (Some(c), LinkState::Ready) => {
                    theme::dot_label(ui, theme::GOOD, "Verbonden");
                    ui.label(RichText::new(c.model.name()).size(13.0).color(theme::TEXT()));
                }
                (Some(c), LinkState::Testing | LinkState::Unverified | LinkState::Initializing) => {
                    theme::dot_label(ui, theme::ACCENT(), st.label());
                    ui.label(RichText::new(c.model.name()).size(13.0).color(theme::TEXT()));
                }
                (Some(c), LinkState::LightsOnly | LinkState::InUse | LinkState::Interrupted) => {
                    theme::dot_label(ui, theme::WARN, st.label());
                    ui.label(RichText::new(c.model.name()).size(12.0).color(theme::MUTED()))
                        .on_hover_text(&self.status.message);
                }
                _ => {
                    theme::dot_label(ui, theme::FAINT(), "Geen Launchpad");
                    ui.label(RichText::new("Speel met muis of toetsen").size(12.0).color(theme::FAINT()));
                }
            }
        });
    }

    /// Spelerbalk onderaan: hoesje en titel, bediening met voortgang, meldingen en volume.
    fn now_playing_bar(&mut self, ui: &mut egui::Ui) {
        let now = self.now();
        let full = ui.available_width();
        let side = (full * 0.3).clamp(240.0, 400.0);
        let h = 60.0;
        ui.horizontal(|ui| {
            ui.set_height(h);
            // ---- Links: liedje ----
            ui.allocate_ui_with_layout(Vec2::new(side, h), egui::Layout::left_to_right(egui::Align::Center), |ui| {
                let tex = match (&self.current_path, self.cfg.show_covers) {
                    (Some(p), true) => self.covers.get(&self.ctx, p),
                    _ => None,
                };
                theme::cover(ui, tex.as_ref(), 52.0, theme::FAINT());
                ui.add_space(4.0);
                ui.vertical(|ui| {
                    ui.add_space(9.0);
                    if let Some(job) = &self.load_job {
                        let name = job.path.file_stem().map(|f| f.to_string_lossy().to_string()).unwrap_or_default();
                        ui.label(theme::strong(short(&name, 30)));
                        ui.horizontal(|ui| {
                            ui.add(egui::Spinner::new().size(11.0).color(theme::MUTED()));
                            ui.label(theme::small_label("Analyseren…"));
                        });
                    } else if let Some(s) = &self.game.song {
                        ui.label(theme::strong(short(&s.track.title, 30)));
                        let artist = if s.track.artist.is_empty() { String::new() } else { format!("{} · ", short(&s.track.artist, 20)) };
                        ui.label(theme::small_label(format!("{artist}{} · {}", self.version_name(), self.game.difficulty.name())));
                    } else {
                        ui.label(theme::dim("Geen liedje geladen"));
                        ui.label(theme::small_label("Kies of sleep een liedje"));
                    }
                });
                if let Some(p) = self.current_path.clone() {
                    let fav = self.cfg.is_favorite(&p);
                    if theme::icon_button_sized(ui, if fav { icon::HEART_FILL } else { icon::HEART }, if fav { "Uit favorieten" } else { "Aan favorieten toevoegen" }, 30.0, fav).clicked() {
                        self.cfg.toggle_favorite(&p);
                        self.filter_dirty = true;
                    }
                }
            });
            // ---- Midden: bediening + voortgang ----
            let mid = (full - 2.0 * side).max(220.0);
            ui.allocate_ui_with_layout(Vec2::new(mid, h), egui::Layout::top_down(egui::Align::Center), |ui| {
                let has = self.game.song.is_some();
                ui.add_space(2.0);
                ui.add_enabled_ui(has, |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 10.0;
                        let w = 32.0 * 4.0 + 36.0 + 10.0 * 4.0;
                        ui.add_space(((ui.available_width() - w) / 2.0).max(0.0));
                        if theme::icon_button(ui, icon::RESTART, "Opnieuw (R)").clicked() {
                            self.game.start(now);
                        }
                        if theme::icon_button(ui, icon::PREV, "Vorig liedje (Ctrl+←)").clicked() {
                            self.next_song(-1, false);
                        }
                        let playing = self.game.running && !self.game.paused;
                        if theme::round_button(ui, if playing { icon::PAUSE } else { icon::PLAY }, if playing { "Pauze (spatie)" } else { "Start (spatie)" }, 36.0).clicked() {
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
                    ui.spacing_mut().item_spacing.x = 10.0;
                    let bar_w = (ui.available_width() - 100.0).clamp(80.0, 560.0);
                    ui.add_space(((ui.available_width() - bar_w - 100.0) / 2.0).max(0.0));
                    ui.label(RichText::new(crate::util::fmt_time(t)).size(11.0).color(theme::FAINT()));
                    let frac = if dur > 0.0 { (t / dur) as f32 } else { 0.0 };
                    let r = theme::progress_bar(ui, bar_w, frac, theme::TEXT());
                    // Klik op de balk: beginnen bij het deel van het liedje daar.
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
                    ui.label(RichText::new(crate::util::fmt_time(dur)).size(11.0).color(theme::FAINT()));
                });
            });
            // ---- Rechts: melding + volume ----
            ui.allocate_ui_with_layout(Vec2::new(ui.available_width(), h), egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.add_space(4.0);
                let mut v = self.cfg.volume;
                ui.spacing_mut().slider_width = 96.0;
                ui.spacing_mut().interact_size.y = 18.0;
                if ui.add(egui::Slider::new(&mut v, 0.0..=1.0).show_value(false)).changed() {
                    self.cfg.volume = v;
                    if let Some(a) = &self.game.audio {
                        a.set_volume(v);
                    }
                }
                ui.label(RichText::new(icon::VOLUME).size(14.0).color(theme::MUTED()));
                ui.add_space(12.0);
                if let Some((txt, kind, t0)) = &self.toast {
                    let age = now - t0;
                    if age < 5.0 {
                        let a = if age > 4.2 { ((5.0 - age) / 0.8) as f32 } else { 1.0 };
                        let (ic, col) = match kind {
                            ToastKind::Info => (icon::INFO, theme::MUTED()),
                            ToastKind::Good => (icon::CHECK, theme::GOOD),
                            ToastKind::Bad => (icon::WARNING, theme::BAD),
                        };
                        let max = (ui.available_width() / 7.5) as usize;
                        egui::Frame::new().fill(theme::RAISED().gamma_multiply(a)).corner_radius(theme::PILL).inner_margin(Margin::symmetric(12, 5)).show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.label(RichText::new(ic).size(12.0).color(col.gamma_multiply(a)));
                                ui.label(RichText::new(short(txt, max.max(10))).size(12.5).color(theme::TEXT().gamma_multiply(a)));
                            });
                        });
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
        painter.rect_filled(rect, 0.0, Color32::from_rgba_unmultiplied(238, 240, 243, 235));
        let inner = rect.shrink(28.0);
        painter.rect_stroke(inner, 22.0, Stroke::new(2.0, theme::ACCENT()), egui::StrokeKind::Inside);
        painter.text(inner.center() - Vec2::new(0.0, 28.0), egui::Align2::CENTER_CENTER, icon::ADD, egui::FontId::proportional(34.0), theme::ACCENT());
        painter.text(inner.center() + Vec2::new(0.0, 14.0), egui::Align2::CENTER_CENTER, "Laat los om toe te voegen", egui::FontId::new(20.0, theme::semibold()), theme::TEXT());
        painter.text(
            inner.center() + Vec2::new(0.0, 40.0),
            egui::Align2::CENTER_CENTER,
            "Liedje · map · .padplay-cover · Launchpad-project (ZIP of .als)",
            egui::FontId::proportional(13.0),
            theme::MUTED(),
        );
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

/// Bestandsnaam zonder tekens die Windows niet toestaat.
pub fn safe_file_name(s: &str) -> String {
    let t: String = s.chars().map(|c| if r#"<>:"/\|?*"#.contains(c) || c.is_control() { '_' } else { c }).collect();
    let t = t.trim().trim_end_matches('.').to_string();
    if t.is_empty() { "padplay".into() } else { t }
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
        const GAP: i8 = 8;
        egui::Panel::bottom("now_playing")
            .resizable(false)
            .frame(egui::Frame::new().fill(theme::BG()).inner_margin(Margin { left: GAP, right: GAP, top: 0, bottom: GAP }))
            .show(ui, |ui| {
                theme::panel(ui, Margin::symmetric(14, 8), |ui| self.now_playing_bar(ui));
            });
        egui::Panel::left("nav")
            .resizable(false)
            .exact_size(256.0)
            .frame(egui::Frame::new().fill(theme::BG()).inner_margin(Margin { left: GAP, right: 0, top: GAP, bottom: GAP }))
            .show(ui, |ui| {
                theme::panel(ui, Margin { left: 10, right: 10, top: 16, bottom: 10 }, |ui| self.sidebar(ui));
            });
        egui::CentralPanel::default().frame(egui::Frame::new().fill(theme::BG()).inner_margin(Margin::same(GAP))).show(ui, |ui| {
            theme::panel(ui, Margin { left: 28, right: 28, top: 22, bottom: 16 }, |ui| {
                if self.tab != Tab::Studio {
                    self.studio_frame = None;
                    if self.editor.rec.is_some() {
                        let now = self.now();
                        self.stop_recording(now);
                    }
                }
                match self.tab {
                    Tab::Library => self.library_view(ui),
                    Tab::Profiles => self.profiles_view(ui),
                    Tab::Play => self.play_view(ui),
                    Tab::Studio => self.editor_view(ui),
                    Tab::Projects => self.projects_view(ui),
                    Tab::Beat => self.beat_view(ui),
                    Tab::Piano => self.piano_view(ui),
                    Tab::Settings => self.settings_view(ui),
                }
            });
        });
        self.drop_overlay(&ctx);
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.beat.proj.save(&self.beat.id);
        self.cfg.beat_last = Some(self.beat.id.clone());
        if let Some(s) = &self.game.song {
            self.versions.sync_active(&s.map);
            self.versions.save(&s.key);
        }
        self.cfg.save();
        self.library.save();
        self.scores.save();
        if let Some(a) = &self.game.audio {
            a.stop_all();
        }
        self.device.shutdown();
    }
}
