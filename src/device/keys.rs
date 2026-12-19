//! MIDI-keyboards (en andere MIDI-instrumenten) die via USB aan de pc hangen.
//!
//! Plug and play: elke MIDI-ingang die geen Launchpad is, wordt vanzelf geopend zolang de Looper
//! open is. Uittrekken en terugsteken werkt ook. Heeft het keyboard ook een MIDI-uitgang, dan kan
//! PadPlay een loop terugspelen met de klanken van het keyboard zelf.

use super::manager::Waker;
use super::model::Model;
use crossbeam_channel::{Receiver, Sender, unbounded};
use midir::{Ignore, MidiInput, MidiInputConnection, MidiOutput, MidiOutputConnection};
use std::collections::BinaryHeap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Een bericht van het keyboard, met het moment waarop het binnenkwam.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct KeyEvent {
    pub at: Instant,
    /// Status met kanaal, data 1, data 2.
    pub msg: [u8; 3],
}

impl KeyEvent {
    pub fn channel(&self) -> u8 {
        self.msg[0] & 0x0F
    }

    /// (toets, kracht) als dit een aanslag is.
    pub fn note_on(&self) -> Option<(u8, u8)> {
        (self.msg[0] & 0xF0 == 0x90 && self.msg[2] > 0).then_some((self.msg[1], self.msg[2]))
    }

    pub fn note_off(&self) -> Option<u8> {
        (self.msg[0] & 0xF0 == 0x80 || self.msg[0] & 0xF0 == 0x90 && self.msg[2] == 0).then_some(self.msg[1])
    }

    /// Sustainpedaal.
    pub fn pedal(&self) -> Option<bool> {
        (self.msg[0] & 0xF0 == 0xB0 && self.msg[1] == 64).then_some(self.msg[2] >= 64)
    }
}

/// Alleen berichten die bij een kanaal horen (geen klok, actieve detectie of SysEx).
fn decode(msg: &[u8]) -> Option<[u8; 3]> {
    let status = *msg.first()?;
    if !(0x80..0xF0).contains(&status) {
        return None;
    }
    Some([status, msg.get(1).copied().unwrap_or(0) & 0x7F, msg.get(2).copied().unwrap_or(0) & 0x7F])
}

/// Hoort deze poort bij een Launchpad (die openen we hier niet)?
pub fn is_launchpad(name: &str) -> bool {
    let c: String = name.to_ascii_lowercase().chars().filter(|c| c.is_ascii_alphanumeric()).collect();
    Model::detect(name).is_some() || c.contains("launchpad") || c.contains("lpminimk3") || c.contains("lppromk3") || c.contains("lpx")
}

/// Uitgangen die geen echt instrument zijn.
fn is_software_synth(name: &str) -> bool {
    name.contains("Microsoft GS")
}

/// Iets dat op een vast moment naar het keyboard moet.
#[derive(PartialEq, Eq)]
struct Due(Instant, u32, [u8; 3]);

impl Ord for Due {
    fn cmp(&self, o: &Self) -> std::cmp::Ordering {
        // Vroegste bovenaan.
        (o.0, o.1).cmp(&(self.0, self.1))
    }
}

impl PartialOrd for Due {
    fn partial_cmp(&self, o: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(o))
    }
}

enum Out {
    Send(Instant, [u8; 3]),
    /// Alles vergeten en alle noten los.
    Silence,
}

#[derive(Default)]
struct Shared {
    inputs: Vec<String>,
    output: Option<String>,
}

pub struct MidiKeys {
    rx: Receiver<KeyEvent>,
    out: Sender<Out>,
    shared: Arc<Mutex<Shared>>,
    enabled: Arc<AtomicBool>,
    stop: Arc<AtomicBool>,
}

impl MidiKeys {
    /// Begint uitgeschakeld: zolang niemand het keyboard nodig heeft blijft het vrij voor andere
    /// programma's.
    pub fn start(waker: Waker) -> Self {
        let (tx, rx) = unbounded();
        let (out, out_rx) = unbounded();
        let shared = Arc::new(Mutex::new(Shared::default()));
        let enabled = Arc::new(AtomicBool::new(false));
        let stop = Arc::new(AtomicBool::new(false));
        let conn: Arc<Mutex<Option<MidiOutputConnection>>> = Arc::new(Mutex::new(None));
        if !super::ports::midi_off() {
            let (s, e, st, c) = (shared.clone(), enabled.clone(), stop.clone(), conn.clone());
            let _ = std::thread::Builder::new().name("midi-keys".into()).spawn(move || run(tx, s, e, st, c, waker));
            let st = stop.clone();
            let _ = std::thread::Builder::new().name("midi-uit".into()).spawn(move || play_out(out_rx, conn, st));
        }
        Self { rx, out, shared, enabled, stop }
    }

