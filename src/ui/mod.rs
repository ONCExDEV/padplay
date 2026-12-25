//! De app: zwevende panelen (zijbalk, hoofdvlak, spelerbalk), achtergrondtaken en de koppeling
//! tussen Launchpad, spel en scherm.

mod ai;
mod autoshow;
mod backup;
mod beat_maker;
mod blend;
mod clip_edit;
mod covers;
mod deck;
mod designer;
pub mod dialog;
mod drawing;
mod drums;
mod edge_panel;
mod editor;
mod extras;
mod fx_search;
mod home;
mod library;
mod light_timeline;
mod looper;
mod looper_view;
mod notes;
mod pad_view;
mod panes;
mod perform;
mod play;
mod player;
mod profiles;
mod projects;
mod quick;
pub mod remote;
mod samples;
mod samples_view;
mod settings;
mod shell;
mod stage;
mod storage;
mod studio;
mod take;
pub mod theme;
mod timeline;
mod timing;
mod updater;
mod versions;
mod video;

use crate::audio::{AudioEngine, engine::output_device_names};
use crate::config::Config;
use crate::device::{DeviceManager, DeviceStatus, Frame, Pad, PadEvent, Rgb};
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
    /// Startscherm: verder waar je was.
    Home,
    Library,
    Profiles,
    Play,
    /// Podium: alleen de Launchpad, donker tot je drukt.
    Stage,
    Studio,
    /// Stukjes uit liedjes op de pads.
    Samples,
    /// Loopen en stapelen op een tijdlijn.
    Looper,
    Projects,
    Settings,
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
    /// Cover uit een cover-ZIP: wordt toegepast zodra dit liedje geladen is.
    pending_cover: Option<(PathBuf, map::CoverFile)>,
    scan_job: Option<ScanJob>,
    analyze_job: Option<AnalyzeJob>,
    kit_job: Option<KitJob>,
    /// De drums die jij niet speelt worden bij de melodie gemengd.
    rest_job: Option<Receiver<(String, crate::analysis::pieces::Gone, crate::audio::SongBuffer)>>,
    /// WAV-export op de achtergrond.
    wav_job: Option<Receiver<Result<PathBuf, String>>>,
    toast: Option<(String, ToastKind, f64)>,
    /// Wat de knop in de melding terugzet.
    undo: Option<shell::Undo>,
    device_frame: Frame,
    screen_frame: Frame,
    pad_state: PadState,
    status: DeviceStatus,
    status_time: f64,
    audio_error: Option<String>,
    /// Een nieuwe geluidsuitgang openen op de achtergrond (`None` = de gewenste is er nog niet).
    audio_job: Option<Receiver<Option<Result<AudioEngine, String>>>>,
    audio_retry: f64,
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
    /// Verwerkingstijd binnen PadPlay (Instellingen → Geluid).
    timing: timing::InternalTiming,
    /// Tabblad van de vorige frame (om bij het openen van de Studio het spel te pauzeren).
    prev_tab: Tab,
    covers: covers::Covers,
    /// Bewaarde versies van het geladen liedje.
    versions: Versions,
    versions_dirty: bool,
    version_sync_time: f64,
    /// Versie die nu hernoemd wordt: (index, tekst).
    version_rename: Option<(usize, String)>,
    /// Venster "Naam aanpassen" in de bibliotheek.
    rename: Option<library::Rename>,
    /// De afspeelbalk onderaan.
    player: player::Player,
    /// Bibliotheek: gekozen eigen afspeellijst (anders het filter uit de instellingen).
    playlist: Option<u32>,
    /// Lijst of map die nu een andere naam krijgt: (soort, nummer, tekst).
    naming: Option<shell::Naming>,
    /// Dit liedje in beeld schuiven.
    scroll_to: Option<usize>,
    /// Instellingen: gekozen categorie.
    settings_page: settings::SettingsPage,
    /// Volgt de muziekmappen: nieuwe en verwijderde liedjes verschijnen vanzelf.
    watcher: Watcher,
    rescan_pending: bool,
    /// Bibliotheek: liedjes die je met Ctrl of Shift samen gekozen hebt.
    marked: std::collections::HashSet<PathBuf>,
    /// Het liedje dat je zelf als laatste aanklikte.
    picked: Option<PathBuf>,
    /// Profielen: kaartjes (opnieuw opgebouwd als er iets verandert) en het liedjeskiezer-venster.
    profiles: Option<Vec<profiles::ProfileCard>>,
    profile_pick: Option<String>,
    /// Stand van het scherm Covers.
    cover_ui: profiles::CoverScreen,
    home: home::HomeState,
    /// Wat er moet gebeuren zodra het liedje geladen is.
    pending_profile: Option<(PathBuf, profiles::ProfileAction)>,
    /// Licht-ontwerper: eigen presets maken (venster boven de Studio).
    designer: Option<designer::Designer>,
    /// Teken-editor: zelf een licht tekenen, beeldje voor beeldje.
    drawer: Option<drawing::DrawEditor>,
    /// Geïmporteerde Launchpad-projecten: bibliotheek, import, speler.
    projects: projects::ProjectsState,
    stage: stage::StageState,
    /// Optionele downloads en het splitsen van liedjes.
    extras: extras::Extras,
    storage: storage::Storage,
    ai_page: ai::AiPage,
    deck: deck::Deck,
    samples: samples::SamplesState,
    looper: looper::LooperState,
    perform: perform::PerformState,
    autoshow: autoshow::AutoShow,
    video: video::VideoState,
    backup: backup::BackupState,
    /// Snel zoeken (Ctrl+K), als het open is.
    quick: Option<quick::Quick>,
    /// Volume dat het laatst naar de geluidskaart ging (NaN = opnieuw sturen).
    volume_sent: f32,
    brightness_sent: f32,
    led_color_sent: Option<crate::device::LedColor>,
    /// Nieuwere versie op GitHub (controle bij het opstarten).
    update: updater::UpdateState,
    /// Alleen in het venster van de AI: de bediening van buitenaf.
    /// De kleuren waarin het venster zijn pictogram nu heeft.
    logo_sent: Option<([u8; 3], [u8; 3])>,
    remote: Option<remote::Remote>,
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        let cfg = Config::load();
        crate::i18n::set(cfg.language);
        crate::lights::drawing::register_all(&cfg.drawings);
        theme::load_folds(&cfg.folds);
        theme::own_colors(&cfg.theme_colors);
        theme::apply(&cc.egui_ctx, theme::resolve(cfg.theme, &cc.egui_ctx));
        let ctx = cc.egui_ctx.clone();
        let waker_ctx = ctx.clone();
        let device = DeviceManager::start(Arc::new(move || waker_ctx.request_repaint()), cfg.manual_ports.clone(), cfg.preferred_model);
        let (audio, audio_error) = match AudioEngine::start_with(cfg.audio_device.as_deref(), cfg.audio_buffer) {
            Ok(a) => {
                a.set_volume(cfg.loudness());
                (Some(a), None)
            }
            Err(e) => (None, Some(tf!("Geen geluid: {e}", "No sound: {e}"))),
        };
        let mut game = Game::new(audio);
        game.mode = cfg.mode;
        game.difficulty = cfg.difficulty;
        game.buttons = cfg.buttons.clone();
        game.idle = cfg.idle;
        game.looper.quantize = cfg.loop_quantize;
        let library = Library::load();
        // In de balk staat het laatste liedje klaar, stil.
        let player_track = cfg.player_track.clone().or_else(|| cfg.recent.first().cloned()).filter(|p| library.find(p).is_some());
        let wake = ctx.clone();
        let watcher = Watcher::start(library.folders.clone(), move || wake.request_repaint());
        let mut app = Self {
            designer: None,
            drawer: None,
            covers: covers::Covers::new(ctx.clone()),
            ctx,
            saved_cfg: cfg.clone(),
            cfg,
            library,
            scores: Scores::load(),
            game,
            device,
            clock: Instant::now(),
            tab: Tab::Home,
            search: String::new(),
            filtered: Vec::new(),
            filter_dirty: true,
            selected: None,
            current_path: None,
            load_job: None,
            pending_cover: None,
            scan_job: None,
            analyze_job: None,
            kit_job: None,
            rest_job: None,
            wav_job: None,
            toast: None,
            undo: None,
            device_frame: Frame::default(),
            screen_frame: Frame::default(),
            pad_state: PadState::default(),
            status: DeviceStatus::default(),
            status_time: -10.0,
            audio_error,
            audio_job: None,
            audio_retry: 0.0,
            result_handled: false,
            new_record: false,
            finished_at: None,
            test_lights_until: 0.0,
            audio_devices: output_device_names(),
            editor: editor::EditorState::default(),
            studio_frame: None,
            studio_events: Vec::new(),
            timing: Default::default(),
            prev_tab: Tab::Home,
            versions: Versions::default(),
            versions_dirty: false,
            version_sync_time: 0.0,
            version_rename: None,
            rename: None,
            player: player::Player::new(player_track),
            playlist: None,
            naming: None,
            scroll_to: None,
            settings_page: settings::SettingsPage::default(),
            watcher,
            rescan_pending: false,
            marked: Default::default(),
            picked: None,
            profiles: None,
            profile_pick: None,
            cover_ui: Default::default(),
            home: Default::default(),
            pending_profile: None,
            projects: projects::ProjectsState::default(),
            stage: Default::default(),
            extras: Default::default(),
            storage: Default::default(),
            ai_page: Default::default(),
            deck: Default::default(),
            samples: Default::default(),
            looper: Default::default(),
            perform: Default::default(),
            autoshow: Default::default(),
            video: Default::default(),
            backup: Default::default(),
            quick: None,
            volume_sent: f32::NAN,
            brightness_sent: f32::NAN,
            led_color_sent: None,
            update: updater::UpdateState::start_check(&cc.egui_ctx),
            logo_sent: None,
            remote: remote::Remote::start(&cc.egui_ctx),
        };
        app.covers.set_art(app.library.tracks.iter().filter_map(|t| t.art.clone().map(|a| (t.path.clone(), a))).collect());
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

    fn toast(&mut self, text: impl Into<String>, kind: ToastKind) {
        self.toast = Some((text.into(), kind, self.now()));
        self.undo = None;
    }

    fn toast_info(&mut self, text: impl Into<String>) {
        self.toast(text, ToastKind::Info);
    }

    fn toast_good(&mut self, text: impl Into<String>) {
        self.toast(text, ToastKind::Good);
    }

    fn toast_bad(&mut self, text: impl Into<String>) {
        self.toast(text, ToastKind::Bad);
    }

    /// Melding met een knop om het terug te draaien.
    fn toast_undo(&mut self, text: impl Into<String>, undo: shell::Undo) {
        self.toast(text, ToastKind::Info);
        self.undo = Some(undo);
    }

    // ---------- achtergrondtaken ----------

    /// Verplaatste en opnieuw getagde liedjes houden hun covers, hartje en plek in afspeellijsten.
    fn follow_moved(&mut self, tracks: &[crate::song::Track]) {
        let mut before = std::mem::take(&mut self.library.gone);
        before.extend(self.library.tracks.iter().cloned());
        let (moved, gone) = crate::song::moved::compare(&before, tracks);
        self.library.gone = gone;
        if !moved.is_empty() {
            crate::samples::follow_moved(&moved);
            crate::mix::follow_moved(&moved);
            for m in &moved {
                self.deck.forget(&m.from);
            }
        }
        let data = crate::util::data_dir();
        for m in &moved {
            crate::song::moved::move_data(&data, m);
            if let Some(s) = self.game.song.as_mut().filter(|s| s.key == m.old_key) {
                s.key = m.new_key.clone();
                s.track.path = m.to.clone();
            }
            if m.from != m.to {
                self.cfg.replace_path(&m.from, &m.to);
                self.player.moved(&m.from, &m.to);
                for p in [&mut self.current_path, &mut self.picked].into_iter().flatten().filter(|p| **p == m.from) {
                    *p = m.to.clone();
                }
            }
        }
        if !moved.is_empty() {
            self.samples_reload();
            self.looper_reload();
        }
    }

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
            self.toast_good(t!("Alle liedjes zijn al geanalyseerd", "All songs are already analysed"));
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
                    // Eén bestand waar de analyse op vastloopt houdt de rest niet tegen.
                    let bpm = std::panic::catch_unwind(|| game::loader::analyze_only(t).ok()).unwrap_or(None);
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
        let song_key = key.clone();
        // Met de AI erbij worden de drums veel schoner; dat duurt ongeveer een minuut.
        // Alleen even de klanken laten zien: dan niet ook nog opnieuw splitsen.
        let old = crate::song::parts::dated(&key) && !self.editor.drums.peek;
        let ai = crate::download::Extra::Split.ready() && (old || !crate::song::parts::exists(&key));
        let (path, title) = (s.track.path.clone(), s.track.title.clone());
        std::thread::spawn(move || {
            if ai {
                let split = crate::analysis::split::split_file(&path, &Default::default()).and_then(|x| crate::song::parts::save(&song_key, &title, &x));
                if let Err(e) = split {
                    eprintln!("splitsen: {e:#}");
                }
            }
            let _ = tx.send(game::loader::compute_stems(&song_key, &buffer, rate));
            ctx.request_repaint();
        });
        self.kit_job = Some(KitJob { key, zone, melody_only, rx });
        if self.editor.drums.peek {
            return;
        }
        self.toast_info(tf!(
            "Drums worden uit het liedje gehaald… ({})",
            "Taking the drums out of the song… ({})",
            if ai { t!("ongeveer een minuut", "about a minute") } else { t!("een paar seconden", "a few seconds") }
        ));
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
        s.load_sounds();
        map::save(&s.key, &s.map);
        self.game.refresh_buffers();
        self.game.reset();
        self.editor.kit_sel = None;
        if melody_only && n == 0 {
            self.toast_info(t!("Drumkit klaar · geen duidelijke drumklappen gevonden in dit liedje", "Drum kit ready · no clear drum hits found in this song"));
        } else if melody_only {
            self.toast_good(tf!("Drumkit klaar · melodie zonder drums · {n} klappen aangewezen", "Drum kit ready · melody without drums · {n} hits marked"));
        } else {
            self.toast_good(t!("Drumkit klaar · druk op een pad om te spelen", "Drum kit ready · press a pad to play"));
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
        self.toast_good(t!("Drumkit verwijderd", "Drum kit deleted"));
    }

    /// Sessie stoppen en als WAV bewaren (mengen gebeurt op de achtergrond).
    fn finish_session(&mut self, now: f64) {
        let events = self.game.stop_session(now);
        if events.is_empty() {
            self.toast_info(t!("Sessie gestopt: er is niets gespeeld", "Session stopped: nothing was played"));
            return;
        }
        let buffers = self.game.session_buffers();
        let rate = self.game.audio_rate();
        let name = self.game.song.as_ref().map(|s| format!("{} - PadPlay.wav", safe_file_name(&s.track.display()))).unwrap_or_else(|| "PadPlay.wav".into());
        let Some(path) = dialog::save(t!("Sessie bewaren als WAV", "Save session as WAV"), &name, &[("WAV", "wav")]) else {
            self.toast_info(t!("Sessie niet bewaard", "Session not saved"));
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
        self.toast_info(t!("Sessie wordt gemengd…", "Mixing the session…"));
    }

    fn poll_jobs(&mut self) {
        // Iets niet kunnen lezen of bewaren mag nooit stil gebeuren.
        if self.toast.as_ref().is_none_or(|t| self.now() - t.2 > 4.0)
            && let Some(p) = crate::util::next_problem()
        {
            self.toast_bad(p);
        }
        if let Some(rx) = &self.wav_job
            && let Some(r) = answer(rx, || Err(t!("onverwacht gestopt", "stopped unexpectedly").into()))
        {
            self.wav_job = None;
            match r {
                Ok(p) => self.toast_good(tf!("Bewaard: {}", "Saved: {}", p.file_name().map(|f| f.to_string_lossy().to_string()).unwrap_or_default())),
                Err(e) => self.toast_bad(tf!("WAV bewaren mislukt: {e}", "Could not save the WAV: {e}")),
            }
        }
        if let Some(job) = &self.load_job
            && let Some(res) = answer(&job.rx, || Err(t!("het bestand kon niet verwerkt worden", "the file could not be processed").into()))
        {
            let job = self.load_job.take().unwrap();
            match res {
                Ok(song) => {
                    // Het opnameconcept blijft bij het vorige liedje.
                    let now = self.now();
                    self.settle_recording(now);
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
                    if self.tab != Tab::Library {
                        self.cfg.push_recent(&job.path);
                    }
                    // Het Podium heeft zijn eigen stand.
                    if !self.game.on_stage() {
                        self.game.mode = self.cfg.mode;
                    }
                    self.game.difficulty = song.map.difficulty;
                    self.game.set_song(song);
                    let sub = self.editor.sub;
                    self.editor = editor::EditorState::default();
                    self.editor.sub = sub;
                    self.result_handled = false;
                    self.finished_at = None;
                    if self.tab == Tab::Play && self.cfg.scroll_title && !job.autostart {
                        self.device.scroll_text(&title, Rgb::new(52, 211, 153), false, 6);
                    }
                    if self.tab != Tab::Studio && job.autostart {
                        let now = self.now();
                        self.game.start(now);
                    }
                    // Vanuit Profielen: nu pas de lege Launchpad maken of de versie openen.
                    if let Some((p, action)) = self.pending_profile.take()
                        && p == job.path
                    {
                        self.run_profile_action(action);
                    }
                    // Uit een cover-ZIP: nu de cover erop zetten.
                    if let Some((p, cf)) = self.pending_cover.take()
                        && p == job.path
                    {
                        self.apply_cover(cf);
                    }
                }
                Err(e) => {
                    self.pending_profile = None;
                    self.pending_cover = None;
                    self.toast_bad(tf!("Kan liedje niet laden: {e}", "Cannot load the song: {e}"));
                }
            }
        }
        let kit = self.kit_job.as_ref().map(|j| j.rx.try_recv());
        if let Some(Err(crossbeam_channel::TryRecvError::Disconnected)) = kit {
            self.kit_job = None;
            self.toast_bad(t!("De drums van dit liedje konden niet klaargezet worden", "Could not prepare the drums of this song"));
        }
        if let Some(Ok(stems)) = kit {
            let job = self.kit_job.take().unwrap();
            let hits = stems.hits.clone();
            let mine = self.game.song.as_ref().is_some_and(|s| s.key == job.key);
            if mine {
                if let Some(s) = &mut self.game.song {
                    s.stems = Some(stems);
                }
                let free = self.game.song.as_ref().and_then(|s| s.map.kit.as_ref()).is_some_and(|k| k.zone == Zone::Free);
                match job.zone {
                    // Alleen om de klanken te laten zien.
                    _ if std::mem::take(&mut self.editor.drums.peek) => {}
                    Some(z) => self.install_kit(z, &hits, job.melody_only),
                    None if self.editor.drums.want.is_some() => {
                        let kinds = self.editor.drums.want.take().unwrap_or_default();
                        self.install_own_drums(&kinds);
                    }
                    None if free => self.own_drums_resplit(),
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
                        let m = if melody { t!(" · melodie zonder drums", " · melody without drums") } else { "" };
                        self.toast_good(tf!("Drums uit het liedje gehaald{m} · {n} klappen aangewezen", "Drums taken out of the song{m} · {n} hits marked"));
                        if std::mem::take(&mut self.editor.kit_from_song) {
                            self.kit_sounds(true);
                        }
                    }
                }
            }
        }
        self.rest_tick();
        // Map gevolgd: er kwam iets bij of ging iets weg.
        if self.watcher.changed() {
            self.start_scan();
        }
        if let Some(job) = &self.scan_job
            && let Some(mut tracks) = answer(&job.rx, || self.library.tracks.clone())
        {
            let old_paths: std::collections::HashSet<PathBuf> = self.library.tracks.iter().map(|t| t.path.clone()).collect();
            // Tempo's die tijdens het scannen bekend werden niet kwijtraken.
            let known: std::collections::HashMap<&PathBuf, &Track> = self.library.tracks.iter().filter(|o| o.bpm.is_some()).map(|o| (&o.path, o)).collect();
            for t in tracks.iter_mut().filter(|t| t.bpm.is_none()) {
                if let Some(old) = known.get(&t.path) {
                    t.bpm = old.bpm;
                    t.duration = old.duration;
                }
            }
            let added = tracks.iter().filter(|t| !old_paths.contains(&t.path)).count();
            let removed = old_paths.len() + added - tracks.len();
            self.follow_moved(&tracks);
            self.library.tracks = tracks;
            self.library.save();
            self.covers.set_art(self.library.tracks.iter().filter_map(|t| t.art.clone().map(|a| (t.path.clone(), a))).collect());
            self.scan_job = None;
            self.filter_dirty = true;
            self.profiles = None;
            let n = self.library.tracks.len();
            match (added, removed) {
                (0, 0) => {}
                _ if old_paths.is_empty() => self.toast_info(tf!("{} in je bibliotheek", "{} in your library", songs(n))),
                (a, 0) => self.toast_good(tf!("{} erbij · {n} in totaal", "{} added · {n} in total", songs(a))),
                (0, r) => self.toast_info(tf!("{} weg · {n} in totaal", "{} gone · {n} in total", songs(r))),
                (a, r) => self.toast_info(tf!("{a} erbij, {r} weg · {n} in totaal", "{a} added, {r} gone · {n} in total")),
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
                let (total, n, stopped) = (job.total, job.done.load(Ordering::Relaxed), job.cancel.load(Ordering::Relaxed));
                self.analyze_job = None;
                if stopped {
                    self.toast_info(tf!("Analyse gestopt · {n} van {total} liedjes gedaan", "Analysis stopped · {n} of {total} songs done"));
                } else {
                    self.toast_good(tf!("Analyse klaar · {}", "Analysis done · {}", songs(total)));
                }
            }
        }
    }

    // ---------- elke frame ----------

    /// Laat de Studio de Launchpad overnemen (voorbeeld van lichten, pads kiezen, opnemen)? In de
    /// Studio hoort de Launchpad altijd bij de Studio; een lopend spel is dan gepauzeerd.
    fn studio_owns_device(&self) -> bool {
        self.tab == Tab::Studio
    }

    /// Hoort de Launchpad bij het spel? Alleen in Spelen en op het Podium.
    fn game_owns_device(&self) -> bool {
        matches!(self.tab, Tab::Play | Tab::Stage)
    }

    /// Staat dit onderdeel aan? Spelen en de Looper zijn standaard verborgen.
    pub(super) fn tab_on(&self, tab: Tab) -> bool {
        match tab {
            Tab::Play => self.cfg.play_tab,
            Tab::Looper => self.cfg.looper_tab,
            _ => true,
        }
    }

    /// Geluid hoort bij het scherm waar je het startte: naar een ander scherm gaan maakt alles stil.
    /// Alleen de afspeelbalk loopt door op de schermen waar hij te zien is.
    fn silence_left_screen(&mut self, now: f64) {
        if self.tab == self.prev_tab {
            return;
        }
        match self.prev_tab {
            Tab::Studio => {
                self.studio_stop(now);
                self.autoshow_stop();
                self.take_stop_play();
                self.editor.audio_preview = None;
            }
            Tab::Samples => self.samples_silence(),
            Tab::Projects | Tab::Stage => self.projects.silence(),
            _ => {}
        }
        // Van Spelen naar het Podium loopt het spel gewoon door.
        if !(self.game_owns_device() && self.game.running && !self.game.paused)
            && let Some(a) = &self.game.audio
        {
            a.stop_all();
        }
    }

    /// Wie Spelen verlaat, pauzeert het spel: drukken, geluid en lichten horen dan bij het nieuwe
    /// scherm.
    fn pause_game_outside_play(&mut self, now: f64) {
        if self.tab != self.prev_tab && !self.game_owns_device() {
            self.device.stop_text();
            if self.game.running && !self.game.paused {
                self.game.toggle_pause(now);
            }
        }
        self.prev_tab = self.tab;
    }

    fn tick(&mut self) {
        let now = self.now();
        // Een onderdeel dat uit staat kan niet open blijven.
        if !self.tab_on(self.tab) {
            self.tab = Tab::Home;
        }
        self.silence_left_screen(now);
        self.stage_tick(now);
        self.pause_game_outside_play(now);
        self.audio_tick(now);
        self.player_tick();
        // Volume geldt voor alles: spelen, projecten, Studio en beluisteren.
        let loud = self.cfg.loudness();
        if loud != self.volume_sent {
            self.volume_sent = loud;
            if let Some(a) = &self.game.audio {
                a.set_volume(loud);
            }
        }
        // Helderheid van de Launchpad; het Podium heeft er een eigen regelaar bovenop.
        let bright = self.cfg.brightness * if self.tab == Tab::Stage { self.cfg.stage_brightness } else { 1.0 };
        if bright != self.brightness_sent {
            self.brightness_sent = bright;
            self.device.set_brightness(bright);
        }
        if self.led_color_sent != Some(self.cfg.led_color) {
            self.led_color_sent = Some(self.cfg.led_color);
            self.device.set_colors(self.cfg.led_color);
        }
        // Instellingen doorgeven.
        self.game.settings = self.cfg.game;
        // Thema en taal: direct wisselen bij een andere keuze, het thema ook als Windows wisselt.
        let look = theme::resolve(self.cfg.theme, &self.ctx);
        if theme::own_colors(&self.cfg.theme_colors) || !theme::is_set(look) {
            theme::set(&self.ctx, look);
        }
        if self.logo_sent != Some(theme::logo_colors()) {
            self.logo_sent = Some(theme::logo_colors());
            let icon = crate::logo_icon(theme::logo_colors());
            self.ctx.send_viewport_cmd(egui::ViewportCommand::Icon(Some(Arc::new(icon))));
        }
        crate::i18n::set(self.cfg.language);
        self.game.lights.settings = self.cfg.show;
        if self.game.buttons != self.cfg.buttons {
            self.game.buttons = self.cfg.buttons.clone();
        }
        self.game.idle = self.cfg.idle;
        self.cfg.loop_quantize = self.game.looper.quantize;
        let studio = self.studio_owns_device();
        let game = self.game_owns_device();
        self.projects_tick();
        let mut events = self.device.poll_events();
        if let Some(r) = &mut self.remote {
            events.extend(std::mem::take(&mut r.pads).into_iter().map(|event| crate::device::TimedPadEvent { event, at: Instant::now() }));
        }
        for timed in events {
            let ev = timed.event;
            // Teken-editor open: pads op de Launchpad tekenen mee.
            if studio && self.drawer_event(ev) {
                continue;
            }
            if self.stage_fx()
                && let Some(i) = ev.pad.right_index()
            {
                self.perform_button(i as usize, ev.pressed);
                continue;
            }
            if self.project_hw_event(ev) {
                continue;
            }
            if studio && (ev.pad.is_grid() || ev.pad.right_index().is_some() || (self.editor.rec.is_some() && ev.pad.top_index().is_some())) {
                // Tijdens het opnemen hoort ook de bovenrij bij de opname (← = vorige druk weg).
                self.studio_events.push(ev);
            } else if game {
                self.game.handle(ev, now);
                if ev.pressed {
                    self.timing.handled_press(timed.at);
                }
            } else if self.samples_owns_device() {
                self.samples_event(ev);
            } else if self.tab == Tab::Looper {
                self.looper_event(ev, timed.at);
            } else if !studio {
                self.player_button(ev);
            }
        }
        self.handle_actions();
        self.game.update(now);
        if !studio {
            self.game.show_drums(now);
        }
        let (mut dev, scr) = if studio {
            // Studio levert een volledig beeld, inclusief uitgeschakelde randknoppen.
            let frame = self.designer_frame(now).or_else(|| self.drawer_frame(now)).or_else(|| self.studio_frame.clone()).unwrap_or_default();
            (frame, Frame::default())
        } else if game {
            let level = self.game.audio.as_ref().map(|a| a.level()).unwrap_or(0.0);
            self.game.render(now, (level * 1.6).min(1.0))
        } else if self.samples_owns_device() {
            (self.samples_frame(now), Frame::default())
        } else if self.tab == Tab::Looper {
            (self.looper_frame(now), Frame::default())
        } else {
            (self.player_frame(now), Frame::default())
        };
        let mut scr = scr;
        if self.stage_fx() {
            self.perform_column(&mut dev, 8);
            self.perform_column(&mut scr, 8);
        }
        if self.tab == Tab::Settings && now < self.test_lights_until {
            test_pattern(&mut dev, now);
        }
        // Een geopend project (of de hardwaretest) stuurt de lampjes zelf, met paletkleuren.
        if !self.project_owns_device() {
            self.device.set_frame(&dev);
        }
        self.timing.light_ready();
        self.device_frame = dev;
        self.screen_frame = scr;
        // Status van de Launchpad af en toe ophalen.
        if now - self.status_time > 0.5 {
            self.status = self.device.status();
            self.status_time = now;
            // De Launchpad zelf niet als keyboard openen.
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
            if self.tab == Tab::Play && self.status.connected.is_some() && self.cfg.scroll_title {
                let grade = self.game.stats.grade();
                let txt = if self.game.stats.total() > 0 { format!("{grade} {}", self.game.stats.score) } else { t!("Klaar!", "Done!").into() };
                self.device.scroll_text(&txt, Rgb::new(52, 211, 153), false, 5);
            }
        }
        if !self.game.finished {
            self.result_handled = false;
            self.finished_at = None;
        }
        if self.cfg.auto_next
            && self.tab == Tab::Play
            && self.load_job.is_none()
            && let Some(f) = self.finished_at
            && now - f > 4.0
        {
            self.finished_at = None;
            self.next_song(1, true);
        }
        self.extras_tick();
        self.deck_tick();
        self.samples_tick();
        self.looper_tick();
        self.perform_tick();
        self.video_tick(now);
        self.backup_tick();
        self.autoshow_tick(now);
        self.poll_jobs();
        let pointer_down = self.ctx.input(|i| i.pointer.any_down());
        // Iets aangepast in de Studio zonder eigen cover: dat wordt er vanzelf een. Zo is alles altijd
        // bewaard en hoef je nergens op te slaan.
        if self.tab == Tab::Studio && !pointer_down && !self.studio_recording() {
            self.adopt_edits();
        }
        // De actieve versie volgt elke aanpassing.
        if now - self.version_sync_time > 0.4 && !self.studio_recording() {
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
        if self.game.mode != self.cfg.mode && !self.game.on_stage() {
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
        // In Samples en de Looper is een geluidsbestand materiaal, geen nieuw liedje.
        if dropped.iter().any(|p| crate::audio::is_audio_file(p)) {
            if self.tab == Tab::Samples {
                return self.samples_add_files(&dropped);
            }
            if self.tab == Tab::Looper {
                return self.looper_add_files(&dropped);
            }
        }
        // Een cover met liedje (ZIP van PadPlay) openen; die is geen Launchpad-project.
        if let Some(zip) = dropped.iter().find(|p| map::is_cover_zip(p)) {
            let zip = zip.clone();
            self.import_cover(&zip);
            return;
        }
        // Launchpad-projecten (ZIP, .als, projectmap) gaan naar Projecten, niet naar de muziek.
        let projects: Vec<PathBuf> = dropped.iter().filter(|p| crate::project::importer::is_project_drop(p)).cloned().collect();
        if !projects.is_empty() {
            self.import_projects(projects);
            return;
        }
        if let Some(list) = dropped.iter().find(|p| crate::song::m3u::is_playlist(p)) {
            self.import_playlist(&list.clone());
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
            self.toast_info(tf!(
                "Staat niet in je muziekmap ({folder}): zet het liedje in die map, dan verschijnt het vanzelf",
                "Not in your music folder ({folder}): put the song there and it shows up by itself"
            ));
        }
        if let Some(i) = first {
            // Een los liedje erin slepen: meteen in de Studio openen om het zelf in te richten.
            self.selected = Some(i);
            self.load_track(i, false);
            self.tab = Tab::Studio;
        }
    }

    /// Een gedeelde cover importeren: een `.padplay` op het geladen liedje, of een cover-ZIP (cover
    /// met liedje): het liedje gaat naar de muziekmap, wordt geopend en krijgt de cover.
    fn import_cover(&mut self, path: &std::path::Path) {
        if path.extension().is_some_and(|e| e.eq_ignore_ascii_case("zip")) {
            self.import_cover_zip(path);
            return;
        }
        let Some(cf) = crate::util::load_json::<map::CoverFile>(path) else {
            self.toast_bad(t!("Dit is geen geldig PadPlay-coverbestand", "This is not a valid PadPlay cover file"));
            return;
        };
        self.apply_cover(cf);
    }

    fn import_cover_zip(&mut self, path: &std::path::Path) {
        // De AI zet nooit iets in de muziekmap van de gebruiker.
        let dest = self.library.folder().filter(|_| crate::util::ai_home().is_none()).map(std::path::Path::to_path_buf).unwrap_or_else(|| crate::util::data_dir().join("liedjes"));
        let (cf, song) = match map::open_cover_zip(path, &dest) {
            Ok(x) => x,
            Err(e) => {
                self.toast_bad(tf!("Importeren mislukt: {e:#}", "Import failed: {e:#}"));
                return;
            }
        };
        // Een nieuw bestand in de muziekmap zelf verschijnt ook bij de volgende scan; hier meteen.
        let Some(i) = self.library.add_file(&song) else {
            self.toast_bad(t!("Het liedje uit de ZIP kan niet aan de bibliotheek worden toegevoegd", "Cannot add the song from the ZIP to your library"));
            return;
        };
        self.library.save();
        self.filter_dirty = true;
        self.toast_info(tf!("'{}' wordt geopend met de cover…", "Opening '{}' with the cover…", cf.title));
        self.pending_cover = Some((song, cf));
        self.selected = Some(i);
        self.load_track(i, false);
        self.tab = Tab::Studio;
    }

    /// Een cover toepassen op het geladen liedje.
    fn apply_cover(&mut self, cf: map::CoverFile) {
        let Some(song_dur) = self.game.song.as_ref().map(|s| s.analysis.duration) else {
            self.toast_info(tf!("Open eerst '{}' en importeer de cover dan opnieuw", "Open '{}' first, then import the cover again", cf.title));
            return;
        };
        let mismatch = (song_dur - cf.duration).abs() > 3.0;
        let Some(s) = &mut self.game.song else { return };
        let mut m = cf.map;
        m.edited = true;
        // Een gedeeld bestand kan beschadigd of met de hand aangepast zijn.
        let repairs = m.sanitize();
        if m.groups.is_empty() || m.slices.is_empty() {
            self.toast_bad(t!("Dit coverbestand bevat geen bruikbare pads", "This cover file has no usable pads"));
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
        crate::lights::drawing::register_all(&m.drawings);
        s.map = m;
        map::save(&s.key, &s.map);
        s.load_sounds();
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
            self.toast_info(tf!("Cover '{title}' geïmporteerd, met reparaties: {}", "Cover '{title}' imported, with repairs: {}", repairs.join("; ")));
        } else if mismatch {
            self.toast_info(tf!(
                "Cover '{title}' geïmporteerd · let op: gemaakt voor een liedje van een andere lengte",
                "Cover '{title}' imported · note: it was made for a song of a different length"
            ));
        } else {
            self.toast_good(tf!("Cover '{title}' geïmporteerd", "Cover '{title}' imported"));
        }
    }

    fn export_cover(&mut self, with_audio: bool) {
        let Some(s) = &self.game.song else { return };
        let cf = map::CoverFile { app: "PadPlay".into(), title: s.track.title.clone(), artist: s.track.artist.clone(), duration: s.analysis.duration, map: s.map.clone() };
        let name = safe_file_name(&s.track.display());
        let (title, filter, ext) = if with_audio {
            (t!("Cover met liedje bewaren", "Save cover with song"), t!("ZIP-archief", "ZIP archive"), "zip")
        } else {
            (t!("Cover bewaren", "Save cover"), t!("PadPlay-cover", "PadPlay cover"), "padplay")
        };
        let Some(p) = dialog::save(title, &format!("{name}.{ext}"), &[(filter, ext)]) else { return };
        let result = if with_audio {
            if !p.extension().and_then(|ext| ext.to_str()).is_some_and(|ext| ext.eq_ignore_ascii_case("zip")) {
                self.toast_bad(t!("Gebruik .zip als bestandsextensie voor de cover met liedje", "Use .zip as the file extension for a cover with its song"));
                return;
            }
            cf.save_with_audio(&p, &name, &s.track.path)
        } else {
            crate::util::save_json(&p, &cf)
        };
        match result {
            Ok(()) => self.toast_good(if with_audio { t!("Cover met liedje bewaard", "Cover with song saved") } else { t!("Cover bewaard", "Cover saved") }),
            Err(e) => self.toast_bad(tf!("Bewaren mislukt: {e:#}", "Could not save: {e:#}")),
        }
    }

    fn keyboard(&mut self, ctx: &egui::Context) {
        // Zoeken kan overal, ook terwijl je in een veld staat. Op het Podium is dat de kiezer daar.
        let busy = self.designer.is_some() || self.drawer.is_some() || self.studio_recording() || self.looper.recording();
        if !busy && ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::K)) {
            match self.tab {
                Tab::Stage => self.open_stage_picker(),
                _ if self.quick.is_some() => self.quick = None,
                _ => self.quick_open(),
            }
            return;
        }
        if self.quick.is_some() || theme::typing(ctx) || self.designer.is_some() || self.drawer.is_some() {
            return;
        }
        let now = self.now();
        let events = ctx.input(|i| i.events.clone());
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
                // Volume: overal hetzelfde.
                Key::ArrowUp if modifiers.command => self.cfg.nudge_volume(0.05),
                Key::ArrowDown if modifiers.command => self.cfg.nudge_volume(-0.05),
                Key::M if modifiers.command => self.cfg.muted = !self.cfg.muted,
                Key::F1 if !matches!(self.tab, Tab::Play | Tab::Stage) && !busy => {
                    self.tab = Tab::Settings;
                    self.settings_page = settings::SettingsPage::Keys;
                }
                _ if self.tab == Tab::Stage => self.stage_key(key, modifiers, now),
                _ if self.tab == Tab::Samples && self.samples_key(key, modifiers) => {}
                _ if self.tab == Tab::Looper && self.looper_key(key, modifiers) => {}
                // Opname nakijken: eigen sneltoetsen (ongedaan maken, weghalen, schuiven, afspelen).
                _ if self.tab == Tab::Studio && self.editor.sub == editor::StudioTab::Record && self.take_key(key, modifiers, now) => {}
                // Tijdens het opnemen: verkeerde pad gedrukt → vorige druk weg en even terugspoelen.
                Key::Backspace | Key::Z if self.tab == Tab::Studio && self.editor.rec.is_some() && (key == Key::Backspace || (modifiers.command && !modifiers.shift)) => self.rec_back(now),
                Key::Space if self.tab == Tab::Studio && self.editor.sub == editor::StudioTab::Drums => self.drums_space(now),
                Key::Escape if self.tab == Tab::Studio && self.editor.drums.run.is_some() => self.drums_stop(now),
                Key::Z if modifiers.command && self.tab == Tab::Studio && self.editor.rec.is_none() => {
                    if modifiers.shift {
                        self.studio_redo();
                    } else {
                        self.studio_undo();
                    }
                }
                Key::Y if modifiers.command && self.tab == Tab::Studio => self.studio_redo(),
                Key::S if modifiers.command && modifiers.shift && self.tab == Tab::Studio => self.save_as_version(),
                Key::S if modifiers.command && self.tab == Tab::Studio => self.confirm_saved(),
                Key::A if modifiers.command && self.tab == Tab::Studio => self.studio_select_all(),
                Key::Delete | Key::Backspace if self.tab == Tab::Studio => self.studio_undoable(|a| a.studio_clear_fx()),
                _ if self.player_key(key, modifiers) => {}
                Key::Escape if self.editor.rec.is_some() => self.stop_recording(now),
                // De rest hoort bij Spelen: ergens anders starten die toetsen niets.
                _ if self.tab != Tab::Play => {}
                Key::Space => self.game.toggle_pause(now),
                Key::Escape => self.game.stop(),
                Key::R if !modifiers.command => self.game.start(now),
                Key::ArrowRight if modifiers.command => self.next_song(1, false),
                Key::ArrowLeft if modifiers.command => self.next_song(-1, false),
                Key::F1 => self.game.set_mode(Mode::Song),
                Key::F2 => self.game.set_mode(Mode::Rhythm),
                Key::F3 => self.game.set_mode(Mode::Follow),
                Key::F4 => self.game.set_mode(Mode::Free),
                _ if self.cfg.keyboard_pads => {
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

    /// Meldingen zweven rechtsonder boven alles, in een rond vlak, en vervagen na een paar seconden.
    fn toast_overlay(&mut self, ctx: &egui::Context) {
        let Some((txt, kind, t0)) = self.toast.clone() else { return };
        // Op het Podium alleen meldingen over iets dat misging.
        if self.tab == Tab::Stage && kind != ToastKind::Bad {
            return;
        }
        let age = self.now() - t0;
        // Met een knop erin blijft hij langer staan.
        let stay = if self.undo.is_some() { 8.0 } else { 4.0 };
        if age >= stay {
            self.undo = None;
            return;
        }
        let a = ((stay - age) / 0.6).min(1.0) as f32;
        let mut undo = false;
        let (ic, col) = match kind {
            ToastKind::Info => (icon::INFO, theme::MUTED()),
            ToastKind::Good => (icon::CHECK, theme::GOOD),
            ToastKind::Bad => (icon::WARNING, theme::BAD),
        };
        let screen = ctx.content_rect();
        egui::Area::new(egui::Id::unique("padplay-toast"))
            .order(egui::Order::Foreground)
            .interactable(self.undo.is_some())
            .pivot(egui::Align2::RIGHT_BOTTOM)
            .fixed_pos(screen.right_bottom() - Vec2::new(24.0, 24.0 + if self.player_visible() { player::BAR_H } else { 0.0 }))
            .show(ctx, |ui| {
                ui.set_max_width(460.0);
                egui::Frame::new()
                    .fill(theme::RAISED().gamma_multiply(a))
                    .corner_radius(CornerRadius::same(14))
                    .inner_margin(Margin::symmetric(16, 11))
                    .shadow(egui::epaint::Shadow { offset: [0, 8], blur: 24, spread: 0, color: Color32::from_black_alpha((90.0 * a) as u8) })
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 10.0;
                            ui.label(RichText::new(ic).size(14.0).color(col.gamma_multiply(a)));
                            ui.add(egui::Label::new(RichText::new(txt).size(13.0).color(theme::TEXT().gamma_multiply(a))).wrap());
                            if self.undo.is_some() {
                                undo = ui.add(egui::Button::new(RichText::new(t!("Ongedaan maken", "Undo")).family(theme::semibold()).color(theme::ACCENT().gamma_multiply(a))).frame(false)).clicked();
                            }
                        });
                    });
            });
        if undo && let Some(u) = self.undo.take() {
            self.toast = None;
            self.run_undo(u);
        }
    }

    fn drop_overlay(&self, ctx: &egui::Context) {
        let hovering = ctx.input(|i| !i.raw.hovered_files.is_empty());
        if !hovering {
            return;
        }
        let rect = ctx.content_rect();
        let painter = ctx.layer_painter(egui::LayerId::new(egui::Order::Foreground, egui::Id::unique("padplay-drop-overlay")));
        let bg = theme::BG();
        painter.rect_filled(rect, 0.0, Color32::from_rgba_unmultiplied(bg.r(), bg.g(), bg.b(), 235));
        let inner = rect.shrink(28.0);
        painter.rect_stroke(inner, 22.0, Stroke::new(2.0, theme::ACCENT()), egui::StrokeKind::Inside);
        painter.text(inner.center() - Vec2::new(0.0, 28.0), egui::Align2::CENTER_CENTER, icon::ADD, egui::FontId::proportional(34.0), theme::ACCENT());
        painter.text(inner.center() + Vec2::new(0.0, 14.0), egui::Align2::CENTER_CENTER, t!("Laat los om toe te voegen", "Drop to add"), egui::FontId::new(20.0, theme::semibold()), theme::TEXT());
        painter.text(
            inner.center() + Vec2::new(0.0, 40.0),
            egui::Align2::CENTER_CENTER,
            t!("Liedje · map · .padplay-cover · Launchpad-project (ZIP of .als)", "Song · folder · .padplay-cover · Launchpad project (ZIP or .als)"),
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

/// Bestandsnaam zonder tekens die Windows niet toestaat.
pub fn safe_file_name(s: &str) -> String {
    let t: String = s.chars().map(|c| if r#"<>:"/\|?*"#.contains(c) || c.is_control() { '_' } else { c }).collect();
    let t = t.trim().trim_end_matches('.').to_string();
    if t.is_empty() { "padplay".into() } else { t }
}

/// "1 liedje", "12 liedjes".
fn songs(n: usize) -> String {
    crate::i18n::count(n, t!("liedje", "song"), t!("liedjes", "songs"))
}

/// Het antwoord van een taak op de achtergrond. Is de taak zelf onderuit gegaan, dan `lost`, zodat er
/// nooit eeuwig gewacht wordt.
fn answer<T>(rx: &Receiver<T>, lost: impl FnOnce() -> T) -> Option<T> {
    match rx.try_recv() {
        Ok(v) => Some(v),
        Err(crossbeam_channel::TryRecvError::Empty) => None,
        Err(crossbeam_channel::TryRecvError::Disconnected) => Some(lost()),
    }
}

/// Testpatroon voor "Test lampjes": regenboog die rondloopt, ook over de randknoppen.
fn test_pattern(f: &mut Frame, now: f64) {
    for i in 0..100 {
        let Some(p) = Pad::from_index(i) else { continue };
        let h = ((p.x as f64 + p.y as f64) / 18.0 - now * 0.5).rem_euclid(1.0) as f32;
        // Van boven naar beneden zwakker, zodat je ook ziet hoe zwak licht overkomt.
        f.set(p, Rgb::hsv(h, 1.0, (f32::from(p.y) / 8.0).min(1.0).powi(2)));
    }
}

impl eframe::App for App {
    fn raw_input_hook(&mut self, ctx: &egui::Context, raw: &mut egui::RawInput) {
        if let Some(r) = &mut self.remote {
            r.hook(ctx, raw, &self.device_frame);
        }
    }

    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.tick();
        // ~60 beelden per seconde voor de lichten.
        ctx.request_repaint_after(std::time::Duration::from_millis(15));
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.handle_dropped_files(&ctx);
        self.keyboard(&ctx);
        // Open/dicht van categorieën bewaren zodra er op een kop is geklikt.
        if let Some(folds) = theme::take_folds() {
            self.cfg.folds = folds;
            self.cfg.save();
        }
        // Eigen kleuren die met rechtsklik uit de rij zijn gehaald.
        let removed = editor::take_removed_recent();
        if !removed.is_empty() {
            self.cfg.recent_colors.retain(|c| !removed.contains(c));
            self.cfg.save();
        }
        // Grootte van de hele interface (laptop / groot scherm).
        let zoom = self.cfg.ui_scale.clamp(0.7, 1.6);
        if (ctx.zoom_factor() - zoom).abs() > 0.001 {
            ctx.set_zoom_factor(zoom);
        }
        // Podium: geen balken of kolommen, alleen de Launchpad.
        if self.tab == Tab::Stage {
            self.studio_frame = None;
            let now = self.now();
            self.studio_stop(now);
            egui::CentralPanel::default().frame(egui::Frame::new().fill(Color32::BLACK)).show(ui, |ui| self.stage_view(ui));
            self.video_window(&ctx);
            self.toast_overlay(&ctx);
            self.drop_overlay(&ctx);
            return;
        }
        self.update_bar(ui);
        // Alles ligt als losse, ronde panelen op het venster, met overal evenveel ruimte ertussen.
        let gap = theme::GAP as i8;
        let on_bg = |margin: Margin| egui::Frame::new().fill(theme::BG()).inner_margin(margin);
        // Navigatie links, over de volle hoogte.
        egui::Panel::left("rail").resizable(false).exact_size(shell::RAIL_W).show_separator_line(false).frame(on_bg(Margin::symmetric(gap, gap))).show(ui, |ui| self.rail(ui));
        // Afspeelbalk onderaan.
        if self.player_visible() {
            egui::Panel::bottom("player_bar")
                .resizable(false)
                .exact_size(player::BAR_H + theme::GAP)
                .show_separator_line(false)
                .frame(on_bg(Margin { left: 0, right: gap, top: 0, bottom: gap }))
                .show(ui, |ui| {
                    theme::panel_frame(Margin::symmetric(16, 0)).show(ui, |ui| {
                        ui.set_min_size(ui.available_size());
                        self.player_bar(ui);
                    });
                });
        }
        // Bovenbalk: waar je bent, afspelen, volume en de Launchpad.
        egui::Panel::top("topbar")
            .resizable(false)
            .exact_size(shell::TOP_H)
            .show_separator_line(false)
            .frame(on_bg(Margin { left: 4, right: gap + 4, top: 0, bottom: 0 }))
            .show(ui, |ui| self.topbar(ui));
        // Browser links (vloeiend in- en uitklappen); op een smal venster automatisch dicht.
        let narrow = ctx.content_rect().width() < 1000.0;
        let want = self.has_browser() && !self.cfg.browser_hidden && !narrow;
        // Breedte: zelf te verschuiven aan de rechterrand (onthouden); in- en uitklappen animeert.
        // Het werkvlak houdt altijd genoeg ruimte, zodat de Launchpad met zijn randknoppen in beeld blijft.
        let max_w = (ctx.content_rect().width() - shell::CENTER_MIN).clamp(shell::BROWSER_MIN, shell::BROWSER_MAX);
        let full_w = self.cfg.browser_w.clamp(shell::BROWSER_MIN, max_w);
        let open_t = ctx.animate_bool_with_time(egui::Id::unique("browser_open"), want, 0.16);
        let bw = full_w * open_t;
        if bw > 1.0 {
            let resp = egui::Panel::left("browser").resizable(false).exact_size(bw).show_separator_line(false).frame(on_bg(Margin { left: 0, right: gap, top: 0, bottom: gap })).show(ui, |ui| {
                // Vaste breedte: te brede inhoud wordt afgesneden in plaats van de kolom (en
                // daarmee het werkvlak) op te rekken.
                let r = ui.max_rect();
                ui.painter().rect_filled(r, CornerRadius::same(theme::PANEL_RADIUS), theme::PANEL());
                let mut inner = ui.new_child(egui::UiBuilder::new().max_rect(r.shrink2(Vec2::new(8.0, 10.0))).layout(egui::Layout::top_down(egui::Align::Min)).id_salt("browser_inner"));
                inner.set_clip_rect(r.shrink(2.0).intersect(ui.clip_rect()));
                if open_t > 0.6 {
                    self.browser(&mut inner);
                }
                ui.allocate_rect(r, egui::Sense::hover());
            });
            // Greep op de rand: slepen = breder of smaller, dubbelklik = standaardbreedte.
            if open_t >= 1.0 {
                let edge = resp.response.rect;
                let grip = egui::Rect::from_x_y_ranges(edge.right() - theme::GAP..=edge.right(), edge.shrink(theme::PANEL_RADIUS.into()).y_range());
                let g = ui.interact(grip, egui::Id::unique("browser_grip"), egui::Sense::click_and_drag());
                if g.hovered() || g.dragged() {
                    ctx.set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
                    ui.painter().line_segment([grip.center_top(), grip.center_bottom()], Stroke::new(2.0, theme::ACCENT()));
                }
                if g.dragged() {
                    self.cfg.browser_w = (full_w + g.drag_delta().x).clamp(shell::BROWSER_MIN, max_w);
                }
                if g.double_clicked() {
                    self.cfg.browser_w = shell::BROWSER_W;
                }
                g.on_hover_text(t!("Slepen om breder of smaller te maken · dubbelklik = standaard", "Drag to resize · double-click to reset"));
            }
        }
        egui::CentralPanel::default().frame(on_bg(Margin { left: 0, right: gap, top: 0, bottom: gap })).show(ui, |ui| {
            let r = ui.max_rect();
            ui.painter().rect_filled(r, CornerRadius::same(theme::PANEL_RADIUS), theme::PANEL());
            let mut inner = ui.new_child(egui::UiBuilder::new().max_rect(r.shrink2(Vec2::new(20.0, 16.0))).layout(egui::Layout::top_down(egui::Align::Min)).id_salt("work"));
            inner.set_clip_rect(r.shrink(2.0).intersect(ui.clip_rect()));
            let ui = &mut inner;
            if self.tab != Tab::Studio {
                self.studio_frame = None;
                let now = self.now();
                self.studio_stop(now);
            }
            match self.tab {
                Tab::Home => self.home_view(ui),
                Tab::Library => self.library_view(ui),
                Tab::Profiles => self.profiles_view(ui),
                Tab::Play => self.play_view(ui),
                // Wordt hierboven al getekend, zonder balken.
                Tab::Stage => {}
                Tab::Studio => self.editor_view(ui),
                Tab::Projects => self.projects_view(ui),
                Tab::Samples => self.samples_screen(ui),
                Tab::Looper => self.looper_view(ui),
                Tab::Settings => self.settings_view(ui),
            }
        });
        self.designer_window(&ctx);
        self.drawer_window(&ctx);
        self.video_window(&ctx);
        self.quick_window(&ctx);
        self.toast_overlay(&ctx);
        self.drag_overlay(&ctx);
        self.drop_overlay(&ctx);
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        let now = self.now();
        self.settle_recording(now);
        if let Some(s) = &self.game.song {
            self.versions.sync_active(&s.map);
            self.versions.save(&s.key);
        }
        self.samples_close();
        self.looper_close();
        self.cfg.save();
        self.library.save();
        self.scores.save();
        if let Some(a) = &self.game.audio {
            a.stop_all();
        }
        self.device.shutdown();
    }
}
