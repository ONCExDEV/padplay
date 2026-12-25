//! De Looper: live loopen met de Launchpad en je keyboard, en alles stapelen op een tijdlijn.
//!
//! Hier zit wat er elke frame gebeurt: noten en drukken verwerken, opnemen, het geluid klaarzetten en
//! bewaren. Het scherm staat in `looper_view` en `timeline`.

use super::deck::Facts;
use super::theme;
use super::timeline::TimelineState;
use super::{App, Tab};
use crate::audio::SongBuffer;
use crate::audio::engine::{EngineRemote, GROUP_KEYS, PlayOpts, SLOT_NONE};
use crate::audio::fx::BUS_PIANO;
use crate::audio::input::AudioInput;
use crate::audio::instruments::{self, NoteCache, Sound, SoundBank};
use crate::audio::rack::Launch;
use crate::device::{Frame, KeyEvent, MidiKeys, Pad, PadEvent, Rgb};
use crate::download::Extra;
use crate::mix::live::{Looper, Order};
use crate::mix::render::{Options, Renderer, Setup};
use crate::mix::{self, AudioClip, BAR, COLUMNS, Clip, Content, History, Note, Pattern, SLOTS, Session, Source, Tempo, Voice};
use crate::samples::{self, PadMode};
use crate::song::parts::Part;
use crossbeam_channel::{Receiver, bounded};
use eframe::egui::{self, Key, Modifiers};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum View {
    #[default]
    Loops,
    Timeline,
}

/// Wat de pads van de Launchpad doen.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Page {
    #[default]
    Loops,
    Notes,
    /// Kolom = live effect, hoger = sterker.
    Effects,
}

/// Een noot die je nu vasthoudt.
#[derive(Clone, Copy, Debug)]
struct Held {
    lane: usize,
    /// Tel waarop hij begon (als er een tempo loopt).
    beat: Option<f64>,
    key: u8,
    vel: u8,
}

/// Noten opnemen op de tijdlijn.
struct LineRec {
    lane: usize,
    from: f64,
    notes: Vec<Note>,
}

/// Een liedje dat op de tijdlijn komt zodra zijn gegevens er zijn.
pub struct Incoming {
    path: PathBuf,
    title: String,
    parts: Vec<Part>,
    /// Elk spoor op een eigen rij.
    apart: bool,
    /// Plek: (spoor, tel), of vanzelf.
    at: Option<(usize, f64)>,
    asked: bool,
}

impl Incoming {
    pub fn new(path: PathBuf, title: String, parts: &[Part], at: Option<(usize, f64)>) -> Self {
        Self { path, title, parts: parts.to_vec(), apart: false, at, asked: false }
    }

    fn waits_for_split(&self) -> bool {
        self.asked && !crate::song::parts::exists(&crate::util::file_key(&self.path))
    }
}

pub struct Row {
    pub id: String,
    pub name: String,
}

/// Opgenomen geluid van de line-in, de laatste minuten.
#[derive(Default)]
struct Tape {
    /// Moment van het eerste frame.
    start: Option<Instant>,
    data: Vec<f32>,
    rate: u32,
}

/// Zo heet een nieuwe sessie tot hij een liedje heeft, in elke taal.
const NEW: (&str, &str) = ("Nieuwe sessie", "New session");
const TAPE_SECS: usize = 400;

impl Tape {
    fn push(&mut self, at: Instant, rate: u32, stereo: &[f32]) {
        let expected = self.start.map(|s| s + Duration::from_secs_f64(self.data.len() as f64 / 2.0 / f64::from(self.rate.max(1))));
        // Een gat (apparaat weg, computer sliep): opnieuw beginnen.
        if self.rate != rate || expected.is_none_or(|e| at > e + Duration::from_millis(250)) {
            (self.start, self.rate) = (Some(at), rate);
            self.data.clear();
        }
        self.data.extend_from_slice(stereo);
        let max = TAPE_SECS * rate as usize * 2;
        if self.data.len() > max {
            let cut = rate as usize * 2 * 60;
            self.data.drain(..cut);
            self.start = self.start.map(|s| s + Duration::from_secs(60));
        }
    }

    /// Het stuk tussen twee momenten, op samplefrequentie `rate`; wat ontbreekt is stil.
    fn cut(&self, from: Instant, secs: f64, rate: u32) -> Vec<f32> {
        let frames = (secs * f64::from(self.rate.max(1))).round() as usize;
        let mut out = vec![0.0f32; frames * 2];
        if let Some(start) = self.start {
            let d = if from >= start { (from - start).as_secs_f64() } else { -(start - from).as_secs_f64() };
            let first = (d * f64::from(self.rate)).round() as i64;
            for (i, f) in out.as_chunks_mut::<2>().0.iter_mut().enumerate() {
                let k = first + i as i64;
                if k >= 0
                    && let Some(x) = self.data.get(k as usize * 2..k as usize * 2 + 2)
                {
                    f.copy_from_slice(x);
                }
            }
        }
        if self.rate == rate || self.rate == 0 { out } else { crate::audio::resample::resample_stereo(&out, self.rate, rate) }
    }
}

/// Pads van een sampleboard: geluid, sterkte, manier van spelen, afkapgroep en kleur.
type BoardSounds = HashMap<u8, (SongBuffer, f32, PadMode, u8, Rgb)>;

/// Sampleboard (nummer) met per noot de naam van de pad.
type BoardRows = (String, Vec<(u8, String)>);

#[derive(Default)]
pub struct LooperState {
    pub list: Option<Vec<Row>>,
    pub session: Session,
    settled: Session,
    pub history: History,
    pub browser_page: usize,
    pub view: View,
    pub page: Page,
    pub live: Looper,
    pub line: TimelineState,
    /// Gekozen spoor: daar komt je keyboard op binnen.
    pub lane: usize,
    pub octave: i32,
    pub click: bool,
    pub overdub: bool,
    pub renderer: Option<Renderer>,
    compiled: Option<(Session, u64, Options, bool)>,
    /// De tijd loopt.
    pub playing: bool,
    started: Option<Instant>,
    /// Tempo waarmee de speler nu loopt.
    running_bpm: f64,
    /// Tel waar de speler bij het begin van deze frame was.
    beat: f64,
    /// Begin van een vrije opname (je eerste noot).
    free_from: Option<Instant>,
    held: HashMap<(bool, u8, u8), Held>,
    /// Welke noot elke ingedrukte pad speelt: (kanaal, toets).
    pad_notes: HashMap<Pad, (u8, u8)>,
    /// Noten die vanzelf weer los moeten (voorbeluisteren).
    touched: Vec<(Instant, u8)>,
    pedal: [bool; 16],
    sustained: Vec<(bool, u8, u8)>,
    line_rec: Option<LineRec>,
    // geluid
    cache: NoteCache,
    prepared: Option<String>,
    board: Option<(String, Arc<BoardSounds>)>,
    board_job: Option<(String, Receiver<BoardSounds>)>,
    pub bank: Option<Arc<SoundBank>>,
    bank_job: Option<Receiver<Result<SoundBank, String>>>,
    bank_failed: bool,
    live_synth: Option<(String, i32)>,
    // keyboard
    pub keys: Option<MidiKeys>,
    voices: HashMap<u8, Voice>,
    midi_until: f64,
    midi_sent: HashMap<u8, Voice>,
    midi_channels: HashMap<(usize, u8), u8>,
    // line-in
    pub input: Option<AudioInput>,
    input_failed: bool,
    tape: Tape,
    audio_rec: Option<(Instant, f64, bool)>,
    pub incoming: Vec<Incoming>,
    /// Venster en wachtende mix van twee liedjes.
    pub blend: Option<super::blend::Blend>,
    pub mixing: Option<super::blend::Pending>,
    pub boards: Vec<(String, String)>,
    export: Option<Export>,
    pub naming: Option<(String, String, bool)>,
    pub lane_naming: Option<(usize, String, bool)>,
    pub sound_search: String,
    pub bpm_edit: Option<f32>,
    pub notes: Option<super::notes::NotesEdit>,
    pub pads: super::pad_view::PadState,
    /// Menu bij een aangeklikt liedje in de browser.
    pub song_menu: Option<(PathBuf, egui::Pos2)>,
    board_rows: std::cell::RefCell<Option<BoardRows>>,
}

struct Export {
    path: PathBuf,
    /// Zodra alles uitgerekend is.
    rx: Option<Receiver<Result<PathBuf, String>>>,
    progress: Arc<std::sync::atomic::AtomicU32>,
}

/// Toonladder voor de pads: zeven tonen per octaaf, elke rij drie tonen hoger. Zo klinkt alles goed.
fn scale_note(key: Option<crate::analysis::key::SongKey>, octave: i32, x: i32, y: i32) -> (u8, bool) {
    let k = key.unwrap_or(crate::analysis::key::SongKey { tonic: 0, minor: false });
    let steps = if k.minor { [0, 2, 3, 5, 7, 8, 10] } else { [0, 2, 4, 5, 7, 9, 11] };
    let d = x + y * 3;
    let n = 48 + i32::from(k.tonic) - if k.tonic > 6 { 12 } else { 0 } + octave * 12 + steps[(d % 7) as usize] + d / 7 * 12;
    (n.clamp(0, 127) as u8, d % 7 == 0)
}

