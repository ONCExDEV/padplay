//! MIDI-keyboards (en andere MIDI-instrumenten) die via USB aan de pc hangen.
//!
//! Plug and play: elke MIDI-ingang die geen Launchpad is, wordt vanzelf geopend. Uittrekken en
//! terugsteken werkt ook. Alle kanalen tellen mee (een keyboard stuurt meestal op kanaal 1).

use super::model::Model;
use crossbeam_channel::{Receiver, Sender, unbounded};
use midir::{Ignore, MidiInput, MidiInputConnection};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub type Waker = Arc<dyn Fn() + Send + Sync>;

/// Wat een keyboard kan sturen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyMsg {
    NoteOn {
        note: u8,
        vel: u8,
    },
    NoteOff {
        note: u8,
    },
    /// Sustainpedaal (CC 64).
    Sustain(bool),
    /// Overige regelaars en pitch bend, ongewijzigd doorgeven (status zonder kanaal, data1, data2).
    Raw([u8; 3]),
}

/// Een MIDI-bericht omzetten (None = niet interessant, zoals klok of actieve detectie).
pub fn decode(msg: &[u8]) -> Option<KeyMsg> {
    let status = *msg.first()?;
    if !(0x80..0xF0).contains(&status) {
        return None;
    }
    let d1 = msg.get(1).copied().unwrap_or(0) & 0x7F;
    let d2 = msg.get(2).copied().unwrap_or(0) & 0x7F;
    match status & 0xF0 {
        0x90 if d2 > 0 => Some(KeyMsg::NoteOn { note: d1, vel: d2 }),
        0x90 | 0x80 => Some(KeyMsg::NoteOff { note: d1 }),
        0xB0 if d1 == 64 => Some(KeyMsg::Sustain(d2 >= 64)),
        // Modulatie, expressie, sostenuto, soft-pedaal; pitch bend.
        0xB0 if matches!(d1, 1 | 2 | 11 | 66 | 67) => Some(KeyMsg::Raw([0xB0, d1, d2])),
        0xE0 => Some(KeyMsg::Raw([0xE0, d1, d2])),
        _ => None,
    }
}

/// Hoort deze ingang bij een Launchpad (die openen we hier niet)?
pub fn is_launchpad(name: &str) -> bool {
    let c: String = name.to_ascii_lowercase().chars().filter(|c| c.is_ascii_alphanumeric()).collect();
    Model::detect(name).is_some() || c.contains("launchpad") || c.contains("lpminimk3") || c.contains("lppromk3") || c.contains("lpx")
}

struct Shared {
    /// Namen van de verbonden keyboards.
    connected: Vec<String>,
    /// Ingangen die niet geopend mogen worden (de Launchpad die de app al gebruikt).
    exclude: Vec<String>,
}

pub struct MidiKeys {
    rx: Receiver<KeyMsg>,
    shared: Arc<Mutex<Shared>>,
    enabled: Arc<AtomicBool>,
    stop: Arc<AtomicBool>,
}

impl MidiKeys {
    pub fn start(waker: Waker, enabled: bool) -> Self {
        let (tx, rx) = unbounded();
        let shared = Arc::new(Mutex::new(Shared { connected: Vec::new(), exclude: Vec::new() }));
        let enabled = Arc::new(AtomicBool::new(enabled));
        let stop = Arc::new(AtomicBool::new(false));
        let (s, e, st) = (shared.clone(), enabled.clone(), stop.clone());
        let _ = std::thread::Builder::new().name("midi-keys".into()).spawn(move || run(tx, s, e, st, waker));
        Self { rx, shared, enabled, stop }
    }

    pub fn poll(&self) -> Vec<KeyMsg> {
        self.rx.try_iter().collect()
    }

    pub fn connected(&self) -> Vec<String> {
        self.shared.lock().map(|s| s.connected.clone()).unwrap_or_default()
    }

    pub fn set_enabled(&self, on: bool) {
        self.enabled.store(on, Ordering::Relaxed);
    }

    pub fn set_exclude(&self, names: &[String]) {
        if let Ok(mut s) = self.shared.lock()
            && s.exclude != names
        {
            s.exclude = names.to_vec();
        }
    }
}