    pub fn poll(&self) -> Vec<KeyEvent> {
        self.rx.try_iter().collect()
    }

    /// Namen van de verbonden keyboards.
    pub fn connected(&self) -> Vec<String> {
        self.shared.lock().map(|s| s.inputs.clone()).unwrap_or_default()
    }

    /// Kan PadPlay het keyboard zelf laten spelen?
    pub fn can_play(&self) -> bool {
        self.shared.lock().is_ok_and(|s| s.output.is_some())
    }

    pub fn set_enabled(&self, on: bool) {
        if self.enabled.swap(on, Ordering::Relaxed) && !on {
            self.silence();
        }
    }

    /// Op een vast moment naar het keyboard sturen.
    pub fn send_at(&self, at: Instant, msg: [u8; 3]) {
        let _ = self.out.send(Out::Send(at, msg));
    }

    pub fn silence(&self) {
        let _ = self.out.send(Out::Silence);
    }
}

impl Drop for MidiKeys {
    fn drop(&mut self) {
        self.silence();
        self.stop.store(true, Ordering::Relaxed);
    }
}

fn send(conn: &Mutex<Option<MidiOutputConnection>>, msg: [u8; 3]) {
    if let Ok(mut c) = conn.lock()
        && let Some(c) = c.as_mut()
    {
        let n = if matches!(msg[0] & 0xF0, 0xC0 | 0xD0) { 2 } else { 3 };
        let _ = c.send(&msg[..n]);
    }
}

/// Stuurt berichten op hun moment (tot op ongeveer een milliseconde).
fn play_out(rx: Receiver<Out>, conn: Arc<Mutex<Option<MidiOutputConnection>>>, stop: Arc<AtomicBool>) {
    let mut heap: BinaryHeap<Due> = BinaryHeap::new();
    let mut n = 0u32;
    loop {
        let wait = heap.peek().map_or(Duration::from_millis(200), |d| d.0.saturating_duration_since(Instant::now()));
        match rx.recv_timeout(wait) {
            Ok(Out::Send(at, msg)) => {
                n = n.wrapping_add(1);
                heap.push(Due(at, n, msg));
            }
            Ok(Out::Silence) => {
                heap.clear();
                for ch in 0..16u8 {
                    send(&conn, [0xB0 | ch, 64, 0]);
                    send(&conn, [0xB0 | ch, 123, 0]);
                }
            }
            Err(crossbeam_channel::RecvTimeoutError::Timeout) => {}
            Err(_) => return,
        }
        let now = Instant::now();
        while heap.peek().is_some_and(|d| d.0 <= now) {
            if let Some(Due(_, _, msg)) = heap.pop() {
                send(&conn, msg);
            }
        }
        if stop.load(Ordering::Relaxed) && rx.is_empty() {
            return;
        }
    }
}

fn run(tx: Sender<KeyEvent>, shared: Arc<Mutex<Shared>>, enabled: Arc<AtomicBool>, stop: Arc<AtomicBool>, out: Arc<Mutex<Option<MidiOutputConnection>>>, waker: Waker) {
    let mut conns: Vec<(String, MidiInputConnection<()>)> = Vec::new();
    // Poorten die niet open wilden (bv. in gebruik door een ander programma): niet elke keer opnieuw.
    let mut failed: Vec<(String, Instant)> = Vec::new();
    let mut output: Option<String> = None;
    while !stop.load(Ordering::Relaxed) {
        let on = enabled.load(Ordering::Relaxed);
        if !on && conns.is_empty() && output.is_none() {
            std::thread::sleep(Duration::from_millis(150));
            continue;
        }
        let names: Vec<String> = MidiInput::new("PadPlay keys").map(|m| m.ports().iter().filter_map(|p| m.port_name(p).ok()).collect()).unwrap_or_default();
        conns.retain(|(n, _)| on && names.contains(n));
        failed.retain(|(_, t)| t.elapsed() < Duration::from_secs(10));
        if on {
            for name in &names {
                if is_launchpad(name) || conns.iter().any(|(n, _)| n == name) || failed.iter().any(|(n, _)| n == name) {
                    continue;
                }
                match open(name, tx.clone(), waker.clone()) {
                    Some(c) => conns.push((name.clone(), c)),
                    None => failed.push((name.clone(), Instant::now())),
                }
            }
        }
        let (wanted, found) = if on && !conns.is_empty() { find_output(conns.iter().map(|c| c.0.as_str())) } else { (None, None) };
        if wanted != output {
            output = None;
            let opened = found.and_then(|(m, p)| m.connect(&p, "PadPlay keyboard").ok());
            if opened.is_some() {
                output = wanted;
            }
            if let Ok(mut c) = out.lock() {
                *c = opened;
            }
        }
        let now: Vec<String> = conns.iter().map(|(n, _)| n.clone()).collect();
        if let Ok(mut s) = shared.lock()
            && (s.inputs != now || s.output != output)
        {
            s.inputs = now;
            s.output = output.clone();
            drop(s);
            waker();
        }
        for _ in 0..8 {
            if enabled.load(Ordering::Relaxed) != on || stop.load(Ordering::Relaxed) {
                break;
            }
            std::thread::sleep(Duration::from_millis(150));
        }
    }
}

