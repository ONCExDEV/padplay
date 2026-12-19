//! Video maken: je optreden op het Podium opnemen, of een cover foutloos laten voorspelen.

use super::App;
use super::theme::{self, icon};
use crate::audio::engine::TapEnd;
use crate::device::Frame;
use crate::game::loader::LoadedSong;
use crate::video::paint::Format;
use crate::video::{Job, Take, What, Wish};
use crossbeam_channel::{Receiver, RecvTimeoutError, bounded};
use eframe::egui::{self, Color32, CornerRadius, Rect, Sense, Vec2};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

/// Langer opnemen past niet goed in het geheugen (en in geen enkele app waar je het deelt).
const MAX_SECS: f64 = 15.0 * 60.0;

/// Hoeveel van een cover: naam en lengte in seconden.
const LENGTHS: [(&str, f64); 3] = [("Heel liedje", f64::INFINITY), ("1 minuut", 60.0), ("30 seconden", 30.0)];

/// Een opname die nu loopt.
struct Recording {
    start: f64,
    frames: Vec<(f64, Frame)>,
    stop: Arc<AtomicBool>,
    sound: Receiver<Vec<i16>>,
    rate: u32,
    name: (String, String),
}

/// Waar de video van gemaakt wordt.
enum Source {
    Loading(Receiver<Result<LoadedSong, String>>),
    Take(Arc<Take>),
    Cover(Box<LoadedSong>),
}

struct Dialog {
    source: Source,
    format: Format,
    titled: bool,
    title: String,
    sub: String,
    length: usize,
    /// Voorbeeld: waar het bij hoort, en het beeld.
    shown: Option<(String, egui::TextureHandle)>,
    asked: String,
    preview: Option<Receiver<(String, egui::ColorImage)>>,
    done: Option<PathBuf>,
}

#[derive(Default)]
pub(super) struct VideoState {
    rec: Option<Recording>,
    dialog: Option<Dialog>,
    job: Option<Job>,
    /// Het venster is dicht, de video wordt op de achtergrond afgemaakt.
    hidden: bool,
    /// Laatste opname die je weg klikte (voor "Ongedaan maken").
    dropped: Option<(Arc<Take>, (String, String))>,
}

impl VideoState {
    /// Staat het venster open?
    pub fn open(&self) -> bool {
        self.dialog.is_some() && !self.hidden
    }
}

/// Geluid uit de motor verzamelen tot er gestopt wordt.
fn collect(tap: TapEnd, stop: Arc<AtomicBool>) -> Receiver<Vec<i16>> {
    let (tx, rx) = bounded(1);
    std::thread::spawn(move || {
        let mut all: Vec<i16> = Vec::with_capacity(48_000 * 2 * 60);
        loop {
            match tap.full.recv_timeout(Duration::from_millis(150)) {
                Ok(block) => {
                    all.extend(block.iter().map(|v| (v.clamp(-1.0, 1.0) * 32767.0) as i16));
                    let _ = tap.empty.send(block);
                }
                Err(RecvTimeoutError::Timeout) if !stop.load(Ordering::Relaxed) => {}
                Err(_) => break,
            }
        }
        let _ = tx.send(all);
    });
    rx
}

/// Het kleurrijkste beeld, voor het voorbeeld (een witte flits zegt weinig).
fn liveliest<'a>(frames: impl Iterator<Item = &'a Frame>) -> Frame {
    let sum = |f: &Frame| f.0.iter().map(|c| 2 * u32::from(c.r.max(c.g).max(c.b) - c.r.min(c.g).min(c.b)) + u32::from(c.r.max(c.g).max(c.b)) / 4).sum::<u32>();
    frames.max_by_key(|f| sum(f)).cloned().unwrap_or_default()
}

