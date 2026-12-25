//! Muziekanalyse: tempo, tellen, maten, delen en energie. Volledig automatisch, één keer per liedje.
// Signaalbewerking leest het duidelijkst met indexlussen over banden en frames.
#![allow(clippy::needless_range_loop)]

pub mod dsp;
pub mod key;
pub mod pieces;
pub mod sections;
pub mod split;
pub mod stems;
pub mod tempo;

use crate::audio::AudioData;
use crate::util;
use serde::{Deserialize, Serialize};
use std::path::Path;

/// Verhoog dit als de analyse verandert, zodat oude cache-bestanden opnieuw berekend worden.
pub const ANALYSIS_VERSION: u32 = 3;
/// Resolutie van de energiecurve (waarden per seconde).
pub const ENV_RATE: f32 = 50.0;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Section {
    pub start_bar: usize,
    pub end_bar: usize,
    /// Zelfde label = zelfde soort deel (bv. elk refrein).
    pub label: usize,
    /// 0..1, relatief binnen het liedje.
    pub energy: f32,
    pub name: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Analysis {
    pub version: u32,
    pub duration: f64,
    pub bpm: f64,
    /// Tijdstip (s) van elke tel, van begin tot eind.
    pub beats: Vec<f64>,
    /// Index in `beats` waar maten beginnen (elke 4 tellen vanaf hier).
    pub downbeat_phase: usize,
    /// Begintijd (s) van elke maat. Eerste maat begint altijd op 0.
    pub bars: Vec<f64>,
    pub sections: Vec<Section>,
    /// Hoe hard elke tel klinkt (0..1), voor lichteffecten.
    pub beat_strength: Vec<f32>,
    /// Luidheid door de tijd (0..1), `ENV_RATE` waarden per seconde.
    pub energy: Vec<f32>,
    /// Duidelijke aanslagen (tijd, sterkte 0..1), voor moeilijke ritme-niveaus.
    pub onsets: Vec<(f64, f32)>,
    /// Korte overzichtsgolf voor de interface (0..1, 100 waarden per seconde).
    pub waveform: Vec<f32>,
}

impl Analysis {
    pub fn bar_end(&self, bar: usize) -> f64 {
        self.bars.get(bar + 1).copied().unwrap_or(self.duration)
    }

    pub fn section_at_bar(&self, bar: usize) -> Option<usize> {
        self.sections.iter().position(|s| bar >= s.start_bar && bar < s.end_bar)
    }

    pub fn bar_at(&self, t: f64) -> usize {
        match self.bars.binary_search_by(|b| b.total_cmp(&t)) {
            Ok(i) => i,
            Err(i) => i.saturating_sub(1),
        }
    }

    /// Dichtstbijzijnde tel of duidelijke aanslag binnen `tol` seconden van `t`, anders `t` zelf.
    /// Een tel wint bij gelijke afstand: zo vallen ingespeelde knipmomenten op de muziek en niet
    /// op het moment dat je vinger de pad raakte.
    pub fn snap_point(&self, t: f64, tol: f64) -> f64 {
        let nearest = |list: &mut dyn Iterator<Item = f64>| list.map(|x| (x, (x - t).abs())).filter(|(_, d)| *d <= tol).min_by(|a, b| a.1.total_cmp(&b.1));
        let i = self.beats.partition_point(|b| *b < t - tol);
        let beat = nearest(&mut self.beats[i..].iter().copied().take_while(|b| *b <= t + tol));
        let j = self.onsets.partition_point(|o| o.0 < t - tol);
        let onset = nearest(&mut self.onsets[j..].iter().map(|o| o.0).take_while(|o| *o <= t + tol));
        match (beat, onset) {
            (Some(b), Some(o)) => {
                if b.1 <= o.1 + 0.01 {
                    b.0
                } else {
                    o.0
                }
            }
            (Some(b), None) => b.0,
            (None, Some(o)) => o.0,
            (None, None) => t,
        }
    }

    pub fn beat_at(&self, t: f64) -> usize {
        match self.beats.binary_search_by(|b| b.total_cmp(&t)) {
            Ok(i) => i,
            Err(i) => i.saturating_sub(1),
        }
    }

    pub fn energy_at(&self, t: f64) -> f32 {
        let i = (t * ENV_RATE as f64) as usize;
        self.energy.get(i).copied().unwrap_or(0.0)
    }

    pub fn beat_period(&self) -> f64 {
        60.0 / self.bpm.max(1.0)
    }

    pub fn label_count(&self) -> usize {
        self.sections.iter().map(|s| s.label + 1).max().unwrap_or(1)
    }
}

pub fn analyze(audio: &AudioData) -> Analysis {
    let duration = audio.duration();
    let mono = audio.mono();
    let (ds, rate) = dsp::downsample(&mono, audio.sample_rate);
    let f = dsp::compute(&ds, rate);

    let bpm_est = tempo::estimate_bpm(&f);
    let raw_beats: Vec<f64> = tempo::track_beats(&f, bpm_est).into_iter().map(|t| f.frame_time(t)).collect();
    let (beats, bpm) = tempo::regularize(&raw_beats, duration);
    let phase = tempo::downbeat_phase(&f, &beats);

    let bars = build_bars(&beats, phase, bpm);

    let (feats, bar_energy) = sections::bar_features(&f, &bars, duration);
    let ssm = sections::similarity_matrix(&feats);
    let raw = sections::segment(&ssm, &bar_energy);
    let sections = name_sections(&raw, &bar_energy);

    // Energiecurve.
    let env_len = (duration * ENV_RATE as f64).ceil() as usize;
    let max_rms = f.rms.iter().cloned().fold(1e-6f32, f32::max);
    let energy: Vec<f32> = (0..env_len)
        .map(|i| {
            let t = i as f64 / ENV_RATE as f64;
            let fr = f.time_frame(t).min(f.n_frames.saturating_sub(1));
            (f.rms[fr] / max_rms).clamp(0.0, 1.0)
        })
        .collect();

    // Sterkte per tel.
    let mut beat_strength: Vec<f32> = beats
        .iter()
        .map(|&t| {
            let fr = f.time_frame(t);
            let lo = fr.saturating_sub(2);
            let hi = (fr + 3).min(f.n_frames);
            if lo >= hi { 0.0 } else { f.onset[lo..hi].iter().cloned().fold(0.0, f32::max) }
        })
        .collect();
    let maxs = beat_strength.iter().cloned().fold(1e-6f32, f32::max);
    for s in beat_strength.iter_mut() {
        *s = (*s / maxs).clamp(0.0, 1.0);
    }

    let onsets = pick_onsets(&f);
    let waveform = overview(&mono, audio.sample_rate);

    Analysis { version: ANALYSIS_VERSION, duration, bpm, beats, downbeat_phase: phase, bars, sections, beat_strength, energy, onsets, waveform }
}

/// Maten: elke 4 tellen vanaf de eerste maatstreep; maat 0 begint op 0 s.
fn build_bars(beats: &[f64], phase: usize, bpm: f64) -> Vec<f64> {
    let mut bars: Vec<f64> = beats.iter().skip(phase).step_by(4).copied().collect();
    if bars.first().is_none_or(|b| *b > 0.05) {
        // Korte opmaat aan het begin: samenvoegen als hij heel kort is.
        if bars.first().is_some_and(|b| *b < 60.0 / bpm * 1.5) {
            bars[0] = 0.0;
        } else {
            bars.insert(0, 0.0);
        }
    } else {
        bars[0] = 0.0;
    }
    bars
}

/// Handmatige correcties op het tempo (vanuit de editor).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum TempoEdit {
    /// Tempo verdubbelen (tellen ertussen).
    Double,
    /// Tempo halveren (elke tweede tel).
    Halve,
    /// Maatstreep een tel verschuiven.
    ShiftDownbeat(i32),
    /// Alle tellen een beetje verschuiven (s).
    Nudge(f64),
}

