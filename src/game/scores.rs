//! Beste scores per liedje, modus en moeilijkheid.

use super::{Mode, Stats};
use crate::song::Difficulty;
use crate::util;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Best {
    pub score: u64,
    pub accuracy: f32,
    pub max_combo: u32,
    pub grade: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Scores {
    pub best: HashMap<String, Best>,
}

fn id(key: &str, mode: Mode, d: Difficulty) -> String {
    format!("{key}|{mode:?}|{d:?}")
}

impl Scores {
    pub fn load() -> Self {
        util::load_json(&util::data_dir().join("scores.json")).unwrap_or_default()
    }

    pub fn save(&self) {
        let _ = util::save_json(&util::data_dir().join("scores.json"), self);
    }

    pub fn get(&self, key: &str, mode: Mode, d: Difficulty) -> Option<&Best> {
        self.best.get(&id(key, mode, d))
    }

    /// Sla op als het beter is. Geeft true bij een nieuw record.
    pub fn submit(&mut self, key: &str, mode: Mode, d: Difficulty, stats: &Stats) -> bool {
        if stats.total() == 0 {
            return false;
        }
        let k = id(key, mode, d);
        let better = self.best.get(&k).is_none_or(|b| stats.score > b.score);
        if better {
            self.best.insert(
                k,
                Best { score: stats.score, accuracy: stats.accuracy(), max_combo: stats.max_combo, grade: stats.grade().to_string() },
            );
        }
        better
    }
}
