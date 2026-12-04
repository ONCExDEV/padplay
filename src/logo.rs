//! Het logo van PadPlay: 2×2 afgeronde pads, linksboven in de accentkleur.
//!
//! Wordt gebruikt voor het vensterpictogram én (via `build.rs`) voor het icoon in de .exe,
//! dus dit bestand mag niets uit de rest van de crate gebruiken.

/// Accentkleur (linksboven) en de kleur van de andere pads.
const ACCENT: [u8; 3] = [52, 211, 153];
const PAD: [u8; 3] = [235, 236, 240];

/// Het logo als RGBA-pixels (rij voor rij, van boven naar onder), `n` × `n`.
pub fn rgba(n: u32) -> Vec<u8> {
    // Ontworpen op 64 px: pads van 28, tussenruimte 8, hoekstraal 7.
    let s = n as f32 / 64.0;
    let (cell, gap, radius) = (28.0 * s, 8.0 * s, 7.0 * s);
    let mut out = Vec::with_capacity((n * n * 4) as usize);
    for y in 0..n {
        for x in 0..n {
            let (fx, fy) = (x as f32 + 0.5, y as f32 + 0.5);
            let mut px = [0u8, 0, 0, 0];
            for k in 0..4u32 {
                let ox = (k % 2) as f32 * (cell + gap);
                let oy = (k / 2) as f32 * (cell + gap);
                // Afstand tot een afgeronde rechthoek; de rand wordt zacht over één pixel.
                let qx = ((fx - ox - cell / 2.0).abs() - (cell / 2.0 - radius)).max(0.0);
                let qy = ((fy - oy - cell / 2.0).abs() - (cell / 2.0 - radius)).max(0.0);
                let dist = (qx * qx + qy * qy).sqrt() - radius;
                let alpha = (0.5 - dist).clamp(0.0, 1.0);
                if alpha > 0.0 {
                    let c = if k == 0 { ACCENT } else { PAD };
                    px = [c[0], c[1], c[2], (alpha * 255.0) as u8];
                }
            }
            out.extend_from_slice(&px);
        }
    }
    out
}

/// Een Windows-icoonbestand (.ico) met het logo in de gegeven formaten (32-bits, met alfa).
pub fn ico(sizes: &[u32]) -> Vec<u8> {
    let images: Vec<Vec<u8>> = sizes.iter().map(|&n| dib(n)).collect();
    let mut out = Vec::new();
    out.extend_from_slice(&[0, 0, 1, 0]); // gereserveerd, type 1 = icoon
    out.extend_from_slice(&(sizes.len() as u16).to_le_bytes());
    let mut offset = 6 + 16 * sizes.len() as u32;
    for (&n, img) in sizes.iter().zip(&images) {
        let side = if n >= 256 { 0 } else { n as u8 }; // 0 betekent 256
        out.extend_from_slice(&[side, side, 0, 0]);
        out.extend_from_slice(&1u16.to_le_bytes()); // vlakken
        out.extend_from_slice(&32u16.to_le_bytes()); // bits per pixel
        out.extend_from_slice(&(img.len() as u32).to_le_bytes());
        out.extend_from_slice(&offset.to_le_bytes());
        offset += img.len() as u32;
    }
    for img in images {
        out.extend_from_slice(&img);
    }
    out
}

/// Eén icoonafbeelding als DIB: BITMAPINFOHEADER, BGRA van onder naar boven, lege AND-masker.
fn dib(n: u32) -> Vec<u8> {
    let px = rgba(n);
    let mask_row = n.div_ceil(32) * 4;
    let mut out = Vec::with_capacity((40 + n * n * 4 + mask_row * n) as usize);
    out.extend_from_slice(&40u32.to_le_bytes());
    out.extend_from_slice(&(n as i32).to_le_bytes());
    out.extend_from_slice(&(2 * n as i32).to_le_bytes()); // hoogte telt kleur + masker
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&32u16.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes()); // geen compressie
    out.extend_from_slice(&(n * n * 4).to_le_bytes());
    out.extend_from_slice(&[0u8; 16]); // resolutie en palet: niet gebruikt
    for y in (0..n).rev() {
        for x in 0..n {
            let i = ((y * n + x) * 4) as usize;
            out.extend_from_slice(&[px[i + 2], px[i + 1], px[i], px[i + 3]]);
        }
    }
    out.resize(out.len() + (mask_row * n) as usize, 0);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ico_has_a_valid_directory() {
        let sizes = [16, 32, 256];
        let f = ico(&sizes);
        assert_eq!(&f[..6], &[0, 0, 1, 0, 3, 0]);
        let mut end = 6 + 16 * sizes.len();
        for (i, &n) in sizes.iter().enumerate() {
            let e = &f[6 + 16 * i..6 + 16 * (i + 1)];
            assert_eq!(e[0], if n == 256 { 0 } else { n as u8 });
            let len = u32::from_le_bytes(e[8..12].try_into().unwrap()) as usize;
            let off = u32::from_le_bytes(e[12..16].try_into().unwrap()) as usize;
            assert_eq!(off, end);
            assert_eq!(len, 40 + (n * n * 4 + n.div_ceil(32) * 4 * n) as usize);
            end += len;
        }
        assert_eq!(end, f.len());
    }

    #[test]
    fn accent_pad_is_top_left() {
        let px = rgba(64);
        let at = |x: usize, y: usize| &px[(y * 64 + x) * 4..(y * 64 + x) * 4 + 4];
        assert_eq!(at(14, 14), &[52, 211, 153, 255]);
        assert_eq!(at(50, 50), &[235, 236, 240, 255]);
        assert_eq!(at(32, 32)[3], 0); // tussenruimte is doorzichtig
    }
}
