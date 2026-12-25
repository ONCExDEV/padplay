//! De afspeelbalk onderaan: gewoon muziek luisteren uit de bibliotheek. Vorige, speel/pauze, volgende
//! en doorspoelen; daarna gaat het vanzelf door met het volgende liedje uit de lijst.
//!
//! Staat los van het spel: het liedje gaat rechtstreeks naar de geluidskaart en hoeft niet
//! geanalyseerd te worden. Zodra je speelt in de Studio, op het Podium of in een project, pauzeert het.

use super::theme::{self, icon};
use super::{App, Tab};
use crate::audio::engine::{GROUP_PLAYER, PlayOpts, SLOT_NONE, SongBuffer};
use crate::config::Repeat;
use crate::device::{Frame, Pad, PadEvent, Rgb};
use crate::util::fmt_time;
use crossbeam_channel::Receiver;
use eframe::egui::{self, Align2, CornerRadius, FontId, Key, Modifiers, Pos2, Rect, Sense, Vec2, pos2};
use rustfft::num_complex::Complex;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

/// Hoogte van de balk.
pub const BAR_H: f32 = 80.0;
pub(super) const SHUFFLE: &str = "\u{E8B1}";
const REPEAT_ONE: &str = "\u{E8ED}";
const MOON: &str = "\u{E708}";
/// Pijltjestoetsen: zoveel seconden vooruit of terug.
const STEP: f64 = 5.0;
/// Zoveel seconden voor het einde wordt het volgende liedje alvast ingelezen.
const PRELOAD: f64 = 20.0;
/// Binnen zoveel seconden gaat "vorige" echt naar het vorige liedje; daarna naar het begin.
const PREV_RESTART: f64 = 3.0;

/// Liedje in het geheugen, op de samplefrequentie van de geluidskaart.
struct Clip {
    path: PathBuf,
    buf: SongBuffer,
    rate: u32,
}

impl Clip {
    fn secs(&self) -> f64 {
        (self.buf.len() / 2) as f64 / f64::from(self.rate.max(1))
    }
}

struct Loading {
    path: PathBuf,
    rx: Receiver<Option<Clip>>,
}

pub struct Player {
    /// Liedje in de balk.
    path: Option<PathBuf>,
    clip: Option<Clip>,
    loading: Option<Loading>,
    /// Spelen zodra het ingelezen is.
    play_when_ready: bool,
    /// Alvast ingelezen volgende liedje.
    next: Option<Clip>,
    next_loading: Option<Loading>,
    /// Positie (s) bij `since`, of waar hij stilstaat.
    pos: f64,
    /// Speelt sinds dit moment.
    since: Option<Instant>,
    /// De lijst waaruit gespeeld wordt, in afspeelvolgorde.
    queue: Vec<PathBuf>,
    /// Dezelfde lijst zonder willekeurige volgorde.
    list: Vec<PathBuf>,
    /// Tijdens het slepen aan de voortgangsbalk: waar je bent (0..1).
    scrub: Option<f32>,
    /// Zoveel liedjes op rij konden niet ingelezen worden.
    failed: usize,
    /// Zelf gekozen om hierna te spelen; gaat voor op de lijst.
    later: Vec<PathBuf>,
    /// Waar de lijst verdergaat nadat `later` op is.
    anchor: Option<PathBuf>,
    /// Vanzelf stoppen.
    sleep: Option<Sleep>,
    /// Dit liedje telt al mee bij "meest gespeeld".
    counted: bool,
    meter: Meter,
}

/// De slaaptimer.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Sleep {
    /// Op dit moment, met dit gekozen aantal minuten.
    At(Instant, u64),
    /// Als het liedje afgelopen is.
    AfterSong,
}

/// Zo lang (s) sterft de muziek weg als de slaaptimer afloopt.
const SLEEP_FADE: f32 = 5.0;
/// Na zoveel seconden (of het halve liedje) telt het als gespeeld.
const COUNT_AFTER: f64 = 30.0;

impl Player {
    pub fn new(track: Option<PathBuf>) -> Self {
        Self {
            path: track,
            clip: None,
            loading: None,
            play_when_ready: false,
            next: None,
            next_loading: None,
            pos: 0.0,
            since: None,
            queue: Vec::new(),
            list: Vec::new(),
            scrub: None,
            failed: 0,
            later: Vec::new(),
            anchor: None,
            sleep: None,
            counted: false,
            meter: Meter::default(),
        }
    }

    pub fn is_current(&self, p: &Path) -> bool {
        self.path.as_deref() == Some(p)
    }

    /// Het bestand staat nu ergens anders.
    pub fn moved(&mut self, from: &Path, to: &Path) {
        let clips = [&mut self.clip, &mut self.next].into_iter().flatten().map(|c| &mut c.path);
        for p in self.path.iter_mut().chain(&mut self.queue).chain(&mut self.list).chain(&mut self.later).chain(&mut self.anchor).chain(clips) {
            if p == from {
                *p = to.to_path_buf();
            }
        }
    }

    /// Klinkt er nu iets, of zo meteen (nog aan het inlezen)?
    pub fn playing(&self) -> bool {
        self.since.is_some() || self.play_when_ready
    }

    /// Wat er hierna komt, en of dat uit de zelf gekozen rij is.
    fn upcoming(&self, dir: i32, auto: bool, repeat: Repeat) -> Option<(PathBuf, bool)> {
        let now = self.path.as_deref();
        if auto && repeat == Repeat::One {
            return now.map(|p| (p.to_path_buf(), false));
        }
        if dir > 0
            && let Some(p) = self.later.first()
        {
            return Some((p.clone(), true));
        }
        // Terug vanuit de zelf gekozen rij: naar waar de lijst gebleven was.
        if dir < 0
            && let Some(p) = &self.anchor
        {
            return Some((p.clone(), false));
        }
        neighbour(&self.queue, self.anchor.as_deref().or(now), dir, auto, repeat).map(|p| (p, false))
    }

