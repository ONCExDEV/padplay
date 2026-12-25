//! Afspelen met lage vertraging: een kleine mixer die stukjes geluid start en stopt.
//!
//! De mixer kent meerdere bronnen ("slots"): het liedje zelf, de melodie en de drums apart,
//! een metronoomtik en eigen samples. Elke stem hoort bij een groep; een nieuwe stem kan een
//! groep eerst laten stoppen ("choke"), zodat melodie-stukjes netjes op elkaar aansluiten
//! terwijl drums er gewoon doorheen blijven klinken.

use super::fx::{BUS_PIANO, BUS_PROJECT, BUSES, Bus, Delay, MasterParams, Reverb, TrackFx};
use super::perform::Perform;
use super::rack::{Launch, Rack, Score};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, SizedSample};
use crossbeam_channel::{Receiver, Sender, unbounded};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::time::{Duration, Instant};

pub type SongBuffer = Arc<Vec<f32>>;

/// Bronnen in de mixer.
pub const SLOT_SONG: u8 = 0;
pub const SLOT_MELODY: u8 = 1;
pub const SLOT_DRUMS: u8 = 2;
pub const SLOT_CLICK: u8 = 3;
/// Kick, snare, hi-hat en toms van het liedje, elk apart (vier slots).
pub const SLOT_KIT: u8 = 4;
/// Eerste slot voor eigen samples (tot `MAX_SLOTS`).
pub const SLOT_USER: u8 = 8;
pub const MAX_SLOTS: usize = 64;
/// Geen slot: de stem heeft een eigen buffer en stopt dus niet als er een slot wisselt.
pub const SLOT_NONE: u8 = 255;

/// Groepen voor "choke": een nieuwe stem stopt de stemmen in dezelfde groep.
pub const GROUP_MELODY: u8 = 1;
pub const GROUP_DRUM: u8 = 2;
pub const GROUP_CLICK: u8 = 3;
/// Drumgroepen per soort (hi-hats stoppen elkaar, kicks niet), 10 + soort.
pub const GROUP_DRUM_KIND: u8 = 10;
/// Beat maken: 40 + spoor (zodat een spoor zichzelf kan afkappen). Gebruikt door het archief.
#[allow(dead_code)]
pub const GROUP_BEAT: u8 = 40;
/// Beat maken: hi-hats van alle sporen kappen elkaar af. Gebruikt door het archief.
#[allow(dead_code)]
pub const GROUP_BEAT_HATS: u8 = 60;
/// De afspeelbalk. Stopt niet mee met `stop_all` (dat is voor het spel, de Studio en projecten).
pub const GROUP_PLAYER: u8 = 61;
/// Luisterfragment bij "Naam aanpassen".
pub const GROUP_LISTEN: u8 = 62;
/// Live gespeelde noten (toetsenbord op het raster): 128 + toets. Gebruikt door het archief.
#[allow(dead_code)]
pub const GROUP_KEYS: u8 = 128;

/// Samples: 128 + pad. Deelt de nummers met de toetsen; die twee klinken nooit tegelijk.
pub const GROUP_SAMPLES: u8 = 128;
/// Samples: even luisteren naar een klank, zonder een pad te storen.
pub const GROUP_SAMPLES_LISTEN: u8 = 192;

/// Van wie geplande stemmen zijn (zodat de piano de beat niet stopt en andersom).
pub const OWNER_BEAT: u8 = 0;
#[allow(dead_code)]
pub const OWNER_PIANO: u8 = 1;
pub const OWNER_PROJECT: u8 = 2;
pub const OWNER_SAMPLES: u8 = 3;
/// Drums die PadPlay in een cover meespeelt.
pub const OWNER_KIT: u8 = 4;
pub const GROUP_PROJECT_ARRANGEMENT: u8 = 69;
/// Groepen 70..=127 zijn voor geïmporteerde projecten (choke per pagina, opnieuw starten per pad);
/// 128 en hoger zijn van de toetsen (128 + noot).
pub const GROUP_PROJECT_FIRST: u8 = 70;
pub const GROUP_PROJECT_LAST: u8 = 127;

/// Een SoundFont-synthesizer die live meespeelt (piano, MIDI-keyboard).
pub type LiveSynth = Box<rustysynth::Synthesizer>;

/// Iets dat op een vast frame moet gebeuren.
#[derive(Clone)]
#[allow(dead_code)] // `Midi` gebruikt de piano uit het archief
pub enum Due {
    Play(PlayOpts, Option<SongBuffer>),
    Release(u8, f32),
    /// Een MIDI-bericht voor de live synthesizer.
    Midi([u8; 3]),
}

#[derive(Clone)]
struct Pending {
    at: u64,
    owner: u8,
    /// Voor wie dit gepland staat, zodat die ene het weer kan afzeggen (0 = niemand in het bijzonder).
    by: u8,
    what: Due,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PlayOpts {
    pub slot: u8,
    /// Frames (niet samples) in de bron.
    pub start: usize,
    pub end: usize,
    pub gain: f32,
    /// Deze groep eerst stoppen.
    pub choke: Option<u8>,
    /// Groep van deze stem.
    pub group: u8,
    /// Herhalen tot hij gestopt wordt.
    pub looped: bool,
    /// Telt mee voor de afspeelpositie van het liedje.
    pub main: bool,
    /// Mixerkanaal (effecten); 0 = zonder effecten.
    pub bus: u8,
    /// Naadloos doorlopen (frames, 0 = uit): speelt er in de choke-groep al een stem uit dezelfde
    /// bron die binnen deze afstand van `start` zit, dan loopt die gewoon door tot `end` in plaats
    /// van opnieuw te beginnen. Zo geeft een iets te vroege of te late druk geen hapering.
    pub join: u32,
    /// Gelijk oplopen met de lus in deze groep: (groep, frames). De plek binnen elk stuk van zoveel frames
    /// wordt overgenomen, dus op de sample gelijk, ook als het startmoment er een tikje naast zit.
    pub lock: Option<(u8, u32)>,
    /// Gelijk met het liedje (frame in het liedje): begint precies als het liedje daar is. Alleen voor een
    /// stem die [`SYNC_EARLY`] te vroeg gestart wordt; zo maakt het niet uit of de klok er een tikje naast zit.
    pub sync: Option<usize>,
}

/// Zoveel eerder (s) wordt een stem met `sync` gestart.
pub const SYNC_EARLY: f64 = 0.02;

/// Hoe lang een stem in- en uitfadet (frames).
fn fades(rate: u32) -> (u32, u32) {
    let ms = (rate / 1000).max(1);
    (ms * 2, ms * 6)
}

/// Hoe hard frame `i` klinkt van een stuk van `len` frames dat in zijn geheel gespeeld wordt.
pub fn edge(i: usize, len: usize, rate: u32) -> f32 {
    let (fade_in, fade_out) = fades(rate);
    (i as f32 / fade_in as f32).min(1.0) * ((len - i.min(len)) as f32 / fade_out as f32).min(1.0)
}

impl PlayOpts {
    /// Een stukje van het liedje (melodie-groep, stopt het vorige stukje).
    pub fn song(start: usize, end: usize, choke: bool) -> Self {
        Self { slot: SLOT_SONG, start, end, gain: 1.0, choke: choke.then_some(GROUP_MELODY), group: GROUP_MELODY, looped: false, main: true, bus: 0, join: 0, lock: None, sync: None }
    }

    /// Een losse klank (drum, sample) die niets anders stopt.
    pub fn one_shot(slot: u8, start: usize, end: usize, group: u8) -> Self {
        Self { slot, start, end, gain: 1.0, choke: None, group, looped: false, main: false, bus: 0, join: 0, lock: None, sync: None }
    }
}

#[allow(dead_code)] // effecten en live synthesizer: gebruikt door het archief (Beat maken, piano)
enum Cmd {
    SetBuffer(u8, Option<SongBuffer>),
    Play(PlayOpts),
    /// Een eigen buffer spelen (noot, drumklank) zonder slot.
    PlayBuf(SongBuffer, PlayOpts),
    /// Op een vast moment (nanoseconden sinds de start van de engine) iets doen.
    At(u64, u8, u8, Due),
    /// Een groep zacht laten uitklinken (seconden).
    Release(u8, f32),
    /// Alles wat nog gepland staat van deze eigenaar vergeten.
    CancelScheduled(u8),
    /// Alleen wat er voor één pad gepland stond (eigenaar, voor wie).
    CancelBy(u8, u8),
    StopAll,
    SetVolume(f32),
    SetFx(u8, TrackFx),
    SetMaster(MasterParams),
    /// Keten na het optellen voor het projectkanaal (Limiter e.d. uit het project).
    SetProjectChain(Option<Box<crate::audio::mastering::BusChain>>),
    LiveSynth(Option<LiveSynth>),
    Midi([u8; 3]),
    /// Alle noten van de live synthesizer los (en het pedaal omhoog).
    LiveOff,
    /// De sporenspeler (Looper, Samples).
    RackScore(Arc<Score>),
    RackPlay(u64),
    RackStop,
    RackLaunch(u8, u64, Option<Launch>),
    RackClear,
    /// Een live effect: nummer en hoe sterk (0 = uit).
    Perform(u8, f32),
    /// Seconden per tel, voor de effecten die in de maat lopen.
    PerformBeat(f32),
    PerformOff,
    /// Alles wat klinkt ook hierheen sturen (`None` = stoppen).
    Tap(Option<Tap>),
}

/// Meeluisteren met de uitvoer, voor een opname. De blokken komen gevuld uit `full` en gaan leeg
/// terug via `empty`, zodat de audiothread zelf geen geheugen hoeft te vragen.
pub struct Tap {
    full: Sender<Vec<f32>>,
    empty: Receiver<Vec<f32>>,
    block: Vec<f32>,
}

/// De kant van de opname: gevulde blokken (stereo) en waar ze leeg naar terug gaan.
pub struct TapEnd {
    pub full: Receiver<Vec<f32>>,
    pub empty: Sender<Vec<f32>>,
}

const TAP_BLOCK: usize = 2048;

impl Tap {
    fn push(&mut self, l: f32, r: f32) {
        self.block.push(l);
        self.block.push(r);
        if self.block.len() >= TAP_BLOCK {
            self.flush();
        }
    }

