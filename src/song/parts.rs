//! De vier sporen van een gesplitst liedje (drums, bas, zang, rest) op schijf. Eén keer splitsen is
//! genoeg: daarna staan ze klaar als FLAC, zonder verlies en ongeveer half zo groot als WAV.

use crate::analysis::demucs::{self, Split};
use crate::analysis::key::SongKey;
use crate::analysis::stems::DrumHit;
use crate::audio::SongBuffer;
use crate::audio::resample::resample_stereo;
use crate::util;
use anyhow::{Context, anyhow};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, PartialOrd, Ord)]
pub enum Part {
    Drums,
    Bass,
    Vocals,
    Rest,
}

impl Part {
    pub const ALL: [Part; 4] = [Part::Drums, Part::Bass, Part::Vocals, Part::Rest];

    pub fn name(self) -> &'static str {
        match self {
            Part::Drums => "Drums",
            Part::Bass => "Bas",
            Part::Vocals => "Zang",
            Part::Rest => "Rest",
        }
    }

    fn file(self) -> &'static str {
        match self {
            Part::Drums => "drums.flac",
            Part::Bass => "bas.flac",
            Part::Vocals => "zang.flac",
            Part::Rest => "rest.flac",
        }
    }
}

/// Wat we over een gesplitst liedje weten.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Info {
    pub title: String,
    pub duration: f64,
    pub hits: Vec<DrumHit>,
    pub key: Option<SongKey>,
    /// Golfvorm per spoor (0..1), `WAVE_RATE` waarden per seconde.
    pub waves: Vec<Vec<f32>>,
}

pub const WAVE_RATE: f64 = 50.0;

fn root() -> PathBuf {
    util::data_dir().join("sporen")
}

pub fn dir(key: &str) -> PathBuf {
    root().join(key)
}

/// Is dit liedje al gesplitst?
pub fn exists(key: &str) -> bool {
    !key.is_empty() && dir(key).join("info.json").is_file()
}

/// De sleutels van alle gesplitste liedjes.
pub fn all() -> Vec<String> {
    let Ok(rd) = std::fs::read_dir(root()) else { return Vec::new() };
    rd.flatten().filter(|e| e.path().join("info.json").is_file()).map(|e| e.file_name().to_string_lossy().into_owned()).collect()
}

pub fn info(key: &str) -> Option<Info> {
    util::load_json(&dir(key).join("info.json"))
}

/// Ruimte op schijf (bytes).
pub fn size(key: &str) -> u64 {
    Part::ALL.iter().filter_map(|p| std::fs::metadata(dir(key).join(p.file())).ok()).map(|m| m.len()).sum()
}

/// De losse sporen van een liedje weghalen. Zonder `info.json` telt het meteen niet meer als gesplitst.
pub fn remove(key: &str) -> anyhow::Result<()> {
    remove_at(&root(), key)
}

fn remove_at(root: &Path, key: &str) -> anyhow::Result<()> {
    if key.is_empty() || !key.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err(anyhow!("ongeldig liedje"));
    }
    let d = root.join(key);
    if !d.is_dir() {
        return Ok(());
    }
    // Eerst de grote bestanden: lukt dat niet, dan blijft het liedje in de lijst staan.
    for p in Part::ALL {
        match std::fs::remove_file(d.join(p.file())) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e.into()),
            _ => {}
        }
    }
    std::fs::remove_dir_all(d)?;
    Ok(())
}

/// Golfvorm voor op het scherm: de piek per stukje.
pub fn wave(stereo: &[f32], rate: u32) -> Vec<f32> {
    let step = ((f64::from(rate) / WAVE_RATE) as usize).max(1) * 2;
    stereo.chunks(step).map(|c| c.iter().fold(0.0f32, |m, x| m.max(x.abs())).min(1.0)).collect()
}

