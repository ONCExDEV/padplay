//! Samples: stukjes uit je liedjes knippen en op de pads zetten. Boven het liedje in sporen, onder de
//! Launchpad met het bord. Alles bewaart zichzelf.

use super::deck::{self, Facts, ShelfAct};
use super::pad_view::{self, PadOptions, PadState};
use super::shell::Undo;
use super::theme::{self, icon};
use super::{App, Tab};
use crate::audio::engine::{Due, GROUP_SAMPLES, OWNER_SAMPLES, PlayOpts, SLOT_NONE, SongBuffer};
use crate::audio::rack::{LaneScore, Piece, Score};
use crate::device::{Frame, Pad, PadEvent, Rgb};
use crate::mix::{Grid, Source, SourceCache};
use crate::samples::{self, Board, PadMode, SamplePad};
use crate::song::parts::Part;
use crate::util::fmt_time;
use crossbeam_channel::{Receiver, Sender, unbounded};
use eframe::egui::{self, Align2, CornerRadius, CursorIcon, FontId, Key, Modifiers, Rect, Sense, Stroke, Vec2, pos2};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Een gekozen stuk van het liedje.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Range {
    /// Rij in beeld (spoor), of 0 bij een liedje dat niet gesplitst is.
    lane: usize,
    from: f64,
    to: f64,
    /// Hoort bij deze pad: aan de randen trekken past de pad aan.
    pad: Option<Pad>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Grab {
    New { lane: usize, at: f64 },
    From,
    To,
    Playhead,
}

/// Een pad die klinkt.
#[derive(Clone, Copy, Debug)]
struct Ringing {
    from: Instant,
    secs: f64,
    looped: bool,
}

struct Row {
    id: String,
    name: String,
    pads: usize,
}

enum Made {
    Pad(u64, Result<SongBuffer, String>),
    Song(String, u32, Result<Vec<SongBuffer>, String>),
}

pub struct SamplesState {
    list: Option<Vec<Row>>,
    board: Board,
    /// Zoals het bord was na de vorige handeling.
    settled: Board,
    back: Vec<Board>,
    forward: Vec<Board>,
    page: usize,
    naming: Option<(String, String, bool)>,
    sel: Option<Pad>,
    range: Option<Range>,
    grab: Option<Grab>,
    mute: [bool; 4],
    solo: [bool; 4],
    /// Begin en breedte van wat je van het liedje ziet (seconden).
    view: (f64, f64),
    cursor: f64,
    /// Liedje dat het bord mag vullen zodra het gesplitst is.
    fill: Option<PathBuf>,
    /// Geluid van de pads, op inhoud.
    sounds: HashMap<u64, Option<SongBuffer>>,
    /// Sporen van het open liedje: (sleutel, samplefrequentie, buffers).
    song: Option<(String, u32, Vec<SongBuffer>)>,
    song_busy: Option<String>,
    score: Option<u64>,
    playing: bool,
    started: Instant,
    /// Alleen het gekozen stuk, steeds opnieuw.
    audition: bool,
    ringing: HashMap<Pad, Ringing>,
    pads: PadState,
    tx: Sender<Made>,
    rx: Receiver<Made>,
}

impl Default for SamplesState {
    fn default() -> Self {
        let (tx, rx) = unbounded();
        Self {
            list: None,
            board: Board::default(),
            settled: Board::default(),
            back: Vec::new(),
            forward: Vec::new(),
            page: 0,
            naming: None,
            sel: None,
            range: None,
            grab: None,
            mute: [false; 4],
            solo: [false; 4],
            view: (0.0, 30.0),
            cursor: 0.0,
            fill: None,
            sounds: HashMap::new(),
            song: None,
            song_busy: None,
            score: None,
            playing: false,
            started: Instant::now(),
            audition: false,
            ringing: HashMap::new(),
            pads: PadState::default(),
            tx,
            rx,
        }
    }
}

fn sound_id(p: &SamplePad, rate: u32) -> u64 {
    crate::util::fnv1a(format!("{}|{:.5}|{:.5}|{:.2}|{}|{rate}", p.source.id(), p.start, p.end, p.pitch, p.reverse).as_bytes())
}

/// Elke pad heeft zijn eigen groep, zodat hij los te stoppen is.
fn group(p: Pad) -> u8 {
    GROUP_SAMPLES + (p.x - 1) + (p.y - 1) * 8
}

/// Welke stapgrootte (tellen) past bij deze zoom.
fn snap_step(px_per_beat: f64) -> f64 {
    [0.25, 0.5, 1.0, 4.0].into_iter().find(|s| s * px_per_beat >= 14.0).unwrap_or(4.0)
}

fn snapped(grid: Option<&Grid>, t: f64, step: f64) -> f64 {
    grid.map_or(t, |g| g.time((g.beat(t) / step).round() * step))
}

impl SamplesState {
    fn audible(&self, lane: usize) -> bool {
        !self.mute[lane] && (self.solo[lane] || !self.solo.iter().any(|s| *s))
    }

    /// Het geluid van een pad, als het al uitgeknipt is; begint er anders aan.
    fn sound(&mut self, p: &SamplePad, rate: u32, cache: &SourceCache, ctx: &egui::Context) -> Option<SongBuffer> {
        let id = sound_id(p, rate);
        if let Some(b) = self.sounds.get(&id) {
            return b.clone();
        }
        self.sounds.insert(id, None);
        let (tx, cache, ctx, p) = (self.tx.clone(), cache.clone(), ctx.clone(), p.clone());
        std::thread::spawn(move || {
            let _ = tx.send(Made::Pad(id, samples::render_pad(&p, &cache, rate).map_err(|e| format!("{e:#}"))));
            ctx.request_repaint();
        });
        None
    }

    fn open(&mut self, b: Board) {
        self.settled = b.clone();
        self.board = b;
        self.back.clear();
        self.forward.clear();
        self.sel = None;
        self.range = None;
        self.fill = None;
        self.cursor = 0.0;
        self.view = (0.0, 30.0);
        self.score = None;
    }
}

impl SamplesState {
    pub fn board_id(&self) -> String {
        self.board.id.clone()
    }

    pub fn board_name(&self) -> String {
        self.board.name.clone()
    }
}

impl App {
    fn samples_facts(&mut self) -> Option<Arc<Facts>> {
        let (_, path, title) = self.samples.board.song.clone()?;
        let ctx = self.ctx.clone();
        self.deck.facts(&ctx, &path, &title)
    }

    pub(super) fn samples_song_failed(&mut self, path: &Path) {
        if self.samples.board.song.as_ref().is_some_and(|s| s.1 == path) {
            self.samples.board.song = None;
        }
    }

    /// Hoort de Launchpad bij het bord?
    pub(super) fn samples_owns_device(&self) -> bool {
        self.tab == Tab::Samples
    }

    /// Elke frame: geluid klaarzetten, bewaren en volgen wat er klinkt.
    pub(super) fn samples_tick(&mut self) {
        if self.tab != Tab::Samples {
            if self.samples.playing || !self.samples.ringing.is_empty() {
                self.samples_silence();
            }
            return;
        }
        if self.samples.list.is_none() {
            self.samples_refresh();
            if self.samples.board.id.is_empty() {
                let last = self.cfg.last_board.clone().and_then(|id| samples::load(&id)).or_else(|| samples::load(&self.samples.list.as_ref()?.first()?.id));
                self.samples.open(last.unwrap_or_else(|| Board::fresh("Nieuw bord")));
                // Nog niets: begin bij de liedjes.
                self.samples.page = usize::from(self.samples.board.song.is_none() && self.samples.board.pads.is_empty());
            }
        }
        let news: Vec<Made> = self.samples.rx.try_iter().collect();
        for m in news {
            match m {
                Made::Pad(id, Ok(b)) => {
                    self.samples.sounds.insert(id, Some(b));
                }
                Made::Pad(id, Err(e)) => {
                    // Leeg laten staan, anders wordt het elke keer opnieuw geprobeerd.
                    self.samples.sounds.insert(id, Some(Arc::default()));
                    self.toast_bad(format!("Een pad blijft stil: {e}"));
                }
                Made::Song(key, rate, r) => {
                    self.samples.song_busy = None;
                    match r {
                        Ok(b) => {
                            self.samples.song = Some((key, rate, b));
                            self.samples.score = None;
                        }
                        Err(e) => {
                            self.samples.board.song = None;
                            self.toast_bad(format!("Het liedje kan niet afspelen: {e}"));
                        }
                    }
                }
            }
        }
        let rate = self.game.audio_rate();
        let ctx = self.ctx.clone();
        // Alle pads vast uitknippen, zodat drukken meteen klinkt.
        let want: Vec<SamplePad> = self.samples.board.pads.iter().filter(|p| !self.samples.sounds.contains_key(&sound_id(p, rate))).take(4).cloned().collect();
        let busy = self.samples.sounds.values().filter(|b| b.is_none()).count();
        if busy < 8 && !ctx.input(|i| i.pointer.any_down()) {
            for p in want {
                self.samples.sound(&p, rate, &self.deck.sources, &ctx);
            }
        }
        if self.samples.sounds.len() > 400 {
            let keep: Vec<u64> = self.samples.board.pads.iter().map(|p| sound_id(p, rate)).collect();
            self.samples.sounds.retain(|k, _| keep.contains(k));
        }
        self.samples.ringing.retain(|_, r| r.looped || r.from.elapsed().as_secs_f64() < r.secs);
        self.samples_song_tick(rate);
        // Net gesplitst: een leeg bord vult zichzelf.
        if let Some(f) = self.samples_facts()
            && f.info.is_some()
            && self.samples.fill.as_ref() == Some(&f.path)
        {
            self.samples.fill = None;
            if self.samples.board.pads.is_empty() {
                self.samples_fill(&f);
            }
        }
        // Na elke handeling: een stap terug bewaren en opslaan.
        let quiet = !ctx.input(|i| i.pointer.any_down()) && !theme::typing(&ctx);
        if quiet && self.samples.board != self.samples.settled {
            let old = std::mem::replace(&mut self.samples.settled, self.samples.board.clone());
            if old.id == self.samples.board.id && (old.pads != self.samples.board.pads) {
                self.samples.back.push(old);
                if self.samples.back.len() > 200 {
                    self.samples.back.remove(0);
                }
                self.samples.forward.clear();
            }
            self.samples_save();
        }
    }

    /// PadPlay gaat dicht: ook wat je net nog deed bewaren.
    pub(super) fn samples_close(&mut self) {
        if self.samples.board != self.samples.settled {
            self.samples_save();
        }
    }

    fn samples_save(&mut self) {
        let s = &mut self.samples;
        if s.board.id.is_empty() || s.board.pads.is_empty() && s.board.song.is_none() && !s.list.iter().flatten().any(|r| r.id == s.board.id) {
            return;
        }
        s.board.modified = crate::mix::now_secs();
        s.settled.modified = s.board.modified;
        if let Err(e) = samples::save(&s.board) {
            self.toast_bad(format!("Het bord kan niet bewaard worden: {e:#}"));
            return;
        }
        self.cfg.last_board = Some(self.samples.board.id.clone());
        // Een Looper-spoor dat dit bord gebruikt, klinkt voortaan zoals het nu is.
        self.looper_board_changed();
        self.samples_refresh();
    }

    fn samples_refresh(&mut self) {
        self.samples.list = Some(samples::list().into_iter().map(|b| Row { id: b.id, name: b.name, pads: b.pads.len() }).collect());
    }

    /// Alles opnieuw klaarzetten na een andere geluidsuitgang of verplaatste liedjes.
    pub(super) fn samples_reload(&mut self) {
        self.samples.sounds.clear();
        self.samples.song = None;
        self.samples.song_busy = None;
        self.samples.score = None;
        self.samples.playing = false;
        self.samples.ringing.clear();
        self.samples.list = None;
        if !self.samples.board.id.is_empty()
            && let Some(b) = samples::load(&self.samples.board.id)
        {
            self.samples.open(b);
        }
    }

    // ---------- het liedje ----------

    fn samples_song_tick(&mut self, rate: u32) {
        let Some(f) = self.samples_facts() else { return };
        let lanes: Vec<Vec<Part>> = if f.info.is_some() { Part::ALL.iter().map(|p| vec![*p]).collect() } else { vec![vec![]] };
        let loaded = self.samples.song.as_ref().is_some_and(|(k, r, b)| *k == f.key && *r == rate && b.len() == lanes.len());
        if !loaded {
            if self.samples.song_busy.as_ref() != Some(&f.key) {
                self.samples.song_busy = Some(f.key.clone());
                self.samples.song = None;
                let (tx, cache, ctx) = (self.samples.tx.clone(), self.deck.sources.clone(), self.ctx.clone());
                std::thread::spawn(move || {
                    let r = std::thread::scope(|s| {
                        let jobs: Vec<_> = lanes.iter().map(|p| (Source::song(&f.key, &f.path, p), cache.clone())).map(|(src, c)| s.spawn(move || c.get(&src, rate))).collect();
                        jobs.into_iter().map(|j| j.join().unwrap_or_else(|_| Err(anyhow::anyhow!("lezen mislukt")))).collect::<anyhow::Result<Vec<_>>>()
                    });
                    let _ = tx.send(Made::Song(f.key.clone(), rate, r.map_err(|e| format!("{e:#}"))));
                    ctx.request_repaint();
                });
            }
            return;
        }
        let Some(a) = &self.game.audio else { return };
        let s = &mut self.samples;
        let Some((_, _, bufs)) = &s.song else { return };
        // De partituur alleen opnieuw sturen als er iets aan veranderd is.
        let region = s.range.filter(|_| s.audition).map(|r| ((r.from * f64::from(rate)) as u64, (r.to * f64::from(rate)) as u64));
        let gains: Vec<f32> = (0..bufs.len())
            .map(|i| match (s.audition, s.range) {
                (true, Some(r)) if bufs.len() > 1 => f32::from(u8::from(r.lane == i)),
                _ if bufs.len() > 1 => f32::from(u8::from(s.audible(i))),
                _ => 1.0,
            })
            .collect();
        let stamp = crate::util::fnv1a(format!("{region:?}{gains:?}{}", f.key).as_bytes());
        if s.score != Some(stamp) {
            s.score = Some(stamp);
            let end = bufs.iter().map(|b| b.len() as u64 / 2).max().unwrap_or(0);
            let lanes = bufs
                .iter()
                .zip(&gains)
                .map(|(b, g)| LaneScore { gain: *g, pieces: vec![Piece { buf: b.clone(), start: 0, len: end, from: 0, period: 0, fade_in: 0, fade_out: 0, gain: 1.0 }], ..Default::default() })
                .collect();
            a.rack_score(Arc::new(Score { lanes, region, arrangement: true, end, ..Default::default() }));
        }
        if s.playing {
            if let Some(p) = a.remote().rack_at(Instant::now()) {
                s.cursor = (p.max(0.0) / f64::from(rate)).min(f.duration);
                // Meeschuiven met de muziek.
                if s.grab.is_none() && (s.cursor < s.view.0 || s.cursor > s.view.0 + s.view.1 * 0.92) && !s.audition {
                    s.view.0 = s.cursor - s.view.1 * 0.08;
                }
            } else if s.started.elapsed() > Duration::from_millis(400) {
                // Uit zichzelf gestopt (einde van het liedje).
                s.playing = false;
                s.audition = false;
            }
        }
    }

    fn samples_play(&mut self, on: bool, audition: bool) {
        let rate = f64::from(self.game.audio_rate());
        let s = &mut self.samples;
        if on && (s.song.is_none() || audition && s.range.is_none()) {
            return;
        }
        s.playing = on;
        s.started = Instant::now();
        s.audition = on && audition;
        s.score = None;
        self.samples_song_tick(rate as u32);
        let s = &mut self.samples;
        if let Some(a) = &self.game.audio {
            if on {
                let from = match s.range {
                    Some(r) if audition => r.from,
                    _ => s.cursor,
                };
                a.rack_clear();
                a.rack_play((from * rate) as u64);
            } else {
                a.rack_stop();
            }
        }
    }

    /// Alles stil: het liedje en de pads.
    /// Tempo van het open liedje.
    pub(super) fn samples_bpm(&self) -> Option<f64> {
        let path = &self.samples.board.song.as_ref()?.1;
        self.deck.known(path)?.grid.as_ref().map(|g| g.bpm)
    }

    pub(super) fn samples_silence(&mut self) {
        if self.samples.playing {
            self.samples.playing = false;
            self.samples.audition = false;
            if let Some(a) = &self.game.audio {
                a.rack_stop();
            }
        }
        if let Some(a) = &self.game.audio {
            a.cancel_owner(OWNER_SAMPLES);
            for p in self.samples.ringing.keys() {
                a.release(group(*p), 0.03);
            }
        }
        self.samples.ringing.clear();
        self.samples.score = None;
    }

    fn samples_open_song(&mut self, path: &Path, title: &str) {
        let key = crate::util::file_key(path);
        self.samples_play(false, false);
        let s = &mut self.samples;
        if s.board.pads.is_empty() && (s.board.song.is_none() || s.board.name == s.board.song.as_ref().map(|x| x.2.clone()).unwrap_or_default()) {
            s.board.name = title.to_string();
        }
        s.board.song = Some((key, path.to_path_buf(), title.to_string()));
        s.range = None;
        s.cursor = 0.0;
        s.view = (0.0, 30.0);
        s.song = None;
        s.score = None;
        (s.mute, s.solo) = ([false; 4], [false; 4]);
        s.fill = Some(path.to_path_buf());
    }

    /// Het bord vullen met alles wat PadPlay in het liedje vindt. Staat er al iets op, dan komt het op
    /// een nieuw bord.
    fn samples_fill(&mut self, f: &Facts) {
        let Some(info) = &f.info else { return };
        let pads = samples::auto_pads(&f.key, &f.path, info, &f.analysis);
        if pads.is_empty() {
            self.toast_info("Geen duidelijke stukken gevonden. Kies zelf een stuk in de golfvorm.");
            return;
        }
        let n = pads.len();
        if self.samples.board.pads.is_empty() {
            self.samples.board.pads = pads;
        } else {
            self.samples_save();
            let mut b = Board::fresh(f.title.clone());
            b.song = Some((f.key.clone(), f.path.clone(), f.title.clone()));
            b.pads = pads;
            self.samples.open(b);
            self.samples_save();
        }
        self.toast_good(format!("{n} pads gevuld uit '{}'", f.title));
    }

    // ---------- pads ----------

    /// Een pad van de Launchpad of het scherm.
    pub(super) fn samples_event(&mut self, ev: PadEvent) {
        if ev.pad.is_grid() {
            return if ev.pressed { self.samples_press(ev.pad, ev.velocity) } else { self.samples_release(ev.pad) };
        }
        if let Some(i @ 0..=6) = ev.pad.right_index() {
            return self.perform_button(i as usize, ev.pressed);
        }
        if !ev.pressed {
            return;
        }
        match (ev.pad.top_index(), ev.pad.right_index()) {
            // De eerste vier knoppen: sporen van het liedje aan en uit.
            (Some(i @ 0..=3), _) if self.samples.song.as_ref().is_some_and(|s| s.2.len() > 1) => self.samples.mute[i as usize] ^= true,
            (Some(7), _) => self.samples_play(!self.samples.playing, false),
            (_, Some(7)) => self.samples_silence(),
            _ => {}
        }
    }

    fn samples_press(&mut self, pad: Pad, velocity: u8) {
        let Some(i) = self.samples.board.at(pad) else {
            // Een stuk gekozen en dan een lege pad: daar komt het.
            if self.samples.range.is_some_and(|r| r.pad.is_none()) {
                self.samples_place(pad);
            }
            return;
        };
        let rate = self.game.audio_rate();
        let p = self.samples.board.pads[i].clone();
        let running = self.samples.ringing.get(&pad).is_some_and(|r| r.looped);
        let Some(a) = &self.game.audio else { return };
        if p.mode == PadMode::Loop && running {
            a.cancel_owner(OWNER_SAMPLES);
            a.release(group(pad), 0.02);
            self.samples.ringing.remove(&pad);
            return;
        }
        let ctx = self.ctx.clone();
        let Some(buf) = self.samples.sound(&p, rate, &self.deck.sources, &ctx) else { return };
        // Loops die samen klinken beginnen op dezelfde maat.
        let now = Instant::now();
        let start = if p.mode == PadMode::Loop { self.samples_next_bar(now) } else { now };
        if p.choke > 0 {
            let rest: Vec<Pad> = self.samples.board.pads.iter().filter(|o| o.choke == p.choke && o.pad != pad).map(|o| o.pad).collect();
            for o in rest {
                if self.samples.ringing.remove(&o).is_some() {
                    a.at(start, OWNER_SAMPLES, Due::Release(group(o), 0.01));
                }
            }
        }
        let frames = buf.len() / 2;
        // Hard aanslaan klinkt harder, maar nooit onhoorbaar zacht.
        let gain = p.gain * (0.45 + 0.55 * f32::from(velocity.max(1)) / 127.0).min(1.0);
        let o = PlayOpts { slot: SLOT_NONE, start: 0, end: frames, gain, choke: Some(group(pad)), group: group(pad), looped: p.mode == PadMode::Loop, main: false, bus: 0, join: 0 };
        if start <= now {
            a.play_buffer(buf, o);
        } else {
            a.at(start, OWNER_SAMPLES, Due::Play(o, Some(buf)));
        }
        self.samples.ringing.insert(pad, Ringing { from: start, secs: frames as f64 / f64::from(rate), looped: p.mode == PadMode::Loop });
    }

    /// Wanneer een loop begint: op de volgende maat van wat er al loopt, anders meteen.
    fn samples_next_bar(&self, now: Instant) -> Instant {
        let bar = |p: &SamplePad| match &p.source {
            Source::Song { path, .. } => self.deck.known(path).and_then(|f| f.grid.as_ref().map(|g| 240.0 / g.bpm)).unwrap_or(p.end - p.start),
            Source::File { .. } => p.end - p.start,
        };
        let first = self.samples.ringing.iter().filter(|(_, r)| r.looped).min_by_key(|(_, r)| r.from);
        let Some((bar, from)) = first.and_then(|(pad, r)| Some((bar(&self.samples.board.pads[self.samples.board.at(*pad)?]), r.from))) else { return now };
        if bar < 0.1 || from > now {
            return from.max(now);
        }
        let t = now.duration_since(from).as_secs_f64();
        let into = t.rem_euclid(bar);
        // Een tikje te laat gedrukt: dan hoort hij nog bij deze maat.
        if into < 0.06 { now } else { now + Duration::from_secs_f64(bar - into) }
    }

    fn samples_release(&mut self, pad: Pad) {
        let Some(p) = self.samples.board.at(pad).map(|i| &self.samples.board.pads[i]) else { return };
        if p.mode == PadMode::Hold
            && self.samples.ringing.remove(&pad).is_some()
            && let Some(a) = &self.game.audio
        {
            a.release(group(pad), 0.06);
        }
    }

    /// Het gekozen stuk op een pad zetten.
    fn samples_place(&mut self, pad: Pad) {
        let (Some(r), Some(f)) = (self.samples.range, self.samples_facts()) else { return };
        let part = f.info.as_ref().map(|_| Part::ALL[r.lane.min(3)]);
        let bars = f.grid.as_ref().map_or(0.0, |g| (g.beat(r.to) - g.beat(r.from)) / 4.0);
        // Hele maten herhaal je meestal, losse klappen niet.
        let whole = bars >= 0.99 && (bars - bars.round()).abs() < 0.02;
        let mode = if whole && matches!(part, Some(Part::Drums | Part::Bass)) {
            PadMode::Loop
        } else if r.to - r.from < 0.6 {
            PadMode::Once
        } else {
            PadMode::Hold
        };
        let name = part.map_or("Stuk", Part::name);
        let n = self.samples.board.pads.iter().filter(|p| p.name.starts_with(name)).count() + 1;
        let p = SamplePad {
            pad,
            name: format!("{name} {n}"),
            color: part.map_or(Rgb::new(90, 130, 255), samples::part_color),
            source: Source::song(&f.key, &f.path, part.as_slice()),
            start: r.from,
            end: r.to.min(r.from + samples::MAX_SECS),
            gain: 1.0,
            pitch: 0.0,
            mode,
            choke: 0,
            reverse: false,
        };
        self.samples.board.put(p);
        self.samples.sel = Some(pad);
        self.samples.range = Some(Range { pad: Some(pad), ..r });
    }

    fn samples_select(&mut self, pad: Option<Pad>) {
        self.samples.sel = pad;
        let p = pad.and_then(|p| self.samples.board.at(p)).map(|i| self.samples.board.pads[i].clone());
        let open = self.samples.board.song.as_ref().map(|s| s.0.clone());
        let s = &mut self.samples;
        // Laat in het liedje zien waar deze pad vandaan komt.
        s.range = match (&p, open) {
            (Some(SamplePad { source: Source::Song { key, parts, .. }, start, end, pad, .. }), Some(o)) if *key == o => {
                let lane = parts.first().and_then(|x| Part::ALL.iter().position(|y| x == y)).unwrap_or(0);
                if *start < s.view.0 || *end > s.view.0 + s.view.1 {
                    s.view.1 = s.view.1.max((end - start) * 1.5);
                    s.view.0 = (start + end) / 2.0 - s.view.1 / 2.0;
                }
                Some(Range { lane, from: *start, to: *end, pad: Some(*pad) })
            }
            _ => s.range.filter(|r| r.pad.is_none() && p.is_none()),
        };
    }

    fn samples_remove(&mut self, pad: Pad) {
        if let Some(a) = &self.game.audio {
            a.release(group(pad), 0.02);
        }
        self.samples.ringing.remove(&pad);
        self.samples.board.pads.retain(|p| p.pad != pad);
        if self.samples.sel == Some(pad) {
            self.samples_select(None);
            self.samples.range = None;
        }
    }

    fn samples_undo(&mut self, redo: bool) {
        let s = &mut self.samples;
        let (from, to) = if redo { (&mut s.forward, &mut s.back) } else { (&mut s.back, &mut s.forward) };
        let Some(b) = from.pop() else { return };
        // Alleen de pads gaan terug; welk liedje open staat blijft.
        let now = s.board.clone();
        s.board.pads = b.pads;
        s.settled = s.board.clone();
        to.push(now);
        s.range = None;
        if s.sel.is_some_and(|p| s.board.at(p).is_none()) {
            s.sel = None;
        }
        self.samples_save();
    }

    /// Geluidsbestanden op vrije pads zetten.
    pub(super) fn samples_add_files(&mut self, files: &[PathBuf]) {
        let rate = self.game.audio_rate();
        let mut n = 0;
        for path in files.iter().filter(|p| crate::audio::is_audio_file(p)) {
            let source = Source::File { path: path.clone() };
            let secs = match self.deck.sources.get(&source, rate) {
                Ok(b) => b.len() as f64 / 2.0 / f64::from(rate),
                Err(e) => {
                    self.toast_bad(format!("Kan dit niet openen: {e:#}"));
                    continue;
                }
            };
            let Some(pad) = self.samples.board.free() else {
                self.toast_info("Alle pads zijn bezet");
                break;
            };
            let name = path.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
            self.samples.board.put(SamplePad {
                pad,
                name,
                color: Rgb::new(255, 185, 30),
                source,
                start: 0.0,
                end: secs.min(samples::MAX_SECS),
                gain: 1.0,
                pitch: 0.0,
                mode: PadMode::Once,
                choke: 0,
                reverse: false,
            });
            self.samples.sel = Some(pad);
            n += 1;
        }
        if n > 0 {
            self.toast_good(if n == 1 { "Op een pad gezet".to_string() } else { format!("{n} bestanden op pads gezet") });
        }
    }

    // ---------- lichten ----------

    pub(super) fn samples_frame(&self, now: f64) -> Frame {
        let mut f = Frame::default();
        let s = &self.samples;
        let at = Instant::now();
        for p in &s.board.pads {
            let k = match s.ringing.get(&p.pad) {
                // Wacht op de maat: knipperen.
                Some(r) if r.from > at => 0.25 + 0.75 * f32::from(u8::from((now * 5.0).fract() < 0.5)),
                Some(r) if r.looped => {
                    let t = at.duration_since(r.from).as_secs_f64() / r.secs.max(0.05);
                    0.65 + 0.35 * (1.0 - (t * 4.0).fract() as f32)
                }
                Some(_) => 1.0,
                None => 0.16,
            };
            f.set(p.pad, p.color.scale(k));
        }
        if s.song.as_ref().is_some_and(|x| x.2.len() > 1) {
            for (i, part) in Part::ALL.into_iter().enumerate() {
                f.set(Pad::top(i as u8), samples::part_color(part).scale(if s.audible(i) { 0.9 } else { 0.12 }));
            }
        }
        if s.song.is_some() {
            f.set(Pad::top(7), Rgb::new(40, 220, 110).scale(if s.playing { 1.0 } else { 0.2 }));
        }
        self.perform_column(&mut f, 7);
        if !s.ringing.is_empty() || s.playing {
            f.set(Pad::right(7), Rgb::new(255, 60, 60).scale(0.6));
        }
        f
    }

    // ---------- toetsen ----------

    pub(super) fn samples_key(&mut self, key: Key, m: Modifiers) -> bool {
        match key {
            Key::Space => self.samples_play(!self.samples.playing, false),
            Key::Enter => self.samples_play(!self.samples.audition, true),
            Key::Z if m.command && !m.shift => self.samples_undo(false),
            Key::Z | Key::Y if m.command => self.samples_undo(true),
            Key::Delete | Key::Backspace => {
                if let Some(p) = self.samples.sel {
                    self.samples_remove(p);
                }
            }
            Key::Escape => {
                self.samples_silence();
                self.samples.range = None;
                self.samples.sel = None;
            }
            _ => return false,
        }
        true
    }

    // ---------- scherm ----------

    pub(super) fn samples_browser(&mut self, ui: &mut egui::Ui) {
        if let Some(i) = theme::split_tabs(ui, &["Borden", "Liedjes"], self.samples.page) {
            self.samples.page = i;
        }
        ui.add_space(8.0);
        if self.samples.page == 1 {
            let cur = self.samples.board.song.as_ref().map(|s| s.1.clone());
            if let Some(ShelfAct::Open(i)) = self.song_shelf(ui, cur.as_deref(), false) {
                let t = self.library.tracks[i].clone();
                self.samples_open_song(&t.path, &t.title);
            }
            return;
        }
        if theme::browser_heading_action(ui, "Borden", icon::ADD, "Nieuw bord") {
            self.samples_save();
            self.samples_silence();
            self.samples.open(Board::fresh("Nieuw bord"));
            self.samples_save();
            self.samples.page = 1;
        }
        let Some(rows) = self.samples.list.take() else { return };
        if rows.is_empty() {
            ui.horizontal(|ui| {
                ui.add_space(8.0);
                ui.add(egui::Label::new(theme::small_label("Kies bij Liedjes een nummer. PadPlay knipt het voor je in stukken.")).wrap());
            });
        }
        let (mut open, mut copy, mut delete) = (None, None, None);
        egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            for r in &rows {
                if let Some((id, text, fresh)) = &mut self.samples.naming
                    && *id == r.id
                {
                    let done = theme::name_field(ui, icon::GRID, text, fresh);
                    if done != theme::Naming::Busy {
                        let (id, text, _) = self.samples.naming.take().unwrap();
                        if done == theme::Naming::Done && !text.trim().is_empty() {
                            self.samples_rename(&id, text.trim());
                        }
                    }
                    continue;
                }
                let on = r.id == self.samples.board.id;
                let resp = theme::browser_row(ui, icon::GRID, &r.name, Some(r.pads), on);
                if resp.double_clicked() {
                    self.samples.naming = Some((r.id.clone(), r.name.clone(), true));
                } else if resp.clicked() && !on {
                    open = Some(r.id.clone());
                }
                resp.context_menu(|ui| {
                    if ui.button(theme::icon_text(icon::EDIT, "Naam wijzigen")).clicked() {
                        self.samples.naming = Some((r.id.clone(), r.name.clone(), true));
                    }
                    if ui.button(theme::icon_text(icon::COPY, "Kopie maken")).clicked() {
                        copy = Some(r.id.clone());
                    }
                    if ui.button(theme::icon_text(icon::DELETE, "Verwijderen")).clicked() {
                        delete = Some((r.id.clone(), r.name.clone()));
                    }
                });
            }
        });
        if self.samples.list.is_none() {
            self.samples.list = Some(rows);
        }
        if let Some(b) = open.and_then(|id| samples::load(&id)) {
            self.samples_silence();
            self.samples.open(b);
            self.cfg.last_board = Some(self.samples.board.id.clone());
        }
        if let Some(mut b) = copy.and_then(|id| samples::load(&id)) {
            b.id = crate::mix::new_id();
            b.name = format!("{} (kopie)", b.name);
            self.samples_silence();
            self.samples.open(b);
            self.samples_save();
        }
        if let Some((id, name)) = delete {
            samples::trash(&id);
            self.samples_refresh();
            if self.samples.board.id == id {
                self.samples_silence();
                let next = self.samples.list.iter().flatten().next().and_then(|r| samples::load(&r.id));
                self.samples.open(next.unwrap_or_else(|| Board::fresh("Nieuw bord")));
            }
            self.toast_undo(format!("Bord '{name}' verwijderd"), Undo::Board(id));
        }
    }

    pub(super) fn samples_restored(&mut self, id: &str) {
        samples::restore(id);
        self.samples_refresh();
        if let Some(b) = samples::load(id) {
            self.samples_silence();
            self.samples.open(b);
        }
    }

    fn samples_rename(&mut self, id: &str, name: &str) {
        if self.samples.board.id == id {
            self.samples.board.name = name.to_string();
            self.samples_save();
        } else if let Some(mut b) = samples::load(id) {
            b.name = name.to_string();
            let _ = samples::save(&b);
            self.samples_refresh();
        }
    }

    pub(super) fn samples_view(&mut self, ui: &mut egui::Ui) {
        let facts = self.samples_facts();
        let title = self.samples.board.name.clone();
        let sub = match self.samples.board.pads.len() {
            0 => String::new(),
            1 => "1 pad".to_string(),
            n => format!("{n} pads"),
        };
        let mut fill = false;
        theme::toolbar(ui, &title, &sub, |ui| {
            let (undo, redo) = (!self.samples.back.is_empty(), !self.samples.forward.is_empty());
            if ui.add_enabled_ui(redo, |ui| theme::icon_button_sized(ui, icon::REDO, "Opnieuw (Ctrl+Y)", theme::CONTROL_H, false)).inner.clicked() {
                self.samples_undo(true);
            }
            if ui.add_enabled_ui(undo, |ui| theme::icon_button_sized(ui, icon::UNDO, "Ongedaan maken (Ctrl+Z)", theme::CONTROL_H, false)).inner.clicked() {
                self.samples_undo(false);
            }
            if !self.samples.board.pads.is_empty() && theme::button(ui, icon::LOOP, "Naar de Looper").on_hover_text("Dit bord als spoor in de Looper gebruiken").clicked() {
                self.samples_to_looper();
            }
            if facts.as_ref().is_some_and(|f| f.info.is_some()) {
                let again = !self.samples.board.pads.is_empty();
                let tip = if again { "Een nieuw bord met alle drums, loops, zang en melodie uit dit liedje" } else { "Alle drums, loops, zang en melodie uit dit liedje op de pads zetten" };
                fill = theme::button(ui, icon::BOLT, if again { "Nieuw bord vullen" } else { "Bord vullen" }).on_hover_text(tip).clicked();
            }
        });
        ui.add_space(12.0);
        if fill && let Some(f) = &facts {
            self.samples_fill(f);
        }
        match &facts {
            Some(f) => self.samples_song_view(ui, f),
            None if self.samples.board.song.is_some() => {
                ui.horizontal(|ui| {
                    ui.add(egui::Spinner::new().size(16.0).color(theme::MUTED()));
                    ui.label(theme::small_label("Liedje openen…"));
                });
            }
            None if self.samples.board.pads.is_empty() => {
                theme::empty_hint(ui, icon::CUT, "Kies een liedje", "Links bij Liedjes. Daarna splits je het in drums, bas, zang en de rest, en staan de stukken op je pads.");
                return;
            }
            None => {}
        }
        ui.add_space(12.0);
        self.samples_board_view(ui);
    }

    /// Het liedje in sporen, met de bediening erboven.
    fn samples_song_view(&mut self, ui: &mut egui::Ui, f: &Facts) {
        let split = f.info.is_some();
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            let ready = self.samples.song.is_some();
            if ready {
                if deck::play_button(ui, self.samples.playing, if self.samples.playing { "Stop (spatie)" } else { "Liedje afspelen (spatie)" }) {
                    self.samples_play(!self.samples.playing, false);
                }
            } else {
                ui.add(egui::Spinner::new().size(18.0).color(theme::MUTED()));
            }
            let (r, _) = ui.allocate_exact_size(Vec2::new(86.0, 32.0), Sense::hover());
            ui.painter().text(r.left_center(), Align2::LEFT_CENTER, format!("{} / {}", fmt_time(self.samples.cursor), fmt_time(f.duration)), FontId::monospace(11.5), theme::MUTED());
            let mut about = vec![f.title.clone()];
            if let Some(g) = &f.grid {
                about.push(format!("{:.0} BPM", g.bpm));
            }
            if let Some(k) = f.tone {
                about.push(k.name());
            }
            let about = about.join(" · ");
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if let Some(r) = self.samples.range {
                    if r.pad.is_none() && theme::primary_button(ui, icon::ADD, "Op een pad").on_hover_text("Op de eerste vrije pad, of druk zelf op een lege pad").clicked() {
                        match self.samples.board.free() {
                            Some(p) => self.samples_place(p),
                            None => self.toast_info("Alle pads zijn bezet"),
                        }
                    }
                    let on = self.samples.audition;
                    if theme::button(ui, if on { icon::STOP } else { icon::PLAY }, "Beluisteren").on_hover_text("Alleen dit stuk, steeds opnieuw (Enter)").clicked() {
                        self.samples_play(!on, true);
                    }
                    let len = match &f.grid {
                        Some(g) => {
                            let beats = g.beat(r.to) - g.beat(r.from);
                            let bars = beats / 4.0;
                            if bars >= 0.99 && (bars - bars.round()).abs() < 0.02 {
                                if bars < 1.5 { "1 maat".to_string() } else { format!("{bars:.0} maten") }
                            } else {
                                format!("{:.2} s", r.to - r.from)
                            }
                        }
                        None => format!("{:.2} s", r.to - r.from),
                    };
                    ui.label(theme::small_label(len));
                } else if !split {
                    self.split_control(ui, &f.path, &f.title);
                }
                ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                    let w = ui.available_width();
                    let font = FontId::proportional(12.5);
                    let t = super::library::fit(ui, &about, &font, w);
                    ui.label(egui::RichText::new(t).font(font).color(theme::MUTED()));
                });
            });
        });
        ui.add_space(8.0);
        // Hoe hoger het venster, hoe hoger de sporen.
        let tall = ui.available_height() > 560.0;
        self.samples_lanes(
            ui,
            f,
            if !split {
                76.0
            } else if tall {
                42.0
            } else {
                33.0
            },
        );
    }

    fn samples_lanes(&mut self, ui: &mut egui::Ui, f: &Facts, h: f32) {
        const HEAD: f32 = 92.0;
        const RULER: f32 = 18.0;
        let split = f.info.is_some();
        let n = if split { 4 } else { 1 };
        let (all, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), RULER + n as f32 * (h + 2.0)), Sense::hover());
        let area = Rect::from_min_max(pos2(all.left() + HEAD, all.top()), all.max);
        let lanes = Rect::from_min_max(pos2(area.left(), area.top() + RULER), area.max);
        // Zoom binnen de perken houden.
        let s = &mut self.samples;
        s.view.1 = s.view.1.clamp(0.5, f.duration.max(1.0));
        s.view.0 = s.view.0.clamp(0.0, (f.duration - s.view.1).max(0.0));
        let resp = ui.interact(area, ui.scope_id().with("sample_lanes"), Sense::click_and_drag());
        if let Some(p) = resp.hover_pos() {
            let (d, zoom) = ui.input(|i| (i.smooth_scroll_delta(), i.zoom_delta()));
            let at = s.view.0 + f64::from((p.x - area.left()) / area.width()) * s.view.1;
            let factor = if zoom != 1.0 { 1.0 / f64::from(zoom) } else { (-f64::from(d.y) * 0.004).exp() };
            if factor != 1.0 {
                s.view.1 = (s.view.1 * factor).clamp(0.5, f.duration.max(1.0));
                s.view.0 = (at - f64::from((p.x - area.left()) / area.width()) * s.view.1).clamp(0.0, (f.duration - s.view.1).max(0.0));
            }
            if d.x != 0.0 {
                s.view.0 = (s.view.0 - f64::from(d.x / area.width()) * s.view.1).clamp(0.0, (f.duration - s.view.1).max(0.0));
            }
        }
        let (v0, vw) = s.view;
        let x_of = |t: f64| area.left() + ((t - v0) / vw) as f32 * area.width();
        let t_of = |x: f32| v0 + f64::from((x - area.left()) / area.width()) * vw;
        let p = ui.painter_at(all);
        // Maatlijnen met nummers.
        p.rect_filled(lanes, CornerRadius::same(4), theme::PANEL());
        if let Some(g) = &f.grid {
            let px = f64::from(area.width()) / vw * 60.0 / g.bpm;
            let (a, b) = (g.beat(v0).floor() as i64, g.beat(v0 + vw).ceil() as i64);
            let every = [4, 16, 32, 64, 128].into_iter().find(|k| f64::from(*k) * px >= 34.0).unwrap_or(256);
            for k in a..=b {
                let bar = k.rem_euclid(4) == 0;
                if !bar && px < 12.0 || bar && 4.0 * px < 6.0 && k.rem_euclid(i64::from(every)) != 0 {
                    continue;
                }
                let x = x_of(g.time(k as f64));
                p.vline(x, lanes.y_range(), Stroke::new(1.0, if bar { theme::BORDER_STRONG() } else { theme::BORDER() }));
                if k >= 0 && k.rem_euclid(i64::from(every)) == 0 {
                    p.text(pos2(x + 3.0, area.top() + RULER / 2.0), Align2::LEFT_CENTER, format!("{}", k / 4 + 1), FontId::proportional(10.0), theme::FAINT());
                }
            }
        }
        for i in 0..n {
            let r = Rect::from_min_size(pos2(lanes.left(), lanes.top() + i as f32 * (h + 2.0)), Vec2::new(lanes.width(), h));
            let part = split.then(|| Part::ALL[i]);
            let col = part.map_or(theme::ACCENT(), |x| theme::led(samples::part_color(x)));
            let heard = !split || self.samples.audible(i);
            if i > 0 {
                p.hline(r.x_range(), r.top() - 1.0, Stroke::new(1.0, theme::BG()));
            }
            deck::paint_wave(
                &p.with_clip_rect(r.intersect(p.clip_rect())),
                r.shrink2(Vec2::new(0.0, 3.0)),
                if heard { col.gamma_multiply(0.85) } else { theme::FAINT().gamma_multiply(0.5) },
                |a, b| f.peak(part, t_of(a), t_of(b)),
            );
            // Kop: naam, dempen en solo.
            let head = Rect::from_min_max(pos2(all.left(), r.top()), pos2(area.left() - 6.0, r.bottom()));
            p.text(pos2(head.left() + 2.0, head.center().y), Align2::LEFT_CENTER, part.map_or("Liedje", Part::name), FontId::proportional(12.0), if heard { theme::TEXT() } else { theme::FAINT() });
            if split {
                let b = |k: f32| Rect::from_center_size(pos2(head.right() - 10.0 - k * 22.0, head.center().y), Vec2::splat(19.0));
                if deck::letter_button(ui, b(1.0), "M", self.samples.mute[i], theme::WARN, "Dempen") {
                    self.samples.mute[i] ^= true;
                }
                if deck::letter_button(ui, b(0.0), "S", self.samples.solo[i], theme::ACCENT(), "Alleen dit") {
                    self.samples.solo[i] ^= true;
                }
            }
        }
        // Waar de pads vandaan komen: een streepje onderin het spoor.
        for pad in &self.samples.board.pads {
            if let Source::Song { key, parts, .. } = &pad.source
                && *key == f.key
                && pad.end > v0
                && pad.start < v0 + vw
            {
                let i = if split { parts.first().and_then(|x| Part::ALL.iter().position(|y| x == y)).unwrap_or(0) } else { 0 };
                let y = lanes.top() + i as f32 * (h + 2.0) + h - 2.0;
                let r = Rect::from_min_max(pos2(x_of(pad.start).max(lanes.left()), y - 2.0), pos2(x_of(pad.end).min(lanes.right()), y));
                p.rect_filled(r, 1.0, theme::led(pad.color).gamma_multiply(if self.samples.sel == Some(pad.pad) { 1.0 } else { 0.45 }));
            }
        }
        // Het gekozen stuk.
        let lane_rect = |i: usize| Rect::from_min_size(pos2(lanes.left(), lanes.top() + i.min(n - 1) as f32 * (h + 2.0)), Vec2::new(lanes.width(), h));
        if let Some(r) = self.samples.range {
            let lr = lane_rect(r.lane);
            let sel = Rect::from_min_max(pos2(x_of(r.from), lr.top()), pos2(x_of(r.to), lr.bottom()));
            let p = p.with_clip_rect(lanes.intersect(p.clip_rect()));
            p.rect(sel, CornerRadius::same(3), theme::ACCENT().gamma_multiply(0.18), Stroke::new(1.5, theme::ACCENT()), egui::StrokeKind::Inside);
        }
        let x = x_of(self.samples.cursor);
        if x >= area.left() && x <= area.right() {
            p.vline(x, area.y_range(), Stroke::new(1.5, theme::TEXT()));
        }
        self.samples_grab(ui, f, &resp, area, lanes, h, n, &x_of, &t_of);
    }

    /// Muis in de sporen: een stuk kiezen, randen verslepen, de afspeelkop verzetten.
    #[allow(clippy::too_many_arguments)]
    fn samples_grab(&mut self, ui: &egui::Ui, f: &Facts, resp: &egui::Response, area: Rect, lanes: Rect, h: f32, n: usize, x_of: &dyn Fn(f64) -> f32, t_of: &dyn Fn(f32) -> f64) {
        let step = f.grid.as_ref().map_or(1.0, |g| snap_step(f64::from(area.width()) / self.samples.view.1 * 60.0 / g.bpm));
        let free = ui.input(|i| i.modifiers.alt);
        let snap = |t: f64| if free { t } else { snapped(f.grid.as_ref(), t, step) }.clamp(0.0, f.duration);
        let lane_at = |y: f32| (((y - lanes.top()) / (h + 2.0)).max(0.0) as usize).min(n - 1);
        let edge = |x: f32, y: f32| {
            let r = self.samples.range?;
            if lane_at(y) != r.lane.min(n - 1) || y < lanes.top() {
                return None;
            }
            let (a, b) = ((x - x_of(r.from)).abs(), (x - x_of(r.to)).abs());
            (a.min(b) < 6.0).then_some(if a < b { Grab::From } else { Grab::To })
        };
        if let Some(p) = resp.hover_pos() {
            ui.ctx().set_cursor_icon(if edge(p.x, p.y).is_some() {
                CursorIcon::ResizeHorizontal
            } else if p.y < lanes.top() {
                CursorIcon::Default
            } else {
                CursorIcon::Text
            });
        }
        if resp.drag_started()
            && let Some(p) = ui.input(|i| i.pointer.press_origin())
        {
            self.samples.grab = Some(match edge(p.x, p.y) {
                Some(g) => g,
                None if p.y < lanes.top() => Grab::Playhead,
                None => Grab::New { lane: lane_at(p.y), at: snap(t_of(p.x)) },
            });
        }
        if resp.dragged()
            && let (Some(g), Some(p)) = (self.samples.grab, resp.interact_pointer_pos())
        {
            let t = snap(t_of(p.x));
            match (g, &mut self.samples.range) {
                (Grab::New { lane, at }, r) => {
                    let (a, b) = (at.min(t), at.max(t));
                    if b - a > 0.02 {
                        *r = Some(Range { lane, from: a, to: b, pad: None });
                        self.samples.sel = None;
                    }
                }
                (Grab::From, Some(r)) if t < r.to - 0.02 => r.from = t,
                (Grab::To, Some(r)) if t > r.from + 0.02 => r.to = t,
                (Grab::Playhead, _) => self.samples_seek(t_of(p.x).clamp(0.0, f.duration)),
                _ => {}
            }
            // Hoort het stuk bij een pad, dan verandert die mee.
            if let Some(Range { from, to, pad: Some(pad), .. }) = self.samples.range
                && let Some(i) = self.samples.board.at(pad)
            {
                let p = &mut self.samples.board.pads[i];
                (p.start, p.end) = (from, to);
            }
        }
        if resp.drag_stopped() {
            self.samples.grab = None;
        }
        if resp.clicked()
            && let Some(p) = resp.interact_pointer_pos()
        {
            if self.samples.range.is_some_and(|r| p.y >= lanes.top() && (lane_at(p.y) != r.lane || t_of(p.x) < r.from || t_of(p.x) > r.to)) {
                self.samples.range = None;
                self.samples.sel = None;
                if self.samples.audition {
                    self.samples_play(false, false);
                }
            }
            self.samples_seek(t_of(p.x).clamp(0.0, f.duration));
        }
        if resp.double_clicked()
            && let (Some(p), Some(g)) = (resp.interact_pointer_pos(), &f.grid)
            && p.y >= lanes.top()
        {
            // Dubbelklik: de hele maat.
            let bar = (g.beat(t_of(p.x)) / 4.0).floor() * 4.0;
            self.samples.range = Some(Range { lane: lane_at(p.y), from: g.time(bar).max(0.0), to: g.time(bar + 4.0).min(f.duration), pad: None });
            self.samples.sel = None;
        }
    }

    fn samples_seek(&mut self, t: f64) {
        self.samples.cursor = t;
        if self.samples.playing
            && !self.samples.audition
            && let Some(a) = &self.game.audio
        {
            a.rack_play((t * f64::from(a.sample_rate)) as u64);
        }
    }

    /// Onderin: de Launchpad en de eigenschappen van de gekozen pad.
    fn samples_board_view(&mut self, ui: &mut egui::Ui) {
        let h = ui.available_height().max(200.0);
        let size = h.min(ui.available_width() * 0.56).min(620.0);
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 24.0;
            let frame = self.device_frame.clone();
            let names: HashMap<Pad, String> = self.samples.board.pads.iter().map(|p| (p.pad, p.name.clone())).collect();
            let selected: Vec<Pad> = self.samples.sel.into_iter().collect();
            let name = |p: Pad| names.get(&p).cloned();
            let opts = PadOptions { selected: &selected, pad_name: Some(&name), ..Default::default() };
            let r = pad_view::launchpad(ui, &frame, size, &mut self.samples.pads, &opts);
            for p in &r.pressed {
                self.samples_event(PadEvent { pad: *p, pressed: true, velocity: 110 });
                if p.is_grid() && self.samples.range.is_none_or(|r| r.pad.is_some()) {
                    let has = self.samples.board.at(*p).is_some();
                    self.samples_select(has.then_some(*p));
                }
            }
            for p in &r.released {
                self.samples_event(PadEvent { pad: *p, pressed: false, velocity: 0 });
            }
            if let Some((a, b)) = r.dragged.filter(|(a, b)| a.is_grid() && b.is_grid()) {
                self.samples_swap(a, b);
            }
            if let Some(resp) = &r.response {
                let at = r.secondary.or(self.samples.sel);
                if r.secondary.is_some() {
                    self.samples_select(r.secondary.filter(|p| self.samples.board.at(*p).is_some()));
                }
                resp.context_menu(|ui| {
                    let here = at.filter(|p| self.samples.board.at(*p).is_some());
                    if ui.add_enabled(here.is_some(), egui::Button::new(theme::icon_text(icon::DELETE, "Van de pad halen"))).clicked()
                        && let Some(p) = here
                    {
                        self.samples_remove(p);
                    }
                });
            }
            ui.vertical(|ui| {
                ui.set_width(ui.available_width().min(340.0));
                self.samples_pad_panel(ui);
            });
        });
    }

    /// Twee pads wisselen (slepen).
    fn samples_swap(&mut self, a: Pad, b: Pad) {
        let Some(i) = self.samples.board.at(a) else { return };
        let j = self.samples.board.at(b);
        self.samples.board.pads[i].pad = b;
        if let Some(j) = j {
            self.samples.board.pads[j].pad = a;
        }
        self.samples_silence();
        self.samples_select(Some(b));
    }

    fn samples_pad_panel(&mut self, ui: &mut egui::Ui) {
        let Some(i) = self.samples.sel.and_then(|p| self.samples.board.at(p)) else {
            let lines: &[(&str, &str)] = if self.samples.board.pads.is_empty() {
                &[(icon::CUT, "Sleep over een spoor om een stuk te kiezen"), (icon::GRID, "Druk daarna op een lege pad"), (icon::LOOP, "Dubbelklik op een spoor voor een hele maat")]
            } else {
                &[(icon::GRID, "Klik op een pad om hem aan te passen"), (icon::CUT, "Sleep over een spoor voor een nieuw stuk"), (icon::SYNC, "Sleep een pad naar een andere plek")]
            };
            ui.add_space(6.0);
            for (ic, t) in lines {
                ui.label(theme::small_label(theme::icon_text(ic, t)));
                ui.add_space(4.0);
            }
            ui.add_space(8.0);
            if theme::button(ui, icon::ADD, "Geluidsbestand…").on_hover_text("Een eigen geluid op een vrije pad. Slepen kan ook.").clicked()
                && let Some(files) = rfd::FileDialog::new().add_filter("Geluid", &crate::audio::decode::AUDIO_EXTENSIONS).pick_files()
            {
                self.samples_add_files(&files);
            }
            return;
        };
        let mut remove = false;
        let mut linked = None;
        {
            let p = &mut self.samples.board.pads[i];
            ui.horizontal(|ui| {
                let (r, _) = ui.allocate_exact_size(Vec2::splat(12.0), Sense::hover());
                ui.painter().rect_filled(r, 3.0, theme::led(p.color));
                ui.add(egui::TextEdit::singleline(&mut p.name).desired_width(200.0).char_limit(40));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    remove = theme::icon_button_sized(ui, icon::DELETE, "Van de pad halen (Delete)", 28.0, false).clicked();
                });
            });
            ui.add_space(8.0);
            let modes: Vec<&str> = PadMode::ALL.iter().map(|m| m.name()).collect();
            let cur = PadMode::ALL.iter().position(|m| *m == p.mode).unwrap_or(0);
            if let Some(k) = theme::segmented(ui, &modes, cur, &["Eén tik speelt het hele stuk", "Klinkt zolang je vasthoudt", "Blijft herhalen tot je weer drukt; loops lopen samen gelijk"]) {
                p.mode = PadMode::ALL[k];
            }
            ui.add_space(8.0);
            theme::prop_row(ui, "Volume", |ui| {
                theme::fit_sliders(ui);
                let mut v = p.gain * 100.0;
                if ui.add(egui::Slider::new(&mut v, 0.0..=200.0).suffix("%").fixed_decimals(0)).changed() {
                    p.gain = v / 100.0;
                }
            });
            theme::prop_row(ui, "Toonhoogte", |ui| {
                theme::fit_sliders(ui);
                ui.add(egui::Slider::new(&mut p.pitch, -12.0..=12.0).step_by(1.0).fixed_decimals(0)).on_hover_text("Halve tonen");
            });
            theme::prop_row(ui, "Achterstevoren", |ui| {
                theme::toggle(ui, &mut p.reverse);
            });
            theme::prop_row(ui, "Kapt af", |ui| {
                let text = if p.choke == 0 { "Niets".to_string() } else { format!("Groep {}", p.choke) };
                theme::dropdown(ui, "sample_choke", &text, 130.0, |ui| {
                    ui.selectable_value(&mut p.choke, 0, "Niets");
                    for g in 1..=8 {
                        ui.selectable_value(&mut p.choke, g, format!("Groep {g}"));
                    }
                });
                theme::info(ui, "Pads in dezelfde groep stoppen elkaar, zoals een open en een dichte hi-hat");
            });
            theme::prop_row(ui, "Kleur", |ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                for c in [Rgb::new(255, 90, 50), Rgb::new(255, 185, 30), Rgb::new(50, 210, 120), Rgb::new(40, 200, 255), Rgb::new(90, 130, 255), Rgb::new(150, 80, 255), Rgb::new(255, 80, 160)] {
                    if theme::swatch(ui, theme::led(c), p.color == c, 20.0).clicked() {
                        p.color = c;
                    }
                }
            });
            let from = match &p.source {
                Source::Song { path, .. } => path,
                Source::File { path } => path,
            };
            let from = from.clone();
            let title = self.library.tracks.iter().find(|t| t.path == from).map_or_else(|| from.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default(), |t| t.title.clone());
            let open = self.samples.board.song.as_ref().is_some_and(|s| s.1 == from);
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                let font = FontId::proportional(12.0);
                let t = super::library::fit(ui, &title, &font, ui.available_width() - if open { 4.0 } else { 120.0 });
                ui.label(egui::RichText::new(t).font(font).color(theme::FAINT()));
                if !open && matches!(self.samples.board.pads[i].source, Source::Song { .. }) && theme::pill(ui, "Liedje openen", false).clicked() {
                    linked = Some((from, title));
                }
            });
        }
        if let Some((path, title)) = linked {
            let keep = self.samples.sel;
            self.samples_open_song(&path, &title);
            self.samples_select(keep);
        }
        if remove && let Some(p) = self.samples.sel {
            self.samples_remove(p);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pieces_snap_to_the_beat() {
        let g = Grid::fixed(120.0, 0.25);
        assert_eq!(snapped(Some(&g), 1.31, 1.0), 1.25);
        assert!((snapped(Some(&g), 1.31, 0.25) - 1.25).abs() < 1e-9);
        assert_eq!(snapped(None, 1.31, 1.0), 1.31);
        assert_eq!((snap_step(100.0), snap_step(20.0), snap_step(2.0)), (0.25, 1.0, 4.0));
    }

    #[test]
    fn every_pad_has_its_own_voice_group() {
        let g: std::collections::HashSet<u8> = Pad::all_grid().map(group).collect();
        assert_eq!(g.len(), 64);
        assert!(g.iter().all(|x| *x >= GROUP_SAMPLES));
    }
}