    /// Echt naar het volgende gaan: de rij en de plek in de lijst schuiven mee.
    fn advance(&mut self, dir: i32, auto: bool, repeat: Repeat) -> Option<PathBuf> {
        let (p, chosen) = self.upcoming(dir, auto, repeat)?;
        if chosen {
            self.later.remove(0);
            if self.anchor.is_none() {
                self.anchor.clone_from(&self.path);
            }
        } else if self.path.as_ref() != Some(&p) || !auto {
            self.anchor = None;
        }
        Some(p)
    }

    /// Wat er straks klinkt, eerst de zelf gekozen liedjes (hooguit `n`).
    fn coming(&self, n: usize, repeat: Repeat) -> Vec<PathBuf> {
        let mut out: Vec<PathBuf> = self.later.iter().take(n).cloned().collect();
        let mut at = self.anchor.clone().or_else(|| self.path.clone());
        while out.len() < n.min(self.later.len() + self.queue.len()) {
            let Some(p) = neighbour(&self.queue, at.as_deref(), 1, true, if repeat == Repeat::One { Repeat::Off } else { repeat }) else { break };
            out.push(p.clone());
            at = Some(p);
        }
        out
    }

    fn time(&self) -> f64 {
        let t = self.pos + self.since.map(|s| s.elapsed().as_secs_f64()).unwrap_or(0.0);
        match &self.clip {
            Some(c) => t.min(c.secs()),
            None => t,
        }
    }
}

/// Het liedje na (of voor) `cur` in de lijst. `auto` = vanzelf, aan het eind van een liedje.
fn neighbour(queue: &[PathBuf], cur: Option<&Path>, dir: i32, auto: bool, repeat: Repeat) -> Option<PathBuf> {
    if queue.is_empty() {
        return None;
    }
    if auto && repeat == Repeat::One {
        return cur.map(Path::to_path_buf);
    }
    let n = queue.len() as i32;
    let Some(i) = cur.and_then(|c| queue.iter().position(|p| p == c)) else { return queue.first().cloned() };
    let k = i as i32 + dir;
    if auto && repeat == Repeat::Off && k >= n {
        return None;
    }
    queue.get(k.rem_euclid(n) as usize).cloned()
}

/// Willekeurige volgorde, met `first` vooraan.
fn shuffled(list: &[PathBuf], first: Option<&Path>, mut seed: u64) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = list.to_vec();
    seed |= 1;
    for i in (1..v.len()).rev() {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        v.swap(i, (seed % (i as u64 + 1)) as usize);
    }
    if let Some(k) = first.and_then(|f| v.iter().position(|p| p == f)) {
        v.swap(0, k);
    }
    v
}

fn load(path: PathBuf, rate: u32, ctx: egui::Context) -> Loading {
    let (tx, rx) = crossbeam_channel::bounded(1);
    let p = path.clone();
    std::thread::spawn(move || {
        let clip = crate::audio::decode::decode_file(&p).ok().filter(|a| a.frames() > 0).map(|a| {
            let samples = if a.sample_rate == rate { a.samples } else { crate::audio::resample::resample_stereo(&a.samples, a.sample_rate, rate) };
            Clip { path: p, buf: Arc::new(samples), rate }
        });
        let _ = tx.send(clip);
        ctx.request_repaint();
    });
    Loading { path, rx }
}

impl App {
    /// Wordt de balk op dit scherm getoond? In de Studio, op het Podium en in een geopend project heeft
    /// het scherm zijn eigen bediening.
    pub(super) fn player_visible(&self) -> bool {
        self.player.path.is_some() && self.player_allowed()
    }

    pub(super) fn player_allowed(&self) -> bool {
        match self.tab {
            Tab::Home | Tab::Library | Tab::Profiles | Tab::Settings => true,
            Tab::Projects => !self.project_owns_device(),
            Tab::Play | Tab::Stage | Tab::Studio | Tab::Samples | Tab::Looper => false,
        }
    }

    /// Elke frame: inlezen volgen, het einde opvangen en pauzeren als iets anders het geluid nodig heeft.
    pub(super) fn player_tick(&mut self) {
        if self.player.playing() && !self.player_allowed() {
            self.player_pause();
        }
        let rate = self.game.audio_rate();
        // Andere geluidsuitgang met een andere samplefrequentie: opnieuw inlezen.
        if self.player.clip.as_ref().is_some_and(|c| c.rate != rate) {
            self.player_audio_changed();
        }
        if let Some(l) = &self.player.loading
            && let Some(clip) = super::answer(&l.rx, || None)
        {
            let path = l.path.clone();
            self.player.loading = None;
            let wanted = self.player.is_current(&path);
            match clip {
                // Intussen een andere samplefrequentie gekregen: opnieuw.
                Some(c) if wanted && c.rate != rate => {
                    if self.player.play_when_ready {
                        self.player_resume();
                    }
                }
                Some(c) if wanted => {
                    self.player.clip = Some(c);
                    self.player.failed = 0;
                    if std::mem::take(&mut self.player.play_when_ready) {
                        self.player_start();
                    }
                }
                None if wanted => {
                    let was = std::mem::take(&mut self.player.play_when_ready);
                    self.player.failed += 1;
                    self.toast_bad(t!("Dit liedje kon niet worden afgespeeld", "This song can't be played"));
                    // Eén kapot bestand houdt de lijst niet op; een hele rij wel.
                    if was
                        && self.player.failed < 4
                        && let Some(p) = self.player.advance(1, true, Repeat::Off)
                        && p != path
                    {
                        self.player_play(&p);
                    }
                }
                _ => {}
            }
        }
        if let Some(l) = &self.player.next_loading
            && let Some(clip) = super::answer(&l.rx, || None)
        {
            self.player.next_loading = None;
            self.player.next = clip.filter(|c| c.rate == rate);
        }
        let Some(total) = self.player.clip.as_ref().map(Clip::secs) else { return };
        if self.player.since.is_none() {
            return;
        }
        let t = self.player.time();
        if !self.player.counted
            && t >= COUNT_AFTER.min(total / 2.0)
            && let Some(p) = self.player.path.clone()
        {
            self.player.counted = true;
            *self.cfg.plays.entry(p).or_default() += 1;
        }
        if let Some(Sleep::At(when, _)) = self.player.sleep
            && Instant::now() >= when
        {
            self.player.sleep = None;
            self.player_stop_in(SLEEP_FADE);
            return;
        }
        let repeat = self.cfg.player_repeat;
        let after = self.player.upcoming(1, true, repeat).map(|a| a.0);
        if t >= total {
            let stop = self.player.sleep == Some(Sleep::AfterSong);
            if stop {
                self.player.sleep = None;
            }
            match self.player.advance(1, true, repeat) {
                // Slapen: het volgende staat klaar, maar stil.
                Some(p) if stop => self.player_select(&p),
                Some(p) => self.player_play(&p),
                None => {
                    self.player.since = None;
                    self.player.pos = 0.0;
                }
            }
        } else if total - t < PRELOAD
            && self.player.next_loading.is_none()
            && let Some(p) = after
            && !self.player.is_current(&p)
            && self.player.next.as_ref().is_none_or(|c| c.path != p)
        {
            self.player.next_loading = Some(load(p, rate, self.ctx.clone()));
        }
    }

