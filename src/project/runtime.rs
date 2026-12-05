//! De projectspeler: een eigen thread met één monotone klok (`Instant`).
//!
//! - Knoppen komen met hun tijdstempel binnen (rechtstreeks uit de MIDI-callback of van het scherm)
//!   en worden meteen verwerkt, los van de schermverversing.
//! - Geluid wordt sample-precies gepland via de audio-engine (`at`), lichten op hun eigen tijd.
//! - Automatisch spelen voert de originele arrangement-noten als knopdrukken door dezelfde
//!   verwerking als echte knoppen; Leren toont de originele tutorial als aanwijzingen.
//! - Originele lichtbestanden gebruiken het palet van de Launchpad: de paletnummers gaan
//!   onveranderd naar het apparaat; het scherm toont een benadering.

use super::layout::note_to_pad;
use super::model::*;
use crate::audio::SongBuffer;
use crate::audio::engine::{Due, EngineRemote, GROUP_PROJECT_FIRST, GROUP_PROJECT_LAST, OWNER_PROJECT, PlayOpts};
use crate::device::palette::palette_rgb;
use crate::device::{DeviceLink, Frame, PadEvent, PaletteLayer, TimedPadEvent};
use crossbeam_channel::{Receiver, Sender, select, unbounded};
use std::collections::{BinaryHeap, HashMap};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// Zo ver vooruit worden geplande drukken (automatisch spelen) al naar de audio gestuurd,
/// zodat ze sample-precies op tijd klinken.
const LOOKAHEAD: Duration = Duration::from_millis(30);
/// Wachttijd voor automatisch spelen/leren begint.
const LEAD_IN: Duration = Duration::from_millis(600);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mode {
    #[default]
    Play,
    Learn,
    Autoplay,
}

