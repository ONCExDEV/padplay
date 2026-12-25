//! Achtergrond-thread die de Launchpad zoekt, verbindt, lampjes ververst en knoppen doorgeeft.
//! Plug and play: insteken is genoeg, uittrekken en terugsteken ook.

use super::color::{LedColor, Rgb};
use super::grid::{Frame, Led, NO_PALETTE, Pad, PadEvent, PaletteLayer};
use super::model::Model;
use super::ports::{self, PortChoice};
use super::protocol::Protocol;
use crossbeam_channel::{Receiver, Sender, bounded, unbounded};
use midir::{Ignore, MidiInput, MidiInputConnection, MidiOutput, MidiOutputConnection};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

pub type Waker = Arc<dyn Fn() + Send + Sync>;

#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ManualPorts {
    pub out_name: String,
    pub in_names: Vec<String>,
    pub model: Option<Model>,
}

/// Hoe ver de verbinding met de Launchpad is. Alleen `Ready` en `Unverified` betekenen dat
/// zowel de lampjes (uitvoer) als de knoppen (invoer) open zijn.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LinkState {
    /// Nog geen Launchpad gevonden.
    #[default]
    Searching,
    /// Poorten worden geopend en het apparaat wordt in Programmer-modus gezet.
    Initializing,
    /// Uitvoer en invoer open; wachten op antwoord van het apparaat.
    Testing,
    /// Uitvoer en invoer werken (antwoord of knopdruk ontvangen).
    Ready,
    /// Uitvoer en invoer open, maar het apparaat antwoordde (nog) niet. Een knopdruk bevestigt.
    Unverified,
    /// Lampjes werken, maar geen enkele invoerpoort kon open: knoppen doen niets.
    LightsOnly,
    /// De poort is bezet, waarschijnlijk door een ander programma.
    InUse,
    /// Was verbonden, maar het apparaat verdween of een bericht faalde.
    Interrupted,
}

impl LinkState {
    pub fn label(self) -> &'static str {
        match self {
            LinkState::Searching => t!("Launchpad zoeken", "Looking for a Launchpad"),
            LinkState::Initializing => t!("Instellen", "Setting up"),
            LinkState::Testing => t!("Verbinding controleren", "Checking connection"),
            LinkState::Ready => t!("Klaar", "Ready"),
            LinkState::Unverified => t!("Verbonden", "Connected"),
            LinkState::LightsOnly => t!("Alleen lampjes", "Lights only"),
            LinkState::InUse => t!("In gebruik", "In use"),
            LinkState::Interrupted => t!("Verbinding onderbroken", "Connection interrupted"),
        }
    }

    /// Lampjes én knoppen zijn open.
    pub fn is_usable(self) -> bool {
        matches!(self, LinkState::Ready | LinkState::Unverified | LinkState::Testing)
    }
}

#[derive(Clone, Debug, Default)]
pub struct DeviceStatus {
    /// Alleen gevuld als lampjes én knoppen open zijn (zie `state`).
    pub connected: Option<PortChoice>,
    /// Het gevonden apparaat, ook als de verbinding maar half werkt.
    pub device: Option<PortChoice>,
    pub state: LinkState,
    /// Invoerpoorten die daadwerkelijk open zijn.
    pub inputs_open: Vec<String>,
    pub inputs: Vec<String>,
    pub outputs: Vec<String>,
    pub message: String,
}

enum Cmd {
    Text { text: String, color: Rgb, looping: bool, speed: u8 },
    StopText,
    Brightness(f32),
    Colors(LedColor),
    Manual(Option<ManualPorts>),
    PreferModel(Option<Model>),
    Rescan,
    Shutdown,
}

struct Shared {
    frame: Frame,
    palette: PaletteLayer,
    status: DeviceStatus,
}

/// Een knopdruk met het moment waarop hij binnenkwam (in de MIDI-callback).
#[derive(Clone, Copy, Debug)]
pub struct TimedPadEvent {
    pub event: PadEvent,
    pub at: Instant,
}

/// Een knopdruk gaat naar de app (UI) of, als er een "tap" is, rechtstreeks naar een speler-thread.
type Tap = Arc<Mutex<Option<Sender<TimedPadEvent>>>>;