    fn flush(&mut self) {
        // Is er geen leeg blok, dan loopt de opname ver achter; dan liever een gat dan een hapering.
        let Ok(mut next) = self.empty.try_recv() else {
            self.block.clear();
            return;
        };
        next.clear();
        let _ = self.full.send(std::mem::replace(&mut self.block, next));
    }
}

/// Gedeelde toestand die de audio-thread bijwerkt (zonder locks).
pub struct EngineInfo {
    playhead: AtomicU64,
    stamp_nanos: AtomicU64,
    latency_nanos: AtomicU64,
    level: AtomicU32,
    active: AtomicBool,
    /// Sporenspeler: plek op de tijdlijn aan het begin van de laatste callback (op `stamp_rack`).
    rack_pos: AtomicU64,
    rack_stamp: AtomicU64,
    rack_playing: AtomicBool,
    /// De geluidskaart is weg, of Windows is van uitgang gewisseld: er klinkt niets meer.
    lost: AtomicBool,
}

pub struct AudioEngine {
    cmd: Sender<Cmd>,
    /// Gebruikte `Score`s komen hier terug, zodat ze niet op de audiothread worden opgeruimd.
    old_scores: Receiver<Arc<Score>>,
    old_taps: Receiver<Tap>,
    /// Geluid waar niemand meer naar luistert; hier opruimen kost de audiothread geen tijd.
    old_sounds: Receiver<SongBuffer>,
    info: Arc<EngineInfo>,
    started: Instant,
    pub sample_rate: u32,
    pub device_name: String,
    /// Vaste buffergrootte in frames die echt gebruikt wordt (`None` = standaard van het apparaat).
    pub buffer_frames: Option<u32>,
    /// Uitleg als de gevraagde buffer niet kon en PadPlay is teruggevallen.
    pub buffer_note: Option<String>,
    stop: Option<Sender<()>>,
}

/// Keuzes voor de audiobuffer in Instellingen (frames; `None` = standaard van het apparaat).
pub const BUFFER_CHOICES: [Option<u32>; 5] = [None, Some(128), Some(256), Some(512), Some(1024)];

/// Naam van een bufferkeuze voor in de interface.
pub fn buffer_label(frames: Option<u32>) -> String {
    match frames {
        None => t!("Standaard", "Default").into(),
        Some(n) => format!("{n} frames"),
    }
}

/// Wat er met een gevraagde buffer gebeurt voor een apparaat dat `range` (min, max) ondersteunt.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BufferPlan {
    /// Standaard van het apparaat.
    Default,
    /// Deze vaste grootte proberen.
    Fixed(u32),
    /// Past niet bij het apparaat: standaard gebruiken, met deze uitleg.
    Fallback(String),
}

/// Bepaalt of een gevraagde bufferkeuze past bij het bereik van het apparaat.
pub fn plan_buffer(wanted: Option<u32>, range: Option<(u32, u32)>) -> BufferPlan {
    let Some(n) = wanted else { return BufferPlan::Default };
    match range {
        Some((min, max)) if n < min || n > max => BufferPlan::Fallback(tf!(
            "Buffer van {n} frames past niet bij dit apparaat (toegestaan: {min} tot {max}); de standaardbuffer wordt gebruikt",
            "A buffer of {n} frames does not fit this device (allowed: {min} to {max}); using the default buffer"
        )),
        _ => BufferPlan::Fixed(n),
    }
}

#[derive(Clone, Debug)]
struct Voice {
    /// Eigen geluid (anders het slot).
    own: Option<SongBuffer>,
    slot: u8,
    pos: usize,
    start: usize,
    end: usize,
    gain: f32,
    group: u8,
    looped: bool,
    main: bool,
    bus: u8,
    fade_in: u32,
    fade_out: Option<(u32, u32)>,
}

/// De live synthesizer met een klein buffertje (hij rekent in blokjes van 64 frames).
struct Live {
    synth: LiveSynth,
    l: [f32; LIVE_BLOCK],
    r: [f32; LIVE_BLOCK],
    pos: usize,
    /// Aantal stille blokjes op rij; na een tijdje stil wordt er niet meer gerekend.
    quiet: u32,
}

const LIVE_BLOCK: usize = 64;
/// Versterking van de live synthesizer (zelfde niveau als de vooraf berekende noten).
const LIVE_GAIN: f32 = 1.6;

/// Het eigenlijke mengen, los van de geluidskaart (ook gebruikt voor WAV-export).
pub struct MixCore {
    buffers: Vec<Option<SongBuffer>>,
    voices: Vec<Voice>,
    pub volume: f32,
    /// Volume dat nu klinkt: glijdt naar `volume`, zodat schuiven niet kraakt (NaN = nog niets gemengd).
    volume_now: f32,
    fade_in_len: u32,
    fade_out_len: u32,
    rate: u32,
    /// Aantal frames dat al gemengd is (klok voor geplande stemmen).
    frame: u64,
    /// Wat er nog gepland staat.
    pending: Vec<Pending>,
    /// Frame waarop het eerstvolgende geplande moment valt.
    next_due: u64,
    due: Vec<Pending>,
    /// Geluid van gestopte stemmen, om buiten de audiothread op te ruimen.
    done: Vec<SongBuffer>,
    buses: [Bus; BUSES],
    delay: Delay,
    reverb: Reverb,
    delay_on: bool,
    reverb_on: bool,
    live: Option<Live>,
    project_chain: Option<Box<crate::audio::mastering::BusChain>>,
    rack: Rack,
    pub perform: Perform,
    /// Het laatste frame zonder de volumeknop.
    unscaled: (f32, f32),
}

const MAX_VOICES: usize = 96;

impl MixCore {
    pub fn new(rate: u32) -> Self {
        let rate = rate.max(1);
        let (fade_in_len, fade_out_len) = fades(rate);
        Self {
            buffers: vec![None; MAX_SLOTS],
            voices: Vec::with_capacity(MAX_VOICES),
            volume: 0.9,
            volume_now: f32::NAN,
            fade_in_len,
            fade_out_len,
            rate,
            frame: 0,
            pending: Vec::new(),
            next_due: u64::MAX,
            due: Vec::new(),
            done: Vec::with_capacity(MAX_VOICES),
            buses: [Bus::default(); BUSES],
            delay: Delay::new(rate),
            reverb: Reverb::new(rate),
            delay_on: false,
            reverb_on: false,
            live: None,
            project_chain: None,
            rack: Rack::new(rate, click_buffer(rate)),
            perform: Perform::new(rate),
            unscaled: (0.0, 0.0),
        }
    }

    pub fn set_project_chain(&mut self, chain: Option<Box<crate::audio::mastering::BusChain>>) {
        self.project_chain = chain;
    }

    /// Plan een stem over `delay` frames.
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn schedule(&mut self, delay: u64, o: PlayOpts, own: Option<SongBuffer>) {
        self.schedule_due(delay, OWNER_BEAT, Due::Play(o, own));
    }

    /// Plan iets over `delay` frames.
    pub fn schedule_due(&mut self, delay: u64, owner: u8, what: Due) {
        self.schedule_by(delay, owner, 0, what);
    }

    pub fn schedule_by(&mut self, delay: u64, owner: u8, by: u8, what: Due) {
        let at = self.frame + delay;
        self.next_due = self.next_due.min(at);
        self.pending.push(Pending { at, owner, by, what });
    }

    #[cfg_attr(not(test), allow(dead_code))]
    pub fn cancel_scheduled(&mut self) {
        self.cancel_owner(OWNER_BEAT);
    }

    pub fn cancel_owner(&mut self, owner: u8) {
        self.pending.retain(|p| p.owner != owner);
    }

    pub fn cancel_by(&mut self, owner: u8, by: u8) {
        self.pending.retain(|p| p.owner != owner || p.by != by);
    }

    /// Effecten van één mixerkanaal.
    pub fn set_fx(&mut self, bus: u8, fx: TrackFx) {
        if let Some(b) = self.buses.get_mut(bus as usize) {
            b.set(fx, self.rate);
        }
        let delay_on = self.buses.iter().any(|b| b.fx.delay > 0.0);
        let reverb_on = self.buses.iter().any(|b| b.fx.reverb > 0.0);
        if delay_on && !self.delay_on {
            self.delay.clear();
        }
        if reverb_on && !self.reverb_on {
            self.reverb.clear();
        }
        self.delay_on = delay_on;
        self.reverb_on = reverb_on;
    }

    pub fn set_master(&mut self, m: MasterParams) {
        self.delay.set(m.delay_secs, m.feedback);
        self.reverb.set_room(m.room);
    }

    /// De live synthesizer zetten (of weghalen).
    pub fn set_live(&mut self, synth: Option<LiveSynth>) {
        self.live = synth.map(|synth| Live { synth, l: [0.0; LIVE_BLOCK], r: [0.0; LIVE_BLOCK], pos: LIVE_BLOCK, quiet: 0 });
    }

