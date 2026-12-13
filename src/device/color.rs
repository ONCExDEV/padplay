//! RGB-kleur die overal in de app gebruikt wordt (0..=255 per kanaal).

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Rgb {
    pub r: u8,
    pub g: u8,
    pub b: u8,
}

impl Rgb {
    pub const BLACK: Rgb = Rgb::new(0, 0, 0);
    pub const WHITE: Rgb = Rgb::new(255, 255, 255);
    pub const RED: Rgb = Rgb::new(255, 0, 0);
    pub const GREEN: Rgb = Rgb::new(0, 255, 0);
    pub const BLUE: Rgb = Rgb::new(0, 0, 255);
    pub const YELLOW: Rgb = Rgb::new(255, 200, 0);
    pub const ORANGE: Rgb = Rgb::new(255, 100, 0);
    pub const CYAN: Rgb = Rgb::new(0, 220, 255);
    pub const PURPLE: Rgb = Rgb::new(160, 0, 255);
    pub const PINK: Rgb = Rgb::new(255, 0, 140);

    pub const fn new(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b }
    }

    /// Kleur uit tint (0..1), verzadiging (0..1) en helderheid (0..1).
    pub fn hsv(h: f32, s: f32, v: f32) -> Self {
        let h = h.rem_euclid(1.0) * 6.0;
        let i = h.floor() as i32;
        let f = h - i as f32;
        let p = v * (1.0 - s);
        let q = v * (1.0 - s * f);
        let t = v * (1.0 - s * (1.0 - f));
        let (r, g, b) = match i {
            0 => (v, t, p),
            1 => (q, v, p),
            2 => (p, v, t),
            3 => (p, q, v),
            4 => (t, p, v),
            _ => (v, p, q),
        };
        Self::from_f32(r, g, b)
    }

    pub fn from_f32(r: f32, g: f32, b: f32) -> Self {
        let c = |x: f32| (x.clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
        Self::new(c(r), c(g), c(b))
    }

    pub fn to_f32(self) -> [f32; 3] {
        [self.r as f32 / 255.0, self.g as f32 / 255.0, self.b as f32 / 255.0]
    }

    /// Vermenigvuldig helderheid met `k` (0..1+).
    pub fn scale(self, k: f32) -> Self {
        let [r, g, b] = self.to_f32();
        Self::from_f32(r * k, g * k, b * k)
    }

    /// Feller of zwakker met behoud van tint: wat al op volle sterkte staat kan niet feller.
    pub fn gain(self, k: f32) -> Self {
        let max = f32::from(self.max_channel());
        if max <= 0.0 { self } else { self.scale(k.clamp(0.0, 255.0 / max)) }
    }

    pub fn lerp(self, other: Rgb, t: f32) -> Self {
        let t = t.clamp(0.0, 1.0);
        let [r1, g1, b1] = self.to_f32();
        let [r2, g2, b2] = other.to_f32();
        Self::from_f32(r1 + (r2 - r1) * t, g1 + (g2 - g1) * t, b1 + (b2 - b1) * t)
    }

    /// Optellen met verzadiging (lichtmenging).
    pub fn add(self, other: Rgb) -> Self {
        Self::new(self.r.saturating_add(other.r), self.g.saturating_add(other.g), self.b.saturating_add(other.b))
    }

    pub fn max_channel(self) -> u8 {
        self.r.max(self.g).max(self.b)
    }

    pub fn is_off(self) -> bool {
        self.max_channel() == 0
    }

    #[allow(dead_code)]
    pub fn to_hex(self) -> String {
        format!("#{:02X}{:02X}{:02X}", self.r, self.g, self.b)
    }

    #[allow(dead_code)]
    pub fn from_hex(s: &str) -> Option<Self> {
        let s = s.trim().trim_start_matches('#');
        if s.len() != 6 {
            return None;
        }
        let v = u32::from_str_radix(s, 16).ok()?;
        Some(Self::new((v >> 16) as u8, (v >> 8) as u8, v as u8))
    }

    /// Kanaalwaarden voor RGB-modellen met een bereik van 0..=max (63 of 127).
    pub fn quantize(self, max: u8) -> [u8; 3] {
        let q = |c: u8| ((c as u32 * max as u32 + 127) / 255) as u8;
        [q(self.r), q(self.g), q(self.b)]
    }

    /// Omzetting naar de rood/groen-LED's van de oudste Launchpads (elk 0..=3).
    /// Blauw bestaat daar niet: blauwe tinten worden zo goed mogelijk benaderd
    /// zodat er toch iets brandt (paars → rood-achtig, cyaan → groen-achtig).
    pub fn to_red_green(self) -> (u8, u8) {
        let [r, g, b] = self.to_f32();
        let red = r.max(b * 0.55);
        let green = g.max(b * 0.35);
        let q = |x: f32| -> u8 {
            if x < 0.08 {
                0
            } else if x < 0.38 {
                1
            } else if x < 0.7 {
                2
            } else {
                3
            }
        };
        (q(red), q(green))
    }
}

