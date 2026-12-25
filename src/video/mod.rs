//! Een optreden als video: de Launchpad met zijn lichten, en het geluid erbij.
//!
//! Er zijn twee soorten. Een *opname* is wat je zelf speelde (de beeldjes en het geluid zijn tijdens
//! het spelen onthouden). Een *cover* speelt de computer foutloos voor, veel sneller dan echt.

pub mod encode;
pub mod paint;

use crate::audio::SongBuffer;
use crate::audio::resample::resample_stereo;
use crate::device::{Frame, PadEvent};
use crate::game::Game;
use crate::game::loader::LoadedSong;
use eframe::egui::FontDefinitions;
use encode::{Encoder, FPS, RATE};
use paint::{Format, Painter};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

/// Wat je zelf speelde.
#[derive(Default)]
pub struct Take {
    /// Elk beeld met het moment waarop het verscheen (s).
    pub frames: Vec<(f64, Frame)>,
    pub secs: f64,
    /// Stereo, door elkaar (links, rechts).
    pub sound: Vec<i16>,
    pub rate: u32,
}

impl Take {
    /// Stilte zonder licht aan het begin en eind eraf. `false` = er is niets gespeeld.
    pub fn trim(&mut self) -> bool {
        let rate = f64::from(self.rate.max(1));
        let dark = |f: &Frame| f.0.iter().all(|c| c.is_off());
        let loud = |v: &i16| v.unsigned_abs() > 60;
        let heard = self.sound.iter().position(loud).map(|i| (i / 2) as f64 / rate);
        let seen = self.frames.iter().find(|f| !dark(&f.1)).map(|f| f.0);
        let Some(first) = heard.into_iter().chain(seen).reduce(f64::min) else { return false };
        let quiet = self.sound.iter().rposition(loud).map_or(0.0, |i| (i / 2) as f64 / rate);
        let unlit = match self.frames.iter().rposition(|f| !dark(&f.1)) {
            Some(i) => self.frames.get(i + 1).map_or(self.secs, |f| f.0),
            None => 0.0,
        };
        let from = (first - 0.4).max(0.0);
        let to = (quiet.max(unlit) + 1.0).min(self.secs).max(from + 0.5);
        let at = |t: f64| ((t * rate) as usize * 2).min(self.sound.len());
        self.sound = self.sound[at(from)..at(to)].to_vec();
        let before = self.frames.iter().rposition(|f| f.0 <= from).unwrap_or(0);
        self.frames.drain(..before);
        for f in &mut self.frames {
            f.0 = (f.0 - from).max(0.0);
        }
        self.secs = to - from;
        true
    }
}

/// Een paar seconden van een cover, voor het voorbeeld.
pub fn glimpse(song: &LoadedSong, from: f64) -> Vec<Frame> {
    watch(song, from, 8.0, 30.0)
}

/// Alle beeldjes van een stuk van een cover, foutloos gespeeld.
pub fn watch(song: &LoadedSong, from: f64, secs: f64, fps: f64) -> Vec<Frame> {
    let mut p = Performed::new(song.clone(), from);
    (0..(secs * fps) as u32).map(|k| p.at(f64::from(k) / fps)).collect()
}

pub enum What {
    Take(Arc<Take>),
    /// Een cover, van en tot (s).
    Cover(Box<LoadedSong>, f64, f64),
}

pub struct Wish {
    pub what: What,
    pub format: Format,
    /// Titel en de regel eronder.
    pub title: Option<(String, String)>,
    pub fonts: FontDefinitions,
    pub path: PathBuf,
}

/// Een video die op de achtergrond gemaakt wordt.
pub struct Job {
    pub path: PathBuf,
    progress: Arc<AtomicU32>,
    cancel: Arc<AtomicBool>,
    done: crossbeam_channel::Receiver<anyhow::Result<()>>,
}

