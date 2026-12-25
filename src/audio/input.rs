//! Opnemen van de microfoon of line-in (bijvoorbeeld een keyboard met een audiokabel).
//!
//! Elk blok krijgt het moment mee waarop het echt klonk, zodat een opname later precies op zijn
//! plek in de muziek ligt, hoe groot de vertraging van de geluidskaart ook is.

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, Sample, SizedSample};
use crossbeam_channel::{Receiver, Sender, unbounded};
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Instant;

/// Een blok opgenomen geluid (stereo) en wanneer het eerste frame klonk.
pub struct Chunk {
    pub at: Instant,
    pub stereo: Vec<f32>,
}

pub struct AudioInput {
    pub device_name: String,
    pub rate: u32,
    rx: Receiver<Chunk>,
    level: Arc<AtomicU32>,
    /// De stream leeft op zijn eigen thread; weggooien stopt hem.
    _stop: Sender<()>,
}

pub fn input_device_names() -> Vec<String> {
    let host = cpal::default_host();
    host.input_devices().map(|it| it.filter_map(|d| d.description().ok().map(|x| x.name().to_string())).collect()).unwrap_or_default()
}

impl AudioInput {
    pub fn start(device: Option<&str>) -> anyhow::Result<Self> {
        let (tx, rx) = unbounded();
        let (stop, stop_rx) = unbounded::<()>();
        let (ready_tx, ready_rx) = std::sync::mpsc::channel();
        let level = Arc::new(AtomicU32::new(0));
        let (wanted, lv) = (device.map(str::to_string), level.clone());
        std::thread::Builder::new().name("opname".into()).spawn(move || {
            let r = open(wanted.as_deref(), tx, lv);
            match r {
                Ok((stream, rate, name)) => {
                    let _ = ready_tx.send(Ok((rate, name)));
                    // Wachten tot `AudioInput` weg is.
                    let _ = stop_rx.recv();
                    drop(stream);
                }
                Err(e) => {
                    let _ = ready_tx.send(Err(e));
                }
            }
        })?;
        let (rate, device_name) = ready_rx.recv()??;
        Ok(Self { device_name, rate, rx, level, _stop: stop })
    }

    pub fn poll(&self) -> Vec<Chunk> {
        self.rx.try_iter().collect()
    }

    /// Hoe hard er nu iets binnenkomt (0..1).
    pub fn level(&self) -> f32 {
        f32::from_bits(self.level.load(Ordering::Relaxed))
    }
}

fn open(wanted: Option<&str>, tx: Sender<Chunk>, level: Arc<AtomicU32>) -> anyhow::Result<(cpal::Stream, u32, String)> {
    if crate::util::ai_home().is_some() {
        anyhow::bail!(t!("de AI mag niet meeluisteren", "the AI may not listen in"));
    }
    let host = cpal::default_host();
    let device = wanted
        .and_then(|w| host.input_devices().ok()?.find(|d| d.description().is_ok_and(|x| x.name() == w)))
        .or_else(|| host.default_input_device())
        .ok_or_else(|| anyhow::anyhow!(t!("geen microfoon of line-in gevonden", "no microphone or line in found")))?;
    let name = device.description().map(|d| d.name().to_string()).unwrap_or_else(|_| t!("Standaard", "Default").into());
    let supported = device.default_input_config()?;
    let format = supported.sample_format();
    let config: cpal::StreamConfig = supported.into();
    let rate = config.sample_rate;
    let stream = match format {
        cpal::SampleFormat::F32 => build::<f32>(&device, config, tx, level)?,
        cpal::SampleFormat::I16 => build::<i16>(&device, config, tx, level)?,
        cpal::SampleFormat::I32 => build::<i32>(&device, config, tx, level)?,
        cpal::SampleFormat::U16 => build::<u16>(&device, config, tx, level)?,
        other => anyhow::bail!(tf!("sampleformaat {other} niet ondersteund", "sample format {other} is not supported")),
    };
    stream.play()?;
    Ok((stream, rate, name))
}

fn build<T>(device: &cpal::Device, config: cpal::StreamConfig, tx: Sender<Chunk>, level: Arc<AtomicU32>) -> anyhow::Result<cpal::Stream>
where
    T: SizedSample + Send + 'static,
    f32: FromSample<T>,
{
    let channels = usize::from(config.channels).max(1);
    Ok(device.build_input_stream(
        config,
        move |data: &[T], info: &cpal::InputCallbackInfo| {
            let ts = info.timestamp();
            let at = Instant::now() - ts.callback.duration_since(ts.capture);
            let stereo: Vec<f32> = data
                .chunks_exact(channels)
                .flat_map(|f| {
                    let l = f32::from_sample(f[0]);
                    [l, if channels > 1 { f32::from_sample(f[1]) } else { l }]
                })
                .collect();
            let peak = stereo.iter().fold(0.0f32, |m, x| m.max(x.abs()));
            let old = f32::from_bits(level.load(Ordering::Relaxed));
            level.store(peak.max(old * 0.9).to_bits(), Ordering::Relaxed);
            let _ = tx.send(Chunk { at, stereo });
        },
        |err| eprintln!("opnamefout: {err}"),
        None,
    )?)
}
