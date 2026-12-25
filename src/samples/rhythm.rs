//! Hoe de beat van een liedje in elkaar zit: per maat welke drum op welke zestiende valt, welke maten
//! hetzelfde zijn en hoe het aanvoelt. Gebruikt door Samples en door de AI (MCP).

use crate::analysis::stems::{DrumHit, DrumKind};
use crate::mix::Grid;

/// Een maat van vier tellen, elke tel in vieren.
pub const STEPS: usize = 16;

/// Eén maat: per soort drum hoe hard hij klinkt op elke zestiende (0 = niet).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct BarBeat {
    pub hits: [[f32; STEPS]; 4],
}

impl BarBeat {
    pub fn is_empty(&self) -> bool {
        self.hits.iter().flatten().all(|h| *h <= 0.0)
    }

    pub fn on(&self, kind: DrumKind, step: usize) -> bool {
        self.hits[kind.index()][step % STEPS] > 0.0
    }

    pub fn count(&self, kind: DrumKind) -> usize {
        self.hits[kind.index()].iter().filter(|h| **h > 0.0).count()
    }

    /// De maat als tekst: `x` = klap, `X` = harde klap, per tel gescheiden.
    pub fn text(&self, kind: DrumKind) -> String {
        let row = &self.hits[kind.index()];
        row.chunks(4)
            .map(|b| {
                b.iter()
                    .map(|h| {
                        if *h >= 0.75 {
                            'X'
                        } else if *h > 0.0 {
                            'x'
                        } else {
                            '.'
                        }
                    })
                    .collect::<String>()
            })
            .collect::<Vec<_>>()
            .join(" ")
    }

    /// Hoeveel twee maten op elkaar lijken (1 = dezelfde beat). Kick en snare tellen het zwaarst.
    pub fn like(&self, o: &BarBeat) -> f32 {
        let (mut same, mut all) = (0.0f32, 0.0f32);
        for (k, weight) in [1.0f32, 1.0, 0.45, 0.25].into_iter().enumerate() {
            for s in 0..STEPS {
                let (a, b) = (self.hits[k][s] > 0.0, o.hits[k][s] > 0.0);
                if a || b {
                    all += weight;
                }
                if a && b {
                    same += weight;
                }
            }
        }
        if all > 0.0 { same / all } else { 1.0 }
    }
}

/// De maten `from..to` (maat 0 is de eerste hele maat van het liedje).
pub fn bars(hits: &[DrumHit], grid: &Grid, from: i64, to: i64) -> Vec<BarBeat> {
    let mut out = vec![BarBeat::default(); (to - from).max(0) as usize];
    for h in hits {
        let step = (grid.beat(h.time) * 4.0).round() as i64;
        let bar = step.div_euclid(STEPS as i64);
        if (from..to).contains(&bar) {
            let v = &mut out[(bar - from) as usize].hits[h.kind.index()][step.rem_euclid(STEPS as i64) as usize];
            *v = v.max(h.strength.max(0.05));
        }
    }
    out
}

/// Maten die op elkaar lijken bij elkaar.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Patterns {
    /// Per maat welk patroon (None = geen drums).
    pub of: Vec<Option<usize>>,
    /// Elk patroon: wat er in de meeste van zijn maten klinkt.
    pub beats: Vec<BarBeat>,
}

pub fn patterns(bars: &[BarBeat]) -> Patterns {
    const ALIKE: f32 = 0.72;
    let mut groups: Vec<Vec<usize>> = Vec::new();
    let mut of = Vec::with_capacity(bars.len());
    for (i, b) in bars.iter().enumerate() {
        if b.is_empty() {
            of.push(None);
            continue;
        }
        let best = groups.iter().enumerate().map(|(g, m)| (g, bars[m[0]].like(b))).max_by(|x, y| x.1.total_cmp(&y.1)).filter(|x| x.1 >= ALIKE);
        let g = best.map_or_else(
            || {
                groups.push(Vec::new());
                groups.len() - 1
            },
            |x| x.0,
        );
        groups[g].push(i);
        of.push(Some(g));
    }
    let beats = groups
        .iter()
        .map(|m| {
            let mut out = BarBeat::default();
            for k in 0..4 {
                for s in 0..STEPS {
                    let v: Vec<f32> = m.iter().map(|i| bars[*i].hits[k][s]).filter(|v| *v > 0.0).collect();
                    if v.len() * 2 >= m.len() {
                        out.hits[k][s] = v.iter().sum::<f32>() / v.len() as f32;
                    }
                }
            }
            out
        })
        .collect();
    Patterns { of, beats }
}

/// Letter van een patroon: A, B … Z, daarna A2, B2 …
pub fn letter(i: usize) -> String {
    let c = char::from(b'A' + (i % 26) as u8);
    if i < 26 { c.to_string() } else { format!("{c}{}", i / 26 + 1) }
}