    /// Vanaf de huidige plek laten klinken.
    fn player_start(&mut self) {
        let (Some(c), Some(a)) = (&self.player.clip, &self.game.audio) else { return };
        let frames = c.buf.len() / 2;
        let start = ((self.player.pos * f64::from(c.rate)) as usize).min(frames.saturating_sub(1));
        let o = PlayOpts { choke: Some(GROUP_PLAYER), ..PlayOpts::one_shot(SLOT_NONE, start, frames, GROUP_PLAYER) };
        a.play_buffer(c.buf.clone(), o);
        self.player.since = Some(Instant::now());
    }

    /// Na het wisselen van geluidsuitgang: verder waar hij was.
    pub(super) fn player_audio_changed(&mut self) {
        let was = self.player.since.is_some();
        self.player.pos = self.player.time();
        self.player.since = None;
        if self.player.clip.as_ref().is_some_and(|c| c.rate != self.game.audio_rate()) {
            self.player.clip = None;
            self.player.next = None;
        }
        if was {
            self.player_resume();
        }
    }

    /// Een liedje afspelen vanuit de lijst die je nu ziet.
    pub(super) fn player_play_from(&mut self, path: &Path, list: Vec<PathBuf>) {
        self.picked = Some(path.to_path_buf());
        self.player.queue = if self.cfg.player_shuffle { shuffled(&list, Some(path), seed()) } else { list.clone() };
        self.player.list = list;
        self.player.anchor = None;
        self.player.failed = 0;
        self.player_play(path);
    }

    /// Een lijst in willekeurige volgorde, te beginnen bij een willekeurig liedje.
    pub(super) fn player_shuffle_all(&mut self, list: Vec<PathBuf>) {
        let Some(first) = list.get(seed() as usize % list.len().max(1)).cloned() else { return };
        self.cfg.player_shuffle = true;
        self.player_play_from(&first, list);
    }

    /// Speelknop bij een liedje: hetzelfde liedje = pauze of verder, een ander = dat spelen.
    pub(super) fn player_toggle_track(&mut self, path: &Path, list: Vec<PathBuf>) {
        if self.player.is_current(path) && (self.player.playing() || self.player.time() > 0.0) {
            self.player_toggle();
        } else {
            self.player_play_from(path, list);
        }
    }

    /// Dit liedje vanaf het begin spelen.
    fn player_play(&mut self, path: &Path) {
        if self.game.audio.is_none() {
            self.toast_bad(t!("Geen geluidsuitgang gevonden: kijk bij Instellingen › Geluid", "No sound output found: check Settings › Sound"));
            return;
        }
        self.player_select(path);
        self.cfg.push_recent(&path.to_path_buf());
        self.player_resume();
    }

    /// Dit liedje in de balk zetten, aan het begin en stil.
    fn player_select(&mut self, path: &Path) {
        self.player_pause();
        self.player.pos = 0.0;
        self.player.counted = false;
        if !self.player.is_current(path) {
            self.player.path = Some(path.to_path_buf());
            self.player.clip = None;
            self.player.loading = None;
            self.player.scrub = None;
            if self.player.next.as_ref().is_some_and(|c| c.path == path) {
                self.player.clip = self.player.next.take();
            }
        }
        self.cfg.player_track = Some(path.to_path_buf());
    }

    /// Nog geen lijst (net opgestart): wat je nu in de bibliotheek ziet.
    fn fill_queue(&mut self) {
        if self.player.queue.is_empty() {
            self.refresh_filter();
            self.player.list = self.shown_paths();
            self.player.queue = if self.cfg.player_shuffle { shuffled(&self.player.list, self.player.path.as_deref(), seed()) } else { self.player.list.clone() };
        }
    }

    fn player_resume(&mut self) {
        if self.player.since.is_some() {
            return;
        }
        let Some(path) = self.player.path.clone() else { return };
        self.fill_queue();
        if self.player.clip.is_some() {
            self.player_start();
            return;
        }
        self.player.play_when_ready = true;
        if self.player.loading.as_ref().is_some_and(|l| l.path == path) {
            return;
        }
        // Staat dit liedje al klaar voor de Studio, dan hoeft het niet nog eens ingelezen te worden.
        let rate = self.game.audio_rate();
        if let Some(s) = &self.game.song
            && s.track.path == path
            && s.rate == rate
        {
            self.player.clip = Some(Clip { path, buf: s.buffer.clone(), rate });
            self.player.play_when_ready = false;
            self.player_start();
        } else {
            self.player.loading = Some(load(path, rate, self.ctx.clone()));
        }
    }

    pub(super) fn player_pause(&mut self) {
        self.player_stop_in(0.06);
    }

