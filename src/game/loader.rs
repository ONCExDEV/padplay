//! Een liedje klaarmaken om te spelen: decoderen, analyseren (of uit de cache), omzetten naar de
//! samplefrequentie van de geluidskaart, de indeling laden en (als er een drumkit is) melodie en
//! drums scheiden. Draait op een achtergrondthread.

use crate::analysis::stems::{self, DrumHit};
use crate::analysis::{self, Analysis};
use crate::audio::SongBuffer;
use crate::audio::resample::resample_stereo;
use crate::song::kit::{self, KitSource, Mine};
use crate::song::parts::{self, Part};
use crate::song::{Difficulty, LayoutStyle, SongMap, Track, map};
use crate::util;
use std::path::Path;

/// Melodie- en drumdeel van een liedje (stereo, op de samplefrequentie van de geluidskaart).
#[derive(Clone)]
pub struct Stems {
    pub melody: SongBuffer,
    pub drums: SongBuffer,
    pub hits: Vec<DrumHit>,
    /// Golfvorm van de drums (zie `parts::wave`).
    pub wave: Vec<f32>,
    /// Melodie met de drums die jij niet speelt erbij: (wat jij speelt, geluid).
    pub with_rest: Option<(Vec<Mine>, SongBuffer)>,
}

impl Stems {
    /// De melodie met alle drums behalve wat jij speelt (een seconde werk).
    pub fn mix_rest(&self, mine: &[Mine], rate: u32) -> SongBuffer {
        let rest = stems::without(&self.drums, &self.hits, &kit::taken(mine, &self.hits), rate);
        SongBuffer::new(self.melody.iter().enumerate().map(|(i, x)| x + rest.get(i).copied().unwrap_or(0.0)).collect())
    }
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

impl LoadedSong {
    /// Wat er onder jouw drums klinkt (None = gewoon het liedje): de melodie, met de drums die jij
    /// niet speelt erbij als de cover dat wil.
    pub fn backing(&self) -> Option<&SongBuffer> {
        let (stems, kit) = (self.stems.as_ref()?, self.map.kit.as_ref().filter(|k| k.melody_only)?);
        match (kit.keeps_rest(), &stems.with_rest) {
            (Some(mine), Some((done, b))) if mine == *done => Some(b),
            _ => Some(&stems.melody),
        }
    }

    /// Alles klaarzetten wat de drums van deze cover nodig hebben.
    fn prepare_drums(&mut self) {
        let Some(kit) = &self.map.kit else { return };
        if self.stems.is_none() && kit.needs_stems() {
            self.stems = Some(compute_stems(&self.key, &self.buffer, self.rate));
        }
        if let (Some(mine), Some(s)) = (kit.keeps_rest(), &mut self.stems) {
            s.with_rest = Some((mine.clone(), s.mix_rest(&mine, self.rate)));
        }
        self.samples = load_kit_samples(&self.map, self.rate);
    }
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
    let mut s = LoadedSong { track, key, analysis, map, buffer: SongBuffer::new(samples), rate, stems: None, samples: Vec::new() };
    // Scheiden (traag) alleen als de melodie zonder drums moet of een pad uit het drumdeel speelt.
    s.prepare_drums();
    Ok(s)
}

/// Een liedje met een bepaalde cover erop, ook als er nu een andere aan staat.
pub fn load_cover(track: &Track, rate: u32, difficulty: Difficulty, style: LayoutStyle, version: usize) -> anyhow::Result<LoadedSong> {
    let mut s = load_song(track, rate, difficulty, style)?;
    let versions = crate::song::Versions::load(&s.key);
    let mut map = versions.list.get(version).map(|v| v.map.clone()).ok_or_else(|| anyhow::anyhow!("deze cover bestaat niet meer"))?;
    let _ = map.sanitize();
    s.map = map;
    s.samples.clear();
    s.prepare_drums();
    Ok(s)
}

/// Melodie en drums apart. Is het liedje met AI gesplitst, dan komen die sporen van schijf; anders
/// worden ze hier ter plekke gescheiden (een paar seconden werk, minder schoon).
pub fn compute_stems(key: &str, buffer: &[f32], rate: u32) -> Stems {
    if let Some(s) = split_stems(key, buffer, rate) {
        return s;
    }
    let sep = stems::separate(buffer, rate);
    let wave = parts::wave(&sep.drums, rate);
    Stems { melody: SongBuffer::new(sep.melody), drums: SongBuffer::new(sep.drums), hits: sep.hits, wave, with_rest: None }
}

fn split_stems(key: &str, buffer: &[f32], rate: u32) -> Option<Stems> {
    let mut info = parts::info(key).filter(|_| parts::exists(key))?;
    let drums = parts::load(key, Part::Drums, rate).ok()?;
    // Melodie = het liedje min de drums: zo mist er niets en klinkt alles samen als het origineel.
    if drums.len().abs_diff(buffer.len()) > rate as usize {
        return None;
    }
    let melody = buffer.iter().enumerate().map(|(i, x)| x - drums.get(i).copied().unwrap_or(0.0)).collect();
    Some(Stems { melody: SongBuffer::new(melody), drums, hits: info.hits, wave: if info.waves.is_empty() { Vec::new() } else { info.waves.swap_remove(0) }, with_rest: None })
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