/// Drumpads: blokken van 4×4, linksonder de kick.
fn drum_note(x: i32, y: i32) -> u8 {
    (36 + x % 4 + (y % 4) * 4 + 16 * (x / 4) + 32 * (y / 4)) as u8
}

impl LooperState {
    pub fn spf(&self, rate: u32) -> f64 {
        60.0 / self.session.bpm * f64::from(rate)
    }

    /// De noot onder een pad op de speelpagina.
    fn pad_key(&self, p: Pad) -> Option<(u8, bool)> {
        let sound = &self.session.lanes.get(self.lane)?.sound;
        let (x, y) = (i32::from(p.x) - 1, i32::from(p.y) - 1);
        if !p.is_grid() {
            return None;
        }
        Some(match sound {
            Sound::Board { .. } => (samples::pad_note(p), false),
            s if s.is_drum() => (drum_note(x, y), false),
            _ => scale_note(self.session.key, self.octave, x, y),
        })
    }

    pub fn lane_sound(&self) -> Sound {
        self.session.lanes.get(self.lane).map_or(Sound::Drums, |l| l.sound.clone())
    }

    pub fn recording(&self) -> bool {
        self.live.rec.is_some() || self.line_rec.is_some()
    }

    pub fn line_recording(&self) -> Option<(usize, f64)> {
        self.line_rec.as_ref().map(|r| (r.lane, r.from))
    }

    /// Liedje dat nog gesplitst moet worden voor het erbij kan.
    pub fn waiting_for(&self) -> Option<(PathBuf, String)> {
        let mixing = self.mixing.iter().flat_map(|m| m.songs.iter());
        self.incoming.iter().chain(mixing).find(|x| x.waits_for_split()).map(|x| (x.path.clone(), x.title.clone()))
    }

    /// Komt er nog een liedje bij?
    pub fn awaits(&self) -> bool {
        !self.incoming.is_empty() || self.mixing.is_some()
    }

    /// Namen van de pads van een sampleboard.
    pub fn board_names(&self, id: &str) -> Vec<(u8, String)> {
        let mut c = self.board_rows.borrow_mut();
        if c.as_ref().is_none_or(|x| x.0 != id) {
            *c = Some((id.to_string(), super::notes::board_rows(id)));
        }
        c.as_ref().map(|x| x.1.clone()).unwrap_or_default()
    }

    /// Waar de speler is binnen deze noten (tellen vanaf hun begin).
    pub fn notes_playhead(&self, t: super::notes::Target, c: &Clip) -> Option<f64> {
        if !self.playing {
            return None;
        }
        match t {
            super::notes::Target::Clip(_) => (self.line.cursor >= c.start && self.line.cursor < c.end()).then_some(self.line.cursor - c.start + c.offset),
            super::notes::Target::Slot(l, s) => self.live.lanes.get(l)?.playing.filter(|p| p.0 == s).map(|p| self.beat - p.1),
        }
    }

    pub fn exporting(&self) -> Option<f32> {
        self.export.as_ref().map(|e| f32::from_bits(e.progress.load(std::sync::atomic::Ordering::Relaxed)))
    }

    fn open(&mut self, s: Session) {
        self.settled = s.clone();
        self.session = s;
        self.history = History::default();
        self.live.reset();
        self.line = TimelineState::default();
        self.line.fit = self.session.length() > 0.0;
        self.lane = 0;
        self.compiled = None;
        self.incoming.clear();
        self.mixing = None;
        self.line_rec = None;
        self.audio_rec = None;
    }

    fn options(&self) -> Options {
        let line = self.view == View::Timeline;
        Options { arrangement: line, loops: !line, region: line && self.line.looping, click: self.click, stop_at_end: line && self.line_rec.is_none() }
    }
}

impl App {
    fn looper_setup(&self) -> Setup {
        Setup { rate: self.game.audio_rate(), bank: self.looper.bank.clone() }
    }

    pub(super) fn looper_beat_at(&self, t: Instant) -> Option<f64> {
        let a = self.game.audio.as_ref()?;
        if !self.looper.playing {
            return None;
        }
        // De speler start net: nog voor tel 0 is het gewoon 0.
        Some((a.remote().rack_at(t)? / (60.0 / self.looper.running_bpm.max(1.0) * f64::from(a.sample_rate))).max(0.0))
    }

    pub(super) fn looper_now(&self) -> Option<f64> {
        self.looper_beat_at(Instant::now())
    }

    // ---------- elke frame ----------

    pub(super) fn looper_tick(&mut self) {
        let here = self.tab == Tab::Looper;
        if let Some(k) = &self.looper.keys {
            k.set_enabled(here);
        }
        if !here {
            if self.looper.playing || !self.looper.held.is_empty() {
                self.looper_stop();
            }
            self.looper_settle(true);
            self.looper.input = None;
            self.looper.input_failed = false;
            self.looper_export_tick();
            return;
        }
        let ctx = self.ctx.clone();
        if self.looper.renderer.is_none() {
            let wake = ctx.clone();
            self.looper.renderer = Some(Renderer::new(self.deck.sources.clone(), move || wake.request_repaint()));
        }
        if self.looper.keys.is_none() {
            let wake = ctx.clone();
            self.looper.keys = Some(MidiKeys::start(Arc::new(move || wake.request_repaint())));
        }
        if self.looper.list.is_none() {
            self.looper_refresh();
        }
        if self.looper.session.id.is_empty() {
            let last = self.cfg.last_session.clone().and_then(|id| mix::load(&id)).or_else(|| mix::load(&self.looper.list.as_ref()?.first()?.id));
            let s = last.unwrap_or_else(|| self.looper_fresh());
            self.looper.open(s);
            self.looper_save();
        }
        self.looper_bank_tick();
        let mut errors = self.looper.renderer.as_mut().map(|r| r.poll()).unwrap_or_default();
        if let Some(e) = errors.pop() {
            self.toast_bad(tf!("Een stuk blijft stil: {e}", "One piece stays silent: {e}"));
        }
        self.looper_input_tick();
        for e in self.looper.keys.as_ref().map(|k| k.poll()).unwrap_or_default() {
            self.looper_key_event(e);
        }
        if let Some(now) = self.looper_now() {
            let s = &mut self.looper;
            s.beat = now;
            s.live.advance(&mut s.session, now);
            // De opname sluit zo: vast klaarzetten, dan loopt hij zonder gat door.
            let soon = 0.35 * s.session.bpm / 60.0;
            if s.live.rec.as_ref().is_some_and(|r| !r.audio && r.to.is_some_and(|t| now > t - soon && now < t)) {
                s.live.preview(&mut s.session, now);
            }
            if s.view == View::Timeline {
                s.line.cursor = now;
            }
        } else if self.looper.playing && self.looper.started.is_some_and(|t| t.elapsed() > Duration::from_millis(400)) && self.game.audio.is_some() {
            // Einde van de tijdlijn.
            self.looper_stop();
        }
        self.looper_audio_rec();
        self.looper_incoming();
        while self.looper.touched.first().is_some_and(|t| t.0.elapsed() > Duration::from_millis(350)) {
            let (_, key) = self.looper.touched.remove(0);
            self.looper_silence_note(true, 0, key);
        }
        self.looper_compile();
        self.looper_midi_out();
        self.looper_settle(false);
        self.looper_export_tick();
        self.looper_live_sound();
    }

    /// Nieuwe sessie; met een keyboard eraan is het derde spoor dat keyboard zelf.
    fn looper_fresh(&self) -> Session {
        let mut s = Session::fresh(t!(NEW.0, NEW.1));
        s.lanes[1].name = t!("Bas", "Bass").into();
        if self.looper.keys.as_ref().is_some_and(|k| k.can_play()) {
            s.lanes[2].name = "Keyboard".into();
            s.lanes[2].sound = Sound::Keyboard;
        }
        s
    }

    pub(super) fn looper_new(&mut self) {
        self.looper_settle(true);
        self.looper_stop();
        let s = self.looper_fresh();
        self.looper.open(s);
        self.looper_save();
    }

    pub(super) fn looper_open(&mut self, id: &str) {
        self.looper_settle(true);
        self.looper_stop();
        if let Some(s) = mix::load(id) {
            self.looper.open(s);
            self.cfg.last_session = Some(id.to_string());
        }
    }

    pub(super) fn looper_rename(&mut self, id: &str, name: &str) {
        if self.looper.session.id == id {
            self.looper.session.name = name.to_string();
            self.looper_settle(true);
        } else if let Some(mut s) = mix::load(id) {
            s.name = name.to_string();
            if let Err(e) = mix::save(&s) {
                self.toast_bad(tf!("Naam bewaren mislukt: {e:#}", "Couldn't save the name: {e:#}"));
            }
        }
        self.looper_refresh();
    }