/// Een fijne, goed onderscheidbare reeks kleuren voor secties en groepen.
pub const SECTION_PALETTE: [Rgb; 10] = [
    Rgb::new(0, 200, 255),   // cyaan
    Rgb::new(255, 40, 160),  // roze
    Rgb::new(255, 170, 0),   // oranje-geel
    Rgb::new(120, 60, 255),  // paars
    Rgb::new(0, 255, 120),   // groen
    Rgb::new(255, 60, 40),   // rood
    Rgb::new(40, 90, 255),   // blauw
    Rgb::new(230, 255, 40),  // limoen
    Rgb::new(255, 110, 200), // lichtroze
    Rgb::new(0, 255, 220),   // turquoise
];

/// Kleurthema's voor een heel liedje (Studio): naam + kleuren per deel.
pub const COLOR_THEMES: [(&str, [Rgb; 5]); 10] = [
    ("Standaard", [SECTION_PALETTE[0], SECTION_PALETTE[1], SECTION_PALETTE[2], SECTION_PALETTE[3], SECTION_PALETTE[4]]),
    ("Neon", [Rgb::new(255, 0, 200), Rgb::new(0, 255, 255), Rgb::new(180, 255, 0), Rgb::new(140, 0, 255), Rgb::new(255, 255, 0)]),
    ("Zonsondergang", [Rgb::new(255, 90, 0), Rgb::new(255, 30, 90), Rgb::new(255, 170, 30), Rgb::new(170, 20, 160), Rgb::new(255, 120, 120)]),
    ("Oceaan", [Rgb::new(0, 120, 255), Rgb::new(0, 230, 220), Rgb::new(30, 60, 200), Rgb::new(0, 200, 140), Rgb::new(120, 200, 255)]),
    ("Vuur", [Rgb::new(255, 30, 0), Rgb::new(255, 110, 0), Rgb::new(255, 200, 0), Rgb::new(200, 0, 0), Rgb::new(255, 160, 80)]),
    ("IJs", [Rgb::new(150, 230, 255), Rgb::new(255, 255, 255), Rgb::new(60, 140, 255), Rgb::new(170, 170, 255), Rgb::new(0, 220, 255)]),
    ("Bos", [Rgb::new(0, 200, 60), Rgb::new(150, 255, 0), Rgb::new(0, 120, 40), Rgb::new(220, 200, 0), Rgb::new(0, 255, 160)]),
    ("Snoep", [Rgb::new(255, 120, 200), Rgb::new(120, 220, 255), Rgb::new(255, 230, 120), Rgb::new(190, 140, 255), Rgb::new(140, 255, 190)]),
    ("Cyber", [Rgb::new(0, 255, 140), Rgb::new(255, 0, 90), Rgb::new(0, 160, 255), Rgb::new(255, 220, 0), Rgb::new(170, 0, 255)]),
    ("Eén kleur", [Rgb::new(0, 200, 255), Rgb::new(0, 150, 255), Rgb::new(0, 230, 255), Rgb::new(0, 120, 230), Rgb::new(60, 210, 255)]),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quantize_ranges() {
        assert_eq!(Rgb::WHITE.quantize(127), [127, 127, 127]);
        assert_eq!(Rgb::WHITE.quantize(63), [63, 63, 63]);
        assert_eq!(Rgb::BLACK.quantize(127), [0, 0, 0]);
        assert_eq!(Rgb::new(128, 0, 0).quantize(127)[0], 64);
    }

    #[test]
    fn red_green_mapping() {
        assert_eq!(Rgb::RED.to_red_green(), (3, 0));
        assert_eq!(Rgb::GREEN.to_red_green(), (0, 3));
        assert_eq!(Rgb::BLACK.to_red_green(), (0, 0));
        let (r, g) = Rgb::new(255, 255, 0).to_red_green();
        assert_eq!((r, g), (3, 3));
        // blauw moet toch iets laten branden
        let (r, g) = Rgb::BLUE.to_red_green();
        assert!(r + g > 0);
    }

    #[test]
    fn hex_roundtrip() {
        let c = Rgb::new(12, 200, 255);
        assert_eq!(Rgb::from_hex(&c.to_hex()), Some(c));
    }

    #[test]
    fn hsv_primaries() {
        assert_eq!(Rgb::hsv(0.0, 1.0, 1.0), Rgb::RED);
        assert_eq!(Rgb::hsv(1.0 / 3.0, 1.0, 1.0), Rgb::GREEN);
    }
}
