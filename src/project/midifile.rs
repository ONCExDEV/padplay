//! Standaard-MIDI-bestanden (.mid) lezen, begrensd en zonder panics op beschadigde bestanden.
//! Gebruikt voor lichtbestanden van Launchpad-projecten en losse MIDI-imports.

use anyhow::bail;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    NoteOn,
    NoteOff,
    Cc,
    Other,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MidiEvent {
    pub tick: u64,
    pub kind: Kind,
    pub channel: u8,
    /// Noot- of CC-nummer.
    pub a: u8,
    /// Velocity of CC-waarde.
    pub b: u8,
}

#[derive(Clone, Debug, Default)]
pub struct MidiFile {
    pub ticks_per_beat: u16,
    /// Alle sporen samengevoegd, op tijd gesorteerd (bij gelijke tijd: noot uit vóór noot aan).
    pub events: Vec<MidiEvent>,
    /// (tik, microseconden per tel)
    pub tempos: Vec<(u64, u32)>,
    pub track_names: Vec<String>,
}

struct Cur<'a> {
    b: &'a [u8],
    i: usize,
}

impl<'a> Cur<'a> {
    fn u8(&mut self) -> anyhow::Result<u8> {
        let Some(&v) = self.b.get(self.i) else { bail!("MIDI-bestand houdt onverwacht op") };
        self.i += 1;
        Ok(v)
    }

    fn take(&mut self, n: usize) -> anyhow::Result<&'a [u8]> {
        let end = self.i.checked_add(n).filter(|&e| e <= self.b.len());
        let Some(end) = end else { bail!("MIDI-bestand houdt onverwacht op") };
        let b: &'a [u8] = self.b;
        let s = &b[self.i..end];
        self.i = end;
        Ok(s)
    }

    fn vlq(&mut self) -> anyhow::Result<u32> {
        let mut v: u32 = 0;
        for _ in 0..4 {
            let c = self.u8()?;
            v = (v << 7) | (c & 0x7F) as u32;
            if c & 0x80 == 0 {
                return Ok(v);
            }
        }
        bail!("ongeldige lengte in MIDI-bestand")
    }
}

impl MidiFile {
    pub fn parse(bytes: &[u8], max_events: usize) -> anyhow::Result<MidiFile> {
        let mut c = Cur { b: bytes, i: 0 };
        if c.take(4)? != b"MThd" {
            bail!("geen MIDI-bestand");
        }
        let hlen = u32::from_be_bytes(c.take(4)?.try_into()?) as usize;
        if hlen < 6 {
            bail!("ongeldige MIDI-kop");
        }
        let h = c.take(hlen)?;
        let ntracks = u16::from_be_bytes([h[2], h[3]]);
        let division = u16::from_be_bytes([h[4], h[5]]);
        if division & 0x8000 != 0 {
            bail!("MIDI met SMPTE-tijd wordt niet ondersteund");
        }
        if division == 0 {
            bail!("ongeldige MIDI-tijdbasis");
        }
        let mut out = MidiFile { ticks_per_beat: division, ..Default::default() };
        for _ in 0..ntracks {
            if c.i >= bytes.len() {
                break;
            }
            let id = c.take(4)?;
            let len = u32::from_be_bytes(c.take(4)?.try_into()?) as usize;
            if id != b"MTrk" {
                // Onbekend blok: overslaan (toegestaan door de standaard).
                c.take(len)?;
                continue;
            }
            let data = c.take(len)?;
            Self::track(data, &mut out, max_events)?;
        }
        // Stabiel sorteren: volgorde binnen een spoor blijft, noot-uit eerst op gelijke tik.
        out.events.sort_by_key(|e| (e.tick, if e.kind == Kind::NoteOff { 0 } else { 1 }));
        out.tempos.sort_by_key(|t| t.0);
        Ok(out)
    }

