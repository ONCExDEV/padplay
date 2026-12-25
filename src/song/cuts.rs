//! Drumklanken die je bij Samples zelf bijknipte en bewaarde voor de Studio. Ze horen bij het liedje:
//! elke cover waarin die drum uit het liedje ligt, speelt hem zoals jij hem knipte.

use super::kit::{KitPad, KitSource};
use crate::analysis::stems::DrumKind;
use crate::audio::decode::write_wav;
use crate::audio::{AudioData, SongBuffer};
use crate::samples::SamplePad;
use crate::samples::lay::Voice;
use crate::util;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Cut {
    pub kind: DrumKind,
    /// Welke klank van het liedje dit is ("Kick 1"), en hoe helder die is.
    pub name: String,
    #[serde(default)]
    pub tone: Option<f32>,
    /// Hoeveel seconden na de klap het geluid begint; negatief = ervoor, dan valt de klap zelf op de tel.
    #[serde(default)]
    pub lead: f64,
    /// Nummer van het geluidsbestand.
    pub id: u32,
    /// De pad zoals hij bij Samples was.
    pub made: SamplePad,
}

impl Cut {
    pub fn new(p: &SamplePad, kind: DrumKind, voice: Option<&Voice>) -> Self {
        let hit = p.moments().iter().copied().min_by(|a, b| (a - p.start).abs().total_cmp(&(b - p.start).abs())).unwrap_or(p.start);
        // Is het begin van de klap eraf, dan klinkt wat er over is gewoon op de tel.
        let lead = if p.reverse { 0.0 } else { (p.start - hit).clamp(-1.0, 0.0) };
        Self { kind, name: voice.map_or_else(|| p.name.clone(), |v| v.name.clone()), tone: voice.map(|v| v.tone), lead, id: 0, made: p.clone() }
    }

    /// Klinkt deze pad precies zoals hij bewaard is?
    pub fn same(&self, p: &SamplePad) -> bool {
        let q = &self.made;
        (q.start, q.end, q.gain, q.pitch, q.reverse) == (p.start, p.end, p.gain, p.pitch, p.reverse) && q.source.id() == p.source.id()
    }

    /// Gaat dit over dezelfde klank van het liedje als deze pad?
    pub fn is_for(&self, p: &SamplePad) -> bool {
        p.loose_drum() == Some(self.kind) && p.moments().iter().any(|t| self.made.moments().iter().any(|m| (m - t).abs() < 1e-6))
    }

    /// Eén klank voor de hele soort ("Kick"): die geldt voor elke kick zonder eigen klank.
    fn for_all(&self) -> bool {
        self.name == self.kind.name()
    }

    /// Hoort dit bij deze klank? Eén gewone "Kick" die alles speelt neemt de eerste.
    fn matches(&self, kind: DrumKind, name: &str, tone: Option<f32>) -> bool {
        let close = self.tone.zip(tone).is_some_and(|(a, b)| (a - b).abs() < 1e-3);
        self.kind == kind && (close || self.name == name || self.for_all() || name == kind.name() && self.name.ends_with(" 1"))
    }
}

fn find<'a>(cuts: &'a [Cut], kind: DrumKind, name: &str, tone: Option<f32>) -> Option<&'a Cut> {
    // De naam gaat voor: twee klanken kunnen bijna even helder zijn.
    let fits = |c: &&Cut| c.matches(kind, name, tone);
    cuts.iter().find(|c| c.kind == kind && c.name == name).or_else(|| cuts.iter().filter(fits).min_by_key(|c| c.for_all()))
}

/// De bewaarde klank van deze drumpad; alleen als hij uit het liedje komt.
pub fn for_pad<'a>(cuts: &'a [Cut], p: &KitPad) -> Option<&'a Cut> {
    find(cuts, p.kind, &p.name, p.tone).filter(|_| matches!(p.source, KitSource::Stem { .. }))
}

