//! De projectspeler: een eigen thread met één monotone klok (`Instant`).
//!
//! - Knoppen komen met hun tijdstempel binnen (rechtstreeks uit de MIDI-callback of van het scherm)
//!   en worden meteen verwerkt, los van de schermverversing.
//! - Geluid wordt sample-precies gepland via de audio-engine (`at`), lichten op hun eigen tijd.
//! - Automatisch spelen voert de originele arrangement-noten als knopdrukken door dezelfde
//!   verwerking als echte knoppen; Leren toont de originele tutorial als aanwijzingen.
//! - Originele lichtbestanden gebruiken het palet van de Launchpad: de paletnummers gaan
//!   onveranderd naar het apparaat; het scherm toont een benadering.

use super::executor::Clock;
use super::layout::note_to_pad;
pub use super::learn::LearnOptions;
use super::learn::{Step, steps};
use super::model::*;
use super::tempo::TempoMap;
use crate::audio::SongBuffer;
use crate::audio::engine::{Due, EngineRemote, GROUP_PROJECT_FIRST, GROUP_PROJECT_LAST, OWNER_PROJECT, PlayOpts};
use crate::device::palette::palette_rgb;
use crate::device::{DeviceLink, Frame, Pad, PadEvent, PaletteLayer, Rgb, TimedPadEvent};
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
const GUIDE_APPROACH: f64 = 1.2;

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
            Mode::Play => t!("Jij speelt", "You play"),
            Mode::Learn => t!("Leren", "Learn"),
            Mode::Autoplay => t!("Speelt vanzelf", "Playing by itself"),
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
    /// Dezelfde positie en lengte in seconden (met de tempowissels van de tijdlijn).
    pub seconds: f64,
    pub length_seconds: f64,
    pub frame: Frame,
    /// Naderende stippen voor de schermweergave (pad, voortgang, kleur).
    pub guide_dots: Vec<(Pad, f32, Rgb)>,
    /// Knop → verwerkt (ms), alleen echte en schermknoppen.
    pub input: Latency,
    pub audio_latency_ms: f64,
    pub sounds_started: u64,
    pub light_events: u64,
    pub samples_loaded: usize,
    pub samples_failed: Vec<String>,
    pub memory_mb: f64,
    pub load_ms: f64,
    /// Leren in de wachtstand: (huidige stap, aantal stappen).
    pub learn_step: Option<(usize, usize)>,
}

enum Cmd {
    Pad(PadEvent, Instant),
    Start(Mode),
    Learn(LearnOptions),
    Stop,
    Reset,
    /// Naar een pagina (met de muis, ook pagina's zonder paginaknop op de Launchpad).
    Page(usize),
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

    /// Instellingen voor Leren en Automatisch.
    pub fn set_learn(&self, o: LearnOptions) {
        let _ = self.cmd.send(Cmd::Learn(o));
    }

    pub fn reset(&self) {
        let _ = self.cmd.send(Cmd::Reset);
    }

    pub fn go_page(&self, page: usize) {
        let _ = self.cmd.send(Cmd::Page(page));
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
    let mut files = HashMap::new();
    let mut pitch_source = None::<(String, anyhow::Result<crate::audio::AudioData>)>;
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
        // Encode the pitch into the buffer once. Playback remains at the device rate, so
        // trim positions scale with the buffer and pad triggers need no real-time resampler.
        let render_rate = (f64::from(rate) * 2.0_f64.powf(-f64::from(s.transpose.clamp(-49.0, 49.0)) / 12.0)).round().max(1.0) as u32;
        // Met galm wordt alleen het fragment zelf bewerkt: de staart komt na het eind ervan.
        let tail = !s.reverb.is_empty() || !s.fx.is_empty();
        // Een gerenderde arrangementclip (Warp, lus, fades) wordt uit de hele bron opgebouwd.
        let trim = (render_rate != rate || tail || s.render.is_some()).then_some((s.start, s.end, s.source_rate));
        let key =
            (s.file.clone(), s.pan.to_bits(), render_rate, trim, if eq.is_empty() && !tail && s.render.is_none() { String::new() } else { format!("{eq:?}{:?}{:?}{:?}", s.reverb, s.fx, s.render) });
        if !files.contains_key(&key) {
            let decode = || {
                let path = super::archive::resolve_inside(dir, &s.file).ok_or_else(|| anyhow::anyhow!(t!("ongeldig pad", "invalid path")))?;
                crate::audio::decode_file(&path)
            };
            let uncached;
            let decoded = if trim.is_some() {
                // Hergebruik één bron voor opeenvolgende verschoven fragmenten, zonder alle
                // originele bronnen tegelijk in het geheugen te houden.
                if pitch_source.as_ref().is_none_or(|(file, _)| *file != s.file) {
                    pitch_source = Some((s.file.clone(), decode()));
                }
                &pitch_source.as_ref().unwrap().1
            } else {
                uncached = decode();
                &uncached
            };
            let buf = match decoded {
                Ok(a) => (|| {
                    let rendered;
                    let input = match trim {
                        // Warp, warpmarkers, tempowissels, lus en fades: vooraf op de bronfrequentie
                        // gerenderd; de transpositie volgt hieronder met de gewone resampling.
                        Some(_) if s.render.is_some() => {
                            let clip = s.render.as_ref().expect("gecontroleerd");
                            if clip.length > limits.max_sample_seconds {
                                failed.push(tf!("{} (te lang of geheugenlimiet bereikt)", "{} (too long or memory limit reached)", s.file));
                                return None;
                            }
                            let scale = 2f64.powf(f64::from(s.transpose.clamp(-49.0, 49.0)) / 12.0);
                            rendered = crate::audio::warp::render(&a.samples, a.sample_rate, clip, scale);
                            if rendered.is_empty() {
                                failed.push(tf!("{} (ongeldig fragment)", "{} (invalid section)", s.file));
                                return None;
                            }
                            &rendered[..]
                        }
                        Some((start, end, rate)) => {
                            let scale = f64::from(a.sample_rate) / f64::from(rate.max(1));
                            let start = (start as f64 * scale) as usize;
                            let end = ((end as f64 * scale).ceil() as usize).min(a.frames());
                            if start >= end {
                                failed.push(tf!("{} (ongeldig fragment)", "{} (invalid section)", s.file));
                                return None;
                            }
                            &a.samples[start * 2..end * 2]
                        }
                        None => &a.samples,
                    };
                    let duration = (input.len() / 2) as f64 / f64::from(a.sample_rate);
                    if duration > limits.max_sample_seconds || bytes.saturating_add((duration * f64::from(render_rate)).ceil() as u64 * 8) > limits.max_sample_memory {
                        failed.push(tf!("{} (te lang of geheugenlimiet bereikt)", "{} (too long or memory limit reached)", s.file));
                        return None;
                    }
                    let mut data = crate::audio::resample::resample_stereo(input, a.sample_rate, render_rate);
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
                    // Reverb uit de keten: vooraf berekend, de staart klinkt na het fragment uit.
                    for r in &s.reverb {
                        data = crate::audio::mastering::apply_reverb(&data, rate, r);
                    }
                    // Delay, Saturator, volumeverloop, groepseffecten en sends naar returns.
                    if !s.fx.is_empty() {
                        data = crate::audio::mastering::apply_chain(data, rate, &s.fx);
                    }
                    bytes += data.len() as u64 * 4;
                    Some(Arc::new(data))
                })(),
                Err(e) => {
                    failed.push(format!("{}: {e}", s.file));
                    None
                }
            };
            files.insert(key.clone(), buf);
        }
        let sound = files.get(&key).cloned().flatten().map(|buf| {
            let frames = buf.len() / 2;
            if trim.is_some() {
                return Sound { buf, start: 0, end: frames };
            }
            let scale = render_rate as f64 / s.source_rate.max(1) as f64;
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
    Audio(usize),
    Release(u8),
    /// Paginawissel uit de tijdlijn: alleen de gedeelde pagina.
    Page(usize),
    /// Paginawissel uit de automatisering van een paginagroep: (groep, pagina).
    GroupPage(usize, usize),
    /// Paginawissel door een pad (Kaskobi Auto Page): alle sporen samen, zoals een paginaknop.
    PageAll(usize),
    GuideOn(u8, u8),
    GuideOff(u8),
    End,
}

impl What {
    /// Drukken en paginawissels gaan met voorsprong naar de audio; aanwijzingen op de echte tijd.
    fn early(self) -> bool {
        matches!(self, What::Press(..) | What::Audio(_) | What::Release(_) | What::Page(_) | What::GroupPage(..) | What::PageAll(_))
    }
}

/// Lopend lichteffect: (paginagroep, pagina, noot, lichtclip).
type PlayKey = (usize, usize, u8, usize);
/// Een actie in de knoppen van een pad: (paginagroep, pagina, noot, index in `press`).
type ActionKey = (usize, usize, u8, usize);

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
    key: PlayKey,
    clip: usize,
    cursor: super::executor::Cursor,
    held: Vec<u8>,
    /// Nulpunt van de klok: de start van de clip, of bij `on_timeline` het begin van de tijdlijn.
    origin: Instant,
    /// Volgt de tempokaart van de lopende tijdlijn (originele lichtbestanden in Automatisch).
    on_timeline: bool,
    /// Tel waarop de clip begon (de cursor schuift bij elke herhaling op).
    start_beat: f64,
    /// Losgelaten tijdens een uit-golf: lampjes gaan één voor één uit.
    released: Option<Instant>,
    /// Lampjes die de uit-golf al heeft gedoofd.
    gone: Vec<u8>,
    /// Seconden per tel buiten de tijdlijn: het tempo bij de start van de clip (een Tempo
    /// Changer bij vrij spelen verandert alleen clips die daarna starten).
    spb: f64,
}

impl LightPlay {
    fn clock<'a>(&self, tempo: &'a TempoMap) -> Clock<'a> {
        Clock { origin: self.origin, spb: self.spb, tempo: self.on_timeline.then_some(tempo) }
    }

    /// Wanneer de uit-golf dit lampje dooft: aan het eind van de ronde waarin (of na) de golf
    /// het bereikt. Lampjes buiten de golf gaan meteen bij loslaten uit.
    fn off_at(&self, clip: &LightClip, note: u8, released: Instant, clock: &Clock) -> Instant {
        let Some(led) = clip.release_wave.iter().find(|l| l.note == note) else { return released };
        let tpb = f64::from(clip.ticks_per_beat.max(1));
        let period = f64::from(clip.repeat_ticks.unwrap_or(0).max(1));
        let reached = (clock.beat(released) - self.start_beat).max(0.0) * tpb + f64::from(led.delay);
        let phase = f64::from(led.phase);
        let rounds = ((reached - phase) / period).ceil().max(1.0);
        clock.time(self.start_beat + (phase + rounds * period) / tpb)
    }

    /// Laatste moment van de uit-golf: daarna is de clip helemaal uit.
    fn wave_end(&self, clip: &LightClip, released: Instant, clock: &Clock) -> Instant {
        clip.release_wave.iter().map(|l| self.off_at(clip, l.note, released, clock)).max().unwrap_or(released)
    }
}

struct Groups {
    map: HashMap<(usize, usize, i16), u8>,
    next: u8,
}

impl Groups {
    fn new() -> Self {
        Self { map: HashMap::new(), next: GROUP_PROJECT_FIRST }
    }

