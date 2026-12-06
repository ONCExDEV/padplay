//! Leg twee gespiegelde MIDI-signalen vast met dezelfde monotone klok.

use super::layout::pad_to_note;
use crate::device::{Model, protocol::Protocol};
use anyhow::{Context, bail, ensure};
use crossbeam_channel::{Sender, bounded};
use midir::{Ignore, MidiInput, MidiInputConnection};
use serde::{Deserialize, Serialize};
use std::io::{BufWriter, Write};
use std::sync::Arc;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

const MAX_PACKETS: usize = 40_000;
const MAX_PACKET_BYTES: usize = 1024;
const MAX_CAPTURE_BYTES: usize = 2_000_000;

#[derive(Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Tap {
    PadInput,
    ReferenceOutput,
}

#[derive(Deserialize, Serialize)]
pub(super) struct Packet {
    pub at_us: u64,
    pub tap: Tap,
    pub bytes: Vec<u8>,
}

#[derive(Serialize)]
struct PadInput {
    at_us: u64,
    action: &'static str,
    note: u8,
    #[serde(skip_serializing_if = "Option::is_none")]
    velocity: Option<u8>,
}

fn pad_input(protocol: &Protocol, packet: &Packet) -> Option<PadInput> {
    if packet.tap != Tap::PadInput {
        return None;
    }
    let pad = protocol.decode(&packet.bytes)?;
    Some(PadInput { at_us: packet.at_us, action: if pad.pressed { "press" } else { "release" }, note: pad_to_note(pad.pad)?, velocity: pad.pressed.then_some(pad.velocity) })
}

#[derive(Default)]
struct Recorder {
    start: OnceLock<Instant>,
    dropped: AtomicUsize,
    bytes: AtomicUsize,
}

fn open(name: &str, tap: Tap, sender: Sender<Packet>, recorder: Arc<Recorder>) -> anyhow::Result<MidiInputConnection<()>> {
    let mut midi = MidiInput::new("PadPlay Capture").map_err(|e| anyhow::anyhow!("{e}"))?;
    midi.ignore(Ignore::None);
    let mut matching = midi.ports().into_iter().filter(|p| midi.port_name(p).ok().as_deref() == Some(name));
    let port = matching.next().with_context(|| format!("MIDI-poort ontbreekt: {name}"))?;
    ensure!(matching.next().is_none(), "meer dan één MIDI-poort heet {name}");
    midi.connect(
        &port,
        "PadPlay Capture",
        move |_, bytes, _| {
            let Some(start) = recorder.start.get() else { return };
            if bytes.len() > MAX_PACKET_BYTES
                || recorder.bytes.fetch_add(bytes.len(), Ordering::Relaxed) >= MAX_CAPTURE_BYTES
                || sender.try_send(Packet { at_us: start.elapsed().as_micros() as u64, tap, bytes: bytes.to_vec() }).is_err()
            {
                recorder.dropped.fetch_add(1, Ordering::Relaxed);
            }
        },
        (),
    )
    .map_err(|e| anyhow::anyhow!("kan MIDI-poort {name} niet openen: {e}"))
}

fn record(args: &[String]) -> anyhow::Result<()> {
    if args == ["--list"] {
        let midi = MidiInput::new("PadPlay Capture").map_err(|e| anyhow::anyhow!("{e}"))?;
        for port in midi.ports() {
            println!("{}", midi.port_name(&port)?);
        }
        return Ok(());
    }
    let [pad_port, reference_port, seconds, file] = args else { bail!("gebruik: padplay --capture-midi --list | <padpoort> <referentiepoort> <seconden> <opname.json>") };
    ensure!(pad_port != reference_port, "kies twee aparte MIDI-invoerpoorten");
    let seconds: u64 = seconds.parse().context("ongeldige opnameduur")?;
    ensure!((1..=600).contains(&seconds), "kies een opnameduur van 1 tot 600 seconden");
    let recorder = Arc::new(Recorder::default());
    let (sender, receiver) = bounded(MAX_PACKETS);
    let pad = open(pad_port, Tap::PadInput, sender.clone(), recorder.clone())?;
    let reference = open(reference_port, Tap::ReferenceOutput, sender, recorder.clone())?;
    let output = std::fs::OpenOptions::new().write(true).create_new(true).open(file)?;
    eprintln!("MIDI-opname gestart ({seconds} s).");
    let _ = recorder.start.set(Instant::now());
    let duration = Duration::from_secs(seconds);
    std::thread::sleep(duration);
    drop(pad);
    drop(reference);
    let duration_us = duration.as_micros() as u64;
    let mut packets: Vec<Packet> = receiver.try_iter().filter(|p| p.at_us <= duration_us).collect();
    packets.sort_by_key(|p| p.at_us);
    let protocol = Protocol::new(Model::MiniMk3);
    let inputs: Vec<_> = packets.iter().filter_map(|p| pad_input(&protocol, p)).collect();
    let dropped_packets = recorder.dropped.load(Ordering::Relaxed);
    let mut writer = BufWriter::new(output);
    serde_json::to_writer(
        &mut writer,
        &serde_json::json!({ "duration_us": duration_us, "inputs": inputs, "packets": packets, "dropped_packets": dropped_packets, "model": "Launchpad Mini MK3 Programmer" }),
    )?;
    writer.flush()?;
    ensure!(dropped_packets == 0, "opname opgeslagen met {dropped_packets} gemiste MIDI-pakketten");
    println!("Opname opgeslagen: {} replay-invoerberichten, {} raw MIDI-pakketten.", inputs.len(), packets.len());
    Ok(())
}

pub fn cli(args: &[String]) -> i32 {
    match record(args) {
        Ok(()) => 0,
        Err(error) => {
            eprintln!("{error:#}");
            1
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_pad_input_is_normalized_to_replay_notes() {
        let protocol = Protocol::new(Model::MiniMk3);
        let mut packet = Packet { at_us: 321, tap: Tap::PadInput, bytes: vec![0x90, 11, 64] };
        let input = pad_input(&protocol, &packet).unwrap();
        assert_eq!((input.at_us, input.note, input.action), (321, 36, "press"));
        assert_eq!(input.velocity, Some(127));
        packet.bytes[2] = 0;
        assert_eq!(pad_input(&protocol, &packet).unwrap().action, "release");
        packet.tap = Tap::ReferenceOutput;
        assert!(pad_input(&protocol, &packet).is_none());
    }
}