    pub(super) fn looper_delete(&mut self, id: &str) {
        self.looper_settle(true);
        mix::trash(id);
        self.looper_refresh();
        if self.looper.session.id == id {
            self.looper_stop();
            let next = self.looper.list.iter().flatten().next().and_then(|r| mix::load(&r.id));
            let s = next.unwrap_or_else(|| self.looper_fresh());
            self.looper.open(s);
        }
    }

    pub(super) fn looper_refresh(&mut self) {
        self.looper.list = Some(mix::list().into_iter().map(|s| Row { id: s.id, name: s.name }).collect());
        self.looper.boards = samples::list().into_iter().map(|b| (b.id, b.name)).collect();
    }

    /// PadPlay gaat dicht: ook wat je net nog deed bewaren.
    pub(super) fn looper_close(&mut self) {
        self.looper_stop();
        self.looper_settle(true);
    }

    /// Na elke handeling: een stap terug bewaren en opslaan.
    fn looper_settle(&mut self, now: bool) {
        let quiet = !self.ctx.input(|i| i.pointer.any_down()) && !theme::typing(&self.ctx) && self.looper.live.rec.is_none() && !self.looper.line.dragging();
        let s = &mut self.looper;
        if (quiet || now) && !s.session.id.is_empty() && !s.session.same(&s.settled) {
            let old = std::mem::replace(&mut s.settled, s.session.clone());
            if old.id == s.session.id {
                s.history.push(old);
            }
            self.looper_save();
        }
    }

    fn looper_save(&mut self) {
        let s = &mut self.looper;
        s.session.modified = mix::now_secs();
        s.settled.modified = s.session.modified;
        if let Err(e) = mix::save(&s.session) {
            self.toast_bad(tf!("De sessie kan niet bewaard worden: {e:#}", "The session can't be saved: {e:#}"));
            return;
        }
        self.cfg.last_session = Some(self.looper.session.id.clone());
        self.looper_refresh();
    }

    pub(super) fn looper_undo(&mut self, redo: bool) {
        self.looper_settle(true);
        let s = &mut self.looper;
        if if redo { s.history.redo(&mut s.session) } else { s.history.undo(&mut s.session) } {
            s.settled = s.session.clone();
            s.lane = s.lane.min(s.session.lanes.len().saturating_sub(1));
            let alive: Vec<u32> = s.session.lanes.iter().flat_map(|l| &l.clips).map(|c| c.id).collect();
            s.line.sel.retain(|i| alive.contains(i));
            self.looper_save();
        }
    }

    /// Alles opnieuw klaarzetten na een andere geluidsuitgang of verplaatste liedjes.
    pub(super) fn looper_reload(&mut self) {
        self.looper.playing = false;
        self.looper.cache.clear();
        self.looper.prepared = None;
        self.looper.board = None;
        self.looper.live_synth = None;
        self.looper.compiled = None;
        if let Some(r) = &mut self.looper.renderer {
            r.clear();
        }
        self.looper.list = None;
        if !self.looper.session.id.is_empty()
            && let Some(s) = mix::load(&self.looper.session.id)
        {
            self.looper.open(s);
        }
    }

    pub(super) fn looper_restored(&mut self, id: &str) {
        mix::restore(id);
        self.looper_open(id);
        self.looper_refresh();
    }

    pub(super) fn looper_board_changed(&mut self) {
        let id = self.samples.board_id();
        if let Some(r) = &mut self.looper.renderer {
            r.forget_board(&id);
        }
        self.looper.board = None;
        self.looper.board_rows.take();
        self.looper.list = None;
    }

    /// Het open sampleboard als nieuw spoor.
    pub(super) fn samples_to_looper(&mut self) {
        let (id, name) = (self.samples.board_id(), self.samples.board_name());
        self.tab = Tab::Looper;
        self.looper.keys.get_or_insert_with(|| MidiKeys::start(Arc::new(|| {})));
        if self.looper.list.is_none() || self.looper.session.id.is_empty() {
            self.looper_refresh();
            let last = self.cfg.last_session.clone().and_then(|id| mix::load(&id));
            let s = last.unwrap_or_else(|| self.looper_fresh());
            self.looper.open(s);
        }
        let s = &mut self.looper;
        let sound = Sound::Board { id, name: name.clone() };
        let lane = match s.session.lanes.iter().position(|l| l.sound == sound) {
            Some(i) => i,
            None => match s.session.lanes.iter().position(|l| l.empty() && l.sound == Sound::Drums) {
                Some(i) => {
                    s.session.lanes[i].sound = sound;
                    s.session.lanes[i].name = name.clone();
                    i
                }
                None if s.session.lanes.len() < mix::MAX_LANES => s.session.add_lane(name.clone(), sound),
                None => return self.toast_info(t!("Er kunnen niet meer sporen bij", "No more tracks can be added")),
            },
        };
        s.lane = lane;
        s.page = Page::Notes;
        self.toast_good(tf!("'{name}' staat in de Looper. Je pads spelen het bord.", "'{name}' is in the Looper. Your pads play the board."));
    }

    // ---------- geluid klaarzetten ----------

    fn looper_bank_tick(&mut self) {
        if let Some(rx) = &self.looper.bank_job
            && let Some(r) = super::answer(rx, || Err(t!("onverwacht gestopt", "stopped unexpectedly").into()))
        {
            self.looper.bank_job = None;
            match r {
                Ok(b) => {
                    self.looper.bank = Some(Arc::new(b));
                    self.looper.compiled = None;
                    self.looper.live_synth = None;
                }
                Err(e) => {
                    self.looper.bank_failed = true;
                    self.toast_bad(tf!("Instrumenten openen lukte niet: {e}", "Couldn't open the instruments: {e}"));
                }
            }
        }
        if self.looper.bank.is_none() && self.looper.bank_job.is_none() && !self.looper.bank_failed && Extra::Instruments.ready() {
            let (tx, rx) = bounded(1);
            let ctx = self.ctx.clone();
            std::thread::spawn(move || {
                let _ = tx.send(SoundBank::load(&Extra::Instruments.file(0)).map_err(|e| format!("{e:#}")));
                ctx.request_repaint();
            });
            self.looper.bank_job = Some(rx);
        }
    }

    /// De partituur opnieuw naar de geluidskaart als er iets veranderd is.
    fn looper_compile(&mut self) {
        let setup = self.looper_setup();
        let o = self.looper.options();
        let s = &mut self.looper;
        let Some(r) = &mut s.renderer else { return };
        // Tijdens het slepen aan het tempo niet alles steeds opnieuw uitrekenen.
        let fresh = s.compiled.as_ref().is_some_and(|(x, g, opt, bank)| *g == r.generation && *opt == o && *bank == setup.bank.is_some() && *x == s.session);
        if fresh {
            return;
        }
        let Some(a) = &self.game.audio else { return };
        let score = r.compile(&s.session, &setup, &o);
        a.rack_score(Arc::new(score));
        s.compiled = Some((s.session.clone(), r.generation, o, setup.bank.is_some()));
        // Ander tempo terwijl het speelt: op dezelfde tel verder.
        if s.playing && s.running_bpm != s.session.bpm {
            let old = 60.0 / s.running_bpm * f64::from(setup.rate);
            let new = 60.0 / s.session.bpm * f64::from(setup.rate);
            if let Some(at) = a.remote().rack_at(Instant::now()) {
                s.running_bpm = s.session.bpm;
                a.rack_play((at.max(0.0) / old * new) as u64);
                for (i, l) in s.live.lanes.iter().enumerate() {
                    if let Some((slot, origin)) = l.playing {
                        a.rack_launch(i, 0, Some(Launch { slot: slot as u8, origin: (origin * new).round() as u64 }));
                    }
                }
                s.midi_until = 0.0;
            }
        }
    }

    /// Het geluid van het gekozen spoor klaarzetten om live te spelen.
    fn looper_live_sound(&mut self) {
        let rate = self.game.audio_rate();
        let sound = self.looper.lane_sound();
        let Some(a) = &self.game.audio else { return };
        let s = &mut self.looper;
        if let Some(l) = s.session.lanes.get(s.lane) {
            let tag = format!("{}{:?}", sound.key(), l.fx);
            if s.prepared.as_ref() != Some(&tag) {
                a.set_fx(BUS_PIANO, l.fx);
                s.cache.prepare(&sound, rate);
                s.prepared = Some(tag);
            }
        }
        match &sound {
            Sound::Font { bank, patch, .. } => {
                let tag = sound.key();
                if s.live_synth.as_ref().is_none_or(|x| x.0 != tag)
                    && let Some(mut syn) = s.bank.as_ref().and_then(|b| b.live_synth(rate))
                {
                    let ch = instruments::choose(&mut syn, *bank, *patch);
                    a.set_live_synth(Some(Box::new(syn)));
                    s.live_synth = Some((tag, ch));
                }
            }
            Sound::Board { id, .. } => {
                if let Some((job, rx)) = &s.board_job
                    && let Ok(b) = rx.try_recv()
                {
                    s.board = Some((job.clone(), Arc::new(b)));
                    s.board_job = None;
                }
                if s.board.as_ref().is_none_or(|b| b.0 != *id) && s.board_job.as_ref().is_none_or(|j| j.0 != *id) {
                    let (tx, rx) = bounded(1);
                    let (cache, id2, ctx) = (self.deck.sources.clone(), id.clone(), self.ctx.clone());
                    std::thread::spawn(move || {
                        let b = samples::load(&id2).unwrap_or_default();
                        let map = b.pads.iter().filter_map(|p| Some((samples::pad_note(p.pad), (samples::render_pad(p, &cache, rate).ok()?, p.gain, p.mode, p.choke, p.color)))).collect();
                        let _ = tx.send(map);
                        ctx.request_repaint();
                    });
                    s.board_job = Some((id.clone(), rx));
                }
            }
            _ => {}
        }
    }

