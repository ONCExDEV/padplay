//! Samples: stukjes uit je liedjes op de pads. Hier staan het geluid, de pads, de lichten en de borden;
//! het scherm zelf staat in `samples_view`. Alles bewaart zichzelf.

use super::deck::{Facts, ShelfAct};
use super::pad_view::PadState;
use super::shell::Undo;
use super::theme::{self, icon};
use super::{App, Tab};
use crate::analysis::stems::{self, DrumKind};
use crate::audio::engine::{Due, GROUP_SAMPLES, OWNER_SAMPLES, PlayOpts, SLOT_NONE, SongBuffer};
use crate::audio::rack::{LaneScore, Piece, Score};
use crate::device::{Frame, Pad, PadEvent, Rgb};
use crate::mix::{Source, SourceCache};
use crate::samples::lay::{self, Area, Cat, Cats, Cut, EVERYTHING, Wish};
use crate::samples::rhythm::Patterns;
use crate::samples::{self, Board, PadMode, SamplePad, from_bottom};
use crate::song::parts::Part;
use crossbeam_channel::{Receiver, Sender, unbounded};
use eframe::egui::{self, Key, Modifiers};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Wat er met de muis versleept wordt.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Grab {
    New(f64),
    From,
    To,
    PadFrom(Pad),
    PadTo(Pad),
    OneFrom,
    OneTo,
    Playhead,
}

/// Welk geluid er in een zelf gekozen klank zit.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Wide {
    /// Alleen het spoor van de rij.
    Own,
    Drums,
    All,
}

/// Een klank die je zelf in het liedje aanwees, klaar om op een pad te zetten.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Pick {
    /// De rij waar je hem koos.
    pub row: Cat,
    /// Wat het volgens jou is: bepaalt naam en kleur.
    pub cat: Cat,
    pub from: f64,
    pub to: f64,
    /// Elk moment waarop dezelfde klank klinkt.
    pub times: Vec<f64>,
    pub wide: Wide,
}

impl Pick {
    pub(super) fn new(row: Cat, (from, to): (f64, f64), times: Vec<f64>) -> Self {
        Self { row, cat: row, from, to, times, wide: Wide::Own }
    }

    fn parts(&self, apart: bool) -> Vec<Part> {
        match self.wide {
            Wide::Own => vec![self.row.own_part(apart)],
            Wide::Drums => vec![Part::Drums],
            Wide::All => Vec::new(),
        }
    }

    fn pad(&self, f: &Facts, pad: Pad, name: String) -> SamplePad {
        let short = self.cat.kind().is_some() || self.to - self.from < 0.6;
        SamplePad {
            pad,
            name,
            color: self.cat.color(),
            source: Source::song(&f.key, &f.path, &self.parts(f.info.as_ref().is_some_and(|i| i.apart()))),
            start: self.from,
            end: self.to.min(self.from + samples::MAX_SECS),
            mode: if short { PadMode::Once } else { PadMode::Hold },
            cat: Some(self.cat),
            times: self.times.clone(),
            ..SamplePad::blank()
        }
    }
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
    /// Het drumspoor zonder deze soorten.
    Drums(String, u32, [bool; 4], SongBuffer),
}