impl Analysis {
    pub fn edit_tempo(&mut self, edit: TempoEdit) {
        if self.beats.len() < 2 {
            return;
        }
        // Delen onthouden op tijd, zodat ze na het opnieuw indelen van maten blijven staan.
        let sec_times: Vec<(f64, Section)> = self.sections.iter().map(|s| (self.bars.get(s.start_bar).copied().unwrap_or(0.0), s.clone())).collect();
        let period = self.beat_period();
        let strength_at = |beats: &[f64], strength: &[f32], t: f64| -> f32 {
            match beats.binary_search_by(|b| b.total_cmp(&t)) {
                Ok(i) => strength.get(i).copied().unwrap_or(0.5),
                Err(_) => 0.3,
            }
        };
        match edit {
            TempoEdit::Double => {
                let mut nb = Vec::with_capacity(self.beats.len() * 2);
                let mut ns = Vec::with_capacity(self.beats.len() * 2);
                for (i, &b) in self.beats.iter().enumerate() {
                    nb.push(b);
                    ns.push(self.beat_strength.get(i).copied().unwrap_or(0.5));
                    let next = self.beats.get(i + 1).copied().unwrap_or(b + period);
                    let mid = (b + next) / 2.0;
                    if mid < self.duration - 0.05 {
                        nb.push(mid);
                        ns.push(0.3);
                    }
                }
                self.beats = nb;
                self.beat_strength = ns;
                self.bpm *= 2.0;
                self.downbeat_phase = (self.downbeat_phase * 2) % 4;
            }
            TempoEdit::Halve => {
                let skip = self.downbeat_phase % 2;
                let nb: Vec<f64> = self.beats.iter().skip(skip).step_by(2).copied().collect();
                let ns: Vec<f32> = self.beat_strength.iter().skip(skip).step_by(2).copied().collect();
                self.beats = nb;
                self.beat_strength = ns;
                self.bpm /= 2.0;
                self.downbeat_phase = (self.downbeat_phase / 2) % 4;
            }
            TempoEdit::ShiftDownbeat(d) => {
                self.downbeat_phase = (self.downbeat_phase as i32 + d).rem_euclid(4) as usize;
            }
            TempoEdit::Nudge(dt) => {
                let old_b = self.beats.clone();
                let old_s = self.beat_strength.clone();
                let mut nb: Vec<f64> = self.beats.iter().map(|b| b + dt).filter(|b| *b >= 0.0 && *b < self.duration).collect();
                // Vooraan een tel bijmaken als er ruimte ontstaat.
                if let Some(&first) = nb.first()
                    && first - period >= 0.0
                {
                    nb.insert(0, first - period);
                    self.downbeat_phase = (self.downbeat_phase + 1) % 4;
                }
                if old_b.first().is_some_and(|f| f + dt < 0.0) {
                    self.downbeat_phase = (self.downbeat_phase + 3) % 4;
                }
                self.beat_strength = nb.iter().map(|&t| strength_at(&old_b, &old_s, t - dt)).collect();
                self.beats = nb;
            }
        }
        self.bars = build_bars(&self.beats, self.downbeat_phase, self.bpm);
        // Delen opnieuw op de nieuwe maten leggen.
        let mut secs: Vec<Section> = Vec::new();
        for (k, (t, s)) in sec_times.iter().enumerate() {
            let start_bar = if k == 0 { 0 } else { self.bar_at(*t + 0.01).max(secs.last().map(|p: &Section| p.start_bar + 1).unwrap_or(0)) };
            if start_bar >= self.bars.len() {
                break;
            }
            if let Some(prev) = secs.last_mut() {
                prev.end_bar = start_bar;
            }
            secs.push(Section { start_bar, end_bar: self.bars.len(), ..s.clone() });
        }
        if secs.is_empty() {
            secs.push(Section { start_bar: 0, end_bar: self.bars.len(), label: 0, energy: 0.5, name: "Liedje".into() });
        }
        self.sections = secs;
    }
}