    // ---------- afspelen ----------

    fn looper_orders(&mut self, orders: Vec<Order>) {
        if orders.is_empty() {
            return;
        }
        self.looper_compile();
        let Some(a) = &self.game.audio else { return };
        let f = self.looper.spf(a.sample_rate);
        let fr = |b: f64| (b.max(0.0) * f).round() as u64;
        if orders.iter().any(|o| matches!(o, Order::Start(_))) && !self.looper.playing {
            a.rack_clear();
        }
        for o in orders {
            match o {
                Order::Launch { lane, at, slot } => a.rack_launch(lane, fr(at), slot.map(|(s, from)| Launch { slot: s as u8, origin: fr(from) })),
                Order::Start(at) => {
                    a.rack_play(fr(at));
                    self.looper.playing = true;
                    self.looper.started = Some(Instant::now());
                    self.looper.running_bpm = self.looper.session.bpm;
                    self.looper.midi_until = at;
                }
                Order::Stop => {
                    a.rack_stop();
                    self.looper.playing = false;
                }
            }
        }
    }

    pub(super) fn looper_play(&mut self) {
        if self.looper.playing {
            return self.looper_stop();
        }
        if self.looper.live.rec.as_ref().is_some_and(|r| r.free) {
            self.looper.live.rec = None;
            self.looper.free_from = None;
            return;
        }
        let orders = match self.looper.view {
            View::Loops => {
                let s = &mut self.looper;
                s.live.start(&s.session)
            }
            View::Timeline => {
                let s = &self.looper;
                let end = s.session.length();
                let from = match s.session.region.filter(|_| s.line.looping) {
                    Some((a, b)) if s.line.cursor < a || s.line.cursor >= b => a,
                    _ if s.line.cursor >= end && s.line_rec.is_none() => 0.0,
                    _ => s.line.cursor,
                };
                if end <= 0.0 && s.line_rec.is_none() {
                    self.toast_info(t!("De tijdlijn is nog leeg", "The timeline is still empty"));
                    return;
                }
                vec![Order::Start(from)]
            }
        };
        self.looper_orders(orders);
    }

    pub(super) fn looper_stop(&mut self) {
        let now = self.looper_now();
        if self.looper.line_rec.is_some() {
            self.looper_finish_line(now);
        }
        if self.looper.live.logging() {
            self.looper_log(now);
        }
        let all: Vec<(bool, u8, u8)> = self.looper.held.keys().copied().collect();
        for (pad, ch, key) in all {
            self.looper_silence_note(pad, ch, key);
        }
        self.looper.held.clear();
        self.looper.sustained.clear();
        self.looper.pedal = [false; 16];
        self.looper.free_from = None;
        self.looper.audio_rec = None;
        let orders = self.looper.live.stop(now.unwrap_or(0.0));
        self.looper_orders(orders);
        if let Some(a) = &self.game.audio {
            a.live_off();
        }
        if let Some(k) = &self.looper.keys {
            k.silence();
        }
    }

    pub(super) fn looper_seek(&mut self, beat: f64) {
        self.looper.line.cursor = beat.max(0.0);
        if self.looper.playing
            && let Some(a) = &self.game.audio
        {
            a.rack_play((beat.max(0.0) * self.looper.spf(a.sample_rate)) as u64);
            self.looper.midi_until = beat;
            if let Some(k) = &self.looper.keys {
                k.silence();
            }
        }
    }

    /// Een loopvakje, met de Launchpad of de muis. `at` = het moment van drukken.
    pub(super) fn looper_press_slot(&mut self, lane: usize, slot: usize, at: Instant) {
        if lane >= self.looper.session.lanes.len() {
            return;
        }
        self.looper.lane = lane;
        let audio = self.looper.session.lanes[lane].sound == Sound::Input;
        if audio && self.looper.session.lanes[lane].slot(slot).is_none() && self.looper.input.is_none() {
            self.looper_open_input();
            if self.looper.input.is_none() {
                return;
            }
        }
        if let Some(r) = self.looper.live.rec.as_ref().filter(|r| r.free) {
            let same = (r.lane, r.slot) == (lane, slot);
            let secs = self.looper.free_from.map_or(0.0, |t| at.saturating_duration_since(t).as_secs_f64());
            let audio_at = self.looper.free_from.filter(|_| r.audio);
            let s = &mut self.looper;
            let orders = s.live.close_free(&mut s.session, secs);
            s.free_from = None;
            if let (Some(from), false) = (audio_at, orders.is_empty()) {
                self.looper_store_audio(lane, slot, from);
            }
            self.looper_orders(orders);
            if same {
                return;
            }
        }
        let now = self.looper_beat_at(at);
        let s = &mut self.looper;
        let orders = s.live.press(&s.session, lane, slot, now, s.click, audio);
        if s.live.rec.as_ref().is_some_and(|r| r.free && r.audio) {
            s.free_from = Some(at);
        }
        self.looper_orders(orders);
    }

    pub(super) fn looper_clear_slot(&mut self, lane: usize, slot: usize) {
        let now = self.looper_now();
        let s = &mut self.looper;
        let orders = s.live.clear(&mut s.session, lane, slot, now);
        self.looper_orders(orders);
    }

    /// Een spoor stil op de volgende maat.
    pub(super) fn looper_stop_lane(&mut self, lane: usize) {
        let Some(now) = self.looper_now() else { return };
        let on = self.looper.live.lanes.get(lane).and_then(|l| l.next.map_or(l.playing, |n| n.1));
        if let Some((slot, _)) = on {
            let s = &mut self.looper;
            let orders = s.live.press(&s.session, lane, slot, Some(now), false, false);
            self.looper_orders(orders);
        }
    }

    /// Een hele rij tegelijk.
    pub(super) fn looper_scene(&mut self, slot: usize) {
        let at = Instant::now();
        let running = self.looper.playing;
        for lane in 0..self.looper.session.lanes.len().min(COLUMNS) {
            if self.looper.session.lanes[lane].slot(slot).is_some() {
                let on = self.looper.live.lanes.get(lane).and_then(|l| l.next.map_or(l.playing, |n| n.1)).map(|x| x.0);
                if on != Some(slot) || !running {
                    let keep = self.looper.lane;
                    self.looper_press_slot(lane, slot, at);
                    self.looper.lane = keep;
                }
            } else if running {
                self.looper_stop_lane(lane);
            }
        }
    }

    /// Wat je speelt als clips op de tijdlijn zetten: aan, en bij de tweede keer klaar.
    pub(super) fn looper_log(&mut self, now: Option<f64>) {
        let s = &mut self.looper;
        if s.live.logging() {
            let place = (s.session.length() / BAR).ceil() * BAR;
            let n = s.live.log_stop(&mut s.session, now.unwrap_or(0.0), place);
            if n > 0 {
                self.toast_good(if place > 0.0 {
                    t!("Je opname staat achteraan op de tijdlijn", "Your recording is at the end of the timeline")
                } else {
                    t!("Je opname staat op de tijdlijn", "Your recording is on the timeline")
                });
            }
        } else {
            s.live.log_start(&s.session, now.unwrap_or(0.0));
            if now.is_none() {
                self.looper_play();
            }
        }
    }

    /// Noten opnemen op de tijdlijn.
    pub(super) fn looper_record_line(&mut self) {
        if self.looper.line_rec.is_some() {
            return self.looper_stop();
        }
        if self.looper.session.lanes.get(self.looper.lane).is_none_or(|l| l.sound == Sound::Input) {
            self.toast_info(t!("Kies eerst een spoor met een instrument", "Choose a track with an instrument first"));
            return;
        }
        let from = self.looper_now().unwrap_or(self.looper.line.cursor);
        self.looper.line_rec = Some(LineRec { lane: self.looper.lane, from, notes: Vec::new() });
        if !self.looper.playing {
            self.looper_play();
        }
    }