/// Van en tot voor een stuk van `len` seconden: begint bij het hardste deel (het refrein). Speelt de
/// cover alleen een deel van het liedje, dan blijft het daarbinnen.
fn part(song: &LoadedSong, len: f64) -> (f64, f64) {
    let a = &song.analysis;
    let (first, last) = song.map.played_span(a.duration);
    if len >= last - first {
        return (first, last);
    }
    let parts = || a.sections.iter().filter_map(|s| Some((s.energy, *a.bars.get(s.start_bar)?))).filter(|(_, t)| (first..last).contains(t));
    let top = parts().map(|s| s.0).fold(0.0, f32::max);
    let start = parts().find(|s| s.0 >= top - 0.02).map_or(first, |s| s.1);
    let from = start.min(last - len).max(first);
    // Op het begin van een stukje beginnen, niet er middenin.
    let from = song.map.slices.iter().map(|s| s.start).filter(|s| *s <= from + 0.02).fold(first, f64::max);
    (from, from + len)
}

/// Bestand in de verkenner tonen.
fn reveal(path: &Path) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let _ = std::process::Command::new("explorer").raw_arg(format!("/select,\"{}\"", path.display())).spawn();
    }
    #[cfg(not(windows))]
    let _ = path;
}

impl App {
    /// De opnameknop op het Podium.
    pub(super) fn video_record(&mut self) {
        if self.video.rec.is_some() {
            self.video_stop();
            return;
        }
        if self.video.job.is_some() {
            self.toast_bad("Er wordt nog een video gemaakt. Wacht tot die klaar is");
            return;
        }
        // Onder de titel hoort de artiest, niet hoe je cover toevallig heet.
        let name = match &self.game.song {
            Some(s) if !self.stage_project() => (s.track.title.clone(), s.track.artist.clone()),
            _ => (self.stage_title().map(|t| t.0).unwrap_or_default(), String::new()),
        };
        let now = self.now();
        let Some(a) = &self.game.audio else {
            self.toast_bad("Er is geen geluid, dus opnemen kan nu niet");
            return;
        };
        let stop = Arc::new(AtomicBool::new(false));
        let sound = collect(a.tap(), stop.clone());
        self.video.rec = Some(Recording { start: now, frames: Vec::new(), stop, sound, rate: a.sample_rate, name });
    }

    /// Hoe lang de opname al loopt.
    pub(super) fn video_rec_time(&self) -> Option<f64> {
        self.video.rec.as_ref().map(|r| self.now() - r.start)
    }

    fn video_stop(&mut self) {
        let now = self.now();
        let Some(r) = self.video.rec.take() else { return };
        if let Some(a) = &self.game.audio {
            a.untap();
        }
        r.stop.store(true, Ordering::Relaxed);
        let sound = r.sound.recv_timeout(Duration::from_secs(2)).unwrap_or_default();
        let mut take = Take { frames: r.frames, secs: now - r.start, sound, rate: r.rate };
        if !take.trim() {
            self.toast_bad("Er is niets gespeeld, dus er is niets opgenomen");
            return;
        }
        self.video_open(Source::Take(Arc::new(take)), r.name);
    }

    fn video_open(&mut self, source: Source, (title, sub): (String, String)) {
        self.video.hidden = false;
        self.video.dialog =
            Some(Dialog { source, format: self.cfg.video_format.into(), titled: self.cfg.video_title, title, sub, length: 0, shown: None, asked: String::new(), preview: None, done: None });
    }

    /// Een weggeklikte opname weer openen.
    pub(super) fn video_restore(&mut self) {
        if let Some((take, name)) = self.video.dropped.take() {
            self.video_open(Source::Take(take), name);
        }
    }

    /// Een cover laten voorspelen en als video bewaren.
    pub(super) fn video_of_cover(&mut self, path: &Path, version: usize) {
        if self.video.job.is_some() {
            self.video.hidden = false;
            return;
        }
        let Some(track) = self.library.find(path).and_then(|i| self.library.tracks.get(i)).cloned() else {
            self.toast_bad("Dit liedje staat niet meer in de bibliotheek");
            return;
        };
        self.player_pause();
        let name = (track.title.clone(), track.artist.clone());
        let (tx, rx) = bounded(1);
        let (ctx, d, style) = (self.ctx.clone(), self.cfg.difficulty, self.cfg.layout_style);
        std::thread::spawn(move || {
            let r = crate::game::loader::load_cover(&track, crate::video::encode::RATE, d, style, version).map_err(|e| format!("{e:#}"));
            let _ = tx.send(r);
            ctx.request_repaint();
        });
        self.video_open(Source::Loading(rx), name);
    }

