//! Een liedje klaarmaken om te spelen: decoderen, analyseren (of uit de cache), omzetten naar de
//! samplefrequentie van de geluidskaart en de indeling laden. Draait op een achtergrondthread.

use crate::analysis::{self, Analysis};
use crate::audio::SongBuffer;
use crate::audio::resample::resample_stereo;
use crate::song::{Difficulty, SongMap, Track, map};
use crate::util;

#[derive(Clone)]
pub struct LoadedSong {
    pub track: Track,
    pub key: String,
    pub analysis: Analysis,
    pub map: SongMap,
    /// Stereo, interleaved, op `rate`.
    pub buffer: SongBuffer,
    pub rate: u32,
}

pub fn load_song(track: &Track, rate: u32, difficulty: Difficulty) -> anyhow::Result<LoadedSong> {
    let (audio, analysis) = analysis::analyze_file(&track.path)?;
    let samples = if audio.sample_rate == rate { audio.samples } else { resample_stereo(&audio.samples, audio.sample_rate, rate) };
    let key = util::file_key(&track.path);
    let map = map::load_or_generate(&key, &analysis, difficulty);
    let mut track = track.clone();
    track.bpm = Some(analysis.bpm as f32);
    // De echte lengte (tags zitten er bij VBR-mp3's soms flink naast).
    track.duration = analysis.duration;
    Ok(LoadedSong { track, key, analysis, map, buffer: SongBuffer::new(samples), rate })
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