pub struct DeviceManager {
    shared: Arc<Mutex<Shared>>,
    cmd: Sender<Cmd>,
    events: Receiver<TimedPadEvent>,
    tap: Tap,
    wake: Sender<()>,
    thread: Option<JoinHandle<()>>,
}

/// Directe lijn naar de Launchpad voor een speler die niet op de UI wacht:
/// beelden zetten (met paletkleuren) zonder vertraging.
#[derive(Clone)]
pub struct DeviceLink {
    shared: Arc<Mutex<Shared>>,
    wake: Sender<()>,
}

impl DeviceLink {
    pub fn set(&self, frame: &Frame, palette: &PaletteLayer) {
        set_shared(&self.shared, &self.wake, frame, palette);
    }
}

fn set_shared(shared: &Mutex<Shared>, wake: &Sender<()>, frame: &Frame, palette: &PaletteLayer) {
    let changed = match shared.lock() {
        Ok(mut s) if s.frame != *frame || s.palette != *palette => {
            s.frame = frame.clone();
            s.palette = *palette;
            true
        }
        _ => false,
    };
    if changed {
        // De device-thread meteen wakker maken in plaats van tot de volgende tik te wachten.
        let _ = wake.try_send(());
    }
}

impl DeviceManager {
    pub fn start(waker: Waker, manual: Option<ManualPorts>, prefer: Option<Model>) -> Self {
        let shared = Arc::new(Mutex::new(Shared { frame: Frame::default(), palette: [NO_PALETTE; 100], status: DeviceStatus::default() }));
        let (cmd_tx, cmd_rx) = unbounded();
        let (ev_tx, ev_rx) = unbounded();
        let (wake_tx, wake_rx) = bounded(1);
        let tap: Tap = Arc::new(Mutex::new(None));
        let s = shared.clone();
        let t = tap.clone();
        let thread =
            std::thread::Builder::new().name("launchpad".into()).spawn(move || Worker::new(s, cmd_rx, ev_tx, waker, manual, prefer, t, wake_rx).run()).expect("kan device-thread niet starten");
        Self { shared, cmd: cmd_tx, events: ev_rx, tap, wake: wake_tx, thread: Some(thread) }
    }

    /// Het gewenste beeld; de thread stuurt alleen wat veranderd is.
    pub fn set_frame(&self, frame: &Frame) {
        set_shared(&self.shared, &self.wake, frame, &[NO_PALETTE; 100]);
    }

    /// Lijn voor een speler-thread (zie `DeviceLink`).
    pub fn link(&self) -> DeviceLink {
        DeviceLink { shared: self.shared.clone(), wake: self.wake.clone() }
    }

    /// Knoppen rechtstreeks naar `tx` sturen (met tijdstempel) in plaats van naar de UI; `None` = terug naar de UI.
    pub fn set_tap(&self, tx: Option<Sender<TimedPadEvent>>) {
        if let Ok(mut t) = self.tap.lock() {
            *t = tx;
        }
    }

    pub fn status(&self) -> DeviceStatus {
        self.shared.lock().map(|s| s.status.clone()).unwrap_or_default()
    }

    /// Binnengekomen knoppen, met het moment waarop ze in de MIDI-callback aankwamen.
    pub fn poll_events(&self) -> Vec<TimedPadEvent> {
        self.events.try_iter().collect()
    }

    pub fn scroll_text(&self, text: &str, color: Rgb, looping: bool, speed: u8) {
        let _ = self.cmd.send(Cmd::Text { text: text.to_string(), color, looping, speed });
    }

    pub fn stop_text(&self) {
        let _ = self.cmd.send(Cmd::StopText);
    }

    /// Helderheid van alle lampjes: 1 = normaal, hoger maakt zwakke kleuren feller. Geldt ook na
    /// opnieuw verbinden.
    pub fn set_brightness(&self, level: f32) {
        let _ = self.cmd.send(Cmd::Brightness(level));
    }

    /// Hoe kleuren naar de lampjes vertaald worden (alleen modellen met RGB).
    pub fn set_colors(&self, colors: LedColor) {
        let _ = self.cmd.send(Cmd::Colors(colors));
    }