    /// Liedjes meteen hierna spelen, of achteraan in de rij.
    pub(super) fn player_later(&mut self, paths: Vec<PathBuf>, first: bool) {
        let n = paths.len();
        let title = paths.first().and_then(|p| self.library.find(p)).map(|i| self.library.tracks[i].title.clone()).unwrap_or_default();
        if self.player.path.is_none() {
            // Er staat nog niets klaar: dan begint het gewoon hiermee.
            if let Some(p) = paths.first().cloned() {
                self.player_play_from(&p, paths);
            }
            return;
        }
        let at = if first { 0 } else { self.player.later.len() };
        self.player.later.splice(at..at, paths);
        self.player.next = None;
        let what = if n == 1 { format!("'{title}'") } else { super::library::songs(n) };
        self.toast_good(if first { tf!("Hierna: {what}", "Next: {what}") } else { tf!("{what} in de wachtrij", "{what} added to the queue") });
    }

    fn player_stop_in(&mut self, secs: f32) {
        self.player.play_when_ready = false;
        if self.player.since.is_some() {
            self.player.pos = self.player.time();
            self.player.since = None;
            if let Some(a) = &self.game.audio {
                a.release(GROUP_PLAYER, secs);
            }
        }
    }

    pub(super) fn player_toggle(&mut self) {
        if self.player.playing() {
            self.player_pause();
        } else {
            self.player_resume();
        }
    }

    /// Vorige of volgende; speelde er niets, dan blijft het stil maar wisselt het liedje wel.
    pub(super) fn player_skip(&mut self, dir: i32) {
        if dir < 0 && self.player.time() > PREV_RESTART {
            self.player_seek(0.0);
            return;
        }
        self.fill_queue();
        let was = self.player.playing();
        if let Some(p) = self.player.advance(dir, false, self.cfg.player_repeat) {
            if was {
                self.player_play(&p);
            } else {
                self.player_select(&p);
            }
        }
    }

    /// De liedjes die nu in de bibliotheek te zien zijn, in die volgorde.
    pub(super) fn shown_paths(&self) -> Vec<PathBuf> {
        self.filtered.iter().filter_map(|i| self.library.tracks.get(*i)).map(|t| t.path.clone()).collect()
    }

    /// Naar een plek in het liedje (s).
    pub(super) fn player_seek(&mut self, t: f64) {
        let was = self.player.since.take().is_some();
        let end = self.player_duration();
        self.player.pos = t.clamp(0.0, (end - 0.05).max(0.0));
        if was {
            // De nieuwe stem neemt het naadloos over (zelfde groep).
            self.player_start();
        }
    }

    fn player_duration(&self) -> f64 {
        if let Some(c) = &self.player.clip {
            return c.secs();
        }
        self.player.path.as_ref().and_then(|p| self.library.find(p)).map(|i| self.library.tracks[i].duration).unwrap_or(0.0)
    }

    pub(super) fn set_shuffle(&mut self, on: bool) {
        self.cfg.player_shuffle = on;
        self.player.next = None;
        self.player.queue = if on { shuffled(&self.player.list, self.player.path.as_deref(), seed()) } else { self.player.list.clone() };
    }

    /// Sneltoetsen van de speler; true = gebruikt.
    pub(super) fn player_key(&mut self, key: Key, m: Modifiers) -> bool {
        if !self.player_visible() {
            return false;
        }
        match key {
            Key::Space if m.is_none() => self.player_toggle(),
            Key::ArrowRight if m.command => self.player_skip(1),
            Key::ArrowLeft if m.command => self.player_skip(-1),
            Key::ArrowRight if m.is_none() => self.player_seek(self.player.time() + STEP),
            Key::ArrowLeft if m.is_none() => self.player_seek(self.player.time() - STEP),
            _ => return false,
        }
        true
    }

    // ---------- Launchpad ----------

    /// Bovenste knoppen van de Launchpad: ▲▼ volume, ◀▶ vorig en volgend liedje, de vijfde speel/pauze.
    pub(super) fn player_button(&mut self, ev: PadEvent) {
        if !ev.pressed {
            return;
        }
        let song = self.player.path.is_some();
        match ev.pad.top_index() {
            Some(0) => self.cfg.nudge_volume(0.05),
            Some(1) => self.cfg.nudge_volume(-0.05),
            Some(2) if song => self.player_skip(-1),
            Some(3) if song => self.player_skip(1),
            Some(4) if song => self.player_toggle(),
            _ => {}
        }
    }

    /// Wat de Launchpad laat zien buiten het spelen om: de rustige animatie, of muziekbalken zolang er
    /// een liedje speelt.
    pub(super) fn player_frame(&mut self, now: f64) -> Frame {
        let mut f = Frame::default();
        let music = self.cfg.music_lights && self.player.since.is_some();
        if music {
            let heard = self.player.time() - self.game.audio.as_ref().map(|a| a.output_latency()).unwrap_or(0.0);
            let tint = self.player.path.as_ref().and_then(|p| self.covers.tint(p)).unwrap_or(Rgb::new(34, 197, 140));
            if let Some(c) = &self.player.clip {
                self.player.meter.update(&c.buf, c.rate, heard, now);
            }
            self.player.meter.draw(&mut f, tint);
        } else {
            self.player.meter.reset();
            crate::game::idle_animation(&mut f, now, self.cfg.idle);
        }
        if self.player.path.is_some() && (music || self.cfg.idle != crate::game::IdleStyle::Off) {
            let soft = Rgb::new(26, 26, 30);
            for i in 0..4 {
                f.set(Pad::top(i), soft);
            }
            f.set(Pad::top(4), if self.player.playing() { Rgb::new(20, 120, 84) } else { soft });
        }
        f
    }

    // ---------- scherm ----------

