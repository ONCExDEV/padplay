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
    /// Nummer van de map waarin de cover staat (`Config::cover_folders`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folder: Option<u32>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub favorite: bool,
    pub map: SongMap,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Versions {
    /// Welke versie nu gespeeld wordt (None = automatisch / niet bewaard).
    pub active: Option<usize>,
    pub list: Vec<Version>,
    /// Onlangs verwijderde covers van dit liedje (nieuwste eerst), om terug te zetten.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub trash: Vec<Version>,
}

/// Zoveel verwijderde covers per liedje blijven bewaard.
const TRASH_MAX: usize = 20;

/// Naam zoals de gebruiker hem ziet. Eén begrip in de app: een "cover" is jouw indeling van een
/// liedje. Oude automatische namen ("Versie 3", "Profiel 2") worden als "Cover 3" / "Cover 2" getoond;
/// eigen namen blijven zoals ze zijn.
pub fn display_name(name: &str) -> String {
    for old in ["Versie ", "Profiel "] {
        if let Some(n) = name.strip_prefix(old)
            && !n.is_empty()
            && n.chars().all(|c| c.is_ascii_digit())
        {
            return format!("Cover {n}");
        }
    }
    name.to_string()
}

fn now_secs() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

impl Versions {
    pub fn path(key: &str) -> PathBuf {
        util::sub_dir("versions").join(format!("{key}.json"))
    }

    pub fn load(key: &str) -> Self {
        let mut v: Versions = util::load_kept(&Self::path(key), "Covers").unwrap_or_default();
        if v.active.is_some_and(|i| i >= v.list.len()) {
            v.active = None;
        }
        v
    }

    pub fn save(&self, key: &str) {
        let p = Self::path(key);
        if self.list.is_empty() && self.trash.is_empty() {
            util::remove_kept(&p);
        } else {
            util::save_kept(&p, self, "Covers");
        }
    }

    /// Eerstvolgende vrije naam: "Cover 1", "Cover 2", … (oude namen "Versie N" en "Profiel N"
    /// tellen mee, want die worden als "Cover N" getoond).
    pub fn next_name(&self) -> String {
        (1..).map(|n| format!("Cover {n}")).find(|n| !self.list.iter().any(|v| display_name(&v.name) == *n)).unwrap_or_default()
    }

    /// Nieuwe versie toevoegen en actief maken. Geeft de index terug.
    pub fn add(&mut self, name: impl Into<String>, map: SongMap) -> usize {
        self.list.push(Version { name: name.into(), created: now_secs(), folder: None, favorite: false, map });
        let i = self.list.len() - 1;
        self.active = Some(i);
        i
    }

    /// Een opname op een lege Launchpad: staat de actieve versie nog helemaal leeg (zoals een net
    /// gemaakt profiel), dan vult de opname die versie in plaats van er een tweede naast te zetten.
    /// Anders komt er een nieuwe versie bij. Geeft de naam van de versie terug.
    pub fn add_recording(&mut self, map: SongMap) -> String {
        if let Some(v) = self.active.and_then(|i| self.list.get_mut(i))
            && !v.map.groups.is_empty()
            && v.map.groups.iter().all(|g| !g.placed())
        {
            v.map = map;
            return v.name.clone();
        }
        let name = self.next_name();
        self.add(name.clone(), map);
        name
    }

    pub fn duplicate(&mut self, i: usize) -> Option<usize> {
        let v = self.list.get(i)?.clone();
        let name = tf!("{} (kopie)", "{} (copy)", display_name(&v.name));
        let j = self.add(name, v.map);
        // Een kopie hoort bij het origineel: in dezelfde map.
        self.list[j].folder = v.folder;
        Some(j)
    }

    /// Verwijderen naar de prullenbak.
    pub fn discard(&mut self, i: usize) {
        if let Some(v) = self.list.get(i).cloned() {
            self.remove(i);
            self.trash.insert(0, v);
            self.trash.truncate(TRASH_MAX);
        }
    }

    /// Uit de prullenbak terugzetten, zonder hem meteen te gaan gebruiken.
    pub fn restore(&mut self, i: usize) {
        if i < self.trash.len() {
            let v = self.trash.remove(i);
            self.list.push(v);
        }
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
        assert_eq!(v.next_name(), "Cover 1");
        let i = v.add(v.next_name(), m.clone());
        assert_eq!(v.active, Some(i));
        assert_eq!(v.next_name(), "Cover 2");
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

    #[test]
    fn deleted_covers_can_come_back_with_their_folder() {
        let a = analysis::analyze(&analysis::tests::synth_song(120.0, 16, 22050));
        let m = map::generate(&a, Difficulty::Normal);
        let mut v = Versions::default();
        v.add("Een", m.clone());
        v.list[0].folder = Some(4);
        let k = v.duplicate(0).unwrap();
        assert_eq!(v.list[k].folder, Some(4));
        v.active = Some(0);
        v.discard(0);
        assert_eq!((v.list.len(), v.trash.len(), v.active), (1, 1, None));
        let back: Versions = serde_json::from_slice(&serde_json::to_vec(&v).unwrap()).unwrap();
        assert_eq!(back.trash.iter().map(|c| (c.name.as_str(), c.folder)).collect::<Vec<_>>(), [("Een", Some(4))]);
        assert_eq!(back.list[0].folder, Some(4));
        v.restore(0);
        assert_eq!(v.list.last().map(|c| (c.name.as_str(), c.folder)), Some(("Een", Some(4))));
        assert!(v.trash.is_empty() && v.active.is_none());
        for i in 0..25 {
            v.add(format!("{i}"), m.clone());
            v.discard(v.list.len() - 1);
        }
        assert_eq!(v.trash.len(), TRASH_MAX);
        assert_eq!(v.trash[0].name, "24", "nieuwste eerst");
    }

    #[test]
    fn a_recording_fills_the_blank_profile_instead_of_adding_a_second() {
        let a = analysis::analyze(&analysis::tests::synth_song(120.0, 16, 22050));
        let blank = map::SongMap::blank(&a, Difficulty::Normal);
        let rec = map::generate(&a, Difficulty::Normal);
        let mut v = Versions::default();
        v.add("Profiel 1", blank);
        assert_eq!(v.add_recording(rec.clone()), "Profiel 1");
        assert_eq!(v.list.len(), 1, "één profiel, geen extra 'Versie 1'");
        assert_eq!(v.list[0].map, rec);
        // Een tweede opname terwijl het profiel al ingevuld is: dat wordt wel een nieuwe cover.
        // "Profiel 1" telt als "Cover 1", dus de nieuwe heet "Cover 2".
        assert_eq!(v.add_recording(rec), "Cover 2");
        assert_eq!(v.list.len(), 2);
    }

    #[test]
    fn old_names_show_as_covers() {
        assert_eq!(display_name("Versie 3"), "Cover 3");
        assert_eq!(display_name("Profiel 12"), "Cover 12");
        assert_eq!(display_name("Versie 3 (kopie)"), "Versie 3 (kopie)");
        assert_eq!(display_name("Refrein links"), "Refrein links");
        assert_eq!(display_name("Versie "), "Versie ");
    }
}