impl Section {
    /// Naam voor op het scherm. In de bewaarde analyse staat hij altijd in het Nederlands.
    pub fn shown(&self) -> String {
        match self.name.as_str() {
            "Refrein" => t!("Refrein", "Chorus").into(),
            "Couplet" => t!("Couplet", "Verse").into(),
            "Thema" => t!("Thema", "Theme").into(),
            "Brug" => t!("Brug", "Bridge").into(),
            "Liedje" => t!("Liedje", "Song").into(),
            name => match name.strip_prefix("Deel ") {
                Some(letter) => tf!("Deel {letter}", "Part {letter}"),
                None => name.into(),
            },
        }
    }
}

fn pick_onsets(f: &dsp::Features) -> Vec<(f64, f32)> {
    let o = &f.onset;
    let n = o.len();
    let mean = dsp::mean(o);
    let sd = dsp::std_dev(o);
    let thr = mean + 1.2 * sd;
    let min_gap = (f.fps * 0.09) as usize;
    let mut out: Vec<(f64, f32)> = Vec::new();
    let mut last: Option<usize> = None;
    let max = o.iter().cloned().fold(1e-6f32, f32::max);
    for t in 3..n.saturating_sub(3) {
        let v = o[t];
        if v < thr || (t - 3..=t + 3).any(|k| o[k] > v) {
            continue;
        }
        if last.is_some_and(|l| t - l < min_gap) {
            continue;
        }
        last = Some(t);
        out.push((f.frame_time(t), (v / max).clamp(0.0, 1.0)));
    }
    out
}