    /// Een MIDI-bericht (noot aan/uit, pedaal, pitch bend…) voor de live synthesizer.
    pub fn midi(&mut self, msg: [u8; 3]) {
        if let Some(lv) = &mut self.live {
            let (cmd, ch) = ((msg[0] & 0xF0) as i32, (msg[0] & 0x0F) as i32);
            lv.synth.process_midi_message(ch, cmd, msg[1] as i32, msg[2] as i32);
            lv.quiet = 0;
        }
    }

    pub fn live_off(&mut self) {
        if let Some(lv) = &mut self.live {
            for ch in 0..16 {
                lv.synth.process_midi_message(ch, 0xB0, 64, 0);
            }
            lv.synth.note_off_all(false);
        }
    }

    /// Een groep zacht laten uitklinken in `secs` seconden.
    pub fn release(&mut self, group: u8, secs: f32) {
        let len = ((secs.max(0.002) * self.rate as f32) as u32).max(1);
        for v in self.voices.iter_mut().filter(|v| v.group == group) {
            if v.fade_out.is_none_or(|(left, _)| left > len) {
                v.fade_out = Some((len, len));
            }
        }
    }

    fn fire_pending(&mut self) {
        let now = self.frame;
        if now < self.next_due {
            return;
        }
        // In volgorde afhandelen (noot uit vóór noot aan op hetzelfde frame).
        let mut due = std::mem::take(&mut self.due);
        due.clear();
        let mut i = 0;
        while i < self.pending.len() {
            if self.pending[i].at <= now {
                due.push(self.pending.remove(i));
            } else {
                i += 1;
            }
        }
        self.next_due = self.pending.iter().map(|p| p.at).min().unwrap_or(u64::MAX);
        for p in due.drain(..) {
            match p.what {
                Due::Play(o, Some(b)) => self.play_buffer(b, o),
                Due::Play(o, None) => self.play(o),
                Due::Release(g, secs) => self.release(g, secs),
                Due::Midi(m) => self.midi(m),
            }
        }
        self.due = due;
    }

    pub fn set_buffer(&mut self, slot: u8, buf: Option<SongBuffer>) {
        if (slot as usize) < MAX_SLOTS {
            // Wat nog uit het oude geluid klinkt, sterft kort weg in plaats van af te breken.
            if let Some(old) = std::mem::replace(&mut self.buffers[slot as usize], buf) {
                let len = self.fade_out_len;
                for v in self.voices.iter_mut().filter(|v| v.slot == slot && v.own.is_none()) {
                    v.own = Some(old.clone());
                    v.slot = SLOT_NONE;
                    v.fade_out.get_or_insert((len, len));
                }
                self.retire(old);
            }
        }
    }

    fn fade(&mut self, pred: impl Fn(&Voice) -> bool) {
        let len = self.fade_out_len;
        for v in self.voices.iter_mut().filter(|v| pred(v)) {
            if v.fade_out.is_none() {
                v.fade_out = Some((len, len));
            }
        }
    }

    /// Waar het liedje nu is, als het speelt.
    fn song_at(&self) -> Option<usize> {
        self.voices.iter().rev().find(|v| v.main && v.group == GROUP_MELODY && v.fade_out.is_none() && v.pos < v.end).map(|v| v.pos)
    }

    pub fn play(&mut self, o: PlayOpts) {
        let mut into = None;
        if let Some(at) = o.sync {
            let early = (SYNC_EARLY * f64::from(self.rate)) as i64;
            // Hoeveel frames te laat; speelt het liedje niet (daar), dan gewoon op de klok.
            match self.song_at().map(|p| p as i64 - at as i64).filter(|d| d.abs() <= early * 4) {
                Some(0) => {}
                Some(late @ 1..) => into = Some(late),
                Some(wait) => return self.schedule_due(wait.unsigned_abs(), OWNER_KIT, Due::Play(o, None)),
                None => return self.schedule_due(early as u64, OWNER_KIT, Due::Play(PlayOpts { sync: None, ..o }, None)),
            }
        }
        let frames = match self.buffers.get(o.slot as usize) {
            Some(Some(buf)) => buf.len() / 2,
            _ => 0,
        };
        if let Some(g) = o.choke
            && o.join > 0
            && frames > 0
            && let Some(k) = self
                .voices
                .iter()
                .rposition(|v| v.group == g && v.slot == o.slot && v.own.is_none() && v.fade_out.is_none() && !v.looped && v.pos < v.end && v.pos.abs_diff(o.start) <= o.join as usize)
        {
            // Dezelfde muziek speelt al rond dit punt: laten doorlopen, de rest van de groep stopt.
            self.voices[k].end = o.end.min(frames).max(self.voices[k].pos);
            let len = self.fade_out_len;
            for (j, v) in self.voices.iter_mut().enumerate() {
                if j != k && v.group == g && v.fade_out.is_none() {
                    v.fade_out = Some((len, len));
                }
            }
            return;
        }
        if let Some(g) = o.choke {
            self.fade(|v| v.group == g);
        }
        if frames == 0 {
            return;
        }
        self.start_voice(o, frames, None, into);
    }

    /// Hoe ver de lus in deze groep van het dichtstbijzijnde begin van een stuk af is (frames).
    fn phase(&self, (group, unit): (u8, u32)) -> Option<i64> {
        let v = self.voices.iter().rev().find(|v| v.group == group && v.looped && v.fade_out.is_none() && v.pos < v.end)?;
        let unit = i64::from(unit.max(1));
        Some(((v.pos - v.start) as i64 + unit / 2).rem_euclid(unit) - unit / 2)
    }

    /// Een eigen buffer spelen (stereo, interleaved).
    pub fn play_buffer(&mut self, buf: SongBuffer, o: PlayOpts) {
        let phase = o.lock.and_then(|l| self.phase(l));
        match (o.choke, o.lock) {
            // Dezelfde lus, bijgewerkt: de oude gaat precies zo snel uit als de nieuwe erin komt.
            (Some(g), Some((of, _))) if g == of && phase.is_some() => self.release(g, self.fade_in_len as f32 / self.rate as f32),
            (Some(g), _) => self.fade(|v| v.group == g),
            _ => {}
        }
        let frames = buf.len() / 2;
        self.start_voice(o, frames, Some(buf), phase);
    }

    fn start_voice(&mut self, o: PlayOpts, frames: usize, own: Option<SongBuffer>, phase: Option<i64>) {
        let end = o.end.min(frames);
        if o.start >= end {
            return;
        }
        let from = phase.map_or(0, |p| p.rem_euclid((end - o.start) as i64) as usize);
        if self.voices.len() >= MAX_VOICES {
            // Liefst een stem die toch al wegsterft, anders de oudste losse klank. Het liedje zelf en
            // de afspeelbalk blijven spelen.
            let k = self.voices.iter().position(|v| v.fade_out.is_some()).or_else(|| self.voices.iter().position(|v| !v.main && v.group != GROUP_PLAYER)).unwrap_or(0);
            if let Some(b) = self.voices.remove(k).own {
                self.retire(b);
            }
        }
        self.voices.push(Voice {
            own,
            slot: o.slot,
            pos: o.start + from,
            start: o.start,
            end,
            gain: o.gain,
            group: o.group,
            looped: o.looped,
            main: o.main,
            bus: o.bus,
            fade_in: self.fade_in_len,
            fade_out: None,
        });
    }

    #[cfg_attr(not(test), allow(dead_code))]
    pub fn stop_group(&mut self, group: u8) {
        self.fade(|v| v.group == group);
    }

    pub fn stop_all(&mut self) {
        self.pending.clear();
        self.fade(|v| v.group != GROUP_PLAYER);
        self.live_off();
    }

    /// Positie (frame) van de nieuwste hoofdstem die nog niet uitfadet.
    fn head(&self) -> Option<usize> {
        self.voices.iter().rev().find(|v| v.main && v.fade_out.is_none() && v.pos < v.end).map(|v| v.pos)
    }

