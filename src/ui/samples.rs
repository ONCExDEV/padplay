//! Samples: stukjes uit je liedjes op de pads. Hier staan het geluid, de pads, de lichten en de borden;
//! het scherm zelf staat in `samples_view`. Alles bewaart zichzelf.

use super::beat_maker::Maker;
use super::clip_edit::Trim;
use super::deck::{Facts, ShelfAct};
use super::pad_view::PadState;
use super::samples_view::step;
use super::shell::Undo;
use super::theme::{self, icon};
use super::{App, Tab};
use crate::analysis::stems::{self, DrumKind};
use crate::audio::engine::{Due, GROUP_SAMPLES, GROUP_SAMPLES_LISTEN, OWNER_SAMPLES, PlayOpts, SLOT_NONE, SongBuffer};
use crate::audio::rack::{LaneScore, Piece, Score};
use crate::device::{Frame, Pad, PadEvent, Rgb};
use crate::mix::{Source, SourceCache};
use crate::samples::lay::{self, Area, Cat, Cats, Cut, EVERYTHING, Wish};
use crate::samples::rhythm::Patterns;
use crate::samples::{self, Board, PadMode, SamplePad, from_bottom};
use crate::song::Track;
use crate::song::parts::{self, Info, Part};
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
pub(super) struct Ringing {
    /// Het begin van het stuk; bij een lus die halverwege inviel ligt dat voor het moment van drukken.
    pub from: Instant,
    pub secs: f64,
    pub looped: bool,
    frames: usize,
    /// Welk geluid, en hoe hard: verandert de pad, dan verandert de lus terwijl hij loopt.
    id: u64,
    gain: f32,
    /// Stopt op dit moment, omdat deze pad dan begint.
    until: Option<(Instant, Pad)>,
}

/// Zoveel te laat drukken telt nog als op de maat (s).
const LATE: f64 = 0.06;

/// Een lus erbij die `t` seconden geleden begon: hoe lang wachten, en hoe ver is hij dan al? `unit` is een
/// maat; met `at_once` valt hij meteen in, op de plek waar de andere is.
fn join_in(t: f64, unit: f64, at_once: bool) -> (f64, f64) {
    let into = t.rem_euclid(unit);
    if at_once || into < LATE { (0.0, into) } else { (unit - into, 0.0) }
}

struct Row {
    id: String,
    name: String,
    pads: usize,
    /// Sleutel van het liedje waar dit bord bij hoort.
    song: Option<String>,
}

/// Een naam die je nu typt; `above` = boven het scherm in plaats van in de lijst.
pub(super) struct NameEdit {
    pub id: String,
    pub text: String,
    pub fresh: bool,
    pub above: bool,
}

/// Wat je met een bord kunt doen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum BoardAct {
    Rename,
    Copy,
    Delete,
}

pub(super) fn board_menu(ui: &mut egui::Ui) -> Option<BoardAct> {
    let mut out = None;
    for (ic, name, act) in [
        (icon::EDIT, t!("Naam wijzigen", "Rename"), BoardAct::Rename),
        (icon::COPY, t!("Kopie maken", "Duplicate"), BoardAct::Copy),
        (icon::DELETE, t!("Bord verwijderen", "Delete board"), BoardAct::Delete),
    ] {
        if ui.button(theme::icon_text(ic, name)).clicked() {
            out = Some(act);
        }
    }
    out
}

enum Made {
    Pad(u64, Result<SongBuffer, String>),
    Song(String, u32, Result<Vec<SongBuffer>, String>),
    /// Het drumspoor zonder deze soorten.
    Drums(String, u32, [bool; 4], SongBuffer),
}

pub struct SamplesState {
    list: Option<Vec<Row>>,
    /// Het liedje dat je het laatst ergens anders koos (geopend, aangeklikt), en of Samples daar nog heen moet.
    chosen: (Option<PathBuf>, Option<PathBuf>),
    /// Is het liedje van de vorige keer al gezien? Dat opent vanzelf en is geen keuze.
    watching: bool,
    go_to: Option<PathBuf>,
    pub(super) board: Board,
    /// Zoals het bord was na de vorige handeling.
    settled: Board,
    pub(super) back: Vec<Board>,
    pub(super) forward: Vec<Board>,
    pub(super) naming: Option<NameEdit>,
    /// Straks in het zoekveld staan.
    pub(super) look_for: bool,
    /// In een laag venster: de losse klanken in plaats van wat je koos.
    pub(super) rows_open: bool,
    /// Knippen in het gekozen stuk of de gekozen pad.
    pub(super) trim: Trim,
    pub(super) sel: Option<Pad>,
    /// Het gekozen stuk van het liedje (seconden); speelt steeds opnieuw.
    pub(super) piece: Option<(f64, f64)>,
    /// Eén aangeklikte klank, klaar om op een pad te zetten.
    pub(super) one: Option<Pick>,
    /// Klinkt zodra het geluid ervan klaarstaat.
    pub(super) hear: Option<SamplePad>,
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
    pub(super) ringing: HashMap<Pad, Ringing>,
    /// Lussen die beginnen zodra hun geluid klaarstaat, allemaal tegelijk.
    pub(super) begin: Vec<Pad>,
    /// De beat die je aan het maken bent.
    pub(super) maker: Option<Maker>,
    pub(super) pads: PadState,
    /// Per liedje: de klanken die je voor de Studio bewaarde.
    pub(super) cuts: HashMap<String, Vec<crate::song::cuts::Cut>>,
    tx: Sender<Made>,
    rx: Receiver<Made>,
}

