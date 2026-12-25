//! Van sessie naar geluid: clips op tempo en toonhoogte zetten en er een [`Score`] van maken.
//!
//! Rekken en noten uitrekenen kost tijd; dat gebeurt op achtergrondthreads en wordt onthouden. Een
//! clip die nog niet klaar is, klinkt gewoon nog even niet.

use super::{Clip, Content, Grid, Session, SourceCache, Tempo};
use crate::audio::SongBuffer;
use crate::audio::instruments::{PlayedNote, Sound, SoundBank, render_notes};
use crate::audio::rack::{LaneScore, MAX_LANES, Piece, Rack, Score};
use crate::audio::warp::{self, ClipRender, WarpPiece};
use crate::samples;
use crossbeam_channel::{Receiver, Sender, unbounded};
use std::collections::HashMap;
use std::sync::Arc;

/// Uitgerekend geluid van de inhoud van een clip.
#[derive(Clone, Debug)]
pub struct Rendered {
    pub buf: SongBuffer,
    /// Tel van de inhoud waar frame 0 bij hoort.
    pub first: f64,
    /// Piek per stukje (`WAVE` per seconde), voor op het scherm.
    pub wave: Arc<Vec<f32>>,
}

pub const WAVE: f64 = 100.0;

enum State {
    Busy,
    Ready(Rendered),
    Failed(String),
}

struct Job {
    key: String,
    content: Content,
    sound: Sound,
    pitch: f32,
    bpm: f64,
    rate: u32,
    bank: Option<Arc<SoundBank>>,
}

/// Grens voor uitgerekend geluid in het geheugen (samples, ± 1,2 GB).
const MAX_FLOATS: usize = 300_000_000;

/// Wat er nodig is om te rekenen: samplefrequentie en de SoundFont, als die er is.
#[derive(Clone)]
pub struct Setup {
    pub rate: u32,
    pub bank: Option<Arc<SoundBank>>,
}

pub struct Renderer {
    done: HashMap<String, (u64, State)>,
    clock: u64,
    jobs: Sender<Job>,
    results: Receiver<(String, Result<Rendered, String>)>,
    pub sources: SourceCache,
    /// Neemt toe als er iets klaar is.
    pub generation: u64,
}

