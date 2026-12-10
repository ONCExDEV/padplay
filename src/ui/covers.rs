//! Hoesjes van liedjes: op de achtergrond uit de tags gelezen, verkleind en als textuur bewaard.
//! Alleen wat op het scherm staat wordt opgevraagd, zodat 2000+ liedjes geen probleem zijn.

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
    tx: Sender<PathBuf>,
    rx: Receiver<(PathBuf, Option<egui::ColorImage>)>,
    art: ArtMap,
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
                    let img = read_cover(&p, extra.as_deref());
                    if done.send((p, img)).is_err() {
                        break;
                    }
                    ctx.request_repaint();
                }
            });
        }
        Self { textures: HashMap::new(), pending: HashSet::new(), order: Vec::new(), tx, rx, art }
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

    fn poll(&mut self, ctx: &egui::Context) {
        while let Ok((p, img)) = self.rx.try_recv() {
            self.pending.remove(&p);
            let tex = img.map(|i| ctx.load_texture(format!("cover:{}", p.display()), i, egui::TextureOptions::LINEAR));
            self.textures.insert(p.clone(), tex);
            self.order.push(p);
            if self.order.len() > MAX_TEXTURES {
                let old = self.order.remove(0);
                self.textures.remove(&old);
            }
        }
    }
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