impl Default for SamplesState {
    fn default() -> Self {
        let (tx, rx) = unbounded();
        Self {
            list: None,
            chosen: (None, None),
            watching: false,
            go_to: None,
            board: Board::default(),
            settled: Board::default(),
            back: Vec::new(),
            forward: Vec::new(),
            naming: None,
            look_for: false,
            rows_open: false,
            trim: Trim::default(),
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
            begin: Vec::new(),
            maker: None,
            pads: PadState::default(),
            cuts: HashMap::new(),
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
    crate::util::fnv1a(format!("{}|{:.5}|{:.5}|{:.2}|{}|{rate}|{:?}|{:?}", p.source.id(), p.start, p.end, p.pitch, p.reverse, p.beat, p.loose_drum()).as_bytes())
}

/// Elke pad heeft zijn eigen groep, zodat hij los te stoppen is.
fn group(p: Pad) -> u8 {
    GROUP_SAMPLES + (p.x - 1) + (p.y - 1) * 8
}

impl SamplesState {
    /// Het geluid van een pad, als het al uitgeknipt is; begint er anders aan.
    pub(super) fn sound(&mut self, p: &SamplePad, rate: u32, cache: &SourceCache, ctx: &egui::Context) -> Option<SongBuffer> {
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
        (self.piece, self.one, self.maker) = (None, None, None);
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
            self.samples_watch_choice();
            if self.samples.playing || !self.samples.ringing.is_empty() {
                self.samples_silence();
            }
            return;
        }
        // Eerst onthouden wat je elders koos: een bord openen begint daarna met een schone lei.
        let go_to = self.samples.go_to.take().filter(|p| p.is_file());
        if self.samples.list.is_none() {
            self.samples_refresh();
            if self.samples.board.id.is_empty() {
                let last = self.cfg.last_board.clone().and_then(|id| samples::load(&id)).or_else(|| samples::load(&self.samples.list.as_ref()?.first()?.id));
                self.samples_open_board(last.unwrap_or_else(|| Board::fresh(t!(Board::NEW.0, Board::NEW.1))));
            }
        }
        // Koos je intussen een ander liedje, dan gaat het hier ook over dat liedje.
        if let Some(p) = go_to {
            let title = title_of(&p, &self.library.tracks);
            self.samples_open_song(&p, &title, false);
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
                    self.toast_bad(tf!("Een pad blijft stil: {e}", "One pad stays silent: {e}"));
                }
                Made::Drums(key, rate, gone, b) => {
                    self.samples.drums_busy = None;
                    self.samples.drums = Some((key, rate, gone, b));
                }
                // Nog van het vorige liedje: dat staat er niet meer.
                Made::Song(key, ..) if self.samples.song_busy.as_ref() != Some(&key) => {}
                Made::Song(key, rate, r) => {
                    self.samples.song_busy = None;
                    match r {
                        Ok(b) => {
                            self.samples.song = Some((key, rate, b));
                            self.samples.score = None;
                        }
                        Err(e) => {
                            self.samples.board.song = None;
                            self.toast_bad(tf!("Het liedje kan niet afspelen: {e}", "This song can't be played: {e}"));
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
        if self.samples.sounds.len() > 160 {
            let keep: Vec<u64> = self.samples.board.pads.iter().map(|p| sound_id(p, rate)).collect();
            self.samples.sounds.retain(|k, _| keep.contains(k));
        }
        let now = Instant::now();
        self.samples.ringing.retain(|_, r| if r.looped { r.until.is_none_or(|u| u.0 > now) } else { r.from.elapsed().as_secs_f64() < r.secs });
        // De pad is weg (ongedaan gemaakt, weggehaald): dan hoor je hem ook niet meer.
        let gone: Vec<Pad> = self.samples.ringing.keys().filter(|p| self.samples.board.at(**p).is_none()).copied().collect();
        gone.into_iter().for_each(|p| self.samples_stop(p, 0.02));
        self.samples_follow_pads(rate);
        self.samples_begin(rate);
        if self.samples.maker.as_ref().is_some_and(|m| self.samples.board.at(m.pad).is_none_or(|i| self.samples.board.pads[i].beat.is_none())) {
            self.samples.maker = None;
        }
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
                    self.toast_good(t!("Je drumpads hebben nu de losse klanken · Ctrl+Z is terug", "Your drum pads now have the separate sounds · Ctrl+Z to undo"));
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
                self.samples_lay(&f, Wish { cats: self.cfg.sample_kinds, one: !self.cfg.sample_all, ..Wish::default() });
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
        // Een bord zonder pads hoeft niet in de lijst, tenzij het er al stond.
        if s.board.id.is_empty() || s.board.pads.is_empty() && !s.list.iter().flatten().any(|r| r.id == s.board.id) {
            return;
        }
        s.board.modified = crate::mix::now_secs();
        s.settled.modified = s.board.modified;
        if let Err(e) = samples::save(&s.board) {
            self.toast_bad(tf!("Het bord kan niet bewaard worden: {e:#}", "The board can't be saved: {e:#}"));
            return;
        }
        self.cfg.last_board = Some(self.samples.board.id.clone());
        // Een Looper-spoor dat dit bord gebruikt, klinkt voortaan zoals het nu is.
        self.looper_board_changed();
        self.samples_refresh();
    }

    fn samples_refresh(&mut self) {
        let mut boards = samples::list();
        for b in &mut boards {
            // Vroeger hield een bord de naam van zijn eerste liedje, ook als er een ander liedje op lag.
            if let Some(name) = right_name(b, &self.library.tracks) {
                b.name = name;
                let _ = samples::save(b);
                if b.id == self.samples.board.id {
                    self.samples.board.name.clone_from(&b.name);
                    self.samples.settled.name.clone_from(&b.name);
                }
            }
        }
        self.samples.list = Some(boards.into_iter().map(|b| Row { song: b.home().map(str::to_string), id: b.id, name: b.name, pads: b.pads.len() }).collect());
    }

    /// Bijhouden welk liedje je buiten Samples kiest: geopend in de Studio of op het Podium, of aangeklikt bij Muziek.
    fn samples_watch_choice(&mut self) {
        if !self.samples.watching {
            self.samples.watching = true;
            // Bij het starten opent PadPlay het liedje van de vorige keer; Samples blijft bij zijn eigen bord.
            self.samples.chosen.0 = self.cfg.last_track.clone();
        }
        let (open, picked) = &self.samples.chosen;
        let next = if self.current_path.is_some() && *open != self.current_path {
            self.current_path.clone()
        } else if *picked != self.picked {
            self.picked.clone()
        } else {
            return;
        };
        self.samples.go_to = next;
        self.samples_seen();
    }

    /// Ook bij Muziek staat voortaan dit liedje gekozen. Klik je daar daarna op het vorige, dan is dat weer
    /// een nieuwe keuze.
    fn samples_sync_choice(&mut self) {
        if let Some(s) = &self.samples.board.song {
            self.picked = Some(s.1.clone());
        }
        self.samples.go_to = None;
        self.samples_seen();
    }

    fn samples_seen(&mut self) {
        let open = self.current_path.clone().or_else(|| self.samples.chosen.0.take());
        self.samples.chosen = (open, self.picked.clone());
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
            // Wat op schijf staat klopt (daar zijn verplaatste liedjes al bijgewerkt): hier niet eerst bewaren.
            self.samples.settled = self.samples.board.clone();
            let waiting = self.samples.go_to.take();
            self.samples_open_board(b);
            self.samples.go_to = waiting;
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
                        jobs.into_iter().map(|j| j.join().unwrap_or_else(|_| Err(anyhow::anyhow!(t!("lezen mislukt", "reading failed"))))).collect::<anyhow::Result<Vec<_>>>()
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
        self.samples.begin.clear();
        self.samples.ringing.clear();
    }

    /// Alleen deze soorten; nog een keer = weer alles.
    pub(super) fn samples_focus(&mut self, c: Cats) {
        self.samples.focus = if self.samples.focus == c { EVERYTHING } else { c };
    }

    /// Naar dit liedje: elk liedje heeft zijn eigen bord. Het bord van net blijft zoals het was. `here` = in
    /// Samples zelf gekozen; dan krijgt een nieuw, leeg bord dit liedje, ook al is er al een bord van.
    pub(super) fn samples_open_song(&mut self, path: &Path, title: &str, here: bool) {
        let key = crate::util::file_key(path);
        let own = self.samples.list.iter().flatten().find(|r| r.song.as_deref() == Some(&key)).map(|r| r.id.clone());
        let waiting = self.samples.board.pads.is_empty() && self.samples.board.song.is_none() && !self.samples.board.id.is_empty();
        if waiting && (here || own.is_none()) {
            // Een naam die je zelf al gaf blijft staan.
            if [Board::NEW.0, Board::NEW.1].contains(&self.samples.board.name.as_str()) {
                self.samples.board.name = title.to_string();
            }
        } else if self.samples.board.home() != Some(&key) {
            self.samples_open_board(own.and_then(|id| samples::load(&id)).unwrap_or_else(|| Board::fresh(title)));
        }
        if self.samples.board.song.as_ref().is_none_or(|s| s.0 != key) {
            self.samples_show_song(key, path, title);
        } else if self.samples.board.pads.is_empty() {
            self.samples.fill = Some(path.to_path_buf());
        }
        self.samples_sync_choice();
    }

    /// Klanken van nog een liedje op dit bord zetten: het bord blijft, het liedje erboven wisselt.
    pub(super) fn samples_add_song(&mut self, path: &Path, title: &str) {
        if !self.samples.board.pads.is_empty() {
            self.samples.board.of = self.samples.board.home().map(str::to_string);
        }
        self.samples_show_song(crate::util::file_key(path), path, title);
        self.samples_sync_choice();
    }

    fn samples_show_song(&mut self, key: String, path: &Path, title: &str) {
        self.samples_play(false);
        let s = &mut self.samples;
        s.board.song = Some((key, path.to_path_buf(), title.to_string()));
        (s.piece, s.one, s.sel, s.maker) = (None, None, None, None);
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
            self.toast_info(t!("In dit stuk is hiervan niets te horen. Kies een ander stuk of een andere soort.", "There is none of this in this piece. Choose another piece or another kind."));
            return;
        }
        self.samples_silence_pads();
        let n = pads.len();
        self.samples.board.lay(w.area, pads);
        (self.samples.sel, self.samples.one) = (None, None);
        self.toast_good(tf!("{} gevuld", "Filled {}", crate::i18n::count(n, "pad", "pads")));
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
            let (g, end) = (GROUP_SAMPLES_LISTEN, buf.len() / 2);
            a.play_buffer(buf, PlayOpts { slot: SLOT_NONE, start: 0, end, gain: 1.0, choke: Some(g), group: g, looped: false, main: false, bus: 0, join: 0, lock: None, sync: None });
        }
    }

    /// Een pad van de Launchpad of het scherm.
    pub(super) fn samples_event(&mut self, ev: PadEvent) {
        if self.samples.maker.is_some() {
            return self.maker_event(ev);
        }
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

    pub(super) fn samples_press(&mut self, pad: Pad, velocity: u8) {
        let Some(i) = self.samples.board.at(pad) else {
            // Een klank of stuk gekozen en dan een lege pad: daar komt het.
            if self.samples.one.is_some() || self.samples.piece.is_some() {
                self.samples_place(pad);
            }
            return;
        };
        let rate = self.game.audio_rate();
        let p = self.samples.board.pads[i].clone();
        if self.samples.begin.contains(&pad) || p.mode == PadMode::Loop && self.samples.ringing.get(&pad).is_some_and(|r| r.looped) {
            self.samples.begin.retain(|b| *b != pad);
            return self.samples_stop(pad, 0.02);
        }
        let ctx = self.ctx.clone();
        let Some(buf) = self.samples.sound(&p, rate, &self.deck.sources, &ctx) else {
            // Nog niet uitgeknipt: een lus begint zodra dat klaar is.
            if p.mode == PadMode::Loop {
                self.samples.begin.push(pad);
            }
            return;
        };
        let now = Instant::now();
        let looped = p.mode == PadMode::Loop;
        // Wat hierdoor stopt. Wachtte het zelf nog op de maat, dan komt het helemaal niet meer.
        let cut = |s: &SamplesState| -> Vec<(Pad, Instant)> {
            let stops = |o: &Pad| *o != pad && s.board.at(*o).is_some_and(|k| p.cuts(&s.board.pads[k]));
            s.ringing.iter().filter(|(o, _)| stops(o)).map(|(o, r)| (*o, r.from)).collect()
        };
        for (o, _) in cut(&self.samples).into_iter().filter(|c| c.1 > now) {
            self.samples_call_off(o);
        }
        let frames = buf.len() / 2;
        // Hard aanslaan klinkt harder, maar nooit onhoorbaar zacht. Een lus is een schakelaar: die klinkt
        // altijd zoals hij hoort, anders raken de delen van een beat uit balans.
        let gain = p.gain * if looped { 1.0 } else { (0.45 + 0.55 * f32::from(velocity.max(1)) / 127.0).min(1.0) };
        let (start, from, lock) = if looped { self.samples_join(&p, now, frames) } else { (now, now, None) };
        let Some(a) = &self.game.audio else { return };
        let me = group(pad);
        let o = PlayOpts { slot: SLOT_NONE, start: 0, end: frames, gain, choke: Some(me), group: me, looped, main: false, bus: 0, join: 0, lock, sync: None };
        if start <= now {
            a.play_buffer(buf, o);
        } else {
            a.at_by(start, OWNER_SAMPLES, me, Due::Play(o, Some(buf)));
        }
        // Pas nadat de nieuwe is ingevallen: die leest nog af waar de oude was.
        for (o, _) in cut(&self.samples) {
            let same = self.samples.board.at(o).is_some_and(|k| self.samples.board.pads[k].same_piece(&p));
            let secs = if same { 0.002 } else { 0.01 };
            if start <= now {
                a.release(group(o), secs);
                self.samples.ringing.remove(&o);
            } else {
                a.at_by(start, OWNER_SAMPLES, me, Due::Release(group(o), secs));
                if let Some(r) = self.samples.ringing.get_mut(&o) {
                    r.until = Some((start, pad));
                }
            }
        }
        self.samples.ringing.insert(pad, Ringing { from, secs: frames as f64 / f64::from(rate), looped, frames, id: sound_id(&p, rate), gain, until: None });
    }

    /// Wat voor deze pad nog gepland stond afzeggen; wat hij zou stoppen speelt gewoon door.
    fn samples_call_off(&mut self, pad: Pad) {
        if let Some(a) = &self.game.audio {
            a.cancel_by(OWNER_SAMPLES, group(pad));
        }
        self.samples.ringing.remove(&pad);
        self.samples.ringing.values_mut().filter(|r| r.until.is_some_and(|u| u.1 == pad)).for_each(|r| r.until = None);
    }

    pub(super) fn samples_stop(&mut self, pad: Pad, secs: f32) {
        self.samples_call_off(pad);
        if let Some(a) = &self.game.audio {
            a.release(group(pad), secs);
        }
    }

    /// Hoe een lus invalt naast wat er al loopt: (moment, begin van het stuk, waarmee gelijk). Hetzelfde
    /// stuk valt meteen in op dezelfde plek, zoals een spoor dat je weer aanzet; al het andere wacht op
    /// de volgende maat.
    fn samples_join(&self, p: &SamplePad, now: Instant, frames: usize) -> (Instant, Instant, Option<(u8, u32)>) {
        let s = &self.samples;
        let loops = || s.ringing.iter().filter(|(_, r)| r.looped).filter_map(|(q, r)| Some((*q, *r, &s.board.pads[s.board.at(*q)?])));
        let first = |q: &(Pad, Ringing, &SamplePad)| (q.1.until.is_some(), q.1.from, group(q.0));
        let same = loops().filter(|q| q.2.same_piece(p) && q.1.frames == frames && q.1.until.is_none()).min_by_key(first);
        let at_once = same.is_some();
        let Some((pad, r, q)) = same.or_else(|| loops().min_by_key(first)) else { return (now, now, None) };
        let bar = match &q.source {
            Source::Song { path, .. } => self.deck.known(path).and_then(|f| f.grid.as_ref().map(|g| 240.0 / g.bpm)).unwrap_or(r.secs),
            Source::File { .. } => r.secs,
        };
        // Een maat is een heel deel van de lus die al loopt, anders schuift het bij elk rondje op.
        let parts = if at_once { 1.0 } else { (r.secs / bar.max(0.1)).round().max(1.0) };
        let lock = Some((group(pad), (r.frames as f64 / parts).round() as u32));
        if r.from > now {
            return (r.from, r.from, lock);
        }
        let (wait, into) = join_in(now.duration_since(r.from).as_secs_f64(), r.secs / parts, at_once);
        let start = now + Duration::from_secs_f64(wait);
        (start, start.checked_sub(Duration::from_secs_f64(into)).unwrap_or(start), lock)
    }

    /// Een lus waarvan de pad veranderde (volume, toonhoogte, een vakje in je beat) verandert mee terwijl
    /// hij loopt, precies op de plek waar hij is.
    fn samples_follow_pads(&mut self, rate: u32) {
        let Some(a) = &self.game.audio else { return };
        let s = &mut self.samples;
        let now = Instant::now();
        for (pad, r) in s.ringing.iter_mut().filter(|(_, r)| r.looped && r.from <= now && r.until.is_none()) {
            let Some(p) = s.board.at(*pad).map(|i| &s.board.pads[i]) else { continue };
            let id = sound_id(p, rate);
            if (id, p.gain) == (r.id, r.gain) {
                continue;
            }
            let Some(buf) = s.sounds.get(&id).cloned().flatten().filter(|b| b.len() / 2 == r.frames) else { continue };
            let g = group(*pad);
            let lock = Some((g, r.frames as u32));
            a.play_buffer(buf, PlayOpts { slot: SLOT_NONE, start: 0, end: r.frames, gain: p.gain, choke: Some(g), group: g, looped: true, main: false, bus: 0, join: 0, lock, sync: None });
            (r.id, r.gain) = (id, p.gain);
        }
    }

    /// Lussen die op hun geluid wachtten beginnen samen, zodra het er allemaal is.
    fn samples_begin(&mut self, rate: u32) {
        if self.samples.begin.is_empty() {
            return;
        }
        let s = &self.samples;
        let ready = |p: &Pad| s.board.at(*p).is_none_or(|i| s.sounds.get(&sound_id(&s.board.pads[i], rate)).is_some_and(Option::is_some));
        if s.begin.iter().all(ready) {
            for p in std::mem::take(&mut self.samples.begin) {
                if !self.samples.ringing.contains_key(&p) && self.samples.board.at(p).is_some() {
                    self.samples_press(p, 127);
                }
            }
        }
    }

    // ---------- een klank bewaren voor de Studio ----------

    /// Wat er voor de Studio bewaard is van deze klank.
    pub(super) fn samples_cut(&mut self, p: &SamplePad) -> Option<crate::song::cuts::Cut> {
        let key = p.source.song_key()?;
        let all = self.samples.cuts.entry(key.to_string()).or_insert_with(|| crate::song::cuts::load(key));
        crate::song::cuts::for_sample(all, p).cloned()
    }

    /// Deze drum klinkt voortaan ook in de Studio en in elke cover van zijn liedje zoals hier.
    pub(super) fn samples_to_studio(&mut self, p: &SamplePad) {
        use crate::song::cuts::{self, Cut as Kept};
        let (Some(key), Some(kind)) = (p.source.song_key().map(str::to_string), p.loose_drum()) else { return };
        let voice = parts::info(&key).and_then(|i| samples::lay::Heard::of(&i).voice_at(kind, p.moments()));
        let rate = self.game.audio_rate();
        let cut = Kept::new(p, kind, voice.as_ref());
        let name = crate::song::kit::shown_name(&cut.name);
        match samples::render_as_song(p, &self.deck.sources, rate).and_then(|b| cuts::save(&key, cut, &b, rate)) {
            Ok(()) => {
                self.cuts_changed(&key);
                self.toast_good(tf!("Bewaard · {name} klinkt nu ook zo in de Studio en in je covers", "Saved · {name} now sounds like this in the Studio and in your covers too"));
            }
            Err(e) => self.toast_bad(tf!("Deze klank kan niet bewaard worden: {e:#}", "This sound can't be saved: {e:#}")),
        }
    }

    /// In de Studio en in covers weer de klank van het liedje zelf.
    pub(super) fn forget_cut(&mut self, key: &str, id: u32) {
        match crate::song::cuts::remove(key, id) {
            Ok(()) => {
                self.cuts_changed(key);
                self.toast_good(t!("In de Studio klinkt weer de klank van het liedje", "The Studio plays the song's own sound again"));
            }
            Err(e) => self.toast_bad(tf!("Dit kan niet bewaard worden: {e:#}", "This can't be saved: {e:#}")),
        }
    }

    fn cuts_changed(&mut self, key: &str) {
        self.samples.cuts.remove(key);
        if let Some(s) = self.game.song.as_mut().filter(|s| s.key == key) {
            s.load_sounds();
            self.game.refresh_buffers();
        }
    }

    // ---------- een beat uit elkaar ----------

    /// De losse drums van het liedje van deze pad; zegt wat er moet gebeuren als ze er niet zijn.
    pub(super) fn samples_kit(&mut self, p: &SamplePad) -> Option<Arc<Info>> {
        let here = self.samples.is_from_song(p);
        let info = match self.samples_facts().filter(|_| here) {
            Some(f) => f.info.clone(),
            None => p.source.song_key().and_then(parts::info).map(Arc::new),
        };
        let info = info.filter(|i| i.apart());
        if info.is_none() {
            self.toast_info(if here {
                t!("Kick, snare en hi-hat staan nog niet los. Kies eerst 'Opnieuw splitsen'", "Kick, snare and hi-hat aren't separate yet. Choose 'Split again' first")
            } else {
                t!("Kick, snare en hi-hat staan nog niet los. Open dit liedje en kies 'Opnieuw splitsen'", "Kick, snare and hi-hat aren't separate yet. Open this song and choose 'Split again'")
            });
        }
        info
    }

    /// De beat op deze pad uit elkaar halen, of zijn delen weer bij elkaar. Speelt hij, dan speelt hij door.
    pub(super) fn samples_apart(&mut self, pad: Pad) {
        let Some(i) = self.samples.board.at(pad) else { return };
        let p = self.samples.board.pads[i].clone();
        let parts = self.samples.board.parts_of(&p);
        let plays = |s: &SamplesState, q: &Pad| s.ringing.get(q).is_some_and(|r| r.looped);
        if !parts.is_empty() {
            if parts.iter().any(|q| plays(&self.samples, q)) && !plays(&self.samples, &pad) {
                self.samples_press(pad, 127);
            }
            for q in self.samples.board.put_together(p.set) {
                self.samples_stop(q, 0.01);
            }
            self.toast_good(tf!("De losse delen van {} zijn weer weg", "The separate parts of {} are gone again", p.shown()));
            return;
        }
        let info = if p.beat.is_some() { None } else { Some(self.samples_kit(&p)) };
        if info.as_ref().is_some_and(Option::is_none) {
            return;
        }
        match self.samples.board.pull_apart(i, info.flatten().as_deref()) {
            Ok(spots) => {
                if plays(&self.samples, &pad) {
                    self.samples.begin = spots;
                }
                self.toast_good(tf!("{} ligt nu ook in losse delen op je Launchpad", "{} is now also on your Launchpad in separate parts", p.shown()));
            }
            Err(e) => self.toast_info(&e),
        }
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
            // Eén kick voor alles heet gewoon Kick.
            let first = !self.cfg.sample_all && lay::single(o.cat) && !s.board.pads.iter().any(|p| p.cat == Some(o.cat));
            let p = o.pad(&f, pad, if first { o.cat.name().to_string() } else { named(o.cat.short()) });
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
        let name = named(cat.map_or(t!("Stuk", "Piece"), Cat::name));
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
        self.samples_stop(pad, 0.02);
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
                    self.toast_bad(tf!("Kan dit niet openen: {e:#}", "Can't open this: {e:#}"));
                    continue;
                }
            };
            let Some(pad) = self.samples.board.free() else {
                self.toast_info(t!("Alle pads zijn bezet", "All pads are taken"));
                break;
            };
            let name = path.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
            self.samples.board.put(SamplePad { pad, name, color: Rgb::new(255, 185, 30), source, end: secs.min(samples::MAX_SECS), ..SamplePad::blank() });
            self.samples.sel = Some(pad);
            n += 1;
        }
        if n > 0 {
            self.toast_good(if n == 1 { t!("Op een pad gezet", "Placed on a pad").to_string() } else { tf!("{n} bestanden op pads gezet", "Placed {n} files on pads") });
        }
    }

