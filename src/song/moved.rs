//! Liedjes terugvinden die verplaatst, hernoemd van map of opnieuw getagd zijn. Covers horen bij een
//! sleutel van pad, grootte en wijzigdatum; verandert die, dan verhuizen de covers hier mee. Zo raak
//! je nooit een cover kwijt doordat een muziekbestand ergens anders staat.

use super::library::Track;
use super::versions::Versions;
use crate::util;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

/// Eén liedje dat een andere sleutel (en misschien een ander pad) kreeg.
#[derive(Clone, Debug, PartialEq)]
pub struct Moved {
    pub from: PathBuf,
    pub to: PathBuf,
    pub old_key: String,
    pub new_key: String,
}

fn key(t: &Track) -> String {
    util::key_from(&t.path, t.size, t.mtime)
}

fn file_name(p: &Path) -> String {
    p.file_name().map(|f| f.to_string_lossy().to_lowercase()).unwrap_or_default()
}

/// Vergelijkt wat er eerst was met wat er nu is. Geeft wat er verhuisd is, en de liedjes die (nog)
/// nergens meer te vinden zijn.
pub fn compare(old: &[Track], new: &[Track]) -> (Vec<Moved>, Vec<Track>) {
    let here: HashMap<&Path, &Track> = new.iter().map(|t| (t.path.as_path(), t)).collect();
    let before: HashSet<&Path> = old.iter().map(|t| t.path.as_path()).collect();
    // Alleen nieuwe bestanden kunnen een verplaatst liedje zijn.
    let mut fresh: HashMap<(String, u64), Vec<&Track>> = HashMap::new();
    for t in new.iter().filter(|t| !before.contains(t.path.as_path())) {
        fresh.entry((file_name(&t.path), t.size)).or_default().push(t);
    }
    let (mut moved, mut gone) = (Vec::new(), Vec::new());
    for o in old {
        let to = match here.get(o.path.as_path()) {
            Some(t) => Some(*t),
            None => match fresh.get(&(file_name(&o.path), o.size)).map(Vec::as_slice) {
                // Meer dan één kandidaat: niet gokken.
                Some([t]) => Some(*t),
                _ => None,
            },
        };
        match to {
            Some(t) if key(t) != key(o) => moved.push(Moved { from: o.path.clone(), to: t.path.clone(), old_key: key(o), new_key: key(t) }),
            Some(_) => {}
            None => gone.push(o.clone()),
        }
    }
    (moved, gone)
}

/// De bewaarde covers, indelingen en opnames van een verhuisd liedje op hun nieuwe sleutel zetten.
/// `data` is de gegevensmap. Wat er op de nieuwe plek al staat, blijft altijd staan.
pub fn move_data(data: &Path, m: &Moved) {
    let versions = |k: &str| data.join("versions").join(format!("{k}.json"));
    let (from, to) = (versions(&m.old_key), versions(&m.new_key));
    if from.exists() {
        if to.exists() {
            let read = |p: &Path| util::load_json::<Versions>(p);
            if let (Some(old), Some(mut now)) = (read(&from), read(&to)) {
                now.list.extend(old.list);
                now.trash.extend(old.trash);
                if util::save_json(&to, &now).is_ok() {
                    let _ = std::fs::remove_file(&from);
                }
            }
        } else {
            let _ = std::fs::rename(&from, &to);
        }
    }
    // De gesplitste sporen: een map per liedje.
    let (from, to) = (data.join("sporen").join(&m.old_key), data.join("sporen").join(&m.new_key));
    if from.is_dir() && !to.exists() {
        let _ = std::fs::rename(&from, &to);
    }
    for dir in ["maps", "recordings", "cuts"] {
        let Ok(rd) = std::fs::read_dir(data.join(dir)) else { continue };
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().to_string();
            if let Some(rest) = name.strip_prefix(&m.old_key) {
                let to = data.join(dir).join(format!("{}{rest}", m.new_key));
                if !to.exists() {
                    let _ = std::fs::rename(e.path(), to);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn track(path: &str, size: u64, mtime: u64) -> Track {
        Track { path: path.into(), title: "T".into(), artist: String::new(), duration: 1.0, size, mtime, bpm: None, art: None }
    }

    #[test]
    fn finds_moved_and_retagged_songs_without_guessing() {
        let old = [track("C:/a/een.mp3", 10, 1), track("C:/a/twee.mp3", 20, 1), track("C:/a/drie.mp3", 30, 1), track("C:/a/vier.mp3", 40, 1), track("C:/a/zes.mp3", 60, 1)];
        let new = [
            track("C:/a/een.mp3", 10, 1),
            // Opnieuw getagd, verplaatst, en twee keer dezelfde naam (dan niet gokken).
            track("C:/a/twee.mp3", 21, 5),
            track("C:/b/Drie.mp3", 30, 1),
            track("C:/b/vier.mp3", 40, 1),
            track("C:/c/vier.mp3", 40, 1),
            track("C:/a/vijf.mp3", 50, 1),
        ];
        let (moved, gone) = compare(&old, &new);
        let got: Vec<_> = moved.iter().map(|m| (m.from.to_str().unwrap(), m.to.to_str().unwrap())).collect();
        assert_eq!(got, [("C:/a/twee.mp3", "C:/a/twee.mp3"), ("C:/a/drie.mp3", "C:/b/Drie.mp3")]);
        assert_eq!(gone.iter().map(|t| t.size).collect::<Vec<_>>(), [40, 60]);
        // Later duikt er toch een op: dan klopt het alsnog.
        let (later, gone) = compare(&gone, &[track("D:/muziek/zes.mp3", 60, 9)]);
        assert_eq!((later.len(), gone.len()), (1, 1));
    }

    #[test]
    fn covers_move_along_and_never_overwrite() {
        use crate::song::map::{Difficulty, SongMap};
        let dir = tempfile::tempdir().unwrap();
        let a = crate::analysis::analyze(&crate::analysis::tests::synth_song(120.0, 4, 22050));
        let save = |k: &str, name: &str| {
            let mut v = Versions::default();
            v.add(name, SongMap::blank(&a, Difficulty::Normal));
            util::save_json(&dir.path().join("versions").join(format!("{k}.json")), &v).unwrap();
        };
        let names = |k: &str| util::load_json::<Versions>(&dir.path().join("versions").join(format!("{k}.json"))).map(|v| v.list.into_iter().map(|v| v.name).collect::<Vec<_>>());
        let m = Moved { from: "a".into(), to: "b".into(), old_key: "oud".into(), new_key: "nieuw".into() };
        save("oud", "Een");
        std::fs::create_dir_all(dir.path().join("maps")).unwrap();
        std::fs::write(dir.path().join("maps/oud-Normal.json"), "{}").unwrap();
        std::fs::create_dir_all(dir.path().join("cuts")).unwrap();
        ["oud.json", "oud-1.wav"].iter().for_each(|f| std::fs::write(dir.path().join("cuts").join(f), "").unwrap());
        move_data(dir.path(), &m);
        assert!(["nieuw.json", "nieuw-1.wav"].iter().all(|f| dir.path().join("cuts").join(f).exists()), "je geknipte klanken gaan mee");
        assert_eq!((names("oud"), names("nieuw")), (None, Some(vec!["Een".to_string()])));
        assert!(dir.path().join("maps/nieuw-Normal.json").exists());
        // Staat er al iets, dan komen ze bij elkaar.
        save("oud", "Twee");
        move_data(dir.path(), &m);
        assert_eq!((names("oud"), names("nieuw")), (None, Some(vec!["Een".to_string(), "Twee".to_string()])));
    }
}
