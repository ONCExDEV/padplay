//! Het standaard-kleurenpalet (velocity 0..127) van de RGB-Launchpads.
//!
//! Let op: Novation publiceert dit palet alleen als afbeelding. Deze RGB-waarden zijn een
//! benadering voor het scherm (virtuele Launchpad) en voor modellen zonder palet.
//! Een echte MK2/Pro/X/Mini MK3/Pro MK3 krijgt het paletnummer zelf, dus daar zijn de kleuren exact.

use super::color::Rgb;

const fn c(r: u8, g: u8, b: u8) -> Rgb {
    Rgb::new(r, g, b)
}

/// Benaderde kleuren van paletnummer 0..127.
pub const NOVATION_APPROX: [Rgb; 128] = [
    // 0..3: zwart en grijstinten
    c(0, 0, 0),
    c(64, 64, 64),
    c(128, 128, 128),
    c(255, 255, 255),
    // 4..63: per tint licht, vol, half, donker
    c(255, 77, 77),
    c(255, 0, 0),
    c(89, 0, 0),
    c(25, 0, 0),
    c(255, 189, 108),
    c(255, 84, 0),
    c(89, 29, 0),
    c(39, 27, 0),
    c(255, 255, 76),
    c(255, 255, 0),
    c(89, 89, 0),
    c(25, 25, 0),
    c(136, 255, 76),
    c(84, 255, 0),
    c(29, 89, 0),
    c(20, 43, 0),
    c(76, 255, 76),
    c(0, 255, 0),
    c(0, 89, 0),
    c(0, 25, 0),
    c(76, 255, 94),
    c(0, 255, 25),
    c(0, 89, 13),
    c(0, 25, 2),
    c(76, 255, 136),
    c(0, 255, 85),
    c(0, 89, 29),
    c(0, 31, 18),
    c(76, 255, 183),
    c(0, 255, 153),
    c(0, 89, 53),
    c(0, 25, 18),
    c(76, 195, 255),
    c(0, 169, 255),
    c(0, 65, 82),
    c(0, 16, 25),
    c(76, 136, 255),
    c(0, 85, 255),
    c(0, 29, 89),
    c(0, 8, 25),
    c(76, 76, 255),
    c(0, 0, 255),
    c(0, 0, 89),
    c(0, 0, 25),
    c(135, 76, 255),
    c(84, 0, 255),
    c(25, 0, 100),
    c(15, 0, 48),
    c(255, 76, 255),
    c(255, 0, 255),
    c(89, 0, 89),
    c(25, 0, 25),
    c(255, 76, 135),
    c(255, 0, 84),
    c(89, 0, 29),
    c(34, 0, 19),
    c(255, 21, 0),
    c(153, 53, 0),
    c(121, 81, 0),
    c(67, 100, 0),
    // 64..127: gemengde kleuren
    c(3, 57, 0),
    c(0, 87, 53),
    c(0, 84, 127),
    c(0, 0, 255),
    c(0, 69, 79),
    c(37, 0, 204),
    c(127, 127, 127),
    c(32, 32, 32),
    c(255, 0, 0),
    c(189, 255, 45),
    c(175, 237, 6),
    c(100, 255, 9),
    c(16, 139, 0),
    c(0, 255, 135),
    c(0, 169, 255),
    c(0, 42, 255),
    c(63, 0, 255),
    c(122, 0, 255),
    c(178, 26, 125),
    c(64, 33, 0),
    c(255, 74, 0),
    c(136, 225, 6),
    c(114, 255, 21),
    c(0, 255, 0),
    c(59, 255, 38),
    c(89, 255, 113),
    c(56, 255, 204),
    c(91, 138, 255),
    c(49, 81, 198),
    c(135, 127, 233),
    c(211, 29, 255),
    c(255, 0, 93),
    c(255, 127, 0),
    c(185, 176, 0),
    c(144, 255, 0),
    c(131, 93, 7),
    c(57, 43, 0),
    c(20, 76, 16),
    c(13, 80, 56),
    c(21, 21, 42),
    c(22, 32, 90),
    c(105, 60, 28),
    c(168, 0, 10),
    c(222, 81, 61),
    c(216, 106, 28),
    c(255, 225, 38),
    c(158, 225, 47),
    c(103, 181, 15),
    c(30, 30, 48),
    c(220, 255, 107),
    c(128, 255, 189),
    c(154, 153, 255),
    c(142, 102, 255),
    c(64, 64, 64),
    c(117, 117, 117),
    c(222, 255, 255),
    c(159, 0, 0),
    c(53, 0, 0),
    c(26, 208, 0),
    c(7, 66, 0),
    c(185, 176, 0),
    c(63, 49, 0),
    c(179, 95, 0),
    c(75, 21, 2),
];

pub fn palette_rgb(index: u8) -> Rgb {
    NOVATION_APPROX[(index & 0x7F) as usize]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_entries() {
        assert_eq!(palette_rgb(0), Rgb::BLACK);
        assert_eq!(palette_rgb(3), Rgb::WHITE);
        assert_eq!(palette_rgb(5), Rgb::RED);
        assert_eq!(palette_rgb(21), Rgb::GREEN);
        assert_eq!(palette_rgb(45), Rgb::BLUE);
        assert_eq!(palette_rgb(200), palette_rgb(72));
    }
}