    pub(super) fn player_bar(&mut self, ui: &mut egui::Ui) {
        let Some(path) = self.player.path.clone() else { return };
        let full = ui.max_rect();
        let side = (full.width() * 0.28).clamp(170.0, 380.0);
        let left = Rect::from_min_size(full.min, Vec2::new(side, full.height()));
        let right = Rect::from_min_size(pos2(full.right() - side, full.top()), Vec2::new(side, full.height()));
        let mid = Rect::from_min_max(pos2(left.right() + 16.0, full.top()), pos2(right.left() - 16.0, full.bottom()));
        let area = |ui: &mut egui::Ui, r: Rect, layout: egui::Layout, id: &str| ui.new_child(egui::UiBuilder::new().max_rect(r).layout(layout).id_salt(id));

        // Links: wat er speelt.
        let found = self.library.find(&path);
        let (title, artist) = match found.map(|i| &self.library.tracks[i]) {
            Some(t) => (t.title.clone(), super::library::artist_of(t).to_string()),
            None => (path.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default(), String::new()),
        };
        let mut l = area(ui, left, egui::Layout::left_to_right(egui::Align::Center), "player_left");
        let (cr, cover) = l.allocate_exact_size(Vec2::splat(52.0), Sense::click());
        self.paint_art(&l, cr, &path, &title);
        if cover.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(t!("Laten zien bij Muziek", "Show in Music")).clicked() {
            self.show_in_library(&path);
        }
        l.add_space(4.0);
        let tw = (left.right() - l.cursor().left() - 40.0).max(40.0);
        let tf = FontId::new(13.5, theme::semibold());
        let af = FontId::proportional(12.0);
        let (t, a) = (super::library::fit(&l, &title, &tf, tw), super::library::fit(&l, &artist, &af, tw));
        let w = [(&t, &tf), (&a, &af)].iter().map(|(s, f)| l.painter().layout_no_wrap(s.to_string(), (*f).clone(), theme::TEXT()).size().x).fold(0.0, f32::max);
        let (tr, names) = l.allocate_exact_size(Vec2::new(w, 40.0), Sense::hover());
        let dy = if a.is_empty() { 0.0 } else { 9.0 };
        l.painter().text(pos2(tr.left(), tr.center().y - dy), Align2::LEFT_CENTER, t, tf, theme::TEXT());
        l.painter().text(pos2(tr.left(), tr.center().y + 10.0), Align2::LEFT_CENTER, a, af, theme::MUTED());
        names.on_hover_text(if artist.is_empty() { title } else { format!("{title}\n{artist}") });
        if found.is_some() {
            let fav = self.cfg.favorites.contains(&path);
            if theme::heart_button(&mut l, fav).clicked() {
                self.cfg.toggle_favorite(&path);
                self.filter_dirty = true;
            }
        }

        // Midden: volgorde, vorige, speel/pauze, volgende en herhalen, met de voortgang eronder.
        let cx = full.center().x;
        let cy = full.top() + 27.0;
        let mut m = area(ui, mid, egui::Layout::top_down(egui::Align::Center), "player_mid");
        let playing = self.player.playing();
        let spot = |x: f32, s: f32| Rect::from_center_size(pos2(x, cy), Vec2::splat(s));
        let shuffle = self.cfg.player_shuffle;
        let tip = if shuffle { t!("Willekeurige volgorde staat aan", "Shuffle is on") } else { t!("Willekeurige volgorde", "Shuffle") };
        if switch_at(&mut m, spot(cx - 90.0, 30.0), SHUFFLE, tip, shuffle).clicked() {
            self.set_shuffle(!shuffle);
        }
        let (ic, tip, next) = match self.cfg.player_repeat {
            Repeat::Off => (icon::LOOP, t!("Herhalen: uit", "Repeat: off"), Repeat::All),
            Repeat::All => (icon::LOOP, t!("De lijst wordt herhaald", "Repeating the list"), Repeat::One),
            Repeat::One => (REPEAT_ONE, t!("Dit liedje wordt herhaald", "Repeating this song"), Repeat::Off),
        };
        if switch_at(&mut m, spot(cx + 90.0, 30.0), ic, tip, self.cfg.player_repeat != Repeat::Off).clicked() {
            self.cfg.player_repeat = next;
            self.player.next = None;
        }
        if theme::icon_at(&mut m, spot(cx - 46.0, 32.0), icon::PREV, 16.0, t!("Vorige (Ctrl+←)", "Previous (Ctrl+←)")).clicked() {
            self.player_skip(-1);
        }
        let id = m.scope_id().with("play");
        let main = m.interact(spot(cx, 38.0), id, Sense::click());
        main.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, if playing { t!("Pauze", "Pause") } else { t!("Afspelen", "Play") }));
        let grow = m.ctx().animate_bool_with_time(main.id, main.hovered(), 0.1);
        m.painter().circle_filled(pos2(cx, cy), 18.0 + grow, theme::TEXT());
        if self.player.play_when_ready {
            let t = m.input(|i| i.time) as f32 * 5.0;
            let arc: Vec<Pos2> = (0..20).map(|k| pos2(cx, cy) + Vec2::angled(t + k as f32 * 0.22) * 9.0).collect();
            m.painter().add(egui::Shape::line(arc, egui::Stroke::new(2.0, theme::PANEL())));
        } else {
            theme::paint_play(m.painter(), pos2(cx, cy), 7.0, playing, theme::PANEL());
        }
        if main.on_hover_text(if playing { t!("Pauze (spatie)", "Pause (space)") } else { t!("Afspelen (spatie)", "Play (space)") }).clicked() {
            self.player_toggle();
        }
        if theme::icon_at(&mut m, spot(cx + 46.0, 32.0), icon::NEXT, 16.0, t!("Volgende (Ctrl+→)", "Next (Ctrl+→)")).clicked() {
            self.player_skip(1);
        }
        self.player_progress(&mut m, Rect::from_center_size(pos2(cx, full.top() + 62.0), Vec2::new(mid.width().min(620.0), 18.0)));

        // Rechts: iets met dit liedje doen. Met genoeg ruimte staat er gewoon wat het is.
        let mut r = area(ui, right, egui::Layout::right_to_left(egui::Align::Center), "player_right");
        r.spacing_mut().item_spacing.x = 4.0;
        self.player_sleep(&mut r);
        self.player_coming(&mut r);
        if let Some(i) = found {
            r.add_space(4.0);
            let wide = side >= 290.0;
            let mut act = |ic: &str, name: &str, tip: &str| if wide { theme::button(&mut r, ic, name).on_hover_text(tip) } else { theme::icon_button_sized(&mut r, ic, tip, 32.0, false) }.clicked();
            if act(icon::STAGE, t!("Podium", "Stage"), t!("Dit liedje op het Podium spelen", "Play this song on stage")) {
                self.open_track(i, Tab::Stage);
            }
            if act(icon::STUDIO, "Studio", t!("Een cover van dit liedje maken in de Studio", "Make a cover of this song in the Studio")) {
                self.open_empty(&path);
            }
        }
    }

    /// Wat er straks komt. Klik = meteen naar dat liedje; zelf gekozen liedjes kun je er weer uithalen.
    fn player_coming(&mut self, ui: &mut egui::Ui) {
        let b = theme::icon_button_sized(ui, icon::LIST, t!("Wat er hierna komt", "Up next"), 32.0, !self.player.later.is_empty());
        let (mut go, mut drop, mut clear) = (None, None, false);
        egui::Popup::menu(&b).show(|ui| {
            ui.set_width(300.0);
            let own = self.player.later.len();
            let list = self.player.coming(own.min(20) + 8, self.cfg.player_repeat);
            if list.is_empty() {
                ui.label(theme::dim(t!("Hierna stopt de muziek.", "The music stops after this.")));
            }
            for (i, p) in list.iter().enumerate() {
                if i == 0 && own > 0 {
                    ui.label(theme::overline(t!("Zelf gekozen", "Your queue")));
                } else if i == own {
                    if own > 0 {
                        ui.add_space(6.0);
                    }
                    ui.label(theme::overline(t!("Uit de lijst", "From the list")));
                }
                let name = self.library.find(p).map(|i| self.library.tracks[i].display()).unwrap_or_else(|| p.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default());
                ui.horizontal(|ui| {
                    ui.set_min_height(26.0);
                    let w = ui.available_width() - if i < own { 34.0 } else { 0.0 };
                    if ui.allocate_ui(Vec2::new(w, 28.0), |ui| theme::browser_row(ui, "", &name, None, false)).inner.clicked() {
                        go = Some((i, p.clone()));
                    }
                    if i < own && theme::icon_button_sized(ui, icon::CLOSE, t!("Uit de wachtrij", "Remove from queue"), 24.0, false).clicked() {
                        drop = Some(i);
                    }
                });
            }
            if own > 1 {
                ui.add_space(4.0);
                clear = ui.button(theme::icon_text(icon::DELETE, t!("Wachtrij leegmaken", "Clear queue"))).clicked();
            }
        });
        if let Some(i) = drop {
            self.player.later.remove(i);
            self.player.next = None;
        }
        if clear {
            self.player.later.clear();
            self.player.next = None;
        }
        if let Some((i, p)) = go {
            if i < self.player.later.len() {
                self.player.later.drain(..=i);
                if self.player.anchor.is_none() {
                    self.player.anchor.clone_from(&self.player.path);
                }
            } else {
                self.player.anchor = None;
            }
            self.player_play(&p);
        }
    }

    /// De slaaptimer: de muziek stopt vanzelf.
    fn player_sleep(&mut self, ui: &mut egui::Ui) {
        let tip = match self.player.sleep {
            Some(Sleep::At(t, _)) => {
                let left = t.saturating_duration_since(Instant::now()).as_secs().div_ceil(60);
                tf!("Slaaptimer · nog {left} min", "Sleep timer · {left} min left")
            }
            Some(Sleep::AfterSong) => t!("Slaaptimer · na dit liedje", "Sleep timer · after this song").into(),
            None => t!("Slaaptimer", "Sleep timer").into(),
        };
        let b = theme::icon_button_sized(ui, MOON, &tip, 32.0, self.player.sleep.is_some());
        egui::Popup::menu(&b).show(|ui| {
            ui.set_min_width(170.0);
            ui.label(theme::overline(t!("Muziek stoppen", "Stop the music")));
            if ui.radio(self.player.sleep.is_none(), t!("Niet", "Never")).clicked() {
                self.player.sleep = None;
            }
            if ui.radio(self.player.sleep == Some(Sleep::AfterSong), t!("Na dit liedje", "After this song")).clicked() {
                self.player.sleep = Some(Sleep::AfterSong);
            }
            for m in [15u64, 30, 60, 90] {
                if ui.radio(matches!(self.player.sleep, Some(Sleep::At(_, x)) if x == m), tf!("Over {m} minuten", "In {m} minutes")).clicked() {
                    self.player.sleep = Some(Sleep::At(Instant::now() + std::time::Duration::from_secs(m * 60), m));
                }
            }
        });
    }

    /// Voortgang: links de tijd, rechts wat er nog komt. Klikken of slepen = doorspoelen.
    fn player_progress(&mut self, ui: &mut egui::Ui, rect: Rect) {
        let total = self.player_duration();
        let label_w = 44.0;
        let line = Rect::from_min_max(pos2(rect.left() + label_w, rect.top()), pos2(rect.right() - label_w, rect.bottom()));
        let resp = ui.interact(line.expand2(Vec2::new(4.0, 2.0)), ui.scope_id().with("progress"), Sense::click_and_drag());
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Slider, true, t!("Voortgang", "Progress")));
        let at = |p: Pos2| ((p.x - line.left()) / line.width().max(1.0)).clamp(0.0, 1.0);
        if total > 0.0 {
            if let Some(p) = resp.interact_pointer_pos().filter(|_| resp.is_pointer_button_down_on()) {
                self.player.scrub = Some(at(p));
            } else if let Some(f) = self.player.scrub.take() {
                self.player_seek(f64::from(f) * total);
            }
        }
        let frac = self.player.scrub.unwrap_or(if total > 0.0 { (self.player.time() / total) as f32 } else { 0.0 }).clamp(0.0, 1.0);
        let t = f64::from(frac) * total;
        let active = resp.hovered() || self.player.scrub.is_some();
        let grow = ui.ctx().animate_bool_with_time(resp.id, active, 0.1);
        let track = Rect::from_center_size(line.center(), Vec2::new(line.width(), 4.0 + 2.0 * grow));
        let p = ui.painter();
        let round = CornerRadius::same(3);
        p.rect_filled(track, round, theme::PRESSED());
        let x = track.left() + track.width() * frac;
        p.rect_filled(Rect::from_min_max(track.min, pos2(x, track.bottom())), round, theme::ACCENT());
        if grow > 0.01 {
            p.circle_filled(pos2(x, track.center().y), 6.5 * grow, theme::TEXT());
        }
        let font = FontId::proportional(11.5);
        p.text(pos2(line.left() - 10.0, line.center().y), Align2::RIGHT_CENTER, fmt_time(t), font.clone(), theme::MUTED());
        if total > 0.0 {
            p.text(pos2(line.right() + 10.0, line.center().y), Align2::LEFT_CENTER, format!("-{}", fmt_time((total - t).max(0.0))), font.clone(), theme::MUTED());
        }
        if !active {
            return;
        }
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        if total > 0.0
            && let Some(pp) = ui.input(|i| i.pointer.latest_pos())
        {
            // Tijd op de plek van de muis, vlak boven de balk.
            let top = ui.ctx().layer_painter(egui::LayerId::new(egui::Order::Tooltip, ui.scope_id().with("progress_time")));
            let g = top.layout_no_wrap(fmt_time(f64::from(at(pp)) * total), font, theme::TEXT());
            let c = pos2(pp.x.clamp(line.left(), line.right()), line.top() - 6.0);
            let bubble = Rect::from_center_size(c, g.size() + Vec2::new(12.0, 5.0));
            top.rect(bubble, CornerRadius::same(5), theme::RAISED(), egui::Stroke::new(1.0, theme::BORDER_STRONG()), egui::StrokeKind::Inside);
            top.galley(bubble.center() - g.size() / 2.0, g, theme::TEXT());
        }
    }

    /// Een liedje openen in de Studio, op het Podium of in Spelen.
    pub(super) fn open_track(&mut self, i: usize, tab: Tab) {
        let Some(path) = self.library.tracks.get(i).map(|t| t.path.clone()) else { return };
        self.selected = Some(i);
        self.picked = Some(path.clone());
        self.player_pause();
        let loaded = self.load_job.is_none() && self.current_path.as_ref() == Some(&path) && self.game.song.is_some();
        if !loaded {
            self.load_track(i, false);
        }
        self.stage.direct = tab == Tab::Stage;
        self.tab = tab;
    }

    /// Een liedje openen in de Studio op een lege Launchpad: geen pads, geen lichten. Wat je er eerder
    /// van maakte blijft bewaard bij Covers.
    pub(super) fn open_empty(&mut self, path: &Path) {
        self.start_profile(path.to_path_buf(), super::profiles::ProfileAction::Empty);
    }

    /// Naar de bibliotheek, met dit liedje in beeld.
    pub(super) fn show_in_library(&mut self, path: &Path) {
        let Some(i) = self.library.find(path) else { return };
        self.tab = Tab::Library;
        self.selected = Some(i);
        self.refresh_filter();
        if !self.filtered.contains(&i) {
            self.search.clear();
            self.playlist = None;
            self.cfg.library_filter = crate::config::LibraryFilter::All;
            self.filter_dirty = true;
        }
        self.scroll_to = Some(i);
    }
}