impl Job {
    pub fn start(wish: Wish, wake: impl Fn() + Send + 'static) -> Self {
        let (progress, cancel) = (Arc::new(AtomicU32::new(0)), Arc::new(AtomicBool::new(false)));
        let (tx, done) = crossbeam_channel::bounded(1);
        let path = wish.path.clone();
        let (p, c) = (progress.clone(), cancel.clone());
        std::thread::spawn(move || {
            let part = wish.path.with_extension("bezig.mp4");
            let mut last = 0;
            let mut tell = |f: f32| {
                p.store(f.to_bits(), Ordering::Relaxed);
                let k = (f * 100.0) as i32;
                if k != last {
                    last = k;
                    wake();
                }
                !c.load(Ordering::Relaxed)
            };
            let r = make(&wish, &part, &mut tell).and_then(|_| Ok(std::fs::rename(&part, &wish.path)?));
            if r.is_err() {
                let _ = std::fs::remove_file(&part);
            }
            let _ = tx.send(r);
            wake();
        });
        Self { path, progress, cancel, done }
    }

    pub fn progress(&self) -> f32 {
        f32::from_bits(self.progress.load(Ordering::Relaxed))
    }

    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::Relaxed);
    }

    pub fn cancelled(&self) -> bool {
        self.cancel.load(Ordering::Relaxed)
    }

    pub fn poll(&self) -> Option<anyhow::Result<()>> {
        match self.done.try_recv() {
            Ok(r) => Some(r),
            Err(crossbeam_channel::TryRecvError::Empty) => None,
            Err(_) => Some(Err(anyhow::anyhow!(t!("het maken van de video stopte onverwacht", "making the video stopped unexpectedly")))),
        }
    }
}

/// Waar de beeldjes vandaan komen.
trait Picture {
    fn at(&mut self, t: f64) -> Frame;
}

struct Recorded {
    take: Arc<Take>,
    k: usize,
}

impl Picture for Recorded {
    fn at(&mut self, t: f64) -> Frame {
        while self.take.frames.get(self.k + 1).is_some_and(|f| f.0 <= t) {
            self.k += 1;
        }
        self.take.frames.get(self.k).filter(|f| f.0 <= t).map(|f| f.1.clone()).unwrap_or_default()
    }
}

/// De cover zoals hij op het Podium klinkt en eruitziet als je elke pad precies op tijd drukt.
struct Performed {
    game: Game,
    from: f64,
    next: usize,
    held: Vec<crate::device::Pad>,
    level: f32,
}

impl Performed {
    fn new(song: LoadedSong, from: f64) -> Self {
        // Ook een stukje waar het begin van het gekozen deel middenin valt.
        let next = (0..song.map.slices.len()).find(|&i| song.map.span(i).0 >= from - 0.02).unwrap_or(song.map.slices.len());
        let mut game = Game::new(None);
        game.set_song(song);
        game.set_stage(true);
        game.autoplay = true;
        game.cursor = next;
        Self { game, from, next, held: Vec::new(), level: 0.0 }
    }
}

impl Picture for Performed {
    fn at(&mut self, t: f64) -> Frame {
        let song_t = self.from + t;
        let mut press = Vec::new();
        if let Some(song) = &self.game.song {
            while let Some(s) = song.map.slices.get(self.next).filter(|_| song.map.span(self.next).0 <= song_t) {
                for g in s.groups() {
                    if let Some(g) = song.map.groups.get(g).filter(|g| g.placed()) {
                        press.push((g.page, g.pad));
                    }
                }
                self.next += 1;
            }
            let e = &song.analysis.energy;
            let want = e.get((song_t * f64::from(crate::analysis::ENV_RATE)) as usize).copied().unwrap_or(0.0);
            self.level += (want - self.level) * 0.4;
        }
        if !press.is_empty() {
            for pad in std::mem::take(&mut self.held) {
                self.game.handle(PadEvent { pad, pressed: false, velocity: 0 }, t);
            }
        }
        for (page, pad) in press {
            self.game.page = page;
            self.game.handle(PadEvent { pad, pressed: true, velocity: 110 }, t);
            self.held.push(pad);
        }
        // Een vastgehouden pad zou het liedje zelf door laten spelen; hier bepaalt de tijd dat.
        self.game.let_go();
        self.game.update(t);
        self.game.render(t, self.level).0
    }
}

