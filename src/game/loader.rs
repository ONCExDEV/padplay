//! Een liedje klaarmaken om te spelen: decoderen, analyseren (of uit de cache), omzetten naar de
//! samplefrequentie van de geluidskaart, de indeling laden en (als er een drumkit is) melodie en
//! drums scheiden. Draait op een achtergrondthread.

use crate::analysis::pieces::{self, Gone, Pieces, nearest};
use crate::analysis::stems::{self, DrumHit, DrumKind};
use crate::analysis::{self, Analysis};
use crate::audio::SongBuffer;
use crate::audio::resample::resample_stereo;
use crate::samples::lay::Heard;
use crate::song::cuts::{self, Cut};
use crate::song::kit::{KitSource, SNAP};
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
    /// Elke gevonden klap als eigen stukje geluid.
    pub pieces: Pieces,
    /// Het liedje zonder wat jij speelt: (wat eruit is, geluid).
    pub with_rest: Option<(Gone, SongBuffer)>,
}

/// Wat een drumpad op een moment in het liedje speelt.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Real {
    /// Deze klap van het liedje zelf (index in `Stems::hits`).
    Piece(usize),
    /// Het liedje speelt hem al.
    InSong,
    /// Geen klap in de buurt: de eigen klank van de pad.
    Own,
}

/// Speelt het liedje een klap zelf en druk je er zo dicht bij (s), dan is het dezelfde.
const SAME: f64 = 0.06;

pub struct Apart {
    /// In de volgorde van `DrumKind`.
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

    /// Het liedje zonder de klappen die jij speelt.
    pub fn mix_rest(&self, gone: &Gone) -> SongBuffer {
        let song: Vec<f32> = self.melody.iter().zip(self.drums.iter().chain(std::iter::repeat(&0.0))).map(|(m, d)| m + d).collect();
        SongBuffer::new(self.pieces.without(&song, &self.hits, gone))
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
    /// Klanken van dit liedje die je bij Samples bijknipte; hun geluid staat in `samples`.
    pub cuts: Vec<Cut>,
}

impl LoadedSong {
    /// Wat er onder jouw drums klinkt (None = gewoon het liedje): het liedje zonder de klappen die jij
    /// speelt, of als de cover dat wil helemaal zonder drums.
    pub fn backing(&self) -> Option<&SongBuffer> {
        let (stems, kit) = (self.stems.as_ref()?, self.map.kit.as_ref().filter(|k| k.melody_only)?);
        // Verandert er net iets aan je drums, dan klinkt tot het nieuwe klaar is nog wat er was.
        Some(stems.with_rest.as_ref().filter(|_| kit.rest).map_or(&stems.melody, |r| &r.1))
    }

    /// De bijgeknipte klank waarmee drumpad `k` speelt.
    pub fn cut(&self, k: usize) -> Option<&Cut> {
        cuts::for_pad(&self.cuts, self.map.kit.as_ref()?.pads.get(k)?).filter(|_| self.samples.get(k).is_some_and(Option::is_some))
    }

    /// De eigen geluiden van de drumpads klaarzetten.
    pub fn load_sounds(&mut self) {
        self.cuts = cuts::load(&self.key);
        self.samples = load_kit_samples(&self.map, &self.cuts, &self.key, self.rate);
    }

    /// Wat drumpad `k` rond songtijd `t` hoort te spelen.
    pub fn real_hit(&self, k: usize, t: f64) -> Real {
        let Some((kit, stems)) = self.map.kit.as_ref().filter(|k| k.melody_only).zip(self.stems.as_ref()) else { return Real::Own };
        // Een eigen geluid blijft altijd dat geluid.
        let Some(p) = kit.pads.get(k).filter(|p| !p.source.own_buffer()) else { return Real::Own };
        let gone = stems.with_rest.as_ref().filter(|_| kit.rest).map(|r| &r.0);
        // Is de hele kick uit het liedje, dan klinkt je pad altijd hetzelfde.
        if kit.whole && gone.is_none_or(|g| g.all_of(p.kind, t)) {
            return Real::Own;
        }
        let taken = |i: usize| gone.is_none_or(|g| g.hits.binary_search(&i).is_ok());
        if let Some(i) = nearest(&stems.hits, p.kind, t, SNAP, taken) {
            return Real::Piece(i);
        }
        if nearest(&stems.hits, p.kind, t, SAME, |i| !taken(i)).is_some() { Real::InSong } else { Real::Own }
    }