    /// Eén stereoframe.
    pub fn next_frame(&mut self) -> (f32, f32) {
        if !self.pending.is_empty() {
            self.fire_pending();
        }
        self.frame += 1;
        let mut acc = [(0.0f32, 0.0f32); BUSES];
        let (fi, fo) = (self.fade_in_len, self.fade_out_len);
        for v in &mut self.voices {
            if v.pos >= v.end {
                continue;
            }
            let buf = match &v.own {
                Some(b) => b,
                None => match self.buffers.get(v.slot as usize) {
                    Some(Some(b)) => b,
                    _ => {
                        v.pos = v.end;
                        continue;
                    }
                },
            };
            let mut g = v.gain;
            if v.fade_in > 0 {
                g *= 1.0 - v.fade_in as f32 / fi as f32;
                v.fade_in -= 1;
            }
            if let Some((left, total)) = &mut v.fade_out {
                if *left == 0 {
                    v.pos = v.end;
                    continue;
                }
                g *= *left as f32 / *total as f32;
                *left -= 1;
            }
            // Kort uitfaden vlak voor het einde van een stukje voorkomt klikjes.
            let remaining = (v.end - v.pos) as u32;
            if remaining < fo && !v.looped {
                g *= remaining as f32 / fo as f32;
            }
            let i = v.pos * 2;
            if i + 1 < buf.len() {
                let a = &mut acc[v.bus as usize % BUSES];
                a.0 += buf[i] * g;
                a.1 += buf[i + 1] * g;
            }
            v.pos += 1;
            // Ook tijdens het wegsterven rond, anders breekt de lus midden in de fade af.
            if v.looped && v.pos >= v.end {
                v.pos = v.start;
                // Loopt het geluid netjes door over de naad, dan is een vervaging daar juist een gaatje.
                let edge = |k: usize| buf.get(k).copied().unwrap_or(0.0);
                if (0..2).any(|c| (edge(v.start * 2 + c) - edge(i + c)).abs() > 0.02) {
                    v.fade_in = fi;
                }
            }
        }
        if let Some(lv) = &mut self.live {
            // Na ±3 s stilte niet meer rekenen (tot de volgende noot).
            let limit = (self.rate as usize * 3 / LIVE_BLOCK) as u32;
            if lv.quiet < limit {
                if lv.pos >= LIVE_BLOCK {
                    lv.synth.render(&mut lv.l, &mut lv.r);
                    lv.pos = 0;
                    let loud = lv.l.iter().chain(lv.r.iter()).any(|x| x.abs() > 1e-5);
                    lv.quiet = if loud { 0 } else { lv.quiet + 1 };
                }
                let a = &mut acc[BUS_PIANO as usize];
                a.0 += lv.l[lv.pos] * LIVE_GAIN;
                a.1 += lv.r[lv.pos] * LIVE_GAIN;
                lv.pos += 1;
            }
        }
        if let Some(chain) = &mut self.project_chain {
            let a = &mut acc[BUS_PROJECT as usize];
            *a = chain.process(a.0, a.1);
        }
        let (mut l, mut r) = acc[0];
        let (mut dl, mut dr, mut rl, mut rr) = (0.0f32, 0.0f32, 0.0f32, 0.0f32);
        for (b, (x, y)) in self.buses.iter_mut().zip(acc).skip(1) {
            let (x, y) = if b.active() { b.process(x, y) } else { (x, y) };
            l += x;
            r += y;
            if b.fx.delay > 0.0 {
                dl += x * b.fx.delay;
                dr += y * b.fx.delay;
            }
            if b.fx.reverb > 0.0 {
                rl += x * b.fx.reverb;
                rr += y * b.fx.reverb;
            }
        }
        if !self.rack.idle() {
            let (a, b) = self.rack.next_frame();
            l += a;
            r += b;
        }
        if self.delay_on {
            let (a, b) = self.delay.process(dl, dr);
            l += a;
            r += b;
            // De echo krijgt ook wat galm, dan klinkt hij minder kaal.
            rl += a * 0.3;
            rr += b * 0.3;
        }
        if self.reverb_on {
            let (a, b) = self.reverb.process(rl, rr);
            l += a;
            r += b;
        }
        if !(l.is_finite() && r.is_finite()) {
            // Eén kapotte waarde zou in de echo en galm voor altijd blijven rondgaan.
            self.flush_effects();
            return (0.0, 0.0);
        }
        let (l, r) = self.perform.process(l, r);
        if self.volume_now.is_nan() {
            self.volume_now = self.volume;
        } else if self.volume_now != self.volume {
            // In ongeveer 10 ms naar het nieuwe volume.
            let d = self.volume - self.volume_now;
            self.volume_now = if d.abs() < 1e-4 { self.volume } else { self.volume_now + d * (100.0 / self.rate as f32).min(1.0) };
        }
        self.unscaled = (soft_clip(l * 0.9), soft_clip(r * 0.9));
        (soft_clip(l * self.volume_now), soft_clip(r * self.volume_now))
    }

    fn cleanup(&mut self) {
        for v in self.voices.iter_mut().filter(|v| v.pos >= v.end) {
            if let Some(b) = v.own.take()
                && Arc::strong_count(&b) == 1
            {
                self.done.push(b);
            }
        }
        self.voices.retain(|v| v.pos < v.end);
    }

    /// Een groot stuk geluid dat niemand meer gebruikt niet hier opruimen (dat kan haperen).
    fn retire(&mut self, b: SongBuffer) {
        if Arc::strong_count(&b) == 1 {
            self.done.push(b);
        }
    }

    fn flush_effects(&mut self) {
        self.delay.clear();
        self.reverb.clear();
        for b in &mut self.buses {
            b.set(b.fx, self.rate);
            b.clear();
        }
        self.rack.flush_effects();
    }

    pub fn is_silent(&self) -> bool {
        self.voices.is_empty() && self.pending.is_empty()
    }
}

struct Mixer {
    rx: Receiver<Cmd>,
    info: Arc<EngineInfo>,
    started: Instant,
    core: MixCore,
    level: f32,
    trash: Sender<Arc<Score>>,
    tap: Option<Tap>,
    old_tap: Sender<Tap>,
    old_sound: Sender<SongBuffer>,
}

impl Mixer {
    /// `now` = nanoseconden sinds de start; het eerste frame van deze callback hoort bij `now`.
    fn handle_commands(&mut self, now: u64) {
        while let Ok(cmd) = self.rx.try_recv() {
            match cmd {
                Cmd::SetBuffer(slot, b) => self.core.set_buffer(slot, b),
                Cmd::Play(o) => self.core.play(o),
                Cmd::PlayBuf(b, o) => self.core.play_buffer(b, o),
                Cmd::At(at, owner, by, what) => {
                    let delay = at.saturating_sub(now) as u128 * self.core.rate as u128 / 1_000_000_000;
                    self.core.schedule_by(delay as u64, owner, by, what);
                }
                Cmd::Release(g, secs) => self.core.release(g, secs),
                Cmd::CancelScheduled(owner) => self.core.cancel_owner(owner),
                Cmd::CancelBy(owner, by) => self.core.cancel_by(owner, by),
                Cmd::StopAll => self.core.stop_all(),
                Cmd::SetVolume(v) => self.core.volume = v.clamp(0.0, 1.5),
                Cmd::SetFx(bus, fx) => self.core.set_fx(bus, fx),
                Cmd::SetMaster(m) => self.core.set_master(m),
                Cmd::SetProjectChain(c) => self.core.set_project_chain(c),
                Cmd::LiveSynth(s) => self.core.set_live(s),
                Cmd::Midi(m) => self.core.midi(m),
                Cmd::LiveOff => self.core.live_off(),
                Cmd::RackScore(s) => {
                    let old = self.core.rack.set_score(s);
                    let _ = self.trash.send(old);
                }
                Cmd::RackPlay(from) => self.core.rack.play(from),
                Cmd::RackStop => self.core.rack.stop(),
                Cmd::RackLaunch(lane, at, what) => self.core.rack.launch(lane as usize, at, what),
                Cmd::RackClear => self.core.rack.clear_loops(),
                Cmd::Perform(i, a) => self.core.perform.set(i as usize, a),
                Cmd::PerformBeat(s) => self.core.perform.set_beat(s),
                Cmd::PerformOff => self.core.perform.off(),
                Cmd::Tap(t) => {
                    if let Some(mut old) = std::mem::replace(&mut self.tap, t) {
                        old.flush();
                        let _ = self.old_tap.send(old);
                    }
                }
            }
        }
    }

    fn render<T: SizedSample + FromSample<f32>>(&mut self, data: &mut [T], channels: usize, latency: Option<Duration>) {
        let now = self.started.elapsed().as_nanos() as u64;
        self.handle_commands(now);
        match self.core.head() {
            Some(h) => {
                self.info.playhead.store(h as u64, Ordering::Relaxed);
                self.info.stamp_nanos.store(now, Ordering::Relaxed);
                self.info.active.store(true, Ordering::Relaxed);
            }
            None => self.info.active.store(false, Ordering::Relaxed),
        }
        self.info.rack_pos.store(self.core.rack.pos(), Ordering::Relaxed);
        self.info.rack_stamp.store(now, Ordering::Relaxed);
        self.info.rack_playing.store(self.core.rack.playing(), Ordering::Relaxed);
        if let Some(l) = latency {
            self.info.latency_nanos.store(l.as_nanos() as u64, Ordering::Relaxed);
        }
        let mut sum_sq = 0.0f32;
        let frames = data.len() / channels.max(1);
        for f in 0..frames {
            let (l, r) = self.core.next_frame();
            if let Some(t) = &mut self.tap {
                // De volumeknop is voor je oren; in de opname staat alles op volle sterkte.
                let (a, b) = self.core.unscaled;
                t.push(a, b);
            }
            sum_sq += 0.5 * (l * l + r * r);
            let base = f * channels;
            if channels == 1 {
                data[base] = T::from_sample(0.5 * (l + r));
            } else {
                data[base] = T::from_sample(l);
                data[base + 1] = T::from_sample(r);
                for c in 2..channels {
                    data[base + c] = T::from_sample(0.0);
                }
            }
        }
        self.core.cleanup();
        for b in self.core.done.drain(..) {
            let _ = self.old_sound.send(b);
        }
        let rms = if frames > 0 { (sum_sq / frames as f32).sqrt() } else { 0.0 };
        self.level = if rms > self.level { rms } else { self.level * 0.85 + rms * 0.15 };
        self.info.level.store(self.level.to_bits(), Ordering::Relaxed);
    }
}

fn soft_clip(x: f32) -> f32 {
    if x.abs() < 0.9 { x } else { x.signum() * (0.9 + 0.1 * ((x.abs() - 0.9) * 10.0).tanh()) }
}

/// Namen van alle geluidsuitgangen.
pub fn output_device_names() -> Vec<String> {
    let host = cpal::default_host();
    host.output_devices().map(|it| it.filter_map(|d| d.description().ok().map(|x| x.name().to_string())).collect()).unwrap_or_default()
}

impl AudioEngine {
    /// Start het geluid op het gekozen apparaat (of het standaardapparaat).
    #[allow(dead_code)]
    pub fn start(device_name: Option<&str>) -> anyhow::Result<Self> {
        Self::start_with(device_name, None)
    }