impl Mode {
    pub fn label(self) -> &'static str {
        match self {
            Mode::Play => "Spelen",
            Mode::Learn => "Leren",
            Mode::Autoplay => "Automatisch",
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Latency {
    pub count: u64,
    pub last_ms: f64,
    pub avg_ms: f64,
    pub max_ms: f64,
}

impl Latency {
    fn add(&mut self, ms: f64) {
        self.count += 1;
        self.last_ms = ms;
        self.max_ms = self.max_ms.max(ms);
        self.avg_ms += (ms - self.avg_ms) / self.count.min(200) as f64;
    }
}

/// Wat het scherm van de speler laat zien (gekopieerd onder een korte lock).
#[derive(Clone, Default)]
pub struct View {
    /// 0..1 tijdens het laden van de samples.
    pub loading: Option<f32>,
    pub ready: bool,
    pub page: usize,
    pub mode: Mode,
    /// Een tijdlijn (leren/automatisch) loopt.
    pub running: bool,
    pub beat: f64,
    pub length_beats: f64,
    pub frame: Frame,
    /// Knop → verwerkt (ms), alleen echte en schermknoppen.
    pub input: Latency,
    pub audio_latency_ms: f64,
    pub sounds_started: u64,
    pub light_events: u64,
    pub samples_loaded: usize,
    pub samples_failed: Vec<String>,
    pub memory_mb: f64,
    pub load_ms: f64,
}

enum Cmd {
    Pad(PadEvent, Instant),
    Start(Mode),
    Stop,
    Reset,
    Shutdown,
}

pub struct Player {
    cmd: Sender<Cmd>,
    tap: Sender<TimedPadEvent>,
    pub view: Arc<Mutex<View>>,
    pub project: Arc<Project>,
    thread: Option<JoinHandle<()>>,
}

impl Player {
    pub fn start(project: Project, dir: PathBuf, engine: Option<EngineRemote>, link: Option<DeviceLink>, waker: Arc<dyn Fn() + Send + Sync>) -> Self {
        let project = Arc::new(project);
        let view = Arc::new(Mutex::new(View { loading: Some(0.0), page: project.start_page, ..Default::default() }));
        let (cmd_tx, cmd_rx) = unbounded();
        let (tap_tx, tap_rx) = unbounded();
        let p = project.clone();
        let v = view.clone();
        let thread = std::thread::Builder::new()
            .name("project-player".into())
            .spawn(move || {
                let _timer = TimerResolution::new();
                let out = engine.map(|e| Box::new(e) as Box<dyn AudioOut>);
                let rate = out.as_ref().map(|o| o.rate()).unwrap_or(48_000);
                let sounds = load_sounds(&p, &dir, rate, &v, &waker);
                let mut rt = Rt::new(p, sounds, out, link, v, waker);
                rt.run(cmd_rx, tap_rx);
            })
            .expect("kan speler-thread niet starten");
        Self { cmd: cmd_tx, tap: tap_tx, view, project, thread: Some(thread) }
    }

    /// Kanaal voor `DeviceManager::set_tap`: echte knoppen rechtstreeks naar de speler.
    pub fn tap(&self) -> Sender<TimedPadEvent> {
        self.tap.clone()
    }

    pub fn pad(&self, ev: PadEvent) {
        let _ = self.cmd.send(Cmd::Pad(ev, Instant::now()));
    }

    pub fn start_mode(&self, mode: Mode) {
        let _ = self.cmd.send(Cmd::Start(mode));
    }

    pub fn stop(&self) {
        let _ = self.cmd.send(Cmd::Stop);
    }

    pub fn reset(&self) {
        let _ = self.cmd.send(Cmd::Reset);
    }

    pub fn view(&self) -> View {
        self.view.lock().map(|v| v.clone()).unwrap_or_default()
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        let _ = self.cmd.send(Cmd::Shutdown);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// Waar het geluid heen gaat (de engine, of een opnemer in tests).
pub trait AudioOut: Send {
    fn play(&self, at: Instant, opts: PlayOpts, buf: SongBuffer);
    fn release(&self, at: Instant, group: u8, secs: f32);
    fn cancel(&self);
    fn rate(&self) -> u32;
    fn latency(&self) -> f64;
    /// De keten na het optellen (Limiter e.d. uit het project) instellen.
    fn set_bus(&self, _stages: &[super::model::BusStage]) {}
}

impl AudioOut for EngineRemote {
    fn set_bus(&self, stages: &[super::model::BusStage]) {
        self.set_project_chain(stages);
    }
    fn play(&self, at: Instant, opts: PlayOpts, buf: SongBuffer) {
        self.at(at, OWNER_PROJECT, Due::Play(opts, Some(buf)));
    }
    fn release(&self, at: Instant, group: u8, secs: f32) {
        self.at(at, OWNER_PROJECT, Due::Release(group, secs));
    }
    fn cancel(&self) {
        self.cancel_owner(OWNER_PROJECT);
    }
    fn rate(&self) -> u32 {
        self.sample_rate
    }
    fn latency(&self) -> f64 {
        self.output_latency()
    }
}

/// Windows wekt threads standaard maar elke ~15 ms; voor lichten op tijd vragen we 1 ms.
struct TimerResolution;

#[cfg(windows)]
#[link(name = "winmm")]
unsafe extern "system" {
    fn timeBeginPeriod(ms: u32) -> u32;
    fn timeEndPeriod(ms: u32) -> u32;
}

impl TimerResolution {
    fn new() -> Self {
        // SAFETY: eenvoudige Win32-aanroep zonder pointers; wordt in Drop weer opgeheven.
        #[cfg(windows)]
        unsafe {
            timeBeginPeriod(1);
        }
        Self
    }
}

impl Drop for TimerResolution {
    fn drop(&mut self) {
        // SAFETY: hoort bij de `timeBeginPeriod(1)` hierboven.
        #[cfg(windows)]
        unsafe {
            timeEndPeriod(1);
        }
    }
}

/// Een klaar-om-te-spelen klank: buffer op de engine-samplefrequentie en het stuk eruit.
#[derive(Clone)]
pub struct Sound {
    pub buf: SongBuffer,
    pub start: usize,
    pub end: usize,
}

/// Alle samples decoderen en omzetten naar de samplefrequentie van de geluidskaart.
pub(super) fn load_sounds(p: &Project, dir: &std::path::Path, rate: u32, view: &Mutex<View>, waker: &Arc<dyn Fn() + Send + Sync>) -> Vec<Option<Sound>> {
    let t0 = Instant::now();
    let limits = super::limits::Limits::default();
    let mut files: HashMap<(String, u32, String), Option<SongBuffer>> = HashMap::new();
    let mut failed = Vec::new();
    let mut bytes = 0u64;
    let mut out = Vec::with_capacity(p.samples.len());
    let n = p.samples.len().max(1);
    for (i, s) in p.samples.iter().enumerate() {
        if i % 8 == 0 {
            if let Ok(mut v) = view.lock() {
                v.loading = Some(i as f32 / n as f32);
            }
            waker();
        }
        let eq: Vec<_> = s.eq.iter().filter(|e| !e.is_neutral()).collect();
        let key = (s.file.clone(), s.pan.to_bits(), if eq.is_empty() { String::new() } else { format!("{eq:?}") });
        if !files.contains_key(&key) {
            let path = super::archive::resolve_inside(dir, &s.file);
            let decoded = path.as_deref().map(crate::audio::decode_file);
            let buf = match decoded {
                Some(Ok(a)) if a.duration() <= limits.max_sample_seconds && bytes < limits.max_sample_memory => {
                    let mut data = if a.sample_rate == rate { a.samples } else { crate::audio::resample::resample_stereo(&a.samples, a.sample_rate, rate) };
                    if s.pan.abs() > 0.001 {
                        // Ableton-panorama (constante som): links ×(1−pan) bij rechts, rechts ×(1+pan) bij links.
                        let (l, r) = ((1.0 - s.pan).min(1.0), (1.0 + s.pan).min(1.0));
                        for f in data.as_chunks_mut::<2>().0 {
                            f[0] *= l;
                            f[1] *= r;
                        }
                    }
                    // EQ Eight uit de keten: vooraf toegepast (lineair, dus gelijk aan live).
                    for e in &eq {
                        e.apply(&mut data, rate);
                    }
                    bytes += data.len() as u64 * 4;
                    Some(Arc::new(data))
                }
                Some(Ok(_)) => {
                    failed.push(format!("{} (te lang of geheugenlimiet bereikt)", s.file));
                    None
                }
                Some(Err(e)) => {
                    failed.push(format!("{}: {e}", s.file));
                    None
                }
                None => {
                    failed.push(format!("{} (ongeldig pad)", s.file));
                    None
                }
            };
            files.insert(key.clone(), buf);
        }
        let sound = files.get(&key).cloned().flatten().map(|buf| {
            let frames = buf.len() / 2;
            let scale = rate as f64 / s.source_rate.max(1) as f64;
            let start = ((s.start as f64 * scale) as usize).min(frames);
            let end = ((s.end as f64 * scale).ceil() as usize).min(frames);
            Sound { buf, start, end }
        });
        out.push(sound);
    }
    failed.sort();
    failed.dedup();
    if let Ok(mut v) = view.lock() {
        v.loading = None;
        v.ready = true;
        v.samples_loaded = out.iter().filter(|s| s.is_some()).count();
        v.samples_failed = failed;
        v.memory_mb = bytes as f64 / 1e6;
        v.load_ms = t0.elapsed().as_secs_f64() * 1000.0;
    }
    waker();
    out
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum What {
    Press(u8, u8),
    Release(u8),
    Page(usize),
    GuideOn(u8, u8),
    GuideOff(u8),
    End,
}

impl What {
    /// Drukken en paginawissels gaan met voorsprong naar de audio; aanwijzingen op de echte tijd.
    fn early(self) -> bool {
        matches!(self, What::Press(..) | What::Release(_) | What::Page(_))
    }
}

#[derive(Clone, Copy, Debug)]
struct Timed {
    at: Instant,
    seq: u64,
    what: What,
}

impl PartialEq for Timed {
    fn eq(&self, o: &Self) -> bool {
        self.at == o.at && self.seq == o.seq
    }
}
impl Eq for Timed {}
impl PartialOrd for Timed {
    fn partial_cmp(&self, o: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(o))
    }
}
impl Ord for Timed {
    /// Omgekeerd: `BinaryHeap` geeft dan het vroegste eerst.
    fn cmp(&self, o: &Self) -> std::cmp::Ordering {
        o.at.cmp(&self.at).then(o.seq.cmp(&self.seq))
    }
}

struct LightPlay {
    key: (usize, u8, usize),
    clip: usize,
    start: Instant,
    origin: u32,
    next: usize,
    held: Vec<u8>,
}

struct Groups {
    map: HashMap<(usize, i16), u8>,
    next: u8,
}

impl Groups {
    fn new() -> Self {
        Self { map: HashMap::new(), next: GROUP_PROJECT_FIRST }
    }

    /// Engine-groep voor een choke-groep (positief) of een losse pad (negatief) op een pagina.
    fn get(&mut self, key: (usize, i16)) -> u8 {
        if let Some(&g) = self.map.get(&key) {
            return g;
        }
        let g = self.next;
        self.next = if g >= GROUP_PROJECT_LAST { GROUP_PROJECT_FIRST } else { g + 1 };
        self.map.retain(|_, v| *v != g);
        self.map.insert(key, g);
        g
    }

    fn all(&self) -> Vec<u8> {
        self.map.values().copied().collect()
    }
}

/// Markering in `leds`: dit lampje heeft een eigen RGB-kleur (paletkleuren zijn 0..=127).
pub(super) const RGB_LED: u8 = 0x80;

/// Zeven lichtlagen van één noot, laag 3 (bovenop) eerst: (kleur zoals in `leds`, rgb). 0 = leeg.
type Layers = [(u8, [u8; 3]); 7];

/// Een lampje zetten. Zonder laag rechtstreeks (laatste schrijver wint). Met een Depths-laag zoals
/// Depths Mixer: de waarde komt in zijn laag en het lampje toont de bovenste laag die aan staat;
/// alleen als dat verandert, wordt het lampje overschreven. Uit in een hogere laag laat zo de
/// lagere weer zien, en een lagere laag onder een brandende hogere blijft onzichtbaar.
fn put_led(leds: &mut [u8; 128], rgb: &mut [[u8; 3]; 128], layers: &mut HashMap<(u8, u8), Layers>, n: usize, depth: Option<Depth>, color: u8, c: [u8; 3]) {
    let show = |leds: &mut [u8; 128], rgb: &mut [[u8; 3]; 128], (color, c): (u8, [u8; 3])| {
        leds[n] = color;
        if color == RGB_LED {
            rgb[n] = c;
        }
    };
    let Some(d) = depth else {
        show(leds, rgb, (color, c));
        return;
    };
    let top = |l: &Layers| l.iter().copied().find(|v| v.0 != 0).unwrap_or((0, [0; 3]));
    let entry = layers.entry((d.channel, n as u8)).or_insert([(0, [0; 3]); 7]);
    let before = top(entry);
    entry[(3 - d.layer.clamp(-3, 3)) as usize] = (color, if color == RGB_LED { c } else { [0; 3] });
    let after = top(entry);
    if after != before {
        show(leds, rgb, after);
    }
}

pub struct Rt {
    project: Arc<Project>,
    sounds: Vec<Option<Sound>>,
    out: Option<Box<dyn AudioOut>>,
    link: Option<DeviceLink>,
    view: Arc<Mutex<View>>,
    waker: Arc<dyn Fn() + Send + Sync>,
    page: usize,
    mode: Mode,
    queue: BinaryHeap<Timed>,
    seq: u64,
    plays: Vec<LightPlay>,
    /// Per noot: paletkleur, 0 = uit, `RGB_LED` = eigen kleur in `rgb`.
    leds: [u8; 128],
    rgb: [[u8; 3]; 128],
    /// Depths-lichtlagen: (kanaal, noot) → zeven lagen, bovenste eerst (zie `put_led`).
    layers: HashMap<(u8, u8), Layers>,
    guide: [u8; 128],
    dirty: bool,
    held: HashMap<u8, usize>,
    /// Aantal drukken per `Cycle`-actie: (pagina, noot, index in `press`).
    cycles: HashMap<(usize, u8, usize), usize>,
    /// Gekozen variant per `Select`-actie bij de laatste druk: (pagina, noot, index in `press`).
    selected: HashMap<(usize, u8, usize), usize>,
    groups: Groups,
    run_start: Option<Instant>,
    run_len: f64,
    page_notes: HashMap<u8, usize>,
    input: Latency,
    sounds_started: u64,
    light_events: u64,
    last_view: Instant,
    /// Drukken op een noot zonder knop op de huidige pagina: (pagina, noot) → aantal.
    /// In Automatisch wijst dit op een fout in de pagina- of notenindeling.
    unbound: HashMap<(usize, u8), u32>,
}

impl Rt {
    pub fn new(project: Arc<Project>, sounds: Vec<Option<Sound>>, out: Option<Box<dyn AudioOut>>, link: Option<DeviceLink>, view: Arc<Mutex<View>>, waker: Arc<dyn Fn() + Send + Sync>) -> Self {
        let page_notes = project.page_buttons.iter().map(|b| (b.note, b.page)).collect();
        if let Some(o) = &out {
            o.set_bus(&project.bus);
        }
        Self {
            page: project.start_page,
            project,
            sounds,
            out,
            link,
            view,
            waker,
            mode: Mode::Play,
            queue: BinaryHeap::new(),
            seq: 0,
            plays: Vec::new(),
            leds: [0; 128],
            rgb: [[0; 3]; 128],
            layers: HashMap::new(),
            guide: [0; 128],
            dirty: true,
            held: HashMap::new(),
            cycles: HashMap::new(),
            selected: HashMap::new(),
            groups: Groups::new(),
            run_start: None,
            run_len: 0.0,
            page_notes,
            input: Latency::default(),
            sounds_started: 0,
            light_events: 0,
            last_view: Instant::now(),
            unbound: HashMap::new(),
        }
    }

    /// Huidige pagina.
    pub(super) fn page(&self) -> usize {
        self.page
    }

    /// Direct naar een pagina (diagnose: elke pagina aflopen).
    pub(super) fn jump_page(&mut self, page: usize) {
        self.set_page(page);
    }

    /// (gestarte klanken, lichtgebeurtenissen).
    pub(super) fn counters(&self) -> (u64, u64) {
        (self.sounds_started, self.light_events)
    }

    /// Drukken zonder knop, per (pagina, noot).
    pub(super) fn unbound(&self) -> &HashMap<(usize, u8), u32> {
        &self.unbound
    }

    /// Niets meer gepland en geen lichteffect meer bezig.
    pub(super) fn idle(&self) -> bool {
        self.queue.is_empty() && self.plays.is_empty()
    }

    /// Wanneer er weer iets te doen is.
    pub(super) fn wake_at(&self, now: Instant) -> Option<Instant> {
        self.next_wake(now)
    }

    /// Wat elk lampje (per noot) nu toont: paletkleur, 0 = uit.
    pub(super) fn led_state(&self) -> &[u8; 128] {
        &self.leds
    }

    fn spb(&self) -> f64 {
        60.0 / self.project.bpm.max(1.0)
    }

    fn push(&mut self, at: Instant, what: What) {
        self.seq += 1;
        self.queue.push(Timed { at, seq: self.seq, what });
    }

    fn run(&mut self, cmd: Receiver<Cmd>, tap: Receiver<TimedPadEvent>) {
        self.flush_view(Instant::now(), true);
        loop {
            let now = Instant::now();
            self.process(now);
            let wait = self.next_wake(now).map(|t| t.saturating_duration_since(now)).unwrap_or(Duration::from_millis(50)).min(Duration::from_millis(50));
            select! {
                recv(cmd) -> m => match m {
                    Ok(Cmd::Pad(ev, at)) => self.live(ev, at),
                    Ok(Cmd::Start(mode)) => self.start(mode, Instant::now()),
                    Ok(Cmd::Stop) => self.stop(Instant::now(), false),
                    Ok(Cmd::Reset) => self.stop(Instant::now(), true),
                    Ok(Cmd::Shutdown) | Err(_) => {
                        self.stop(Instant::now(), true);
                        return;
                    }
                },
                recv(tap) -> m => if let Ok(t) = m {
                    self.live(t.event, t.at);
                },
                default(wait) => {}
            }
        }
    }

    /// Een echte knop of een klik op het scherm.
    fn live(&mut self, ev: PadEvent, at: Instant) {
        let Some(note) = super::layout::pad_to_note(ev.pad) else { return };
        if ev.pressed {
            self.press(note, ev.velocity.max(1), at);
        } else {
            self.release(note, at);
        }
        self.input.add(at.elapsed().as_secs_f64() * 1000.0);
        let now = Instant::now();
        self.process(now);
    }

    pub fn press(&mut self, note: u8, velocity: u8, at: Instant) {
        if let Some(&page) = self.page_notes.get(&note) {
            self.set_page(page);
            return;
        }
        let page = self.page;
        let Some(b) = self.project.binding(page, note).cloned() else {
            *self.unbound.entry((page, note)).or_insert(0) += 1;
            return;
        };
        self.held.insert(note, page);
        for (i, a) in b.press.iter().enumerate() {
            match a {
                Action::Cycle { variants } if !variants.is_empty() => {
                    let n = self.cycles.entry((page, note, i)).or_insert(0);
                    let pick = *n % variants.len();
                    *n += 1;
                    for v in &variants[pick] {
                        self.act(&b, v, note, velocity, at);
                    }
                }
                Action::Select { automation, values, variants } if !variants.is_empty() => {
                    let value = self.automation_value(*automation, at).round() as i64;
                    let pick = values.iter().position(|v| *v == value).unwrap_or(0).min(variants.len() - 1);
                    self.selected.insert((page, note, i), pick);
                    for v in &variants[pick] {
                        self.act(&b, v, note, velocity, at);
                    }
                }
                a => self.act(&b, a, note, velocity, at),
            }
        }
    }

    /// Waarde van een automatiseringslijn op tijdstip `at`: in Automatisch en Leren op de tel van
    /// de tijdlijn, bij vrij spelen de beginwaarde (er loopt dan geen arrangement).
    fn automation_value(&self, automation: usize, at: Instant) -> f64 {
        let Some(a) = self.project.automations.get(automation) else { return 0.0 };
        match self.run_start {
            // Een kleine marge: een wissel op precies de tel van de druk telt mee, ook met afronding.
            Some(start) => a.value_at(at.saturating_duration_since(start).as_secs_f64() / self.spb() + 1e-4),
            None => a.initial,
        }
    }

    /// Eén eenvoudige actie uitvoeren (geen `Cycle`).
    fn act(&mut self, b: &Binding, a: &Action, note: u8, velocity: u8, at: Instant) {
        match *a {
            Action::PlaySample { sample } => self.play_sample(b, sample, velocity, at),
            Action::StartLight { clip } => self.start_light((b.page, note, clip), clip, at),
            Action::StopLight { clip } => self.stop_light((b.page, note, clip)),
            Action::SetPage { page: to, delay } => {
                let when = at + Duration::from_secs_f64(delay.seconds(self.project.bpm).clamp(0.0, 600.0));
                self.push(when, What::Page(to));
            }
            Action::Cycle { .. } | Action::Select { .. } => {}
        }
    }

    /// De acties die bij de laatste druk echt gespeeld zijn (bij `Cycle` de gekozen variant).
    fn last_pressed<'b>(&self, b: &'b Binding) -> Vec<&'b Action> {
        let mut out = Vec::new();
        for (i, a) in b.press.iter().enumerate() {
            match a {
                Action::Cycle { variants } if !variants.is_empty() => {
                    let n = self.cycles.get(&(b.page, b.note, i)).copied().unwrap_or(1).max(1);
                    out.extend(variants[(n - 1) % variants.len()].iter());
                }
                Action::Select { variants, .. } if !variants.is_empty() => {
                    let pick = self.selected.get(&(b.page, b.note, i)).copied().unwrap_or(0).min(variants.len() - 1);
                    out.extend(variants[pick].iter());
                }
                a => out.push(a),
            }
        }
        out
    }

    pub fn release(&mut self, note: u8, at: Instant) {
        let Some(page) = self.held.remove(&note) else { return };
        let Some(b) = self.project.binding(page, note).cloned() else { return };
        let project = self.project.clone();
        for a in self.last_pressed(&b) {
            if let Action::PlaySample { sample } = *a
                && let Some(s) = project.samples.get(sample)
                && s.gate
            {
                let g = self.group(&b);
                if let Some(out) = &self.out {
                    out.release(at, g, (s.fade_out_ms / 1000.0).clamp(0.002, 10.0));
                }
            }
        }
        for a in b.release.iter().flat_map(Action::flat) {
            self.act(&b, a, note, 100, at);
        }
    }

    fn group(&mut self, b: &Binding) -> u8 {
        let key = if b.choke > 0 { (b.page, b.choke as i16) } else { (b.page, -(b.note as i16) - 1) };
        self.groups.get(key)
    }

    fn play_sample(&mut self, b: &Binding, sample: usize, velocity: u8, at: Instant) {
        let (Some(s), Some(Some(sound))) = (self.project.samples.get(sample), self.sounds.get(sample)) else { return };
        let vel = 1.0 - s.vel_to_vol * (1.0 - velocity as f32 / 127.0);
        let gain = (s.gain * vel).clamp(0.0, 4.0);
        let looped = s.looped;
        let sound = sound.clone();
        let g = self.group(b);
        let opts = PlayOpts { slot: 255, start: sound.start, end: sound.end, gain, choke: Some(g), group: g, looped, main: false, bus: crate::audio::fx::BUS_PROJECT };
        if let Some(out) = &self.out {
            out.play(at, opts, sound.buf);
        }
        self.sounds_started += 1;
    }

    /// Een lopend lichteffect stoppen en zijn lampjes uit (zoals een MIDI-flush).
    fn stop_light(&mut self, key: (usize, u8, usize)) {
        if let Some(i) = self.plays.iter().position(|p| p.key == key) {
            let old = self.plays.remove(i);
            let depth = self.project.lights.get(old.clip).and_then(|c| c.depth);
            for n in old.held {
                put_led(&mut self.leds, &mut self.rgb, &mut self.layers, n as usize & 0x7F, depth, 0, [0; 3]);
            }
            self.dirty = true;
        }
    }

    fn start_light(&mut self, key: (usize, u8, usize), clip: usize, at: Instant) {
        // Opnieuw starten: eerst de lampjes van de vorige keer uit.
        self.stop_light(key);
        let Some(c) = self.project.lights.get(clip) else { return };
        let origin = if c.skip_silence { c.first_tick() } else { 0 };
        self.plays.push(LightPlay { key, clip, start: at, origin, next: 0, held: Vec::new() });
    }

    fn set_page(&mut self, page: usize) {
        if page < self.project.pages.len() && page != self.page {
            self.page = page;
            self.dirty = true;
        }
    }

    pub fn start(&mut self, mode: Mode, now: Instant) {
        self.stop(now, true);
        self.mode = mode;
        let t0 = now + LEAD_IN;
        let spb = self.spb();
        let at = |beat: f64| t0 + Duration::from_secs_f64((beat * spb).max(0.0));
        match mode {
            Mode::Play => {}
            Mode::Autoplay => {
                let Some(t) = self.project.timeline(TimelineKind::Performance).or(self.project.timeline(TimelineKind::Tutorial)).cloned() else { return };
                self.page = t.start_page.min(self.project.pages.len().saturating_sub(1));
                for n in &t.notes {
                    self.push(at(n.beat), What::Press(n.note, n.velocity));
                    self.push(at(n.beat + n.len.max(0.01)), What::Release(n.note));
                }
                for c in &t.page_changes {
                    self.push(at(c.beat), What::Page(c.page));
                }
                self.run_len = t.length_beats();
                self.push(at(self.run_len + 4.0), What::End);
                self.run_start = Some(t0);
            }
            Mode::Learn => {
                let Some(t) = self.project.timeline(TimelineKind::Tutorial).or(self.project.timeline(TimelineKind::Performance)).cloned() else { return };
                self.page = t.start_page.min(self.project.pages.len().saturating_sub(1));
                // Gidskleur uit het project; anders een rustige standaardkleur van PadPlay (wit).
                let color = t.guide_color.unwrap_or(3);
                for n in &t.notes {
                    self.push(at(n.beat), What::GuideOn(n.note, color));
                    self.push(at(n.beat + n.len.max(0.05)), What::GuideOff(n.note));
                }
                self.run_len = t.length_beats();
                self.push(at(self.run_len + 2.0), What::End);
                self.run_start = Some(t0);
            }
        }
        self.dirty = true;
    }

    /// Alles stil en uit. `reset` zet ook de pagina terug naar het begin.
    pub fn stop(&mut self, now: Instant, reset: bool) {
        self.queue.clear();
        if let Some(out) = &self.out {
            out.cancel();
            for g in self.groups.all() {
                out.release(now, g, 0.04);
            }
        }
        self.plays.clear();
        self.leds = [0; 128];
        self.layers.clear();
        self.guide = [0; 128];
        self.held.clear();
        if reset {
            self.cycles.clear();
        }
        self.run_start = None;
        self.mode = Mode::Play;
        if reset {
            self.page = self.project.start_page;
        }
        self.dirty = true;
        self.flush_view(now, true);
    }

    /// Alles wat nu (of binnen de voorsprong) aan de beurt is.
    pub fn process(&mut self, now: Instant) {
        while let Some(top) = self.queue.peek().copied() {
            let due = if top.what.early() { top.at <= now + LOOKAHEAD } else { top.at <= now };
            if !due {
                break;
            }
            self.queue.pop();
            match top.what {
                What::Press(n, v) => self.press(n, v, top.at),
                What::Release(n) => self.release(n, top.at),
                What::Page(p) => self.set_page(p),
                What::GuideOn(n, c) => {
                    self.guide[n as usize & 0x7F] = c;
                    self.dirty = true;
                }
                What::GuideOff(n) => {
                    self.guide[n as usize & 0x7F] = 0;
                    self.dirty = true;
                }
                What::End => {
                    self.run_start = None;
                    self.mode = Mode::Play;
                    self.dirty = true;
                }
            }
        }
        self.advance_lights(now);
        self.flush_view(now, false);
    }

    fn advance_lights(&mut self, now: Instant) {
        let spb = self.spb();
        let project = self.project.clone();
        let mut i = 0;
        while i < self.plays.len() {
            let p = &mut self.plays[i];
            let clip = &project.lights[p.clip];
            let tpb = clip.ticks_per_beat.max(1) as f64;
            while let Some(e) = clip.events.get(p.next) {
                let t = p.start + Duration::from_secs_f64(e.tick.saturating_sub(p.origin) as f64 / tpb * spb);
                if t > now {
                    break;
                }
                if e.tick >= p.origin {
                    let n = e.note as usize & 0x7F;
                    let (color, c) = match e.rgb {
                        Some(c) if c != [0, 0, 0] => (RGB_LED, c),
                        Some(_) => (0, [0; 3]),
                        None => (e.color & 0x7F, [0; 3]),
                    };
                    put_led(&mut self.leds, &mut self.rgb, &mut self.layers, n, clip.depth, color, c);
                    let lit = color != 0;
                    if lit {
                        if !p.held.contains(&e.note) {
                            p.held.push(e.note);
                        }
                    } else {
                        p.held.retain(|n| *n != e.note);
                    }
                    self.light_events += 1;
                    self.dirty = true;
                }
                p.next += 1;
            }
            // Klaar en niets meer aan: weg. Lampjes die nog aan staan blijven tot de volgende start
            // van dit effect ze uitzet (zoals in het origineel).
            if p.next >= clip.events.len() && p.held.is_empty() {
                self.plays.remove(i);
            } else {
                i += 1;
            }
        }
    }

    fn next_wake(&self, now: Instant) -> Option<Instant> {
        let spb = self.spb();
        let mut best: Option<Instant> = None;
        let mut take = |t: Instant| best = Some(best.map_or(t, |b: Instant| b.min(t)));
        if let Some(top) = self.queue.peek() {
            take(if top.what.early() { top.at.checked_sub(LOOKAHEAD).unwrap_or(now) } else { top.at });
        }
        for p in &self.plays {
            let clip = &self.project.lights[p.clip];
            if let Some(e) = clip.events.get(p.next) {
                take(p.start + Duration::from_secs_f64(e.tick.saturating_sub(p.origin) as f64 / clip.ticks_per_beat.max(1) as f64 * spb));
            }
        }
        if self.run_start.is_some() {
            take(now + Duration::from_millis(30));
        }
        best
    }

    /// Het beeld: originele lichtkleuren, met in Leren de aanwijzingen erboven.
    pub fn compose(&self) -> (Frame, PaletteLayer) {
        let mut frame = Frame::default();
        // Alles via het palet (0 = uit), ook lampjes zonder effect.
        let mut pal: PaletteLayer = [0; 100];
        for n in 0..128u8 {
            let Some(pad) = note_to_pad(n) else { continue };
            let mut c = self.leds[n as usize];
            if self.mode == Mode::Learn && self.guide[n as usize] > 0 {
                c = self.guide[n as usize];
            }
            if c == RGB_LED {
                // Eigen kleur (0..=63 per kanaal) buiten het palet om.
                let [r, g, b] = self.rgb[n as usize].map(|v| (v.min(63) as u32 * 255 / 63) as u8);
                pal[pad.index()] = crate::device::grid::NO_PALETTE;
                frame.0[pad.index()] = crate::device::color::Rgb::new(r, g, b);
            } else {
                pal[pad.index()] = c & 0x7F;
                frame.0[pad.index()] = palette_rgb(c);
            }
        }
        (frame, pal)
    }

    fn flush_view(&mut self, now: Instant, force: bool) {
        let frame = if self.dirty {
            self.dirty = false;
            let (frame, pal) = self.compose();
            if let Some(l) = &self.link {
                l.set(&frame, &pal);
            }
            Some(frame)
        } else {
            None
        };
        // Het scherm hoeft niet vaker dan ~60 keer per seconde.
        if frame.is_none() && !force && now.duration_since(self.last_view) < Duration::from_millis(16) {
            return;
        }
        self.last_view = now;
        let beat = self.run_start.map(|s| now.saturating_duration_since(s).as_secs_f64() / self.spb()).unwrap_or(0.0);
        if let Ok(mut v) = self.view.lock() {
            if let Some(f) = frame {
                v.frame = f;
            }
            v.page = self.page;
            v.mode = self.mode;
            v.running = self.run_start.is_some();
            v.beat = beat;
            v.length_beats = self.run_len;
            v.input = self.input;
            v.sounds_started = self.sounds_started;
            v.light_events = self.light_events;
            v.audio_latency_ms = self.out.as_ref().map(|o| o.latency() * 1000.0).unwrap_or(0.0);
        }
        (self.waker)();
    }

    #[cfg(test)]
    fn leds(&self) -> &[u8; 128] {
        &self.leds
    }
}

/// Telt wat er naar de geluidskaart gaat, zonder geluid (diagnose en tests).
#[derive(Default)]
pub(super) struct CountingOut {
    pub plays: std::sync::atomic::AtomicU64,
    pub releases: std::sync::atomic::AtomicU64,
}

pub(super) struct SharedCounter(pub Arc<CountingOut>);

impl AudioOut for SharedCounter {
    fn play(&self, _at: Instant, _opts: PlayOpts, _buf: SongBuffer) {
        self.0.plays.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    }
    fn release(&self, _at: Instant, _group: u8, _secs: f32) {
        self.0.releases.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    }
    fn cancel(&self) {}
    fn rate(&self) -> u32 {
        48_000
    }
    fn latency(&self) -> f64 {
        0.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex as M;

    #[derive(Default)]
    struct Rec {
        plays: M<Vec<(Instant, PlayOpts)>>,
        releases: M<Vec<(Instant, u8)>>,
    }

    struct Out(Arc<Rec>);

    impl AudioOut for Out {
        fn play(&self, at: Instant, opts: PlayOpts, _buf: SongBuffer) {
            self.0.plays.lock().unwrap().push((at, opts));
        }
        fn release(&self, at: Instant, group: u8, _secs: f32) {
            self.0.releases.lock().unwrap().push((at, group));
        }
        fn cancel(&self) {}
        fn rate(&self) -> u32 {
            1000
        }
        fn latency(&self) -> f64 {
            0.0
        }
    }

    fn sample(gate: bool) -> Sample {
        Sample {
            file: "assets/a.wav".into(),
            start: 0,
            end: 100,
            source_rate: 1000,
            gain: 1.0,
            pan: 0.0,
            transpose: 0.0,
            vel_to_vol: 0.5,
            fade_in_ms: 0.0,
            fade_out_ms: 10.0,
            gate,
            looped: false,
            eq: Vec::new(),
        }
    }

    /// 2 pagina's. Pagina 0: pad 36 (choke 1) speelt + licht, pad 37 (choke 1) speelt + na 1 tel naar pagina 1.
    /// Pagina 1: pad 36 speelt sample 1 (gate).
    fn project() -> Project {
        Project {
            format_version: FORMAT_VERSION,
            id: "t".into(),
            bpm: 120.0,
            pages: vec![Page { name: "1".into() }, Page { name: "2".into() }],
            page_buttons: vec![PageButton { note: 100, page: 0 }, PageButton { note: 101, page: 1 }],
            samples: vec![sample(false), sample(true)],
            lights: vec![LightClip {
                name: "l".into(),
                ticks_per_beat: 96,
                skip_silence: true,
                depth: None,
                events: vec![
                    LightEvent { tick: 96, note: 36, color: 5, rgb: None },
                    LightEvent { tick: 144, note: 36, color: 0, rgb: None },
                    LightEvent { tick: 192, note: 99, color: 21, rgb: None },
                    LightEvent { tick: 200, note: 40, color: 5, rgb: Some([63, 0, 0]) },
                    LightEvent { tick: 210, note: 40, color: 0, rgb: None },
                ],
            }],
            bindings: vec![
                Binding { page: 0, note: 36, choke: 1, press: vec![Action::PlaySample { sample: 0 }, Action::StartLight { clip: 0 }], release: vec![] },
                Binding { page: 0, note: 37, choke: 1, press: vec![Action::PlaySample { sample: 0 }, Action::SetPage { page: 1, delay: Delay::Beats(1.0) }], release: vec![] },
                Binding { page: 1, note: 36, choke: 0, press: vec![Action::PlaySample { sample: 1 }], release: vec![] },
            ],
            timelines: vec![Timeline {
                name: "t".into(),
                kind: TimelineKind::Performance,
                origin: Origin::Original,
                start_page: 0,
                notes: vec![
                    TimelineNote { beat: 0.0, len: 0.5, note: 36, velocity: 127 },
                    TimelineNote { beat: 1.0, len: 0.5, note: 37, velocity: 127 },
                    TimelineNote { beat: 4.0, len: 0.5, note: 36, velocity: 127 },
                ],
                guide_color: None,
                page_changes: vec![],
            }],
            ..Default::default()
        }
    }

    fn rt() -> (Rt, Arc<Rec>) {
        let rec = Arc::new(Rec::default());
        let sounds = vec![Some(Sound { buf: Arc::new(vec![0.0; 400]), start: 0, end: 100 }); 2];
        let rt = Rt::new(Arc::new(project()), sounds, Some(Box::new(Out(rec.clone()))), None, Arc::new(Mutex::new(View::default())), Arc::new(|| {}));
        (rt, rec)
    }

    #[test]
    fn pads_play_choke_and_switch_pages() {
        let (mut rt, rec) = rt();
        let t = Instant::now();
        rt.press(36, 127, t);
        rt.press(37, 64, t);
        {
            let plays = rec.plays.lock().unwrap();
            assert_eq!(plays.len(), 2);
            // Zelfde choke-groep op dezelfde pagina: de tweede stopt de eerste.
            assert_eq!(plays[0].1.group, plays[1].1.group);
            assert_eq!(plays[1].1.choke, Some(plays[1].1.group));
            // Aanslag 64 met vel_to_vol 0.5: ~0.75.
            assert!((plays[1].1.gain - 0.752).abs() < 0.01);
        }
        // Na een halve tel nog pagina 0, na een tel pagina 1 (120 BPM → 0.5 s).
        rt.process(t + Duration::from_millis(200));
        assert_eq!(rt.page, 0);
        rt.process(t + Duration::from_millis(520));
        assert_eq!(rt.page, 1);
        // Op pagina 1 speelt pad 36 iets anders, met gate: loslaten geeft een release.
        rt.press(36, 100, t + Duration::from_millis(600));
        rt.release(36, t + Duration::from_millis(700));
        assert_eq!(rec.releases.lock().unwrap().len(), 1);
        // Paginaknop terug.
        rt.press(100, 127, t + Duration::from_millis(800));
        assert_eq!(rt.page, 0);
    }

    /// Multi Effect / MultiMIDI: per druk de volgende variant; een reset begint weer bij de eerste.
    #[test]
    fn cycle_takes_the_next_variant_per_press_and_resets() {
        let mut p = project();
        p.bindings.push(Binding {
            page: 0,
            note: 38,
            choke: 0,
            press: vec![Action::Cycle { variants: vec![vec![Action::PlaySample { sample: 0 }], vec![Action::PlaySample { sample: 1 }, Action::StartLight { clip: 0 }]] }],
            release: vec![],
        });
        let rec = Arc::new(Rec::default());
        let sounds = vec![Some(Sound { buf: Arc::new(vec![0.0; 400]), start: 0, end: 100 }), Some(Sound { buf: Arc::new(vec![0.0; 400]), start: 200, end: 300 })];
        let mut rt = Rt::new(Arc::new(p), sounds, Some(Box::new(Out(rec.clone()))), None, Arc::new(Mutex::new(View::default())), Arc::new(|| {}));
        let t = Instant::now();
        for i in 0..3 {
            rt.press(38, 127, t + Duration::from_millis(i * 100));
            rt.release(38, t + Duration::from_millis(i * 100 + 50));
        }
        let starts: Vec<usize> = rec.plays.lock().unwrap().iter().map(|(_, o)| o.start).collect();
        assert_eq!(starts, vec![0, 200, 0]);
        // Alleen de tweede variant heeft gate (sample 1): alleen die geeft een release.
        assert_eq!(rec.releases.lock().unwrap().len(), 1);
        rt.press(38, 127, t + Duration::from_millis(400));
        rt.stop(t + Duration::from_millis(450), true);
        rt.press(38, 127, t + Duration::from_millis(500));
        let starts: Vec<usize> = rec.plays.lock().unwrap().iter().map(|(_, o)| o.start).collect();
        assert_eq!(starts, vec![0, 200, 0, 200, 0]);
    }

    /// UniPack: eindeloos licht stopt bij loslaten (lampjes uit); een lus-klank speelt herhalend.
    #[test]
    fn stop_light_on_release_and_looped_sample() {
        let mut p = project();
        p.samples[1].looped = true;
        p.bindings.push(Binding { page: 0, note: 38, choke: 0, press: vec![Action::PlaySample { sample: 1 }, Action::StartLight { clip: 0 }], release: vec![Action::StopLight { clip: 0 }] });
        let rec = Arc::new(Rec::default());
        let sounds = vec![Some(Sound { buf: Arc::new(vec![0.0; 400]), start: 0, end: 100 }); 2];
        let mut rt = Rt::new(Arc::new(p), sounds, Some(Box::new(Out(rec.clone()))), None, Arc::new(Mutex::new(View::default())), Arc::new(|| {}));
        let t = Instant::now();
        rt.press(38, 127, t);
        rt.process(t);
        assert_eq!(rt.leds()[36], 5);
        assert!(rec.plays.lock().unwrap()[0].1.looped);
        rt.release(38, t + Duration::from_millis(100));
        assert_eq!(rt.leds()[36], 0, "lampje uit bij loslaten");
        assert_eq!(rec.releases.lock().unwrap().len(), 1, "lus-klank stopt bij loslaten");
        // Daarna komt er van dit effect niets meer.
        rt.process(t + Duration::from_millis(2000));
        assert_eq!(rt.leds()[99], 0);
    }

    /// Geautomatiseerde ketenkiezer: de waarde van de lijn op de tel van de druk kiest de variant;
    /// een wissel op dezelfde tel telt mee; vrij spelen gebruikt de beginwaarde. Loslaten volgt de
    /// gekozen variant (alleen sample 1 heeft gate).
    #[test]
    fn select_follows_the_automation_at_the_press() {
        let mut p = project();
        p.automations.push(Automation { name: "k".into(), initial: 0.0, points: vec![(2.0, 0.0), (2.0, 1.0), (4.0, 0.0)] });
        p.bindings.push(Binding {
            page: 0,
            note: 38,
            choke: 0,
            press: vec![Action::Select { automation: 0, values: vec![0, 1], variants: vec![vec![Action::PlaySample { sample: 0 }], vec![Action::PlaySample { sample: 1 }]] }],
            release: vec![],
        });
        assert!(p.validate().is_ok(), "{:?}", p.validate());
        let rec = Arc::new(Rec::default());
        let sounds = vec![Some(Sound { buf: Arc::new(vec![0.0; 400]), start: 0, end: 100 }), Some(Sound { buf: Arc::new(vec![0.0; 400]), start: 200, end: 300 })];
        let mut rt = Rt::new(Arc::new(p), sounds, Some(Box::new(Out(rec.clone()))), None, Arc::new(Mutex::new(View::default())), Arc::new(|| {}));
        let t = Instant::now();
        let at = |beat: f64| t + Duration::from_secs_f64(beat * 0.5);
        // Vrij spelen: beginwaarde.
        rt.press(38, 127, t);
        rt.release(38, t + Duration::from_millis(10));
        // Met een lopende tijdlijn (120 BPM): tel 1 → 0, tel 2 (wissel op die tel) → 1, tel 3 → 1, tel 5 → 0.
        rt.run_start = Some(t);
        for beat in [1.0, 2.0, 3.0, 5.0] {
            rt.press(38, 127, at(beat));
            rt.release(38, at(beat + 0.1));
        }
        let starts: Vec<usize> = rec.plays.lock().unwrap().iter().map(|(_, o)| o.start).collect();
        assert_eq!(starts, vec![0, 0, 200, 200, 0]);
        assert_eq!(rec.releases.lock().unwrap().len(), 2, "alleen de gate-variant geeft een release");
    }

    /// Depths: een lagere laag onder een brandende hogere blijft onzichtbaar; gaat de hogere uit,
    /// dan komt de lagere terug. Een ander kanaal is los daarvan (laatste schrijver wint).
    #[test]
    fn depth_layers_show_the_top_layer_and_reveal_below() {
        let mut p = project();
        let clip = |name: &str, color: u8, off_tick: u32, channel: u8, layer: i8| LightClip {
            name: name.into(),
            ticks_per_beat: 96,
            skip_silence: false,
            depth: Some(Depth { channel, layer }),
            events: vec![LightEvent { tick: 0, note: 50, color, rgb: None }, LightEvent { tick: off_tick, note: 50, color: 0, rgb: None }],
        };
        // Clip 1: laag 2 (boven), kleur 5, uit na 2 tellen. Clip 2: laag -1, kleur 9, uit na 8 tellen.
        // Clip 3: kanaal 2, kleur 21, uit na 1 tel.
        p.lights.push(clip("boven", 5, 192, 1, 2));
        p.lights.push(clip("onder", 9, 768, 1, -1));
        p.lights.push(clip("ander", 21, 96, 2, 0));
        for (note, clip) in [(41u8, 1usize), (42, 2), (43, 3)] {
            p.bindings.push(Binding { page: 0, note, choke: 0, press: vec![Action::StartLight { clip }], release: vec![] });
        }
        let mut rt = Rt::new(Arc::new(p), vec![None, None], None, None, Arc::new(Mutex::new(View::default())), Arc::new(|| {}));
        let t = Instant::now();
        let ms = |m: u64| t + Duration::from_millis(m);
        rt.press(41, 127, t);
        rt.process(t);
        assert_eq!(rt.leds()[50], 5);
        // Lagere laag eronder: niet te zien.
        rt.press(42, 127, ms(100));
        rt.process(ms(100));
        assert_eq!(rt.leds()[50], 5, "lagere laag blijft verborgen");
        // Ander kanaal schrijft er gewoon overheen.
        rt.press(43, 127, ms(200));
        rt.process(ms(200));
        assert_eq!(rt.leds()[50], 21);
        // Kanaal 2 gaat uit (na 1 tel = 0,5 s): lampje uit; kanaal 1 meldt niets nieuws.
        rt.process(ms(750));
        assert_eq!(rt.leds()[50], 0);
        // Bovenste laag uit (na 2 tellen = 1 s): de lagere laag komt tevoorschijn.
        rt.process(ms(1050));
        assert_eq!(rt.leds()[50], 9, "lagere laag zichtbaar als de hogere uitgaat");
        // Ook de lagere uit: alles uit.
        rt.process(ms(4200));
        assert_eq!(rt.leds()[50], 0);
    }

    #[test]
    fn original_lights_follow_tempo_and_skip_silence() {
        let (mut rt, _) = rt();
        let t = Instant::now();
        rt.press(36, 127, t);
        // Stilte overslaan: eerste gebeurtenis (tik 96) meteen.
        rt.process(t);
        assert_eq!(rt.leds()[36], 5);
        // Tik 144 = een halve tel later = 0.25 s bij 120 BPM.
        rt.process(t + Duration::from_millis(240));
        assert_eq!(rt.leds()[36], 5);
        rt.process(t + Duration::from_millis(260));
        assert_eq!(rt.leds()[36], 0);
        rt.process(t + Duration::from_millis(510));
        assert_eq!(rt.leds()[99], 21);
        // Het beeld gebruikt het palet: pad van noot 99 = rechtsboven (88) met kleur 21.
        let (_, pal) = rt.compose();
        assert_eq!(pal[88], 21);
        // RGB-gebeurtenis (Apollo): eigen kleur, buiten het palet om.
        rt.process(t + Duration::from_millis(560));
        assert_eq!(rt.leds()[40], RGB_LED);
        let (frame, pal) = rt.compose();
        let i = note_to_pad(40).unwrap().index();
        assert_eq!(pal[i], crate::device::grid::NO_PALETTE);
        assert_eq!(frame.0[i], crate::device::color::Rgb::new(255, 0, 0));
        rt.process(t + Duration::from_millis(595));
        assert_eq!(rt.leds()[40], 0);
        // Opnieuw drukken: eerst alles van de vorige keer uit.
        rt.press(36, 127, t + Duration::from_millis(600));
        assert_eq!(rt.leds()[99], 0);
    }

    #[test]
    fn autoplay_uses_the_same_path_and_is_sample_timed() {
        let (mut rt, rec) = rt();
        let t = Instant::now();
        rt.start(Mode::Autoplay, t);
        let t0 = t + LEAD_IN;
        rt.process(t0 - Duration::from_millis(1));
        // Binnen de voorsprong al gepland, op het exacte moment.
        {
            let plays = rec.plays.lock().unwrap();
            assert_eq!(plays.len(), 1);
            assert_eq!(plays[0].0, t0);
        }
        rt.process(t0 + Duration::from_millis(500));
        assert_eq!(rec.plays.lock().unwrap()[1].0, t0 + Duration::from_millis(500));
        // Pad 37 zet na 1 tel pagina 1; de druk op tel 4 komt dus van pagina 1 (sample 1).
        rt.process(t0 + Duration::from_millis(2000));
        assert_eq!(rt.page, 1);
        assert_eq!(rec.plays.lock().unwrap().len(), 3);
        rt.stop(t0 + Duration::from_millis(2100), true);
        assert_eq!(rt.page, 0);
        assert!(rt.queue.is_empty());
    }
}
