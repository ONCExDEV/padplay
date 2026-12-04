//! Een liedje klaarmaken om te spelen: decoderen, analyseren (of uit de cache), omzetten naar de
//! samplefrequentie van de geluidskaart, de indeling laden en (als er een drumkit is) melodie en
//! drums scheiden. Draait op een achtergrondthread.

use crate::analysis::stems::{self, DrumHit};
use crate::analysis::{self, Analysis};
use crate::audio::SongBuffer;
use crate::audio::resample::resample_stereo;
use crate::song::kit::KitSource;
use crate::song::{Difficulty, LayoutStyle, SongMap, Track, map};
use crate::util;
use std::path::Path;

/// Melodie- en drumdeel van een liedje (stereo, op de samplefrequentie van de geluidskaart).
#[derive(Clone)]
pub struct Stems {
    pub melody: SongBuffer,
    pub drums: SongBuffer,
    pub hits: Vec<DrumHit>,
}

#[derive(Clone)]
pub struct LoadedSong {
    pub track: Track,
    pub key: String,
    pub analysis: Analysis,
    pub map: SongMap,
    /// Stereo, interleaved, op `rate`.
    pub buffer: SongBuffer,
    pub rate: u32,
    /// Alleen als er een drumkit is (of de gebruiker er een maakt).
    pub stems: Option<Stems>,
    /// Eigen samples per kitpad (zelfde volgorde als `map.kit.pads`).
    pub samples: Vec<Option<SongBuffer>>,
}

pub fn load_song(track: &Track, rate: u32, difficulty: Difficulty, style: LayoutStyle) -> anyhow::Result<LoadedSong> {
    let (audio, analysis) = analysis::analyze_file(&track.path)?;
    let samples = if audio.sample_rate == rate { audio.samples } else { resample_stereo(&audio.samples, audio.sample_rate, rate) };
    let key = util::file_key(&track.path);
    let mut map = map::load_or_generate(&key, &analysis, difficulty, style);
    // De laatst gespeelde versie van dit liedje gaat weer aan.
    let versions = crate::song::Versions::load(&key);
    if let Some(v) = versions.active.and_then(|i| versions.list.get(i)) {
        let mut m = v.map.clone();
        let _ = m.sanitize();
        if !m.slices.is_empty() {
            map = m;
        }
    }
    let mut track = track.clone();
    track.bpm = Some(analysis.bpm as f32);
    // De echte lengte (tags zitten er bij VBR-mp3's soms flink naast).
    track.duration = analysis.duration;
    // Scheiden (traag) alleen als de melodie zonder drums moet of een pad uit het drumdeel speelt.
    let stems = map.kit.as_ref().is_some_and(|k| k.needs_stems()).then(|| compute_stems(&samples, rate));
    let kit_samples = load_kit_samples(&map, rate);
    Ok(LoadedSong { track, key, analysis, map, buffer: SongBuffer::new(samples), rate, stems, samples: kit_samples })
}

/// Melodie en drums scheiden (een paar seconden werk).
pub fn compute_stems(buffer: &[f32], rate: u32) -> Stems {
    let sep = stems::separate(buffer, rate);
    Stems { melody: SongBuffer::new(sep.melody), drums: SongBuffer::new(sep.drums), hits: sep.hits }
}

/// Een eigen geluid inlezen (max. 12 s) op de samplefrequentie van de geluidskaart.
pub fn load_sample(path: &Path, rate: u32) -> Option<SongBuffer> {
    let a = crate::audio::decode_file(path).ok()?;
    let mut s = if a.sample_rate == rate { a.samples } else { resample_stereo(&a.samples, a.sample_rate, rate) };
    s.truncate(rate as usize * 2 * 12);
    Some(SongBuffer::new(s))
}

pub fn load_kit_samples(map: &SongMap, rate: u32) -> Vec<Option<SongBuffer>> {
    let Some(kit) = &map.kit else { return Vec::new() };
    kit.pads
        .iter()
        .map(|p| match &p.source {
            KitSource::File { path } => load_sample(path, rate),
            KitSource::Synth { sound, tune, decay } => Some(SongBuffer::new(sound.render(rate, *tune, *decay))),
            KitSource::Stem { .. } => None,
        })
        .collect()
}

/// Alleen analyseren (voor "alles analyseren" in de bibliotheek). Geeft tempo en echte lengte terug.
pub fn analyze_only(track: &Track) -> anyhow::Result<(f32, f64)> {
    let key = util::file_key(&track.path);
    if let Some(a) = analysis::load_cached(&key) {
        return Ok((a.bpm as f32, a.duration));
    }
    let (_, a) = analysis::analyze_file(&track.path)?;
    Ok((a.bpm as f32, a.duration))
}
