//! Leren en Automatisch instelbaar: de keuzes van de speler en de tutorial als stappen.
//!
//! Een stap is wat je in één keer moet drukken: noten die binnen een zestiende tel van elkaar
//! vallen horen samen (een akkoord). In de wachtstand gaat Leren pas verder als alle pads van
//! de stap sinds het begin van de stap gedrukt zijn.

use super::model::Timeline;
use serde::{Deserialize, Serialize};

/// Noten die zo dicht na het begin van een stap vallen, horen bij die stap.
pub const CHORD_BEATS: f64 = 0.0625;

/// Instellingen voor Leren en Automatisch in de Projecten-tab (voor alle projecten).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LearnOptions {
    /// Wordt door de app gedeeld met Spelen.
    #[serde(skip)]
    pub guide_colors: crate::game::GuideColors,
    /// "Wacht op mij": de stip blijft staan tot je de juiste pads drukt.
    pub wait: bool,
    /// Paletkleur van de huidige stip; `None` = de kleur van het project.
    pub guide_color: Option<u8>,
    /// Paletkleur van de volgende stip; `None` = niet tonen.
    pub next_color: Option<u8>,
    /// Een verkeerde pad knippert kort rood (alleen in de wachtstand).
    pub wrong_flash: bool,
    /// Lichteffecten van het project bij Leren.
    pub lights_learn: bool,
    /// Lichteffecten van het project bij Automatisch.
    pub lights_auto: bool,
    /// De stip tonen bij Automatisch.
    pub guide_auto: bool,
}

impl Default for LearnOptions {
    fn default() -> Self {
        Self { wait: false, guide_colors: Default::default(), guide_color: None, next_color: None, wrong_flash: true, lights_learn: true, lights_auto: true, guide_auto: false }
    }
}

/// Wat je in één keer moet drukken.
#[derive(Clone, Debug, PartialEq)]
pub struct Step {
    pub beat: f64,
    /// Lengte van de langste noot in de stap.
    pub len: f64,
    /// Noten van de stap, uniek en oplopend.
    pub notes: Vec<u8>,
    /// Pagina die bij deze stap hoort (uit de paginawissels van de tijdlijn).
    pub page: Option<usize>,
}

/// De noten van een tijdlijn als stappen.
pub fn steps(t: &Timeline) -> Vec<Step> {
    let mut notes = t.notes.clone();
    notes.sort_by(|a, b| a.beat.total_cmp(&b.beat));
    let mut out: Vec<Step> = Vec::new();
    for n in notes {
        match out.last_mut() {
            Some(s) if n.beat - s.beat <= CHORD_BEATS => {
                if !s.notes.contains(&n.note) {
                    s.notes.push(n.note);
                    s.notes.sort_unstable();
                }
                s.len = s.len.max(n.len);
            }
            _ => out.push(Step { beat: n.beat, len: n.len, notes: vec![n.note], page: None }),
        }
    }
    for s in &mut out {
        s.page = t.page_changes.iter().filter(|c| c.beat <= s.beat + CHORD_BEATS).max_by(|a, b| a.beat.total_cmp(&b.beat)).map(|c| c.page);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::project::model::{Origin, PageChange, TimelineKind, TimelineNote};

    fn timeline(notes: &[(f64, u8)], changes: &[(f64, usize)]) -> Timeline {
        Timeline {
            name: "t".into(),
            kind: TimelineKind::Tutorial,
            origin: Origin::Original,
            start_page: 0,
            notes: notes.iter().map(|&(beat, note)| TimelineNote { beat, len: 0.25, note, velocity: 100 }).collect(),
            audio: Vec::new(),
            guide_color: None,
            page_changes: changes.iter().map(|&(beat, page)| PageChange { beat, page }).collect(),
            tempo: Vec::new(),
        }
    }

    #[test]
    fn chords_within_a_sixteenth_are_one_step() {
        let s = steps(&timeline(&[(0.0, 36), (0.05, 37), (1.0, 36), (1.0, 36), (2.0, 89)], &[]));
        assert_eq!(s.iter().map(|s| s.notes.clone()).collect::<Vec<_>>(), vec![vec![36, 37], vec![36], vec![89]]);
        assert_eq!(s[0].beat, 0.0);
    }

    #[test]
    fn page_changes_join_the_step_they_fall_in() {
        let s = steps(&timeline(&[(0.0, 36), (4.0, 40)], &[(4.0, 2)]));
        assert_eq!((s[0].page, s[1].page), (None, Some(2)));
    }

    #[test]
    fn defaults_and_empty() {
        let o = LearnOptions::default();
        assert!(o.lights_learn && o.lights_auto && o.wrong_flash && !o.wait && !o.guide_auto && o.next_color.is_none());
        assert!(steps(&timeline(&[], &[])).is_empty());
        // Oude config zonder veld: standaardwaarden.
        assert_eq!(serde_json::from_str::<LearnOptions>("{}").unwrap(), o);
    }
}