    /// Elke frame, nadat de lichten getekend zijn.
    pub(super) fn video_tick(&mut self, now: f64) {
        if self.video.rec.is_some() {
            let mut frame = if self.stage_project() { self.stage_project_frame() } else { self.screen_frame.clone() };
            // Zwakker gezet voor je ogen is niet zwakker in de video; feller wel.
            super::stage::dim(&mut frame, self.cfg.stage_brightness.max(1.0));
            if let Some(r) = &mut self.video.rec
                && r.frames.last().is_none_or(|f| f.1 != frame)
            {
                r.frames.push((now - r.start, frame));
            }
            let long = self.video_rec_time().is_some_and(|t| t > MAX_SECS);
            if long || self.tab != super::Tab::Stage {
                self.video_stop();
            }
            self.ctx.request_repaint();
        }
        if let Some(r) = self.video.job.as_ref().and_then(Job::poll)
            && let Some(job) = self.video.job.take()
        {
            let file = job.path.file_name().map(|f| f.to_string_lossy().to_string()).unwrap_or_default();
            match r {
                Ok(()) if self.video.hidden => {
                    self.video.dialog = None;
                    self.toast_good(format!("Video bewaard: {file}"));
                }
                Ok(()) => {
                    if let Some(d) = &mut self.video.dialog {
                        d.done = Some(job.path.clone());
                    }
                }
                Err(_) if job.cancelled() => self.video.hidden = false,
                Err(e) => {
                    self.video.hidden = false;
                    self.toast_bad(format!("Video maken mislukt: {e:#}"));
                }
            }
        }
        let Some(d) = &mut self.video.dialog else { return };
        if let Source::Loading(rx) = &d.source
            && let Ok(r) = rx.try_recv()
        {
            match r {
                Ok(s) => d.source = Source::Cover(Box::new(s)),
                Err(e) => {
                    self.video.dialog = None;
                    self.toast_bad(format!("Dit liedje kan niet geopend worden: {e}"));
                    return;
                }
            }
        }
        if let Some((key, img)) = d.preview.as_ref().and_then(|rx| rx.try_recv().ok()) {
            d.preview = None;
            d.shown = Some((key, self.ctx.load_texture("video_preview", img, egui::TextureOptions::LINEAR)));
        }
    }

    /// Voortgang voor de bovenbalk als het venster dicht is; klikken opent het weer.
    pub(super) fn video_badge(&mut self, ui: &mut egui::Ui) {
        if !self.video.hidden {
            return;
        }
        let Some(f) = self.video.job.as_ref().map(Job::progress) else { return };
        if ui.add(egui::Button::new(theme::small_label(format!("Video {:.0}%", f * 100.0))).frame(false)).on_hover_text("De video wordt gemaakt. Klik om te kijken of te stoppen").clicked() {
            self.video.hidden = false;
        }
    }

