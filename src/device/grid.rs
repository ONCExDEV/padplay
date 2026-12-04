//! Gezamenlijk coördinatenstelsel voor alle Launchpads.
//!
//! We gebruiken het 10×10-raster van de "Programmer-modus" van de nieuwere modellen:
//! index = 10·y + x, met x = 0..9 van links naar rechts en y = 0..9 van onder naar boven.
//!
//! ```text
//!  y=9:  90 | 91 92 93 94 95 96 97 98 | 99      bovenrij (knoppen) + logo
//!  y=8:  80 | 81 82 83 84 85 86 87 88 | 89
//!   ...
//!  y=1:  10 | 11 12 13 14 15 16 17 18 | 19      rechterkolom (x=9) = scene-knoppen
//!  y=0:   0 |  1  2  3  4  5  6  7  8 |  9      onderrij (alleen Pro-modellen)
//! ```
//! Het speelveld is x,y ∈ 1..=8.

use super::color::Rgb;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Pad {
    pub x: u8,
    pub y: u8,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PadKind {
    Grid,
    Top,
    Right,
    Left,
    Bottom,
    Logo,
    Corner,
}

impl Pad {
    pub const fn new(x: u8, y: u8) -> Self {
        Self { x, y }
    }

    /// Pad in het 8×8-speelveld via kolom/rij vanaf linksboven (0..8, 0..8).
    pub const fn grid(col: u8, row_from_top: u8) -> Self {
        Self { x: col + 1, y: 8 - row_from_top }
    }

    pub const fn top(i: u8) -> Self {
        Self { x: i + 1, y: 9 }
    }

    /// Rechterkolom, i = 0 is de bovenste knop.
    pub const fn right(i: u8) -> Self {
        Self { x: 9, y: 8 - i }
    }

    pub const fn index(self) -> usize {
        self.y as usize * 10 + self.x as usize
    }

    pub fn from_index(i: usize) -> Option<Self> {
        if i < 100 { Some(Self::new((i % 10) as u8, (i / 10) as u8)) } else { None }
    }

    pub fn kind(self) -> PadKind {
        match (self.x, self.y) {
            (1..=8, 1..=8) => PadKind::Grid,
            (1..=8, 9) => PadKind::Top,
            (9, 1..=8) => PadKind::Right,
            (0, 1..=8) => PadKind::Left,
            (1..=8, 0) => PadKind::Bottom,
            (9, 9) => PadKind::Logo,
            _ => PadKind::Corner,
        }
    }

    #[cfg(test)]
    pub fn distance(self, other: Pad) -> f32 {
        let dx = self.x as f32 - other.x as f32;
        let dy = self.y as f32 - other.y as f32;
        (dx * dx + dy * dy).sqrt()
    }

    pub fn is_grid(self) -> bool {
        self.kind() == PadKind::Grid
    }

    /// Kolom (0..8) en rij vanaf boven (0..8) binnen het speelveld.
    pub fn grid_pos(self) -> Option<(u8, u8)> {
        if self.is_grid() { Some((self.x - 1, 8 - self.y)) } else { None }
    }

    /// Index van een bovenknop (0..8, links → rechts).
    pub fn top_index(self) -> Option<u8> {
        if self.kind() == PadKind::Top { Some(self.x - 1) } else { None }
    }

    /// Index van een rechterknop (0..8, boven → onder).
    pub fn right_index(self) -> Option<u8> {
        if self.kind() == PadKind::Right { Some(8 - self.y) } else { None }
    }

    pub fn all_grid() -> impl Iterator<Item = Pad> {
        (0..8u8).flat_map(|row| (0..8u8).map(move |col| Pad::grid(col, row)))
    }
}

/// Een volledig beeld voor de Launchpad (100 lampjes).
#[derive(Clone, Debug, PartialEq)]
pub struct Frame(pub [Rgb; 100]);

impl Default for Frame {
    fn default() -> Self {
        Self([Rgb::BLACK; 100])
    }
}

impl Frame {
    pub fn get(&self, p: Pad) -> Rgb {
        self.0[p.index()]
    }

    pub fn set(&mut self, p: Pad, c: Rgb) {
        self.0[p.index()] = c;
    }

    pub fn add(&mut self, p: Pad, c: Rgb) {
        let i = p.index();
        self.0[i] = self.0[i].add(c);
    }

    #[allow(dead_code)]
    pub fn clear(&mut self) {
        self.0 = [Rgb::BLACK; 100];
    }
}

/// Wat één lampje toont: een eigen RGB-kleur of een kleur uit het palet van het apparaat
/// (originele lichtbestanden gebruiken het palet; zo zijn de kleuren op de Launchpad exact).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Led {
    Rgb(Rgb),
    Palette(u8),
}

impl Default for Led {
    fn default() -> Self {
        Led::Rgb(Rgb::BLACK)
    }
}

impl Led {
    /// Kleur voor het scherm (palet benaderd).
    pub fn rgb(self) -> Rgb {
        match self {
            Led::Rgb(c) => c,
            Led::Palette(i) => super::palette::palette_rgb(i),
        }
    }
}

/// Paletkleuren bovenop een `Frame`: `NO_PALETTE` = gebruik de RGB-kleur van het frame.
pub type PaletteLayer = [u8; 100];
pub const NO_PALETTE: u8 = 0xFF;

/// Een knop-gebeurtenis, ongeacht welk model.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PadEvent {
    pub pad: Pad,
    pub pressed: bool,
    /// 1..=127; modellen zonder aanslaggevoeligheid geven altijd 127.
    pub velocity: u8,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn coordinates() {
        assert_eq!(Pad::grid(0, 0).index(), 81); // linksboven
        assert_eq!(Pad::grid(7, 7).index(), 18); // rechtsonder
        assert_eq!(Pad::grid(0, 7).index(), 11); // linksonder
        assert_eq!(Pad::top(0).index(), 91);
        assert_eq!(Pad::right(0).index(), 89);
        assert_eq!(Pad::right(7).index(), 19);
        assert_eq!(Pad::from_index(99).unwrap().kind(), PadKind::Logo);
        assert_eq!(Pad::grid(3, 5).grid_pos(), Some((3, 5)));
        assert_eq!(Pad::all_grid().count(), 64);
    }
}
