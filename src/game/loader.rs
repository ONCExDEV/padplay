//! Een liedje klaarmaken om te spelen: decoderen, analyseren (of uit de cache), omzetten naar de
//! samplefrequentie van de geluidskaart, de indeling laden en (als er een drumkit is) melodie en
//! drums scheiden. Draait op een achtergrondthread.

use crate::analysis::stems::{self, DrumHit, DrumKind};
use crate::analysis::{self, Analysis};
use crate::audio::SongBuffer;
use crate::audio::resample::resample_stereo;
use crate::samples::lay::Heard;
use crate::song::kit::{self, KitSource, Mine};
use crate::song::parts::{self, Part};
use crate::song::{Difficulty, LayoutStyle, SongMap, Track, map};
use crate::util;
use std::path::Path;
use std::sync::Arc;

/// Melodie- en drumdeel van een liedje (stereo, op de samplefrequentie van de geluidskaart).
#[derive(Clone)]
pub struct Stems {
    pub melody: SongBuffer,
    pub drums: SongBuffer,
    pub hits: Vec<DrumHit>,
    /// Golfvorm van de drums (zie `parts::wave`).
    pub wave: Vec<f32>,
    /// Kick, snare, hi-hat en toms los, als het liedje zo gesplitst is.
    pub apart: Option<Arc<Apart>>,
    /// Melodie met de drums die jij niet speelt erbij: (wat jij speelt, geluid).
    pub with_rest: Option<(Vec<Mine>, SongBuffer)>,
}

pub struct Apart {
    /// In de volgorde van `DrumKind`.
    pub kit: [SongBuffer; 4],
    waves: [Vec<f32>; 4],
}

impl Stems {
    /// Klinkt er tussen deze tijden echt iets van deze soort op zijn eigen spoor? Een oude cover wijst soms
    /// naar iets anders. Een hi-hat is veel zachter dan een kick, dus een gevonden klap telt altijd.
    pub fn has_own(&self, kind: DrumKind, from: f64, to: f64) -> bool {
        let Some(a) = &self.apart else { return false };
        let near = &self.hits[self.hits.partition_point(|h| h.time < from - 0.02)..];
        let peak = |w: &[f32]| crate::samples::peak(w, from, to);
        near.iter().take_while(|h| h.time < from + 0.04).any(|h| h.kind == kind) || peak(&a.waves[kind.index()]) > 0.25 * peak(&self.wave)
    }

    pub fn heard(&self, duration: f64) -> Heard<'_> {
        match &self.apart {
            Some(a) => Heard { hits: &self.hits, waves: std::array::from_fn(|k| &a.waves[k][..]), apart: true, duration },
            None => Heard::mixed(&self.hits, &self.wave, duration),
        }
    }

    /// De melodie met alle drums behalve wat jij speelt (een seconde werk).
    pub fn mix_rest(&self, mine: &[Mine], rate: u32) -> SongBuffer {
        // Van een eigen spoor klinkt alleen die ene soort: wat er tegelijk klinkt blijft dus in het liedje.
        let mine: Vec<Mine> = mine.iter().map(|m| Mine { sample: m.sample.filter(|t| !self.has_own(m.kind, *t, t + 0.1)), ..*m }).collect();
        let taken = kit::taken(&mine, &self.hits);
        let rest = match &self.apart {
            Some(a) => stems::without_apart(&self.drums, std::array::from_fn(|k| &a.kit[k][..]), &self.hits, &taken, rate),
            None => stems::without(&self.drums, &self.hits, &taken, rate),
        };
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
        if let (Some(kit), Some(s)) = (&mut self.map.kit, &self.stems)
            && s.apart.is_some()
        {
            let heard = s.heard(self.analysis.duration);
            kit.follow(&heard.voices(), &|k| heard.main_voice(k), &s.hits, &self.analysis);
        }
        let Some(kit) = &self.map.kit else { return };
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
    Stems { melody: SongBuffer::new(sep.melody), drums: SongBuffer::new(sep.drums), hits: sep.hits, wave, apart: None, with_rest: None }
}

fn split_stems(key: &str, buffer: &[f32], rate: u32) -> Option<Stems> {
    let mut info = parts::info(key).filter(|_| parts::exists(key))?;
    let drums = parts::load(key, Part::Drums, rate).ok()?;
    // Melodie = het liedje min de drums: zo mist er niets en klinkt alles samen als het origineel.
    if drums.len().abs_diff(buffer.len()) > rate as usize {
        return None;
    }
    let melody = buffer.iter().enumerate().map(|(i, x)| x - drums.get(i).copied().unwrap_or(0.0)).collect();
    // Zonder de losse drums gaat het ook, alleen minder schoon.
    let kit = if info.apart() { parts::load_many(key, &Part::KIT, rate).ok().and_then(|k| k.try_into().ok()) } else { None };
    let apart = kit.map(|kit| Arc::new(Apart { kit, waves: Part::KIT.map(|p| info.wave(p).to_vec()) }));
    Some(Stems { melody: SongBuffer::new(melody), drums, wave: info.wave(Part::Drums).to_vec(), hits: std::mem::take(&mut info.hits), apart, with_rest: None })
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn on_its_own_track_your_kick_leaves_the_hats_in_the_song() {
        let rate = 44_100u32;
        let secs = 4;
        // Kick en hi-hat klinken steeds tegelijk, elk op zijn eigen spoor.
        let track = |v: f32| -> Vec<f32> {
            let mut x = vec![0.0; rate as usize * 2 * secs];
            (0..secs).for_each(|s| x[(rate as usize * s + 22_050) * 2..][..8000].fill(v));
            x
        };
        let (kick, hat, none) = (track(0.5), track(0.1), vec![0.0; rate as usize * 2 * secs]);
        let hits: Vec<DrumHit> = (0..secs).flat_map(|s| [DrumKind::Kick, DrumKind::HiHat].map(|kind| DrumHit { time: s as f64 + 0.5, kind, strength: 1.0, centroid: 900.0 })).collect();
        let wave = |x: &[f32]| x.chunks(rate as usize * 2 / 50).map(|c| c.iter().fold(0.0f32, |a, v| a.max(v.abs()))).collect::<Vec<_>>();
        let drums: Vec<f32> = kick.iter().zip(&hat).map(|(a, b)| a + b).collect();
        let mut st = Stems {
            melody: SongBuffer::new(none.clone()),
            wave: wave(&drums),
            drums: SongBuffer::new(drums),
            hits,
            apart: Some(Arc::new(Apart { waves: [wave(&kick), wave(&none), wave(&hat), wave(&none)], kit: [kick, none.clone(), hat, none].map(SongBuffer::new) })),
            with_rest: None,
        };
        let mine = [Mine { kind: DrumKind::Kick, tone: None, span: None, sample: Some(0.497) }];
        let at = |x: &SongBuffer| x[(22_050 + 1500) * 2];
        assert!((at(&st.mix_rest(&mine, rate)) - 0.1).abs() < 1e-3, "alleen de kick gaat eruit");
        assert!(st.has_own(DrumKind::HiHat, 0.497, 0.6), "ook een zachte hi-hat komt van zijn eigen spoor");
        assert!(!st.has_own(DrumKind::Snare, 0.497, 0.6));
        // Zonder losse sporen zit de hi-hat al in jouw klank, en gaat hij mee uit het liedje.
        st.apart = None;
        assert!(at(&st.mix_rest(&mine, rate)).abs() < 0.02);
    }
}