    /// Engine-groep voor een choke-groep (positief) of een losse pad (negatief) op een pagina van
    /// een paginagroep: (paginagroep, pagina, choke of pad).
    fn get(&mut self, key: (usize, usize, i16)) -> u8 {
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

/// Knipperen of pulseren van een lampje (Launchpad Programmer-modus). `leds`/`rgb` houden de
/// kleur die knippert of pulseert; bij knipperen staat hier de kleur waarmee hij afwisselt.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Fx {
    #[default]
    None,
    Pulse,
    Flash {
        /// De vorige kleur (zoals in `leds`) en of die pulseerde.
        under: u8,
        under_rgb: [u8; 3],
        under_pulse: bool,
    },
}

/// Helderheid van een pulserend lampje op tel `beat`: een golf van twee tellen, van vol naar
/// donker en terug (vorm benaderd; de hardware is niet nagemeten).
fn pulse_level(beat: f64) -> f64 {
    0.5 + 0.5 * (std::f64::consts::PI * beat).cos()
}

/// Laat een knipperend lampje in de eerste helft van elke tel de nieuwe kleur zien.
fn flash_on(beat: f64) -> bool {
    beat.rem_euclid(1.0) < 0.5
}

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
    /// Knipperen/pulseren per noot.
    fx: [Fx; 128],
    /// Begin van de tellen voor knipperen en pulseren buiten een arrangement (zoals de interne
    /// klok van de Launchpad) en het tijdstip van het laatst opgebouwde beeld.
    fx_epoch: Instant,
    now: Instant,
    guide: [u8; 128],
    dirty: bool,
    /// Ingedrukte noten: per noot de knoppen die de druk speelde, als (paginagroep, pagina).
    held: HashMap<u8, Vec<(usize, usize)>>,
    /// Aantal drukken per `Cycle`-actie.
    cycles: HashMap<ActionKey, usize>,
    /// Gekozen variant per `Select`-actie bij de laatste druk.
    selected: HashMap<ActionKey, usize>,
    /// Eigen pagina per paginagroep (`project.page_groups`) zolang Automatisch zijn automatisering
    /// volgt; `None` = de gedeelde pagina.
    group_pages: Vec<Option<usize>>,
    /// Er is met de hand van pagina gewisseld: in Ableton overschrijft dat de automatisering, dus
    /// volgen de groepen tot de volgende start de gedeelde pagina.
    pages_overridden: bool,
    /// Bezig met een Project Control-gebeurtenis (geen nieuwe gebeurtenis daarbinnen).
    in_control_event: bool,
    /// Drukken waarbij een paginagroep op een andere pagina stond dan de gedeelde (diagnose).
    own_page_presses: u32,
    groups: Groups,
    run_start: Option<Instant>,
    /// Tempokaart van de lopende tijdlijn (tellen ↔ seconden vanaf `run_start`); bij vrij spelen
    /// het vaste projecttempo.
    tempo: TempoMap,
    stopped_beat: Option<f64>,
    arrangement_held: [bool; 128],
    run_len: f64,
    page_notes: HashMap<u8, usize>,
    input: Latency,
    sounds_started: u64,
    light_events: u64,
    last_view: Instant,
    /// Drukken op een noot zonder knop op de huidige pagina: (pagina, noot) → aantal.
    /// In Automatisch wijst dit op een fout in de pagina- of notenindeling.
    unbound: HashMap<(usize, u8), u32>,
    /// Instellingen voor Leren en Automatisch.
    learn: LearnOptions,
    /// De lopende tijdlijn als stappen (Leren, en Automatisch voor de stip).
    steps: Vec<Step>,
    /// Paletkleur van de stip uit het project (gidskleur), anders wit.
    project_guide: u8,
    /// Wachtstand van de lopende Leren-sessie (vastgezet bij de start).
    wait: bool,
    /// Huidige stap in de wachtstand.
    step: usize,
    /// Noten van de huidige stap die sinds het begin van de stap gedrukt zijn.
    step_hits: Vec<u8>,
    /// Laatste verkeerde druk per noot (kort rood knipperen).
    wrong: [Option<Instant>; 128],
    /// Tempo bij vrij spelen (een Tempo Changer kan het met een druk veranderen).
    free_bpm: f64,
    /// Lopende tempo-overgang van een Tempo Changer bij vrij spelen.
    free_ramp: Option<FreeRamp>,
    /// Aantal tempowissels bij vrij spelen (diagnose).
    tempo_changes: u32,
}

/// Een tempo-overgang zoals Kaskobi's Tempo Changer (2020) hem maakt: na de vertraging telt een
/// teller per milliseconde; elke 50 ms en aan het eind zet de patch het tempo op
/// `from + (to − from) × verstreken / duur`.
#[derive(Clone, Copy, Debug, PartialEq)]
struct FreeRamp {
    from: f64,
    to: f64,
    start: Instant,
    ms: f64,
}

impl FreeRamp {
    /// Tempo op `now` en of de overgang klaar is.
    fn bpm_at(&self, now: Instant) -> Option<(f64, bool)> {
        let elapsed = now.checked_duration_since(self.start)?.as_secs_f64() * 1000.0;
        if self.ms <= 0.0 || elapsed >= self.ms {
            return Some((self.to, true));
        }
        let step = (elapsed / 50.0).floor() * 50.0;
        Some((self.from + (self.to - self.from) * step / self.ms, false))
    }

    /// De volgende tempostap.
    fn next_step(&self, now: Instant) -> Instant {
        let Some(elapsed) = now.checked_duration_since(self.start) else { return self.start };
        let ms = elapsed.as_secs_f64() * 1000.0;
        let next = (((ms / 50.0).floor() + 1.0) * 50.0).min(self.ms.max(0.0));
        self.start + Duration::from_secs_f64(next / 1000.0)
    }
}

/// Hoe lang een verkeerde pad rood knippert.
const WRONG_FLASH: Duration = Duration::from_millis(250);
/// Paletkleur van een verkeerde druk.
const WRONG_COLOR: u8 = 5;