impl Drop for MidiKeys {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

fn run(tx: Sender<KeyMsg>, shared: Arc<Mutex<Shared>>, enabled: Arc<AtomicBool>, stop: Arc<AtomicBool>, waker: Waker) {
    let mut conns: Vec<(String, MidiInputConnection<()>)> = Vec::new();
    // Ingangen die niet open wilden (bv. al in gebruik door een ander programma): niet elke keer opnieuw.
    let mut failed: Vec<(String, Instant)> = Vec::new();
    while !stop.load(Ordering::Relaxed) {
        let on = enabled.load(Ordering::Relaxed);
        let names: Vec<String> = MidiInput::new("PadPlay keys").map(|m| m.ports().iter().filter_map(|p| m.port_name(p).ok()).collect()).unwrap_or_default();
        let exclude = shared.lock().map(|s| s.exclude.clone()).unwrap_or_default();
        let before = conns.len();
        // Weg, uitgezet of inmiddels de Launchpad: loslaten.
        conns.retain(|(n, _)| on && names.contains(n) && !exclude.contains(n));
        failed.retain(|(_, t)| t.elapsed() < Duration::from_secs(10));
        if on {
            for name in &names {
                if is_launchpad(name) || exclude.contains(name) || conns.iter().any(|(n, _)| n == name) || failed.iter().any(|(n, _)| n == name) {
                    continue;
                }
                match open(name, tx.clone(), waker.clone()) {
                    Some(c) => conns.push((name.clone(), c)),
                    None => failed.push((name.clone(), Instant::now())),
                }
            }
        }
        if conns.len() != before || shared.lock().map(|s| s.connected.len() != conns.len()).unwrap_or(false) {
            if let Ok(mut s) = shared.lock() {
                s.connected = conns.iter().map(|(n, _)| n.clone()).collect();
            }
            waker();
        }
        std::thread::sleep(Duration::from_millis(1500));
    }
}

fn open(name: &str, tx: Sender<KeyMsg>, waker: Waker) -> Option<MidiInputConnection<()>> {
    let mut input = MidiInput::new("PadPlay keyboard").ok()?;
    input.ignore(Ignore::All);
    let port = input.ports().into_iter().find(|p| input.port_name(p).ok().as_deref() == Some(name))?;
    input
        .connect(
            &port,
            "PadPlay keyboard",
            move |_t, msg, _| {
                if let Some(m) = decode(msg) {
                    let _ = tx.send(m);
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
        assert_eq!(decode(&[0x90, 60, 100]), Some(KeyMsg::NoteOn { note: 60, vel: 100 }));
        assert_eq!(decode(&[0x93, 60, 0]), Some(KeyMsg::NoteOff { note: 60 }));
        assert_eq!(decode(&[0x8F, 61, 40]), Some(KeyMsg::NoteOff { note: 61 }));
        assert_eq!(decode(&[0xB0, 64, 127]), Some(KeyMsg::Sustain(true)));
        assert_eq!(decode(&[0xB2, 64, 10]), Some(KeyMsg::Sustain(false)));
        assert_eq!(decode(&[0xE0, 0, 64]), Some(KeyMsg::Raw([0xE0, 0, 64])));
        assert_eq!(decode(&[0xB0, 1, 30]), Some(KeyMsg::Raw([0xB0, 1, 30])));
        assert_eq!(decode(&[0xF8]), None);
        assert_eq!(decode(&[0xFE]), None);
        assert_eq!(decode(&[0xB0, 7, 100]), None);
        assert_eq!(decode(&[]), None);
    }

    #[test]
    fn launchpads_are_left_alone() {
        assert!(is_launchpad("LPMiniMK3 MIDI"));
        assert!(is_launchpad("MIDIIN2 (LPMiniMK3 MIDI)"));
        assert!(is_launchpad("Launchpad Pro"));
        assert!(!is_launchpad("Arturia KeyStep 37"));
        assert!(!is_launchpad("Digital Piano"));
        assert!(!is_launchpad("Launchkey 49 MK3"));
    }
}