    fn track(data: &[u8], out: &mut MidiFile, max_events: usize) -> anyhow::Result<()> {
        let mut c = Cur { b: data, i: 0 };
        let mut tick: u64 = 0;
        let mut running: u8 = 0;
        while c.i < data.len() {
            tick = tick.saturating_add(c.vlq()? as u64);
            let mut status = c.u8()?;
            if status == 0xFF {
                let typ = c.u8()?;
                let len = c.vlq()? as usize;
                let d = c.take(len)?;
                match typ {
                    0x51 if d.len() == 3 => {
                        let us = u32::from_be_bytes([0, d[0], d[1], d[2]]);
                        if us > 0 {
                            out.tempos.push((tick, us));
                        }
                    }
                    0x03 => out.track_names.push(String::from_utf8_lossy(d).into_owned()),
                    0x2F => break,
                    _ => {}
                }
                continue;
            }
            if status == 0xF0 || status == 0xF7 {
                let len = c.vlq()? as usize;
                c.take(len)?;
                continue;
            }
            if status & 0x80 == 0 {
                // Running status: dit was al de eerste databyte.
                if running == 0 {
                    bail!("ongeldige MIDI-gebeurtenis");
                }
                c.i -= 1;
                status = running;
            } else {
                running = status;
            }
            let hi = status & 0xF0;
            let channel = status & 0x0F;
            let (a, b) = match hi {
                0xC0 | 0xD0 => (c.u8()? & 0x7F, 0),
                0x80 | 0x90 | 0xA0 | 0xB0 | 0xE0 => (c.u8()? & 0x7F, c.u8()? & 0x7F),
                _ => bail!("ongeldige MIDI-status {status:#04x}"),
            };
            let kind = match hi {
                0x90 if b > 0 => Kind::NoteOn,
                0x90 | 0x80 => Kind::NoteOff,
                0xB0 => Kind::Cc,
                _ => Kind::Other,
            };
            if kind == Kind::Other {
                continue;
            }
            if out.events.len() >= max_events {
                bail!("het MIDI-bestand bevat meer dan {max_events} gebeurtenissen");
            }
            out.events.push(MidiEvent { tick, kind, channel, a, b: if kind == Kind::NoteOff { 0 } else { b } });
        }
        Ok(())
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// Klein MIDI-bestand (formaat 0, 96 tikken per tel) uit (tik, status, a, b).
    pub fn build(events: &[(u32, u8, u8, u8)]) -> Vec<u8> {
        let mut trk = Vec::new();
        let mut last = 0;
        for &(t, s, a, b) in events {
            let mut d = t - last;
            last = t;
            let mut bytes = vec![(d & 0x7F) as u8];
            d >>= 7;
            while d > 0 {
                bytes.push((d & 0x7F) as u8 | 0x80);
                d >>= 7;
            }
            bytes.reverse();
            trk.extend(bytes);
            trk.extend([s, a, b]);
        }
        trk.extend([0, 0xFF, 0x2F, 0]);
        let mut out = b"MThd".to_vec();
        out.extend(6u32.to_be_bytes());
        out.extend([0, 0, 0, 1, 0, 96]);
        out.extend(b"MTrk");
        out.extend((trk.len() as u32).to_be_bytes());
        out.extend(trk);
        out
    }

    #[test]
    fn parses_notes_running_status_and_sorts() {
        let mut bytes = build(&[(0, 0x90, 50, 3), (12, 0x80, 50, 0), (12, 0x90, 51, 119)]);
        let m = MidiFile::parse(&bytes, 1000).unwrap();
        assert_eq!(m.ticks_per_beat, 96);
        assert_eq!(m.events.len(), 3);
        assert_eq!(m.events[1], MidiEvent { tick: 12, kind: Kind::NoteOff, channel: 0, a: 50, b: 0 });
        assert_eq!(m.events[2].b, 119);
        // Afgekapt bestand: fout, geen panic.
        bytes.truncate(bytes.len() - 6);
        assert!(MidiFile::parse(&bytes, 1000).is_err());
        assert!(MidiFile::parse(b"MThd", 10).is_err());
        assert!(MidiFile::parse(b"RIFF....", 10).is_err());
        // Te veel gebeurtenissen.
        let many = build(&[(0, 0x90, 1, 1), (1, 0x90, 2, 1), (2, 0x90, 3, 1)]);
        assert!(MidiFile::parse(&many, 2).is_err());
    }
}
