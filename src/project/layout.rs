//! Notenindeling van Launchpad-projecten in Ableton ("drum rack"-indeling).
//!
//! Afgeleid uit de opgeslagen tabellen van Kaskobi's Input Manager v7 in een echt project
//! (Bilewater): Programmer-knop → interne noot.
//! - Speelveld: noten 36..=99 in vier blokken van 4×4 (linksonder 36–51, linksboven 52–67,
//!   rechtsonder 68–83, rechtsboven 84–99), per blok van onder naar boven, links naar rechts.
//! - Bovenrij 28..=35 (links → rechts), rechterkolom 100..=107 (boven → onder),
//!   linkerkolom 108..=115 (boven → onder), onderrij 116..=123 (links → rechts), hoek linksboven 26.
//!
//! Andere noten (bijv. 12–19, 27, 126, 127 in lichtbestanden voor grotere Launchpads)
//! hebben geen bekende plek en worden gemeld, niet geraden.

use crate::device::Pad;

/// Pad voor een interne noot, of `None` als die plek onbekend is.
pub fn note_to_pad(note: u8) -> Option<Pad> {
    match note {
        36..=99 => {
            let i = note - 36;
            let quad = i / 16;
            let within = i % 16;
            let (row, col) = (within / 4, within % 4);
            let x = col + 1 + if quad >= 2 { 4 } else { 0 };
            let y = row + 1 + if quad % 2 == 1 { 4 } else { 0 };
            Some(Pad::new(x, y))
        }
        28..=35 => Some(Pad::top(note - 28)),
        100..=107 => Some(Pad::right(note - 100)),
        108..=115 => Some(Pad::new(0, 8 - (note - 108))),
        116..=123 => Some(Pad::new(note - 116 + 1, 0)),
        26 => Some(Pad::new(0, 9)),
        _ => None,
    }
}

/// Interne noot voor een pad (omgekeerde van `note_to_pad`).
pub fn pad_to_note(pad: Pad) -> Option<u8> {
    match (pad.x, pad.y) {
        (1..=8, 1..=8) => {
            let (cx, cy) = (pad.x - 1, pad.y - 1);
            let quad = if cx >= 4 { 2 } else { 0 } + if cy >= 4 { 1 } else { 0 };
            Some(36 + quad * 16 + (cy % 4) * 4 + (cx % 4))
        }
        (1..=8, 9) => Some(28 + pad.x - 1),
        (9, 1..=8) => Some(100 + (8 - pad.y)),
        (0, 1..=8) => Some(108 + (8 - pad.y)),
        (1..=8, 0) => Some(116 + pad.x - 1),
        (0, 9) => Some(26),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_input_manager_table() {
        // Uit Input Manager v7 `table[3]`: rij-voor-rij-noot → blokindeling.
        // Onderste rij (rij-voor-rij 36..43) = 36,37,38,39,68,69,70,71.
        let bottom: Vec<u8> = (0..8).map(|c| pad_to_note(Pad::new(c + 1, 1)).unwrap()).collect();
        assert_eq!(bottom, vec![36, 37, 38, 39, 68, 69, 70, 71]);
        // Tweede rij = 40..43, 72..75; vijfde rij (bovenste helft) begint op 52.
        assert_eq!(pad_to_note(Pad::new(1, 2)), Some(40));
        assert_eq!(pad_to_note(Pad::new(5, 2)), Some(72));
        assert_eq!(pad_to_note(Pad::new(1, 5)), Some(52));
        assert_eq!(pad_to_note(Pad::new(8, 8)), Some(99));
        // `table[1]`: Programmer 89 (rechts boven) → 100, 19 → 107, 91..98 → 28..35, 80 → 108, 90 → 26.
        assert_eq!(pad_to_note(Pad::from_index(89).unwrap()), Some(100));
        assert_eq!(pad_to_note(Pad::from_index(19).unwrap()), Some(107));
        assert_eq!(pad_to_note(Pad::from_index(91).unwrap()), Some(28));
        assert_eq!(pad_to_note(Pad::from_index(80).unwrap()), Some(108));
        assert_eq!(pad_to_note(Pad::from_index(10).unwrap()), Some(115));
        assert_eq!(pad_to_note(Pad::from_index(1).unwrap()), Some(116));
        assert_eq!(pad_to_note(Pad::from_index(90).unwrap()), Some(26));
        // Omkeerbaar voor alle bekende noten.
        for n in 0..=127u8 {
            if let Some(p) = note_to_pad(n) {
                assert_eq!(pad_to_note(p), Some(n), "noot {n}");
            }
        }
        assert_eq!(note_to_pad(12), None);
        assert_eq!(note_to_pad(127), None);
        assert_eq!(pad_to_note(Pad::new(9, 9)), None);
    }
}
