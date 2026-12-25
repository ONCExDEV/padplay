//! Hoesjes van liedjes: op de achtergrond uit de tags gelezen, verkleind en als textuur bewaard.
//! Alleen wat op het scherm staat wordt opgevraagd, zodat 2000+ liedjes geen probleem zijn.

use crate::device::Rgb;
use crossbeam_channel::{Receiver, Sender, unbounded};
use eframe::egui;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, RwLock};

/// Hoesjes zijn scherp tot ongeveer deze grootte in het raster.
const SIZE: u32 = 224;
const MAX_TEXTURES: usize = 400;

/// Liedje → los hoesje (bijv. uit een naamdatabase naast de map).
type ArtMap = Arc<RwLock<HashMap<PathBuf, PathBuf>>>;

pub struct Covers {
    textures: HashMap<PathBuf, Option<egui::TextureHandle>>,
    pending: HashSet<PathBuf>,
    order: Vec<PathBuf>,
    /// Kleur die bij het hoesje past (voor de muziekbalken op de Launchpad).
    tints: HashMap<PathBuf, Rgb>,
    tx: Sender<PathBuf>,
    rx: Receiver<(PathBuf, Option<Picture>)>,
    art: ArtMap,
    /// Wazige kleurvlakken, als plaatje en (alleen voor het laatst gevraagde) als textuur.
    soft: HashMap<PathBuf, egui::ColorImage>,
    soft_tex: Option<(PathBuf, egui::TextureHandle)>,
}

/// Het hoesje, en een heel wazige versie ervan voor als achtergrond.
struct Picture {
    cover: egui::ColorImage,
    soft: egui::ColorImage,
}

impl Covers {
    pub fn new(ctx: egui::Context) -> Self {
        let (tx, jobs) = unbounded::<PathBuf>();
        let (done, rx) = unbounded();
        let art: ArtMap = Arc::default();
        for _ in 0..2 {
            let (jobs, done, ctx, art) = (jobs.clone(), done.clone(), ctx.clone(), art.clone());
            std::thread::spawn(move || {
                while let Ok(p) = jobs.recv() {
                    let extra = art.read().ok().and_then(|m| m.get(&p).cloned());
                    let img = read_cover(&p, extra.as_deref()).map(|cover| Picture { soft: soften(&cover), cover });
                    if done.send((p, img)).is_err() {
                        break;
                    }
                    ctx.request_repaint();
                }
            });
        }
        Self { textures: HashMap::new(), pending: HashSet::new(), order: Vec::new(), tints: HashMap::new(), tx, rx, art, soft: HashMap::new(), soft_tex: None }
    }

    /// Losse hoesjes bijwerken; liedjes zonder hoesje worden opnieuw geprobeerd.
    pub fn set_art(&mut self, art: HashMap<PathBuf, PathBuf>) {
        let changed = self.art.read().map(|m| *m != art).unwrap_or(true);
        if !changed {
            return;
        }
        if let Ok(mut m) = self.art.write() {
            *m = art;
        }
        self.textures.retain(|_, t| t.is_some());
    }

    /// Het hoesje als het er al is; vraagt het anders op.
    pub fn get(&mut self, ctx: &egui::Context, path: &Path) -> Option<egui::TextureHandle> {
        self.poll(ctx);
        if let Some(t) = self.textures.get(path) {
            return t.clone();
        }
        if self.pending.insert(path.to_path_buf()) {
            let _ = self.tx.send(path.to_path_buf());
        }
        None
    }

    /// Felste kleur van het hoesje, als dat al ingelezen is.
    pub fn tint(&self, path: &Path) -> Option<Rgb> {
        self.tints.get(path).copied()
    }

    /// Een wazig vlak in de kleuren van het hoesje, als dat al ingelezen is.
    pub fn backdrop(&mut self, ctx: &egui::Context, path: &Path) -> Option<egui::TextureHandle> {
        if self.soft_tex.as_ref().is_none_or(|t| t.0 != path) {
            let img = self.soft.get(path)?.clone();
            self.soft_tex = Some((path.to_path_buf(), ctx.load_texture("backdrop", img, egui::TextureOptions::LINEAR)));
        }
        self.soft_tex.as_ref().map(|t| t.1.clone())
    }

    fn poll(&mut self, ctx: &egui::Context) {
        while let Ok((p, img)) = self.rx.try_recv() {
            self.pending.remove(&p);
            let img = img.map(|i| {
                self.tints.insert(p.clone(), tint(&i.cover));
                self.soft.insert(p.clone(), i.soft);
                i.cover
            });
            let tex = img.map(|i| ctx.load_texture(format!("cover:{}", p.display()), i, egui::TextureOptions::LINEAR));
            self.textures.insert(p.clone(), tex);
            self.order.push(p);
            if self.order.len() > MAX_TEXTURES {
                let old = self.order.remove(0);
                self.textures.remove(&old);
                self.soft.remove(&old);
            }
        }
    }
}

