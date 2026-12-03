//! Versies van een liedje: meerdere bewaarde indelingen (volgorde, pads, lichten) per liedje,
//! zodat je hetzelfde liedje steeds op dezelfde manier, of juist anders, kunt spelen.

use super::map::SongMap;
use crate::util;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Version {
    pub name: String,
    /// Unix-tijd (s) waarop de versie gemaakt is.
    #[serde(default)]
    pub created: u64,
    pub map: SongMap,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Versions {
    /// Welke versie nu gespeeld wordt (None = automatisch / niet bewaard).
    pub active: Option<usize>,
    pub list: Vec<Version>,
}

fn now_secs() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

impl Versions {
    pub fn path(key: &str) -> PathBuf {
        util::sub_dir("versions").join(format!("{key}.json"))
    }

    pub fn load(key: &str) -> Self {
        let mut v: Versions = util::load_json(&Self::path(key)).unwrap_or_default();
        if v.active.is_some_and(|i| i >= v.list.len()) {
            v.active = None;
        }
        v
    }

    pub fn save(&self, key: &str) {
        let p = Self::path(key);
        if self.list.is_empty() {
            let _ = std::fs::remove_file(p);
        } else {
            let _ = util::save_json(&p, self);
        }
    }

    /// Eerstvolgende vrije naam: "Versie 1", "Versie 2", …
    pub fn next_name(&self) -> String {
        (1..).map(|n| format!("Versie {n}")).find(|n| !self.list.iter().any(|v| v.name == *n)).unwrap_or_default()
    }

    /// Nieuwe versie toevoegen en actief maken. Geeft de index terug.
    pub fn add(&mut self, name: impl Into<String>, map: SongMap) -> usize {
        self.list.push(Version { name: name.into(), created: now_secs(), map });
        let i = self.list.len() - 1;
        self.active = Some(i);
        i
    }

    pub fn duplicate(&mut self, i: usize) -> Option<usize> {
        let v = self.list.get(i)?.clone();
        let name = format!("{} (kopie)", v.name);
        Some(self.add(name, v.map))
    }

    pub fn remove(&mut self, i: usize) {
        if i >= self.list.len() {
            return;
        }
        self.list.remove(i);
        self.active = match self.active {
            Some(a) if a == i => None,
            Some(a) if a > i => Some(a - 1),
            other => other,
        };
    }

    pub fn rename(&mut self, i: usize, name: &str) {
        let name = name.trim();
        if let Some(v) = self.list.get_mut(i)
            && !name.is_empty()
        {
            v.name = name.to_string();
        }
    }

    /// Is deze indeling al als versie bewaard?
    pub fn find(&self, map: &SongMap) -> Option<usize> {
        self.list.iter().position(|v| v.map == *map)
    }

    /// De actieve versie bijwerken met de huidige indeling. Geeft true als er iets veranderde.
    pub fn sync_active(&mut self, map: &SongMap) -> bool {
        match self.active.and_then(|i| self.list.get_mut(i)) {
            Some(v) if v.map != *map => {
                if v.map.difficulty != map.difficulty {
                    // Andere stukgrootte: hoort niet meer bij deze versie.
                    self.active = None;
                    return true;
                }
                v.map = map.clone();
                true
            }
            _ => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::analysis;
    use crate::song::map::{self, Difficulty};

    #[test]
    fn add_remove_rename_sync() {
        let a = analysis::analyze(&analysis::tests::synth_song(120.0, 16, 22050));
        let m = map::generate(&a, Difficulty::Normal);
        let mut v = Versions::default();
        assert_eq!(v.next_name(), "Versie 1");
        let i = v.add(v.next_name(), m.clone());
        assert_eq!(v.active, Some(i));
        assert_eq!(v.next_name(), "Versie 2");
        let j = v.duplicate(i).unwrap();
        assert_eq!(v.active, Some(j));
        v.rename(j, "  Refrein links ");
        assert_eq!(v.list[j].name, "Refrein links");
        assert_eq!(v.find(&m), Some(0));
        // Bewerken werkt de actieve versie bij.
        let mut m2 = m.clone();
        m2.groups[0].color = crate::device::Rgb::new(1, 2, 3);
        assert!(v.sync_active(&m2));
        assert_eq!(v.list[j].map, m2);
        assert_eq!(v.list[0].map, m);
        // Andere stukgrootte: koppeling vervalt.
        let hard = map::generate(&a, Difficulty::Hard);
        assert!(v.sync_active(&hard));
        assert_eq!(v.active, None);
        assert_eq!(v.list[j].map, m2, "versie zelf blijft onaangetast");
        v.active = Some(1);
        v.remove(0);
        assert_eq!(v.active, Some(0));
        v.remove(0);
        assert_eq!(v.active, None);
        assert!(v.list.is_empty());
    }
}