/// Wat je aan een beat hoort.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Feel {
    FourOnTheFloor,
    KickOneThree,
    Dembow,
    Backbeat,
    SnareEveryBeat,
    HalfTime,
    OffbeatHats,
    QuarterHats,
    EighthHats,
    SixteenthHats,
    Syncopated,
    NoKick,
    NoSnare,
}

impl Feel {
    pub fn dutch(self) -> &'static str {
        match self {
            Feel::FourOnTheFloor => "kick op elke tel",
            Feel::KickOneThree => "kick op tel 1 en 3",
            Feel::Dembow => "reggaeton-ritme",
            Feel::Backbeat => "snare op tel 2 en 4",
            Feel::SnareEveryBeat => "snare op elke tel",
            Feel::HalfTime => "snare op tel 3 (half tempo)",
            Feel::OffbeatHats => "hi-hat tussen de tellen",
            Feel::QuarterHats => "hi-hat op de tellen",
            Feel::EighthHats => "hi-hat op achtsten",
            Feel::SixteenthHats => "snelle hi-hats",
            Feel::Syncopated => "kicks naast de tel",
            Feel::NoKick => "geen kick",
            Feel::NoSnare => "geen snare",
        }
    }

    /// Kort, voor op het scherm.
    pub fn label(self) -> &'static str {
        if !crate::i18n::english() {
            return self.dutch();
        }
        match self {
            Feel::FourOnTheFloor => "kick on every beat",
            Feel::KickOneThree => "kick on beats 1 and 3",
            Feel::Dembow => "reggaeton rhythm",
            Feel::Backbeat => "snare on beats 2 and 4",
            Feel::SnareEveryBeat => "snare on every beat",
            Feel::HalfTime => "snare on beat 3 (half time)",
            Feel::OffbeatHats => "hi-hat between the beats",
            Feel::QuarterHats => "hi-hat on the beats",
            Feel::EighthHats => "hi-hat on eighths",
            Feel::SixteenthHats => "fast hi-hats",
            Feel::Syncopated => "kicks off the beat",
            Feel::NoKick => "no kick",
            Feel::NoSnare => "no snare",
        }
    }

    pub fn english(self) -> &'static str {
        match self {
            Feel::FourOnTheFloor => "four on the floor: kick on every beat (house, techno, pop, dance)",
            Feel::KickOneThree => "kick on beats 1 and 3 (pop, rock, hip hop)",
            Feel::Dembow => "dembow: the reggaeton snare just before and between the beats",
            Feel::Backbeat => "backbeat: snare or clap on beats 2 and 4, where people clap",
            Feel::SnareEveryBeat => "snare or clap on every beat together with the kick, driving",
            Feel::HalfTime => "half-time: one snare on beat 3, feels slow and heavy (trap, dubstep, ballads)",
            Feel::OffbeatHats => "off-beat hi-hats, exactly between the beats (house, disco)",
            Feel::QuarterHats => "hi-hats on the beats, calm",
            Feel::EighthHats => "hi-hats on eighth notes, steady drive",
            Feel::SixteenthHats => "busy hi-hats on sixteenth notes, energetic (trap, funk, drum and bass)",
            Feel::Syncopated => "syncopated: kicks beside the beat, which makes it groove",
            Feel::NoKick => "no kick: often a break or a build-up",
            Feel::NoSnare => "no snare: often an intro or a verse that stays small",
        }
    }
}

pub fn feel(b: &BarBeat) -> Vec<Feel> {
    if b.is_empty() {
        return Vec::new();
    }
    let on = |k: DrumKind, s: &[usize]| s.iter().all(|x| b.on(k, *x));
    let any = |k: DrumKind, s: &[usize]| s.iter().filter(|x| b.on(k, **x)).count();
    let (kicks, snares, hats) = (b.count(DrumKind::Kick), b.count(DrumKind::Snare), b.count(DrumKind::HiHat));
    let mut out = Vec::new();
    if kicks == 0 {
        out.push(Feel::NoKick);
    } else if on(DrumKind::Kick, &[0, 4, 8, 12]) {
        out.push(Feel::FourOnTheFloor);
    } else if on(DrumKind::Kick, &[0, 8]) {
        out.push(Feel::KickOneThree);
    }
    if snares == 0 {
        out.push(Feel::NoSnare);
    } else if on(DrumKind::Snare, &[3, 6, 11, 14]) {
        out.push(Feel::Dembow);
    } else if on(DrumKind::Snare, &[0, 4, 8, 12]) {
        out.push(Feel::SnareEveryBeat);
    } else if on(DrumKind::Snare, &[4, 12]) {
        out.push(Feel::Backbeat);
    } else if b.on(DrumKind::Snare, 8) && any(DrumKind::Snare, &[4, 12]) == 0 {
        out.push(Feel::HalfTime);
    }
    let (off, beats) = (any(DrumKind::HiHat, &[2, 6, 10, 14]), any(DrumKind::HiHat, &[0, 4, 8, 12]));
    if hats >= 11 {
        out.push(Feel::SixteenthHats);
    } else if off >= 3 && beats >= 3 {
        out.push(Feel::EighthHats);
    } else if off >= 3 {
        out.push(Feel::OffbeatHats);
    } else if beats >= 3 {
        out.push(Feel::QuarterHats);
    }
    if any(DrumKind::Kick, &[1, 2, 3, 5, 6, 7, 9, 10, 11, 13, 14, 15]) >= 2 {
        out.push(Feel::Syncopated);
    }
    out
}

