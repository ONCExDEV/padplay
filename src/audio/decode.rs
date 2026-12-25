//! Audiobestanden inlezen (mp3, flac, wav, ogg, m4a/aac, aiff …) naar stereo f32.

use anyhow::{Context, Result, anyhow};
use std::path::Path;
use symphonia::core::codecs::audio::AudioDecoderOptions;
use symphonia::core::errors::Error;
use symphonia::core::formats::probe::Hint;
use symphonia::core::formats::{FormatOptions, TrackType};
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;

pub const AUDIO_EXTENSIONS: [&str; 10] = ["mp3", "flac", "wav", "ogg", "oga", "m4a", "aac", "mp4", "aiff", "aif"];

pub fn is_audio_file(path: &Path) -> bool {
    path.extension().and_then(|e| e.to_str()).map(|e| AUDIO_EXTENSIONS.contains(&e.to_ascii_lowercase().as_str())).unwrap_or(false)
}

/// Gedecodeerde audio: stereo, interleaved (L R L R …).
#[derive(Clone, Debug, Default)]
pub struct AudioData {
    pub samples: Vec<f32>,
    pub sample_rate: u32,
}

impl AudioData {
    pub fn frames(&self) -> usize {
        self.samples.len() / 2
    }

    pub fn duration(&self) -> f64 {
        if self.sample_rate == 0 { 0.0 } else { self.frames() as f64 / self.sample_rate as f64 }
    }

    /// Mono-mix voor analyse.
    pub fn mono(&self) -> Vec<f32> {
        self.samples.as_chunks::<2>().0.iter().map(|f| 0.5 * (f[0] + f[1])).collect()
    }
}

/// Een kapot bestand mag de lezer laten struikelen, maar nooit de thread die erop wacht.
pub fn decode_file(path: &Path) -> Result<AudioData> {
    std::panic::catch_unwind(|| read_file(path)).unwrap_or_else(|_| Err(anyhow!(t!("het bestand is beschadigd", "the file is damaged"))))
}

fn read_file(path: &Path) -> Result<AudioData> {
    let file = std::fs::File::open(path).with_context(|| tf!("kan {} niet openen", "cannot open {}", path.display()))?;
    let mss = MediaSourceStream::new(Box::new(file), Default::default());
    let mut hint = Hint::new();
    if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
        hint.with_extension(ext);
    }
    let mut format =
        symphonia::default::get_probe().probe(&hint, mss, FormatOptions::default(), MetadataOptions::default()).map_err(|e| anyhow!(tf!("onbekend formaat: {e}", "unknown format: {e}")))?;
    let track = format.default_track(TrackType::Audio).ok_or_else(|| anyhow!(t!("geen audiospoor", "no audio track")))?;
    let params = track.codec_params.as_ref().and_then(|p| p.audio()).ok_or_else(|| anyhow!(t!("geen audio-parameters", "no audio settings")))?;
    let mut decoder =
        symphonia::default::get_codecs().make_audio_decoder(params, &AudioDecoderOptions::default()).map_err(|e| anyhow!(tf!("codec niet ondersteund: {e}", "codec not supported: {e}")))?;
    let track_id = track.id;

    let mut out: Vec<f32> = Vec::new();
    let mut rate = 0u32;
    let mut buf: Vec<f32> = Vec::new();
    loop {
        let packet = match format.next_packet() {
            Ok(Some(p)) => p,
            Ok(None) => break,
            Err(Error::ResetRequired) => break,
            Err(Error::IoError(_)) => break,
            Err(e) => return Err(anyhow!(tf!("leesfout: {e}", "read error: {e}"))),
        };
        if packet.track_id != track_id {
            continue;
        }
        match decoder.decode(&packet) {
            Ok(audio) => {
                let spec = audio.spec();
                rate = spec.rate();
                let ch = spec.channels().count().max(1);
                buf.resize(audio.samples_interleaved(), 0.0);
                audio.copy_to_slice_interleaved(&mut buf);
                out.reserve(buf.len() / ch * 2);
                for frame in buf.chunks_exact(ch) {
                    let (l, r) = if ch == 1 { (frame[0], frame[0]) } else { (frame[0], frame[1]) };
                    out.push(l);
                    out.push(r);
                }
            }
            Err(Error::DecodeError(_)) | Err(Error::IoError(_)) => continue,
            Err(e) => return Err(anyhow!(tf!("decodeerfout: {e}", "decoding error: {e}"))),
        }
    }
    if out.is_empty() || rate == 0 {
        return Err(anyhow!(t!("bestand bevat geen geluid", "the file has no sound")));
    }
    Ok(AudioData { samples: out, sample_rate: rate })
}

/// Schrijf een simpel 16-bit WAV-bestand (gebruikt voor tests en demo-liedjes).
#[cfg_attr(not(test), allow(dead_code))]
pub fn write_wav(path: &Path, data: &AudioData) -> Result<()> {
    use std::io::Write;
    let mut f = std::io::BufWriter::new(std::fs::File::create(path)?);
    let n = data.samples.len() as u32 * 2;
    f.write_all(b"RIFF")?;
    f.write_all(&(36 + n).to_le_bytes())?;
    f.write_all(b"WAVEfmt ")?;
    f.write_all(&16u32.to_le_bytes())?;
    f.write_all(&1u16.to_le_bytes())?;
    f.write_all(&2u16.to_le_bytes())?;
    f.write_all(&data.sample_rate.to_le_bytes())?;
    f.write_all(&(data.sample_rate * 4).to_le_bytes())?;
    f.write_all(&4u16.to_le_bytes())?;
    f.write_all(&16u16.to_le_bytes())?;
    f.write_all(b"data")?;
    f.write_all(&n.to_le_bytes())?;
    for s in &data.samples {
        f.write_all(&((s.clamp(-1.0, 1.0) * 32767.0) as i16).to_le_bytes())?;
    }
    Ok(())
}