    pub fn set_manual(&self, manual: Option<ManualPorts>) {
        let _ = self.cmd.send(Cmd::Manual(manual));
    }

    pub fn set_preferred_model(&self, model: Option<Model>) {
        let _ = self.cmd.send(Cmd::PreferModel(model));
    }

    pub fn rescan(&self) {
        let _ = self.cmd.send(Cmd::Rescan);
    }

    /// Lampjes uit en apparaat terug naar normale modus.
    pub fn shutdown(&mut self) {
        let _ = self.cmd.send(Cmd::Shutdown);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

impl Drop for DeviceManager {
    fn drop(&mut self) {
        self.shutdown();
    }
}

/// Helderheid verdeeld over het apparaat zelf (exacte kleuren, maar niet elk model kan het en
/// nooit feller dan 1) en de kleuren die we sturen: (bericht, versterking van de kleuren).
fn split_brightness(proto: &Protocol, level: f32) -> (Option<Vec<u8>>, f32) {
    match proto.brightness(level) {
        Some(m) => (Some(m), level.max(1.0)),
        None => (None, level),
    }
}

struct Connection {
    choice: PortChoice,
    proto: Protocol,
    out: MidiOutputConnection,
    inputs: Vec<(String, MidiInputConnection<()>)>,
    /// Waarom invoerpoorten niet open gingen (poortnaam, fout).
    input_errors: Vec<(String, String)>,
    /// Er kwam iets binnen op een invoerpoort (antwoord op de inquiry of een knop).
    alive: Arc<AtomicBool>,
    opened_at: Instant,
    sent: [Led; 100],
    force_full: bool,
    /// Versterking van de kleuren (zie `split_brightness`).
    gain: f32,
}

/// Hoe lang we op het antwoord van het apparaat wachten voor we "niet bevestigd" tonen.
const VERIFY_TIMEOUT: Duration = Duration::from_millis(2500);

/// Lijkt deze fout op een poort die al door een ander programma gebruikt wordt?
/// Windows (WinMM) staat maar één programma per MIDI-poort toe en geeft dan een algemene fout.
fn looks_busy(err: &str) -> bool {
    let e = err.to_ascii_lowercase();
    e.contains("in use") || e.contains("busy") || e.contains("allocated") || e.contains("could not create") || e.contains("access")
}

/// Is dit een antwoord op een Universal Device Inquiry (`F0 7E <id> 06 02 …`)?
fn is_inquiry_reply(msg: &[u8]) -> bool {
    msg.len() >= 5 && msg[0] == 0xF0 && msg[1] == 0x7E && msg[3] == 0x06 && msg[4] == 0x02
}

struct Worker {
    shared: Arc<Mutex<Shared>>,
    cmd: Receiver<Cmd>,
    events: Sender<TimedPadEvent>,
    waker: Waker,
    manual: Option<ManualPorts>,
    prefer: Option<Model>,
    conn: Option<Connection>,
    brightness: f32,
    colors: LedColor,
    last_scan: Option<Instant>,
    budget: f32,
    last_push: Instant,
    /// Lopende tekst bezig: geen lampjes sturen tot dit moment.
    text_until: Option<Instant>,
    /// Er is een knop ingedrukt (onderbreekt lopende tekst).
    input_seen: Arc<AtomicBool>,
    last_state_check: Instant,
    tap: Tap,
    wake: Receiver<()>,
}

const TICK: Duration = Duration::from_millis(8);

/// Hoeveel van de `wanted` lampjes er nu verstuurd mogen worden op een model dat er maar `rate` per
/// seconde aankan. Telt de echte tijd: een nieuw beeld maakt de thread vaker wakker dan elke tik.
fn allowance(budget: &mut f32, elapsed: Duration, rate: f32, wanted: usize) -> usize {
    let burst = (rate * TICK.as_secs_f32() * 4.0).max(1.0);
    *budget = (*budget + rate * elapsed.as_secs_f32()).min(burst);
    let n = (*budget as usize).min(wanted);
    *budget -= n as f32;
    n
}

/// Wat een lampje toont is onbekend: gelijk aan geen enkele kleur, dus het wordt opnieuw gestuurd.
const UNKNOWN: Led = Led::Palette(0xFF);

impl Worker {
    #[allow(clippy::too_many_arguments)]
    fn new(shared: Arc<Mutex<Shared>>, cmd: Receiver<Cmd>, events: Sender<TimedPadEvent>, waker: Waker, manual: Option<ManualPorts>, prefer: Option<Model>, tap: Tap, wake: Receiver<()>) -> Self {
        Self {
            shared,
            cmd,
            events,
            waker,
            manual,
            prefer,
            conn: None,
            brightness: 1.0,
            colors: LedColor::Exact,
            last_scan: None,
            budget: 0.0,
            last_push: Instant::now(),
            text_until: None,
            input_seen: Arc::new(AtomicBool::new(false)),
            last_state_check: Instant::now(),
            tap,
            wake,
        }
    }

    fn run(mut self) {
        loop {
            while let Ok(cmd) = self.cmd.try_recv() {
                match cmd {
                    Cmd::Shutdown => {
                        self.disconnect(true);
                        return;
                    }
                    Cmd::Text { text, color, looping, speed } => {
                        if let Some(c) = &mut self.conn
                            && let Some(m) = c.proto.text_scroll(&text, color, looping, speed)
                        {
                            let _ = c.out.send(&m);
                            // Ruwe schatting van hoe lang de tekst erover doet.
                            let secs = 1.5 + text.chars().count() as f32 * 0.55 * 4.0 / speed.clamp(1, 7) as f32;
                            self.text_until = if looping { None } else { Some(Instant::now() + Duration::from_secs_f32(secs)) };
                            self.input_seen.store(false, Ordering::Relaxed);
                        }
                    }
                    Cmd::StopText => self.stop_text(),
                    Cmd::Brightness(l) => {
                        self.brightness = l;
                        if let Some(c) = &mut self.conn {
                            let (msg, gain) = split_brightness(&c.proto, l);
                            c.gain = gain;
                            if let Some(m) = msg {
                                let _ = c.out.send(&m);
                            }
                        }
                    }
                    Cmd::Colors(l) => self.colors = l,
                    Cmd::Manual(m) => {
                        self.manual = m;
                        self.disconnect(true);
                        self.last_scan = None;
                    }
                    Cmd::PreferModel(m) => {
                        self.prefer = m;
                        self.disconnect(true);
                        self.last_scan = None;
                    }
                    Cmd::Rescan => {
                        self.disconnect(true);
                        self.last_scan = None;
                    }
                }
            }

            let scan_due = self.last_scan.is_none_or(|t| t.elapsed() > Duration::from_millis(1500));
            if scan_due {
                self.last_scan = Some(Instant::now());
                self.scan();
            } else if self.conn.is_some() && self.last_state_check.elapsed() > Duration::from_millis(200) {
                // Antwoord van het apparaat snel tonen, niet pas bij de volgende scan.
                self.last_state_check = Instant::now();
                self.update_state();
            }

            self.push_frame();
            // Wacht tot de volgende tik, of korter als er een nieuw beeld klaarstaat.
            let _ = self.wake.recv_timeout(TICK);
        }
    }

    fn set_status(&self, f: impl FnOnce(&mut DeviceStatus)) {
        if let Ok(mut s) = self.shared.lock() {
            f(&mut s.status);
        }
    }

    fn list_ports() -> (Vec<String>, Vec<String>) {
        if ports::midi_off() {
            return Default::default();
        }
        let ins = MidiInput::new("PadPlay scan").map(|m| m.ports().iter().filter_map(|p| m.port_name(p).ok()).collect()).unwrap_or_default();
        let outs = MidiOutput::new("PadPlay scan").map(|m| m.ports().iter().filter_map(|p| m.port_name(p).ok()).collect()).unwrap_or_default();
        (ins, outs)
    }

    fn scan(&mut self) {
        let (ins, outs) = Self::list_ports();
        self.set_status(|s| {
            s.inputs = ins.clone();
            s.outputs = outs.clone();
        });
        if let Some(c) = &self.conn {
            let gone_out = !outs.contains(&c.choice.out_name);
            let gone_in = c.inputs.iter().any(|(n, _)| !ins.contains(n));
            if gone_out || gone_in {
                self.disconnect(false);
                self.set_status(|s| {
                    s.state = LinkState::Interrupted;
                    s.message = t!("Launchpad losgekoppeld. Steek hem weer in; hij wordt vanzelf opnieuw verbonden.", "Launchpad unplugged. Plug it back in and it reconnects by itself.").into();
                });
                (self.waker)();
                return;
            }
            // Knoppen nog niet bereikbaar: invoer opnieuw proberen (bijv. nadat Ableton sloot).
            if self.conn.as_ref().is_some_and(|c| c.inputs.is_empty()) {
                self.retry_inputs(&ins);
            }
            self.update_state();
            return;
        }
        let choice = match &self.manual {
            // Testkopie of venster van de AI naast een gewone PadPlay: de Launchpad met rust laten.
            _ if std::env::var_os("PADPLAY_NO_DEVICE").is_some() || crate::util::ai_home().is_some() => None,
            Some(m) if outs.contains(&m.out_name) => {
                let model = m.model.or_else(|| Model::detect(&m.out_name)).unwrap_or(Model::MiniMk3);
                Some(PortChoice { model, out_name: m.out_name.clone(), in_names: m.in_names.clone() })
            }
            _ => ports::choose(&ins, &outs, self.prefer),
        };
        let Some(choice) = choice else {
            self.set_status(|s| {
                s.connected = None;
                s.device = None;
                s.inputs_open.clear();
                s.state = LinkState::Searching;
                s.message = t!("Geen Launchpad gevonden. Je kunt de virtuele Launchpad gebruiken.", "No Launchpad found. You can use the Launchpad on screen.").into();
            });
            return;
        };
        self.set_status(|s| {
            s.device = Some(choice.clone());
            s.state = LinkState::Initializing;
            s.message = tf!("{} instellen…", "Setting up {}…", choice.model.name());
        });
        match self.connect(choice.clone()) {
            Ok(conn) => {
                self.conn = Some(conn);
                self.update_state();
                (self.waker)();
            }
            Err(e) => {
                let busy = looks_busy(&e.to_string());
                self.set_status(|s| {
                    s.connected = None;
                    s.inputs_open.clear();
                    s.state = if busy { LinkState::InUse } else { LinkState::Interrupted };
                    s.message = if busy {
                        tf!(
                            "{} is bezet. Waarschijnlijk gebruikt een ander programma (zoals Ableton) de Launchpad. Sluit dat programma of zet de Launchpad daar uit; PadPlay probeert het vanzelf opnieuw.",
                            "{} is in use, probably by another app such as Ableton. Close that app or turn off the Launchpad there; PadPlay keeps trying by itself.",
                            choice.model.name()
                        )
                    } else {
                        tf!("Kon {} niet openen: {e}", "Could not open {}: {e}", choice.out_name)
                    };
                });
                (self.waker)();
            }
        }
    }

    /// Open één invoerpoort; berichten gaan naar de app, en elk bericht bevestigt de verbinding.
    fn open_input(&self, name: &str, proto: Protocol, alive: &Arc<AtomicBool>) -> Result<MidiInputConnection<()>, String> {
        let mut midi_in = MidiInput::new("PadPlay").map_err(|e| e.to_string())?;
        midi_in.ignore(Ignore::None);
        let port = midi_in.ports().into_iter().find(|p| midi_in.port_name(p).ok().as_deref() == Some(name)).ok_or_else(|| t!("poort niet gevonden", "port not found").to_string())?;
        let tx = self.events.clone();
        let tap = self.tap.clone();
        let waker = self.waker.clone();
        let seen = self.input_seen.clone();
        let alive = alive.clone();
        midi_in
            .connect(
                &port,
                "PadPlay knoppen",
                move |_t, msg, _| {
                    if !alive.swap(true, Ordering::Relaxed) {
                        waker();
                    }
                    if is_inquiry_reply(msg) {
                        return;
                    }
                    if let Some(ev) = proto.decode(msg) {
                        let at = Instant::now();
                        seen.store(true, Ordering::Relaxed);
                        // Een speler-thread krijgt de knop direct (zonder op het scherm te wachten).
                        let tapped = tap.lock().ok().and_then(|t| t.as_ref().map(|s| s.send(TimedPadEvent { event: ev, at }).is_ok())).unwrap_or(false);
                        if !tapped {
                            let _ = tx.send(TimedPadEvent { event: ev, at });
                        }
                        waker();
                    }
                },
                (),
            )
            .map_err(|e| e.to_string())
    }

    fn connect(&self, choice: PortChoice) -> anyhow::Result<Connection> {
        let proto = Protocol::new(choice.model);
        let midi_out = MidiOutput::new("PadPlay")?;
        let port = midi_out
            .ports()
            .into_iter()
            .find(|p| midi_out.port_name(p).ok().as_deref() == Some(choice.out_name.as_str()))
            .ok_or_else(|| anyhow::anyhow!(t!("poort verdwenen", "the port disappeared")))?;
        let mut out = midi_out.connect(&port, "PadPlay licht").map_err(|e| anyhow::anyhow!("{e}"))?;

        // Eerst de invoer openen, zodat het antwoord op de inquiry niet gemist wordt.
        let alive = Arc::new(AtomicBool::new(false));
        let mut inputs = Vec::new();
        let mut input_errors = Vec::new();
        for name in &choice.in_names {
            match self.open_input(name, proto, &alive) {
                Ok(c) => inputs.push((name.clone(), c)),
                Err(e) => input_errors.push((name.clone(), e)),
            }
        }
        for m in proto.init() {
            out.send(&m).map_err(|e| anyhow::anyhow!("{e}"))?;
        }
        let (msg, gain) = split_brightness(&proto, self.brightness);
        if let Some(m) = msg {
            let _ = out.send(&m);
        }
        if choice.model.has_rgb() && !inputs.is_empty() {
            let _ = out.send(&Protocol::device_inquiry());
        }
        Ok(Connection { choice, proto, out, inputs, input_errors, alive, opened_at: Instant::now(), sent: [Led::default(); 100], force_full: true, gain })
    }

    /// Invoerpoorten opnieuw proberen terwijl alleen de lampjes werken.
    fn retry_inputs(&mut self, available: &[String]) {
        let Some(c) = &self.conn else { return };
        let (names, proto, alive) = (c.choice.in_names.clone(), c.proto, c.alive.clone());
        let mut opened = Vec::new();
        let mut errors = Vec::new();
        for name in names.iter().filter(|n| available.contains(n)) {
            match self.open_input(name, proto, &alive) {
                Ok(conn) => opened.push((name.clone(), conn)),
                Err(e) => errors.push((name.clone(), e)),
            }
        }
        let Some(c) = &mut self.conn else { return };
        if !opened.is_empty() {
            c.inputs = opened;
            c.input_errors.clear();
            c.opened_at = Instant::now();
            if c.choice.model.has_rgb() {
                let _ = c.out.send(&Protocol::device_inquiry());
            }
            (self.waker)();
        } else if !errors.is_empty() {
            c.input_errors = errors;
        }
    }

    /// Bepaal de status uit wat er werkelijk open is en of het apparaat antwoordde.
    fn update_state(&mut self) {
        let Some(c) = &self.conn else { return };
        let choice = c.choice.clone();
        let open: Vec<String> = c.inputs.iter().map(|(n, _)| n.clone()).collect();
        let alive = c.alive.load(Ordering::Relaxed);
        let waited = c.opened_at.elapsed() >= VERIFY_TIMEOUT;
        let name = choice.model.name();
        let (state, message) = if open.is_empty() {
            let busy = c.input_errors.iter().any(|(_, e)| looks_busy(e));
            let why = if choice.in_names.is_empty() {
                t!("PadPlay vond geen invoerpoort van de Launchpad.", "PadPlay found no input port for the Launchpad.").to_string()
            } else if busy {
                t!(
                    "De invoerpoort is bezet, waarschijnlijk door een ander programma (zoals Ableton). Sluit dat programma; PadPlay probeert het vanzelf opnieuw.",
                    "The input port is in use, probably by another app such as Ableton. Close that app; PadPlay keeps trying by itself."
                )
                .to_string()
            } else {
                let err = c.input_errors.first().map(|(n, e)| format!(" ({n}: {e})")).unwrap_or_default();
                tf!("De invoerpoort kon niet open{err}. PadPlay probeert het vanzelf opnieuw.", "The input port could not be opened{err}. PadPlay keeps trying by itself.")
            };
            (if busy { LinkState::InUse } else { LinkState::LightsOnly }, tf!("{name}: de lampjes werken, maar de knoppen niet. {why}", "{name}: the lights work, but the buttons don't. {why}"))
        } else if alive {
            (LinkState::Ready, tf!("{name} klaar", "{name} ready"))
        } else if !waited || !choice.model.has_rgb() {
            if choice.model.has_rgb() {
                (LinkState::Testing, tf!("{name}: verbinding controleren…", "{name}: checking the connection…"))
            } else {
                // Oudere modellen antwoorden niet op een inquiry; een knopdruk bevestigt.
                (LinkState::Unverified, tf!("{name} verbonden. Druk op een knop om te controleren of ze werken.", "{name} connected. Press any button to check that they work."))
            }
        } else {
            (
                LinkState::Unverified,
                tf!(
                    "{name} verbonden, maar hij antwoordde nog niet. Druk op een knop om te controleren of de knoppen werken.",
                    "{name} connected, but it has not answered yet. Press any button to check that the buttons work."
                ),
            )
        };
        let usable = state.is_usable();
        self.set_status(|s| {
            s.device = Some(choice.clone());
            s.connected = if usable { Some(choice.clone()) } else { None };
            s.inputs_open = open.clone();
            s.state = state;
            s.message = message.clone();
        });
    }

    fn disconnect(&mut self, polite: bool) {
        if let Some(mut c) = self.conn.take() {
            if polite {
                let black: Vec<(Pad, Rgb)> = c.proto.leds().into_iter().map(|p| (p, Rgb::BLACK)).collect();
                for m in c.proto.encode_leds(&black) {
                    let _ = c.out.send(&m);
                }
                for m in c.proto.shutdown() {
                    let _ = c.out.send(&m);
                }
            }
            // Invoer eerst sluiten, dan de uitvoer: alles netjes vrijgeven.
            for (_, i) in c.inputs.drain(..) {
                i.close();
            }
            c.out.close();
        }
        self.set_status(|s| {
            s.connected = None;
            s.inputs_open.clear();
            s.state = LinkState::Searching;
        });
    }

    fn stop_text(&mut self) {
        if let Some(c) = &mut self.conn {
            if let Some(m) = c.proto.stop_text() {
                let _ = c.out.send(&m);
            }
            c.force_full = true;
        }
        self.text_until = None;
    }

    fn push_frame(&mut self) {
        if let Some(until) = self.text_until {
            if self.input_seen.load(Ordering::Relaxed) {
                // Knop ingedrukt: tekst weg, gewoon verder spelen.
                self.stop_text();
            } else if Instant::now() < until {
                return;
            } else {
                self.text_until = None;
                if let Some(c) = &mut self.conn {
                    c.force_full = true;
                }
            }
        }
        let Some(c) = &mut self.conn else { return };
        let (frame, palette) = match self.shared.lock() {
            Ok(s) => (s.frame.clone(), s.palette),
            Err(_) => return,
        };
        let gain = c.gain;
        let colors = if c.choice.model.has_rgb() { self.colors } else { LedColor::Exact };
        let want = |p: Pad| {
            let i = p.index();
            let led = if palette[i] != NO_PALETTE { Led::Palette(palette[i] & 0x7F) } else { Led::Rgb(frame.0[i]) };
            // Bij Precies blijven paletkleuren exact; anders worden ze omgerekend.
            if gain == 1.0 && colors == LedColor::Exact { led } else { Led::Rgb(colors.apply(led.rgb().gain(gain))) }
        };
        let leds = c.proto.leds();
        if std::mem::take(&mut c.force_full) {
            c.sent = [UNKNOWN; 100];
        }
        let elapsed = self.last_push.elapsed();
        self.last_push = Instant::now();
        let mut changes: Vec<(Pad, Led)> = leds.iter().filter(|p| c.sent[p.index()] != want(**p)).map(|p| (*p, want(*p))).collect();
        // Oudere modellen sturen één bericht per lampje: houd het binnen hun snelheid.
        if !c.choice.model.has_rgb() {
            let n = allowance(&mut self.budget, elapsed, c.choice.model.max_messages_per_second() as f32, changes.len());
            changes.truncate(n);
        }
        if changes.is_empty() {
            return;
        }
        let mut failed = false;
        for m in c.proto.encode(&changes) {
            if c.out.send(&m).is_err() {
                failed = true;
                break;
            }
        }
        if failed {
            self.disconnect(false);
            self.set_status(|s| {
                s.state = LinkState::Interrupted;
                s.message = t!("Verbinding met de Launchpad verbroken. PadPlay probeert het vanzelf opnieuw.", "Lost the connection to the Launchpad. PadPlay keeps trying by itself.").into();
            });
            (self.waker)();
            return;
        }
        for (p, led) in changes {
            c.sent[p.index()] = led;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn older_models_never_get_more_than_they_can_handle() {
        // Een seconde lang elke 2 ms wakker gemaakt, met altijd genoeg te doen.
        let (mut budget, mut sent) = (0.0, 0);
        for _ in 0..500 {
            sent += allowance(&mut budget, Duration::from_millis(2), 400.0, 80);
        }
        assert!((380..=413).contains(&sent), "{sent}");
        // Na een pauze geen grote stoot, en niets te doen kost niets.
        assert!(allowance(&mut budget, Duration::from_secs(10), 400.0, 80) <= 13);
        assert_eq!(allowance(&mut budget, Duration::from_millis(8), 400.0, 0), 0);
        assert_ne!(UNKNOWN, Led::Palette(0x7F));
    }

    #[test]
    fn brightness_uses_the_device_when_it_can_and_colours_otherwise() {
        let mini = Protocol::new(Model::MiniMk3);
        let (msg, gain) = split_brightness(&mini, 0.5);
        assert_eq!((msg.unwrap()[7], gain), (64, 1.0));
        // Feller dan normaal: apparaat op vol, zwakke kleuren omhoog, tint blijft gelijk.
        let (msg, gain) = split_brightness(&mini, 1.5);
        assert_eq!((msg.unwrap()[7], gain), (127, 1.5));
        assert_eq!(Rgb::new(100, 50, 0).gain(gain), Rgb::new(150, 75, 0));
        assert_eq!(Rgb::new(255, 100, 0).gain(gain), Rgb::new(255, 100, 0), "vol blijft vol");
        // Zonder eigen helderheid: de kleuren zelf zwakker.
        let (msg, gain) = split_brightness(&Protocol::new(Model::Mk2), 0.5);
        assert_eq!((msg, gain), (None, 0.5));
        assert_eq!(Rgb::new(200, 100, 0).gain(gain), Rgb::new(100, 50, 0));
    }

    #[test]
    fn inquiry_reply_is_recognised() {
        // Antwoord van een Mini MK3 (Programmer's Reference): F0 7E 00 06 02 00 20 29 13 01 00 00 …
        assert!(is_inquiry_reply(&[0xF0, 0x7E, 0x00, 0x06, 0x02, 0x00, 0x20, 0x29, 0x13, 0x01, 0x00, 0x00, 0xF7]));
        assert!(!is_inquiry_reply(&Protocol::device_inquiry()));
        assert!(!is_inquiry_reply(&[0x90, 11, 127]));
    }

    #[test]
    fn only_full_connections_count_as_usable() {
        for s in [LinkState::LightsOnly, LinkState::InUse, LinkState::Interrupted, LinkState::Searching, LinkState::Initializing] {
            assert!(!s.is_usable(), "{s:?} mag niet als verbonden gelden");
        }
        assert!(LinkState::Ready.is_usable());
        assert!(looks_busy("could not create Windows MM MIDI input port"));
        assert!(!looks_busy("poort niet gevonden"));
    }
}