    fn looper_finish_line(&mut self, now: Option<f64>) {
        let Some(r) = self.looper.line_rec.take() else { return };
        let held: Vec<Note> = self
            .looper
            .held
            .iter()
            .filter(|(_, h)| h.lane == r.lane)
            .filter_map(|((_, ch, _), h)| Some(Note { at: h.beat?, len: (now? - h.beat?).max(0.05), key: h.key, vel: h.vel, ch: *ch }))
            .collect();
        let mut notes: Vec<Note> = r.notes.into_iter().chain(held).filter(|n| n.at >= r.from - 0.3).collect();
        let Some(last) = notes.iter().map(|n| n.at + n.len).max_by(f64::total_cmp) else { return };
        let start = (notes.iter().map(|n| n.at).fold(f64::MAX, f64::min) / BAR + 0.02).floor().max(0.0) * BAR;
        let len = ((last - start) / BAR).ceil().max(1.0) * BAR;
        for n in &mut notes {
            n.at = (n.at - start).max(0.0);
        }
        notes.sort_by(|a, b| a.at.total_cmp(&b.at));
        let voices = self.looper.voices.values().copied().collect();
        let name = self.looper.session.lanes[r.lane].name.clone();
        let id = self.looper.session.place(r.lane, Clip::new(name, start, len, Content::Notes(Pattern { period: len, notes, voices })));
        self.looper.line.sel = vec![id];
    }

    // ---------- noten ----------

    fn looper_key_event(&mut self, e: KeyEvent) {
        let ch = e.channel();
        if let Some((key, vel)) = e.note_on() {
            self.looper_note(false, ch, key, vel, e.at);
        } else if let Some(key) = e.note_off() {
            if self.looper.pedal[ch as usize] {
                self.looper.sustained.push((false, ch, key));
            } else {
                self.looper_note_off(false, ch, key, e.at);
            }
        } else if let Some(down) = e.pedal() {
            self.looper.pedal[ch as usize] = down;
            if !down {
                let (up, rest): (Vec<_>, Vec<_>) = std::mem::take(&mut self.looper.sustained).into_iter().partition(|s| s.1 == ch);
                self.looper.sustained = rest;
                for (pad, ch, key) in up {
                    self.looper_note_off(pad, ch, key, e.at);
                }
            }
        } else {
            // Met welke klank je keyboard speelt, om het later zo terug te spelen.
            let v = self.looper.voices.entry(ch).or_insert(Voice { ch, msb: 0, lsb: 0, program: 0 });
            match (e.msg[0] & 0xF0, e.msg[1]) {
                (0xB0, 0) => v.msb = e.msg[2],
                (0xB0, 32) => v.lsb = e.msg[2],
                (0xC0, p) => v.program = p,
                _ => {}
            }
        }
    }

    /// Tijd van een noot voor de opname: tellen, of seconden bij een vrije eerste loop.
    fn looper_time(&mut self, at: Instant) -> Option<f64> {
        if self.looper.live.rec.as_ref().is_some_and(|r| r.free) {
            let from = *self.looper.free_from.get_or_insert(at);
            return Some(at.saturating_duration_since(from).as_secs_f64());
        }
        self.looper_beat_at(at)
    }

    fn looper_note(&mut self, pad: bool, ch: u8, key: u8, vel: u8, at: Instant) {
        // Dezelfde toets nog ingedrukt (pedaal): eerst los.
        if self.looper.held.contains_key(&(pad, ch, key)) {
            self.looper.sustained.retain(|s| *s != (pad, ch, key));
            self.looper_note_off(pad, ch, key, at);
        }
        let lane = self.looper.lane;
        let beat = self.looper_time(at);
        if let Some(b) = beat {
            if self.looper.live.rec.as_ref().is_some_and(|r| r.lane == lane) {
                let v = self.looper.voices.values().copied().collect();
                self.looper.live.voices(v);
            }
            self.looper.live.note_on(lane, b, key, vel, ch);
        }
        self.looper.held.insert((pad, ch, key), Held { lane, beat, key, vel });
        self.looper_sound_note(pad, ch, key, vel);
    }

    fn looper_note_off(&mut self, pad: bool, ch: u8, key: u8, at: Instant) {
        let Some(h) = self.looper.held.remove(&(pad, ch, key)) else { return };
        let beat = self.looper_time(at);
        if let (Some(from), Some(to)) = (h.beat, beat) {
            let recorded = self.looper.live.rec.as_ref().is_some_and(|r| r.lane == h.lane);
            self.looper.live.note_off(h.lane, to, key, ch);
            let s = &mut self.looper;
            if let Some(r) = s.line_rec.as_mut().filter(|r| r.lane == h.lane) {
                r.notes.push(Note { at: from, len: (to - from).max(0.05), key, vel: h.vel, ch });
            } else if s.overdub && !recorded && s.view == View::Loops {
                s.live.overdub(&mut s.session, h.lane, from, to - from, key, h.vel, ch);
            }
        }
        self.looper_silence_note(pad, ch, key);
    }

    /// Laten horen wat je speelt, met de klank van het spoor.
    fn looper_sound_note(&mut self, pad: bool, ch: u8, key: u8, vel: u8) {
        let sound = self.looper.lane_sound();
        let rate = self.game.audio_rate();
        let Some(a) = &self.game.audio else { return };
        let gain = self.looper.session.lanes.get(self.looper.lane).map_or(1.0, |l| l.gain);
        let o = |buf: &SongBuffer, gain: f32| PlayOpts {
            slot: SLOT_NONE,
            start: 0,
            end: buf.len() / 2,
            gain,
            choke: Some(GROUP_KEYS + (key & 0x7F)),
            group: GROUP_KEYS + (key & 0x7F),
            looped: false,
            main: false,
            bus: BUS_PIANO,
            join: 0,
            lock: None,
            sync: None,
        };
        match &sound {
            Sound::Synth(_) | Sound::Drums => {
                if let Some(b) = self.looper.cache.get(&sound, rate, key) {
                    let o = o(&b, gain * instruments::velocity_gain(vel));
                    a.play_buffer(b, o);
                }
            }
            Sound::Font { .. } => {
                if let Some((_, c)) = &self.looper.live_synth {
                    a.midi([0x90 | *c as u8, key, (f32::from(vel) * gain.min(1.0)).max(1.0) as u8]);
                }
            }
            Sound::Board { .. } => {
                let Some((_, map)) = &self.looper.board else { return };
                let Some((b, g, _, choke, _)) = map.get(&key) else { return };
                if *choke > 0 {
                    for (k, _) in map.iter().filter(|(k, x)| x.3 == *choke && **k != key) {
                        a.release(GROUP_KEYS + k, 0.01);
                    }
                }
                let o = o(b, gain * g * instruments::velocity_gain(vel));
                a.play_buffer(b.clone(), o);
            }
            // Zelf klinkt het keyboard al; alleen de pads moeten er nog naartoe.
            Sound::Keyboard if pad => {
                if let Some(k) = &self.looper.keys {
                    k.send_at(Instant::now(), [0x90 | ch, key, vel]);
                }
            }
            Sound::Keyboard | Sound::Input => {}
        }
    }

    /// Een toets kort laten klinken, zonder op te nemen.
    pub(super) fn looper_touch(&mut self, key: u8) {
        self.looper_sound_note(true, 0, key, 100);
        self.looper.touched.push((Instant::now(), key));
        self.ctx.request_repaint_after(Duration::from_millis(360));
    }

    fn looper_silence_note(&mut self, pad: bool, ch: u8, key: u8) {
        let sound = self.looper.lane_sound();
        let Some(a) = &self.game.audio else { return };
        match &sound {
            Sound::Synth(_) => a.release(GROUP_KEYS + (key & 0x7F), instruments::release_time(&sound)),
            Sound::Font { .. } => {
                if let Some((_, c)) = &self.looper.live_synth {
                    a.midi([0x80 | *c as u8, key, 0]);
                }
            }
            Sound::Board { .. } => {
                if self.looper.board.as_ref().and_then(|b| b.1.get(&key)).is_some_and(|x| x.2 != PadMode::Once) {
                    a.release(GROUP_KEYS + (key & 0x7F), 0.06);
                }
            }
            Sound::Keyboard if pad => {
                if let Some(k) = &self.looper.keys {
                    k.send_at(Instant::now(), [0x80 | ch, key, 0]);
                }
            }
            _ => {}
        }
    }

    // ---------- het keyboard laten meespelen ----------

