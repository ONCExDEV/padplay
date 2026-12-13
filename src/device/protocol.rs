//! Vertaling tussen ons gezamenlijke model (Pad/Rgb) en de bytes per Launchpad-generatie.
//! Alle bytes komen uit de officiële Novation Programmer's Reference-handleidingen
//! (zie docs/research/launchpad-protocollen.md).

use super::color::Rgb;
use super::grid::{Led, Pad, PadEvent, PadKind};
use super::model::{Family, Model};

const NOVATION: [u8; 3] = [0x00, 0x20, 0x29];

#[derive(Clone, Copy, Debug)]
pub struct Protocol {
    pub model: Model,
}

impl Protocol {
    pub fn new(model: Model) -> Self {
        Self { model }
    }

    fn header(&self) -> Vec<u8> {
        let mut v = vec![0xF0];
        v.extend_from_slice(&NOVATION);
        v.push(0x02);
        v.push(self.model.sysex_id().expect("model zonder sysex-header"));
        v
    }

    fn sysex(&self, body: &[u8]) -> Vec<u8> {
        let mut v = self.header();
        v.extend_from_slice(body);
        v.push(0xF7);
        v
    }

    #[allow(dead_code)]
    pub fn device_inquiry() -> Vec<u8> {
        vec![0xF0, 0x7E, 0x7F, 0x06, 0x01, 0xF7]
    }

    /// Berichten om het apparaat klaar te zetten voor onze app.
    pub fn init(&self) -> Vec<Vec<u8>> {
        match self.model.family() {
            // Programmer-modus aan.
            Family::Mk3 => vec![self.sysex(&[0x0E, 0x01])],
            // Session-layout: grid = notes 11..88, bovenrij = CC 104..111.
            Family::Mk2 => vec![self.sysex(&[0x22, 0x00])],
            // Standalone + Programmer-layout.
            Family::Pro => vec![self.sysex(&[0x21, 0x01]), self.sysex(&[0x2C, 0x03])],
            // Reset + X-Y-layout.
            Family::Legacy => vec![vec![0xB0, 0x00, 0x00], vec![0xB0, 0x00, 0x01]],
        }
    }

    /// Berichten om het apparaat netjes terug te geven (anders lijkt hij "dood").
    pub fn shutdown(&self) -> Vec<Vec<u8>> {
        match self.model.family() {
            Family::Mk3 => vec![self.sysex(&[0x07]), self.sysex(&[0x0E, 0x00])],
            Family::Mk2 => vec![self.sysex(&[0x14]), self.sysex(&[0x0E, 0x00])],
            Family::Pro => vec![self.sysex(&[0x14]), self.sysex(&[0x0E, 0x00]), self.sysex(&[0x2C, 0x00])],
            Family::Legacy => vec![vec![0xB0, 0x00, 0x00]],
        }
    }

    /// Bestaat dit lampje op dit model?
    pub fn has_led(&self, pad: Pad) -> bool {
        match pad.kind() {
            PadKind::Grid | PadKind::Top | PadKind::Right => true,
            PadKind::Logo => self.model.has_logo(),
            PadKind::Left | PadKind::Bottom => self.model.has_left_and_bottom(),
            PadKind::Corner => self.model == Model::ProMk3 && pad.index() == 90,
        }
    }

    /// Alle lampjes die dit model heeft.
    pub fn leds(&self) -> Vec<Pad> {
        (0..100).filter_map(Pad::from_index).filter(|p| self.has_led(*p)).collect()
    }

    /// Hoeveel lampjes er in één bericht passen.
    fn max_per_message(&self) -> usize {
        match self.model {
            Model::ProMk3 => 106,
            Model::X | Model::MiniMk3 => 81,
            Model::Mk2 => 80,
            Model::Pro => 78,
            _ => 1,
        }
    }

    /// Zet een lijst gewijzigde lampjes om in MIDI-berichten.
    pub fn encode_leds(&self, changes: &[(Pad, Rgb)]) -> Vec<Vec<u8>> {
        let leds: Vec<(Pad, Led)> = changes.iter().map(|(p, c)| (*p, Led::Rgb(*c))).collect();
        self.encode(&leds)
    }

