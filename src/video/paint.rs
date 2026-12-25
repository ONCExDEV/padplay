//! Tekent de Launchpad met zijn lichten in de beeldjes van een video, zoals op het Podium.
//!
//! Elk lampje heeft vooraf berekende maskers (vlak, gloed, opdruk). Een beeldje is daardoor alleen
//! nog optellen, verdeeld over een paar threads, en komt er meteen uit in de vorm die de
//! videocodering wil (NV12: helderheid los van de kleur).

use crate::device::{Frame, Pad, Rgb};
use crate::ui::theme::{led_vivid, semibold};
use eframe::egui::{self, Color32, FontId, epaint};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    /// Telefoon rechtop (TikTok, Reels, Shorts).
    Portrait,
    Square,
    /// YouTube, tv.
    Wide,
}

impl Format {
    pub const ALL: [Format; 3] = [Format::Portrait, Format::Square, Format::Wide];

    pub fn name(self) -> &'static str {
        match self {
            Format::Portrait => t!("Staand", "Portrait"),
            Format::Square => t!("Vierkant", "Square"),
            Format::Wide => t!("Liggend", "Wide"),
        }
    }

    pub fn hint(self) -> &'static str {
        match self {
            Format::Portrait => t!("Voor TikTok, Reels en Shorts (1080 × 1920)", "For TikTok, Reels and Shorts (1080 × 1920)"),
            Format::Square => t!("Voor een bericht (1080 × 1080)", "For a post (1080 × 1080)"),
            Format::Wide => t!("Voor YouTube en tv (1920 × 1080)", "For YouTube and TV (1920 × 1080)"),
        }
    }

    pub fn size(self) -> (usize, usize) {
        match self {
            Format::Portrait => (1080, 1920),
            Format::Square => (1080, 1080),
            Format::Wide => (1920, 1080),
        }
    }
}

impl From<u8> for Format {
    fn from(i: u8) -> Self {
        Format::ALL[usize::from(i).min(2)]
    }
}

impl From<Format> for u8 {
    fn from(f: Format) -> u8 {
        f as u8
    }
}

const BODY: [f32; 3] = [9.0, 9.0, 11.0];
const PAD: [f32; 3] = [27.0, 28.0, 32.0];
const EDGE: [f32; 3] = [18.0, 18.5, 21.5];
const RIM: [f32; 3] = [38.0, 39.0, 44.0];
const INK: [f32; 3] = [84.0, 86.0, 94.0];

/// Eén lampje: per punt hoeveel het de ondergrond dooft, hoeveel kleur en hoeveel wit erbij komt.
struct Key {
    pad: usize,
    x: i32,
    y: i32,
    w: usize,
    h: usize,
    px: Vec<[f32; 3]>,
}

pub struct Painter {
    pub w: usize,
    pub h: usize,
    base: Vec<[f32; 3]>,
    keys: Vec<Key>,
    /// Rijen waarin lampjes zitten; de rest verandert nooit.
    live: std::ops::Range<usize>,
    threads: usize,
    last: Option<Frame>,
    nv12: Vec<u8>,
}

/// Afstand tot een afgeronde rechthoek (negatief = erbinnen).
fn sdf(x: f32, y: f32, r: [f32; 4], round: f32) -> f32 {
    let (cx, cy) = ((r[0] + r[2]) / 2.0, (r[1] + r[3]) / 2.0);
    let dx = (x - cx).abs() - (r[2] - r[0]) / 2.0 + round;
    let dy = (y - cy).abs() - (r[3] - r[1]) / 2.0 + round;
    dx.max(0.0).hypot(dy.max(0.0)) + dx.max(dy).min(0.0) - round
}

fn cover(d: f32) -> f32 {
    (0.5 - d).clamp(0.0, 1.0)
}