    /// Noten van sporen die het keyboard zelf speelt, een fractie vooruit ingepland.
    fn looper_midi_out(&mut self) {
        let Some(now) = self.looper_now() else { return };
        if !self.looper.session.lanes.iter().any(|l| l.sound == Sound::Keyboard) {
            return;
        }
        let bps = self.looper.running_bpm / 60.0;
        let ahead = now + 0.15 * bps;
        // Gesprongen (herhaald stuk, andere plek): opnieuw vanaf hier.
        if self.looper.midi_until > ahead + 0.5 || self.looper.midi_until < now - bps {
            self.looper.midi_until = now;
        }
        let (from, to) = (self.looper.midi_until, ahead);
        if to <= from {
            return;
        }
        let t0 = Instant::now();
        let when = |b: f64| t0 + Duration::from_secs_f64(((b - now) / bps).max(0.0));
        let s = &mut self.looper;
        let mut out: Vec<(usize, Note, f64, f64, Vec<Voice>)> = Vec::new();
        for (i, l) in s.session.lanes.iter().enumerate().filter(|(_, l)| l.sound == Sound::Keyboard) {
            if !s.session.audible(i) {
                continue;
            }
            let mut add = |c: &Clip, start: f64, end: f64| {
                let Some(p) = c.notes().filter(|p| p.period > 0.0) else { return };
                for n in &p.notes {
                    // Eerste herhaling die op of na `from` valt.
                    let base = start - c.offset + n.at;
                    let mut b = base + ((from.max(start) - base) / p.period).ceil() * p.period;
                    while b < to && b < end {
                        let key = (f32::from(n.key) + if n.ch == 9 { 0.0 } else { c.pitch }).clamp(0.0, 127.0) as u8;
                        let vel = (f32::from(n.vel) * (c.gain * l.gain).min(1.0)).clamp(1.0, 127.0) as u8;
                        out.push((i, Note { key, vel, ..*n }, b, (b + n.len).min(end), p.voices.clone()));
                        b += p.period;
                    }
                }
            };
            if s.view == View::Timeline {
                l.clips.iter().filter(|c| c.end() > from && c.start < to).for_each(|c| add(c, c.start, c.end()));
            } else if let Some(st) = s.live.lanes.get(i) {
                let until = st.next.map_or(f64::MAX, |n| n.0);
                if let Some((c, o)) = st.playing.and_then(|(k, o)| Some((l.slot(k)?, o))) {
                    add(c, o, until);
                }
                if let Some((c, o)) = st.next.and_then(|n| n.1).and_then(|(k, o)| Some((l.slot(k)?, o))) {
                    add(c, o.max(until.min(o)), f64::MAX);
                }
            }
        }
        s.midi_until = to;
        let Some(keys) = &s.keys else { return };
        for (lane, n, b, end, voices) in out {
            // Elk spoor een eigen kanaal, zodat klanken niet door elkaar lopen; drums blijven op 10.
            let ch = if n.ch == 9 {
                9
            } else {
                let next = (0..16u8).filter(|c| *c != 9).find(|c| !s.midi_channels.values().any(|v| v == c)).unwrap_or(0);
                *s.midi_channels.entry((lane, n.ch)).or_insert(next)
            };
            if let Some(v) = voices.iter().find(|v| v.ch == n.ch)
                && s.midi_sent.get(&ch) != Some(v)
            {
                for m in [[0xB0 | ch, 0, v.msb], [0xB0 | ch, 32, v.lsb], [0xC0 | ch, v.program, 0]] {
                    keys.send_at(t0, m);
                }
                s.midi_sent.insert(ch, *v);
            }
            keys.send_at(when(b), [0x90 | ch, n.key, n.vel]);
            keys.send_at(when(end - 0.01), [0x80 | ch, n.key, 0]);
        }
    }

    // ---------- line-in ----------

    pub(super) fn looper_open_input(&mut self) {
        match AudioInput::start(self.cfg.input_device.as_deref()) {
            Ok(i) => {
                self.looper.input = Some(i);
                self.looper.input_failed = false;
            }
            Err(e) => {
                self.looper.input_failed = true;
                self.toast_bad(tf!("Opnemen lukt niet: {e:#}", "Couldn't record: {e:#}"));
            }
        }
    }

    fn looper_input_tick(&mut self) {
        // De microfoon staat alleen open als een opnamespoor gekozen is.
        let want = self.looper.lane_sound() == Sound::Input || self.looper.live.rec.as_ref().is_some_and(|r| r.audio);
        if !want {
            self.looper.input = None;
            self.looper.input_failed = false;
            return;
        }
        if self.looper.input.is_none() && !self.looper.input_failed {
            self.looper_open_input();
        }
        let s = &mut self.looper;
        if let Some(i) = &s.input {
            for c in i.poll() {
                s.tape.push(c.at, i.rate, &c.stereo);
            }
        }
    }

    /// Een opname van de line-in afronden: vlak voor het einde alvast, en erna compleet.
    fn looper_audio_rec(&mut self) {
        let Some(r) = self.looper.live.rec.clone().filter(|r| r.audio && !r.free) else { return };
        let (Some(from), Some(now)) = (r.from, self.looper_now()) else { return };
        let bps = self.looper.running_bpm / 60.0;
        if now >= from && self.looper.audio_rec.is_none() {
            // Onthouden wanneer tel `from` te horen was.
            self.looper.audio_rec = Some((Instant::now() - Duration::from_secs_f64((now - from) / bps), from, false));
        }
        let (Some(to), Some((at, _, early))) = (r.to, self.looper.audio_rec) else { return };
        if now >= to - 0.15 * bps && !early {
            self.looper.audio_rec = Some((at, from, true));
            self.looper_audio_clip(r.lane, r.slot, at, to - from, false);
        }
        if now >= to + 0.12 * bps {
            self.looper_audio_clip(r.lane, r.slot, at, to - from, true);
            self.looper.audio_rec = None;
        }
    }

    /// Vrij opgenomen geluid in het vakje zetten (het tempo staat dan al vast).
    fn looper_store_audio(&mut self, lane: usize, slot: usize, from: Instant) {
        let beats = {
            let s = &self.looper;
            let secs = from.elapsed().as_secs_f64();
            ((secs * s.session.bpm / 60.0) / BAR).round().max(1.0) * BAR
        };
        self.looper_audio_clip(lane, slot, from, beats, true);
    }

    fn looper_audio_clip(&mut self, lane: usize, slot: usize, from: Instant, beats: f64, done: bool) {
        let rate = self.game.audio_rate();
        let s = &mut self.looper;
        let secs = beats * 60.0 / s.session.bpm;
        let mut data = s.tape.cut(from, secs, rate);
        // De naad van de loop zonder tik.
        let n = data.len() / 2;
        let edge = (rate as usize / 300).min(n / 2);
        for i in 0..edge {
            let g = i as f32 / edge as f32;
            for c in 0..2 {
                data[i * 2 + c] *= g;
                data[(n - 1 - i) * 2 + c] *= g;
            }
        }
        let path = mix::takes_dir().join(format!("{}{}.wav", mix::new_id(), if done { "" } else { "-voor" }));
        let source = Source::File { path: path.clone() };
        let buf = SongBuffer::new(data);
        self.deck.sources.put(&source, rate, buf.clone());
        let audio = AudioClip { source, tempo: Tempo::Fixed { bpm: s.session.bpm, anchor: 0.0 }, cut: Some((0.0, beats)) };
        let clip = Clip::new(tf!("Opname {}", "Recording {}", slot + 1), 0.0, beats, Content::Audio(audio));
        if done {
            std::thread::spawn(move || {
                let _ = std::fs::create_dir_all(mix::takes_dir());
                let _ = crate::audio::engine::write_wav(&path, rate, &buf);
            });
            if s.live.rec.is_some() {
                s.live.audio_done(&mut s.session, clip);
            } else {
                s.session.set_slot(lane, slot, Some(clip));
            }
        } else {
            s.session.set_slot(lane, slot, Some(clip));
        }
    }

    // ---------- liedjes erbij ----------

    /// Een liedje (of sporen ervan) op de tijdlijn. Is het nog niet gesplitst en is dat nodig, dan
    /// gebeurt dat eerst.
    pub(super) fn looper_add_song(&mut self, path: &Path, title: &str, parts: &[Part], apart: bool, at: Option<(usize, f64)>) {
        self.looper.incoming.push(Incoming { path: path.to_path_buf(), title: title.to_string(), parts: parts.to_vec(), apart, at, asked: false });
        self.looper.view = View::Timeline;
    }

    pub(super) fn looper_add_files(&mut self, files: &[PathBuf]) {
        for p in files.iter().filter(|p| crate::audio::is_audio_file(p)) {
            let title = self.library.find(p).map(|i| self.library.tracks[i].title.clone()).unwrap_or_else(|| p.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default());
            self.looper_add_song(p, &title, &[], false, None);
        }
    }

    fn looper_incoming(&mut self) {
        let mut wait = Vec::new();
        for mut x in std::mem::take(&mut self.looper.incoming) {
            match self.looper_ready(&mut x) {
                Ok(Some(f)) => self.looper_place(&f, &x),
                Ok(None) => wait.push(x),
                Err(()) => {}
            }
        }
        self.looper.incoming.extend(wait);
        self.blend_tick();
    }