pub struct SamplesState {
    list: Option<Vec<Row>>,
    pub(super) board: Board,
    /// Zoals het bord was na de vorige handeling.
    settled: Board,
    pub(super) back: Vec<Board>,
    pub(super) forward: Vec<Board>,
    page: usize,
    naming: Option<(String, String, bool)>,
    pub(super) sel: Option<Pad>,
    /// Het gekozen stuk van het liedje (seconden); speelt steeds opnieuw.
    pub(super) piece: Option<(f64, f64)>,
    /// Eén aangeklikte klank, klaar om op een pad te zetten.
    pub(super) one: Option<Pick>,
    /// Klinkt zodra het geluid ervan klaarstaat.
    hear: Option<SamplePad>,
    /// Bord en liedje waarvan de pads al bij de laatste herkenning horen.
    renewed: Option<(String, String)>,
    /// De rij waar het slepen begon.
    pub(super) row: Option<Cat>,
    pub(super) grab: Option<Grab>,
    /// Welke soorten je hoort en ziet.
    pub(super) focus: Cats,
    /// Meespelen: de pads kondigen aan wat er komt en wat jij speelt klinkt niet uit het liedje.
    pub(super) join: bool,
    pub(super) cut: Cut,
    pub(super) area: Area,
    /// Begin en breedte van wat je van het liedje ziet (seconden), en waar dat naartoe schuift.
    pub(super) view: (f64, f64),
    pub(super) goal: Option<(f64, f64)>,
    /// Beeld loopt mee met de muziek (tot je zelf schuift).
    pub(super) follow: bool,
    pub(super) cursor: f64,
    /// Welke maten dezelfde beat hebben, van het open liedje.
    pub(super) patterns: Option<(String, Arc<Patterns>)>,
    /// Liedje dat het bord mag vullen zodra het gesplitst is.
    fill: Option<PathBuf>,
    /// Geluid van de pads, op inhoud.
    sounds: HashMap<u64, Option<SongBuffer>>,
    /// Sporen van het open liedje: (sleutel, samplefrequentie, buffers).
    pub(super) song: Option<(String, u32, Vec<SongBuffer>)>,
    song_busy: Option<String>,
    /// Drumspoor zonder bepaalde soorten: (sleutel, samplefrequentie, welke, geluid).
    drums: Option<(String, u32, [bool; 4], SongBuffer)>,
    drums_busy: Option<[bool; 4]>,
    score: Option<u64>,
    pub(super) playing: bool,
    started: Instant,
    ringing: HashMap<Pad, Ringing>,
    pub(super) pads: PadState,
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
            piece: None,
            one: None,
            hear: None,
            renewed: None,
            row: None,
            grab: None,
            focus: EVERYTHING,
            join: false,
            cut: Cut::default(),
            area: Area::default(),
            view: FIRST_VIEW,
            goal: None,
            follow: true,
            cursor: 0.0,
            patterns: None,
            fill: None,
            sounds: HashMap::new(),
            song: None,
            song_busy: None,
            drums: None,
            drums_busy: None,
            score: None,
            playing: false,
            started: Instant::now(),
            ringing: HashMap::new(),
            pads: PadState::default(),
            tx,
            rx,
        }
    }
}

/// Ongeveer vier maten: dan zie je elke klap apart.
const FIRST_VIEW: (f64, f64) = (0.0, 8.0);

/// Welke sporen klinken en welke soorten drums eruit gaan. Meekijken: alleen wat je koos.
/// Meespelen: juist alles behalve dat, want dat speel jij.
fn mix_for(focus: Cats, join: bool) -> ([bool; 4], [bool; 4]) {
    if focus == EVERYTHING || focus == 0 {
        return ([true; 4], [false; 4]);
    }
    let kinds: [bool; 4] = std::array::from_fn(|k| Cat::ALL[k].within(focus));
    let all_drums = Cat::Beat.within(focus) || kinds == [true; 4];
    let some_drums = all_drums || kinds.contains(&true);
    let others: [bool; 4] = std::array::from_fn(|i| Cat::ALL.into_iter().any(|c| c.part() == Part::ALL[i] && c.within(focus)));
    if join {
        ([!all_drums, !others[1], !others[2], !others[3]], if all_drums { [false; 4] } else { kinds })
    } else {
        ([some_drums, others[1], others[2], others[3]], if all_drums || !some_drums { [false; 4] } else { kinds.map(|k| !k) })
    }
}

fn sound_id(p: &SamplePad, rate: u32) -> u64 {
    crate::util::fnv1a(format!("{}|{:.5}|{:.5}|{:.2}|{}|{rate}", p.source.id(), p.start, p.end, p.pitch, p.reverse).as_bytes())
}

