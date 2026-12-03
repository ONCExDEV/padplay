//! Achtergrond-thread die de Launchpad zoekt, verbindt, lampjes ververst en knoppen doorgeeft.
//! Plug and play: insteken is genoeg, uittrekken en terugsteken ook.

use super::color::Rgb;
use super::grid::{Frame, Pad, PadEvent};
use super::model::Model;
use super::ports::{self, PortChoice};
use super::protocol::Protocol;
use crossbeam_channel::{Receiver, Sender, unbounded};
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

#[derive(Clone, Debug, Default)]
pub struct DeviceStatus {
    pub connected: Option<PortChoice>,
    pub inputs: Vec<String>,
    pub outputs: Vec<String>,
    pub message: String,
}

enum Cmd {
    Text { text: String, color: Rgb, looping: bool, speed: u8 },
    StopText,
    Brightness(f32),
    Manual(Option<ManualPorts>),
    PreferModel(Option<Model>),
    Rescan,
    Shutdown,
}

struct Shared {
    frame: Frame,
    status: DeviceStatus,
}

pub struct DeviceManager {
    shared: Arc<Mutex<Shared>>,
    cmd: Sender<Cmd>,
    events: Receiver<PadEvent>,
    thread: Option<JoinHandle<()>>,
}

impl DeviceManager {
    pub fn start(waker: Waker, manual: Option<ManualPorts>, prefer: Option<Model>) -> Self {
        let shared = Arc::new(Mutex::new(Shared { frame: Frame::default(), status: DeviceStatus::default() }));
        let (cmd_tx, cmd_rx) = unbounded();
        let (ev_tx, ev_rx) = unbounded();
        let s = shared.clone();
        let thread = std::thread::Builder::new()
            .name("launchpad".into())
            .spawn(move || Worker::new(s, cmd_rx, ev_tx, waker, manual, prefer).run())
            .expect("kan device-thread niet starten");
        Self { shared, cmd: cmd_tx, events: ev_rx, thread: Some(thread) }
    }

    /// Het gewenste beeld; de thread stuurt alleen wat veranderd is.
    pub fn set_frame(&self, frame: &Frame) {
        if let Ok(mut s) = self.shared.lock()
            && s.frame != *frame {
                s.frame = frame.clone();
            }
    }

    pub fn status(&self) -> DeviceStatus {
        self.shared.lock().map(|s| s.status.clone()).unwrap_or_default()
    }

    pub fn poll_events(&self) -> Vec<PadEvent> {
        self.events.try_iter().collect()
    }

    pub fn scroll_text(&self, text: &str, color: Rgb, looping: bool, speed: u8) {
        let _ = self.cmd.send(Cmd::Text { text: text.to_string(), color, looping, speed });
    }

    pub fn stop_text(&self) {
        let _ = self.cmd.send(Cmd::StopText);
    }