    pub(super) fn video_window(&mut self, ctx: &egui::Context) {
        if self.video.hidden {
            return;
        }
        let Some(mut d) = self.video.dialog.take() else { return };
        let fonts = ctx.fonts(|f| f.definitions().clone());
        let title = || d.titled.then(|| (d.title.trim().to_string(), d.sub.trim().to_string()));
        // Voorbeeld opnieuw maken als er iets anders gekozen is.
        let want = format!("{:?} {} {} {} {}", d.format, d.titled, d.title, d.sub, matches!(d.source, Source::Loading(_)));
        if d.preview.is_none() && d.asked != want {
            let (tx, rx) = bounded(1);
            let (format, title, fonts, key, ctx) = (d.format, title(), fonts.clone(), want.clone(), ctx.clone());
            let what = match &d.source {
                Source::Loading(_) => None,
                Source::Take(t) => Some(What::Take(t.clone())),
                Source::Cover(s) => Some(What::Cover(s.clone(), part(s, 30.0).0, f64::INFINITY)),
            };
            std::thread::spawn(move || {
                let frame = match &what {
                    Some(What::Take(t)) => liveliest(t.frames.iter().map(|f| &f.1)),
                    Some(What::Cover(s, from, _)) => liveliest(crate::video::glimpse(s, *from).iter()),
                    None => Frame::default(),
                };
                let t = title.as_ref().map(|(a, b)| (a.as_str(), b.as_str()));
                let _ = tx.send((key, crate::video::paint::Painter::new(format, t, fonts).picture(&frame, 3)));
                ctx.request_repaint();
            });
            d.asked = want;
            d.preview = Some(rx);
        }
        let busy = self.video.job.as_ref().map(Job::progress);
        let (mut close, mut save, mut cancel) = (false, false, false);
        let resp = theme::modal(ctx, "padplay_video").show(ctx, |ui| {
            ui.set_width(620.0);
            ui.horizontal(|ui| {
                ui.label(theme::title(if d.done.is_some() { "Video bewaard" } else { "Als video bewaren" }));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    close = theme::icon_button(ui, icon::CLOSE, if busy.is_some() { "Sluiten: de video wordt op de achtergrond afgemaakt" } else { "Sluiten (Esc)" }).clicked();
                });
            });
            ui.add_space(12.0);
            ui.horizontal_top(|ui| {
                // Vaste plek voor het voorbeeld, zodat niets verspringt.
                let (area, _) = ui.allocate_exact_size(Vec2::new(290.0, 320.0), Sense::hover());
                ui.painter().rect_filled(area, CornerRadius::same(10), theme::BG());
                let (w, h) = d.format.size();
                let k = ((area.width() - 20.0) / w as f32).min((area.height() - 20.0) / h as f32);
                let r = Rect::from_center_size(area.center(), Vec2::new(w as f32 * k, h as f32 * k));
                ui.painter().rect_filled(r, CornerRadius::same(4), Color32::BLACK);
                if let Some((key, tex)) = &d.shown
                    && key.starts_with(&format!("{:?} ", d.format))
                {
                    ui.painter().image(tex.id(), r, Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)), Color32::WHITE);
                }
                ui.add_space(14.0);
                ui.vertical(|ui| {
                    if let Some(p) = &d.done {
                        ui.label(theme::strong(p.file_name().map(|f| f.to_string_lossy().to_string()).unwrap_or_default()));
                        ui.add_space(2.0);
                        ui.label(theme::small_label(p.parent().map(|f| f.display().to_string()).unwrap_or_default()));
                        ui.add_space(14.0);
                        if theme::primary_button(ui, icon::PLAY, "Bekijken").clicked() {
                            let _ = std::process::Command::new("explorer").arg(p).spawn();
                        }
                        ui.add_space(4.0);
                        if theme::button(ui, icon::FOLDER, "In map tonen").clicked() {
                            reveal(p);
                        }
                        return;
                    }
                    if let Some(f) = busy {
                        ui.label(theme::strong(format!("Video maken… {:.0}%", f * 100.0)));
                        ui.add_space(8.0);
                        theme::progress_bar(ui, ui.available_width(), f, theme::ACCENT());
                        ui.add_space(10.0);
                        ui.add(egui::Label::new(theme::small_label("Je kunt dit venster sluiten en gewoon verder spelen.")).wrap());
                        ui.add_space(14.0);
                        cancel = theme::button(ui, icon::STOP, "Stoppen").clicked();
                        return;
                    }
                    ui.label(theme::overline("Vorm"));
                    if let Some(i) = theme::segmented(ui, &Format::ALL.map(Format::name), Format::ALL.iter().position(|f| *f == d.format).unwrap_or(0), &Format::ALL.map(Format::hint)) {
                        d.format = Format::ALL[i];
                    }
                    if let Source::Cover(s) = &d.source {
                        let (a, b) = s.map.played_span(s.analysis.duration);
                        let whole = b - a;
                        let fits: Vec<&str> = LENGTHS.iter().filter(|l| l.1.is_infinite() || l.1 < whole - 5.0).map(|l| l.0).collect();
                        if fits.len() > 1 {
                            ui.add_space(12.0);
                            ui.label(theme::overline("Lengte"));
                            let cur = fits.iter().position(|n| *n == LENGTHS[d.length].0).unwrap_or(0);
                            if let Some(i) = theme::segmented(ui, &fits, cur, &["", "Begint bij het refrein", "Begint bij het refrein"]) {
                                d.length = LENGTHS.iter().position(|l| l.0 == fits[i]).unwrap_or(0);
                            }
                        }
                    }
                    ui.add_space(14.0);
                    ui.horizontal(|ui| {
                        theme::toggle(ui, &mut d.titled);
                        ui.label("Titel erbij");
                    });
                    if d.titled {
                        ui.add_space(4.0);
                        for (text, hint) in [(&mut d.title, "Titel"), (&mut d.sub, "Regel eronder")] {
                            ui.add(egui::TextEdit::singleline(text).hint_text(hint).desired_width(f32::INFINITY).margin(egui::Margin::symmetric(8, 6)));
                        }
                    }
                    ui.add_space(16.0);
                    let ready = !matches!(d.source, Source::Loading(_));
                    save = ui.add_enabled_ui(ready, |ui| theme::primary_button(ui, icon::SAVE, "Bewaren")).inner.clicked();
                    let note = match &d.source {
                        Source::Loading(_) => "Liedje laden…".to_string(),
                        Source::Take(t) => format!("Opname van {}", crate::util::fmt_time(t.secs)),
                        Source::Cover(_) => "Elke pad precies op tijd gespeeld".to_string(),
                    };
                    ui.add_space(4.0);
                    ui.label(theme::small_label(note));
                });
            });
        });
        self.cfg.video_format = d.format.into();
        self.cfg.video_title = d.titled;
        if cancel && let Some(j) = &self.video.job {
            j.cancel();
        }
        if close || resp.should_close() {
            if busy.is_some() {
                self.video.hidden = true;
            } else {
                if let (Source::Take(t), None) = (&d.source, &d.done) {
                    self.video.dropped = Some((t.clone(), (d.title.clone(), d.sub.clone())));
                    self.toast_undo("Opname niet bewaard", super::shell::Undo::Video);
                }
                return;
            }
        }
        if save {
            let what = match &d.source {
                Source::Take(t) => Some(What::Take(t.clone())),
                Source::Cover(s) => {
                    let (a, b) = part(s, LENGTHS[d.length].1);
                    Some(What::Cover(s.clone(), a, b))
                }
                Source::Loading(_) => None,
            };
            let name = if d.title.trim().is_empty() { "PadPlay" } else { d.title.trim() };
            if let Some(what) = what
                && let Some(path) = super::ask_save("Video bewaren", &format!("{}.mp4", super::safe_file_name(name)), &[("Video", "mp4")])
            {
                let title = d.titled.then(|| (d.title.trim().to_string(), d.sub.trim().to_string()));
                let wake = self.ctx.clone();
                self.video.job = Some(Job::start(Wish { what, format: d.format, title, fonts, path }, move || wake.request_repaint()));
            }
        }
        self.video.dialog = Some(d);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_short_video_starts_on_a_piece_and_stays_inside_the_song() {
        let song = crate::game::synthetic_song(120.0, 32, 22050, crate::song::Difficulty::Normal);
        let (a, b) = part(&song, 30.0);
        assert!((b - a - 30.0).abs() < 1e-6 && a >= 0.0 && b <= song.analysis.duration + 1e-6);
        assert!(a == 0.0 || song.map.slices.iter().any(|s| (s.start - a).abs() < 1e-9));
        assert_eq!(part(&song, f64::INFINITY), (0.0, song.analysis.duration));
    }
}