type OutPort = (MidiOutput, midir::MidiOutputPort);

/// De uitgang die bij een van de ingangen hoort: dezelfde naam, anders het eerste echte instrument.
fn find_output<'a>(inputs: impl Iterator<Item = &'a str>) -> (Option<String>, Option<OutPort>) {
    let Ok(m) = MidiOutput::new("PadPlay keyboard") else { return (None, None) };
    let inputs: Vec<String> = inputs.map(plain).collect();
    let ports: Vec<_> = m.ports().into_iter().filter_map(|p| Some((m.port_name(&p).ok()?, p))).filter(|(n, _)| !is_launchpad(n) && !is_software_synth(n)).collect();
    let Some((name, port)) = ports.iter().find(|(n, _)| inputs.contains(&plain(n))).or(ports.first()).cloned() else { return (None, None) };
    (Some(name), Some((m, port)))
}

/// Naam zonder het volgnummer dat Windows erachter zet.
fn plain(name: &str) -> String {
    name.trim_end_matches(|c: char| c.is_ascii_digit() || c == ' ').to_string()
}

fn open(name: &str, tx: Sender<KeyEvent>, waker: Waker) -> Option<MidiInputConnection<()>> {
    let mut input = MidiInput::new("PadPlay keyboard").ok()?;
    input.ignore(Ignore::All);
    let port = input.ports().into_iter().find(|p| input.port_name(p).ok().as_deref() == Some(name))?;
    input
        .connect(
            &port,
            "PadPlay keyboard",
            move |_t, msg, _| {
                if let Some(msg) = decode(msg) {
                    let _ = tx.send(KeyEvent { at: Instant::now(), msg });
                    waker();
                }
            },
            (),
        )
        .ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_keyboard_messages_on_any_channel() {
        let ev = |m: &[u8]| decode(m).map(|msg| KeyEvent { at: Instant::now(), msg });
        assert_eq!(ev(&[0x90, 60, 100]).unwrap().note_on(), Some((60, 100)));
        let off = ev(&[0x93, 60, 0]).unwrap();
        assert_eq!((off.note_on(), off.note_off(), off.channel()), (None, Some(60), 3));
        assert_eq!(ev(&[0x8F, 61, 40]).unwrap().note_off(), Some(61));
        assert_eq!(ev(&[0xB0, 64, 127]).unwrap().pedal(), Some(true));
        assert_eq!(ev(&[0xB2, 64, 10]).unwrap().pedal(), Some(false));
        for junk in [&[0xF8u8][..], &[0xFE], &[0xF0, 1, 2], &[]] {
            assert!(ev(junk).is_none());
        }
    }

    #[test]
    fn launchpads_and_the_windows_synth_are_left_alone() {
        assert!(is_launchpad("LPMiniMK3 MIDI") && is_launchpad("MIDIIN2 (LPMiniMK3 MIDI)") && is_launchpad("Launchpad Pro"));
        assert!(!is_launchpad("Digital Workstation-1") && !is_launchpad("Arturia KeyStep 37") && !is_launchpad("Launchkey 49 MK3"));
        assert!(is_software_synth("Microsoft GS Wavetable Synth 0"));
        assert_eq!(plain("Digital Workstation 1"), plain("Digital Workstation 2"));
    }

    #[test]
    fn messages_go_out_in_order() {
        let t = Instant::now();
        let mut h = BinaryHeap::new();
        h.push(Due(t + Duration::from_millis(5), 1, [1, 0, 0]));
        h.push(Due(t, 2, [2, 0, 0]));
        h.push(Due(t, 3, [3, 0, 0]));
        let order: Vec<u8> = std::iter::from_fn(|| h.pop()).map(|d| d.2[0]).collect();
        assert_eq!(order, [2, 3, 1]);
    }
}