    /// Alles van een liedje binnen (gelezen en zo nodig gesplitst)? `Err` = het komt er niet van.
    pub(super) fn looper_ready(&mut self, x: &mut Incoming) -> Result<Option<Arc<Facts>>, ()> {
        let ctx = self.ctx.clone();
        let Some(f) = self.deck.facts(&ctx, &x.path, &x.title) else { return Ok(None) };
        if f.info.is_some() || !x.apart && x.parts.is_empty() {
            return Ok(Some(f));
        }
        if !x.asked {
            x.asked = true;
            self.split_song(&x.path.clone(), &x.title.clone());
        }
        // Gestopt met splitsen: dan hoeft het niet meer.
        let coming = self.extras.split_state(&x.path) != super::extras::SplitState::None || crate::song::parts::exists(&crate::util::file_key(&x.path));
        if coming { Ok(None) } else { Err(()) }
    }

    pub(super) fn looper_place(&mut self, f: &Facts, x: &Incoming) {
        let s = &mut self.looper;
        // Het eerste liedje bepaalt tempo en toonsoort.
        if s.session.length() <= 0.0 && !s.session.has_loops() {
            if let Some(g) = &f.grid {
                let mut bpm = g.bpm;
                while bpm > 180.0 {
                    bpm /= 2.0;
                }
                while bpm < 60.0 {
                    bpm *= 2.0;
                }
                s.session.bpm = (bpm * 1000.0).round() / 1000.0;
            }
            if [NEW.0, NEW.1].contains(&s.session.name.as_str()) {
                s.session.name = f.title.clone();
            }
        }
        // Alles schuift naar de toonsoort van het eerste liedje waarin tonen zitten.
        if s.session.key.is_none() && x.parts[..] != [Part::Drums] {
            s.session.key = f.tone;
        }
        let sets: Vec<Vec<Part>> = if x.apart { Part::ALL.iter().map(|p| vec![*p]).collect() } else { vec![x.parts.clone()] };
        let mut made = Vec::new();
        for (k, parts) in sets.iter().enumerate() {
            let what = match parts.len() {
                0 | 4 => String::new(),
                3 if !parts.contains(&Part::Vocals) => t!(" · zonder zang", " · no vocals").into(),
                3 if !parts.contains(&Part::Drums) => t!(" · zonder drums", " · no drums").into(),
                _ => format!(" · {}", parts.iter().map(|p| p.name().to_lowercase()).collect::<Vec<_>>().join(" + ")),
            };
            let name = format!("{}{what}", f.title);
            // Kort geluid is geen liedje met een maat: gewoon laten zoals het is.
            let grid = f.grid.as_ref().filter(|_| f.duration >= 8.0);
            let mut c = s.session.song_clip(&name, Source::song(&f.key, &f.path, parts), grid, f.tone, f.duration);
            let lane = match x.at {
                Some((l, b)) => {
                    c.start = b.max(0.0);
                    l + k
                }
                None => s.session.lanes.iter().position(|l| l.clips.is_empty() && l.slots.iter().all(Option::is_none)).unwrap_or(s.session.lanes.len()),
            };
            while s.session.lanes.len() <= lane && s.session.lanes.len() < mix::MAX_LANES {
                s.session.add_lane(t!("Geluid", "Sound"), Sound::Synth(instruments::Synth::Piano));
            }
            let lane = lane.min(s.session.lanes.len() - 1);
            if s.session.lanes[lane].empty() {
                s.session.lanes[lane].name = parts.first().filter(|_| parts.len() == 1).map_or_else(|| f.title.clone(), |p| p.name().to_string());
                if let [p] = parts[..] {
                    s.session.lanes[lane].color = samples::part_color(p);
                }
            }
            made.push(s.session.place(lane, c));
            s.lane = lane;
        }
        s.line.sel = made;
    }

    // ---------- bewaren als geluid ----------

    pub(super) fn looper_export(&mut self) {
        if self.looper.export.is_some() {
            return;
        }
        if self.looper.session.length() <= 0.0 {
            self.toast_info(t!(
                "De tijdlijn is nog leeg. Neem je loops op met de rode knop, of sleep er een liedje op.",
                "The timeline is still empty. Record your loops with the red button, or drag a song onto it."
            ));
            return;
        }
        let name = format!("{}.wav", super::safe_file_name(&self.looper.session.name));
        let Some(path) = super::dialog::save(t!("Bewaren als geluid", "Save as audio"), &name, &[("WAV", "wav"), ("FLAC", "flac")]) else { return };
        self.looper_export_to(path);
    }

    pub(super) fn looper_export_to(&mut self, path: PathBuf) {
        if self.looper.session.lanes.iter().any(|l| l.sound == Sound::Keyboard && !l.clips.is_empty()) {
            self.toast_info(t!(
                "Wat je keyboard zelf speelt, staat niet in het bestand. Kies voor dat spoor een klank van PadPlay, of neem het op via line-in.",
                "What your keyboard plays itself isn't in the file. Choose a PadPlay sound for that track, or record it through line-in."
            ));
        }
        self.looper.export = Some(Export { path, rx: None, progress: Arc::default() });
    }

    fn looper_export_tick(&mut self) {
        let setup = self.looper_setup();
        let s = &mut self.looper;
        let Some(e) = &mut s.export else { return };
        if let Some(rx) = &e.rx {
            if let Some(r) = super::answer(rx, || Err(t!("onverwacht gestopt", "stopped unexpectedly").into())) {
                s.export = None;
                match r {
                    Ok(p) => self.toast_good(tf!("Bewaard: {}", "Saved: {}", p.file_name().map(|f| f.to_string_lossy().to_string()).unwrap_or_default())),
                    Err(e) => self.toast_bad(tf!("Bewaren mislukt: {e}", "Couldn't save: {e}")),
                }
            }
            return;
        }
        let Some(r) = &mut s.renderer else { return };
        r.poll();
        if !r.complete(&s.session, &setup) {
            return;
        }
        let score = r.compile(&s.session, &setup, &Options { arrangement: true, ..Default::default() });
        let frames = (s.session.length() * 60.0 / s.session.bpm * f64::from(setup.rate)) as u64;
        let (tx, rx) = bounded(1);
        let (path, progress, ctx) = (e.path.clone(), e.progress.clone(), self.ctx.clone());
        e.rx = Some(rx);
        std::thread::spawn(move || {
            let mix = crate::mix::render::bounce(&score, setup.rate, frames, |f| {
                progress.store(f.to_bits(), std::sync::atomic::Ordering::Relaxed);
                true
            });
            let r = match mix {
                Some(m) if path.extension().is_some_and(|e| e.eq_ignore_ascii_case("flac")) => crate::song::parts::write_flac(&path, setup.rate, &m).map_err(|e| format!("{e:#}")),
                Some(m) => crate::audio::engine::write_wav(&path, setup.rate, &m).map_err(|e| e.to_string()),
                None => Err("afgebroken".into()),
            };
            let _ = tx.send(r.map(|_| path));
            ctx.request_repaint();
        });
    }

    // ---------- Launchpad ----------

    pub(super) fn looper_event(&mut self, ev: PadEvent, at: Instant) {
        let p = ev.pad;
        if p.is_grid() && (self.looper.page == Page::Effects || !ev.pressed) {
            self.perform_pad(ev);
        }
        // Een vastgehouden noot loslaten, ook als de pagina intussen gewisseld is.
        if !ev.pressed {
            let key = self.looper.pad_notes.remove(&p);
            if let Some((ch, key)) = key {
                self.looper_note_off(true, ch, key, at);
            }
            return;
        }
        if let Some(i) = p.top_index() {
            return match i {
                0 => self.looper.octave = (self.looper.octave + 1).min(3),
                1 => self.looper.octave = (self.looper.octave - 1).max(-3),
                2 => self.looper_undo(false),
                3 => self.looper.overdub = !self.looper.overdub,
                // Nog eens drukken: de effecten, en weer terug.
                4 => self.looper.page = if self.looper.page == Page::Loops { Page::Effects } else { Page::Loops },
                5 => {
                    if let Some(l) = self.looper.session.lanes.iter().position(|l| l.sound.is_drum()) {
                        self.looper.lane = l;
                    }
                    self.looper.page = Page::Notes;
                }
                6 => {
                    if self.looper.lane_sound().is_drum()
                        && let Some(l) = self.looper.session.lanes.iter().position(|l| !l.sound.is_drum() && l.sound != Sound::Input)
                    {
                        self.looper.lane = l;
                    }
                    self.looper.page = Page::Notes;
                }
                _ => self.looper_play(),
            };
        }
        if let Some(i) = p.right_index() {
            match i {
                7 => self.looper_stop(),
                i if (i as usize) >= SLOTS => {}
                i if self.looper.page != Page::Notes => self.looper_scene(i as usize),
                // Tijdens het spelen: de loops van dit spoor, zonder van pagina te wisselen.
                i => self.looper_press_slot(self.looper.lane, i as usize, at),
            }
            return;
        }
        let Some((x, row)) = p.grid_pos().filter(|_| self.looper.page != Page::Effects) else { return };
        let (lane, row) = (x as usize, row as usize);
        if self.looper.page == Page::Notes {
            if let Some((key, _)) = self.looper.pad_key(p) {
                let ch = if self.looper.lane_sound().is_drum() { 9 } else { 0 };
                self.looper.pad_notes.insert(p, (ch, key));
                self.looper_note(true, ch, key, ev.velocity.max(1), at);
            }
            return;
        }
        if lane >= self.looper.session.lanes.len() {
            return;
        }
        match row {
            r if r < SLOTS => self.looper_press_slot(lane, r, at),
            6 => self.looper.lane = lane,
            _ => self.looper.session.lanes[lane].mute ^= true,
        }
    }