    /// Zet gewijzigde lampjes (RGB of paletkleur) om in MIDI-berichten.
    pub fn encode(&self, changes: &[(Pad, Led)]) -> Vec<Vec<u8>> {
        let changes: Vec<(Pad, Led)> = changes.iter().copied().filter(|(p, _)| self.has_led(*p)).collect();
        if changes.is_empty() {
            return Vec::new();
        }
        match self.model.family() {
            // Eén SysEx met per lampje het type: 0 = paletkleur, 3 = RGB.
            Family::Mk3 => changes
                .chunks(self.max_per_message())
                .map(|chunk| {
                    let mut body = vec![0x03];
                    for (pad, led) in chunk {
                        match led {
                            Led::Palette(i) => body.extend_from_slice(&[0x00, pad.index() as u8, i & 0x7F]),
                            Led::Rgb(c) => {
                                let [r, g, b] = c.quantize(127);
                                body.extend_from_slice(&[0x03, pad.index() as u8, r, g, b]);
                            }
                        }
                    }
                    self.sysex(&body)
                })
                .collect(),
            // RGB via 0x0B, paletkleuren via 0x0A (beide max. 80 lampjes per bericht).
            Family::Mk2 | Family::Pro => {
                let rgb: Vec<(Pad, Rgb)> = changes.iter().filter_map(|(p, l)| if let Led::Rgb(c) = l { Some((*p, *c)) } else { None }).collect();
                let pal: Vec<(Pad, u8)> = changes.iter().filter_map(|(p, l)| if let Led::Palette(i) = l { Some((*p, *i)) } else { None }).collect();
                let mut out: Vec<Vec<u8>> = rgb
                    .chunks(self.max_per_message())
                    .map(|chunk| {
                        let mut body = vec![0x0B];
                        for (pad, c) in chunk {
                            let [r, g, b] = c.quantize(63);
                            body.extend_from_slice(&[self.rgb1_index(*pad), r, g, b]);
                        }
                        self.sysex(&body)
                    })
                    .collect();
                out.extend(pal.chunks(self.max_per_message()).map(|chunk| {
                    let mut body = vec![0x0A];
                    for (pad, i) in chunk {
                        body.extend_from_slice(&[self.rgb1_index(*pad), i & 0x7F]);
                    }
                    self.sysex(&body)
                }));
                out
            }
            // Geen palet: de benaderde kleur zo goed mogelijk.
            Family::Legacy => changes.iter().map(|(pad, led)| self.legacy_message(*pad, led.rgb())).collect(),
        }
    }

    /// LED-index voor MK2/Pro (eerste RGB-generatie).
    fn rgb1_index(&self, pad: Pad) -> u8 {
        if self.model == Model::Mk2
            && let Some(i) = pad.top_index()
        {
            return 104 + i;
        }
        pad.index() as u8
    }

    fn legacy_color(c: Rgb) -> u8 {
        let (r, g) = c.to_red_green();
        // Copy + Clear-vlag (12) zodat beide buffers meteen hetzelfde tonen.
        16 * g + r + 12
    }

    fn legacy_message(&self, pad: Pad, c: Rgb) -> Vec<u8> {
        let vel = Self::legacy_color(c);
        if let Some(i) = pad.top_index() {
            return vec![0xB0, 104 + i, vel];
        }
        let row = 8 - pad.y; // 0 = bovenste rij
        let col = pad.x - 1; // 8 = scene-kolom
        vec![0x90, row * 16 + col, vel]
    }