/// Aan/uit-knop op een vaste plek; aan = in de accentkleur.
fn switch_at(ui: &mut egui::Ui, rect: Rect, ic: &str, tip: &str, on: bool) -> egui::Response {
    let mut inner = ui.new_child(egui::UiBuilder::new().max_rect(rect).id_salt((rect.min.x as i32, "switch")));
    let r = theme::icon_button_sized(&mut inner, ic, tip, rect.width(), on);
    r.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, on, tip));
    r
}

fn seed() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos() as u64).unwrap_or(7)
}

// ---------- muziekbalken ----------

const FFT: usize = 2048;
/// Grenzen van de acht banden (Hz), van bas naar hoog.
const BANDS: [f32; 9] = [35.0, 90.0, 180.0, 350.0, 700.0, 1400.0, 2800.0, 5600.0, 14000.0];

/// Rekent uit hoe hard elke toonhoogte nu klinkt, voor de acht kolommen van de Launchpad.
struct Meter {
    level: [f32; 8],
    peak: [f32; 8],
    /// Hardste van de laatste tijd, zodat ook zachte liedjes het hele raster vullen.
    top: f32,
    last: f64,
    fft: Arc<dyn rustfft::Fft<f32>>,
}

impl Default for Meter {
    fn default() -> Self {
        Self { level: [0.0; 8], peak: [0.0; 8], top: 0.0, last: 0.0, fft: rustfft::FftPlanner::new().plan_fft_forward(FFT) }
    }
}