    pub(super) fn looper_frame(&self, now: f64) -> Frame {
        let mut f = Frame::default();
        let s = &self.looper;
        let beat = self.looper_now();
        // Klopt mee met de tel.
        let pulse = beat.map_or(1.0, |b| 1.0 - 0.55 * (b.fract() as f32));
        let blink = (now * 4.0).fract() < 0.5;
        let slot_light = |x: usize, k: usize| {
            let Some(l) = s.session.lanes.get(x) else { return Rgb::BLACK };
            let st = s.live.lanes.get(x).copied().unwrap_or_default();
            if let Some(r) = s.live.rec.as_ref().filter(|r| (r.lane, r.slot) == (x, k)) {
                let waiting = r.from.is_none_or(|from| beat.is_none_or(|b| b < from));
                Rgb::new(255, 25, 35).scale(if waiting && !blink { 0.12 } else { pulse.max(0.6) })
            } else if l.slot(k).is_none() {
                Rgb::BLACK
            } else if st.next.is_some_and(|n| n.1.map(|x| x.0) == Some(k) || n.1.is_none() && st.playing.map(|x| x.0) == Some(k)) {
                l.color.scale(if blink { 0.9 } else { 0.15 })
            } else if st.playing.is_some_and(|p| p.0 == k) {
                l.color.scale(pulse)
            } else {
                l.color.scale(0.2)
            }
        };
        if s.page != Page::Notes {
            for (x, l) in s.session.lanes.iter().enumerate().take(COLUMNS) {
                for k in 0..SLOTS {
                    f.set(Pad::grid(x as u8, k as u8), slot_light(x, k));
                }
                f.set(Pad::grid(x as u8, 6), if x == s.lane { Rgb::WHITE.scale(0.8) } else { l.color.scale(0.15) });
                f.set(Pad::grid(x as u8, 7), if l.mute { Rgb::new(255, 170, 0).scale(0.8) } else { Rgb::new(255, 170, 0).scale(0.08) });
            }
            for k in 0..SLOTS {
                let any = s.session.lanes.iter().take(COLUMNS).any(|l| l.slot(k).is_some());
                f.set(Pad::right(k as u8), if any { Rgb::new(40, 220, 110).scale(0.35) } else { Rgb::BLACK });
            }
        } else {
            let color = s.session.lanes.get(s.lane).map_or(Rgb::WHITE, |l| l.color);
            let board = matches!(s.lane_sound(), Sound::Board { .. });
            for p in Pad::all_grid() {
                let Some((key, root)) = s.pad_key(p) else { continue };
                let on = s.held.keys().any(|(_, _, k)| *k == key);
                let c = if on {
                    Rgb::WHITE
                } else if board {
                    s.board.as_ref().and_then(|b| b.1.get(&key)).map_or(Rgb::BLACK, |x| x.4.scale(0.25))
                } else if s.lane_sound().is_drum() {
                    if instruments::drum_name(key).is_some() || s.lane_sound() != Sound::Drums {
                        let quarter = (p.x > 4) as u8 + 2 * (p.y > 4) as u8;
                        color.scale([0.35, 0.18, 0.18, 0.1][quarter as usize])
                    } else {
                        Rgb::BLACK
                    }
                } else {
                    color.scale(if root { 0.5 } else { 0.12 })
                };
                f.set(p, c);
            }
            for k in 0..SLOTS {
                let c = slot_light(s.lane, k);
                f.set(Pad::right(k as u8), if c == Rgb::BLACK { Rgb::new(255, 25, 35).scale(0.07) } else { c });
            }
        }
        if s.page == Page::Effects {
            self.perform_page(&mut f);
            f.set(Pad::top(4), Rgb::new(255, 70, 160));
        }
        for (i, on) in [(0, s.octave > 0), (1, s.octave < 0)] {
            f.set(Pad::top(i), Rgb::WHITE.scale(if on { 0.6 } else { 0.1 }));
        }
        f.set(Pad::top(2), Rgb::WHITE.scale(if s.history.can_undo() { 0.25 } else { 0.04 }));
        f.set(Pad::top(3), Rgb::new(255, 90, 30).scale(if s.overdub { 1.0 } else { 0.12 }));
        let drums = s.lane_sound().is_drum();
        if s.page != Page::Effects {
            f.set(Pad::top(4), Rgb::new(90, 130, 255).scale(if s.page == Page::Loops { 1.0 } else { 0.12 }));
        }
        for (i, on) in [(5, s.page == Page::Notes && drums), (6, s.page == Page::Notes && !drums)] {
            f.set(Pad::top(i), Rgb::new(90, 130, 255).scale(if on { 1.0 } else { 0.12 }));
        }
        f.set(Pad::top(7), Rgb::new(40, 220, 110).scale(if s.playing { pulse } else { 0.2 }));
        f.set(Pad::right(7), Rgb::new(255, 60, 60).scale(if s.playing { 0.7 } else { 0.08 }));
        f
    }

    // ---------- toetsen ----------

    pub(super) fn looper_key(&mut self, key: Key, m: Modifiers) -> bool {
        match key {
            Key::Space => self.looper_play(),
            Key::Escape if self.looper.playing || self.looper.recording() => self.looper_stop(),
            Key::Escape => self.looper.line.sel.clear(),
            Key::Z if m.command && !m.shift => self.looper_undo(false),
            Key::Z | Key::Y if m.command => self.looper_undo(true),
            _ if self.looper.view == View::Timeline => return self.timeline_key(key, m),
            _ => return false,
        }
        true
    }

    /// Voor de audio-opname van een optreden en tests: de bediening van de geluidskaart.
    #[allow(dead_code)]
    fn looper_remote(&self) -> Option<EngineRemote> {
        self.game.audio.as_ref().map(|a| a.remote())
    }

    pub(super) fn looper_peaks(&self, c: &Clip, sound: &Sound) -> Option<(Arc<Vec<f32>>, f64)> {
        let r = self.looper.renderer.as_ref()?.peek(c, sound, self.looper.session.bpm, &self.looper_setup())?;
        Some((r.wave.clone(), r.first))
    }

    pub(super) fn looper_busy(&self) -> bool {
        self.looper.renderer.as_ref().is_some_and(|r| r.busy())
    }

    pub(super) fn looper_repaint(&self, ui: &egui::Ui) {
        if self.looper.playing || self.looper.recording() {
            ui.ctx().request_repaint();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::analysis::key::SongKey;

    #[test]
    fn pads_always_play_notes_that_fit() {
        let c_major = [0, 2, 4, 5, 7, 9, 11];
        for y in 0..8 {
            for x in 0..8 {
                let (n, root) = scale_note(None, 0, x, y);
                assert!(c_major.contains(&(n % 12)), "{n}");
                assert_eq!(root, n % 12 == 0);
            }
        }
        let a = SongKey { tonic: 9, minor: true };
        assert_eq!(scale_note(Some(a), 0, 0, 0), (45, true));
        assert_eq!(scale_note(Some(a), 1, 0, 0).0, 57);
        // Een rij hoger is drie tonen verder: de kwart ligt onder je vinger.
        assert_eq!(scale_note(Some(a), 0, 0, 1).0, scale_note(Some(a), 0, 3, 0).0);
        assert_eq!((drum_note(0, 0), drum_note(2, 0), drum_note(2, 1), drum_note(4, 0)), (36, 38, 42, 52));
    }

    #[test]
    fn the_tape_gives_back_the_right_moment() {
        let t0 = Instant::now();
        let mut t = Tape::default();
        for k in 0..20u32 {
            let block: Vec<f32> = (0..100).flat_map(|i| [(k * 100 + i) as f32; 2]).collect();
            t.push(t0 + Duration::from_millis(u64::from(k) * 100), 1000, &block);
        }
        let c = t.cut(t0 + Duration::from_millis(500), 0.2, 1000);
        assert_eq!((c.len(), c[0], c[399]), (400, 500.0, 699.0));
        // Voor het begin en na het einde is het stil.
        let c = t.cut(t0 + Duration::from_millis(1950), 0.1, 1000);
        assert_eq!((c[0], c[199]), (1950.0, 0.0));
        // Na een gat begint de band opnieuw.
        t.push(t0 + Duration::from_secs(9), 1000, &[5.0; 20]);
        assert_eq!(t.cut(t0 + Duration::from_secs(9), 0.01, 1000)[0], 5.0);
        assert_eq!(t.data.len(), 20);
    }
}