/// De kleur die een hoesje uitstraalt: kleurige pixels tellen zwaar, grijze nauwelijks. Een grijs
/// hoesje geeft wit.
fn tint(img: &egui::ColorImage) -> Rgb {
    // Twaalf tinten; de tint met het meeste gewicht wint, zodat rood en blauw niet samen paars worden.
    let mut bins = [[0.0f32; 4]; 12];
    for c in img.pixels().iter().step_by(7) {
        let h = egui::ecolor::Hsva::from(*c);
        let w = h.s * h.s * h.v;
        let b = &mut bins[((h.h * 12.0) as usize).min(11)];
        for (x, v) in b.iter_mut().zip([f32::from(c.r()), f32::from(c.g()), f32::from(c.b()), 1.0]) {
            *x += v * w;
        }
    }
    let total = (img.pixels().len() / 7).max(1) as f32;
    let Some(b) = bins.iter().max_by(|a, b| a[3].total_cmp(&b[3])).filter(|b| b[3] > total * 0.01) else { return Rgb::WHITE };
    let c = egui::Color32::from_rgb((b[0] / b[3]) as u8, (b[1] / b[3]) as u8, (b[2] / b[3]) as u8);
    let h = egui::ecolor::Hsva::from(c);
    Rgb::hsv(h.h, h.s.max(0.75), 1.0)
}

/// Terug naar een paar kleurvlakken en die vloeiend uitgerekt: dat oogt als een heel wazig hoesje.
fn soften(img: &egui::ColorImage) -> egui::ColorImage {
    let [w, h] = img.resolution();
    let Some(full) = image::RgbaImage::from_raw(w as u32, h as u32, img.as_raw().to_vec()) else { return img.clone() };
    let few = image::imageops::thumbnail(&full, 6, 6);
    let out = image::imageops::resize(&few, 48, 48, image::imageops::FilterType::Gaussian);
    egui::ColorImage::from_rgba_unmultiplied([48, 48], out.as_raw())
}

/// Eerste afbeelding uit de tags, anders het losse hoesje, anders cover.jpg / folder.jpg in dezelfde map.
pub fn read_cover(path: &Path, art: Option<&Path>) -> Option<egui::ColorImage> {
    let bytes = tag_picture(path).or_else(|| art.and_then(|a| std::fs::read(a).ok())).or_else(|| folder_picture(path))?;
    let img = image::load_from_memory(&bytes).ok()?;
    let (w, h) = (img.width(), img.height());
    let s = w.min(h);
    let sq = img.crop_imm((w - s) / 2, (h - s) / 2, s, s).resize_exact(SIZE, SIZE, image::imageops::FilterType::Triangle).to_rgba8();
    Some(egui::ColorImage::from_rgba_unmultiplied([SIZE as usize, SIZE as usize], sq.as_raw()))
}

fn tag_picture(path: &Path) -> Option<Vec<u8>> {
    use lofty::prelude::*;
    let tagged = lofty::probe::Probe::open(path).ok()?.read().ok()?;
    for tag in tagged.tags() {
        if let Some(p) = tag.pictures().first() {
            return Some(p.data().to_vec());
        }
    }
    None
}

fn folder_picture(path: &Path) -> Option<Vec<u8>> {
    let dir = path.parent()?;
    for name in ["cover.jpg", "cover.png", "folder.jpg", "folder.png", "front.jpg", "Cover.jpg", "Folder.jpg"] {
        if let Ok(b) = std::fs::read(dir.join(name)) {
            return Some(b);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_lights_take_the_color_of_the_cover() {
        let img = |c: egui::Color32| egui::ColorImage::filled([32, 32], c);
        let red = tint(&img(egui::Color32::from_rgb(180, 40, 30)));
        assert!(red.r > 200 && red.g < 90 && red.b < 90, "{red:?}");
        assert_eq!(tint(&img(egui::Color32::from_gray(120))), Rgb::WHITE);
        assert_eq!(tint(&img(egui::Color32::BLACK)), Rgb::WHITE);
        // De wazige achtergrond houdt dezelfde kleur.
        let soft = soften(&img(egui::Color32::from_rgb(180, 40, 30)));
        assert_eq!((soft.resolution(), soft.pixels()[0]), ([48, 48], egui::Color32::from_rgb(180, 40, 30)));
    }
}