    /// Lees een binnenkomend MIDI-bericht als knopgebeurtenis.
    pub fn decode(&self, msg: &[u8]) -> Option<PadEvent> {
        if msg.len() < 3 {
            return None;
        }
        let kind = msg[0] & 0xF0;
        let (num, val) = (msg[1], msg[2]);
        let (is_note, pressed) = match kind {
            0x90 => (true, val > 0),
            0x80 => (true, false),
            0xB0 => (false, val > 0),
            _ => return None,
        };
        let velocity = if !pressed {
            0
        } else if self.model.has_velocity() {
            val.max(1)
        } else {
            127
        };
        let pad = match self.model.family() {
            Family::Mk3 | Family::Pro => {
                if num >= 100 {
                    return None;
                }
                Pad::from_index(num as usize)?
            }
            Family::Mk2 => {
                if !is_note && (104..=111).contains(&num) {
                    Pad::top(num - 104)
                } else if is_note {
                    let p = Pad::from_index(num as usize)?;
                    if !matches!(p.kind(), PadKind::Grid | PadKind::Right) {
                        return None;
                    }
                    p
                } else {
                    return None;
                }
            }
            Family::Legacy => {
                if !is_note {
                    if (104..=111).contains(&num) { Pad::top(num - 104) } else { return None }
                } else {
                    let row = num / 16;
                    let col = num % 16;
                    if row > 7 || col > 8 {
                        return None;
                    }
                    Pad::new(col + 1, 8 - row)
                }
            }
        };
        if !self.has_led(pad) && pad.kind() != PadKind::Corner {
            return None;
        }
        Some(PadEvent { pad, pressed, velocity })
    }

    /// Lichtkrant over het apparaat. `speed` 1 (traag) ..= 7 (snel).
    pub fn text_scroll(&self, text: &str, color: Rgb, looping: bool, speed: u8) -> Option<Vec<u8>> {
        let ascii: Vec<u8> = text.chars().map(|c| if c.is_ascii() && !c.is_ascii_control() { c as u8 } else { b'?' }).collect();
        let speed = speed.clamp(1, 7);
        match self.model.family() {
            Family::Mk3 => {
                let [r, g, b] = color.quantize(127);
                let mut body = vec![0x07, looping as u8, 4 + speed * 3, 0x01, r, g, b];
                body.extend(ascii);
                Some(self.sysex(&body))
            }
            Family::Mk2 | Family::Pro => {
                let mut body = vec![0x14, nearest_palette(color), looping as u8, speed];
                body.extend(ascii);
                Some(self.sysex(&body))
            }
            Family::Legacy => {
                if self.model == Model::Mk1 {
                    return None;
                }
                let mut v = vec![0xF0, 0x00, 0x20, 0x29, 0x09, Self::legacy_color(color) | if looping { 64 } else { 0 }, speed];
                v.extend(ascii);
                v.push(0xF7);
                Some(v)
            }
        }
    }

    pub fn stop_text(&self) -> Option<Vec<u8>> {
        match self.model.family() {
            Family::Mk3 => Some(self.sysex(&[0x07])),
            Family::Mk2 | Family::Pro => Some(self.sysex(&[0x14])),
            Family::Legacy if self.model != Model::Mk1 => Some(vec![0xF0, 0x00, 0x20, 0x29, 0x09, 0x00, 0xF7]),
            _ => None,
        }
    }

    /// Helderheid 0..1 (alleen modellen die het ondersteunen).
    pub fn brightness(&self, level: f32) -> Option<Vec<u8>> {
        match self.model {
            Model::X | Model::MiniMk3 => Some(self.sysex(&[0x08, (level.clamp(0.0, 1.0) * 127.0).round() as u8])),
            _ => None,
        }
    }
}

