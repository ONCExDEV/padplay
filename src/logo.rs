//! Het logo van PadPlay: zes pads die samen een afspeelteken vormen (drie, twee, één), steeds feller
//! naar de punt toe, op een donkere tegel.
//!
//! Wordt gebruikt voor het vensterpictogram, in de app én (via `build.rs`) voor het icoon in de .exe,
//! dus dit bestand mag niets uit de rest van de crate gebruiken.

/// De accentkleur en de tegel waar het logo op ligt.
pub const ACCENT: [u8; 3] = [198, 242, 78];
pub const TILE: [u8; 3] = [17, 19, 23];

/// Midden (x, y) en felheid van elke pad, op een vlak van 1 × 1.
pub const PADS: [(f32, f32, f32); 6] = [(0.265, 0.245, 0.42), (0.265, 0.5, 0.42), (0.265, 0.755, 0.42), (0.52, 0.3725, 0.72), (0.52, 0.6275, 0.72), (0.775, 0.5, 1.0)];
/// Zijde en hoekstraal van een pad, en de hoekstraal van de tegel.
pub const CELL: f32 = 0.205;
pub const RADIUS: f32 = 0.055;
pub const TILE_RADIUS: f32 = 0.23;

/// Hoeveel van een pixel binnen een afgerond vierkant valt; de rand is zacht over één pixel.
fn cover(fx: f32, fy: f32, cx: f32, cy: f32, side: f32, radius: f32) -> f32 {
    let qx = ((fx - cx).abs() - (side / 2.0 - radius)).max(0.0);
    let qy = ((fy - cy).abs() - (side / 2.0 - radius)).max(0.0);
    (0.5 - ((qx * qx + qy * qy).sqrt() - radius)).clamp(0.0, 1.0)
}

/// Het logo als RGBA-pixels (rij voor rij, van boven naar onder), `n` × `n`.
pub fn rgba(n: u32) -> Vec<u8> {
    tinted(n, ACCENT, TILE)
}

/// Het logo in andere kleuren.
pub fn tinted(n: u32, accent: [u8; 3], tile: [u8; 3]) -> Vec<u8> {
    let s = n as f32;
    let mut out = Vec::with_capacity((n * n * 4) as usize);
    for y in 0..n {
        for x in 0..n {
            let (fx, fy) = (x as f32 + 0.5, y as f32 + 0.5);
            let mut color = tile.map(f32::from);
            for (px, py, light) in PADS {
                let a = cover(fx, fy, px * s, py * s, CELL * s, RADIUS * s) * light;
                for (c, to) in color.iter_mut().zip(accent) {
                    *c += (f32::from(to) - *c) * a;
                }
            }
            let inside = cover(fx, fy, s / 2.0, s / 2.0, s, TILE_RADIUS * s);
            out.extend_from_slice(&[color[0].round() as u8, color[1].round() as u8, color[2].round() as u8, (inside * 255.0).round() as u8]);
        }
    }
    out
}

/// Een Windows-icoonbestand (.ico) met het logo in de gegeven formaten (32-bits, met alfa).
pub fn ico(sizes: &[u32]) -> Vec<u8> {
    ico_in(sizes, ACCENT, TILE)
}

pub fn ico_in(sizes: &[u32], accent: [u8; 3], tile: [u8; 3]) -> Vec<u8> {
    let images: Vec<Vec<u8>> = sizes.iter().map(|&n| dib(n, &tinted(n, accent, tile))).collect();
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
fn dib(n: u32, px: &[u8]) -> Vec<u8> {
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
    fn the_tip_is_the_brightest_pad() {
        let px = rgba(100);
        let at = |x: usize, y: usize| &px[(y * 100 + x) * 4..(y * 100 + x) * 4 + 4];
        assert_eq!(at(77, 50), &[198, 242, 78, 255], "de punt is de accentkleur");
        assert!(at(26, 50)[1] < at(52, 37)[1] && at(52, 37)[1] < at(77, 50)[1], "steeds feller naar rechts");
        assert_eq!(at(39, 50), &[17, 19, 23, 255], "tussen de pads zie je de tegel");
        assert_eq!(at(0, 0)[3], 0, "de hoeken zijn doorzichtig");
    }
}
