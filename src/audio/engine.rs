//! Afspelen met lage vertraging: een kleine mixer die stukjes geluid start en stopt.
//!
//! De mixer kent meerdere bronnen ("slots"): het liedje zelf, de melodie en de drums apart,
//! een metronoomtik en eigen samples. Elke stem hoort bij een groep; een nieuwe stem kan een
//! groep eerst laten stoppen ("choke"), zodat melodie-stukjes netjes op elkaar aansluiten
//! terwijl drums er gewoon doorheen blijven klinken.

use crossbeam_channel::{Receiver, Sender, unbounded};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, SizedSample};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::time::{Duration, Instant};

pub type SongBuffer = Arc<Vec<f32>>;

/// Bronnen in de mixer.
pub const SLOT_SONG: u8 = 0;
pub const SLOT_MELODY: u8 = 1;
pub const SLOT_DRUMS: u8 = 2;
pub const SLOT_CLICK: u8 = 3;
/// Eerste slot voor eigen samples (tot `MAX_SLOTS`).
pub const SLOT_USER: u8 = 8;
pub const MAX_SLOTS: usize = 64;

/// Groepen voor "choke": een nieuwe stem stopt de stemmen in dezelfde groep.
pub const GROUP_MELODY: u8 = 1;
pub const GROUP_DRUM: u8 = 2;
pub const GROUP_CLICK: u8 = 3;
/// Drumgroepen per soort (hi-hats stoppen elkaar, kicks niet), 10 + soort.
pub const GROUP_DRUM_KIND: u8 = 10;
/// Beat maken: 40 + spoor (zodat een spoor zichzelf kan afkappen).
pub const GROUP_BEAT: u8 = 40;
/// Beat maken: hi-hats van alle sporen kappen elkaar af.
pub const GROUP_BEAT_HATS: u8 = 60;
/// Live gespeelde noten (toetsenbord op het raster): 128 + toets.
pub const GROUP_KEYS: u8 = 128;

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
}

impl PlayOpts {
    /// Een stukje van het liedje (melodie-groep, stopt het vorige stukje).
    pub fn song(start: usize, end: usize, choke: bool) -> Self {
        Self { slot: SLOT_SONG, start, end, gain: 1.0, choke: choke.then_some(GROUP_MELODY), group: GROUP_MELODY, looped: false, main: true }
    }

    /// Een losse klank (drum, sample) die niets anders stopt.
    pub fn one_shot(slot: u8, start: usize, end: usize, group: u8) -> Self {
        Self { slot, start, end, gain: 1.0, choke: None, group, looped: false, main: false }
    }
}

enum Cmd {
    SetBuffer(u8, Option<SongBuffer>),
    Play(PlayOpts),
    /// Een eigen buffer spelen (noot, drumklank) zonder slot.
    PlayBuf(SongBuffer, PlayOpts),
    /// Op een vast moment (nanoseconden sinds de start van de engine) beginnen.
    PlayAt(u64, PlayOpts, Option<SongBuffer>),
    /// Een groep zacht laten uitklinken (seconden).
    Release(u8, f32),
    /// Alles wat nog gepland staat vergeten.
    CancelScheduled,
    StopAll,
    SetVolume(f32),
}

/// Gedeelde toestand die de audio-thread bijwerkt (zonder locks).
pub struct EngineInfo {
    playhead: AtomicU64,
    stamp_nanos: AtomicU64,
    latency_nanos: AtomicU64,
    level: AtomicU32,
    active: AtomicBool,
}

pub struct AudioEngine {
    cmd: Sender<Cmd>,
    info: Arc<EngineInfo>,
    started: Instant,
    pub sample_rate: u32,
    pub device_name: String,
    stop: Option<Sender<()>>,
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
    fade_in: u32,
    fade_out: Option<(u32, u32)>,
}

/// Het eigenlijke mengen, los van de geluidskaart (ook gebruikt voor WAV-export).
pub struct MixCore {
    buffers: Vec<Option<SongBuffer>>,
    voices: Vec<Voice>,
    pub volume: f32,
    fade_in_len: u32,
    fade_out_len: u32,
    rate: u32,
    /// Aantal frames dat al gemengd is (klok voor geplande stemmen).
    frame: u64,
    /// Geplande stemmen: (frame, opties, eigen buffer).
    pending: Vec<(u64, PlayOpts, Option<SongBuffer>)>,
}

const MAX_VOICES: usize = 96;