fn make(wish: &Wish, path: &Path, tell: &mut dyn FnMut(f32) -> bool) -> anyhow::Result<()> {
    let fade = |v: &mut [i16]| {
        // Aan het eind zacht weg in plaats van een harde knip.
        let n = (RATE as usize * 2 / 2).min(v.len());
        let len = v.len();
        for (i, s) in v[len - n..].iter_mut().enumerate() {
            *s = (f32::from(*s) * (1.0 - i as f32 / n as f32)) as i16;
        }
    };
    let (mut picture, sound, secs): (Box<dyn Picture>, Vec<i16>, f64) = match &wish.what {
        What::Take(t) => {
            let mut s = if t.rate == RATE { t.sound.clone() } else { pcm(&resample_stereo(&t.sound.iter().map(|v| f32::from(*v) / 32768.0).collect::<Vec<_>>(), t.rate, RATE)) };
            fade(&mut s);
            (Box::new(Recorded { take: t.clone(), k: 0 }), s, t.secs)
        }
        What::Cover(song, from, to) => {
            let shown = Performed::new((**song).clone(), *from);
            // Speel je de drums zelf, dan hoor je die ook in de video.
            let mut s = match shown.game.cover_sound(*from, *to) {
                Some(x) => pcm(&if song.rate == RATE { x } else { resample_stereo(&x, song.rate, RATE) }),
                None => cut(&song.buffer, song.rate, *from, *to),
            };
            if *to < song.analysis.duration - 0.5 {
                fade(&mut s);
            }
            (Box::new(shown), s, (to - from).max(0.0))
        }
    };
    anyhow::ensure!(secs > 0.2, "{}", t!("er is nog niets om te bewaren", "there is nothing to save yet"));
    let title = wish.title.as_ref().map(|(a, b)| (a.as_str(), b.as_str()));
    let mut painter = Painter::new(wish.format, title, wish.fonts.clone());
    let mut out = Encoder::new(path, painter.w, painter.h)?;
    let total = (secs * f64::from(FPS)).ceil() as u64;
    let step = (RATE / FPS) as usize * 2;
    for k in 0..total {
        let f = picture.at(k as f64 / f64::from(FPS));
        out.frame(painter.paint(&f))?;
        let a = (k as usize * step).min(sound.len());
        let b = (a + step).min(sound.len());
        if b - a == step {
            out.sound(&sound[a..b])?;
        } else {
            // Het geluid is korter dan het beeld: stilte tot het eind.
            let mut rest = sound[a..b].to_vec();
            rest.resize(step, 0);
            out.sound(&rest)?;
        }
        if k % 15 == 0 && !tell(k as f32 / total as f32) {
            anyhow::bail!("gestopt");
        }
    }
    out.finish()
}

fn pcm(x: &[f32]) -> Vec<i16> {
    x.iter().map(|v| (v.clamp(-1.0, 1.0) * 32767.0) as i16).collect()
}