    // ---------- lichten ----------

    pub(super) fn samples_frame(&self, now: f64) -> Frame {
        if self.samples.maker.is_some() {
            return self.maker_frame();
        }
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
        if self.samples.maker.is_some() && !m.command {
            return self.maker_key(key);
        }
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

    /// Links: eerst je borden, daaronder alle liedjes. Eén zoekveld voor allebei.
    pub(super) fn samples_browser(&mut self, ui: &mut egui::Ui) {
        ui.add_space(2.0);
        ui.horizontal(|ui| {
            ui.add_space(6.0);
            step(ui, 1, t!("Kies een liedje", "Choose a song"));
        });
        ui.add_space(8.0);
        let find = self.shelf_search(ui);
        if std::mem::take(&mut self.samples.look_for) {
            find.request_focus();
        }
        ui.add_space(4.0);
        self.samples_boards(ui);
        ui.add_space(4.0);
        theme::browser_heading(ui, t!("Alle liedjes", "All songs"));
        let cur = self.samples.board.song.as_ref().map(|s| s.1.clone());
        match self.song_list(ui, cur.as_deref(), false) {
            Some(ShelfAct::Open(i)) => {
                let t = self.library.tracks[i].clone();
                self.samples_open_song(&t.path, &t.title, true);
            }
            Some(ShelfAct::Menu(i, r)) if !self.samples.board.pads.is_empty() => {
                let t = self.library.tracks[i].clone();
                r.context_menu(|ui| {
                    if ui
                        .button(theme::icon_text(icon::ADD, t!("Erbij op dit bord", "Add to this board")))
                        .on_hover_text(t!("Klanken van twee liedjes op één bord", "Sounds from two songs on one board"))
                        .clicked()
                    {
                        self.samples_add_song(&t.path, &t.title);
                        ui.close();
                    }
                });
            }
            _ => {}
        }
    }

    fn samples_boards(&mut self, ui: &mut egui::Ui) {
        let Some(rows) = self.samples.list.take() else { return };
        if theme::browser_heading_action(ui, t!("Mijn borden", "My boards"), icon::ADD, t!("Nieuw, leeg bord", "New, empty board")) {
            self.samples_new_board();
        }
        if rows.is_empty() {
            ui.horizontal(|ui| {
                ui.add_space(8.0);
                ui.add(egui::Label::new(theme::small_label(t!("Elk liedje dat je kiest krijgt vanzelf zijn eigen bord.", "Every song you choose gets its own board."))).wrap());
            });
        }
        let words: Vec<String> = self.deck.search.split_whitespace().map(str::to_lowercase).collect();
        let shown: Vec<&Row> = rows.iter().filter(|r| words.iter().all(|w| r.name.to_lowercase().contains(w.as_str()))).collect();
        let (mut open, mut act) = (None, None);
        // De liedjes eronder houden altijd de meeste ruimte.
        let max = (ui.available_height() * 0.36).max(90.0);
        egui::ScrollArea::vertical().id_salt("sample_boards").auto_shrink([false, true]).max_height(max).show(ui, |ui| {
            for r in shown {
                if let Some(n) = &mut self.samples.naming
                    && n.id == r.id
                    && !n.above
                {
                    let done = theme::name_field(ui, icon::GRID, &mut n.text, &mut n.fresh);
                    self.samples_named(done);
                    continue;
                }
                let on = r.id == self.samples.board.id;
                let resp = theme::browser_row(ui, icon::GRID, &r.name, Some(r.pads), on);
                if resp.double_clicked() {
                    act = Some((r.id.clone(), r.name.clone(), BoardAct::Rename));
                } else if resp.clicked() && !on {
                    open = Some(r.id.clone());
                }
                resp.context_menu(|ui| {
                    if let Some(a) = board_menu(ui) {
                        act = Some((r.id.clone(), r.name.clone(), a));
                    }
                });
            }
        });
        if self.samples.list.is_none() {
            self.samples.list = Some(rows);
        }
        if let Some(b) = open.and_then(|id| samples::load(&id)) {
            self.samples_open_board(b);
        }
        if let Some((id, name, a)) = act {
            self.samples_board_act(id, name, a, false);
        }
    }

    pub(super) fn samples_new_board(&mut self) {
        self.samples_open_board(Board::fresh(t!(Board::NEW.0, Board::NEW.1)));
    }

    /// Een bord laten zien, met het liedje waar het van is. Wat er open stond is dan al bewaard.
    fn samples_open_board(&mut self, mut b: Board) {
        self.samples_silence();
        if self.samples.board != self.samples.settled {
            self.samples_save();
        }
        // Vroeger kon er een ander liedje boven een bord staan dan waar de pads uit komen.
        let other = b.home_song().filter(|h| b.song.as_ref().is_none_or(|s| s.0 != h.0)).map(|(k, p)| (k.to_string(), p.to_path_buf()));
        if let Some((key, path)) = other {
            let title = title_of(&path, &self.library.tracks);
            b.song = Some((key, path, title));
        }
        if !b.pads.is_empty() {
            self.cfg.last_board = Some(b.id.clone());
        }
        self.samples.open(b);
        self.samples_sync_choice();
    }

    pub(super) fn samples_board_act(&mut self, id: String, name: String, act: BoardAct, above: bool) {
        match act {
            BoardAct::Rename => self.samples.naming = Some(NameEdit { id, text: name, fresh: true, above }),
            BoardAct::Copy => {
                let now = (self.samples.board.id == id).then(|| self.samples.board.clone());
                if let Some(mut b) = now.or_else(|| samples::load(&id)) {
                    b.id = crate::mix::new_id();
                    b.name = tf!("{} (kopie)", "{} (copy)", b.name);
                    self.samples_open_board(b);
                    self.samples_save();
                }
            }
            BoardAct::Delete => {
                samples::trash(&id);
                self.samples_refresh();
                if self.samples.board.id == id {
                    // Niet eerst nog bewaren: het bord ligt al in de prullenbak.
                    self.samples.settled = self.samples.board.clone();
                    let next = self.samples.list.iter().flatten().next().and_then(|r| samples::load(&r.id));
                    self.samples_open_board(next.unwrap_or_else(|| Board::fresh(t!(Board::NEW.0, Board::NEW.1))));
                }
                self.toast_undo(tf!("Bord '{name}' verwijderd", "Board '{name}' deleted"), Undo::Board(id));
            }
        }
    }

    /// Het typen van een naam is klaar (of afgebroken).
    pub(super) fn samples_named(&mut self, done: theme::Naming) {
        if done == theme::Naming::Busy {
            return;
        }
        if let Some(n) = self.samples.naming.take()
            && done == theme::Naming::Done
            && !n.text.trim().is_empty()
        {
            self.samples_rename(&n.id, n.text.trim());
        }
    }

    pub(super) fn samples_restored(&mut self, id: &str) {
        samples::restore(id);
        self.samples_refresh();
        if let Some(b) = samples::load(id) {
            self.samples_open_board(b);
        }
    }

    fn samples_rename(&mut self, id: &str, name: &str) {
        if self.samples.board.id == id {
            self.samples.board.name = name.to_string();
            self.samples_save();
        } else if let Some(mut b) = samples::load(id) {
            b.name = name.to_string();
            if let Err(e) = samples::save(&b) {
                self.toast_bad(tf!("Naam bewaren mislukt: {e:#}", "Couldn't save the name: {e:#}"));
            }
            self.samples_refresh();
        }
    }

    /// Een pad ergens anders laten beginnen of eindigen.
    pub(super) fn samples_trim(&mut self, pad: Pad, (from, to): (f64, f64)) {
        let Some(q) = self.samples.board.at(pad).map(|i| &mut self.samples.board.pads[i]) else { return };
        if from < 0.0 || to - from < 0.02 {
            return;
        }
        (q.start, q.end) = (from, to.min(from + samples::MAX_SECS));
        // Een beat en zijn delen blijven even lang, anders lopen ze niet meer gelijk.
        let (set, start, end) = (q.set, q.start, q.end);
        self.samples.board.pads.iter_mut().filter(|p| set > 0 && p.set == set).for_each(|p| (p.start, p.end) = (start, end));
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

/// De naam die een bord hoort te hebben, als het nog naar een ander liedje heet dan waar het van is. Een
/// naam die je zelf bedacht blijft staan.
fn right_name(b: &Board, tracks: &[Track]) -> Option<String> {
    let (key, path) = b.home_song()?;
    let title = match &b.song {
        Some((k, _, t)) if k == key => t.clone(),
        _ => title_of(path, tracks),
    };
    let other = b.name != title && b.of.is_none() && tracks.iter().any(|t| t.title == b.name && t.path != *path);
    other.then_some(title)
}

/// De titel van een liedje, ook als het niet in je bibliotheek staat.
pub(super) fn title_of(path: &Path, tracks: &[Track]) -> String {
    let found = tracks.iter().find(|t| t.path == path).map(|t| t.title.clone());
    found.unwrap_or_else(|| path.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default())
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
    fn a_board_is_not_called_after_another_song() {
        let track = |t: &str| Track { path: t.into(), title: t.into(), artist: String::new(), duration: 1.0, size: 0, mtime: 0, bpm: None, art: None };
        let tracks = [track("Eerste"), track("Tweede")];
        let mut b = Board { name: "Eerste".into(), song: Some(("k".into(), "Tweede".into(), "Tweede".into())), ..Board::default() };
        assert_eq!(right_name(&b, &tracks), Some("Tweede".to_string()));
        b.name = "Mijn bord".into();
        assert_eq!(right_name(&b, &tracks), None, "zelf bedacht");
        b.name = "Tweede".into();
        assert_eq!(right_name(&b, &tracks), None);
    }

    #[test]
    fn a_board_is_called_after_the_song_its_pads_come_from() {
        // Zo ging het vroeger mis: alle pads van het ene liedje, de naam en het liedje erboven van een ander.
        let track = |t: &str| Track { path: t.into(), title: t.into(), artist: String::new(), duration: 1.0, size: 0, mtime: 0, bpm: None, art: None };
        let tracks = [track("Eerste"), track("Tweede")];
        let pad = SamplePad { source: Source::Song { key: "2".into(), path: "Tweede".into(), parts: Vec::new() }, ..SamplePad::blank() };
        let mut b = Board { name: "Eerste".into(), song: Some(("1".into(), "Eerste".into(), "Eerste".into())), pads: vec![pad], ..Board::default() };
        assert_eq!(right_name(&b, &tracks), Some("Tweede".to_string()));
        b.of = Some("2".into());
        assert_eq!(right_name(&b, &tracks), None, "met opzet een tweede liedje erbij gelegd");
    }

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
    fn a_loop_waits_for_the_bar_or_falls_in_at_once() {
        // Midden in de maat: wachten tot de volgende.
        assert_eq!(join_in(2.5, 2.0, false), (1.5, 0.0));
        // Een tikje te laat: meteen, maar wel op de plek waar de ander al is.
        let (wait, into) = join_in(4.04, 2.0, false);
        assert!(wait == 0.0 && (into - 0.04).abs() < 1e-9);
        // Hetzelfde stuk: meteen meelopen.
        assert_eq!(join_in(2.5, 2.0, true), (0.0, 0.5));
    }

    #[test]
    fn every_pad_has_its_own_voice_group() {
        let g: std::collections::HashSet<u8> = Pad::all_grid().map(group).collect();
        assert_eq!(g.len(), 64);
        assert!(g.iter().all(|x| *x >= GROUP_SAMPLES && *x < GROUP_SAMPLES_LISTEN));
    }
}
