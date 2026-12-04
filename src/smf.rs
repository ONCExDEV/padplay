//! MIDI-bestanden (.mid) schrijven: standaardformaat 1, een spoor per instrument.
//! Zo'n bestand opent in elke DAW (FL Studio, Ableton, GarageBand, MuseScore…).

pub const PPQ: u16 = 480;

/// Eén spoor: een naam en MIDI-berichten op tikken (480 per tel).
pub struct SmfTrack {
    pub name: String,
    events: Vec<(u32, Vec<u8>)>,
}

impl SmfTrack {
    pub fn new(name: &str) -> Self {
        Self { name: name.to_string(), events: Vec::new() }
    }

    pub fn push(&mut self, tick: u32, msg: Vec<u8>) {
        self.events.push((tick, msg));
    }
}

fn vlq(mut v: u32, out: &mut Vec<u8>) {
    let mut bytes = vec![(v & 0x7F) as u8];
    v >>= 7;
    while v > 0 {
        bytes.push((v & 0x7F) as u8 | 0x80);
        v >>= 7;
    }
    bytes.reverse();
    out.extend(bytes);
}

/// Volgorde op hetzelfde moment: instellingen eerst, dan noten uit, dan noten aan.
fn order(msg: &[u8]) -> u8 {
    match msg.first().map(|s| s & 0xF0) {
        Some(0x80) => 1,
        Some(0x90) if msg.get(2) == Some(&0) => 1,
        Some(0x90) => 2,
        _ => 0,
    }
}

fn chunk(id: &[u8; 4], body: &[u8], out: &mut Vec<u8>) {
    out.extend_from_slice(id);
    out.extend_from_slice(&(body.len() as u32).to_be_bytes());
    out.extend_from_slice(body);
}

fn meta_text(kind: u8, text: &str, out: &mut Vec<u8>) {
    let bytes: Vec<u8> = text.bytes().take(120).collect();
    out.extend_from_slice(&[0x00, 0xFF, kind]);
    vlq(bytes.len() as u32, out);
    out.extend(bytes);
}

/// Schrijf een compleet MIDI-bestand.
pub fn write(tracks: &[SmfTrack], bpm: f32, title: &str) -> Vec<u8> {
    let mut out = Vec::new();
    let mut head = Vec::new();
    head.extend_from_slice(&1u16.to_be_bytes());
    head.extend_from_slice(&((tracks.len() + 1) as u16).to_be_bytes());
    head.extend_from_slice(&PPQ.to_be_bytes());
    chunk(b"MThd", &head, &mut out);

    // Tempospoor.
    let mut t0 = Vec::new();
    meta_text(0x03, title, &mut t0);
    let us = (60_000_000.0 / bpm.clamp(20.0, 400.0) as f64).round() as u32;
    t0.extend_from_slice(&[0x00, 0xFF, 0x51, 0x03]);
    t0.extend_from_slice(&us.to_be_bytes()[1..]);
    t0.extend_from_slice(&[0x00, 0xFF, 0x58, 0x04, 0x04, 0x02, 0x18, 0x08]);
    t0.extend_from_slice(&[0x00, 0xFF, 0x2F, 0x00]);
    chunk(b"MTrk", &t0, &mut out);

    for tr in tracks {
        let mut body = Vec::new();
        meta_text(0x03, &tr.name, &mut body);
        let mut ev: Vec<&(u32, Vec<u8>)> = tr.events.iter().collect();
        ev.sort_by_key(|(t, m)| (*t, order(m)));
        let mut last = 0u32;
        for (t, m) in ev {
            vlq(t - last, &mut body);
            body.extend_from_slice(m);
            last = *t;
        }
        body.extend_from_slice(&[0x00, 0xFF, 0x2F, 0x00]);
        chunk(b"MTrk", &body, &mut out);
    }
    out
}

/// Seconden naar tikken bij een tempo.
pub fn ticks(secs: f64, bpm: f32) -> u32 {
    (secs.max(0.0) * bpm as f64 / 60.0 * PPQ as f64).round() as u32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn variable_length_numbers() {
        let enc = |v| {
            let mut o = Vec::new();
            vlq(v, &mut o);
            o
        };
        assert_eq!(enc(0), vec![0x00]);
        assert_eq!(enc(0x7F), vec![0x7F]);
        assert_eq!(enc(0x80), vec![0x81, 0x00]);
        assert_eq!(enc(0x3FFF), vec![0xFF, 0x7F]);
        assert_eq!(enc(0x0FFF_FFFF), vec![0xFF, 0xFF, 0xFF, 0x7F]);
    }

    #[test]
    fn file_has_header_tempo_and_sorted_notes() {
        let mut t = SmfTrack::new("Piano");
        t.push(480, vec![0x90, 60, 100]);
        t.push(960, vec![0x80, 60, 0]);
        // Zelfde noot opnieuw op hetzelfde moment: eerst uit, dan aan.
        t.push(960, vec![0x90, 60, 90]);
        t.push(0, vec![0xC0, 0]);
        t.push(1440, vec![0x80, 60, 0]);
        let bytes = write(&[t], 120.0, "Test");
        assert_eq!(&bytes[0..4], b"MThd");
        assert_eq!(u16::from_be_bytes([bytes[10], bytes[11]]), 2, "tempospoor + 1 spoor");
        assert_eq!(u16::from_be_bytes([bytes[12], bytes[13]]), PPQ);
        // 120 BPM = 500000 µs per tel.
        let tempo = bytes.windows(3).position(|w| w == [0xFF, 0x51, 0x03]).unwrap();
        assert_eq!(&bytes[tempo + 3..tempo + 6], &[0x07, 0xA1, 0x20]);
        let off = bytes.windows(3).position(|w| w == [0x80, 60, 0]).unwrap();
        let on2 = bytes.windows(3).position(|w| w == [0x90, 60, 90]).unwrap();
        assert!(off < on2);
        assert_eq!(&bytes[bytes.len() - 3..], &[0xFF, 0x2F, 0x00]);
        assert_eq!(ticks(1.0, 120.0), 960);
    }
}