    pub fn set_brightness(&self, level: f32) {
        let _ = self.cmd.send(Cmd::Brightness(level));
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

struct Connection {
    choice: PortChoice,
    proto: Protocol,
    out: MidiOutputConnection,
    _inputs: Vec<MidiInputConnection<()>>,
    sent: Frame,
    force_full: bool,
}

struct Worker {
    shared: Arc<Mutex<Shared>>,
    cmd: Receiver<Cmd>,
    events: Sender<PadEvent>,
    waker: Waker,
    manual: Option<ManualPorts>,
    prefer: Option<Model>,
    conn: Option<Connection>,
    last_scan: Option<Instant>,
    budget: f32,
    /// Lopende tekst bezig: geen lampjes sturen tot dit moment.
    text_until: Option<Instant>,
    /// Er is een knop ingedrukt (onderbreekt lopende tekst).
    input_seen: Arc<AtomicBool>,
}

const TICK: Duration = Duration::from_millis(8);

impl Worker {
    fn new(
        shared: Arc<Mutex<Shared>>,
        cmd: Receiver<Cmd>,
        events: Sender<PadEvent>,
        waker: Waker,
        manual: Option<ManualPorts>,
        prefer: Option<Model>,
    ) -> Self {
        Self { shared, cmd, events, waker, manual, prefer, conn: None, last_scan: None, budget: 0.0, text_until: None, input_seen: Arc::new(AtomicBool::new(false)) }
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
                            && let Some(m) = c.proto.text_scroll(&text, color, looping, speed) {
                                let _ = c.out.send(&m);
                                // Ruwe schatting van hoe lang de tekst erover doet.
                                let secs = 1.5 + text.chars().count() as f32 * 0.55 * 4.0 / speed.clamp(1, 7) as f32;
                                self.text_until = if looping { None } else { Some(Instant::now() + Duration::from_secs_f32(secs)) };
                                self.input_seen.store(false, Ordering::Relaxed);
                            }
                    }
                    Cmd::StopText => self.stop_text(),
                    Cmd::Brightness(l) => {
                        if let Some(c) = &mut self.conn
                            && let Some(m) = c.proto.brightness(l) {
                                let _ = c.out.send(&m);
                            }
                    }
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
            }

            self.push_frame();
            std::thread::sleep(TICK);
        }
    }

    fn set_status(&self, f: impl FnOnce(&mut DeviceStatus)) {
        if let Ok(mut s) = self.shared.lock() {
            f(&mut s.status);
        }
    }

    fn list_ports() -> (Vec<String>, Vec<String>) {
        let ins = MidiInput::new("PadPlay scan")
            .map(|m| m.ports().iter().filter_map(|p| m.port_name(p).ok()).collect())
            .unwrap_or_default();
        let outs = MidiOutput::new("PadPlay scan")
            .map(|m| m.ports().iter().filter_map(|p| m.port_name(p).ok()).collect())
            .unwrap_or_default();
        (ins, outs)
    }

    fn scan(&mut self) {
        let (ins, outs) = Self::list_ports();
        self.set_status(|s| {
            s.inputs = ins.clone();
            s.outputs = outs.clone();
        });
        if let Some(c) = &self.conn {
            if !outs.contains(&c.choice.out_name) {
                self.disconnect(false);
                self.set_status(|s| s.message = "Launchpad losgekoppeld".into());
                (self.waker)();
            }
            return;
        }
        let choice = match &self.manual {
            Some(m) if outs.contains(&m.out_name) => {
                let model = m.model.or_else(|| Model::detect(&m.out_name)).unwrap_or(Model::MiniMk3);
                Some(PortChoice { model, out_name: m.out_name.clone(), in_names: m.in_names.clone() })
            }
            _ => ports::choose(&ins, &outs, self.prefer),
        };
        let Some(choice) = choice else {
            self.set_status(|s| {
                s.connected = None;
                s.message = "Geen Launchpad gevonden. Je kunt de virtuele Launchpad gebruiken.".into();
            });
            return;
        };
        match self.connect(choice.clone()) {
            Ok(conn) => {
                self.conn = Some(conn);
                self.set_status(|s| {
                    s.connected = Some(choice.clone());
                    s.message = format!("{} verbonden", choice.model.name());
                });
                (self.waker)();
            }
            Err(e) => {
                self.set_status(|s| {
                    s.connected = None;
                    s.message = format!("Kon {} niet openen: {e}", choice.out_name);
                });
            }
        }
    }

    fn connect(&self, choice: PortChoice) -> anyhow::Result<Connection> {
        let proto = Protocol::new(choice.model);
        let midi_out = MidiOutput::new("PadPlay")?;
        let port = midi_out
            .ports()
            .into_iter()
            .find(|p| midi_out.port_name(p).ok().as_deref() == Some(choice.out_name.as_str()))
            .ok_or_else(|| anyhow::anyhow!("poort verdwenen"))?;
        let mut out = midi_out.connect(&port, "PadPlay licht").map_err(|e| anyhow::anyhow!("{e}"))?;
        for m in proto.init() {
            out.send(&m).map_err(|e| anyhow::anyhow!("{e}"))?;
        }

        let mut inputs = Vec::new();
        for name in &choice.in_names {
            let Ok(mut midi_in) = MidiInput::new("PadPlay") else { continue };
            midi_in.ignore(Ignore::None);
            let Some(port) = midi_in.ports().into_iter().find(|p| midi_in.port_name(p).ok().as_deref() == Some(name.as_str()))
            else {
                continue;
            };
            let tx = self.events.clone();
            let waker = self.waker.clone();
            let seen = self.input_seen.clone();
            let p = proto;
            let conn = midi_in.connect(
                &port,
                "PadPlay knoppen",
                move |_t, msg, _| {
                    if let Some(ev) = p.decode(msg) {
                        seen.store(true, Ordering::Relaxed);
                        let _ = tx.send(ev);
                        waker();
                    }
                },
                (),
            );
            if let Ok(c) = conn {
                inputs.push(c);
            }
        }
        Ok(Connection { choice, proto, out, _inputs: inputs, sent: Frame::default(), force_full: true })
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
            c.out.close();
        }
        self.set_status(|s| s.connected = None);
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
        let desired = match self.shared.lock() {
            Ok(s) => s.frame.clone(),
            Err(_) => return,
        };
        let leds = c.proto.leds();
        let mut changes: Vec<(Pad, Rgb)> = leds
            .iter()
            .filter(|p| c.force_full || c.sent.get(**p) != desired.get(**p))
            .map(|p| (*p, desired.get(*p)))
            .collect();
        if changes.is_empty() {
            return;
        }
        // Oudere modellen sturen één bericht per lampje: houd het binnen hun snelheid.
        let per_tick = c.choice.model.max_messages_per_second() as f32 * TICK.as_secs_f32();
        if !c.choice.model.has_rgb() {
            self.budget = (self.budget + per_tick).min(per_tick * 4.0);
            let n = (self.budget as usize).max(1).min(changes.len());
            changes.truncate(n);
            self.budget -= n as f32;
        }
        let mut failed = false;
        for m in c.proto.encode_leds(&changes) {
            if c.out.send(&m).is_err() {
                failed = true;
                break;
            }
        }
        if failed {
            self.disconnect(false);
            self.set_status(|s| s.message = "Verbinding met Launchpad verbroken".into());
            (self.waker)();
            return;
        }
        for (p, col) in changes {
            c.sent.set(p, col);
        }
        c.force_full = false;
    }
}