impl Meter {
    fn reset(&mut self) {
        self.level = [0.0; 8];
        self.peak = [0.0; 8];
        self.top = 0.0;
    }

    fn update(&mut self, buf: &[f32], rate: u32, at: f64, now: f64) {
        let dt = (now - self.last).clamp(0.0, 0.2) as f32;
        self.last = now;
        let start = ((at.max(0.0) * f64::from(rate)) as usize).saturating_sub(FFT / 2);
        let mut x: Vec<Complex<f32>> = (0..FFT)
            .map(|i| {
                let k = (start + i) * 2;
                let s = if k + 1 < buf.len() { 0.5 * (buf[k] + buf[k + 1]) } else { 0.0 };
                let w = 0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / FFT as f32).cos();
                Complex::new(s * w, 0.0)
            })
            .collect();
        self.fft.process(&mut x);
        let hz = rate as f32 / FFT as f32;
        let raw: [f32; 8] = std::array::from_fn(|b| {
            let lo = ((BANDS[b] / hz).round() as usize).max(1);
            let hi = ((BANDS[b + 1] / hz).round() as usize).clamp(lo + 1, FFT / 2);
            // Hoge tonen dragen minder energie: elke band hoger telt wat zwaarder.
            x[lo..hi].iter().map(|c| c.norm_sqr()).sum::<f32>().sqrt() * (1.0 + 0.45 * b as f32)
        });
        self.top = raw.iter().copied().fold(0.0, f32::max).max(self.top * (-dt / 4.0).exp());
        for (b, r) in raw.iter().enumerate() {
            let v = if self.top > 0.5 { (1.0 + (r / self.top).max(1e-4).log10() / 1.5).clamp(0.0, 1.0) } else { 0.0 };
            // Snel omhoog, rustig omlaag.
            self.level[b] = if v > self.level[b] { v } else { (self.level[b] - dt * 2.6).max(v) };
            self.peak[b] = (self.peak[b] - dt * 0.7).max(self.level[b]);
        }
    }

    /// Balken van onder naar boven in de kleur van het hoesje, met een zachte stip op de piek.
    fn draw(&self, f: &mut Frame, tint: Rgb) {
        for col in 0..8u8 {
            let h = self.level[col as usize] * 8.0;
            let peak = (self.peak[col as usize] * 8.0).ceil() as i32 - 1;
            for k in 0..8u8 {
                let on = (h - f32::from(k)).clamp(0.0, 1.0);
                let mut c = tint.lerp(Rgb::WHITE, f32::from(k) * 0.05).scale(on * on * (0.35 + 0.08 * f32::from(k)));
                if i32::from(k) == peak && on < 0.5 {
                    c = Rgb::WHITE.scale(0.35);
                }
                f.set(Pad::grid(col, 7 - k), c);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn paths(n: usize) -> Vec<PathBuf> {
        (0..n).map(|i| PathBuf::from(format!("{i}.mp3"))).collect()
    }

    #[test]
    fn chosen_songs_go_first_and_the_list_continues_where_it_was() {
        let q = paths(4);
        let (a, b) = (PathBuf::from("a.mp3"), PathBuf::from("b.mp3"));
        let mut p = Player::new(Some(q[1].clone()));
        p.queue = q.clone();
        p.later = vec![a.clone(), b.clone()];
        assert_eq!(p.coming(4, Repeat::Off), [a.clone(), b.clone(), q[2].clone(), q[3].clone()]);
        let mut heard = Vec::new();
        while let Some(x) = p.advance(1, true, Repeat::Off) {
            heard.push(x.clone());
            p.path = Some(x);
        }
        assert_eq!(heard, [a.clone(), b.clone(), q[2].clone(), q[3].clone()]);
        // Terug vanuit een gekozen liedje: naar waar de lijst was.
        p.path = Some(q[1].clone());
        p.later = vec![a.clone()];
        p.path = p.advance(1, false, Repeat::Off);
        assert_eq!(p.path, Some(a.clone()));
        assert_eq!(p.advance(-1, false, Repeat::Off), Some(q[1].clone()));
        // Eén liedje herhalen gaat vanzelf niet naar de rij; zelf op volgende drukken wel.
        p.later = vec![b.clone()];
        p.path = Some(q[0].clone());
        assert_eq!(p.upcoming(1, true, Repeat::One), Some((q[0].clone(), false)));
        assert_eq!(p.upcoming(1, false, Repeat::One), Some((b, true)));
        // Een korte lijst die rondgaat blijft niet eindeloos doorlopen.
        p.later.clear();
        assert_eq!(p.coming(20, Repeat::All).len(), 4);
    }

    #[test]
    fn next_and_previous_follow_the_list_and_repeat() {
        let q = paths(3);
        let next = |cur: usize, dir, auto, r| neighbour(&q, Some(&q[cur]), dir, auto, r);
        assert_eq!(next(0, 1, false, Repeat::Off), Some(q[1].clone()));
        assert_eq!(next(0, -1, false, Repeat::Off), Some(q[2].clone()), "zelf terug: rond");
        assert_eq!(next(2, 1, true, Repeat::Off), None, "na het laatste liedje stopt het");
        assert_eq!(next(2, 1, true, Repeat::All), Some(q[0].clone()));
        assert_eq!(next(1, 1, true, Repeat::One), Some(q[1].clone()));
        assert_eq!(next(1, 1, false, Repeat::One), Some(q[2].clone()), "zelf verder gaat wel door");
        assert_eq!(neighbour(&q, Some(Path::new("weg.mp3")), 1, true, Repeat::Off), Some(q[0].clone()));
        assert_eq!(neighbour(&[], None, 1, false, Repeat::Off), None);
    }

    #[test]
    fn shuffle_keeps_every_song_once_and_starts_with_the_current() {
        let q = paths(50);
        let s = shuffled(&q, Some(&q[7]), 12345);
        assert_eq!(s[0], q[7]);
        assert_ne!(s, q);
        let (mut a, mut b) = (s, q);
        a.sort();
        b.sort();
        assert_eq!(a, b);
        assert!(shuffled(&[], None, 1).is_empty());
    }

    #[test]
    fn music_bars_follow_the_pitch_and_go_dark_in_silence() {
        let rate = 48000;
        let tone = |hz: f32| -> Vec<f32> { (0..rate).flat_map(|i| [(i as f32 * hz * std::f32::consts::TAU / rate as f32).sin() * 0.5; 2]).collect() };
        for (hz, band) in [(60.0, 0), (1000.0, 4), (8000.0, 7)] {
            let mut m = Meter::default();
            m.update(&tone(hz), rate, 0.5, 1.0);
            let best = (0..8).max_by(|a, b| m.level[*a].total_cmp(&m.level[*b])).unwrap();
            assert_eq!(best, band, "{hz} Hz");
        }
        let mut m = Meter::default();
        m.update(&vec![0.0; 96000], rate, 0.5, 1.0);
        let mut f = Frame::default();
        m.draw(&mut f, Rgb::RED);
        assert!(Pad::all_grid().all(|p| f.get(p) == Rgb::BLACK), "stilte = donker");
        // Voorbij het einde van het liedje mag niets misgaan.
        m.update(&tone(100.0), rate, 99.0, 1.1);
    }
}