/// Zachte rand van `blur` breed.
fn soft(d: f32, blur: f32) -> f32 {
    let t = (0.5 - d / blur).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn inside(poly: &[(f32, f32)], x: f32, y: f32) -> bool {
    let mut hit = false;
    let mut j = poly.len() - 1;
    for i in 0..poly.len() {
        let ((xi, yi), (xj, yj)) = (poly[i], poly[j]);
        if (yi > y) != (yj > y) && x < (xj - xi) * (y - yi) / (yj - yi) + xi {
            hit = !hit;
        }
        j = i;
    }
    hit
}

/// Dekking van een veelhoek op een punt (16 proefpunten).
fn poly_cover(poly: &[(f32, f32)], x: f32, y: f32) -> f32 {
    let mut n = 0;
    for i in 0..16 {
        let (sx, sy) = ((i % 4) as f32 / 4.0 - 0.375, (i / 4) as f32 / 4.0 - 0.375);
        n += u32::from(inside(poly, x + sx, y + sy));
    }
    n as f32 / 16.0
}

fn mix(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    std::array::from_fn(|i| a[i] + (b[i] - a[i]) * t)
}

/// Letters als dekkingsmasker.
struct Letters {
    fonts: epaint::text::Fonts,
}

struct TextMask {
    w: usize,
    h: usize,
    a: Vec<f32>,
}

impl TextMask {
    fn at(&self, x: i32, y: i32) -> f32 {
        if x < 0 || y < 0 || x as usize >= self.w || y as usize >= self.h { 0.0 } else { self.a[y as usize * self.w + x as usize] }
    }
}

impl Letters {
    fn new(defs: egui::FontDefinitions) -> Self {
        Self { fonts: epaint::text::Fonts::new(epaint::text::TextOptions::default(), defs) }
    }

    fn mask(&mut self, text: &str, font: FontId, width: f32) -> TextMask {
        let mut view = self.fonts.with_pixels_per_point(1.0);
        let mut job = egui::text::LayoutJob::simple(text.to_string(), font, Color32::WHITE, width);
        job.wrap.max_rows = 3;
        let galley = view.layout_job(job);
        let image = view.image();
        let (w, h) = (galley.size().x.ceil() as usize + 4, galley.size().y.ceil() as usize + 4);
        let mut a = vec![0.0f32; w * h];
        for row in &galley.rows {
            for g in &row.glyphs {
                if g.uv_rect.is_nothing() {
                    continue;
                }
                let at = row.pos.to_vec2() + g.pos.to_vec2() + g.uv_rect.offset;
                let (ox, oy) = (at.x.round() as i32, at.y.round() as i32);
                for v in g.uv_rect.min[1]..g.uv_rect.max[1] {
                    for u in g.uv_rect.min[0]..g.uv_rect.max[0] {
                        let (x, y) = (ox + i32::from(u - g.uv_rect.min[0]), oy + i32::from(v - g.uv_rect.min[1]));
                        if x >= 0 && y >= 0 && (x as usize) < w && (y as usize) < h {
                            let c = f32::from(image[(u as usize, v as usize)].a()) / 255.0;
                            let p = &mut a[y as usize * w + x as usize];
                            *p = p.max(c);
                        }
                    }
                }
            }
        }
        TextMask { w, h, a }
    }
}

impl Painter {
    /// `title` = (titel, regel eronder).
    pub fn new(format: Format, title: Option<(&str, &str)>, defs: egui::FontDefinitions) -> Self {
        let (w, h) = format.size();
        let mut text = Letters::new(defs);
        // Hele punten per pad: dan is elk lampje scherp en gelijk.
        let (size, dx, dy) = match (format, title.is_some()) {
            (Format::Portrait, true) => (1020, 30, 360),
            (Format::Portrait, false) => (1020, 30, 450),
            (Format::Square, true) => (900, 90, 24),
            (Format::Square, false) => (1020, 30, 30),
            (Format::Wide, true) => (1020, 800, 30),
            (Format::Wide, false) => (1020, 450, 30),
        };
        let mut base = vec![[0.0f32; 3]; w * h];
        let body = [dx as f32, dy as f32, (dx + size) as f32, (dy + size) as f32];
        for y in dy.max(1) - 1..(dy + size + 1).min(h) {
            for x in dx.max(1) - 1..(dx + size + 1).min(w) {
                let d = sdf(x as f32 + 0.5, y as f32 + 0.5, body, size as f32 * 0.035);
                let line = cover((d + 1.0).abs() - 0.5) * 10.0;
                base[y * w + x] = BODY.map(|v| v * cover(d) + line);
            }
        }
        let cell = (size as f32 * 0.91 / 9.0).floor();
        let left = dx as f32 + ((size as f32 - cell * 9.0) / 2.0).floor();
        let top = dy as f32 + (size as f32 * 0.06).floor();
        let mut p = Self { w, h, base, keys: Vec::new(), live: 0..h, threads: 1, last: None, nv12: vec![0; w * h * 3 / 2] };
        for y in 1..=9u8 {
            for x in 1..=9u8 {
                let pad = Pad { x, y };
                let at = (left + f32::from(x - 1) * cell, top + f32::from(9 - y) * cell);
                p.add_key(pad, at, cell, &mut text);
            }
        }
        p.live = (dy / 2 * 2)..((dy + size + 60).min(h) / 2 * 2);
        p.threads = std::thread::available_parallelism().map_or(2, |n| (n.get() / 2).clamp(1, 6));
        if let Some((name, sub)) = title {
            let (x, y, wide, big) = match format {
                Format::Portrait => (60, 1450, 960.0, 58.0),
                Format::Square => (96, 944, 888.0, 40.0),
                Format::Wide => (80, 430, 640.0, 60.0),
            };
            let a = text.mask(name, FontId::new(big, semibold()), wide);
            p.stamp(&a, x, y, [238.0, 239.0, 242.0]);
            let b = text.mask(sub, FontId::proportional(big * 0.58), wide);
            p.stamp(&b, x, y + a.h as i32 + 6, [150.0, 152.0, 160.0]);
        }
        p
    }

    fn stamp(&mut self, m: &TextMask, x: i32, y: i32, color: [f32; 3]) {
        for my in 0..m.h as i32 {
            for mx in 0..m.w as i32 {
                let (px, py) = (x + mx, y + my);
                if px >= 0 && py >= 0 && (px as usize) < self.w && (py as usize) < self.h {
                    let q = &mut self.base[py as usize * self.w + px as usize];
                    *q = mix(*q, color, m.at(mx, my));
                }
            }
        }
    }

    fn add_key(&mut self, pad: Pad, at: (f32, f32), cell: f32, text: &mut Letters) {
        let grid = pad.is_grid();
        let logo = pad.x == 9 && pad.y == 9;
        let gap = (cell * 0.06).round() + if grid { 0.0 } else { (cell * 0.05).round() };
        let r = [at.0 + gap, at.1 + gap, at.0 + cell - gap, at.1 + cell - gap];
        let round = cell * if grid { 0.14 } else { 0.12 };
        let mid = ((r[0] + r[2]) / 2.0, (r[1] + r[3]) / 2.0);
        // De vier middelste pads: een schuin hoekje naar het midden.
        let notch: Option<Vec<(f32, f32)>> = pad.grid_pos().filter(|(c, w)| (3..=4).contains(c) && (3..=4).contains(w)).map(|(c, row)| {
            let s = cell * 0.2;
            let (cx, sx) = if c == 3 { (r[2], -1.0) } else { (r[0], 1.0) };
            let (cy, sy) = if row == 3 { (r[3], -1.0) } else { (r[1], 1.0) };
            vec![(cx - sx * 1.5, cy - sy * 1.5), (cx + sx * s, cy - sy * 1.5), (cx - sx * 1.5, cy + sy * s)]
        });
        // Opdruk van de randknoppen.
        let mut shapes: Vec<Vec<(f32, f32)>> = Vec::new();
        let mut label: Option<(TextMask, i32, i32)> = None;
        let mut print = |t: &str, size: f32| {
            let m = text.mask(t, FontId::proportional(size), f32::INFINITY);
            let (x, y) = ((mid.0 - (m.w as f32 - 4.0) / 2.0).round() as i32, (mid.1 - (m.h as f32 - 4.0) / 2.0).round() as i32);
            label = Some((m, x, y));
        };
        match (pad.top_index(), pad.right_index()) {
            _ if logo => {
                let side = r[2] - r[0];
                let (l, t, rr, b) = (r[0] + side * 0.26, r[1] + side * 0.26, r[2] - side * 0.26, r[3] - side * 0.26);
                let k = side * 0.12;
                shapes.push(vec![(l, b), (l, t + k), (l + k, t), (l + k, b)]);
                shapes.push(vec![(rr - k, t), (rr, t), (rr, b - k), (rr - k, b)]);
                shapes.push(vec![(l, t + k), (l + k, t), (rr, b - k), (rr - k, b)]);
            }
            (Some(i @ 0..=3), _) => {
                let d = [(0.0, -1.0), (0.0, 1.0), (-1.0, 0.0), (1.0, 0.0)][i as usize];
                let (s, n) = (cell * 0.11, (-d.1, d.0));
                shapes.push(vec![
                    (mid.0 + d.0 * s, mid.1 + d.1 * s),
                    (mid.0 - d.0 * s * 0.8 + n.0 * s, mid.1 - d.1 * s * 0.8 + n.1 * s),
                    (mid.0 - d.0 * s * 0.8 - n.0 * s, mid.1 - d.1 * s * 0.8 - n.1 * s),
                ]);
            }
            (Some(i), _) => print(["Session", "Drums", "Keys", "User"][(i as usize - 4).min(3)], cell * 0.16),
            (_, Some(7)) => print("Stop\nSolo\nMute", cell * 0.13),
            (_, Some(_)) => {
                let (s, t) = (cell * 0.09, cell * 0.02);
                shapes.push(vec![
                    (mid.0 - s * 0.55 - t, mid.1 - s + t),
                    (mid.0 - s * 0.55 + t, mid.1 - s - t),
                    (mid.0 + s * 0.55 + t * 1.4, mid.1),
                    (mid.0 - s * 0.55 + t, mid.1 + s + t),
                    (mid.0 - s * 0.55 - t, mid.1 + s - t),
                    (mid.0 + s * 0.55 - t * 1.4, mid.1),
                ]);
            }
            _ => {}
        }

        let reach = cell * 0.85;
        let (x0, y0) = ((r[0] - reach).floor().max(0.0) as i32, (r[1] - reach).floor().max(0.0) as i32);
        let (x1, y1) = ((r[2] + reach).ceil().min(self.w as f32) as i32, (r[3] + reach).ceil().min(self.h as f32) as i32);
        let (w, h) = ((x1 - x0) as usize, (y1 - y0) as usize);
        let grown = |e: f32| [r[0] - e, r[1] - e, r[2] + e, r[3] + e];
        let mut px = Vec::with_capacity(w * h);
        for y in y0..y1 {
            for x in x0..x1 {
                let (fx, fy) = (x as f32 + 0.5, y as f32 + 0.5);
                let d = sdf(fx, fy, r, round);
                let cut = notch.as_ref().map_or(1.0, |n| 1.0 - poly_cover(n, fx, fy));
                let fill = cover(d) * cut;
                let glow = 0.30 * soft(sdf(fx, fy, grown(cell * 0.16), cell * 0.2), cell * 0.5) + 0.10 * soft(sdf(fx, fy, grown(cell * 0.30), cell * 0.2), cell);
                let q = &mut self.base[y as usize * self.w + x as usize];
                let key = if grid {
                    *q = mix(*q, PAD, fill);
                    let core = 0.20 * soft(sdf(fx, fy, grown(-cell * 0.17), cell * 0.1), cell * 0.2);
                    [fill, fill + glow + core * 0.65, core * 0.35]
                } else {
                    let ink = shapes.iter().map(|s| poly_cover(s, fx, fy)).fold(0.0, f32::max).max(label.as_ref().map_or(0.0, |(m, lx, ly)| m.at(x - lx, y - ly)));
                    let rim = cover((d + 0.9).abs() - 0.9);
                    *q = mix(mix(mix(*q, EDGE, fill), RIM, rim * if logo { 0.0 } else { 0.8 }), INK, ink);
                    if logo {
                        // Brandt het logo, dan licht het vlak op en blijft het teken donker.
                        [fill, fill * (1.0 - ink) + glow, 0.0]
                    } else {
                        let edge = 0.16 * soft(d.abs(), cell * 0.16) * cover(d);
                        [rim.max(ink), (rim.max(ink) + fill * 0.16 + edge).min(1.0) + glow, ink * 0.2]
                    }
                };
                px.push(key);
            }
        }
        self.keys.push(Key { pad: pad.index(), x: x0, y: y0, w, h, px });
    }

    /// Eén beeld als plaatje, `k` keer zo klein (voor het voorbeeld).
    pub fn picture(&mut self, frame: &Frame, k: usize) -> egui::ColorImage {
        let (w, h) = (self.w, self.h);
        let data = self.paint(frame);
        let (luma, chroma) = data.split_at(w * h);
        let (sw, sh) = (w / k, h / k);
        let mut px = Vec::with_capacity(sw * sh);
        for y in 0..sh {
            for x in 0..sw {
                let sum: u32 = (0..k * k).map(|i| u32::from(luma[(y * k + i / k) * w + x * k + i % k])).sum();
                let l = (sum as f32 / (k * k) as f32 - 16.0) * 1.1644;
                let c = y * k / 2 * w + x * k / 2 * 2;
                let (u, v) = (f32::from(chroma[c]) - 128.0, f32::from(chroma[c + 1]) - 128.0);
                px.push(Color32::from_rgb((l + 1.7927 * v) as u8, (l - 0.2132 * u - 0.5329 * v) as u8, (l + 2.1124 * u) as u8));
            }
        }
        egui::ColorImage::new([sw, sh], px)
    }

    /// Het beeldje in NV12. Is het gelijk aan het vorige, dan kost het niets.
    pub fn paint(&mut self, frame: &Frame) -> &[u8] {
        if self.last.as_ref() == Some(frame) {
            return &self.nv12;
        }
        let rows = if self.last.is_none() { 0..self.h } else { self.live.clone() };
        self.last = Some(frame.clone());
        let lit: Vec<(&Key, [f32; 3], f32)> = self
            .keys
            .iter()
            .filter_map(|k| {
                let c: Rgb = frame.0[k.pad];
                let led = led_vivid(c);
                let v = [f32::from(led.r()), f32::from(led.g()), f32::from(led.b())];
                let max = v[0].max(v[1]).max(v[2]);
                (max > 0.0).then_some((k, v, max))
            })
            .collect();
        let (w, base) = (self.w, &self.base);
        let (luma, chroma) = self.nv12.split_at_mut(self.w * self.h);
        let luma = &mut luma[rows.start * w..rows.end * w];
        let chroma = &mut chroma[rows.start / 2 * w..rows.end / 2 * w];
        let band = (rows.len() / 2).div_ceil(self.threads).max(1) * 2;
        std::thread::scope(|s| {
            for (i, (ys, uvs)) in luma.chunks_mut(band * w).zip(chroma.chunks_mut(band / 2 * w)).enumerate() {
                let lit = &lit;
                let from = rows.start + i * band;
                s.spawn(move || paint_band(base, w, from, lit, ys, uvs));
            }
        });
        &self.nv12
    }
}

fn paint_band(base: &[[f32; 3]], w: usize, from: usize, lit: &[(&Key, [f32; 3], f32)], ys: &mut [u8], uvs: &mut [u8]) {
    // Kleine vaste ruis tegen strepen in de donkere gloed.
    const DITHER: [[f32; 4]; 4] = [[0.0, 0.5, 0.125, 0.625], [0.75, 0.25, 0.875, 0.375], [0.19, 0.69, 0.06, 0.56], [0.94, 0.44, 0.81, 0.31]];
    let n = ys.len() / w;
    let mut two = vec![[0.0f32; 3]; w * 2];
    for k in (0..n).step_by(2) {
        for row in 0..2 {
            let y = from + k + row;
            let line = &mut two[row * w..(row + 1) * w];
            line.copy_from_slice(&base[y * w..(y + 1) * w]);
            for (key, c, max) in lit {
                let ky = y as i32 - key.y;
                if ky < 0 || ky as usize >= key.h {
                    continue;
                }
                let src = &key.px[ky as usize * key.w..(ky as usize + 1) * key.w];
                let dim = max / 255.0;
                for (q, m) in line[key.x as usize..key.x as usize + key.w].iter_mut().zip(src) {
                    let (keep, white) = (1.0 - m[0] * dim, m[2] * max);
                    for i in 0..3 {
                        q[i] = q[i] * keep + c[i] * m[1] + white;
                    }
                }
            }
            let out = &mut ys[(k + row) * w..(k + row + 1) * w];
            for (x, (o, q)) in out.iter_mut().zip(line.iter_mut()).enumerate() {
                for v in q.iter_mut() {
                    *v = v.min(255.0);
                }
                *o = (16.0 + 0.1826 * q[0] + 0.6142 * q[1] + 0.0620 * q[2] + DITHER[y % 4][x % 4]) as u8;
            }
        }
        let out = &mut uvs[k / 2 * w..(k / 2 + 1) * w];
        for x in (0..w).step_by(2) {
            let s = [two[x], two[x + 1], two[w + x], two[w + x + 1]];
            let [r, g, b]: [f32; 3] = std::array::from_fn(|i| (s[0][i] + s[1][i] + s[2][i] + s[3][i]) / 4.0);
            out[x] = (128.5 - 0.1006 * r - 0.3386 * g + 0.4392 * b) as u8;
            out[x + 1] = (128.5 + 0.4392 * r - 0.3989 * g - 0.0403 * b) as u8;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn painter(format: Format, title: bool) -> Painter {
        let mut defs = egui::FontDefinitions::default();
        let list = defs.families[&egui::FontFamily::Proportional].clone();
        defs.families.insert(semibold(), list);
        Painter::new(format, title.then_some(("Een liedje met een lange titel", "Artiest")), defs)
    }

    #[test]
    fn dark_is_dark_and_a_lit_pad_shines_in_its_own_spot() {
        for format in Format::ALL {
            let mut p = painter(format, true);
            let (w, h) = format.size();
            let dark = p.paint(&Frame::default()).to_vec();
            assert_eq!(dark.len(), w * h * 3 / 2);
            let mut f = Frame::default();
            f.set(Pad::grid(0, 0), Rgb::new(255, 0, 0));
            let lit = p.paint(&f).to_vec();
            let changed: Vec<usize> = (0..w * h).filter(|i| lit[*i] > dark[*i] + 20).collect();
            assert!(changed.len() > 4000, "{format:?}: {}", changed.len());
            // Alleen rond die ene pad.
            let (xs, ys) = (changed.iter().map(|i| i % w), changed.iter().map(|i| i / w));
            assert!(xs.clone().max().unwrap() - xs.min().unwrap() < 200);
            assert!(ys.clone().max().unwrap() - ys.min().unwrap() < 200);
            // Weer uit: precies het beeld van eerst.
            assert!(p.paint(&Frame::default()) == dark);
        }
    }

    #[test]
    fn the_title_is_visible() {
        let (mut a, mut b) = (painter(Format::Portrait, true), painter(Format::Portrait, false));
        let bright = |v: &[u8]| v[1080 * 1440..1080 * 1700].iter().filter(|x| **x > 150).count();
        assert!(bright(a.paint(&Frame::default())) > 2000);
        assert_eq!(bright(b.paint(&Frame::default())), 0);
    }
}