    /// Alles klaarzetten wat de drums van deze cover nodig hebben.
    pub(super) fn prepare_drums(&mut self) {
        self.cuts = cuts::load(&self.key);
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
        if let Some(s) = &mut self.stems {
            s.with_rest = kit.out(&s.hits).map(|gone| (gone.clone(), s.mix_rest(&gone)));
        }
        self.load_sounds();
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
    let mut s = LoadedSong { track, key, analysis, map, buffer: SongBuffer::new(samples), rate, stems: None, samples: Vec::new(), cuts: Vec::new() };
    // Scheiden (traag) alleen als de melodie zonder drums moet of een pad uit het drumdeel speelt.
    s.prepare_drums();
    Ok(s)
}

/// Een liedje met een bepaalde cover erop, ook als er nu een andere aan staat.
pub fn load_cover(track: &Track, rate: u32, difficulty: Difficulty, style: LayoutStyle, version: usize) -> anyhow::Result<LoadedSong> {
    let mut s = load_song(track, rate, difficulty, style)?;
    let versions = crate::song::Versions::load(&s.key);
    let mut map = versions.list.get(version).map(|v| v.map.clone()).ok_or_else(|| anyhow::anyhow!(t!("deze cover bestaat niet meer", "this cover no longer exists")))?;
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
    let pieces = Pieces::new(pieces::by_band(&sep.drums, &sep.hits, rate).map(SongBuffer::new), &sep.hits, rate);
    Stems { melody: SongBuffer::new(sep.melody), drums: SongBuffer::new(sep.drums), hits: sep.hits, wave, apart: None, pieces, with_rest: None }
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
    let kit: Option<[SongBuffer; 4]> = if info.apart() { parts::load_many(key, &Part::KIT, rate).ok().and_then(|k| k.try_into().ok()) } else { None };
    let split = kit.is_some();
    let own = kit.unwrap_or_else(|| pieces::by_band(&drums, &info.hits, rate).map(SongBuffer::new));
    let pieces = Pieces::new(own, &info.hits, rate);
    let apart = split.then(|| Arc::new(Apart { waves: Part::KIT.map(|p| info.wave(p).to_vec()) }));
    Some(Stems { melody: SongBuffer::new(melody), drums, wave: info.wave(Part::Drums).to_vec(), hits: std::mem::take(&mut info.hits), apart, pieces, with_rest: None })
}

/// Een eigen geluid inlezen (max. 12 s) op de samplefrequentie van de geluidskaart.
pub fn load_sample(path: &Path, rate: u32) -> Option<SongBuffer> {
    let a = crate::audio::decode_file(path).ok()?;
    let mut s = if a.sample_rate == rate { a.samples } else { resample_stereo(&a.samples, a.sample_rate, rate) };
    s.truncate(rate as usize * 2 * 12);
    Some(SongBuffer::new(s))
}

fn load_kit_samples(map: &SongMap, cuts: &[Cut], key: &str, rate: u32) -> Vec<Option<SongBuffer>> {
    let Some(kit) = &map.kit else { return Vec::new() };
    kit.pads
        .iter()
        .map(|p| match &p.source {
            KitSource::File { path } => load_sample(path, rate),
            KitSource::Synth { sound, tune, decay } => Some(SongBuffer::new(sound.render(rate, *tune, *decay))),
            KitSource::Stem { .. } => cuts::for_pad(cuts, p).and_then(|c| cuts::sound(key, c, rate)),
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
        let kit = [kick, none.clone(), hat, none.clone()].map(SongBuffer::new);
        let waves = [&kit[0], &kit[1], &kit[2], &kit[3]].map(|k| wave(k));
        let mut st = Stems {
            melody: SongBuffer::new(none),
            wave: wave(&drums),
            pieces: Pieces::new(kit, &hits, rate),
            drums: SongBuffer::new(drums),
            apart: Some(Arc::new(Apart { waves })),
            hits,
            with_rest: None,
        };
        let kicks: Vec<usize> = (0..st.hits.len()).filter(|i| st.hits[*i].kind == DrumKind::Kick).collect();
        let at = |x: &SongBuffer| x[(22_050 + 1500) * 2];
        assert!((at(&st.mix_rest(&Gone { hits: kicks.clone(), ..Gone::default() })) - 0.1).abs() < 1e-3, "alleen de kick gaat eruit");
        assert_eq!(st.mix_rest(&Gone::default()), st.drums, "niets gespeeld: gewoon het liedje");
        assert!(st.has_own(DrumKind::HiHat, 0.497, 0.6), "ook een zachte hi-hat komt van zijn eigen spoor");
        assert!(!st.has_own(DrumKind::Snare, 0.497, 0.6));
        st.apart = None;
        assert!(!st.has_own(DrumKind::HiHat, 0.497, 0.6));
    }
}