/// Grove golfvorm: 100 waarden per seconde (piekwaarde).
fn overview(mono: &[f32], rate: u32) -> Vec<f32> {
    let step = (rate as usize / 100).max(1);
    let v: Vec<f32> = mono.chunks(step).map(|c| c.iter().fold(0.0f32, |m, x| m.max(x.abs()))).collect();
    let max = v.iter().cloned().fold(1e-6f32, f32::max);
    v.into_iter().map(|x| x / max).collect()
}

fn name_sections(raw: &[sections::RawSection], bar_energy: &[f32]) -> Vec<Section> {
    let max_e = bar_energy.iter().cloned().fold(1e-6f32, f32::max);
    let energy_of = |s: &sections::RawSection| -> f32 {
        let e = &bar_energy[s.start_bar..s.end_bar.min(bar_energy.len())];
        if e.is_empty() { 0.0 } else { e.iter().sum::<f32>() / e.len() as f32 / max_e }
    };
    let n_labels = raw.iter().map(|s| s.label + 1).max().unwrap_or(0);
    let count = |l: usize| raw.iter().filter(|s| s.label == l).count();
    let label_energy = |l: usize| -> f32 {
        let v: Vec<f32> = raw.iter().filter(|s| s.label == l).map(energy_of).collect();
        if v.is_empty() { 0.0 } else { v.iter().sum::<f32>() / v.len() as f32 }
    };
    // Refrein = herhaald label met de meeste energie.
    let chorus = (0..n_labels).filter(|l| count(*l) >= 2).max_by(|a, b| label_energy(*a).total_cmp(&label_energy(*b)));
    let mut names: Vec<String> = vec![String::new(); n_labels];
    if let Some(c) = chorus {
        names[c] = "Refrein".into();
    }
    let mut verse_done = false;
    let mut extra = 0;
    for l in 0..n_labels {
        if !names[l].is_empty() {
            continue;
        }
        if count(l) >= 2 && !verse_done {
            names[l] = "Couplet".into();
            verse_done = true;
        } else if count(l) >= 2 {
            names[l] = "Thema".into();
        } else {
            extra += 1;
            names[l] = if extra == 1 { "Brug".into() } else { format!("Deel {}", (b'A' + l as u8) as char) };
        }
    }
    let last = raw.len().saturating_sub(1);
    raw.iter()
        .enumerate()
        .map(|(i, s)| {
            let e = energy_of(s);
            let mut name = names[s.label].clone();
            if i == 0 && count(s.label) == 1 {
                name = "Intro".into();
            } else if i == last && count(s.label) == 1 && raw.len() > 2 {
                name = "Outro".into();
            } else if e > 0.85 && Some(s.label) != chorus && count(s.label) == 1 {
                name = "Drop".into();
            }
            Section { start_bar: s.start_bar, end_bar: s.end_bar, label: s.label, energy: e, name }
        })
        .collect()
}

// ---------- cache ----------

pub fn cache_path(key: &str) -> std::path::PathBuf {
    util::sub_dir("analysis").join(format!("{key}.json"))
}

pub fn load_cached(key: &str) -> Option<Analysis> {
    let a: Analysis = util::load_json(&cache_path(key))?;
    (a.version == ANALYSIS_VERSION).then_some(a)
}

pub fn save_cached(key: &str, a: &Analysis) {
    let _ = util::save_json(&cache_path(key), a);
}

