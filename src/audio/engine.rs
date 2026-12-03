//! Afspelen met lage vertraging: een kleine mixer die stukjes van het liedje start en stopt.

use crossbeam_channel::{Receiver, Sender, unbounded};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, SizedSample};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::time::{Duration, Instant};

pub type SongBuffer = Arc<Vec<f32>>;

enum Cmd {
    SetSong(SongBuffer),
    Play { start: usize, end: usize, choke: bool, gain: f32 },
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

struct Voice {
    pos: usize,
    end: usize,
    gain: f32,
    fade_in: u32,
    fade_out: Option<(u32, u32)>,
}

struct Mixer {
    rx: Receiver<Cmd>,
    info: Arc<EngineInfo>,
    started: Instant,
    song: Option<SongBuffer>,
    voices: Vec<Voice>,
    volume: f32,
    fade_in_len: u32,
    fade_out_len: u32,
    level: f32,
}

impl Mixer {
    fn handle_commands(&mut self) {
        while let Ok(cmd) = self.rx.try_recv() {
            match cmd {
                Cmd::SetSong(s) => {
                    self.voices.clear();
                    self.song = Some(s);
                }
                Cmd::Play { start, end, choke, gain } => {
                    if choke {
                        for v in &mut self.voices {
                            if v.fade_out.is_none() {
                                v.fade_out = Some((self.fade_out_len, self.fade_out_len));
                            }
                        }
                    }
                    if let Some(song) = &self.song {
                        let frames = song.len() / 2;
                        let end = end.min(frames);
                        if start < end {
                            if self.voices.len() >= 24 {
                                self.voices.remove(0);
                            }
                            self.voices.push(Voice { pos: start, end, gain, fade_in: self.fade_in_len, fade_out: None });
                        }
                    }
                }
                Cmd::StopAll => {
                    for v in &mut self.voices {
                        v.fade_out = Some((self.fade_out_len, self.fade_out_len));
                    }
                }
                Cmd::SetVolume(v) => self.volume = v.clamp(0.0, 1.5),
            }
        }
    }

    fn render<T: SizedSample + FromSample<f32>>(&mut self, data: &mut [T], channels: usize, latency: Option<Duration>) {
        self.handle_commands();
        let now = self.started.elapsed().as_nanos() as u64;
        // Speelkop = positie van de nieuwste stem die nog niet uitfadet.
        let head = self.voices.iter().rev().find(|v| v.fade_out.is_none()).map(|v| v.pos as u64);
        match head {
            Some(h) => {
                self.info.playhead.store(h, Ordering::Relaxed);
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
        let song = self.song.clone();
        for f in 0..frames {
            let (mut l, mut r) = (0.0f32, 0.0f32);
            if let Some(song) = &song {
                for v in &mut self.voices {
                    if v.pos >= v.end {
                        continue;
                    }
                    let mut g = v.gain;
                    if v.fade_in > 0 {
                        g *= 1.0 - v.fade_in as f32 / self.fade_in_len as f32;
                        v.fade_in -= 1;
                    }
                    if let Some((left, total)) = &mut v.fade_out {
                        g *= *left as f32 / *total as f32;
                        if *left == 0 {
                            v.pos = v.end;
                            continue;
                        }
                        *left -= 1;
                    }
                    // Kort uitfaden vlak voor het einde van een stukje voorkomt klikjes.
                    let remaining = (v.end - v.pos) as u32;
                    if remaining < self.fade_out_len {
                        g *= remaining as f32 / self.fade_out_len as f32;
                    }
                    let i = v.pos * 2;
                    l += song[i] * g;
                    r += song[i + 1] * g;
                    v.pos += 1;
                }
            }
            l *= self.volume;
            r *= self.volume;
            // Zachte begrenzer tegen vervorming als stemmen overlappen.
            l = soft_clip(l);
            r = soft_clip(r);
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
        self.voices.retain(|v| v.pos < v.end);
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
                    let mixer = Mixer {
                        rx: cmd_rx,
                        info: info2,
                        started,
                        song: None,
                        voices: Vec::with_capacity(32),
                        volume: 0.9,
                        fade_in_len: (rate / 1000).max(1) * 2,
                        fade_out_len: (rate / 1000).max(1) * 6,
                        level: 0.0,
                    };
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
        let _ = self.cmd.send(Cmd::SetSong(song));
    }

    /// Speel frames `start..end` van het huidige liedje. `choke` stopt eerst wat er al speelt.
    pub fn play(&self, start: usize, end: usize, choke: bool) {
        let _ = self.cmd.send(Cmd::Play { start, end, choke, gain: 1.0 });
    }

    pub fn play_seconds(&self, start: f64, end: f64, choke: bool) {
        let sr = self.sample_rate as f64;
        self.play((start.max(0.0) * sr) as usize, (end.max(0.0) * sr) as usize, choke);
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
