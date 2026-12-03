//! Hoesjes van liedjes: op de achtergrond uit de tags gelezen, verkleind en als textuur bewaard.
//! Alleen wat op het scherm staat wordt opgevraagd, zodat 2000+ liedjes geen probleem zijn.

use crossbeam_channel::{Receiver, Sender, unbounded};
use eframe::egui;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

const SIZE: u32 = 128;
const MAX_TEXTURES: usize = 600;

pub struct Covers {
    textures: HashMap<PathBuf, Option<egui::TextureHandle>>,
    pending: HashSet<PathBuf>,
    order: Vec<PathBuf>,
    tx: Sender<PathBuf>,
    rx: Receiver<(PathBuf, Option<egui::ColorImage>)>,
}

impl Covers {
    pub fn new(ctx: egui::Context) -> Self {
        let (tx, jobs) = unbounded::<PathBuf>();
        let (done, rx) = unbounded();
        for _ in 0..2 {
            let (jobs, done, ctx) = (jobs.clone(), done.clone(), ctx.clone());
            std::thread::spawn(move || {
                while let Ok(p) = jobs.recv() {
                    let img = read_cover(&p);
                    if done.send((p, img)).is_err() {
                        break;
                    }
                    ctx.request_repaint();
                }
            });
        }
        Self { textures: HashMap::new(), pending: HashSet::new(), order: Vec::new(), tx, rx }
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

/// Eerste afbeelding uit de tags (of cover.jpg / folder.jpg in dezelfde map), vierkant verkleind.
pub fn read_cover(path: &Path) -> Option<egui::ColorImage> {
    let bytes = tag_picture(path).or_else(|| folder_picture(path))?;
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