fn cut(buf: &SongBuffer, rate: u32, from: f64, to: f64) -> Vec<i16> {
    let at = |t: f64| ((t.max(0.0) * f64::from(rate)) as usize * 2).min(buf.len());
    let part = &buf[at(from)..at(to).max(at(from))];
    if rate == RATE { pcm(part) } else { pcm(&resample_stereo(part, rate, RATE)) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::device::{Pad, Rgb};

    fn fonts() -> FontDefinitions {
        let mut defs = FontDefinitions::default();
        let list = defs.families[&eframe::egui::FontFamily::Proportional].clone();
        defs.families.insert(crate::ui::theme::semibold(), list);
        defs
    }

    #[test]
    fn a_take_becomes_a_playable_file() {
        let mut on = Frame::default();
        on.set(Pad::grid(3, 3), Rgb::new(0, 200, 255));
        let sound = (0..48_000).flat_map(|i| [((i as f32 * 0.05).sin() * 8000.0) as i16; 2]).collect();
        let take = Take { frames: vec![(0.0, Frame::default()), (0.4, on)], secs: 1.0, sound, rate: 48_000 };
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("optreden.mp4");
        let wish = Wish { what: What::Take(Arc::new(take)), format: Format::Square, title: None, fonts: fonts(), path: path.clone() };
        make(&wish, &path, &mut |_| true).unwrap();
        let data = std::fs::read(&path).unwrap();
        assert!(data.len() > 10_000);
        assert_eq!(&data[4..8], b"ftyp");
        // Waar het eerste beeldje volgens de inhoudsopgave staat, moet ook echt een beeldje staan.
        let find = |tag: &[u8]| data.windows(4).position(|w| w == tag).unwrap();
        let num = |at: usize| u32::from_be_bytes(data[at..at + 4].try_into().unwrap()) as usize;
        let (first, size) = (num(find(b"stco") + 12), num(find(b"stsz") + 16));
        let mut at = first;
        while at < first + size {
            at += 4 + num(at);
        }
        assert_eq!(at, first + size);
        assert!(data.windows(4).any(|w| w == b"avc1") && data.windows(4).any(|w| w == b"mp4a"));
    }

    #[test]
    fn silence_around_a_take_is_cut_away() {
        let mut on = Frame::default();
        on.set(Pad::grid(0, 0), Rgb::WHITE);
        let mut sound = vec![0i16; 2 * 1000 * 20];
        sound[2 * 1000 * 5..2 * 1000 * 9].fill(5000);
        let mut t = Take { frames: vec![(0.0, Frame::default()), (5.0, on), (7.0, Frame::default())], secs: 20.0, sound, rate: 1000 };
        assert!(t.trim());
        assert!((t.secs - 5.4).abs() < 0.01, "{}", t.secs);
        assert!((t.frames[1].0 - 0.4).abs() < 0.01);
        assert_eq!(t.sound.iter().position(|v| *v != 0), Some(2 * 400));
        assert!(!Take { frames: vec![(0.0, Frame::default())], secs: 3.0, sound: vec![0; 6000], rate: 1000 }.trim());
    }

    #[test]
    fn a_stopped_video_leaves_nothing_behind() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("weg.mp4");
        let take = Take { frames: vec![(0.0, Frame::default())], secs: 60.0, sound: Vec::new(), rate: 48_000 };
        let job = Job::start(Wish { what: What::Take(Arc::new(take)), format: Format::Square, title: None, fonts: fonts(), path }, || {});
        job.cancel();
        let r = loop {
            if let Some(r) = job.poll() {
                break r;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        };
        assert!(r.is_err());
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
    }

    #[test]
    fn the_computer_plays_every_pad_of_a_cover() {
        let song = crate::game::synthetic_song(120.0, 16, 22050, crate::song::Difficulty::Normal);
        let slices: Vec<(f64, Pad)> = song.map.slices.iter().map(|s| (s.start, song.map.groups[s.group].pad)).collect();
        let mut p = Performed::new(song, 0.0);
        let mut k = 0;
        for i in 0..32 * 60 {
            let t = i as f64 / 60.0;
            let f = p.at(t);
            while k < slices.len() && slices[k].0 <= t {
                assert_eq!(p.game.last_slice.map(|x| x.0), Some(k), "stukje {k}");
                assert!(!f.0.iter().all(|c| c.is_off()), "geen licht bij stukje {k}");
                k += 1;
            }
        }
        assert!(k > 8);
    }

    /// Handmatig: `PADPLAY_VIDEO_OUT=map cargo test video_samples -- --ignored` maakt voorbeelden.
    #[test]
    #[ignore]
    fn video_samples() {
        let Ok(dir) = std::env::var("PADPLAY_VIDEO_OUT") else { return };
        let mut song = crate::game::synthetic_song(120.0, 16, 48_000, crate::song::Difficulty::Normal);
        crate::lights::autoshow::make(&mut song.map, &song.analysis, crate::lights::autoshow::Plan { mood: crate::lights::autoshow::Mood::Party, scheme: 1, ..Default::default() });
        for format in Format::ALL {
            let path = Path::new(&dir).join(format!("{}.mp4", format.name()));
            let title = Some(("Voorbeeldliedje met licht".to_string(), "Een artiest".to_string()));
            let wish = Wish { what: What::Cover(Box::new(song.clone()), 0.0, 10.0), format, title, fonts: fonts(), path: path.clone() };
            let t = std::time::Instant::now();
            make(&wish, &path, &mut |_| true).unwrap();
            println!("{format:?}: {:.1}x echt tempo", 10.0 / t.elapsed().as_secs_f64());
        }
    }
}