/// Waar de "en" van de tel valt: 0,5 = recht, ongeveer 0,67 = volle swing. None = te weinig klappen.
pub fn swing(hits: &[DrumHit], grid: &Grid) -> Option<f64> {
    let v: Vec<f64> = hits.iter().map(|h| grid.beat(h.time).rem_euclid(1.0)).filter(|f| (0.42..0.72).contains(f)).collect();
    (v.len() >= 12).then(|| v.iter().sum::<f64>() / v.len() as f64)
}

#[cfg(test)]
pub mod tests {
    use super::*;

    pub fn hit(time: f64, kind: DrumKind) -> DrumHit {
        DrumHit { time, kind, strength: 0.8, centroid: 1000.0 }
    }

    /// Een housebeat op 120 BPM: kick op elke tel, snare op 2 en 4, hi-hat ertussen.
    pub fn house(from: f64, bars: usize) -> Vec<DrumHit> {
        let mut v = Vec::new();
        for b in 0..bars * 4 {
            let t = from + b as f64 * 0.5;
            v.push(hit(t, DrumKind::Kick));
            if b % 2 == 1 {
                v.push(hit(t + 0.004, DrumKind::Snare));
            }
            v.push(hit(t + 0.25, DrumKind::HiHat));
        }
        v
    }

    #[test]
    fn a_house_beat_is_read_step_by_step() {
        let g = Grid::fixed(120.0, 1.0);
        let b = bars(&house(1.0, 3), &g, 0, 4);
        assert_eq!(b.len(), 4);
        assert_eq!(b[0].text(DrumKind::Kick), "X... X... X... X...");
        assert_eq!(b[0].text(DrumKind::Snare), ".... X... .... X...");
        assert_eq!(b[0].text(DrumKind::HiHat), "..X. ..X. ..X. ..X.");
        assert!(b[3].is_empty());
        assert_eq!(feel(&b[0]), [Feel::FourOnTheFloor, Feel::Backbeat, Feel::OffbeatHats]);
        assert!(feel(&b[3]).is_empty());
        // Een klap op elke tel is geen 2 en 4.
        let mut all = b[0];
        (0..4).for_each(|i| all.hits[DrumKind::Snare.index()][i * 4] = 0.8);
        assert_eq!(feel(&all)[1], Feel::SnareEveryBeat);
    }

    #[test]
    fn the_same_bars_get_the_same_letter() {
        let g = Grid::fixed(120.0, 0.0);
        let mut hits = house(0.0, 4);
        // Eén klap erbij is nog dezelfde beat; vanaf maat 5 alleen een snare op tel 3.
        hits.push(hit(3.875, DrumKind::Kick));
        for b in 4..6 {
            hits.push(hit(b as f64 * 2.0, DrumKind::Kick));
            hits.push(hit(b as f64 * 2.0 + 1.0, DrumKind::Snare));
        }
        let p = patterns(&bars(&hits, &g, 0, 7));
        assert_eq!(p.of, [Some(0), Some(0), Some(0), Some(0), Some(1), Some(1), None]);
        assert_eq!(p.beats[0].count(DrumKind::Kick), 4, "een losse extra klap hoort niet bij het patroon");
        assert_eq!(feel(&p.beats[1]), [Feel::HalfTime]);
        assert_eq!((letter(0), letter(27)), ("A".to_string(), "B2".to_string()));
    }

    #[test]
    fn swing_is_measured_between_the_beats() {
        let g = Grid::fixed(120.0, 0.0);
        assert!((swing(&house(0.0, 4), &g).unwrap() - 0.5).abs() < 0.01);
        let late: Vec<DrumHit> = (0..16).map(|i| hit(i as f64 * 0.5 + 0.33, DrumKind::HiHat)).collect();
        assert!(swing(&late, &g).unwrap() > 0.62);
        assert_eq!(swing(&late[..4], &g), None);
    }
}