impl Renderer {
    pub fn new(sources: SourceCache, wake: impl Fn() + Send + Sync + 'static) -> Self {
        let (jobs, rx) = unbounded::<Job>();
        let (tx, results) = unbounded();
        let wake = Arc::new(wake);
        for i in 0..3 {
            let (rx, tx, sources, wake) = (rx.clone(), tx.clone(), sources.clone(), wake.clone());
            let _ = std::thread::Builder::new().name(format!("looper-{i}")).spawn(move || {
                for j in rx {
                    // Loopt het rekenen vast op één clip, dan zegt die clip dat; de rest gaat door.
                    let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| render(&j, &sources)));
                    let r = r.unwrap_or_else(|_| Err(anyhow::anyhow!(t!("dit stuk kon niet uitgerekend worden", "this part could not be rendered")))).map_err(|e| format!("{e:#}"));
                    if tx.send((j.key, r)).is_err() {
                        return;
                    }
                    wake();
                }
            });
        }
        Self { done: HashMap::new(), clock: 0, jobs, results, sources, generation: 0 }
    }

    /// Wat klaar is ophalen; geeft fouten terug om te laten zien.
    pub fn poll(&mut self) -> Vec<String> {
        let mut errors = Vec::new();
        for (key, r) in self.results.try_iter() {
            self.generation += 1;
            let state = match r {
                Ok(x) => State::Ready(x),
                Err(e) => {
                    errors.push(e.clone());
                    State::Failed(e)
                }
            };
            self.done.insert(key, (self.clock, state));
        }
        errors
    }

    /// Nog bezig met iets?
    pub fn busy(&self) -> bool {
        self.done.values().any(|x| matches!(x.1, State::Busy))
    }

    /// Alles vergeten (andere geluidskaart of SoundFont).
    pub fn clear(&mut self) {
        self.done.clear();
        self.sources.clear();
        self.generation += 1;
    }

    /// Een sampleboard is veranderd: opnieuw uitrekenen.
    pub fn forget_board(&mut self, id: &str) {
        let tag = format!("b{id}|");
        self.done.retain(|k, _| !k.starts_with(&tag));
        self.generation += 1;
    }

    /// Het geluid van een clip, of `None` als het nog uitgerekend wordt (dat begint dan vanzelf).
    pub fn get(&mut self, c: &Clip, sound: &Sound, bpm: f64, setup: &Setup) -> Option<Rendered> {
        let key = key(c, sound, bpm, setup)?;
        self.clock += 1;
        let now = self.clock;
        if let Some((used, state)) = self.done.get_mut(&key) {
            *used = now;
            return match state {
                State::Ready(r) => Some(r.clone()),
                _ => None,
            };
        }
        self.done.insert(key.clone(), (now, State::Busy));
        let _ = self.jobs.send(Job { key, content: c.content.clone(), sound: sound.clone(), pitch: c.pitch, bpm, rate: setup.rate, bank: setup.bank.clone() });
        None
    }

    /// Golfvorm van een clip, als hij al uitgerekend is.
    pub fn peek(&self, c: &Clip, sound: &Sound, bpm: f64, setup: &Setup) -> Option<&Rendered> {
        match &self.done.get(&key(c, sound, bpm, setup)?)?.1 {
            State::Ready(r) => Some(r),
            _ => None,
        }
    }

    /// Waarom een clip stil blijft.
    pub fn error(&self, c: &Clip, sound: &Sound, bpm: f64, setup: &Setup) -> Option<&str> {
        match &self.done.get(&key(c, sound, bpm, setup)?)?.1 {
            State::Failed(e) => Some(e),
            _ => None,
        }
    }

    /// Het langst niet gebruikte weggooien als het te veel geheugen wordt.
    fn tidy(&mut self) {
        let size = |s: &State| if let State::Ready(r) = s { r.buf.len() } else { 0 };
        let mut total: usize = self.done.values().map(|x| size(&x.1)).sum();
        while total > MAX_FLOATS {
            let Some(k) = self.done.iter().filter(|x| size(&x.1.1) > 0).min_by_key(|x| x.1.0).map(|x| x.0.clone()) else { break };
            total -= self.done.remove(&k).map_or(0, |x| size(&x.1));
        }
    }

    /// De hele sessie als partituur voor de sporenspeler.
    pub fn compile(&mut self, s: &Session, setup: &Setup, o: &Options) -> Score {
        let beat = 60.0 / s.bpm * f64::from(setup.rate);
        let mut lanes = Vec::with_capacity(s.lanes.len());
        for (i, l) in s.lanes.iter().enumerate().take(MAX_LANES) {
            let mut piece = |c: &Clip, start: f64, len: f64| self.piece(c, &l.sound, s.bpm, setup, (start * beat).round(), len * beat);
            let pieces: Vec<Piece> = if o.arrangement { l.clips.iter().filter_map(|c| piece(c, c.start, c.len)).collect() } else { Vec::new() };
            // Een loop gaat door tot je hem stopt.
            let slots = if o.loops { l.slots.iter().map(|c| c.as_ref().and_then(|c| piece(c, 0.0, 1e7))).collect() } else { Vec::new() };
            lanes.push(LaneScore { gain: if s.audible(i) { l.gain } else { 0.0 }, fx: l.fx, pieces, slots });
        }
        self.tidy();
        let frames = |b: f64| (b * beat).round() as u64;
        Score {
            lanes,
            region: s.region.filter(|_| o.region).map(|(a, b)| (frames(a), frames(b))),
            arrangement: o.arrangement,
            end: if o.arrangement && o.stop_at_end { frames(s.length()) } else { 0 },
            click: o.click.then_some((beat, super::BAR as u32)),
            echo: s.echo.params(s.bpm as f32),
        }
    }

    fn piece(&mut self, c: &Clip, sound: &Sound, bpm: f64, setup: &Setup, start: f64, len: f64) -> Option<Piece> {
        let r = self.get(c, sound, bpm, setup)?;
        let beat = 60.0 / bpm * f64::from(setup.rate);
        Some(Piece {
            buf: r.buf,
            start: start as u64,
            len: len.round().max(1.0) as u64,
            from: ((c.offset - r.first) * beat).round() as i64,
            period: (c.period() * beat).round() as u64,
            fade_in: (c.fade_in * beat) as u64,
            fade_out: (c.fade_out * beat) as u64,
            gain: c.gain,
        })
    }

    /// Staat alles op de tijdlijn klaar voor een export? Wat niet kan, telt als klaar.
    pub fn complete(&mut self, s: &Session, setup: &Setup) -> bool {
        let mut all = true;
        for l in &s.lanes {
            for c in &l.clips {
                let wanted = key(c, &l.sound, s.bpm, setup).is_some();
                if wanted && self.get(c, &l.sound, s.bpm, setup).is_none() && self.error(c, &l.sound, s.bpm, setup).is_none() {
                    all = false;
                }
            }
        }
        all
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Options {
    /// De tijdlijn laten klinken.
    pub arrangement: bool,
    /// De loopvakjes klaarzetten.
    pub loops: bool,
    pub region: bool,
    pub click: bool,
    pub stop_at_end: bool,
}

/// Waaraan uitgerekend geluid herkend wordt; `None` = hier valt niets uit te rekenen.
fn key(c: &Clip, sound: &Sound, bpm: f64, setup: &Setup) -> Option<String> {
    let rate = setup.rate;
    Some(match &c.content {
        Content::Audio(a) => {
            // Zonder rekken maakt het tempo niet uit.
            let tempo = if a.tempo == Tempo::Free && a.cut.is_none() { String::new() } else { format!("{bpm:.4}") };
            format!("a{}|{:?}{:?}|{:.2}|{tempo}|{rate}", a.source.id(), a.tempo, a.cut, c.pitch)
        }
        Content::Notes(p) => {
            if !sound.renders() || sound.needs_font() && setup.bank.is_none() {
                return None;
            }
            let bytes = serde_json::to_vec(&p.notes).ok()?;
            format!("{}|{:x}|{}|{:.1}|{bpm:.4}|{rate}", sound.key(), crate::util::fnv1a(&bytes), p.period, c.pitch)
        }
    })
}

fn render(j: &Job, sources: &SourceCache) -> anyhow::Result<Rendered> {
    let (buf, first) = match &j.content {
        Content::Audio(a) => render_audio(a, j.pitch, j.bpm, j.rate, sources)?,
        Content::Notes(p) => {
            let spb = 60.0 / j.bpm;
            let up = |k: u8| if j.sound.is_drum() { k } else { (f32::from(k) + j.pitch).round().clamp(0.0, 127.0) as u8 };
            let notes: Vec<PlayedNote> = p.notes.iter().map(|n| PlayedNote { at: n.at * spb, len: n.len * spb, key: up(n.key), vel: n.vel }).collect();
            // Een sampleboard: eerst de pads die voorkomen.
            let mut pads: HashMap<u8, (SongBuffer, f32, bool)> = HashMap::new();
            if let Sound::Board { id, .. } = &j.sound {
                let board = samples::load(id).ok_or_else(|| anyhow::anyhow!(t!("het sampleboard is verwijderd", "the sample board was deleted")))?;
                for pad in board.pads.iter().filter(|p| notes.iter().any(|n| n.key == samples::pad_note(p.pad))) {
                    pads.insert(samples::pad_note(pad.pad), (samples::render_pad(pad, sources, j.rate)?, pad.gain, pad.mode != samples::PadMode::Once));
                }
            }
            (Arc::new(render_notes(&j.sound, j.bank.as_deref(), &|k| pads.get(&k).cloned(), j.rate, &notes, p.period * spb)), 0.0)
        }
    };
    let step = ((f64::from(j.rate) / WAVE) as usize).max(1) * 2;
    let wave = buf.chunks(step).map(|c| c.iter().fold(0.0f32, |m, x| m.max(x.abs())).min(1.0)).collect();
    Ok(Rendered { buf, first, wave: Arc::new(wave) })
}

fn render_audio(a: &super::AudioClip, pitch: f32, bpm: f64, rate: u32, sources: &SourceCache) -> anyhow::Result<(SongBuffer, f64)> {
    let src = sources.get(&a.source, rate)?;
    let dur = src.len() as f64 / 2.0 / f64::from(rate);
    let grid = match a.tempo {
        Tempo::Free => Grid::fixed(bpm, 0.0),
        Tempo::Fixed { bpm, anchor } => Grid::fixed(bpm, anchor),
        Tempo::Song { factor } => {
            let key = a.source.song_key().unwrap_or_default();
            let found = Grid::of_song(key).or_else(|| match &a.source {
                super::Source::Song { path, .. } => crate::analysis::analyze_file(path).ok().and_then(|(_, an)| Grid::of(&an)),
                super::Source::File { .. } => None,
            });
            found.ok_or_else(|| anyhow::anyhow!(t!("het tempo van dit liedje is niet bekend", "the tempo of this song is unknown")))?.scaled(factor)
        }
    };
    let (from, to) = a.cut.map_or((grid.beat(0.0), grid.beat(dur)), |(f, l)| (f, f + l));
    let spb = 60.0 / bpm;
    let length = (to - from) * spb;
    if length <= 0.0 || length > warp::MAX_SECONDS {
        anyhow::bail!(t!("dit stuk is te lang om op tempo te zetten", "this part is too long to put on tempo"));
    }
    // Vast tempo: één verhouding. Anders per maat, precies op de tellen.
    let mut pieces = Vec::new();
    let step = if grid.steady() { to - from } else { super::BAR };
    let mut b = from;
    while b < to - 1e-6 {
        let e = (b + step).min(to);
        let (s0, s1) = (grid.time(b), grid.time(e));
        pieces.push(WarpPiece { at: (b - from) * spb, src: s0, rate: ((s1 - s0) / ((e - b) * spb)).clamp(0.05, 20.0) });
        b = e;
    }
    let worst = pieces.iter().map(|p| (p.rate - 1.0).abs()).fold(0.0, f64::max);
    let frames = (length * f64::from(rate)).round() as usize;
    if pitch.abs() < 0.005 && pieces.len() == 1 && worst < 5e-5 {
        // Zelfde tempo: het origineel, onaangeraakt.
        let start = (pieces[0].src * f64::from(rate)).round() as i64;
        if start == 0 && src.len() / 2 == frames {
            return Ok((src, from));
        }
        let mut out = vec![0.0f32; frames * 2];
        for (i, f) in out.as_chunks_mut::<2>().0.iter_mut().enumerate() {
            let k = start + i as i64;
            if k >= 0
                && let Some(x) = src.get(k as usize * 2..k as usize * 2 + 2)
            {
                f.copy_from_slice(x);
            }
        }
        return Ok((Arc::new(out), from));
    }
    // Een verschil dat je niet hoort (3 cent) gaat zonder rekken: dat blijft het schoonst.
    let clip = ClipRender { pieces, length, keep_pitch: worst >= 0.002 || pitch.abs() >= 0.005, fade_in: 0.0, fade_out: 0.0 };
    Ok((Arc::new(warp::stretch(&src, rate, &clip, pitch)), from))
}

/// De tijdlijn mengen tot stereo, met uitklank. `None` = afgebroken.
pub fn bounce(score: &Score, rate: u32, frames: u64, progress: impl FnMut(f32) -> bool) -> Option<Vec<f32>> {
    let score = Arc::new(Score { region: None, end: 0, click: None, arrangement: true, ..score.clone() });
    let mut out = Rack::render(rate, score, 0, frames, u64::from(rate) * 3, progress)?;
    let keep = frames as usize * 2;
    let last = out.iter().rposition(|x| x.abs() > 3e-4).map_or(0, |i| i + 2);
    out.truncate(last.max(keep).min(out.len()) & !1);
    // Te hard: alles samen iets zachter in plaats van vervormen.
    let peak = out.iter().fold(0.0f32, |m, x| m.max(x.abs()));
    if peak > 0.98 {
        out.iter_mut().for_each(|x| *x *= 0.98 / peak);
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::super::{AudioClip, Note, Pattern, Source};
    use super::*;

    const RATE: u32 = 22_050;
    const TIMELINE: Options = Options { arrangement: true, loops: false, region: false, click: false, stop_at_end: false };

    fn setup() -> Setup {
        Setup { rate: RATE, bank: None }
    }

    fn mixed(s: &Session, secs: f64) -> Vec<f32> {
        let mut r = Renderer::new(SourceCache::default(), || {});
        for _ in 0..600 {
            r.poll();
            if r.complete(s, &setup()) {
                let score = r.compile(s, &setup(), &TIMELINE);
                return bounce(&score, RATE, (secs * f64::from(RATE)) as u64, |_| true).unwrap();
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        panic!("niet klaar");
    }

    /// Een tik per halve seconde (120 BPM), eerste tik op 0,25 s.
    fn clicks(dir: &std::path::Path) -> std::path::PathBuf {
        let mut v = vec![0.0f32; RATE as usize * 2 * 8];
        let n = RATE as usize / 100;
        for k in 0..15 {
            let at = ((0.25 + f64::from(k) * 0.5) * f64::from(RATE)) as usize;
            for i in 0..n {
                let x = (i as f32 * 0.4).sin() * 0.8 * (1.0 - i as f32 / n as f32);
                v[(at + i) * 2] = x;
                v[(at + i) * 2 + 1] = x;
            }
        }
        let p = dir.join("c.wav");
        crate::audio::engine::write_wav(&p, RATE, &v).unwrap();
        p
    }

    fn onsets(b: &[f32]) -> Vec<f64> {
        let mut out: Vec<f64> = Vec::new();
        for (i, f) in b.as_chunks::<2>().0.iter().enumerate() {
            let t = i as f64 / f64::from(RATE);
            if f[0].abs() > 0.15 && out.last().is_none_or(|l| t - l > 0.1) {
                out.push(t);
            }
        }
        out
    }

    #[test]
    fn audio_follows_the_session_tempo() {
        let d = tempfile::tempdir().unwrap();
        let audio = AudioClip { source: Source::File { path: clicks(d.path()) }, tempo: Tempo::Fixed { bpm: 120.0, anchor: 0.25 }, cut: None };
        for bpm in [120.0, 150.0] {
            let mut s = Session::fresh("t");
            s.bpm = bpm;
            s.place(0, Clip::new("c", 4.0, 8.0, Content::Audio(audio.clone())));
            let beat = 60.0 / bpm;
            let at = onsets(&mixed(&s, 12.0 * beat));
            assert_eq!(at.len(), 8, "{bpm}: {at:?}");
            for (k, t) in at.iter().enumerate() {
                assert!((t - (4 + k) as f64 * beat).abs() < 0.015, "{bpm} tik {k}: {t}");
            }
        }
    }

    #[test]
    fn notes_become_a_loop() {
        let mut s = Session::fresh("t");
        let note = |at| Note { at, len: 0.25, key: 36, vel: 110, ch: 9 };
        s.place(0, Clip::new("beat", 0.0, 8.0, Content::Notes(Pattern { period: 2.0, notes: vec![note(0.0), note(1.0)], voices: vec![] })));
        let out = mixed(&s, 4.0);
        let loud = |t: f64| out[(t * f64::from(RATE)) as usize * 2..][..2000].iter().fold(0.0f32, |m, x| m.max(x.abs())) > 0.2;
        assert!((0..8).all(|k| loud(f64::from(k) * 0.5)), "elke tel een kick, ook in de herhalingen");
    }

    #[test]
    fn nothing_is_rendered_for_the_keyboard_itself() {
        let c = Clip::new("x", 0.0, 4.0, Content::Notes(Pattern { period: 4.0, ..Default::default() }));
        assert!(key(&c, &Sound::Keyboard, 120.0, &setup()).is_none());
        assert!(key(&c, &Sound::Font { bank: 0, patch: 0, name: String::new() }, 120.0, &setup()).is_none());
        assert_ne!(key(&c, &Sound::Drums, 120.0, &setup()), key(&c, &Sound::Drums, 121.0, &setup()));
    }
}