/// Bewaren. Pas als alle vier de sporen geschreven zijn, telt het liedje als gesplitst.
pub fn save(key: &str, title: &str, s: &Split) -> anyhow::Result<Info> {
    let d = dir(key);
    std::fs::create_dir_all(&d)?;
    let _ = std::fs::remove_file(d.join("info.json"));
    let stems = [(Part::Drums, &s.drums), (Part::Bass, &s.bass), (Part::Vocals, &s.vocals), (Part::Rest, &s.rest)];
    let written: Vec<anyhow::Result<()>> = std::thread::scope(|sc| {
        let jobs: Vec<_> = stems.iter().map(|(p, data)| sc.spawn(|| write_flac(&d.join(p.file()), demucs::RATE, data))).collect();
        jobs.into_iter().map(|j| j.join().unwrap_or_else(|_| Err(anyhow!("schrijven mislukt")))).collect()
    });
    written.into_iter().collect::<anyhow::Result<()>>()?;
    let mut tonal = s.rest.clone();
    for (t, b) in tonal.iter_mut().zip(&s.bass) {
        *t += b;
    }
    let info = Info {
        title: title.to_string(),
        duration: s.drums.len() as f64 / 2.0 / f64::from(demucs::RATE),
        hits: crate::analysis::stems::detect_hits(&s.drums, demucs::RATE),
        key: crate::analysis::key::detect(&tonal, demucs::RATE),
        waves: stems.iter().map(|(_, data)| wave(data, demucs::RATE)).collect(),
    };
    util::save_json(&d.join("info.json"), &info)?;
    Ok(info)
}

/// Eén spoor laden op de samplefrequentie van de geluidskaart.
pub fn load(key: &str, part: Part, rate: u32) -> anyhow::Result<SongBuffer> {
    let a = crate::audio::decode_file(&dir(key).join(part.file()))?;
    Ok(SongBuffer::new(resample_stereo(&a.samples, a.sample_rate, rate)))
}

/// Meerdere sporen tegelijk laden.
pub fn load_many(key: &str, parts: &[Part], rate: u32) -> anyhow::Result<Vec<SongBuffer>> {
    std::thread::scope(|s| {
        let jobs: Vec<_> = parts.iter().map(|p| s.spawn(|| load(key, *p, rate))).collect();
        jobs.into_iter().map(|j| j.join().unwrap_or_else(|_| Err(anyhow!("laden mislukt")))).collect()
    })
}

/// Stereo f32 als 16-bits FLAC.
pub fn write_flac(path: &Path, rate: u32, stereo: &[f32]) -> anyhow::Result<()> {
    use flacenc::component::BitRepr;
    use flacenc::error::Verify;
    let samples: Vec<i32> = stereo.iter().map(|x| (x.clamp(-1.0, 1.0) * 32767.0).round() as i32).collect();
    let config = flacenc::config::Encoder::default().into_verified().map_err(|_| anyhow!("FLAC-instellingen"))?;
    let source = flacenc::source::MemSource::from_samples(&samples, 2, 16, rate as usize);
    let stream = flacenc::encode_with_fixed_block_size(&config, source, config.block_size).map_err(|e| anyhow!("FLAC: {e:?}"))?;
    let mut sink = flacenc::bitsink::ByteSink::new();
    stream.write(&mut sink).map_err(|_| anyhow!("FLAC schrijven"))?;
    // De kortere laatste frame telt volgens het formaat niet mee voor de kleinste blokgrootte; met
    // het verkeerde getal hier weigeren lezers het bestand.
    let mut bytes = sink.as_slice().to_vec();
    if let Some(min_block) = bytes.get_mut(8..10) {
        min_block.copy_from_slice(&(config.block_size as u16).to_be_bytes());
    }
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, bytes).context("kan niet naar de schijf schrijven")?;
    std::fs::rename(&tmp, path)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn removing_touches_only_that_song() {
        let d = tempfile::tempdir().unwrap();
        for k in ["ab12", "cd34"] {
            std::fs::create_dir_all(d.path().join(k)).unwrap();
            std::fs::write(d.path().join(k).join("drums.flac"), b"x").unwrap();
            std::fs::write(d.path().join(k).join("info.json"), b"{}").unwrap();
        }
        for bad in ["", "..", "../ab12", "."] {
            assert!(remove_at(d.path(), bad).is_err());
        }
        remove_at(d.path(), "ab12").unwrap();
        remove_at(d.path(), "ab12").unwrap();
        assert!(!d.path().join("ab12").exists() && d.path().join("cd34/info.json").is_file());
    }

    #[test]
    fn flac_comes_back_the_same() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("a.flac");
        let tone: Vec<f32> = (0..44_100).flat_map(|i| [(i as f32 * 0.05).sin() * 0.5, (i as f32 * 0.031).sin() * 0.3]).collect();
        write_flac(&p, 44_100, &tone).unwrap();
        let a = crate::audio::decode_file(&p).unwrap();
        assert_eq!((a.sample_rate, a.samples.len()), (44_100, tone.len()));
        assert!(a.samples.iter().zip(&tone).all(|(x, y)| (x - y).abs() < 1e-4));
        assert!(std::fs::metadata(&p).unwrap().len() < tone.len() as u64 * 2, "kleiner dan WAV");
    }
}