impl Rt {
    pub fn new(project: Arc<Project>, sounds: Vec<Option<Sound>>, out: Option<Box<dyn AudioOut>>, link: Option<DeviceLink>, view: Arc<Mutex<View>>, waker: Arc<dyn Fn() + Send + Sync>) -> Self {
        let page_notes = project.page_buttons.iter().map(|b| (b.note, b.page)).collect();
        let group_pages = vec![None; project.page_groups.len()];
        let tempo = TempoMap::constant(project.bpm);
        let project_bpm = project.bpm;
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
            fx: [Fx::None; 128],
            fx_epoch: Instant::now(),
            now: Instant::now(),
            guide: [0; 128],
            dirty: true,
            held: HashMap::new(),
            cycles: HashMap::new(),
            selected: HashMap::new(),
            group_pages,
            pages_overridden: false,
            in_control_event: false,
            own_page_presses: 0,
            groups: Groups::new(),
            run_start: None,
            tempo,
            stopped_beat: None,
            arrangement_held: [false; 128],
            run_len: 0.0,
            page_notes,
            input: Latency::default(),
            sounds_started: 0,
            light_events: 0,
            last_view: Instant::now(),
            unbound: HashMap::new(),
            learn: LearnOptions::default(),
            steps: Vec::new(),
            project_guide: 3,
            wait: false,
            step: 0,
            step_hits: Vec::new(),
            wrong: [None; 128],
            free_bpm: project_bpm,
            free_ramp: None,
            tempo_changes: 0,
        }
    }

    /// Instellingen voor Leren en Automatisch; het beeld volgt meteen. De wachtstand geldt vanaf
    /// de volgende start, zodat een lopende sessie niet halverwege van vorm verandert.
    pub fn set_learn(&mut self, o: LearnOptions) {
        self.learn = o;
        self.dirty = true;
    }

    /// Wachtstand: (huidige stap, aantal stappen).
    pub fn learn_progress(&self) -> Option<(usize, usize)> {
        (self.mode == Mode::Learn && self.wait).then_some((self.step, self.steps.len()))
    }

    /// Kleur van de huidige stip: eigen keuze, anders die van het project.
    fn guide_color(&self) -> u8 {
        self.learn.guide_color.unwrap_or(self.project_guide)
    }

    /// Wachtstand: de druk tegen de huidige stap houden (vóór de gewone verwerking).
    fn check_step(&mut self, note: u8, at: Instant) {
        let Some(step) = self.steps.get(self.step) else { return };
        if step.notes.contains(&note) {
            if !self.step_hits.contains(&note) {
                self.step_hits.push(note);
            }
        } else if self.learn.wrong_flash {
            self.wrong[note as usize & 0x7F] = Some(at);
        }
        self.dirty = true;
    }

    /// Wachtstand: na de druk de volgende stap als de huidige compleet is.
    fn advance_step(&mut self) {
        let Some(step) = self.steps.get(self.step) else { return };
        if !step.notes.iter().all(|n| self.step_hits.contains(n)) {
            return;
        }
        self.step += 1;
        self.step_hits.clear();
        self.dirty = true;
        match self.steps.get(self.step).map(|s| s.page) {
            Some(Some(page)) => self.set_page(page),
            Some(None) => {}
            None => self.end_run(),
        }
    }

    /// Einde van een tijdlijn (Leren of Automatisch).
    fn end_run(&mut self) {
        self.run_start = None;
        self.wait = false;
        self.mode = Mode::Play;
        self.dirty = true;
    }

    /// Huidige pagina.
    pub(super) fn page(&self) -> usize {
        self.page
    }

    /// Direct naar een pagina (diagnose: elke pagina aflopen).
    pub(super) fn jump_page(&mut self, page: usize) {
        self.set_page_all(page);
    }

    /// Pagina van een paginagroep (0 = gedeeld).
    fn group_page(&self, group: usize) -> usize {
        match group {
            0 => self.page,
            g => self.group_pages.get(g - 1).copied().flatten().unwrap_or(self.page),
        }
    }

    /// (gestarte klanken, lichtgebeurtenissen).
    pub(super) fn counters(&self) -> (u64, u64) {
        (self.sounds_started, self.light_events)
    }

    /// Drukken waarbij een paginagroep een eigen pagina had.
    pub(super) fn own_page_presses(&self) -> u32 {
        self.own_page_presses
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

    /// Seconden per tel buiten de tijdlijn: het projecttempo, of wat een Tempo Changer bij vrij
    /// spelen heeft gezet.
    fn spb(&self) -> f64 {
        60.0 / self.free_bpm.max(1.0)
    }

    /// Een Tempo Changer bij vrij spelen: het tempo begint na `delay_ms` naar `bpm` te lopen.
    fn start_tempo_change(&mut self, bpm: f64, ramp_ms: f64, delay_ms: f64, at: Instant) {
        if !bpm.is_finite() {
            return;
        }
        let start = at + Duration::from_secs_f64((delay_ms.max(0.0) / 1000.0).min(600.0));
        self.free_ramp = Some(FreeRamp { from: self.free_bpm, to: bpm.clamp(20.0, 999.0), start, ms: ramp_ms.clamp(0.0, 600_000.0) });
        self.tick_free_tempo(at);
    }

    /// De lopende tempo-overgang bijwerken (in stappen van 50 ms).
    fn tick_free_tempo(&mut self, now: Instant) {
        let Some(ramp) = self.free_ramp else { return };
        let Some((bpm, done)) = ramp.bpm_at(now) else { return };
        if done {
            self.free_ramp = None;
        }
        self.set_free_bpm(bpm, now);
    }

    /// Nieuw tempo bij vrij spelen. De tellen van knipperen en pulseren lopen zonder sprong door.
    fn set_free_bpm(&mut self, bpm: f64, now: Instant) {
        if (bpm - self.free_bpm).abs() < 1e-9 {
            return;
        }
        let beat = self.fx_beat_at(now);
        self.free_bpm = bpm;
        let back = Duration::from_secs_f64((beat * self.spb()).abs().min(1e7));
        let epoch = if beat >= 0.0 { now.checked_sub(back) } else { now.checked_add(back) };
        if let Some(epoch) = epoch {
            self.fx_epoch = epoch;
        }
        self.tempo_changes += 1;
        self.dirty = true;
    }

    /// Tel van de lopende tijdlijn op tijdstip `at` (met tempowissels; negatief vóór de start).
    fn beat_since(&self, start: Instant, at: Instant) -> f64 {
        let secs = if at >= start { at.duration_since(start).as_secs_f64() } else { -start.duration_since(at).as_secs_f64() };
        self.tempo.beat_at(secs)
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
                    Ok(Cmd::Learn(o)) => {
                        self.set_learn(o);
                        self.flush_view(Instant::now(), true);
                    }
                    Ok(Cmd::Stop) => self.stop(Instant::now(), false),
                    Ok(Cmd::Reset) => self.stop(Instant::now(), true),
                    Ok(Cmd::Page(page)) => {
                        self.set_page_all(page);
                        self.flush_view(Instant::now(), true);
                    }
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
        self.arrangement_held[usize::from(note & 127)] = false;
        let waiting = self.mode == Mode::Learn && self.wait;
        if waiting {
            self.check_step(note, at);
            // Een verkeerde paginaknop wisselt niet: anders spelen de goede pads daarna de klanken
            // van een andere pagina.
            if self.page_notes.contains_key(&note) && !self.steps.get(self.step).is_some_and(|s| s.notes.contains(&note)) {
                return;
            }
        }
        self.press_binding(note, velocity, at);
        if waiting {
            self.advance_step();
        }
    }

    /// Project Control-acties uitvoeren die bij deze knop of gebeurtenis horen. Geeft `true` als er
    /// minstens één was.
    fn run_controls(&mut self, hit: impl Fn(&ProjectControl) -> bool, at: Instant, allow_transport: bool) -> bool {
        let mut any = false;
        let (mut stop_lights, mut reset_cycles, mut stop_transport, mut page) = (false, false, false, None);
        let (mut start_transport, mut toggle_transport) = (false, false);
        for control in self.project.controls.iter().filter(|c| hit(c)) {
            any = true;
            stop_lights |= control.stop_lights;
            reset_cycles |= control.reset_cycles;
            stop_transport |= control.stop_transport && allow_transport;
            start_transport |= control.start_transport && allow_transport;
            toggle_transport |= control.toggle_transport && allow_transport;
            page = control.reset_page.or(page);
        }
        // Omschakelen kijkt naar de stand vóór deze druk (`is_playing` in de patch).
        let running = self.transport_running();
        if stop_transport || toggle_transport && running {
            self.stop_transport(at);
        } else if start_transport || toggle_transport {
            self.start_transport(at);
        }
        if stop_lights {
            self.clear_effect_lights();
        }
        if reset_cycles {
            self.cycles.clear();
        }
        // "Reset To Page" vóór de gewone binding: de knop speelt daarna op de nieuwe pagina
        // (aanname; de volgorde in Ableton is niet gemeten).
        if let Some(p) = page {
            self.set_page_all(p);
        }
        any
    }

    /// Acties van Project Control die bij een gebeurtenis horen (afspelen, paginawissel).
    fn control_event(&mut self, event: ControlEvent, at: Instant) {
        if self.in_control_event || !self.project.controls.iter().any(|c| c.event.is_some()) {
            return;
        }
        // Een paginasprong uit een paginawissel-actie mag niet opnieuw een paginawissel-actie starten.
        self.in_control_event = true;
        let matches = |e: Option<ControlEvent>| match (e, event) {
            (Some(ControlEvent::PlaybackStartStop), ControlEvent::PlaybackStart | ControlEvent::PlaybackStop) => true,
            (Some(e), ev) => e == ev,
            (None, _) => false,
        };
        // Afspelen stoppen bij het starten of stoppen zelf zou zichzelf opheffen: alleen bij paginawissels.
        self.run_controls(|c| matches(c.event), at, event == ControlEvent::PageChange);
        self.in_control_event = false;
    }

    fn press_binding(&mut self, note: u8, velocity: u8, at: Instant) {
        let controlled = self.run_controls(|c| c.event.is_none() && c.note == note, at, true);
        if let Some(&page) = self.page_notes.get(&note) {
            self.set_page_all(page);
            return;
        }
        // Elke paginagroep op zijn eigen pagina (zonder groepen: alleen de gedeelde knoppen).
        let project = self.project.clone();
        if self.group_pages.iter().any(|p| p.is_some_and(|p| p != self.page)) {
            self.own_page_presses += 1;
        }
        let mut pressed = Vec::new();
        for group in 0..=project.page_groups.len() {
            let page = self.group_page(group);
            if let Some(b) = project.group_binding(group, page, note) {
                pressed.push((group, b));
            }
        }
        if pressed.is_empty() {
            if !controlled {
                *self.unbound.entry((self.page, note)).or_insert(0) += 1;
            }
            return;
        }
        self.held.insert(note, pressed.iter().map(|(g, b)| (*g, b.page)).collect());
        for (group, b) in pressed {
            for (i, a) in b.press.iter().enumerate() {
                match a {
                    Action::Cycle { variants } if !variants.is_empty() => {
                        let n = self.cycles.entry((group, b.page, note, i)).or_insert(0);
                        let pick = *n % variants.len();
                        *n += 1;
                        for v in &variants[pick] {
                            self.act(group, b, v, note, velocity, at);
                        }
                    }
                    Action::Select { automation, values, variants } if !variants.is_empty() => {
                        let value = self.automation_value(*automation, at).round() as i64;
                        let pick = values.iter().position(|v| *v == value).unwrap_or(0).min(variants.len() - 1);
                        self.selected.insert((group, b.page, note, i), pick);
                        for v in &variants[pick] {
                            self.act(group, b, v, note, velocity, at);
                        }
                    }
                    a => self.act(group, b, a, note, velocity, at),
                }
            }
        }
    }

    /// Waarde van een automatiseringslijn op tijdstip `at`: in Automatisch en Leren op de tel van
    /// de tijdlijn, bij vrij spelen de beginwaarde (er loopt dan geen arrangement).
    fn automation_value(&self, automation: usize, at: Instant) -> f64 {
        let Some(a) = self.project.automations.get(automation) else { return 0.0 };
        match self.run_start {
            // Een kleine marge: een wissel op precies de tel van de druk telt mee, ook met afronding.
            Some(start) => a.value_at(self.beat_since(start, at).max(0.0) + 1e-4),
            None => self.stopped_beat.map_or(a.initial, |beat| a.value_at(beat + 1e-4)),
        }
    }

    /// Eén eenvoudige actie uitvoeren (geen `Cycle`).
    fn act(&mut self, group: usize, b: &Binding, a: &Action, note: u8, velocity: u8, at: Instant) {
        match *a {
            Action::PlaySample { sample } => self.play_sample(group, b, sample, velocity, at),
            Action::StartLight { clip } => self.start_light((group, b.page, note, clip), clip, at),
            Action::StopLight { clip } => self.stop_light((group, b.page, note, clip)),
            Action::SetPage { page: to, delay } => {
                let when = at + Duration::from_secs_f64(delay.seconds(self.free_bpm).clamp(0.0, 600.0));
                self.push(when, What::PageAll(to));
            }
            // In Automatisch en Leren staat het resultaat al in de tempokaart van het arrangement.
            Action::SetTempo { bpm, ramp_ms, delay_ms } => {
                if self.mode == Mode::Play && self.run_start.is_none() && !self.wait {
                    self.start_tempo_change(bpm, ramp_ms, delay_ms, at);
                }
            }
            Action::Cycle { .. } | Action::Select { .. } => {}
        }
    }

    /// De acties die bij de laatste druk echt gespeeld zijn (bij `Cycle` de gekozen variant).
    fn last_pressed<'b>(&self, group: usize, b: &'b Binding) -> Vec<&'b Action> {
        let mut out = Vec::new();
        for (i, a) in b.press.iter().enumerate() {
            match a {
                Action::Cycle { variants } if !variants.is_empty() => {
                    let n = self.cycles.get(&(group, b.page, b.note, i)).copied().unwrap_or(1).max(1);
                    out.extend(variants[(n - 1) % variants.len()].iter());
                }
                Action::Select { variants, .. } if !variants.is_empty() => {
                    let pick = self.selected.get(&(group, b.page, b.note, i)).copied().unwrap_or(0).min(variants.len() - 1);
                    out.extend(variants[pick].iter());
                }
                a => out.push(a),
            }
        }
        out
    }

    pub fn release(&mut self, note: u8, at: Instant) {
        self.arrangement_held[usize::from(note & 127)] = false;
        let project = self.project.clone();
        let repeats: Vec<_> = self.plays.iter().filter(|p| p.key.2 == note && project.lights[p.clip].repeat_ticks.is_some()).map(|p| p.key).collect();
        for key in repeats {
            // Met een uit-golf loopt de lus per lampje nog door tot de golf het bereikt.
            match self.plays.iter_mut().find(|p| p.key == key) {
                Some(p) if !project.lights[p.clip].release_wave.is_empty() => {
                    p.released.get_or_insert(at);
                }
                _ => self.stop_light(key),
            }
        }
        // Loslaten hoort bij de knoppen van de druk, ook als de pagina intussen wisselde.
        let Some(pressed) = self.held.remove(&note) else { return };
        for (group, page) in pressed {
            let Some(b) = project.group_binding(group, page, note) else { continue };
            for a in self.last_pressed(group, b) {
                if let Action::PlaySample { sample } = *a
                    && let Some(s) = project.samples.get(sample)
                    && s.gate
                {
                    let g = self.group(group, b);
                    if let Some(out) = &self.out {
                        out.release(at, g, (s.fade_out_ms / 1000.0).clamp(0.002, 10.0));
                    }
                }
            }
            for a in b.release.iter().flat_map(Action::flat) {
                self.act(group, b, a, note, 100, at);
            }
        }
    }

    fn group(&mut self, page_group: usize, b: &Binding) -> u8 {
        let key = if b.choke > 0 { (page_group, b.page, b.choke as i16) } else { (page_group, b.page, -(b.note as i16) - 1) };
        self.groups.get(key)
    }

    fn play_sample(&mut self, page_group: usize, b: &Binding, sample: usize, velocity: u8, at: Instant) {
        let (Some(s), Some(Some(sound))) = (self.project.samples.get(sample), self.sounds.get(sample)) else { return };
        let vel = 1.0 - s.vel_to_vol * (1.0 - velocity as f32 / 127.0);
        let gain = (s.gain * vel).clamp(0.0, 4.0);
        let looped = s.looped;
        let sound = sound.clone();
        let g = self.group(page_group, b);
        let opts = PlayOpts { slot: 255, start: sound.start, end: sound.end, gain, choke: Some(g), group: g, looped, main: false, bus: crate::audio::fx::BUS_PROJECT, join: 0, lock: None, sync: None };
        if let Some(out) = &self.out {
            out.play(at, opts, sound.buf);
        }
        self.sounds_started += 1;
    }

    fn play_arrangement_audio(&mut self, sample: usize, at: Instant) {
        let (Some(s), Some(Some(sound))) = (self.project.samples.get(sample), self.sounds.get(sample)) else { return };
        let group = crate::audio::engine::GROUP_PROJECT_ARRANGEMENT;
        let opts = PlayOpts { gain: s.gain, bus: crate::audio::fx::BUS_PROJECT, ..PlayOpts::one_shot(255, sound.start, sound.end, group) };
        if let Some(out) = &self.out {
            out.play(at, opts, sound.buf.clone());
        }
        self.sounds_started += 1;
    }

    /// Een lopend lichteffect stoppen en zijn lampjes uit (zoals een MIDI-flush).
    fn stop_light(&mut self, key: PlayKey) {
        if let Some(i) = self.plays.iter().position(|p| p.key == key) {
            let old = self.plays.remove(i);
            let depth = self.project.lights.get(old.clip).and_then(|c| c.depth);
            for n in old.held {
                self.fx[n as usize & 0x7F] = Fx::None;
                put_led(&mut self.leds, &mut self.rgb, &mut self.layers, n as usize & 0x7F, depth, 0, [0; 3]);
            }
            self.dirty = true;
        }
    }

    fn start_light(&mut self, key: PlayKey, clip: usize, at: Instant) {
        let Some(group) = self.project.lights.get(clip).map(|c| c.choke_group) else { return };
        if let Some(group) = group {
            let replaced: Vec<_> = self.plays.iter().filter(|p| self.project.lights[p.clip].choke_group == Some(group)).map(|p| p.key).collect();
            for old in replaced {
                self.stop_light(old);
            }
        } else {
            // Opnieuw starten: eerst de lampjes van de vorige keer uit.
            self.stop_light(key);
        }
        let c = &self.project.lights[clip];
        // Originele lichtbestanden lopen in tellen: tijdens een tijdlijn met tempowissels volgen
        // ze de tempokaart vanaf de tel van de druk. Anders een vast tempo vanaf de druk.
        let (origin, on_timeline, start_beat) = match self.run_start {
            Some(run) if c.follows_tempo && self.tempo.varies() => (run, true, self.beat_since(run, at)),
            _ => (at, false, 0.0),
        };
        let cursor = super::executor::Cursor::new(c, start_beat);
        // Tellen volgen een tempo dat een Tempo Changer bij vrij spelen zette; vaste tijden
        // (milliseconden, op het projecttempo omgerekend) niet.
        let spb = if c.follows_tempo { self.spb() } else { 60.0 / self.project.bpm.max(1.0) };
        self.plays.push(LightPlay { key, clip, cursor, held: Vec::new(), origin, on_timeline, start_beat, released: None, gone: Vec::new(), spb });
    }

    fn set_page(&mut self, page: usize) {
        if page < self.project.pages.len() && page != self.page {
            self.page = page;
            self.dirty = true;
            self.control_event(ControlEvent::PageChange, Instant::now());
        }
    }

    /// Met de hand (paginaknop of Auto Page): alle sporen naar deze pagina. Net als een handmatige
    /// wijziging in Ableton zet dat de pagina-automatisering van de groepen buiten werking.
    fn set_page_all(&mut self, page: usize) {
        if page >= self.project.pages.len() {
            return;
        }
        self.set_page(page);
        if self.group_pages.iter().any(Option::is_some) {
            self.group_pages.fill(None);
            self.dirty = true;
        }
        self.pages_overridden = true;
    }

    /// Paginawissel uit de automatisering van een paginagroep (1..).
    fn set_group_page(&mut self, group: usize, page: usize) {
        if self.pages_overridden || page >= self.project.pages.len() {
            return;
        }
        if let Some(slot) = group.checked_sub(1).and_then(|i| self.group_pages.get_mut(i)) {
            *slot = Some(page);
        }
    }

    pub fn start(&mut self, mode: Mode, now: Instant) {
        self.begin(mode, now, LEAD_IN, true);
    }

    /// Loopt er een tijdlijn (Ableton: speelt het transport)?
    fn transport_running(&self) -> bool {
        self.run_start.is_some() || self.wait
    }

    /// Project Control "afspelen starten": zoals Ableton's `start_playing` het arrangement vanaf
    /// het begin (de invoegmarkering is in PadPlay altijd het begin), zonder voorloop en zonder de
    /// lichten, tellers, ingedrukte knoppen of klanken te wissen. Loopt er al iets, dan gebeurt er
    /// niets (aanname, niet in Ableton gemeten).
    fn start_transport(&mut self, at: Instant) {
        if self.transport_running() || self.project.timeline(TimelineKind::Performance).or(self.project.timeline(TimelineKind::Tutorial)).is_none() {
            return;
        }
        self.begin(Mode::Autoplay, at, Duration::ZERO, false);
    }

    /// `fresh`: eerst alles stoppen en terugzetten (de startknop van de speler); anders loopt wat
    /// al speelt door (Project Control).
    fn begin(&mut self, mode: Mode, now: Instant, lead_in: Duration, fresh: bool) {
        if fresh {
            self.stop(now, true);
        } else {
            self.stopped_beat = None;
            self.pages_overridden = false;
            self.steps.clear();
        }
        self.mode = mode;
        let t0 = now + lead_in;
        let timeline = match mode {
            Mode::Play => None,
            Mode::Autoplay => self.project.timeline(TimelineKind::Performance).or(self.project.timeline(TimelineKind::Tutorial)),
            Mode::Learn => self.project.timeline(TimelineKind::Tutorial).or(self.project.timeline(TimelineKind::Performance)).filter(|t| !t.notes.is_empty()),
        };
        self.tempo = timeline.map_or_else(|| TempoMap::constant(self.project.bpm), |t| t.tempo_map(self.project.bpm));
        let tempo = self.tempo.clone();
        let at = |beat: f64| t0 + Duration::from_secs_f64(tempo.seconds_at(beat).max(0.0));
        match mode {
            Mode::Play => {}
            Mode::Autoplay => {
                let Some(t) = self.project.timeline(TimelineKind::Performance).or(self.project.timeline(TimelineKind::Tutorial)).cloned() else { return };
                self.page = t.start_page.min(self.project.pages.len().saturating_sub(1));
                for c in &t.page_changes {
                    self.push(at(c.beat), What::Page(c.page));
                }
                // Alleen de uitvoering heeft paginagroepen (de automatisering van het arrangement).
                if t.kind == TimelineKind::Performance {
                    let project = self.project.clone();
                    for (i, g) in project.page_groups.iter().enumerate() {
                        self.group_pages[i] = Some(g.start_page.min(project.pages.len().saturating_sub(1)));
                        for c in &g.page_changes {
                            self.push(at(c.beat), What::GroupPage(i + 1, c.page));
                        }
                    }
                }
                for n in &t.notes {
                    self.push(at(n.beat), What::Press(n.note, n.velocity));
                    self.push(at(n.beat + n.len.max(0.01)), What::Release(n.note));
                }
                // Voor de stip bij Automatisch.
                self.steps = steps(&t);
                self.project_guide = t.guide_color.unwrap_or(3);
                for a in &t.audio {
                    self.push(at(a.beat), What::Audio(a.sample));
                }
                self.run_len = t.length_beats();
                self.push(at(self.run_len + 4.0), What::End);
                self.run_start = Some(t0);
            }
            Mode::Learn => {
                let Some(t) = self.project.timeline(TimelineKind::Tutorial).or(self.project.timeline(TimelineKind::Performance)).filter(|t| !t.notes.is_empty()).cloned() else { return };
                self.page = t.start_page.min(self.project.pages.len().saturating_sub(1));
                // Gidskleur uit het project; anders een rustige standaardkleur van PadPlay (wit).
                // De eigen stipkleur uit de instellingen gaat er bij het tekenen overheen.
                self.project_guide = t.guide_color.unwrap_or(3);
                self.steps = steps(&t);
                self.run_len = t.length_beats();
                if self.learn.wait {
                    // Wacht op mij: geen klok, de stappen gaan door met de juiste drukken.
                    self.wait = true;
                    self.step = 0;
                    self.step_hits.clear();
                    if let Some(Some(page)) = self.steps.first().map(|s| s.page) {
                        self.set_page(page);
                    }
                } else {
                    let color = self.project_guide;
                    for n in &t.notes {
                        self.push(at(n.beat), What::GuideOn(n.note, color));
                        self.push(at(n.beat + n.len.max(0.05)), What::GuideOff(n.note));
                    }
                    self.push(at(self.run_len + 2.0), What::End);
                    self.run_start = Some(t0);
                }
            }
        }
        if self.run_start.is_some() || self.wait {
            self.control_event(ControlEvent::PlaybackStart, t0);
        }
        self.dirty = true;
    }

    fn clear_effect_lights(&mut self) {
        self.plays.clear();
        self.leds.fill(0);
        self.rgb.fill([0; 3]);
        self.fx.fill(Fx::None);
        self.layers.clear();
        self.dirty = true;
    }

    fn transport_stop_note(&self, note: u8) -> bool {
        self.project.controls.iter().any(|c| c.event.is_none() && c.note == note && (c.stop_transport || c.start_transport || c.toggle_transport))
    }

    fn can_schedule_early(&self, what: What) -> bool {
        what.early() && !matches!(what, What::Press(note, _) if self.transport_stop_note(note))
    }

    /// Ableton's transportstop: haal de tijdlijn weg en laat het arrangement los. Vrij
    /// gespeelde noten en de aparte resetfuncties voor effecten en tellers blijven onafhankelijk.
    fn stop_transport(&mut self, at: Instant) {
        if self.mode == Mode::Play {
            return;
        }
        self.stopped_beat = self.run_start.map(|start| self.beat_since(start, at).max(0.0));
        self.queue.clear();
        if let Some(out) = &self.out
            && self.mode == Mode::Autoplay
        {
            out.cancel();
            out.release(at, crate::audio::engine::GROUP_PROJECT_ARRANGEMENT, 0.04);
        }
        for (note, held) in std::mem::replace(&mut self.arrangement_held, [false; 128]).into_iter().enumerate() {
            if held {
                self.release(note as u8, at);
            }
        }
        self.guide.fill(0);
        self.steps.clear();
        self.step_hits.clear();
        self.wrong.fill(None);
        let was_running = self.run_start.is_some() || self.wait;
        self.end_run();
        if was_running {
            self.control_event(ControlEvent::PlaybackStop, at);
        }
    }

    /// Alles stil en uit. `reset` zet ook de pagina terug naar het begin.
    pub fn stop(&mut self, now: Instant, reset: bool) {
        self.queue.clear();
        if let Some(out) = &self.out {
            out.cancel();
            if self.mode == Mode::Autoplay {
                out.release(now, crate::audio::engine::GROUP_PROJECT_ARRANGEMENT, 0.04);
            }
            for g in self.groups.all() {
                out.release(now, g, 0.04);
            }
        }
        self.clear_effect_lights();
        self.guide = [0; 128];
        self.steps.clear();
        self.wait = false;
        self.step = 0;
        self.step_hits.clear();
        self.wrong = [None; 128];
        self.held.clear();
        self.arrangement_held.fill(false);
        self.stopped_beat = None;
        self.group_pages.fill(None);
        self.pages_overridden = false;
        if reset {
            self.cycles.clear();
            // Opnieuw beginnen: weer het projecttempo.
            self.free_ramp = None;
            self.set_free_bpm(self.project.bpm, now);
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
        self.now = now;
        while let Some(top) = self.queue.peek().copied() {
            let due = if self.can_schedule_early(top.what) { top.at <= now + LOOKAHEAD } else { top.at <= now };
            if !due {
                break;
            }
            self.queue.pop();
            match top.what {
                What::Press(n, v) => {
                    self.press(n, v, top.at);
                    self.arrangement_held[usize::from(n & 127)] = self.mode == Mode::Autoplay && self.held.contains_key(&n);
                }
                What::Audio(sample) => self.play_arrangement_audio(sample, top.at),
                What::Release(n) => {
                    if self.arrangement_held[usize::from(n & 127)] {
                        self.release(n, top.at);
                    }
                }
                What::Page(p) => self.set_page(p),
                What::GroupPage(g, p) => self.set_group_page(g, p),
                What::PageAll(p) => self.set_page_all(p),
                What::GuideOn(n, c) => {
                    self.guide[n as usize & 0x7F] = c;
                    self.dirty = true;
                }
                What::GuideOff(n) => {
                    self.guide[n as usize & 0x7F] = 0;
                    self.dirty = true;
                }
                What::End => self.end_run(),
            }
        }
        self.tick_free_tempo(now);
        self.advance_lights(now);
        // Uitgedoofd rood knipperen: één keer opnieuw tekenen, zodat ook de Launchpad het uitzet.
        for w in self.wrong.iter_mut() {
            if w.is_some_and(|w| now.saturating_duration_since(w) >= WRONG_FLASH) {
                *w = None;
                self.dirty = true;
            }
        }
        // Knipperen en pulseren veranderen het beeld ook zonder nieuwe gebeurtenis.
        if self.animating() {
            self.dirty = true;
        }
        self.flush_view(now, false);
    }

    /// Knippert of pulseert er een lampje (ook kort rood na een verkeerde druk), of loopt er een
    /// stip mee in de tijd?
    fn animating(&self) -> bool {
        self.fx.iter().any(|f| *f != Fx::None)
            || self.wrong.iter().any(Option::is_some)
            || (self.mode == Mode::Learn || self.mode == Mode::Autoplay && self.learn.guide_auto) && self.run_start.is_some()
    }

    /// Tel van de lopende tijdlijn (negatief tijdens het aftellen).
    fn run_beat(&self) -> Option<f64> {
        Some(self.beat_since(self.run_start?, self.now))
    }

    fn learn_approach(&self) -> Option<(&Step, f64)> {
        if self.mode != Mode::Learn || self.wait {
            return None;
        }
        let beat = self.run_beat()?;
        let step = self.steps.get(self.steps.partition_point(|s| s.beat <= beat))?;
        let dt = self.tempo.seconds_at(step.beat) - self.tempo.seconds_at(beat);
        (dt <= GUIDE_APPROACH).then_some((step, dt))
    }

    fn approach_color(&self, dt: f64) -> Rgb {
        let base = palette_rgb(self.guide_color());
        self.learn.guide_colors.color(dt, GUIDE_APPROACH, base, base)
    }

    /// Paletkleuren van de huidige en de volgende stip per noot (0 = geen).
    fn guides(&self) -> ([u8; 128], [u8; 128]) {
        let mut cur = [0u8; 128];
        let mut next = [0u8; 128];
        let color = self.guide_color();
        let (now_step, next_step): (Option<&Step>, Option<&Step>) = match self.mode {
            Mode::Learn if self.wait => (self.steps.get(self.step), self.steps.get(self.step + 1)),
            Mode::Learn => {
                for (c, &g) in cur.iter_mut().zip(self.guide.iter()) {
                    if g > 0 {
                        *c = color;
                    }
                }
                let beat = self.run_beat().unwrap_or(0.0);
                // Overlap met de brandende stip valt hieronder weg (`cur` gaat voor).
                (None, self.steps.iter().find(|s| s.beat > beat))
            }
            Mode::Autoplay if self.learn.guide_auto => match self.run_beat() {
                Some(beat) => {
                    // De laatst begonnen stap; tijdens het aftellen de eerste.
                    let i = self.steps.iter().rposition(|s| s.beat <= beat).unwrap_or(0);
                    (self.steps.get(i), self.steps.get(i + 1))
                }
                None => (None, None),
            },
            _ => (None, None),
        };
        for &n in now_step.map(|s| s.notes.as_slice()).unwrap_or(&[]) {
            cur[n as usize & 0x7F] = color;
        }
        if let (Some(c), Some(s)) = (self.learn.next_color, next_step) {
            for &n in &s.notes {
                let i = n as usize & 0x7F;
                if cur[i] == 0 {
                    next[i] = c;
                }
            }
        }
        (cur, next)
    }

    /// Tellen voor knipperen en pulseren: in een arrangement vanaf het begin (zoals de MIDI-klok
    /// uit Ableton), anders vanaf het openen van het project (de interne klok, op projecttempo).
    fn fx_beat(&self) -> f64 {
        if let Some(start) = self.run_start {
            return self.beat_since(start, self.now);
        }
        self.fx_beat_at(self.now)
    }

    /// Tel van de interne klok (buiten een arrangement) op `t`.
    fn fx_beat_at(&self, t: Instant) -> f64 {
        let epoch = self.fx_epoch;
        if t >= epoch { t.duration_since(epoch).as_secs_f64() / self.spb() } else { -(epoch.duration_since(t).as_secs_f64() / self.spb()) }
    }

    fn advance_lights(&mut self, now: Instant) {
        let project = self.project.clone();
        let tempo = self.tempo.clone();
        let mut i = 0;
        while i < self.plays.len() {
            let p = &mut self.plays[i];
            let clip = &project.lights[p.clip];
            let clock = p.clock(&tempo);
            // Lampjes die deze clip overneemt van andere clips van dezelfde pad.
            let mut taken: Vec<u8> = Vec::new();
            while let Some(e) = p.cursor.take_due(clip, now, &clock) {
                // Door de uit-golf gedoofd: blijft uit.
                if p.gone.contains(&e.note) {
                    continue;
                }
                if clip.takes_over && !taken.contains(&e.note) {
                    taken.push(e.note);
                }
                let n = e.note as usize & 0x7F;
                let (color, c) = match e.rgb {
                    Some(c) if c != [0, 0, 0] => (RGB_LED, c),
                    Some(_) => (0, [0; 3]),
                    None => (e.color & 0x7F, [0; 3]),
                };
                // Knipperen en pulseren gelden voor licht dat rechtstreeks naar de Launchpad gaat;
                // in een Depths-laag telt alleen de kleur.
                self.fx[n] = match (e.mode, color, clip.depth) {
                    (_, 0, _) | (_, _, Some(_)) | (LightMode::Static, _, _) => Fx::None,
                    (LightMode::Pulse, _, None) => Fx::Pulse,
                    (LightMode::Flash, _, None) => match self.fx[n] {
                        // Opnieuw knipperen: blijft afwisselen met dezelfde onderliggende kleur.
                        flash @ Fx::Flash { .. } => flash,
                        fx => Fx::Flash { under: self.leds[n], under_rgb: self.rgb[n], under_pulse: fx == Fx::Pulse },
                    },
                };
                put_led(&mut self.leds, &mut self.rgb, &mut self.layers, n, clip.depth, color, c);
                if color != 0 {
                    if !p.held.contains(&e.note) {
                        p.held.push(e.note);
                    }
                } else {
                    p.held.retain(|n| *n != e.note);
                }
                self.light_events += 1;
                self.dirty = true;
            }
            // Overgenomen lampjes (uit-golf van een Resonator bij loslaten): de andere clips van
            // dezelfde pad zetten ze niet meer en laten ze bij hun eigen einde ook niet uit.
            if !taken.is_empty() {
                let (group, page, note, _) = self.plays[i].key;
                for (j, other) in self.plays.iter_mut().enumerate() {
                    if j != i && (other.key.0, other.key.1, other.key.2) == (group, page, note) {
                        other.held.retain(|h| !taken.contains(h));
                        for &n in &taken {
                            if !other.gone.contains(&n) {
                                other.gone.push(n);
                            }
                        }
                    }
                }
            }
            // Uit-golf: lampjes die hij heeft bereikt gaan aan het eind van hun ronde uit.
            if let Some(released) = self.plays[i].released {
                let p = &mut self.plays[i];
                let due: Vec<u8> = p.held.iter().copied().filter(|&n| p.off_at(clip, n, released, &clock) <= now).collect();
                for n in due {
                    p.held.retain(|h| *h != n);
                    p.gone.push(n);
                    self.fx[n as usize & 0x7F] = Fx::None;
                    put_led(&mut self.leds, &mut self.rgb, &mut self.layers, n as usize & 0x7F, clip.depth, 0, [0; 3]);
                    self.dirty = true;
                }
                if now >= p.wave_end(clip, released, &clock) {
                    let key = p.key;
                    self.stop_light(key);
                    continue;
                }
            }
            let p = &self.plays[i];
            // Klaar en niets meer aan: weg. Lampjes die nog aan staan blijven tot de volgende start
            // van dit effect ze uitzet (zoals in het origineel).
            if p.cursor.finished(clip) && p.held.is_empty() {
                self.plays.remove(i);
            } else {
                i += 1;
            }
        }
    }

    fn next_wake(&self, now: Instant) -> Option<Instant> {
        let mut best: Option<Instant> = None;
        let mut take = |t: Instant| best = Some(best.map_or(t, |b: Instant| b.min(t)));
        if let Some(top) = self.queue.peek() {
            take(if self.can_schedule_early(top.what) { top.at.checked_sub(LOOKAHEAD).unwrap_or(now) } else { top.at });
        }
        if let Some(ramp) = &self.free_ramp {
            take(ramp.next_step(now));
        }
        for p in &self.plays {
            let clip = &self.project.lights[p.clip];
            let clock = p.clock(&self.tempo);
            if let Some(at) = p.cursor.next_at(clip, &clock) {
                take(at);
            }
            if let Some(released) = p.released {
                for &n in &p.held {
                    take(p.off_at(clip, n, released, &clock));
                }
                take(p.wave_end(clip, released, &clock));
            }
        }
        if self.run_start.is_some() || self.animating() {
            take(now + Duration::from_millis(30));
        }
        best
    }

    /// Het beeld: originele lichtkleuren, met in Leren de aanwijzingen erboven.
    pub fn compose(&self) -> (Frame, PaletteLayer) {
        let mut frame = Frame::default();
        // Alles via het palet (0 = uit), ook lampjes zonder effect.
        let mut pal: PaletteLayer = [0; 100];
        let beat = self.fx_beat();
        let (cur, next) = self.guides();
        let approach = self.learn_approach();
        // Lichteffecten van het project uit: alleen de stippen (en rood bij een fout).
        let lights = match self.mode {
            Mode::Learn => self.learn.lights_learn,
            Mode::Autoplay => self.learn.lights_auto,
            Mode::Play => true,
        };
        for n in 0..128u8 {
            let Some(pad) = note_to_pad(n) else { continue };
            let i = n as usize;
            let (mut c, mut rgb, mut pulse) = if lights { (self.leds[i], self.rgb[i], self.fx[i] == Fx::Pulse) } else { (0, [0; 3], false) };
            if lights
                && let Fx::Flash { under, under_rgb, under_pulse } = self.fx[i]
                && !flash_on(beat)
            {
                (c, rgb, pulse) = (under, under_rgb, under_pulse);
            }
            if next[i] > 0 {
                (c, pulse) = (next[i], false);
            }
            if cur[i] > 0 {
                (c, pulse) = (cur[i], false);
            }
            if self.wrong[i].is_some_and(|w| self.now.saturating_duration_since(w) < WRONG_FLASH) {
                (c, pulse) = (WRONG_COLOR, false);
            } else if cur[i] != 0 && self.mode == Mode::Learn && (self.learn.guide_colors.hit.is_some() || self.learn.guide_colors.approach.is_some()) {
                pal[pad.index()] = crate::device::grid::NO_PALETTE;
                frame.set(pad, self.approach_color(0.0));
                continue;
            } else if cur[i] == 0
                && let Some((step, dt)) = approach
                && step.notes.contains(&n)
            {
                pal[pad.index()] = crate::device::grid::NO_PALETTE;
                frame.set(pad, self.approach_color(dt));
                continue;
            }
            if pulse && c != 0 {
                // Pulseren: dezelfde kleur, gedimd buiten het palet om.
                let full = if c == RGB_LED {
                    rgb.map(|v| (v.min(63) as u32 * 255 / 63) as u8)
                } else {
                    let p = palette_rgb(c);
                    [p.r, p.g, p.b]
                };
                let level = pulse_level(beat);
                let [r, g, b] = full.map(|v| (v as f64 * level).round() as u8);
                pal[pad.index()] = crate::device::grid::NO_PALETTE;
                frame.0[pad.index()] = crate::device::color::Rgb::new(r, g, b);
            } else if c == RGB_LED {
                // Eigen kleur (0..=63 per kanaal) buiten het palet om.
                let [r, g, b] = rgb.map(|v| (v.min(63) as u32 * 255 / 63) as u8);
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
        self.now = now;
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
        let beat = self.run_start.map(|s| self.beat_since(s, now).max(0.0)).unwrap_or(0.0);
        let mut guide_dots = Vec::new();
        if self.mode == Mode::Learn {
            let (current, _) = self.guides();
            guide_dots.extend(current.iter().enumerate().filter(|&(_, &color)| color != 0).filter_map(|(n, _)| note_to_pad(n as u8)).map(|pad| (pad, 1.0, self.approach_color(0.0))));
            if let Some((step, dt)) = self.learn_approach() {
                let progress = (1.0 - dt / GUIDE_APPROACH).clamp(0.0, 1.0) as f32;
                let color = self.approach_color(dt);
                guide_dots.extend(step.notes.iter().copied().filter(|&n| current[usize::from(n) & 0x7f] == 0).filter_map(note_to_pad).map(|pad| (pad, progress, color)));
            }
        }
        if let Ok(mut v) = self.view.lock() {
            if let Some(f) = frame {
                v.frame = f;
            }
            v.page = self.page;
            v.guide_dots = guide_dots;
            v.mode = self.mode;
            let progress = self.learn_progress();
            v.running = self.run_start.is_some() || progress.is_some_and(|(s, n)| s < n);
            v.learn_step = progress;
            v.beat = beat;
            v.length_beats = self.run_len;
            v.seconds = self.tempo.seconds_at(beat).max(0.0);
            v.length_seconds = self.tempo.seconds_at(self.run_len).max(0.0);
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
            reverb: Vec::new(),
            fx: Vec::new(),
            render: None,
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
                repeat_ticks: None,
                choke_group: None,
                events: vec![
                    LightEvent { tick: 96, note: 36, color: 5, rgb: None, ..Default::default() },
                    LightEvent { tick: 144, note: 36, color: 0, rgb: None, ..Default::default() },
                    LightEvent { tick: 192, note: 99, color: 21, rgb: None, ..Default::default() },
                    LightEvent { tick: 200, note: 40, color: 5, rgb: Some([63, 0, 0]), ..Default::default() },
                    LightEvent { tick: 210, note: 40, color: 0, rgb: None, ..Default::default() },
                ],
                ..LightClip::default()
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
                audio: Vec::new(),
                guide_color: None,
                page_changes: vec![],
                tempo: vec![],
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
    fn sample_transpose_resamples_pitch_and_trim_with_separate_cache_entries() {
        let root = std::env::temp_dir().join(format!("padplay-pitch-{}", std::process::id()));
        std::fs::create_dir_all(root.join("assets")).unwrap();
        let rate = 8000;
        let stereo: Vec<_> = (0..1000).flat_map(|i| [0.5 * (std::f32::consts::TAU * i as f32 / 80.0).sin(); 2]).collect();
        crate::audio::engine::write_wav(&root.join("assets/a.wav"), rate, &stereo).unwrap();
        let base = Sample { start: 80, end: 880, source_rate: rate, ..sample(false) };
        let p = Project { samples: vec![base.clone(), Sample { transpose: 12.0, ..base.clone() }, Sample { transpose: -12.0, ..base }], ..Default::default() };
        let waker: Arc<dyn Fn() + Send + Sync> = Arc::new(|| {});
        let sounds = load_sounds(&p, &root, rate, &Mutex::new(View::default()), &waker);
        let sounds: Vec<_> = sounds.into_iter().map(Option::unwrap).collect();
        assert_eq!(sounds.iter().map(|s| (s.start, s.end, s.buf.len() / 2)).collect::<Vec<_>>(), [(80, 880, 1000), (0, 400, 400), (0, 1600, 1600)]);
        for (sound, period) in sounds.iter().zip([80, 40, 160]) {
            assert!((sound.buf[(sound.start + period * 2 + period / 4) * 2] - 0.5).abs() < 0.02);
            assert!((sound.buf[(sound.start + period * 2 + period * 3 / 4) * 2] + 0.5).abs() < 0.02);
        }
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn arrangement_audio_plays_in_parallel_with_pad_voices_and_stops() {
        let (mut rt, rec) = rt();
        Arc::get_mut(&mut rt.project).unwrap().timelines[0].audio = vec![TimelineAudio { beat: 0.0, len: 2.0, sample: 0 }];
        let now = Instant::now();
        rt.start(Mode::Autoplay, now);
        let at = now + LEAD_IN;
        rt.process(at);
        let group = crate::audio::engine::GROUP_PROJECT_ARRANGEMENT;
        {
            let plays = rec.plays.lock().unwrap();
            let &(when, backing) = plays.iter().find(|(_, opts)| opts.group == group).unwrap();
            assert_eq!(when, at);
            assert_eq!(backing.choke, None);
            assert!(plays.iter().any(|(_, opts)| opts.group != group));
        }
        rt.stop(at, true);
        assert!(rec.releases.lock().unwrap().contains(&(at, group)));
    }

    #[test]
    fn arrangement_page_change_precedes_the_pad_press_at_the_same_beat() {
        let (mut rt, rec) = rt();
        let timeline = &mut Arc::get_mut(&mut rt.project).unwrap().timelines[0];
        timeline.notes = vec![TimelineNote { beat: 0.0, len: 1.0, note: 36, velocity: 127 }];
        timeline.page_changes = vec![PageChange { beat: 0.0, page: 1 }];
        let now = Instant::now();
        rt.start(Mode::Autoplay, now);
        rt.process(now + LEAD_IN);
        assert_eq!(rt.page(), 1);
        assert_eq!(rec.plays.lock().unwrap().len(), 1);
        assert!(rt.plays.is_empty(), "pad 36 has no light effect on page 2");
    }

    #[test]
    fn grouped_light_clips_clear_their_predecessor_across_pages() {
        let mut p = project();
        p.lights.clear();
        p.bindings.clear();
        for (page, note, group) in [(0, 36, Some(1)), (0, 37, Some(2)), (1, 38, Some(1))] {
            let clip = p.lights.len();
            p.lights.push(LightClip {
                name: note.to_string(),
                ticks_per_beat: 96,
                events: vec![LightEvent { tick: 0, note, color: 13, rgb: None, ..Default::default() }, LightEvent { tick: 96, note, color: 5, rgb: None, ..Default::default() }],
                choke_group: group,
                ..LightClip::default()
            });
            p.bindings.push(Binding { page, note, choke: 0, press: vec![Action::StartLight { clip }], release: vec![] });
        }
        let mut rt = Rt::new(Arc::new(p), vec![], None, None, Arc::new(Mutex::new(View::default())), Arc::new(|| {}));
        let now = Instant::now();
        rt.press(36, 127, now);
        rt.press(37, 127, now);
        rt.process(now);
        assert_eq!(&rt.led_state()[36..=38], &[13, 13, 0]);
        let later = now + Duration::from_millis(100);
        rt.jump_page(1);
        rt.press(38, 127, later);
        rt.process(later);
        assert_eq!(&rt.led_state()[36..=38], &[0, 13, 13]);
        rt.process(now + Duration::from_millis(550));
        assert_eq!(&rt.led_state()[36..=38], &[0, 5, 13]);
    }

    #[test]
    fn light_executor_repeats_until_release_even_after_a_page_change() {
        let mut p = project();
        p.lights[0] = super::super::executor::PaletteSequence { colors: vec![3, 13], interval: Delay::Ms(20.0), repeat_while_held: true }.compile("Repeat".into(), 36, p.bpm);
        assert!(p.validate().is_ok());
        let mut rt = Rt::new(Arc::new(p), vec![], None, None, Arc::new(Mutex::new(View::default())), Arc::new(|| {}));
        let t = Instant::now();
        rt.press(36, 127, t);
        for (ms, color) in [(0, 3), (21, 13), (41, 3), (61, 13)] {
            rt.process(t + Duration::from_millis(ms));
            assert_eq!(rt.led_state()[36], color, "tijdstip: {ms}");
        }
        let release = t + Duration::from_millis(70);
        rt.jump_page(1);
        rt.release(36, release);
        rt.process(release);
        assert_eq!(rt.led_state()[36], 0);
        assert!(rt.wake_at(release).is_none());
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

    #[test]
    fn project_control_resets_effects_and_cycles_on_any_page_without_clearing_guide() {
        let mut p = project();
        p.controls.push(ProjectControl { note: 28, stop_lights: true, reset_cycles: true, ..Default::default() });
        p.bindings[0].press = vec![Action::Cycle { variants: vec![vec![Action::StartLight { clip: 0 }], vec![]] }];
        let mut rt = Rt::new(Arc::new(p), vec![], None, None, Arc::new(Mutex::new(View::default())), Arc::new(|| {}));
        let t = Instant::now();
        rt.press(36, 127, t);
        rt.process(t);
        assert_eq!(rt.leds[36], 5);
        rt.guide[55] = 3;
        rt.press(101, 127, t);
        rt.press(28, 127, t);
        assert_eq!(rt.page, 1);
        assert!(rt.unbound().is_empty());
        assert!(rt.leds.iter().all(|&led| led == 0));
        assert_eq!(rt.guide[55], 3);
        rt.process(t + Duration::from_secs(2));
        assert_eq!(rt.leds[99], 0);
        rt.press(100, 127, t + Duration::from_secs(2));
        rt.press(36, 127, t + Duration::from_secs(2));
        rt.process(t + Duration::from_secs(2));
        assert_eq!(rt.leds[36], 5);
    }

    #[test]
    fn project_control_reset_to_page_and_page_change_event() {
        let mut p = project();
        p.controls.push(ProjectControl { note: 29, reset_page: Some(0), ..Default::default() });
        p.controls.push(ProjectControl { stop_lights: true, event: Some(ControlEvent::PageChange), ..Default::default() });
        let mut rt = Rt::new(Arc::new(p), vec![], None, None, Arc::new(Mutex::new(View::default())), Arc::new(|| {}));
        let t = Instant::now();
        rt.press(36, 127, t);
        rt.process(t);
        assert_eq!(rt.leds[36], 5);
        // Paginaknop: de pagina wisselt en de gebeurtenis "bij paginawissel" wist het effectlicht.
        rt.press(101, 127, t);
        assert_eq!(rt.page, 1);
        assert!(rt.leds.iter().all(|&led| led == 0));
        // "Naar pagina" met knop 29, en die knop telt niet als knop zonder functie.
        rt.press(29, 127, t);
        assert_eq!(rt.page, 0);
        assert!(rt.unbound().is_empty());
        // Een gebeurtenis-actie hoort niet bij een knop (noot 0 is geen trigger).
        rt.press(101, 127, t);
        rt.press(0, 127, t);
        assert_eq!(rt.page, 1);
    }

    #[test]
    fn project_control_stop_cancels_the_timeline_without_resetting_manual_effects_or_page() {
        let mut p = project();
        p.controls.push(ProjectControl { note: 28, stop_transport: true, ..Default::default() });
        let rec = Arc::new(Rec::default());
        let sounds = vec![Some(Sound { buf: Arc::new(vec![0.0; 400]), start: 0, end: 100 }); 2];
        let mut rt = Rt::new(Arc::new(p), sounds, Some(Box::new(Out(rec.clone()))), None, Arc::new(Mutex::new(View::default())), Arc::new(|| {}));
        let t = Instant::now();
        rt.start(Mode::Autoplay, t);
        let start = rt.run_start.unwrap();
        rt.process(start);
        rt.press(36, 127, start + Duration::from_millis(1));
        rt.set_page_all(1);
        let stop = start + Duration::from_millis(100);
        rt.push(stop, What::Press(28, 127));
        rt.process(stop - Duration::from_millis(1));
        assert_eq!(rt.mode, Mode::Autoplay);
        assert_eq!(rt.leds[36], 5);
        rt.process(stop);
        assert_eq!(rt.mode, Mode::Play);
        assert_eq!(rt.page, 1);
        assert_eq!(rt.leds[36], 5);
        assert!(rt.held.contains_key(&36));
        assert!(rec.releases.lock().unwrap().contains(&(stop, crate::audio::engine::GROUP_PROJECT_ARRANGEMENT)));
        rt.process(stop + Duration::from_secs(5));
        assert_eq!(rt.sounds_started, 2);
        rt.press(36, 127, stop + Duration::from_secs(6));
        assert_eq!(rt.sounds_started, 3);
    }

    #[test]
    fn project_control_start_and_toggle_follow_the_transport() {
        // Starten: vanuit vrij spelen begint het arrangement meteen, zonder de lichten te wissen.
        let mut p = project();
        p.controls.push(ProjectControl { note: 28, start_transport: true, ..Default::default() });
        p.controls.push(ProjectControl { stop_lights: true, event: Some(ControlEvent::PlaybackStart), ..Default::default() });
        let mut rt = Rt::new(Arc::new(p), vec![], None, None, Arc::new(Mutex::new(View::default())), Arc::new(|| {}));
        let t = Instant::now();
        rt.press(36, 127, t);
        rt.process(t);
        assert_eq!(rt.leds[36], 5);
        rt.press(28, 127, t);
        assert_eq!(rt.mode, Mode::Autoplay);
        assert_eq!(rt.run_start, Some(t));
        // De gebeurtenis "bij afspeelstart" wist het effectlicht.
        assert!(rt.leds.iter().all(|&led| led == 0));
        // Nog een keer starten terwijl het loopt: niets verandert.
        rt.press(28, 127, t + Duration::from_millis(10));
        assert_eq!(rt.run_start, Some(t));

        // Omschakelen: stoppen als het loopt, anders starten.
        let mut p = project();
        p.controls.push(ProjectControl { note: 28, toggle_transport: true, ..Default::default() });
        let mut rt = Rt::new(Arc::new(p), vec![], None, None, Arc::new(Mutex::new(View::default())), Arc::new(|| {}));
        rt.press(28, 127, t);
        assert_eq!(rt.mode, Mode::Autoplay);
        rt.press(28, 127, t + Duration::from_millis(10));
        assert_eq!(rt.mode, Mode::Play);
        assert!(rt.run_start.is_none());
        rt.press(28, 127, t + Duration::from_millis(20));
        assert_eq!(rt.mode, Mode::Autoplay);
        // De startknop telt niet als knop zonder functie.
        assert!(rt.unbound().is_empty());
    }

    /// Noten uit Velocity/Note Length (zie `notefx`): een reeks met vaste lengtes bij indrukken,
    /// een lampje zolang de knop vast is, en een noot die pas bij loslaten start. Ook bij een
    /// paginawissel terwijl de knop vast is, een herhaalde druk en Stop.
    #[test]
    fn note_length_lights_on_press_hold_and_release() {
        let mut p = project();
        p.bindings.clear();
        let clip = |name: &str, events: &[(u32, u8)]| LightClip {
            name: name.into(),
            ticks_per_beat: 960,
            events: events.iter().map(|&(tick, color)| LightEvent { tick, note: 36, color, rgb: None, ..Default::default() }).collect(),
            ..LightClip::default()
        };
        // 120 BPM: 480 tikken = 250 ms.
        p.lights = vec![clip("druk", &[(0, 5), (480, 0), (480, 9), (960, 0)]), clip("vast", &[(0, 3)]), clip("los", &[(0, 21), (480, 0)])];
        p.bindings.push(Binding {
            page: 0,
            note: 36,
            choke: 0,
            press: vec![Action::StartLight { clip: 0 }, Action::StartLight { clip: 1 }],
            release: vec![Action::StopLight { clip: 1 }, Action::StartLight { clip: 2 }],
        });
        assert!(p.validate().is_ok());
        let mut rt = Rt::new(Arc::new(p), vec![], None, None, Arc::new(Mutex::new(View::default())), Arc::new(|| {}));
        let t = Instant::now();
        let at = |ms| t + Duration::from_millis(ms);
        // Twee clips op hetzelfde lampje: de laatste gebeurtenis wint (vast = 3).
        rt.press(36, 127, t);
        rt.process(t);
        assert_eq!(rt.led_state()[36], 3);
        rt.process(at(260));
        assert_eq!(rt.led_state()[36], 9, "tweede stap van de reeks");
        // Paginawissel terwijl vast: loslaten hoort bij de pagina van de druk.
        rt.jump_page(1);
        rt.release(36, at(300));
        rt.process(at(300));
        assert_eq!(rt.led_state()[36], 21, "noot bij loslaten");
        rt.process(at(560));
        assert_eq!(rt.led_state()[36], 0, "alles klaar");
        assert!(rt.wake_at(at(560)).is_none());
        // Herhaalde druk tijdens de reeks start hem opnieuw; Stop zet alles uit.
        rt.jump_page(0);
        rt.press(36, 127, at(600));
        rt.release(36, at(610));
        rt.press(36, 127, at(700));
        rt.process(at(700));
        assert_eq!(rt.led_state()[36], 3, "vast na de tweede druk");
        // De noot van het vorige loslaten eindigt nu en zet het lampje uit, zoals een noot-uit
        // op dezelfde toonhoogte.
        rt.process(at(860));
        assert_eq!(rt.led_state()[36], 0);
        rt.process(at(960));
        assert_eq!(rt.led_state()[36], 9, "reeks van de tweede druk");
        rt.stop(at(970), true);
        assert_eq!(rt.led_state()[36], 0);
        rt.process(at(2000));
        assert_eq!(rt.led_state()[36], 0, "na Stop komt er niets meer");
        assert!(rt.wake_at(at(2000)).is_none());
    }

    /// Knipperen wisselt elke halve tel tussen de nieuwe en de vorige kleur; pulseren dimt
    /// dezelfde kleur over twee tellen. Uitzetten en Stop beëindigen beide.
    #[test]
    fn flash_and_pulse_animate_on_the_project_tempo() {
        let mut p = project();
        let ev = |tick, note, color, mode| LightEvent { tick, note, color, mode, ..Default::default() };
        p.lights[0].events = vec![ev(0, 50, 5, LightMode::Static), ev(0, 50, 21, LightMode::Flash), ev(0, 51, 45, LightMode::Pulse), ev(192, 50, 0, LightMode::Static)];
        p.lights[0].skip_silence = false;
        let mut rt = Rt::new(Arc::new(p), vec![], None, None, Arc::new(Mutex::new(View::default())), Arc::new(|| {}));
        let t = Instant::now();
        rt.fx_epoch = t;
        let at = |ms| t + Duration::from_millis(ms);
        let (p50, p51) = (note_to_pad(50).unwrap().index(), note_to_pad(51).unwrap().index());
        rt.press(36, 127, t);
        // 120 BPM: een tel = 500 ms.
        rt.process(at(100));
        let (frame, pal) = rt.compose();
        assert_eq!(pal[p50], 21, "eerste halve tel: de nieuwe kleur");
        let (full, level) = (palette_rgb(45), pulse_level(0.2));
        let dim = |v: u8| (v as f64 * level).round() as u8;
        assert_eq!((pal[p51], frame.0[p51]), (crate::device::grid::NO_PALETTE, crate::device::color::Rgb::new(dim(full.r), dim(full.g), dim(full.b))));
        rt.process(at(350));
        assert_eq!(rt.compose().1[p50], 5, "tweede halve tel: de vorige kleur");
        rt.process(at(500));
        assert_eq!(rt.compose().0.0[p51], crate::device::color::Rgb::new(0, 0, 0), "na een tel is de puls donker");
        assert!(rt.wake_at(at(500)).is_some_and(|w| w <= at(530)), "het beeld blijft bijwerken");
        // Op tel 2 gaat noot 50 uit: niet meer knipperen.
        rt.process(at(1010));
        assert_eq!(rt.compose().1[p50], 0);
        assert_eq!(rt.fx[50], Fx::None);
        rt.stop(at(1100), true);
        assert!(!rt.animating());
        assert!(rt.wake_at(at(1100)).is_none());
    }

    /// Paginagroepen: in Automatisch volgt een lichtspoor zijn eigen paginawissels, loslaten hoort
    /// bij de pagina van de druk, een paginaknop wisselt alle sporen samen en Stop wist alles.
    #[test]
    fn page_groups_follow_their_own_automation_until_a_page_button() {
        let mut p = project();
        // Clip i zet lampje 50 + i aan (gedeeld: 0 en 1, groep: 2 en 3).
        p.lights = (0..4u8)
            .map(|i| LightClip { name: i.to_string(), ticks_per_beat: 96, events: vec![LightEvent { tick: 0, note: 50 + i, color: 5 + i, rgb: None, ..Default::default() }], ..LightClip::default() })
            .collect();
        let light = |page, clip| Binding { page, note: 36, choke: 0, press: vec![Action::StartLight { clip }], release: vec![Action::StopLight { clip }] };
        p.bindings = vec![light(0, 0), light(1, 1)];
        p.page_groups = vec![PageGroup { name: "Lichten".into(), bindings: vec![light(0, 2), light(1, 3)], start_page: 1, page_changes: vec![PageChange { beat: 2.0, page: 0 }] }];
        p.timelines[0].notes = [(0.0, 0.5), (1.8, 0.4), (3.0, 0.5)].map(|(beat, len)| TimelineNote { beat, len, note: 36, velocity: 127 }).to_vec();
        assert!(p.validate().is_ok());
        let mut rt = Rt::new(Arc::new(p), vec![], None, None, Arc::new(Mutex::new(View::default())), Arc::new(|| {}));
        let now = Instant::now();
        rt.start(Mode::Autoplay, now);
        // 120 BPM: een tel = 500 ms.
        let beat = |b: f64| now + LEAD_IN + Duration::from_secs_f64(b * 0.5);
        let lit = |rt: &Rt| rt.led_state()[50..54].to_vec();
        rt.process(beat(0.1));
        assert_eq!(lit(&rt), [5, 0, 0, 8], "gedeeld pagina 1, lichtspoor pagina 2");
        rt.process(beat(0.6));
        assert_eq!(lit(&rt), [0, 0, 0, 0], "loslaten");
        rt.process(beat(2.1));
        assert_eq!(lit(&rt), [5, 0, 0, 8], "vastgehouden over de wissel van het lichtspoor");
        rt.process(beat(2.3));
        assert_eq!(lit(&rt), [0, 0, 0, 0], "loslaten stopt het licht van de pagina van de druk");
        rt.process(beat(3.1));
        assert_eq!(lit(&rt), [5, 0, 7, 0], "lichtspoor nu op pagina 1");
        assert_eq!(rt.page(), 0);
        // Een paginaknop wisselt alles samen; latere automatisering van de groep telt niet meer.
        rt.process(beat(3.6));
        rt.press(101, 127, beat(3.6));
        rt.press(36, 127, beat(3.7));
        rt.process(beat(3.7));
        assert_eq!(lit(&rt)[1..], [6, 0, 8], "beide op pagina 2");
        rt.release(36, beat(3.8));
        rt.process(beat(3.8));
        assert_eq!(lit(&rt)[1..], [0, 0, 0]);
        rt.stop(beat(4.0), true);
        assert_eq!(rt.group_pages, [None]);
        assert!(!rt.pages_overridden);
        // Vrij spelen na Stop: de groep volgt de gedeelde pagina.
        rt.press(36, 127, beat(4.1));
        rt.process(beat(4.1));
        assert_eq!(lit(&rt), [5, 0, 7, 0]);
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

    /// Resonator v3.0.1 met NoteOnLoop en Hold: de golf bouwt zich op, herhaalt vanaf `loop_from`,
    /// en bij loslaten gaat elk lampje uit aan het eind van de ronde waarin de uit-golf het bereikt.
    #[test]
    fn release_wave_lets_each_led_finish_its_round() {
        let mut p = project();
        let ev = |tick, note, color| LightEvent { tick, note, color, ..Default::default() };
        // Lampje 50 vanaf tick 0, lampje 51 vanaf tick 10; rondes van 8 tick (5, dan 9); lus vanaf 20.
        p.lights.push(LightClip {
            name: "golf".into(),
            ticks_per_beat: 96,
            events: vec![
                ev(0, 50, 5),
                ev(4, 50, 9),
                ev(8, 50, 5),
                ev(10, 51, 5),
                ev(12, 50, 9),
                ev(14, 51, 9),
                ev(16, 50, 5),
                ev(18, 51, 5),
                ev(20, 50, 9),
                ev(22, 51, 9),
                ev(24, 50, 5),
                ev(26, 51, 5),
            ],
            repeat_ticks: Some(8),
            loop_from: 20,
            release_wave: vec![ReleaseLed { note: 50, phase: 0, delay: 0 }, ReleaseLed { note: 51, phase: 10, delay: 10 }],
            ..LightClip::default()
        });
        let clip = p.lights.len() - 1;
        p.bindings.push(Binding { page: 0, note: 60, choke: 0, press: vec![Action::StartLight { clip }], release: vec![] });
        p.validate().unwrap();
        let mut rt = Rt::new(Arc::new(p), vec![None, None], None, None, Arc::new(Mutex::new(View::default())), Arc::new(|| {}));
        let t = Instant::now();
        // 120 BPM, 96 tick per tel: één tick is 500/96 ms.
        let tick = |x: f64| t + Duration::from_secs_f64(x * 0.5 / 96.0);
        rt.press(60, 127, t);
        rt.process(t);
        assert_eq!(rt.leds()[50], 5);
        rt.process(tick(25.5));
        assert_eq!((rt.leds()[50], rt.leds()[51]), (5, 9));
        // Tweede ronde van de lus: alles 8 tick later.
        rt.process(tick(30.5));
        assert_eq!((rt.leds()[50], rt.leds()[51]), (9, 9));
        // Loslaten op tick 30,5: 50 dooft op 32 (eind van zijn ronde), 51 pas op 42.
        rt.release(60, tick(30.5));
        rt.process(tick(33.5));
        assert_eq!((rt.leds()[50], rt.leds()[51]), (0, 9));
        rt.process(tick(36.5));
        assert_eq!((rt.leds()[50], rt.leds()[51]), (0, 5), "51 loopt door tot de uit-golf het bereikt");
        rt.process(tick(42.5));
        assert_eq!((rt.leds()[50], rt.leds()[51]), (0, 0));
        rt.process(tick(80.0));
        assert_eq!((rt.leds()[50], rt.leds()[51]), (0, 0), "daarna niets meer");
    }

    /// Resonator met `Hold` en `ColourMode` 0: de druk zet de lampjes aan (zonder einde), de clip
    /// van het loslaten neemt elk lampje over zodra de uit-golf het bereikt en zet het uit. Een
    /// lampje dat de uit-golf nog niet bereikte, houdt de clip van de druk.
    #[test]
    fn release_clip_takes_over_the_leds_of_the_press() {
        let mut p = project();
        let ev = |tick, note, color| LightEvent { tick, note, color, ..Default::default() };
        p.lights.push(LightClip { name: "druk".into(), ticks_per_beat: 96, events: vec![ev(0, 50, 45), ev(10, 51, 45), ev(50, 51, 7)], ..LightClip::default() });
        p.lights.push(LightClip { name: "los".into(), ticks_per_beat: 96, events: vec![ev(0, 50, 0), ev(30, 51, 0)], takes_over: true, ..LightClip::default() });
        let (press, release) = (p.lights.len() - 2, p.lights.len() - 1);
        p.bindings.push(Binding { page: 0, note: 60, choke: 0, press: vec![Action::StartLight { clip: press }], release: vec![Action::StartLight { clip: release }] });
        p.validate().unwrap();
        let mut rt = Rt::new(Arc::new(p), vec![None, None], None, None, Arc::new(Mutex::new(View::default())), Arc::new(|| {}));
        let t = Instant::now();
        let tick = |x: f64| t + Duration::from_secs_f64(x * 0.5 / 96.0);
        rt.press(60, 127, t);
        rt.process(tick(12.0));
        assert_eq!((rt.leds()[50], rt.leds()[51]), (45, 45));
        rt.release(60, tick(12.0));
        rt.process(tick(13.0));
        assert_eq!((rt.leds()[50], rt.leds()[51]), (0, 45), "50 meteen uit, 51 nog niet bereikt");
        rt.process(tick(43.0));
        assert_eq!((rt.leds()[50], rt.leds()[51]), (0, 0), "51 overgenomen en uit; de druk zet hem niet meer aan");
        rt.process(tick(90.0));
        assert_eq!((rt.leds()[50], rt.leds()[51]), (0, 0));
        assert!(rt.plays.is_empty(), "beide clips klaar");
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
            repeat_ticks: None,
            choke_group: None,
            events: vec![LightEvent { tick: 0, note: 50, color, rgb: None, ..Default::default() }, LightEvent { tick: off_tick, note: 50, color: 0, rgb: None, ..Default::default() }],
            ..LightClip::default()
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

    /// Speler met een tutorial van deze noten (tel, noot) en deze leeropties.
    fn learn_rt(notes: &[(f64, u8)], opts: LearnOptions) -> Rt {
        let (mut rt, _) = rt();
        let p = Arc::get_mut(&mut rt.project).unwrap();
        p.timelines.push(Timeline {
            name: "tutorial".into(),
            kind: TimelineKind::Tutorial,
            origin: Origin::Original,
            start_page: 0,
            notes: notes.iter().map(|&(beat, note)| TimelineNote { beat, len: 0.5, note, velocity: 127 }).collect(),
            audio: Vec::new(),
            guide_color: None,
            page_changes: vec![],
            tempo: vec![],
        });
        rt.set_learn(opts);
        rt
    }

    fn pal(rt: &Rt, note: u8) -> u8 {
        rt.compose().1[note_to_pad(note).unwrap().index()]
    }

    #[test]
    fn a_tempo_change_in_the_timeline_moves_later_steps() {
        use super::super::tempo::TempoPoint;
        let mut rt = learn_rt(&[(0.0, 36), (16.0, 37)], LearnOptions::default());
        // 120 BPM tot tel 4, daarna 240: tel 16 valt op 2 s + 12 × 0,25 s = 5 s.
        Arc::get_mut(&mut rt.project).unwrap().timelines.last_mut().unwrap().tempo =
            vec![TempoPoint { beat: 0.0, bpm: 120.0 }, TempoPoint { beat: 4.0, bpm: 120.0 }, TempoPoint { beat: 4.0, bpm: 240.0 }];
        let t = Instant::now();
        rt.start(Mode::Learn, t);
        let s = rt.run_start.unwrap();
        let on = rt.queue.iter().find(|e| matches!(e.what, What::GuideOn(37, _))).map(|e| e.at).unwrap();
        assert_eq!(on, s + Duration::from_secs(5));
        rt.now = s + Duration::from_secs(3);
        assert!((rt.run_beat().unwrap() - 8.0).abs() < 1e-9);
        // Vrij spelen daarna: weer het vaste projecttempo.
        rt.stop(s + Duration::from_secs(4), true);
        rt.start(Mode::Play, s + Duration::from_secs(4));
        assert!((rt.tempo.seconds_at(4.0) - 4.0 * rt.spb()).abs() < 1e-9);
    }

    /// Een origineel lichtbestand (tellen) volgt in de tijdlijn de tempowissel; een clip met vaste
    /// tijden (zoals milliseconden uit een Max-device) niet.
    #[test]
    fn light_files_follow_the_tempo_of_the_timeline() {
        use super::super::tempo::TempoPoint;
        let mut rt = learn_rt(&[(0.0, 36), (16.0, 37)], LearnOptions::default());
        let project = Arc::get_mut(&mut rt.project).unwrap();
        project.timelines.last_mut().unwrap().tempo = vec![TempoPoint { beat: 0.0, bpm: 120.0 }, TempoPoint { beat: 4.0, bpm: 120.0 }, TempoPoint { beat: 4.0, bpm: 240.0 }];
        let ev = |tick, note, color| LightEvent { tick, note, color, ..Default::default() };
        let clip = |note: u8, follows_tempo: bool| LightClip { name: "l".into(), ticks_per_beat: 96, events: vec![ev(0, note, 5), ev(6 * 96, note, 9)], follows_tempo, ..LightClip::default() };
        project.lights.push(clip(50, true));
        project.lights.push(clip(51, false));
        let (beats, fixed) = (project.lights.len() - 2, project.lights.len() - 1);
        let t = Instant::now();
        rt.start(Mode::Learn, t);
        let s = rt.run_start.unwrap();
        rt.start_light((0, 0, 60, beats), beats, s);
        rt.start_light((0, 0, 61, fixed), fixed, s);
        rt.process(s);
        assert_eq!((rt.leds()[50], rt.leds()[51]), (5, 5));
        // Tel 6 valt na de wissel naar 240 BPM op 2 s + 2 × 0,25 s = 2,5 s; vast tempo: 3 s.
        rt.process(s + Duration::from_millis(2450));
        assert_eq!(rt.leds()[50], 5);
        rt.process(s + Duration::from_millis(2550));
        assert_eq!((rt.leds()[50], rt.leds()[51]), (9, 5), "volgt het tempo van de tijdlijn");
        rt.process(s + Duration::from_millis(3050));
        assert_eq!(rt.leds()[51], 9, "vaste tijden op het projecttempo");
    }

    /// Tempo Changer bij vrij spelen: een druk zet het tempo (meteen, of met een overgang in
    /// stappen van 50 ms na een vertraging). Lichtclips in tellen die daarna starten, volgen het
    /// nieuwe tempo; clips met vaste tijden niet. In Automatisch doet de druk niets (de tempokaart).
    #[test]
    fn a_tempo_changer_press_sets_the_free_tempo() {
        let (mut rt, _) = rt();
        let project = Arc::get_mut(&mut rt.project).unwrap();
        project.bindings.push(Binding { page: 0, note: 44, choke: 0, press: vec![Action::SetTempo { bpm: 240.0, ramp_ms: 0.0, delay_ms: 0.0 }], release: vec![] });
        project.bindings.push(Binding { page: 0, note: 45, choke: 0, press: vec![Action::SetTempo { bpm: 180.0, ramp_ms: 1000.0, delay_ms: 100.0 }], release: vec![] });
        let ev = |tick, note, color| LightEvent { tick, note, color, ..Default::default() };
        let clip = |note: u8, follows_tempo: bool| LightClip { name: "l".into(), ticks_per_beat: 96, events: vec![ev(0, note, 5), ev(96, note, 9)], follows_tempo, ..LightClip::default() };
        project.lights.push(clip(50, true));
        project.lights.push(clip(51, false));
        let (beats, fixed) = (project.lights.len() - 2, project.lights.len() - 1);
        let t = Instant::now();
        rt.start(Mode::Play, t);
        rt.press(44, 127, t);
        assert_eq!(rt.free_bpm, 240.0);
        // Knipperen loopt zonder sprong door.
        rt.process(t);
        rt.start_light((0, 0, 60, beats), beats, t);
        rt.start_light((0, 0, 61, fixed), fixed, t);
        rt.process(t);
        // Eén tel: 0,25 s op 240 BPM, 0,5 s op het projecttempo (120).
        rt.process(t + Duration::from_millis(260));
        assert_eq!((rt.leds()[50], rt.leds()[51]), (9, 5));
        rt.process(t + Duration::from_millis(510));
        assert_eq!(rt.leds()[51], 9);
        // Overgang 240 → 180 in 1 s, na 100 ms vertraging, in stappen van 50 ms.
        let t1 = t + Duration::from_secs(1);
        rt.press(45, 127, t1);
        assert_eq!(rt.free_bpm, 240.0);
        rt.process(t1 + Duration::from_millis(99));
        assert_eq!(rt.free_bpm, 240.0);
        assert_eq!(rt.next_wake(t1 + Duration::from_millis(99)).map(|w| w <= t1 + Duration::from_millis(100)), Some(true));
        rt.process(t1 + Duration::from_millis(100 + 520));
        assert!((rt.free_bpm - 210.0).abs() < 1e-9, "{}", rt.free_bpm);
        rt.process(t1 + Duration::from_millis(100 + 1000));
        assert_eq!(rt.free_bpm, 180.0);
        assert!(rt.free_ramp.is_none());
        // Opnieuw starten: weer het projecttempo. In Automatisch verandert een druk niets.
        rt.stop(t1 + Duration::from_secs(2), true);
        assert_eq!(rt.free_bpm, 120.0);
        rt.start(Mode::Autoplay, t1 + Duration::from_secs(2));
        rt.press(44, 127, t1 + Duration::from_secs(2));
        assert_eq!(rt.free_bpm, 120.0);
    }

    #[test]
    fn learn_wait_needs_every_pad_of_a_chord_and_ignores_wrong_pads() {
        let mut rt = learn_rt(&[(0.0, 36), (0.0, 37), (1.0, 38)], LearnOptions { wait: true, ..LearnOptions::default() });
        let t = Instant::now();
        rt.start(Mode::Learn, t);
        assert_eq!(rt.learn_progress(), Some((0, 2)));
        rt.press(38, 100, t);
        rt.press(36, 100, t);
        assert_eq!(rt.step, 0, "één van twee is niet genoeg");
        rt.release(36, t);
        rt.press(37, 100, t);
        assert_eq!(rt.step, 1);
        rt.press(38, 100, t);
        assert_eq!(rt.step, 2);
        rt.process(t);
        assert!(!rt.view.lock().unwrap().running, "klaar na de laatste stap");
        assert_eq!(rt.mode, Mode::Play);
    }

    #[test]
    fn learn_wait_same_pad_twice_needs_two_presses() {
        let mut rt = learn_rt(&[(0.0, 36), (1.0, 36)], LearnOptions { wait: true, ..LearnOptions::default() });
        let t = Instant::now();
        rt.start(Mode::Learn, t);
        rt.press(36, 100, t);
        assert_eq!(rt.step, 1);
        rt.press(36, 100, t);
        assert_eq!(rt.step, 2);
    }

    #[test]
    fn learn_wait_page_button_is_a_step_and_switches_the_page() {
        let mut rt = learn_rt(&[(0.0, 101), (1.0, 36)], LearnOptions { wait: true, ..LearnOptions::default() });
        let t = Instant::now();
        rt.start(Mode::Learn, t);
        rt.press(101, 100, t);
        assert_eq!((rt.step, rt.page()), (1, 1));
    }

    #[test]
    fn learn_wait_stop_clears_everything() {
        let mut rt = learn_rt(&[(0.0, 36)], LearnOptions { wait: true, ..LearnOptions::default() });
        let t = Instant::now();
        rt.start(Mode::Learn, t);
        rt.press(38, 100, t);
        rt.stop(t, true);
        assert_eq!((rt.step, rt.steps.len()), (0, 0));
        assert!(rt.compose().1.iter().all(|&c| c == 0));
    }

    #[test]
    fn guide_colors_next_dot_and_lights_off() {
        let opts = LearnOptions { wait: true, guide_color: Some(45), next_color: Some(9), lights_learn: false, ..LearnOptions::default() };
        let mut rt = learn_rt(&[(0.0, 36), (1.0, 37)], opts);
        let t = Instant::now();
        rt.start(Mode::Learn, t);
        assert_eq!((pal(&rt, 36), pal(&rt, 37)), (45, 9));
        // Een verkeerde pad knippert rood en dooft na 0,25 s.
        rt.press(38, 100, t);
        assert_eq!(pal(&rt, 38), 5);
        rt.process(t + Duration::from_millis(300));
        assert_eq!(pal(&rt, 38), 0);
        // Goed gedrukt: het licht van pad 36 zelf blijft weg (lichteffecten uit), 37 is nu de stip.
        rt.press(36, 100, t + Duration::from_millis(300));
        rt.process(t + Duration::from_millis(310));
        assert_eq!((pal(&rt, 36), pal(&rt, 37)), (0, 45));
    }

    #[test]
    fn autoplay_can_show_the_dot_without_lights() {
        let (mut rt, _) = rt();
        rt.set_learn(LearnOptions { guide_auto: true, lights_auto: false, ..LearnOptions::default() });
        let t = Instant::now();
        rt.start(Mode::Autoplay, t);
        rt.process(t + LEAD_IN);
        let layer = rt.compose().1;
        let dot = note_to_pad(36).unwrap().index();
        assert_eq!(layer[dot], 3);
        assert!(layer.iter().enumerate().all(|(i, &c)| i == dot || c == 0));
    }

    /// Wat het scherm (en dus de Launchpad) laatst kreeg op deze noot.
    fn shown(rt: &Rt, note: u8) -> crate::device::color::Rgb {
        rt.view.lock().unwrap().frame.0[note_to_pad(note).unwrap().index()]
    }

    #[test]
    fn red_flash_turns_off_on_the_device_too() {
        let mut rt = learn_rt(&[(0.0, 36)], LearnOptions { wait: true, ..LearnOptions::default() });
        let t = Instant::now();
        rt.start(Mode::Learn, t);
        rt.press(38, 100, t);
        rt.process(t + Duration::from_millis(20));
        assert_eq!(shown(&rt, 38), palette_rgb(WRONG_COLOR));
        rt.process(t + Duration::from_millis(300));
        assert_eq!(shown(&rt, 38), palette_rgb(0), "na 0,25 s weer uit op het apparaat");
    }

    #[test]
    fn autoplay_dot_moves_on_time_without_light_events() {
        let (mut rt, _) = rt();
        rt.set_learn(LearnOptions { guide_auto: true, lights_auto: false, ..LearnOptions::default() });
        let t = Instant::now();
        rt.start(Mode::Autoplay, t);
        rt.process(t + LEAD_IN);
        assert_eq!(shown(&rt, 36), palette_rgb(3));
        // Tel 1,2: pad 37 is nu aan de beurt (120 BPM = 0,5 s per tel).
        rt.process(t + LEAD_IN + Duration::from_millis(600));
        assert_eq!(shown(&rt, 37), palette_rgb(3));
        assert_eq!(shown(&rt, 36), palette_rgb(0));
    }

    #[test]
    fn autoplay_dot_moves_past_a_long_note() {
        let (mut rt, _) = rt();
        Arc::get_mut(&mut rt.project).unwrap().timelines[0].notes[0].len = 4.0;
        rt.set_learn(LearnOptions { guide_auto: true, lights_auto: false, ..LearnOptions::default() });
        let t = Instant::now();
        rt.start(Mode::Autoplay, t);
        rt.process(t + LEAD_IN + Duration::from_millis(750));
        assert_eq!((pal(&rt, 37), pal(&rt, 36)), (3, 0), "op tel 1,5 is 37 de huidige, niet de lange 36");
    }

    #[test]
    fn timed_learn_next_dot_keeps_a_repeated_pad() {
        let mut rt = learn_rt(&[(0.0, 36), (1.0, 36), (2.0, 37)], LearnOptions { next_color: Some(9), ..LearnOptions::default() });
        let t = Instant::now();
        rt.start(Mode::Learn, t);
        rt.process(t + LEAD_IN + Duration::from_millis(50));
        assert_eq!(pal(&rt, 36), 3);
        assert_eq!(pal(&rt, 37), 0, "de volgende stap is 36 nog een keer, niet 37");
    }

    #[test]
    fn timed_learn_ramps_on_screen_and_device_before_the_press() {
        let guide_colors = crate::game::GuideColors { approach: Some(Rgb::BLUE), hit: Some(Rgb::GREEN), hit_ms: 100 };
        let mut rt = learn_rt(&[(4.0, 36)], LearnOptions { guide_colors, lights_learn: false, ..LearnOptions::default() });
        let t = Instant::now();
        let target = t + LEAD_IN + Duration::from_secs(2);
        rt.start(Mode::Learn, t);
        rt.process(t);
        assert!(shown(&rt, 36).is_off());
        rt.process(target - Duration::from_millis(900));
        let early = shown(&rt, 36);
        assert!(early.b > 0 && early.g == 0);
        rt.process(target - Duration::from_millis(250));
        assert!(shown(&rt, 36).b > early.b);
        assert_eq!(pal(&rt, 36), crate::device::grid::NO_PALETTE);
        rt.process(target - Duration::from_millis(40));
        let transition = shown(&rt, 36);
        assert!(transition.g > 0 && transition.b > 0);
        assert_eq!(rt.view.lock().unwrap().guide_dots[0].2, transition);
        rt.process(target);
        assert_eq!(shown(&rt, 36), Rgb::GREEN);
        rt.process(target + Duration::from_millis(400));
        assert!(shown(&rt, 36).is_off());
    }

    #[test]
    fn learn_wait_wrong_page_button_keeps_the_page() {
        let mut rt = learn_rt(&[(0.0, 36), (1.0, 37)], LearnOptions { wait: true, ..LearnOptions::default() });
        let t = Instant::now();
        rt.start(Mode::Learn, t);
        rt.press(101, 100, t);
        assert_eq!((rt.page(), rt.step), (0, 0));
        assert_eq!(pal(&rt, 101), WRONG_COLOR);
    }

    #[test]
    fn changing_options_while_running_updates_the_picture() {
        let mut rt = learn_rt(&[(8.0, 37)], LearnOptions::default());
        let t = Instant::now();
        rt.start(Mode::Learn, t);
        rt.press(36, 100, t);
        rt.process(t);
        assert_eq!(pal(&rt, 36), 5);
        rt.set_learn(LearnOptions { lights_learn: false, ..LearnOptions::default() });
        assert_eq!(pal(&rt, 36), 0);
    }
}