/// Elke pad heeft zijn eigen groep, zodat hij los te stoppen is.
fn group(p: Pad) -> u8 {
    GROUP_SAMPLES + (p.x - 1) + (p.y - 1) * 8
}

impl SamplesState {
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
        (self.piece, self.one) = (None, None);
        self.fill = None;
        self.fresh_view();
        self.score = None;
    }
}

impl SamplesState {
    fn fresh_view(&mut self) {
        self.cursor = 0.0;
        self.view = FIRST_VIEW;
        self.goal = None;
        self.follow = true;
    }

    /// Een stuk kiezen en in beeld brengen.
    pub(super) fn choose(&mut self, piece: Option<(f64, f64)>) {
        self.piece = piece;
        (self.sel, self.one) = (None, None);
        if let Some((a, b)) = piece {
            let margin = (b - a) * 0.04;
            self.goal = Some((a - margin, (b - a + margin * 2.0).min(40.0)));
            self.follow = true;
        }
    }

    /// Hoort deze pad bij het open liedje?
    pub(super) fn is_from_song(&self, p: &SamplePad) -> bool {
        matches!((&p.source, &self.board.song), (Source::Song { key, .. }, Some(s)) if *key == s.0)
    }

    pub(super) fn focused(&self, p: &SamplePad) -> bool {
        self.focus == EVERYTHING || Cat::of(p).is_some_and(|c| c.within(self.focus))
    }

    pub fn board_id(&self) -> String {
        self.board.id.clone()
    }

    pub fn board_name(&self) -> String {
        self.board.name.clone()
    }
}