/// Decodeer en analyseer een bestand, of haal het uit de cache.
pub fn analyze_file(path: &Path) -> anyhow::Result<(AudioData, Analysis)> {
    let audio = crate::audio::decode_file(path)?;
    let key = util::file_key(path);
    if let Some(a) = load_cached(&key) {
        return Ok((audio, a));
    }
    let a = analyze(&audio);
    save_cached(&key, &a);
    Ok((audio, a))
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// Maak een synthetisch liedje met een vast tempo: kick op elke tel, snare op 2 en 4,
    /// en verschillende akkoorden per deel (A A B B A A B B).
    pub fn synth_song(bpm: f64, bars: usize, rate: u32) -> AudioData {
        let beat = 60.0 / bpm;
        let total = (bars as f64 * 4.0 * beat * rate as f64) as usize;
        let mut s = vec![0.0f32; total];
        let chords: [[f32; 3]; 2] = [[261.6, 329.6, 392.0], [220.0, 277.2, 329.6]];
        for i in 0..total {
            let t = i as f64 / rate as f64;
            let bar = (t / (beat * 4.0)) as usize;
            let part = (bar / 8) % 2;
            let mut v = 0.0f32;
            for f in chords[part] {
                v += 0.08 * (2.0 * std::f64::consts::PI * f as f64 * t).sin() as f32;
            }
            // kick op elke tel, extra hard op tel 1
            let bt = t % beat;
            let beat_idx = ((t / beat) as usize) % 4;
            let kick_amp = if beat_idx == 0 { 0.9 } else { 0.5 };
            if bt < 0.12 {
                let env = (-bt * 35.0).exp() as f32;
                v += kick_amp * env * (2.0 * std::f64::consts::PI * (60.0 + 80.0 * (-bt * 40.0).exp()) * bt).sin() as f32;
            }
            // hihat op elke achtste
            let et = t % (beat / 2.0);
            if et < 0.03 {
                let noise = ((i as u64).wrapping_mul(2654435761) % 1000) as f32 / 500.0 - 1.0;
                v += 0.15 * noise * (-et * 120.0).exp() as f32;
            }
            s[i] = v;
        }
        let samples = s.iter().flat_map(|v| [*v, *v]).collect();
        AudioData { samples, sample_rate: rate }
    }

    #[test]
    fn detects_tempo_and_beats() {
        for bpm in [96.0, 120.0, 128.0, 140.0] {
            let audio = synth_song(bpm, 32, 22050);
            let a = analyze(&audio);
            assert!((a.bpm - bpm).abs() < 1.0, "bpm {} verwacht {}", a.bpm, bpm);
            // Tellen liggen binnen 35 ms van de echte tellen.
            let period = 60.0 / bpm;
            let mut worst = 0.0f64;
            for &b in &a.beats[2..a.beats.len() - 2] {
                let k = (b / period).round();
                worst = worst.max((b - k * period).abs());
            }
            assert!(worst < 0.035, "tellen wijken {worst:.3}s af bij {bpm} BPM");
        }
    }

    #[test]
    fn finds_downbeats_and_sections() {
        let bpm = 120.0;
        let audio = synth_song(bpm, 32, 22050);
        let a = analyze(&audio);
        let bar = 4.0 * 60.0 / bpm;
        // maatstrepen op veelvouden van 2 s
        for &b in &a.bars[1..a.bars.len() - 1] {
            let k = (b / bar).round();
            assert!((b - k * bar).abs() < 0.04, "maat op {b}");
        }
        assert!(a.sections.len() >= 3, "te weinig delen: {:?}", a.sections);
        // Deel 1 en deel 3 (beide akkoord A) hebben hetzelfde label.
        let at = |bar: usize| a.sections[a.section_at_bar(bar).unwrap()].label;
        assert_eq!(at(2), at(18));
        assert_ne!(at(2), at(10));
    }

    #[test]
    fn tempo_edits_keep_everything_consistent() {
        let audio = synth_song(120.0, 16, 22050);
        let orig = analyze(&audio);
        let check = |a: &Analysis| {
            assert_eq!(a.beats.len(), a.beat_strength.len());
            assert_eq!(a.bars[0], 0.0);
            assert_eq!(a.sections[0].start_bar, 0);
            assert_eq!(a.sections.last().unwrap().end_bar, a.bars.len());
            for w in a.sections.windows(2) {
                assert_eq!(w[0].end_bar, w[1].start_bar);
                assert!(w[0].start_bar < w[0].end_bar);
            }
        };
        let mut a = orig.clone();
        a.edit_tempo(TempoEdit::Double);
        check(&a);
        assert!((a.bpm - 240.0).abs() < 1.0);
        assert!(a.beats.len() >= orig.beats.len() * 2 - 2);
        a.edit_tempo(TempoEdit::Halve);
        check(&a);
        assert!((a.bpm - 120.0).abs() < 1.0);
        // Fase kan een tel opschuiven (×2 en ÷2 zijn niet precies elkaars omgekeerde), dus ±1 maat.
        assert!((a.bars.len() as i64 - orig.bars.len() as i64).abs() <= 1);
        let mut b = orig.clone();
        b.edit_tempo(TempoEdit::ShiftDownbeat(1));
        check(&b);
        assert_ne!(b.bars[1], orig.bars[1]);
        let mut c = orig.clone();
        c.edit_tempo(TempoEdit::Nudge(0.02));
        check(&c);
        assert!((c.beats[5] - orig.beats[5] - 0.02).abs() < 1e-9 || (c.beats[6] - orig.beats[5] - 0.02).abs() < 1e-9);
    }
}