pub fn for_voice<'a>(cuts: &'a [Cut], v: &Voice) -> Option<&'a Cut> {
    find(cuts, v.kind, &v.name, Some(v.tone))
}

/// Wat er bewaard is van deze pad bij Samples: het liefst precies hij, en anders wat er het dichtst bij ligt.
pub fn for_sample<'a>(cuts: &'a [Cut], p: &SamplePad) -> Option<&'a Cut> {
    cuts.iter().filter(|c| c.is_for(p)).min_by_key(|c| (!c.same(p), c.made.moments().len().abs_diff(p.moments().len())))
}

fn dir() -> PathBuf {
    util::data_dir().join("cuts")
}

fn list(dir: &Path, key: &str) -> PathBuf {
    dir.join(format!("{key}.json"))
}

fn wav(dir: &Path, key: &str, id: u32) -> PathBuf {
    dir.join(format!("{key}-{id}.wav"))
}

pub fn load(key: &str) -> Vec<Cut> {
    load_in(&dir(), key)
}

fn load_in(dir: &Path, key: &str) -> Vec<Cut> {
    let mut v: Vec<Cut> = util::load_kept(&list(dir, key), "Studio").unwrap_or_default();
    v.retain(|c| c.lead.is_finite() && c.made.gain.is_finite());
    v
}

/// Het geluid van een bewaarde klank.
pub fn sound(key: &str, c: &Cut, rate: u32) -> Option<SongBuffer> {
    crate::game::loader::load_sample(&wav(&dir(), key, c.id), rate)
}

/// Bewaren; wat er voor dezelfde klank stond wordt vervangen.
pub fn save(key: &str, c: Cut, sound: &[f32], rate: u32) -> anyhow::Result<()> {
    save_in(&dir(), key, c, sound, rate)
}

fn save_in(dir: &Path, key: &str, mut c: Cut, sound: &[f32], rate: u32) -> anyhow::Result<()> {
    let mut all = load_in(dir, key);
    c.id = all.iter().map(|x| x.id).max().unwrap_or(0) + 1;
    let path = wav(dir, key, c.id);
    if !util::may_write(&path) {
        anyhow::bail!(t!("dit hoort niet bij de map van de AI", "this is not part of the AI's folder"));
    }
    std::fs::create_dir_all(dir)?;
    // Eerst het geluid, dan pas de lijst: valt de stroom uit, dan is de vorige er nog.
    write_wav(&path, &AudioData { sample_rate: rate, samples: sound.to_vec() })?;
    let (old, mut keep): (Vec<Cut>, Vec<Cut>) = all.drain(..).partition(|x| x.kind == c.kind && (x.name == c.name || c.for_all()));
    keep.push(c);
    util::save_json(&list(dir, key), &keep)?;
    old.iter().for_each(|x| drop(std::fs::remove_file(wav(dir, key, x.id))));
    Ok(())
}

/// Weer zoals in het liedje.
pub fn remove(key: &str, id: u32) -> anyhow::Result<()> {
    remove_in(&dir(), key, id)
}