impl MixCore {
    pub fn new(rate: u32) -> Self {
        Self {
            buffers: vec![None; MAX_SLOTS],
            voices: Vec::with_capacity(MAX_VOICES),
            volume: 0.9,
            fade_in_len: (rate / 1000).max(1) * 2,
            fade_out_len: (rate / 1000).max(1) * 6,
            rate: rate.max(1),
            frame: 0,
            pending: Vec::new(),
        }
    }

    /// Plan een stem over `delay` frames.
    pub fn schedule(&mut self, delay: u64, o: PlayOpts, own: Option<SongBuffer>) {
        self.pending.push((self.frame + delay, o, own));
    }

    pub fn cancel_scheduled(&mut self) {
        self.pending.clear();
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
        let mut i = 0;
        while i < self.pending.len() {
            if self.pending[i].0 <= now {
                let (_, o, own) = self.pending.swap_remove(i);
                match own {
                    Some(b) => self.play_buffer(b, o),
                    None => self.play(o),
                }
            } else {
                i += 1;
            }
        }
    }

    pub fn set_buffer(&mut self, slot: u8, buf: Option<SongBuffer>) {
        if (slot as usize) < MAX_SLOTS {
            self.voices.retain(|v| v.slot != slot);
            self.buffers[slot as usize] = buf;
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

    pub fn play(&mut self, o: PlayOpts) {
        if let Some(g) = o.choke {
            self.fade(|v| v.group == g);
        }
        let Some(Some(buf)) = self.buffers.get(o.slot as usize) else { return };
        let frames = buf.len() / 2;
        self.start_voice(o, frames, None);
    }

    /// Een eigen buffer spelen (stereo, interleaved).
    pub fn play_buffer(&mut self, buf: SongBuffer, o: PlayOpts) {
        if let Some(g) = o.choke {
            self.fade(|v| v.group == g);
        }
        let frames = buf.len() / 2;
        self.start_voice(o, frames, Some(buf));
    }

    fn start_voice(&mut self, o: PlayOpts, frames: usize, own: Option<SongBuffer>) {
        let end = o.end.min(frames);
        if o.start >= end {
            return;
        }
        if self.voices.len() >= MAX_VOICES {
            // De oudste niet-hoofdstem eruit (het liedje zelf blijft spelen).
            let k = self.voices.iter().position(|v| !v.main).unwrap_or(0);
            self.voices.remove(k);
        }
        self.voices.push(Voice {
            own,
            slot: o.slot,
            pos: o.start,
            start: o.start,
            end,
            gain: o.gain,
            group: o.group,
            looped: o.looped,
            main: o.main,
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
        self.fade(|_| true);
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
        let (mut l, mut r) = (0.0f32, 0.0f32);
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
                l += buf[i] * g;
                r += buf[i + 1] * g;
            }
            v.pos += 1;
            if v.looped && v.pos >= v.end && v.fade_out.is_none() {
                v.pos = v.start;
                v.fade_in = fi;
            }
        }
        (soft_clip(l * self.volume), soft_clip(r * self.volume))
    }

    fn cleanup(&mut self) {
        self.voices.retain(|v| v.pos < v.end);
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
}

impl Mixer {
    /// `now` = nanoseconden sinds de start; het eerste frame van deze callback hoort bij `now`.
    fn handle_commands(&mut self, now: u64) {
        while let Ok(cmd) = self.rx.try_recv() {
            match cmd {
                Cmd::SetBuffer(slot, b) => self.core.set_buffer(slot, b),
                Cmd::Play(o) => self.core.play(o),
                Cmd::PlayBuf(b, o) => self.core.play_buffer(b, o),
                Cmd::PlayAt(at, o, own) => {
                    let delay = at.saturating_sub(now) as u128 * self.core.rate as u128 / 1_000_000_000;
                    self.core.schedule(delay as u64, o, own);
                }
                Cmd::Release(g, secs) => self.core.release(g, secs),
                Cmd::CancelScheduled => self.core.cancel_scheduled(),
                Cmd::StopAll => self.core.stop_all(),
                Cmd::SetVolume(v) => self.core.volume = v.clamp(0.0, 1.5),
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
        if let Some(l) = latency {
            self.info.latency_nanos.store(l.as_nanos() as u64, Ordering::Relaxed);
        }
        let mut sum_sq = 0.0f32;
        let frames = data.len() / channels.max(1);
        for f in 0..frames {
            let (l, r) = self.core.next_frame();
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
    host.output_devices()
        .map(|it| it.filter_map(|d| d.description().ok().map(|x| x.name().to_string())).collect())
        .unwrap_or_default()
}

impl AudioEngine {
    /// Start het geluid op het gekozen apparaat (of het standaardapparaat).
    pub fn start(device_name: Option<&str>) -> anyhow::Result<Self> {
        let (cmd_tx, cmd_rx) = unbounded();
        let info = Arc::new(EngineInfo {
            playhead: AtomicU64::new(0),
            stamp_nanos: AtomicU64::new(0),
            latency_nanos: AtomicU64::new(0),
            level: AtomicU32::new(0),
            active: AtomicBool::new(false),
        });
        let started = Instant::now();
        let (ready_tx, ready_rx) = std::sync::mpsc::channel::<anyhow::Result<(u32, String)>>();
        let (stop_tx, stop_rx) = unbounded::<()>();
        let wanted = device_name.map(|s| s.to_string());
        let info2 = info.clone();
        std::thread::Builder::new()
            .name("audio".into())
            .spawn(move || {
                let result = (|| -> anyhow::Result<(cpal::Stream, u32, String)> {
                    let host = cpal::default_host();
                    let device = wanted
                        .as_ref()
                        .and_then(|w| {
                            host.output_devices().ok()?.find(|d| d.description().map(|x| x.name() == w).unwrap_or(false))
                        })
                        .or_else(|| host.default_output_device())
                        .ok_or_else(|| anyhow::anyhow!("geen geluidsuitgang gevonden"))?;
                    let name = device.description().map(|d| d.name().to_string()).unwrap_or_else(|_| "Standaard".into());
                    let supported = device.default_output_config()?;
                    let format = supported.sample_format();
                    let config: cpal::StreamConfig = supported.into();
                    let rate = config.sample_rate;
                    let mut core = MixCore::new(rate);
                    core.set_buffer(SLOT_CLICK, Some(click_buffer(rate)));
                    let mixer = Mixer { rx: cmd_rx, info: info2, started, core, level: 0.0 };
                    let stream = match format {
                        cpal::SampleFormat::F32 => build::<f32>(&device, config, mixer)?,
                        cpal::SampleFormat::I16 => build::<i16>(&device, config, mixer)?,
                        cpal::SampleFormat::I32 => build::<i32>(&device, config, mixer)?,
                        cpal::SampleFormat::U16 => build::<u16>(&device, config, mixer)?,
                        cpal::SampleFormat::F64 => build::<f64>(&device, config, mixer)?,
                        other => anyhow::bail!("sampleformaat {other} niet ondersteund"),
                    };
                    stream.play()?;
                    Ok((stream, rate, name))
                })();
                match result {
                    Ok((stream, rate, name)) => {
                        let _ = ready_tx.send(Ok((rate, name)));
                        let _ = stop_rx.recv();
                        drop(stream);
                    }
                    Err(e) => {
                        let _ = ready_tx.send(Err(e));
                    }
                }
            })?;
        let (sample_rate, device_name) = ready_rx.recv()??;
        Ok(Self { cmd: cmd_tx, info, started, sample_rate, device_name, stop: Some(stop_tx) })
    }

    pub fn set_song(&self, song: SongBuffer) {
        self.set_buffer(SLOT_SONG, Some(song));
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

    /// Een stem op een vast moment laten beginnen (sample-precies, voor de sequencer).
    /// Momenten in het verleden beginnen meteen.
    pub fn play_at(&self, when: Instant, o: PlayOpts, buf: Option<SongBuffer>) {
        let at = when.saturating_duration_since(self.started).as_nanos() as u64;
        let _ = self.cmd.send(Cmd::PlayAt(at, o, buf));
    }

    /// Een groep zacht laten uitklinken (losgelaten toets).
    pub fn release(&self, group: u8, secs: f32) {
        let _ = self.cmd.send(Cmd::Release(group, secs));
    }

    /// Geplande stemmen vergeten (sequencer gestopt).
    pub fn cancel_scheduled(&self) {
        let _ = self.cmd.send(Cmd::CancelScheduled);
    }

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

fn build<T>(device: &cpal::Device, config: cpal::StreamConfig, mut mixer: Mixer) -> anyhow::Result<cpal::Stream>
where
    T: SizedSample + FromSample<f32> + 'static,
{
    let channels = config.channels as usize;
    let stream = device.build_output_stream(
        config,
        move |data: &mut [T], info: &cpal::OutputCallbackInfo| {
            let ts = info.timestamp();
            let latency = ts.playback.duration_since(ts.callback);
            mixer.render(data, channels, Some(latency));
        },
        |err| eprintln!("audiofout: {err}"),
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