/// Dichtstbijzijnde kleur uit het 128-kleurenpalet (benadering met de basiskleuren).
pub fn nearest_palette(c: Rgb) -> u8 {
    const TABLE: [(u8, Rgb); 12] = [
        (3, Rgb::new(255, 255, 255)),
        (5, Rgb::new(255, 0, 0)),
        (9, Rgb::new(255, 100, 0)),
        (13, Rgb::new(255, 255, 0)),
        (17, Rgb::new(130, 255, 0)),
        (21, Rgb::new(0, 255, 0)),
        (29, Rgb::new(0, 255, 120)),
        (37, Rgb::new(0, 200, 255)),
        (45, Rgb::new(0, 0, 255)),
        (49, Rgb::new(120, 0, 255)),
        (53, Rgb::new(255, 0, 255)),
        (57, Rgb::new(255, 0, 100)),
    ];
    if c.max_channel() < 10 {
        return 0;
    }
    // Normaliseer helderheid zodat alleen de tint telt.
    let k = 255.0 / c.max_channel() as f32;
    let n = c.scale(k);
    TABLE
        .iter()
        .min_by_key(|(_, p)| {
            let dr = n.r as i32 - p.r as i32;
            let dg = n.g as i32 - p.g as i32;
            let db = n.b as i32 - p.b as i32;
            dr * dr + dg * dg + db * db
        })
        .map(|(i, _)| *i)
        .unwrap_or(3)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mini_mk3_programmer_mode() {
        let p = Protocol::new(Model::MiniMk3);
        assert_eq!(p.init(), vec![vec![0xF0, 0x00, 0x20, 0x29, 0x02, 0x0D, 0x0E, 0x01, 0xF7]]);
        assert!(p.shutdown().contains(&vec![0xF0, 0x00, 0x20, 0x29, 0x02, 0x0D, 0x0E, 0x00, 0xF7]));
    }

    #[test]
    fn mini_mk3_rgb_led() {
        let p = Protocol::new(Model::MiniMk3);
        let msgs = p.encode_leds(&[(Pad::new(1, 1), Rgb::RED)]);
        assert_eq!(msgs, vec![vec![0xF0, 0x00, 0x20, 0x29, 0x02, 0x0D, 0x03, 0x03, 0x0B, 0x7F, 0x00, 0x00, 0xF7]]);
    }

    #[test]
    fn palette_leds_are_exact() {
        // Mini MK3: lichttype 0 = paletkleur (Programmer's Reference, LED lighting SysEx).
        let p = Protocol::new(Model::MiniMk3);
        let m = p.encode(&[(Pad::new(1, 1), Led::Palette(5)), (Pad::new(2, 1), Led::Rgb(Rgb::RED))]);
        assert_eq!(m, vec![vec![0xF0, 0x00, 0x20, 0x29, 0x02, 0x0D, 0x03, 0x00, 11, 5, 0x03, 12, 0x7F, 0x00, 0x00, 0xF7]]);
        // MK2: paletkleur via 0x0A.
        let p = Protocol::new(Model::Mk2);
        let m = p.encode(&[(Pad::new(1, 1), Led::Palette(21))]);
        assert_eq!(m, vec![vec![0xF0, 0x00, 0x20, 0x29, 0x02, 0x18, 0x0A, 11, 21, 0xF7]]);
        // Rood/groen-model: benaderde kleur.
        let p = Protocol::new(Model::S);
        assert_eq!(p.encode(&[(Pad::grid(0, 0), Led::Palette(5))]), p.encode_leds(&[(Pad::grid(0, 0), Rgb::RED)]));
    }

    #[test]
    fn mk3_splits_large_updates() {
        let p = Protocol::new(Model::MiniMk3);
        let all: Vec<(Pad, Rgb)> = p.leds().into_iter().map(|pad| (pad, Rgb::WHITE)).collect();
        assert_eq!(all.len(), 81); // 64 + 8 + 8 + logo
        assert_eq!(p.encode_leds(&all).len(), 1);
        let pro = Protocol::new(Model::ProMk3);
        assert!(pro.leds().len() > 81);
    }

    #[test]
    fn mini_mk3_input() {
        let p = Protocol::new(Model::MiniMk3);
        let ev = p.decode(&[0x90, 81, 127]).unwrap();
        assert_eq!(ev.pad, Pad::grid(0, 0));
        assert!(ev.pressed);
        assert_eq!(ev.velocity, 127);
        let ev = p.decode(&[0x90, 81, 0]).unwrap();
        assert!(!ev.pressed);
        let ev = p.decode(&[0xB0, 91, 127]).unwrap();
        assert_eq!(ev.pad, Pad::top(0));
        let ev = p.decode(&[0xB0, 19, 127]).unwrap();
        assert_eq!(ev.pad, Pad::right(7));
        assert!(p.decode(&[0xF0, 0x7E, 0x00]).is_none());
    }

    #[test]
    fn legacy_bytes() {
        let p = Protocol::new(Model::S);
        // linksboven vol rood: note 0, velocity 0x0F
        assert_eq!(p.encode_leds(&[(Pad::grid(0, 0), Rgb::RED)]), vec![vec![0x90, 0x00, 0x0F]]);
        // vol groen = 0x3C, uit = 0x0C
        assert_eq!(p.encode_leds(&[(Pad::grid(1, 0), Rgb::GREEN)]), vec![vec![0x90, 0x01, 0x3C]]);
        assert_eq!(p.encode_leds(&[(Pad::grid(1, 0), Rgb::BLACK)]), vec![vec![0x90, 0x01, 0x0C]]);
        // bovenste scene-knop = kolom 8
        assert_eq!(p.encode_leds(&[(Pad::right(0), Rgb::new(255, 255, 0))]), vec![vec![0x90, 0x08, 0x3F]]);
        // bovenrij links = CC 104
        assert_eq!(p.encode_leds(&[(Pad::top(0), Rgb::GREEN)]), vec![vec![0xB0, 104, 0x3C]]);
        // geen logo op de S
        assert!(p.encode_leds(&[(Pad::new(9, 9), Rgb::RED)]).is_empty());
        // invoer
        assert_eq!(p.decode(&[0x90, 0x77, 127]).unwrap().pad, Pad::grid(7, 7));
        assert_eq!(p.decode(&[0x90, 0x18, 127]).unwrap().pad, Pad::right(1));
        assert_eq!(p.decode(&[0xB0, 111, 127]).unwrap().pad, Pad::top(7));
        assert!(p.decode(&[0x90, 0x09, 127]).is_none());
    }

    #[test]
    fn mk2_bytes() {
        let p = Protocol::new(Model::Mk2);
        assert_eq!(p.init(), vec![vec![0xF0, 0x00, 0x20, 0x29, 0x02, 0x18, 0x22, 0x00, 0xF7]]);
        let m = p.encode_leds(&[(Pad::top(0), Rgb::WHITE)]);
        assert_eq!(m, vec![vec![0xF0, 0x00, 0x20, 0x29, 0x02, 0x18, 0x0B, 104, 63, 63, 63, 0xF7]]);
        assert_eq!(p.decode(&[0xB0, 104, 127]).unwrap().pad, Pad::top(0));
        assert_eq!(p.decode(&[0x90, 89, 127]).unwrap().pad, Pad::right(0));
    }

    #[test]
    fn pro_bytes() {
        let p = Protocol::new(Model::Pro);
        assert_eq!(p.init()[1], vec![0xF0, 0x00, 0x20, 0x29, 0x02, 0x10, 0x2C, 0x03, 0xF7]);
        let ev = p.decode(&[0x90, 11, 64]).unwrap();
        assert_eq!(ev.velocity, 64);
        assert_eq!(p.decode(&[0xB0, 10, 127]).unwrap().pad.kind(), PadKind::Left);
        assert_eq!(p.decode(&[0xB0, 1, 127]).unwrap().pad.kind(), PadKind::Bottom);
    }

    #[test]
    fn text_messages() {
        let p = Protocol::new(Model::MiniMk3);
        let m = p.text_scroll("Hi", Rgb::WHITE, false, 2).unwrap();
        assert_eq!(&m[..7], &[0xF0, 0x00, 0x20, 0x29, 0x02, 0x0D, 0x07]);
        assert_eq!(*m.last().unwrap(), 0xF7);
        assert_eq!(p.stop_text().unwrap(), vec![0xF0, 0x00, 0x20, 0x29, 0x02, 0x0D, 0x07, 0xF7]);
        assert!(Protocol::new(Model::Mk1).text_scroll("x", Rgb::RED, false, 3).is_none());
        let s = Protocol::new(Model::S).text_scroll("A", Rgb::GREEN, true, 4).unwrap();
        assert_eq!(&s[..5], &[0xF0, 0x00, 0x20, 0x29, 0x09]);
        assert_eq!(s[5] & 64, 64);
    }

    #[test]
    fn palette_lookup() {
        assert_eq!(nearest_palette(Rgb::RED), 5);
        assert_eq!(nearest_palette(Rgb::BLUE), 45);
        assert_eq!(nearest_palette(Rgb::BLACK), 0);
    }
}