fn remove_in(dir: &Path, key: &str, id: u32) -> anyhow::Result<()> {
    let mut all = load_in(dir, key);
    all.retain(|c| c.id != id);
    util::save_json(&list(dir, key), &all)?;
    let _ = std::fs::remove_file(wav(dir, key, id));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mix::Source;
    use crate::samples::Cat;

    fn pad(name: &str, times: Vec<f64>, start: f64, end: f64) -> SamplePad {
        SamplePad { name: name.into(), start, end, times, cat: Some(Cat::Kick), source: Source::song("k", Path::new("a.mp3"), &[]), ..SamplePad::blank() }
    }

    #[test]
    fn a_saved_cut_replaces_the_old_one_and_can_go_again() {
        let dir = tempfile::tempdir().unwrap();
        let d = dir.path();
        let one = pad("Kick 1", vec![1.0, 2.0], 1.02, 1.1);
        save_in(d, "k", Cut::new(&one, DrumKind::Kick, None), &[0.5; 200], 1000).unwrap();
        save_in(d, "k", Cut::new(&pad("Kick 2", vec![5.0], 5.0, 5.1), DrumKind::Kick, None), &[0.1; 200], 1000).unwrap();
        let short = SamplePad { end: 1.05, ..one.clone() };
        save_in(d, "k", Cut::new(&short, DrumKind::Kick, None), &[0.25; 100], 1000).unwrap();
        let all = load_in(d, "k");
        assert_eq!(all.iter().map(|c| (c.name.as_str(), c.id)).collect::<Vec<_>>(), [("Kick 2", 2), ("Kick 1", 3)]);
        assert!(all[1].same(&short) && !all[1].same(&one) && all[1].is_for(&one));
        assert!(!wav(d, "k", 1).exists() && wav(d, "k", 2).exists());
        let b = crate::game::loader::load_sample(&wav(d, "k", 3), 1000).unwrap();
        assert_eq!(b.len(), 100);
        assert!(b.iter().all(|v| (v - 0.25).abs() < 1e-3));
        remove_in(d, "k", 3).unwrap();
        assert_eq!(load_in(d, "k").len(), 1);
        assert!(!wav(d, "k", 3).exists());
    }

    #[test]
    fn a_cut_belongs_to_its_own_drum_only() {
        let cuts = [Cut { tone: Some(5.0), ..Cut::new(&pad("Kick 1", vec![1.0], 1.0, 1.1), DrumKind::Kick, None) }];
        let stem = KitSource::Stem { start: 0.0, end: 1.0 };
        let kit = |name: &str, kind, tone, source: &KitSource| KitPad { name: name.into(), kind, tone, source: source.clone(), ..KitPad::default() };
        let has = |p: KitPad| for_pad(&cuts, &p).is_some();
        assert!(has(kit("Kick 1", DrumKind::Kick, None, &stem)));
        assert!(has(kit("Boem", DrumKind::Kick, Some(5.0), &stem)), "een eigen naam mag");
        assert!(has(kit(DrumKind::Kick.name(), DrumKind::Kick, Some(6.0), &stem)), "één kick voor alles");
        assert!(!has(kit("Kick 2", DrumKind::Kick, Some(6.0), &stem)));
        assert!(!has(kit("Kick 1", DrumKind::Snare, Some(5.0), &stem)));
        assert!(!has(kit("Kick 1", DrumKind::Kick, Some(5.0), &KitSource::synth(super::super::kit::main_sound(DrumKind::Kick)))));
    }

    #[test]
    fn one_kick_goes_for_every_kick() {
        let cut = |name: &str| Cut::new(&pad(name, vec![1.0], 1.0, 1.1), DrumKind::Kick, None);
        let kit = |name: &str, kind| KitPad { name: name.into(), kind, source: KitSource::Stem { start: 0.0, end: 1.0 }, ..KitPad::default() };
        let cuts = [cut(DrumKind::Kick.name()), cut("Kick 2")];
        let name = |p: KitPad| for_pad(&cuts, &p).map(|c| c.name.clone());
        assert_eq!(name(kit("Kick 4", DrumKind::Kick)).as_deref(), Some(DrumKind::Kick.name()));
        assert_eq!(name(kit("Kick 2", DrumKind::Kick)).as_deref(), Some("Kick 2"));
        assert_eq!(name(kit("Snare 1", DrumKind::Snare)), None);
    }

    #[test]
    fn the_hit_itself_falls_on_the_beat() {
        let lead = |start: f64| Cut::new(&pad("Kick 1", vec![1.0, 2.0], start, start + 0.2), DrumKind::Kick, None).lead;
        assert!((lead(0.9) + 0.1).abs() < 1e-9, "eerder begonnen: de klap blijft op de tel");
        assert_eq!(lead(1.05), 0.0, "later begonnen: meteen geluid op de tel");
    }
}