    /// Zoals `start`, met een gevraagde vaste buffer (frames). Past die niet bij het apparaat of
    /// weigert het apparaat hem, dan start het geluid met de standaardbuffer en staat de reden
    /// in `buffer_note`.
    pub fn start_with(device_name: Option<&str>, buffer: Option<u32>) -> anyhow::Result<Self> {
        let (cmd_tx, cmd_rx) = unbounded();
        let (trash, old_scores) = unbounded();
        let (old_tap, old_taps) = unbounded();
        let (old_sound, old_sounds) = unbounded();
        let info = Arc::new(EngineInfo {
            playhead: AtomicU64::new(0),
            stamp_nanos: AtomicU64::new(0),
            latency_nanos: AtomicU64::new(0),
            level: AtomicU32::new(0),
            active: AtomicBool::new(false),
            rack_pos: AtomicU64::new(0),
            rack_stamp: AtomicU64::new(0),
            rack_playing: AtomicBool::new(false),
            lost: AtomicBool::new(false),
        });
        let started = Instant::now();
        let (ready_tx, ready_rx) = std::sync::mpsc::channel::<anyhow::Result<(u32, String, Option<u32>, Option<String>)>>();
        let (stop_tx, stop_rx) = unbounded::<()>();
        let wanted = device_name.map(|s| s.to_string());
        let info2 = info.clone();
        std::thread::Builder::new().name("audio".into()).spawn(move || {
            type Started = (cpal::Stream, u32, String, Option<u32>, Option<String>);
            let result = (|| -> anyhow::Result<Started> {
                let host = cpal::default_host();
                let device = wanted
                    .as_ref()
                    .and_then(|w| host.output_devices().ok()?.find(|d| d.description().map(|x| x.name() == w).unwrap_or(false)))
                    .or_else(|| host.default_output_device())
                    .ok_or_else(|| anyhow::anyhow!(t!("geen geluidsuitgang gevonden", "no sound output found")))?;
                let name = device.description().map(|d| d.name().to_string()).unwrap_or_else(|_| t!("Standaard", "Default").into());
                let supported = device.default_output_config()?;
                let format = supported.sample_format();
                let range = match supported.buffer_size() {
                    cpal::SupportedBufferSize::Range { min, max } => Some((*min, *max)),
                    _ => None,
                };
                let config: cpal::StreamConfig = supported.into();
                let rate = config.sample_rate;
                let new_mixer = || {
                    let mut core = MixCore::new(rate);
                    core.set_buffer(SLOT_CLICK, Some(click_buffer(rate)));
                    Mixer { rx: cmd_rx.clone(), info: info2.clone(), started, core, level: 0.0, trash: trash.clone(), tap: None, old_tap: old_tap.clone(), old_sound: old_sound.clone() }
                };
                let mut note = None;
                let mut used = None;
                let mut stream = None;
                match plan_buffer(buffer, range) {
                    BufferPlan::Default => {}
                    BufferPlan::Fallback(why) => note = Some(why),
                    BufferPlan::Fixed(n) => {
                        let fixed = cpal::StreamConfig { buffer_size: cpal::BufferSize::Fixed(n), ..config };
                        // Het apparaat kan de buffer alsnog weigeren (bouwen of starten).
                        match build_any(&device, format, fixed, new_mixer()).and_then(|s| s.play().map(|_| s).map_err(Into::into)) {
                            Ok(s) => {
                                stream = Some(s);
                                used = Some(n);
                            }
                            Err(e) => {
                                note = Some(tf!(
                                    "Het apparaat weigerde een buffer van {n} frames ({e}); de standaardbuffer wordt gebruikt",
                                    "The device refused a buffer of {n} frames ({e}); using the default buffer"
                                ))
                            }
                        }
                    }
                }
                let stream = match stream {
                    Some(s) => s,
                    None => {
                        let s = build_any(&device, format, config, new_mixer())?;
                        s.play()?;
                        s
                    }
                };
                Ok((stream, rate, name, used, note))
            })();
            match result {
                Ok((stream, rate, name, used, note)) => {
                    let _ = ready_tx.send(Ok((rate, name, used, note)));
                    let _ = stop_rx.recv();
                    drop(stream);
                }
                Err(e) => {
                    let _ = ready_tx.send(Err(e));
                }
            }
        })?;
        let (sample_rate, device_name, buffer_frames, buffer_note) = ready_rx.recv()??;
        Ok(Self { cmd: cmd_tx, old_scores, old_taps, old_sounds, info, started, sample_rate, device_name, buffer_frames, buffer_note, stop: Some(stop_tx) })
    }

    pub fn set_song(&self, song: SongBuffer) {
        self.set_buffer(SLOT_SONG, Some(song));
    }

    /// Is de geluidskaart weggevallen (losgetrokken, of Windows koos een andere uitgang)?
    pub fn lost(&self) -> bool {
        self.info.lost.load(Ordering::Relaxed)
    }

    /// Geluid opruimen dat klaar is met klinken.
    pub fn tidy(&self) {
        while self.old_sounds.try_recv().is_ok() {}
    }

    pub fn set_buffer(&self, slot: u8, buf: Option<SongBuffer>) {
        let _ = self.cmd.send(Cmd::SetBuffer(slot, buf));
    }

    /// Speel frames `start..end` van het huidige liedje. `choke` stopt eerst het vorige stukje.
    pub fn play(&self, start: usize, end: usize, choke: bool) {
        self.play_opts(PlayOpts::song(start, end, choke));
    }

    pub fn play_opts(&self, o: PlayOpts) {
        let _ = self.cmd.send(Cmd::Play(o));
    }

    /// Een eigen buffer meteen spelen.
    pub fn play_buffer(&self, buf: SongBuffer, o: PlayOpts) {
        let _ = self.cmd.send(Cmd::PlayBuf(buf, o));
    }
}

/// Sequencer, mixereffecten en live synthesizer: gebruikt door "Beat maken" en de piano, die nu in
/// `archief/beat-en-piano` staan. Bewaard zodat die onderdelen later terug kunnen.
#[allow(dead_code)]
impl AudioEngine {
    /// Een stem op een vast moment laten beginnen (sample-precies, voor de sequencer).
    /// Momenten in het verleden beginnen meteen.
    pub fn play_at(&self, when: Instant, o: PlayOpts, buf: Option<SongBuffer>) {
        self.at(when, OWNER_BEAT, Due::Play(o, buf));
    }

    /// Iets op een vast moment laten gebeuren (sample-precies).
    pub fn at(&self, when: Instant, owner: u8, what: Due) {
        self.at_by(when, owner, 0, what);
    }

    /// Hetzelfde, maar later met `cancel_by` alleen voor deze ene af te zeggen.
    pub fn at_by(&self, when: Instant, owner: u8, by: u8, what: Due) {
        let at = when.saturating_duration_since(self.started).as_nanos() as u64;
        let _ = self.cmd.send(Cmd::At(at, owner, by, what));
    }

    pub fn cancel_by(&self, owner: u8, by: u8) {
        let _ = self.cmd.send(Cmd::CancelBy(owner, by));
    }

    /// Een groep zacht laten uitklinken (losgelaten toets).
    pub fn release(&self, group: u8, secs: f32) {
        let _ = self.cmd.send(Cmd::Release(group, secs));
    }

    /// Geplande stemmen vergeten (sequencer gestopt).
    pub fn cancel_scheduled(&self) {
        let _ = self.cmd.send(Cmd::CancelScheduled(OWNER_BEAT));
    }

    pub fn cancel_owner(&self, owner: u8) {
        let _ = self.cmd.send(Cmd::CancelScheduled(owner));
    }

    /// Effecten van een mixerkanaal.
    pub fn set_fx(&self, bus: u8, fx: TrackFx) {
        let _ = self.cmd.send(Cmd::SetFx(bus, fx));
    }

    /// Echo en galm (gedeeld door alle kanalen).
    pub fn set_master_fx(&self, m: MasterParams) {
        let _ = self.cmd.send(Cmd::SetMaster(m));
    }

    /// De live synthesizer zetten (gemaakt op `sample_rate`).
    pub fn set_live_synth(&self, synth: Option<LiveSynth>) {
        let _ = self.cmd.send(Cmd::LiveSynth(synth));
    }

    /// Een MIDI-bericht meteen naar de live synthesizer.
    pub fn midi(&self, msg: [u8; 3]) {
        let _ = self.cmd.send(Cmd::Midi(msg));
    }

    /// Alles wat je hoort (zonder de volumeknop) ook in blokken aanleveren, tot `untap`.
    pub fn tap(&self) -> TapEnd {
        let (full, full_rx) = unbounded();
        let (empty_tx, empty) = unbounded();
        // Genoeg voor een paar tellen als de computer het even druk heeft.
        for _ in 0..256 {
            let _ = empty_tx.send(Vec::with_capacity(TAP_BLOCK));
        }
        let _ = self.cmd.send(Cmd::Tap(Some(Tap { full, empty, block: Vec::with_capacity(TAP_BLOCK) })));
        TapEnd { full: full_rx, empty: empty_tx }
    }

    pub fn untap(&self) {
        let _ = self.cmd.send(Cmd::Tap(None));
        while self.old_taps.try_recv().is_ok() {}
    }

    /// Een live effect aan (0..1) of uit (0); zie [`super::perform::Effect`].
    pub fn perform(&self, effect: u8, amount: f32) {
        let _ = self.cmd.send(Cmd::Perform(effect, amount));
    }

    pub fn perform_beat(&self, secs: f32) {
        let _ = self.cmd.send(Cmd::PerformBeat(secs));
    }

    pub fn perform_off(&self) {
        let _ = self.cmd.send(Cmd::PerformOff);
    }

    pub fn live_off(&self) {
        let _ = self.cmd.send(Cmd::LiveOff);
    }
}

/// De sporenspeler (Looper, Samples).
impl AudioEngine {
    pub fn rack_score(&self, score: Arc<Score>) {
        while self.old_scores.try_recv().is_ok() {}
        let _ = self.cmd.send(Cmd::RackScore(score));
    }

