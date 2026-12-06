//! Herhaal tijdgestempelde padacties op de projectruntime zonder audio- of MIDI-apparaat.

use super::capture::{Packet, Tap};
use super::model::Project;
use super::runtime::{Mode, Rt, View};
use crate::device::grid::NO_PALETTE;
use crate::device::{Model, Pad, Rgb, protocol::Protocol};
use anyhow::{Context, bail, ensure};
use serde::{Deserialize, Serialize};
use std::io::Read;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[derive(Deserialize)]
struct Replay {
    duration_us: u64,
    inputs: Vec<Input>,
    expected: Option<Vec<Change>>,
    #[serde(default)]
    dropped_packets: usize,
    #[serde(default)]
    packets: Vec<Packet>,
    model: Option<String>,
}

#[derive(Deserialize)]
struct Input {
    at_us: u64,
    #[serde(flatten)]
    action: InputAction,
}

#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
enum InputAction {
    Press { note: u8, velocity: u8 },
    Release { note: u8 },
    Autoplay,
    Stop,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
enum Color {
    Palette(u8),
    Rgb([u8; 3]),
}

#[derive(PartialEq, Eq, Debug, Deserialize, Serialize)]
struct Change {
    at_us: u64,
    #[serde(flatten)]
    event: Event,
}

#[derive(PartialEq, Eq, Debug, Deserialize, Serialize)]
#[serde(tag = "event", rename_all = "snake_case")]
enum Event {
    Page { page: usize },
    Led { pad: usize, color: Color },
}

/// Referentie en simulator vergelijken op de effectieve Mini MK3-kleur per lampje.
/// De volgorde tussen verschillende lampjes kan veranderen door MIDI-pakketgroepering.
fn midi_leds(replay: &Replay, changes: &[Change], tolerance: u64) -> anyhow::Result<Option<serde_json::Value>> {
    ensure!(replay.model.as_deref() == Some("Launchpad Mini MK3 Programmer"), "MIDI-referentie moet van de Mini MK3 in Programmer-modus komen");
    ensure!(replay.packets.len() <= 40_000, "te veel MIDI-pakketten");
    let protocol = Protocol::new(Model::MiniMk3);
    let available = |i| Pad::from_index(i).is_some_and(|p| protocol.has_led(p));
    let mut previous = 0;
    let mut reference: [Vec<(u64, Color)>; 100] = std::array::from_fn(|_| Vec::new());
    for packet in &replay.packets {
        ensure!(packet.at_us >= previous && packet.at_us <= replay.duration_us, "MIDI-pakketten moeten gesorteerd zijn en binnen de opname vallen");
        previous = packet.at_us;
        if packet.tap != Tap::ReferenceOutput {
            continue;
        }
        let mut append = |pad, color| -> anyhow::Result<()> {
            ensure!(available(pad), "MIDI-referentie beschrijft een onbekend lampje: {pad}");
            record_led(&mut reference[pad], packet.at_us, color);
            Ok(())
        };
        match packet.bytes.as_slice() {
            [status, pad, value] if matches!(status & 0xF0, 0x80 | 0x90 | 0xB0) => {
                ensure!(status & 0x0F == 0, "MIDI-referentie bevat een niet-ondersteunde lichtmodus");
                ensure!(*value < 128, "ongeldige MIDI-paletkleur");
                append(*pad as usize, Color::Palette(if status & 0xF0 == 0x80 { 0 } else { *value }))?;
            }
            [0xF0, 0, 0x20, 0x29, 2, 0x0D, 3, entries @ .., 0xF7] => {
                ensure!(entries.len() <= 1024 && entries.iter().all(|v| *v < 128), "ongeldige Mini MK3-lichtboodschap");
                let mut entries = entries;
                while !entries.is_empty() {
                    let (size, pad, color) = match entries {
                        [0, pad, value, ..] => (3, *pad, Color::Palette(*value)),
                        [3, pad, r, g, b, ..] => (5, *pad, Color::Rgb([*r, *g, *b])),
                        [1 | 2, ..] => bail!("MIDI-referentie bevat flash of pulse; deze lichtmodus kan nog niet worden vergeleken"),
                        _ => bail!("onvolledige Mini MK3-lichtboodschap"),
                    };
                    append(pad as usize, color)?;
                    entries = &entries[size..];
                }
            }
            [0xF0, 0, 0x20, 0x29, 2, 0x0D, 0x0E, 1, 0xF7] | [0xF8 | 0xFA | 0xFB | 0xFC | 0xFE] => {}
            _ => bail!("onbekende MIDI-referentieboodschap op {} µs", packet.at_us),
        }
    }
    ensure!(reference.iter().any(|pad| !pad.is_empty()), "MIDI-referentie bevat geen zichtbare lichtveranderingen");
    let mut actual: [Vec<(u64, Color)>; 100] = std::array::from_fn(|_| Vec::new());
    for change in changes {
        if let Event::Led { pad, color } = change.event
            && available(pad)
        {
            let color = match color {
                Color::Rgb([r, g, b]) => Color::Rgb(Rgb::new(r, g, b).quantize(127)),
                color => color,
            };
            record_led(&mut actual[pad], change.at_us, color);
        }
    }
    Ok(reference.iter().zip(&actual).enumerate().find_map(|(pad, (expected, actual))| {
        let index = (0..expected.len().max(actual.len())).find(|&index| match (expected.get(index), actual.get(index)) {
            (Some((t1, c1)), Some((t2, c2))) => c1 != c2 || t1.abs_diff(*t2) > tolerance,
            _ => true,
        })?;
        Some(serde_json::json!({ "pad": pad, "index": index, "expected": expected.get(index), "actual": actual.get(index) }))
    }))
}

fn record_led(changes: &mut Vec<(u64, Color)>, at_us: u64, color: Color) {
    let color = if color == Color::Rgb([0; 3]) { Color::Palette(0) } else { color };
    if color != changes.last().map_or(Color::Palette(0), |entry| entry.1) {
        changes.push((at_us, color));
    }
}

fn run(project: Project, replay: &Replay) -> anyhow::Result<Vec<Change>> {
    ensure!(replay.dropped_packets == 0, "opname bevat gemiste MIDI-pakketten");
    ensure!(replay.duration_us <= 3_600_000_000, "herhaling duurt meer dan één uur");
    ensure!(replay.inputs.len() <= 100_000, "te veel invoergebeurtenissen");
    let mut previous = 0;
    for input in &replay.inputs {
        ensure!(input.at_us >= previous && input.at_us <= replay.duration_us, "invoer moet gesorteerd zijn en binnen de herhaling vallen");
        previous = input.at_us;
        match input.action {
            InputAction::Press { note, velocity } => ensure!(note <= 127 && (1..=127).contains(&velocity), "ongeldige noot of aanslagsterkte"),
            InputAction::Release { note } => ensure!(note <= 127, "ongeldige noot"),
            InputAction::Autoplay | InputAction::Stop => {}
        }
    }

    let start = Instant::now();
    let end = start + Duration::from_micros(replay.duration_us);
    let time = |input: &Input| start + Duration::from_micros(input.at_us);
    let mut now = start;
    let mut rt = Rt::new(Arc::new(project), Vec::new(), None, None, Arc::new(Mutex::new(View::default())), Arc::new(|| {}));
    let mut inputs = replay.inputs.iter().peekable();
    let mut colors = [Color::Palette(0); 100];
    let mut page = rt.page();
    let mut changes = Vec::new();
    for _ in 0..500_000 {
        // Invoer op dezelfde tijd wordt in opnamevolgorde aangeboden; het beeld wordt daarna gelezen.
        while let Some(input) = inputs.next_if(|i| time(i) == now) {
            match input.action {
                InputAction::Press { note, velocity } => rt.press(note, velocity, now),
                InputAction::Release { note } => rt.release(note, now),
                InputAction::Autoplay => rt.start(Mode::Autoplay, now),
                InputAction::Stop => rt.stop(now, true),
            }
        }
        rt.process(now);
        let at_us = (now.duration_since(start).as_nanos().div_ceil(1_000)) as u64;
        if rt.page() != page {
            page = rt.page();
            changes.push(Change { at_us, event: Event::Page { page } });
        }
        let (frame, palette) = rt.compose();
        for (pad, current) in colors.iter_mut().enumerate() {
            let rgb = frame.0[pad];
            let color = match palette[pad] {
                NO_PALETTE => Color::Rgb([rgb.r, rgb.g, rgb.b]),
                index => Color::Palette(index),
            };
            if color != *current {
                changes.push(Change { at_us, event: Event::Led { pad, color } });
                *current = color;
            }
        }
        ensure!(changes.len() <= 200_000, "te veel licht- en paginaveranderingen");
        if now == end {
            return Ok(changes);
        }
        let input = inputs.peek().map_or(end, |i| time(i));
        let wake = rt.wake_at(now).map_or(end, |t| t.max(now + Duration::from_nanos(1)));
        now = end.min(input).min(wake);
    }
    bail!("te veel geplande tijdstippen in de herhaling")
}

pub fn cli(args: &[String]) -> i32 {
    let replay = || -> anyhow::Result<i32> {
        let (id, file, tolerance) = match args {
            [id, file] => (id, file, None),
            [id, file, flag, tolerance] if flag == "--verify-midi" => {
                let tolerance: u64 = tolerance.parse().context("ongeldige tijdtolerantie in microseconden")?;
                ensure!(tolerance <= 100_000, "tijdmarge mag maximaal 100.000 microseconden zijn");
                (id, file, Some(tolerance))
            }
            _ => bail!("gebruik: padplay --replay-project <project-id> <opname.json> [--verify-midi <microseconden>]"),
        };
        let mut bytes = Vec::new();
        std::fs::File::open(file)?.take(16_000_001).read_to_end(&mut bytes)?;
        ensure!(bytes.len() <= 16_000_000, "opnamebestand is te groot");
        let trace: Replay = serde_json::from_slice(&bytes).context("ongeldig opnamebestand")?;
        let changes = run(super::store::load(id)?, &trace)?;
        let mismatch = trace.expected.as_ref().and_then(|expected| (0..expected.len().max(changes.len())).find(|&index| expected.get(index) != changes.get(index)));
        let difference = mismatch.map(|index| serde_json::json!({ "index": index, "expected": trace.expected.as_ref().and_then(|e| e.get(index)), "actual": changes.get(index) }));
        let midi_difference = tolerance.map(|t| midi_leds(&trace, &changes, t)).transpose()?.flatten();
        let report = serde_json::json!({ "verification": "simulated", "changes": changes, "compared": trace.expected.is_some(), "first_difference": difference,
            "midi_tolerance_us": tolerance, "midi_difference": midi_difference });
        serde_json::to_writer_pretty(std::io::stdout().lock(), &report)?;
        Ok(if mismatch.is_some() || midi_difference.is_some() { 2 } else { 0 })
    };
    match replay() {
        Ok(code) => code,
        Err(error) => {
            eprintln!("{error:#}");
            1
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::project::model::{Action, Binding, LightClip, LightEvent, Page};

    #[test]
    fn mini_mk3_reference_compares_palette_and_rgb_with_timestamp_tolerance() {
        let make = |packets| Replay { duration_us: 1000, inputs: Vec::new(), expected: None, dropped_packets: 0, packets, model: Some("Launchpad Mini MK3 Programmer".into()) };
        let packet = |at_us, bytes| Packet { at_us, tap: Tap::ReferenceOutput, bytes };
        let replay = make(vec![packet(15, vec![0x90, 11, 5]), packet(25, vec![0xF0, 0, 0x20, 0x29, 2, 0x0D, 3, 3, 12, 127, 0, 0, 0, 11, 5, 0xF7]), packet(40, vec![0x80, 11, 31])]);
        let changes = [
            Change { at_us: 10, event: Event::Led { pad: 11, color: Color::Palette(5) } },
            Change { at_us: 25, event: Event::Led { pad: 12, color: Color::Rgb([255, 0, 0]) } },
            Change { at_us: 40, event: Event::Led { pad: 11, color: Color::Palette(0) } },
            Change { at_us: 45, event: Event::Led { pad: 0, color: Color::Palette(5) } },
        ];
        assert!(midi_leds(&replay, &changes, 5).unwrap().is_none());
        assert_eq!(midi_leds(&replay, &changes, 4).unwrap().unwrap()["pad"], 11);
        assert!(midi_leds(&make(vec![packet(25, vec![0x91, 11, 5])]), &changes, 5).is_err());
        assert!(midi_leds(&make(vec![packet(25, vec![0xF8])]), &changes, 5).is_err());
        assert!(midi_leds(&make(vec![packet(25, vec![0xF0, 0, 0x20, 0x29, 2, 0x0D, 3, 0, 11, 0xF7])]), &changes, 5).is_err());
    }

    #[test]
    fn replay_records_rgb_palette_page_and_stop() {
        let project = Project {
            bpm: 120.0,
            pages: vec![Page { name: "One".into() }, Page { name: "Two".into() }],
            bindings: vec![Binding { page: 0, note: 36, choke: 0, press: vec![Action::StartLight { clip: 0 }], release: vec![] }],
            lights: vec![LightClip {
                name: "Trace".into(),
                ticks_per_beat: 100,
                events: vec![LightEvent { tick: 0, note: 36, color: 3, rgb: None, ..Default::default() }, LightEvent { tick: 1, note: 36, color: 0, rgb: Some([63, 0, 0]), ..Default::default() }],
                ..LightClip::default()
            }],
            page_buttons: vec![crate::project::model::PageButton { note: 100, page: 1 }],
            ..Project::default()
        };
        let replay = serde_json::from_str::<Replay>(
            r#"{
          "duration_us": 20000,
          "inputs": [
            {"at_us": 1000, "action": "press", "note": 36, "velocity": 100},
            {"at_us": 7000, "action": "press", "note": 100, "velocity": 100},
            {"at_us": 9000, "action": "stop"}
          ],
          "expected": [
            {"at_us": 1000, "event": "led", "pad": 11, "color": {"palette": 3}},
            {"at_us": 6000, "event": "led", "pad": 11, "color": {"rgb": [255, 0, 0]}},
            {"at_us": 7000, "event": "page", "page": 1},
            {"at_us": 9000, "event": "page", "page": 0},
            {"at_us": 9000, "event": "led", "pad": 11, "color": {"palette": 0}}
          ]
        }"#,
        )
        .unwrap();
        assert_eq!(run(project, &replay).unwrap(), replay.expected.unwrap());
    }
}