impl App {
    pub(super) fn samples_facts(&mut self) -> Option<Arc<Facts>> {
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
                Made::Drums(key, rate, gone, b) => {
                    self.samples.drums_busy = None;
                    self.samples.drums = Some((key, rate, gone, b));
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
        self.samples_hear(rate, &ctx);
        // Opnieuw gesplitst: de pads die PadPlay maakte krijgen de klanken van nu.
        if let Some(f) = self.samples_facts()
            && let Some(info) = f.info.as_ref().filter(|i| i.apart())
        {
            let now = (self.samples.board.id.clone(), f.key.clone());
            if self.samples.renewed.as_ref() != Some(&now) {
                self.samples.renewed = Some(now);
                if lay::renew(&mut self.samples.board.pads, &f.key, info) {
                    self.toast_good("Je drumpads hebben nu de losse klanken · Ctrl+Z is terug");
                }
            }
        }
        // Net gesplitst: een leeg bord vult zichzelf.
        if let Some(f) = self.samples_facts()
            && f.info.is_some()
            && self.samples.fill.as_ref() == Some(&f.path)
        {
            self.samples.fill = None;
            if self.samples.board.pads.is_empty() {
                self.samples_lay(&f, Wish::default());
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
        self.samples.drums = None;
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

    /// Dit liedje heeft nieuwe sporen gekregen.
    pub(super) fn samples_resplit(&mut self, key: &str) {
        self.samples.sounds.clear();
        self.samples.renewed = None;
        if self.samples.board.song.as_ref().is_some_and(|s| s.0 == key) {
            self.samples_play(false);
            let s = &mut self.samples;
            (s.song, s.song_busy, s.drums, s.score, s.patterns, s.one) = (None, None, None, None, None, None);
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
        let s = &mut self.samples;
        let (heard, gone) = mix_for(s.focus, s.join);
        // Losse soorten drums: het drumspoor zonder de rest, op de achtergrond gemaakt.
        let part_drums = gone.contains(&true) && f.info.is_some();
        let ready = s.drums.as_ref().is_some_and(|d| d.0 == f.key && d.1 == rate && d.2 == gone);
        if let (true, false, None, Some(info), Some((_, _, bufs))) = (part_drums, ready, s.drums_busy, &f.info, &s.song) {
            s.drums_busy = Some(gone);
            let (tx, ctx, info, buf, f, cache) = (s.tx.clone(), self.ctx.clone(), info.clone(), bufs[0].clone(), f.clone(), self.deck.sources.clone());
            std::thread::spawn(move || {
                let mine: Vec<DrumKind> = DrumKind::ALL.into_iter().filter(|k| gone[k.index()]).collect();
                // Elke soort die weg moet, gaat er met zijn eigen spoor precies uit.
                let own: Option<Vec<SongBuffer>> = mine.iter().filter(|_| info.apart()).map(|k| cache.get(&Source::song(&f.key, &f.path, &[Part::KIT[k.index()]]), rate).ok()).collect();
                let left = match own.filter(|o| !o.is_empty()) {
                    Some(own) => (0..buf.len()).map(|i| buf[i] - own.iter().map(|o| o.get(i).copied().unwrap_or(0.0)).sum::<f32>()).collect(),
                    None => stems::without_kinds(&buf, &info.hits, &mine, rate),
                };
                let _ = tx.send(Made::Drums(f.key.clone(), rate, gone, SongBuffer::new(left)));
                ctx.request_repaint();
            });
        }
        let Some(a) = &self.game.audio else { return };
        let Some((_, _, bufs)) = &s.song else { return };
        // De partituur alleen opnieuw sturen als er iets aan veranderd is.
        let frame = |t: f64| (t * f64::from(rate)) as u64;
        let region = s.piece.map(|(x, y)| (frame(x), frame(y)));
        let gains: Vec<f32> = (0..bufs.len()).map(|i| if bufs.len() > 1 { f32::from(u8::from(heard[i])) } else { 1.0 }).collect();
        let swap = part_drums && ready;
        let stamp = crate::util::fnv1a(format!("{region:?}{gains:?}{swap}{gone:?}{}", f.key).as_bytes());
        if s.score != Some(stamp) {
            s.score = Some(stamp);
            let end = bufs.iter().map(|b| b.len() as u64 / 2).max().unwrap_or(0);
            let lanes = bufs
                .iter()
                .enumerate()
                .zip(&gains)
                .map(|((i, b), g)| {
                    let buf = s.drums.as_ref().filter(|_| swap && i == 0).map_or(b, |d| &d.3).clone();
                    LaneScore { gain: *g, pieces: vec![Piece { buf, start: 0, len: end, from: 0, period: 0, fade_in: 0, fade_out: 0, gain: 1.0 }], ..Default::default() }
                })
                .collect();
            a.rack_score(Arc::new(Score { lanes, region, arrangement: true, end, ..Default::default() }));
            // Een ander stuk gekozen terwijl het speelt: daar verder.
            if let Some((x, y)) = s.piece.filter(|(x, y)| s.playing && !(*x - 0.05..*y + 0.05).contains(&s.cursor)) {
                s.cursor = x.min(y);
                s.started = Instant::now();
                a.rack_play(frame(x));
            }
        }
        if s.playing {
            if let Some(p) = a.remote().rack_at(Instant::now()) {
                if s.started.elapsed() > Duration::from_millis(120) {
                    s.cursor = (p.max(0.0) / f64::from(rate)).min(f.duration);
                }
            } else if s.started.elapsed() > Duration::from_millis(400) {
                // Uit zichzelf gestopt (einde van het liedje).
                s.playing = false;
            }
        }
    }

    /// Het liedje (of het gekozen stuk, steeds opnieuw) starten of stoppen.
    pub(super) fn samples_play(&mut self, on: bool) {
        let rate = self.game.audio_rate();
        let s = &mut self.samples;
        if on && s.song.is_none() {
            return;
        }
        s.playing = on;
        s.follow = true;
        s.started = Instant::now();
        s.score = None;
        if on && let Some((x, y)) = s.piece.filter(|(x, y)| !(*x..*y - 0.05).contains(&s.cursor)) {
            s.cursor = x.min(y);
        }
        self.samples_song_tick(rate);
        let from = (self.samples.cursor * f64::from(rate)) as u64;
        if let Some(a) = &self.game.audio {
            if on {
                a.rack_clear();
                a.rack_play(from);
            } else {
                a.rack_stop();
            }
        }
    }

    /// Tempo van het open liedje.
    pub(super) fn samples_bpm(&self) -> Option<f64> {
        let path = &self.samples.board.song.as_ref()?.1;
        self.deck.known(path)?.grid.as_ref().map(|g| g.bpm)
    }

    /// Alles stil: het liedje en de pads.
    pub(super) fn samples_silence(&mut self) {
        if self.samples.playing {
            self.samples.playing = false;
            if let Some(a) = &self.game.audio {
                a.rack_stop();
            }
        }
        self.samples_silence_pads();
        self.samples.score = None;
    }

    fn samples_silence_pads(&mut self) {
        if let Some(a) = &self.game.audio {
            a.cancel_owner(OWNER_SAMPLES);
            for p in self.samples.ringing.keys() {
                a.release(group(*p), 0.03);
            }
        }
        self.samples.ringing.clear();
    }

    /// Alleen deze soorten; nog een keer = weer alles.
    pub(super) fn samples_focus(&mut self, c: Cats) {
        self.samples.focus = if self.samples.focus == c { EVERYTHING } else { c };
    }

    pub(super) fn samples_open_song(&mut self, path: &Path, title: &str) {
        let key = crate::util::file_key(path);
        self.samples_play(false);
        let s = &mut self.samples;
        if s.board.pads.is_empty() && (s.board.song.is_none() || s.board.name == s.board.song.as_ref().map(|x| x.2.clone()).unwrap_or_default()) {
            s.board.name = title.to_string();
        }
        s.board.song = Some((key, path.to_path_buf(), title.to_string()));
        (s.piece, s.one, s.sel) = (None, None, None);
        s.fresh_view();
        s.song = None;
        s.drums = None;
        s.score = None;
        s.focus = EVERYTHING;
        s.fill = Some(path.to_path_buf());
    }

    /// Klanken uit het liedje (of een stuk ervan) op de pads leggen, in het gekozen vlak.
    pub(super) fn samples_lay(&mut self, f: &Facts, w: Wish) {
        let Some(info) = &f.info else { return };
        let pads = lay::lay(&lay::Song { key: &f.key, path: &f.path, info, analysis: &f.analysis }, &w);
        if pads.is_empty() {
            self.toast_info("In dit stuk is hiervan niets te horen. Kies een ander stuk of een andere soort.");
            return;
        }
        self.samples_silence_pads();
        let n = pads.len();
        self.samples.board.lay(w.area, pads);
        (self.samples.sel, self.samples.one) = (None, None);
        self.toast_good(if n == 1 { "1 pad gevuld".to_string() } else { format!("{n} pads gevuld") });
    }

    // ---------- pads ----------

    /// De aangewezen klank laten horen, precies zoals hij op een pad zou klinken.
    pub(super) fn samples_listen(&mut self, f: &Facts) {
        self.samples.hear = self.samples.one.as_ref().map(|o| o.pad(f, from_bottom(0, 0), String::new()));
    }

    fn samples_hear(&mut self, rate: u32, ctx: &egui::Context) {
        let Some(p) = self.samples.hear.clone() else { return };
        let Some(buf) = self.samples.sound(&p, rate, &self.deck.sources, ctx) else { return };
        self.samples.hear = None;
        if let Some(a) = &self.game.audio {
            let (g, end) = (group(p.pad), buf.len() / 2);
            a.play_buffer(buf, PlayOpts { slot: SLOT_NONE, start: 0, end, gain: 1.0, choke: Some(g), group: g, looped: false, main: false, bus: 0, join: 0 });
        }
    }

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
            // De eerste vier knoppen: alleen drums, bas, melodie of zang.
            (Some(i @ 0..=3), _) if self.samples.song.as_ref().is_some_and(|s| s.2.len() > 1) => self.samples_focus(TOP[i as usize].0),
            (Some(6), _) => self.samples.join ^= true,
            (Some(7), _) => self.samples_play(!self.samples.playing),
            (_, Some(7)) => self.samples_silence(),
            _ => {}
        }
    }

    fn samples_press(&mut self, pad: Pad, velocity: u8) {
        let Some(i) = self.samples.board.at(pad) else {
            // Een klank of stuk gekozen en dan een lege pad: daar komt het.
            if self.samples.one.is_some() || self.samples.piece.is_some() {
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

    /// De aangeklikte klank, of anders het hele gekozen stuk, op een pad zetten.
    pub(super) fn samples_place(&mut self, pad: Pad) {
        let Some(f) = self.samples_facts() else { return };
        let s = &self.samples;
        let split = f.info.is_some();
        let named = |name: &str| format!("{name} {}", s.board.pads.iter().filter(|p| p.name.starts_with(name)).count() + 1);
        if let Some(o) = &s.one {
            let p = o.pad(&f, pad, named(o.cat.short()));
            self.samples.board.put(p);
            (self.samples.one, self.samples.sel) = (None, Some(pad));
            return;
        }
        let Some((from, to)) = s.piece else { return };
        // Eén soort gekozen: alleen dat spoor; anders alles wat je nu hoort.
        let cat = Cat::ALL.into_iter().rev().find(|c| split && s.focus != EVERYTHING && c.within(s.focus));
        let cat = cat.map(|c| if c.part() == Part::Drums { Cat::Beat } else { c });
        let mut parts: Vec<Part> = match cat {
            Some(_) => Cat::ALL.into_iter().filter(|c| c.within(s.focus)).map(Cat::part).collect(),
            None => Vec::new(),
        };
        parts.dedup();
        let bars = f.grid.as_ref().map_or(0.0, |g| (g.beat(to) - g.beat(from)) / 4.0);
        // Hele maten herhaal je meestal, losse klappen niet.
        let whole = bars >= 0.99 && (bars - bars.round()).abs() < 0.02;
        let mode = if whole {
            PadMode::Loop
        } else if to - from < 0.6 {
            PadMode::Once
        } else {
            PadMode::Hold
        };
        let name = named(cat.map_or("Stuk", Cat::name));
        self.samples.board.put(SamplePad {
            pad,
            name,
            color: cat.map_or(Rgb::new(90, 130, 255), Cat::color),
            source: Source::song(&f.key, &f.path, &parts),
            start: from,
            end: to.min(from + samples::MAX_SECS),
            mode,
            cat,
            ..SamplePad::blank()
        });
        self.samples.sel = Some(pad);
    }

    /// Een pad kiezen en laten zien waar hij in het liedje zit.
    pub(super) fn samples_select(&mut self, pad: Option<Pad>) {
        let s = &mut self.samples;
        s.sel = pad;
        s.one = None;
        let Some(p) = pad.and_then(|p| s.board.at(p)).map(|i| &s.board.pads[i]).filter(|p| s.is_from_song(p)) else { return };
        // Speelt er niets, dan springt het beeld naar de plek waar hij vandaan komt.
        if !s.playing && !p.moments().iter().any(|t| (s.view.0..s.view.0 + s.view.1).contains(t)) {
            let w = s.view.1.max((p.end - p.start) * 1.3);
            s.goal = Some((p.start - w * 0.2, w));
        }
    }

    pub(super) fn samples_remove(&mut self, pad: Pad) {
        if let Some(a) = &self.game.audio {
            a.release(group(pad), 0.02);
        }
        self.samples.ringing.remove(&pad);
        self.samples.board.pads.retain(|p| p.pad != pad);
        if self.samples.sel == Some(pad) {
            self.samples.sel = None;
        }
    }

    pub(super) fn samples_undo(&mut self, redo: bool) {
        let s = &mut self.samples;
        let (from, to) = if redo { (&mut s.forward, &mut s.back) } else { (&mut s.back, &mut s.forward) };
        let Some(b) = from.pop() else { return };
        // Alleen de pads gaan terug; welk liedje open staat blijft.
        let now = s.board.clone();
        s.board.pads = b.pads;
        s.settled = s.board.clone();
        to.push(now);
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
            self.samples.board.put(SamplePad { pad, name, color: Rgb::new(255, 185, 30), source, end: secs.min(samples::MAX_SECS), ..SamplePad::blank() });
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
        let beat = self.samples_beat();
        for p in &s.board.pads {
            let mine = s.focused(p);
            let k = match s.ringing.get(&p.pad) {
                // Wacht op de maat: knipperen.
                Some(r) if r.from > at => 0.25 + 0.75 * f32::from(u8::from((now * 5.0).fract() < 0.5)),
                Some(r) if r.looped => {
                    let t = at.duration_since(r.from).as_secs_f64() / r.secs.max(0.05);
                    0.65 + 0.35 * (1.0 - (t * 4.0).fract() as f32)
                }
                Some(_) => 1.0,
                None if !mine => 0.0,
                None if s.playing && s.is_from_song(p) => 0.1 + 0.9 * glow(p, s.cursor, s.join.then_some(beat)),
                None => 0.22,
            };
            f.set(p.pad, p.color.scale(k));
        }
        if s.song.as_ref().is_some_and(|x| x.2.len() > 1) {
            for (i, (cats, cat)) in TOP.into_iter().enumerate() {
                f.set(Pad::top(i as u8), cat.color().scale(if s.focus & cats != 0 { 0.9 } else { 0.1 }));
            }
        }
        if s.song.is_some() {
            f.set(Pad::top(6), Rgb::new(255, 255, 255).scale(if s.join { 0.7 } else { 0.08 }));
            f.set(Pad::top(7), Rgb::new(40, 220, 110).scale(if s.playing { 1.0 } else { 0.2 }));
        }
        self.perform_column(&mut f, 7);
        if !s.ringing.is_empty() || s.playing {
            f.set(Pad::right(7), Rgb::new(255, 60, 60).scale(0.6));
        }
        f
    }

    /// Hoe lang een tel duurt (s).
    pub(super) fn samples_beat(&self) -> f64 {
        60.0 / self.samples_bpm().unwrap_or(120.0).clamp(40.0, 240.0)
    }

    // ---------- toetsen ----------

    pub(super) fn samples_key(&mut self, key: Key, m: Modifiers) -> bool {
        match key {
            Key::Space => self.samples_play(!self.samples.playing),
            // Terug naar het begin (van het stuk).
            Key::Enter | Key::Home => {
                self.samples.cursor = self.samples.piece.map_or(0.0, |p| p.0);
                self.samples_play(true);
            }
            Key::Z if m.command && !m.shift => self.samples_undo(false),
            Key::Z | Key::Y if m.command => self.samples_undo(true),
            Key::Delete | Key::Backspace => {
                if let Some(p) = self.samples.sel {
                    self.samples_remove(p);
                }
            }
            Key::Escape => {
                self.samples_silence();
                self.samples.choose(None);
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
            if let Err(e) = samples::save(&b) {
                self.toast_bad(format!("Naam bewaren mislukt: {e:#}"));
            }
            self.samples_refresh();
        }
    }

    /// Twee pads wisselen (slepen).
    pub(super) fn samples_swap(&mut self, a: Pad, b: Pad) {
        let Some(i) = self.samples.board.at(a) else { return };
        let j = self.samples.board.at(b);
        self.samples.board.pads[i].pad = b;
        if let Some(j) = j {
            self.samples.board.pads[j].pad = a;
        }
        self.samples_silence();
        self.samples_select(Some(b));
    }
}

/// Hoe fel een pad brandt terwijl het liedje op `t` is. Losse klappen flitsen en doven, langere stukken
/// blijven zacht aan. Met `lead` (Meespelen) gloeit hij op in de tel voordat hij aan de beurt is.
fn glow(p: &SamplePad, t: f64, lead: Option<f64>) -> f32 {
    let long = p.end - p.start > 0.7;
    let now = p.heard(t).map_or(0.0, |d| if long { 0.45 + 0.55 * (-d * 5.0).exp() } else { (-d * 6.0).exp() }) as f32;
    let next = lead.and_then(|l| p.coming(t).filter(|c| *c < l).map(|c| (1.0 - c / l).powi(2) * 0.4)).unwrap_or(0.0) as f32;
    now.max(next)
}

/// Bovenrij van de Launchpad: alleen dit horen en zien.
pub(super) const TOP: [(Cats, Cat); 4] = [(lay::DRUMS, Cat::Beat), (1 << 5, Cat::Bass), (1 << 6, Cat::Melody), (1 << 7, Cat::Vocals)];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn choosing_a_kind_decides_what_you_hear() {
        assert_eq!(mix_for(EVERYTHING, false), ([true; 4], [false; 4]));
        assert_eq!(mix_for(EVERYTHING, true), ([true; 4], [false; 4]), "alles meespelen: het liedje blijft erbij");
        assert_eq!(mix_for(lay::DRUMS, false), ([true, false, false, false], [false; 4]));
        assert_eq!(mix_for(lay::DRUMS, true), ([false, true, true, true], [false; 4]));
        // Alleen de kick: horen zonder de andere drums, meespelen met alles behalve de kick.
        assert_eq!(mix_for(Cat::Kick.bit(), false), ([true, false, false, false], [false, true, true, true]));
        assert_eq!(mix_for(Cat::Kick.bit(), true), ([true; 4], [true, false, false, false]));
        assert_eq!(mix_for(Cat::Vocals.bit(), false), ([false, false, true, false], [false; 4]));
        for (cats, cat) in TOP {
            assert!(cat.within(cats) && Cat::ALL.into_iter().all(|c| c.within(cats) == (c.part() == cat.part())));
        }
    }

    #[test]
    fn a_pad_flashes_on_its_moment_and_warns_before_it() {
        let p = SamplePad { start: 1.0, end: 1.3, times: vec![1.0, 2.0], ..SamplePad::blank() };
        assert!(glow(&p, 2.0, None) > 0.99 && glow(&p, 2.2, None) < 0.5);
        assert_eq!(glow(&p, 1.8, None), 0.0);
        assert!(glow(&p, 1.8, Some(0.5)) > glow(&p, 1.6, Some(0.5)), "steeds feller");
        assert!(glow(&p, 1.99, Some(0.5)) < 0.45, "nooit zo fel als de klap zelf");
    }

    #[test]
    fn a_sound_you_point_at_comes_from_the_track_you_chose() {
        let mut p = Pick::new(Cat::Snare, (1.0, 1.4), vec![1.0, 2.0]);
        assert_eq!((p.parts(true), p.parts(false)), (vec![Part::Snare], vec![Part::Drums]));
        // Er een andere naam aan geven verandert het geluid niet.
        p.cat = Cat::Kick;
        assert_eq!(p.parts(true), [Part::Snare]);
        p.wide = Wide::Drums;
        assert_eq!(p.parts(true), [Part::Drums]);
        p.wide = Wide::All;
        assert!(p.parts(true).is_empty(), "leeg = het hele liedje");
        assert_eq!(Pick::new(Cat::Beat, (0.0, 1.0), vec![]).parts(true), [Part::Drums]);
    }

    #[test]
    fn every_pad_has_its_own_voice_group() {
        let g: std::collections::HashSet<u8> = Pad::all_grid().map(group).collect();
        assert_eq!(g.len(), 64);
        assert!(g.iter().all(|x| *x >= GROUP_SAMPLES));
    }
}