    /// Afspelen vanaf dit frame.
    pub fn rack_play(&self, from: u64) {
        let _ = self.cmd.send(Cmd::RackPlay(from));
    }

    pub fn rack_stop(&self) {
        let _ = self.cmd.send(Cmd::RackStop);
    }

    pub fn rack_launch(&self, lane: usize, at: u64, what: Option<Launch>) {
        let _ = self.cmd.send(Cmd::RackLaunch(lane.min(255) as u8, at, what));
    }

    pub fn rack_clear(&self) {
        let _ = self.cmd.send(Cmd::RackClear);
    }
}

impl AudioEngine {
    pub fn play_seconds(&self, start: f64, end: f64, choke: bool) {
        let (a, b) = self.frames(start, end);
        self.play(a, b, choke);
    }

    /// Seconden naar frames op de samplefrequentie van de geluidskaart.
    pub fn frames(&self, start: f64, end: f64) -> (usize, usize) {
        let sr = self.sample_rate as f64;
        ((start.max(0.0) * sr) as usize, (end.max(0.0) * sr) as usize)
    }

    /// Metronoomtik (hoog = eerste tel van de maat).
    pub fn click(&self, accent: bool) {
        let len = (self.sample_rate as usize) / 20;
        let (start, end) = if accent { (0, len) } else { (len, 2 * len) };
        self.play_opts(PlayOpts { gain: 0.55, ..PlayOpts::one_shot(SLOT_CLICK, start, end, GROUP_CLICK) });
    }

    pub fn stop_all(&self) {
        let _ = self.cmd.send(Cmd::StopAll);
    }

    pub fn set_volume(&self, v: f32) {
        let _ = self.cmd.send(Cmd::SetVolume(v));
    }

    /// Huidige positie in het liedje (seconden) van wat er nu klinkt, of None als het stil is.
    /// Gecorrigeerd voor de tijd sinds de laatste audio-callback.
    pub fn position(&self) -> Option<f64> {
        if !self.info.active.load(Ordering::Relaxed) {
            return None;
        }
        let head = self.info.playhead.load(Ordering::Relaxed) as f64 / self.sample_rate as f64;
        let stamp = self.info.stamp_nanos.load(Ordering::Relaxed);
        let now = self.started.elapsed().as_nanos() as u64;
        let since = now.saturating_sub(stamp) as f64 / 1e9;
        Some(head + since.min(0.25))
    }

    /// Geschatte vertraging tussen de callback en het moment dat het geluid hoorbaar is.
    pub fn output_latency(&self) -> f64 {
        self.info.latency_nanos.load(Ordering::Relaxed) as f64 / 1e9
    }

    /// Luidheid van wat er nu speelt (0..~1), voor VU-meters en lichteffecten.
    pub fn level(&self) -> f32 {
        f32::from_bits(self.info.level.load(Ordering::Relaxed))
    }

    #[allow(dead_code)]
    pub fn is_playing(&self) -> bool {
        self.info.active.load(Ordering::Relaxed)
    }

    /// Een handle voor een andere thread (de projectspeler), zonder de engine zelf te delen.
    pub fn remote(&self) -> EngineRemote {
        EngineRemote { cmd: self.cmd.clone(), info: self.info.clone(), started: self.started, sample_rate: self.sample_rate }
    }
}

/// Kloonbare bediening van de audio-engine vanaf een andere thread.
#[derive(Clone)]
pub struct EngineRemote {
    cmd: Sender<Cmd>,
    info: Arc<EngineInfo>,
    started: Instant,
    pub sample_rate: u32,
}

impl EngineRemote {
    /// Op een vast moment (sample-precies); momenten in het verleden gebeuren meteen.
    pub fn at(&self, when: Instant, owner: u8, what: Due) {
        let at = when.saturating_duration_since(self.started).as_nanos() as u64;
        let _ = self.cmd.send(Cmd::At(at, owner, 0, what));
    }

    pub fn cancel_owner(&self, owner: u8) {
        let _ = self.cmd.send(Cmd::CancelScheduled(owner));
    }

    pub fn output_latency(&self) -> f64 {
        self.info.latency_nanos.load(Ordering::Relaxed) as f64 / 1e9
    }

    /// Plek op de tijdlijn (frames) die je op moment `t` hoort, of `None` als de sporenspeler stilstaat.
    pub fn rack_at(&self, t: Instant) -> Option<f64> {
        if !self.info.rack_playing.load(Ordering::Relaxed) {
            return None;
        }
        let stamp = self.started + Duration::from_nanos(self.info.rack_stamp.load(Ordering::Relaxed));
        let since = if t >= stamp { (t - stamp).as_secs_f64() } else { -(stamp - t).as_secs_f64() };
        Some(self.info.rack_pos.load(Ordering::Relaxed) as f64 + (since.clamp(-2.0, 0.25) - self.output_latency()) * f64::from(self.sample_rate))
    }

    /// De keten na het optellen voor het projectkanaal (leeg = gewoon doorgeven).
    pub fn set_project_chain(&self, stages: &[crate::audio::mastering::BusStage]) {
        let chain = (!stages.is_empty()).then(|| Box::new(crate::audio::mastering::BusChain::new(stages, self.sample_rate)));
        let _ = self.cmd.send(Cmd::SetProjectChain(chain));
    }
}

impl Drop for AudioEngine {
    fn drop(&mut self) {
        if let Some(s) = self.stop.take() {
            let _ = s.send(());
        }
    }
}

/// Twee metronoomtikken achter elkaar in één buffer: eerst de hoge (accent), dan de lage.
pub fn click_buffer(rate: u32) -> SongBuffer {
    let len = rate as usize / 20;
    let mut out = Vec::with_capacity(len * 4);
    for (k, freq) in [(0, 1760.0f32), (1, 1175.0f32)] {
        let _ = k;
        for i in 0..len {
            let t = i as f32 / rate as f32;
            let env = (-t * 60.0).exp();
            let s = (std::f32::consts::TAU * freq * t).sin() * env * 0.8;
            out.push(s);
            out.push(s);
        }
    }
    Arc::new(out)
}

/// Een gebeurtenis voor offline mengen (WAV-export): op tijd `time` (s) deze stem starten.
#[derive(Clone, Copy, Debug)]
pub enum OfflineEvent {
    Play(f64, PlayOpts),
    StopAll(f64),
}

impl OfflineEvent {
    fn time(&self) -> f64 {
        match self {
            OfflineEvent::Play(t, _) | OfflineEvent::StopAll(t) => *t,
        }
    }
}

/// Meng een reeks gebeurtenissen offline tot één stereobuffer (voor WAV-export).
pub fn render_offline(rate: u32, buffers: &[(u8, SongBuffer)], events: &[OfflineEvent], tail: f64) -> Vec<f32> {
    let mut core = MixCore::new(rate);
    core.volume = 1.0;
    for (slot, b) in buffers {
        core.set_buffer(*slot, Some(b.clone()));
    }
    core.set_buffer(SLOT_CLICK, Some(click_buffer(rate)));
    let mut ev: Vec<OfflineEvent> = events.to_vec();
    ev.sort_by(|a, b| a.time().total_cmp(&b.time()));
    let end_t = ev.last().map(|e| e.time()).unwrap_or(0.0) + tail.max(0.0);
    let total = (end_t * rate as f64).ceil() as usize;
    let mut out = Vec::with_capacity(total * 2);
    let mut k = 0;
    for f in 0..total {
        let t = f as f64 / rate as f64;
        while k < ev.len() && ev[k].time() <= t {
            match ev[k] {
                OfflineEvent::Play(_, o) => core.play(o),
                OfflineEvent::StopAll(_) => core.stop_all(),
            }
            k += 1;
        }
        let (l, r) = core.next_frame();
        out.push(l);
        out.push(r);
        if f % 4096 == 0 {
            core.cleanup();
        }
        if k >= ev.len() && core.is_silent() && t > end_t - tail {
            break;
        }
    }
    out
}

/// Schrijf een stereobuffer als 16-bit WAV.
pub fn write_wav(path: &std::path::Path, rate: u32, stereo: &[f32]) -> std::io::Result<()> {
    use std::io::Write;
    let data_len = (stereo.len() * 2) as u32;
    let mut f = std::io::BufWriter::new(std::fs::File::create(path)?);
    f.write_all(b"RIFF")?;
    f.write_all(&(36 + data_len).to_le_bytes())?;
    f.write_all(b"WAVEfmt ")?;
    f.write_all(&16u32.to_le_bytes())?;
    f.write_all(&1u16.to_le_bytes())?; // PCM
    f.write_all(&2u16.to_le_bytes())?; // stereo
    f.write_all(&rate.to_le_bytes())?;
    f.write_all(&(rate * 4).to_le_bytes())?;
    f.write_all(&4u16.to_le_bytes())?;
    f.write_all(&16u16.to_le_bytes())?;
    f.write_all(b"data")?;
    f.write_all(&data_len.to_le_bytes())?;
    for s in stereo {
        let v = (s.clamp(-1.0, 1.0) * 32767.0) as i16;
        f.write_all(&v.to_le_bytes())?;
    }
    f.flush()
}

/// Stream bouwen in het sampleformaat van het apparaat.
fn build_any(device: &cpal::Device, format: cpal::SampleFormat, config: cpal::StreamConfig, mixer: Mixer) -> anyhow::Result<cpal::Stream> {
    match format {
        cpal::SampleFormat::F32 => build::<f32>(device, config, mixer),
        cpal::SampleFormat::I16 => build::<i16>(device, config, mixer),
        cpal::SampleFormat::I32 => build::<i32>(device, config, mixer),
        cpal::SampleFormat::U16 => build::<u16>(device, config, mixer),
        cpal::SampleFormat::F64 => build::<f64>(device, config, mixer),
        other => anyhow::bail!(tf!("sampleformaat {other} niet ondersteund", "sample format {other} is not supported")),
    }
}

fn build<T>(device: &cpal::Device, config: cpal::StreamConfig, mut mixer: Mixer) -> anyhow::Result<cpal::Stream>
where
    T: SizedSample + FromSample<f32> + 'static,
{
    let channels = config.channels as usize;
    let info = mixer.info.clone();
    let stream = device.build_output_stream(
        config,
        move |data: &mut [T], info: &cpal::OutputCallbackInfo| {
            let ts = info.timestamp();
            let latency = ts.playback.duration_since(ts.callback);
            mixer.render(data, channels, Some(latency));
        },
        move |err| {
            eprintln!("audiofout: {err}");
            // Een hapering lost zichzelf op, al het andere betekent dat deze stroom niet meer speelt.
            if !matches!(err.kind(), cpal::ErrorKind::Xrun | cpal::ErrorKind::RealtimeDenied | cpal::ErrorKind::DeviceChanged) {
                info.lost.store(true, Ordering::Relaxed);
            }
        },
        None,
    )?;
    Ok(stream)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(frames: usize, v: f32) -> SongBuffer {
        Arc::new(vec![v; frames * 2])
    }

    #[test]
    fn a_loop_fades_out_over_its_seam() {
        let mut c = MixCore::new(48_000);
        c.volume = 1.0;
        c.set_buffer(SLOT_SONG, Some(tone(1000, 0.5)));
        c.play(PlayOpts { looped: true, ..PlayOpts::song(0, 1000, false) });
        for _ in 0..950 {
            c.next_frame();
        }
        // Loslaten vlak voor het eind van de lus: het wegsterven duurt langer dan wat er nog over is.
        c.release(GROUP_MELODY, 0.05);
        let tail: Vec<f32> = (0..2400).map(|_| c.next_frame().0).collect();
        assert!(tail[600] > 0.2, "nog aan het wegsterven: {}", tail[600]);
        assert!(tail[2399] < 0.01);
    }

    #[test]
    fn replacing_a_song_fades_instead_of_cutting() {
        let mut c = MixCore::new(48_000);
        c.volume = 1.0;
        c.set_buffer(SLOT_SONG, Some(tone(20_000, 0.5)));
        c.play(PlayOpts::song(0, 20_000, false));
        for _ in 0..500 {
            c.next_frame();
        }
        c.set_buffer(SLOT_SONG, Some(tone(20_000, -0.5)));
        assert_eq!(c.head(), None, "telt niet meer als het liedje");
        let mut last = c.next_frame().0;
        assert!(last > 0.4);
        for _ in 0..400 {
            let x = c.next_frame().0;
            assert!((x - last).abs() < 0.01, "sprong van {last} naar {x}");
            last = x;
        }
        assert_eq!(last, 0.0);
        c.cleanup();
        assert_eq!((c.voices.len(), c.done.len()), (0, 1), "het oude geluid wordt buiten de audiothread opgeruimd");
    }

    #[test]
    fn many_sounds_never_silence_the_player() {
        let mut c = MixCore::new(48_000);
        let b = tone(48_000, 0.001);
        c.play_buffer(b.clone(), PlayOpts::one_shot(SLOT_NONE, 0, 48_000, GROUP_PLAYER));
        for _ in 0..MAX_VOICES * 2 {
            c.play_buffer(b.clone(), PlayOpts::one_shot(SLOT_NONE, 0, 48_000, GROUP_DRUM));
        }
        assert_eq!(c.voices.len(), MAX_VOICES);
        assert!(c.voices.iter().any(|v| v.group == GROUP_PLAYER));
    }

    #[test]
    fn a_broken_value_does_not_stay_in_the_effects() {
        let mut c = MixCore::new(48_000);
        c.set_fx(1, TrackFx { delay: 0.5, reverb: 0.5, tone: 0.5, ..TrackFx::default() });
        c.play_buffer(Arc::new(vec![f32::NAN; 20]), PlayOpts { bus: 1, ..PlayOpts::one_shot(SLOT_NONE, 0, 10, GROUP_DRUM) });
        for _ in 0..50 {
            let (l, r) = c.next_frame();
            assert!(l.is_finite() && r.is_finite());
        }
        c.play_buffer(tone(48_000, 0.5), PlayOpts { bus: 1, ..PlayOpts::one_shot(SLOT_NONE, 0, 48_000, GROUP_DRUM) });
        let loud = (0..48_000).map(|_| c.next_frame().0).fold(0.0f32, |m, x| m.max(x.abs()));
        assert!(loud > 0.1 && loud.is_finite());
    }

    #[test]
    fn buffer_plan_follows_device_range() {
        assert_eq!(plan_buffer(None, Some((64, 512))), BufferPlan::Default);
        assert_eq!(plan_buffer(Some(256), Some((64, 512))), BufferPlan::Fixed(256));
        // Onbekend bereik: gewoon proberen; mislukt het, dan valt de engine zelf terug.
        assert_eq!(plan_buffer(Some(128), None), BufferPlan::Fixed(128));
        assert!(matches!(plan_buffer(Some(1024), Some((64, 512))), BufferPlan::Fallback(m) if m.contains("1024") && m.contains("512")));
        assert!(matches!(plan_buffer(Some(128), Some((256, 512))), BufferPlan::Fallback(_)));
        assert_eq!(buffer_label(None), "Standaard");
        assert_eq!(buffer_label(Some(256)), "256 frames");
        assert_eq!(BUFFER_CHOICES.len(), 5);
    }

    #[test]
    fn volume_changes_glide_without_a_jump() {
        let mut c = MixCore::new(48_000);
        c.volume = 1.0;
        c.next_frame();
        assert_eq!(c.volume_now, 1.0, "het eerste volume geldt meteen");
        c.volume = 0.0;
        let mut prev = c.volume_now;
        for _ in 0..9_600 {
            c.next_frame();
            assert!(prev - c.volume_now < 0.01, "geen sprong");
            prev = c.volume_now;
        }
        assert_eq!(c.volume_now, 0.0, "en echt stil aan het eind");
    }

    #[test]
    fn choke_groups_keep_drums_playing() {
        let mut c = MixCore::new(1000);
        c.volume = 1.0;
        c.set_buffer(SLOT_SONG, Some(tone(1000, 0.2)));
        c.set_buffer(SLOT_DRUMS, Some(tone(1000, 0.1)));
        c.play(PlayOpts::song(0, 1000, true));
        c.play(PlayOpts::one_shot(SLOT_DRUMS, 0, 1000, GROUP_DRUM));
        for _ in 0..50 {
            c.next_frame();
        }
        // Nieuw melodie-stukje: het oude stukje fadet uit, de drum niet.
        c.play(PlayOpts::song(500, 1000, true));
        for _ in 0..50 {
            c.next_frame();
        }
        c.cleanup();
        assert_eq!(c.voices.iter().filter(|v| v.group == GROUP_DRUM).count(), 1);
        assert_eq!(c.voices.iter().filter(|v| v.group == GROUP_MELODY).count(), 1);
        assert!(c.head().is_some_and(|h| h > 500));
    }

    #[test]
    fn a_slightly_early_or_late_press_continues_without_a_seam() {
        let mut c = MixCore::new(1000);
        c.volume = 1.0;
        c.set_buffer(SLOT_SONG, Some(tone(4000, 0.2)));
        // Eerste stukje 0..500, met wat uitloop tot 560.
        c.play(PlayOpts { join: 80, ..PlayOpts::song(0, 560, true) });
        for _ in 0..530 {
            c.next_frame();
        }
        // Volgend stukje (500..1000) 30 frames te laat ingedrukt: dezelfde stem loopt door.
        c.play(PlayOpts { join: 80, ..PlayOpts::song(500, 1000, true) });
        assert_eq!(c.voices.len(), 1, "geen tweede stem, geen naad");
        assert_eq!(c.voices[0].end, 1000);
        assert!(c.voices[0].fade_out.is_none());
        assert_eq!(c.head(), Some(530));
        // Te vroeg (60 frames voor 1000): ook doorlopen.
        for _ in 0..410 {
            c.next_frame();
        }
        c.play(PlayOpts { join: 80, ..PlayOpts::song(1000, 1500, true) });
        assert_eq!(c.voices.len(), 1);
        assert_eq!(c.voices[0].end, 1500);
        // Ver weg (een sprong in het liedje): gewoon opnieuw beginnen.
        c.play(PlayOpts { join: 80, ..PlayOpts::song(3000, 3500, true) });
        c.cleanup();
        assert!(c.voices.iter().any(|v| v.start == 3000 && v.fade_out.is_none()));
        assert!(c.voices.iter().filter(|v| v.start == 0).all(|v| v.fade_out.is_some()));
    }

    #[test]
    fn looped_voice_repeats_until_stopped() {
        let mut c = MixCore::new(1000);
        c.set_buffer(SLOT_USER, Some(tone(20, 0.3)));
        c.play(PlayOpts { looped: true, ..PlayOpts::one_shot(SLOT_USER, 0, 20, 5) });
        for _ in 0..200 {
            c.next_frame();
        }
        c.cleanup();
        assert_eq!(c.voices.len(), 1);
        c.stop_group(5);
        for _ in 0..50 {
            c.next_frame();
        }
        c.cleanup();
        assert!(c.voices.is_empty());
    }

    #[test]
    fn scheduled_own_buffer_starts_on_the_exact_frame_and_releases() {
        let mut c = MixCore::new(1000);
        c.volume = 1.0;
        let o = PlayOpts { slot: 255, ..PlayOpts::one_shot(255, 0, usize::MAX, GROUP_KEYS) };
        c.schedule(10, o, Some(tone(500, 0.5)));
        let out: Vec<f32> = (0..20).map(|_| c.next_frame().0).collect();
        assert!(out[..10].iter().all(|s| *s == 0.0), "{out:?}");
        assert!(out[12] > 0.2, "{out:?}");
        // Loslaten: binnen de uitklinktijd stil.
        c.release(GROUP_KEYS, 0.05);
        for _ in 0..60 {
            c.next_frame();
        }
        c.cleanup();
        assert!(c.is_silent());
        // Stop vergeet ook wat nog gepland stond.
        c.schedule(5, o, Some(tone(100, 0.5)));
        c.stop_all();
        assert!(c.is_silent());
    }

    fn ramp(frames: usize) -> SongBuffer {
        Arc::new((0..frames).flat_map(|i| [i as f32 / frames as f32 * 0.5; 2]).collect())
    }

    #[test]
    fn a_loop_joins_another_on_the_exact_frame() {
        let of = |g: u8, lock| PlayOpts { choke: Some(g), looped: true, lock, ..PlayOpts::one_shot(SLOT_NONE, 0, usize::MAX, g) };
        // Hoe ver het eerste begint, en waar het tweede van 1000 dan moet staan (eenheid 400).
        for (wait, want) in [(0, 0), (30, 30), (390, 990), (430, 30), (800, 0)] {
            let mut c = MixCore::new(1000);
            c.play_buffer(ramp(400), of(130, None));
            for _ in 0..wait {
                c.next_frame();
            }
            c.play_buffer(ramp(1000), of(131, Some((130, 400))));
            assert_eq!(c.voices.last().unwrap().pos, want, "na {wait} frames");
        }
        // Even lange lussen blijven eindeloos gelijk, waar je ook inspringt.
        let mut c = MixCore::new(1000);
        c.play_buffer(ramp(400), of(130, None));
        for _ in 0..250 {
            c.next_frame();
        }
        c.play_buffer(ramp(400), of(131, Some((130, 400))));
        for _ in 0..1234 {
            c.next_frame();
        }
        assert_eq!((c.voices.len(), c.voices[0].pos), (2, c.voices[1].pos));
        // Loopt daar niets (meer), dan begint hij gewoon vooraan.
        c.release(130, 0.01);
        c.play_buffer(ramp(400), of(132, Some((130, 400))));
        assert_eq!(c.voices.last().unwrap().pos, 0);
    }

    #[test]
    fn replacing_a_loop_is_not_heard() {
        let same = tone(500, 0.4);
        let o = PlayOpts { choke: Some(130), looped: true, lock: Some((130, 500)), ..PlayOpts::one_shot(SLOT_NONE, 0, usize::MAX, 130) };
        let mut c = MixCore::new(8000);
        c.volume = 1.0;
        c.play_buffer(same.clone(), o);
        for _ in 0..100 {
            c.next_frame();
        }
        let before = c.next_frame().0;
        c.play_buffer(same, o);
        // Ook over de naad heen: overal hetzelfde geluid, geen gaatje en geen bult.
        for i in 0..900 {
            let v = c.next_frame().0;
            assert!((v - before).abs() < 1e-3, "frame {i}: {v} in plaats van {before}");
        }
    }

    #[test]
    fn one_pad_can_be_called_off_without_the_others() {
        let mut c = MixCore::new(1000);
        let o = |g| PlayOpts::one_shot(SLOT_NONE, 0, usize::MAX, g);
        c.schedule_by(5, OWNER_SAMPLES, 130, Due::Play(o(130), Some(tone(100, 0.5))));
        c.schedule_by(5, OWNER_SAMPLES, 130, Due::Release(129, 0.01));
        c.schedule_by(5, OWNER_SAMPLES, 131, Due::Play(o(131), Some(tone(100, 0.5))));
        c.cancel_by(OWNER_SAMPLES, 130);
        for _ in 0..10 {
            c.next_frame();
        }
        assert_eq!(c.voices.iter().map(|v| v.group).collect::<Vec<_>>(), [131]);
    }

    #[test]
    fn scheduled_events_keep_their_order_and_owners() {
        let mut c = MixCore::new(1000);
        c.volume = 1.0;
        let o = PlayOpts { slot: 255, ..PlayOpts::one_shot(255, 0, usize::MAX, GROUP_KEYS) };
        // Zelfde frame: eerst los, dan opnieuw aan → de noot klinkt.
        c.schedule_due(5, OWNER_PIANO, Due::Release(GROUP_KEYS, 0.002));
        c.schedule_due(5, OWNER_PIANO, Due::Play(o, Some(tone(500, 0.5))));
        // De beat stoppen laat de piano met rust.
        c.schedule(8, o, Some(tone(500, 0.5)));
        c.cancel_scheduled();
        for _ in 0..30 {
            c.next_frame();
        }
        c.cleanup();
        assert_eq!(c.voices.len(), 1);
        c.schedule_due(3, OWNER_PIANO, Due::Midi([0x90, 60, 100]));
        c.cancel_owner(OWNER_PIANO);
        assert!(c.pending.is_empty());
    }

    #[test]
    fn effects_bus_changes_only_its_own_voices() {
        let mut c = MixCore::new(1000);
        c.volume = 1.0;
        c.set_fx(3, TrackFx { pan: 1.0, ..TrackFx::default() });
        let o = PlayOpts { slot: 255, bus: 3, ..PlayOpts::one_shot(255, 0, usize::MAX, 9) };
        c.play_buffer(tone(100, 0.4), o);
        for _ in 0..10 {
            c.next_frame();
        }
        let (l, r) = c.next_frame();
        assert!(l.abs() < 1e-6 && r > 0.3, "{l} {r}");
        let mut d = MixCore::new(1000);
        d.volume = 1.0;
        d.set_fx(3, TrackFx { pan: 1.0, ..TrackFx::default() });
        d.play_buffer(tone(100, 0.4), PlayOpts { bus: 0, ..o });
        for _ in 0..10 {
            d.next_frame();
        }
        let (l, r) = d.next_frame();
        assert!(l > 0.3 && r > 0.3);
    }

    /// De projectketen (Limiter) werkt alleen op het projectkanaal.
    #[test]
    fn project_chain_limits_only_the_project_bus() {
        use crate::audio::mastering::{BusChain, BusStage, LimiterParams};
        let rate = 8000;
        let stage = BusStage { gain: 4.0, limiter: Some(LimiterParams { ceiling_db: -6.0, release_ms: 100.0, lookahead_ms: 3.0, auto_release: false }), compressor: None };
        let peak = |bus: u8| {
            let mut c = MixCore::new(rate);
            c.volume = 1.0;
            c.set_project_chain(Some(Box::new(BusChain::new(&[stage], rate))));
            c.play_buffer(tone(4000, 0.3), PlayOpts { slot: 255, bus, ..PlayOpts::one_shot(255, 0, usize::MAX, 9) });
            (0..3000).map(|_| c.next_frame().0.abs()).fold(0.0f32, f32::max)
        };
        let limited = peak(BUS_PROJECT);
        assert!(limited <= 10f32.powf(-6.0 / 20.0) + 1e-4 && limited > 0.45, "{limited}");
        // Ander kanaal: geen versterking, geen begrenzing.
        assert!((peak(0) - 0.3).abs() < 0.02, "{}", peak(0));
    }

    #[test]
    fn the_player_keeps_playing_when_the_game_goes_silent() {
        let mut c = MixCore::new(1000);
        let o = PlayOpts { choke: Some(GROUP_PLAYER), ..PlayOpts::one_shot(SLOT_NONE, 0, 900, GROUP_PLAYER) };
        c.play_buffer(tone(900, 0.3), o);
        c.set_buffer(SLOT_USER, Some(tone(500, 0.3)));
        c.play(PlayOpts::one_shot(SLOT_USER, 0, 500, GROUP_DRUM));
        c.stop_all();
        // Een ander liedje in de Studio laden ruimt de slots op; de speler heeft daar geen last van.
        c.set_buffer(SLOT_USER, None);
        for _ in 0..100 {
            c.next_frame();
        }
        c.cleanup();
        assert_eq!(c.voices.iter().map(|v| v.group).collect::<Vec<_>>(), [GROUP_PLAYER]);
        // Doorspoelen: de oude stem vervaagt, de nieuwe neemt het over.
        c.play_buffer(tone(900, 0.3), PlayOpts { start: 300, ..o });
        for _ in 0..50 {
            c.next_frame();
        }
        c.cleanup();
        assert_eq!(c.voices.len(), 1);
        assert_eq!(c.voices[0].pos, 350);
    }

    #[test]
    fn offline_render_and_wav() {
        let rate = 8000;
        let buf = tone(rate as usize, 0.5);
        let ev = [OfflineEvent::Play(0.0, PlayOpts::song(0, 4000, true)), OfflineEvent::Play(0.25, PlayOpts::one_shot(SLOT_CLICK, 0, 400, GROUP_CLICK))];
        let out = render_offline(rate, &[(SLOT_SONG, buf)], &ev, 0.6);
        assert!(out.len() >= (rate as usize / 2) * 2, "{}", out.len());
        assert!(out.iter().any(|s| s.abs() > 0.3));
        let path = std::env::temp_dir().join("padplay-test.wav");
        write_wav(&path, rate, &out).unwrap();
        let bytes = std::fs::read(&path).unwrap();
        assert_eq!(&bytes[0..4], b"RIFF");
        assert_eq!(bytes.len(), 44 + out.len() * 2);
        let _ = std::fs::remove_file(path);
    }
}
