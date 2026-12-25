//! Muziekbibliotheek: mappen doorzoeken, titels/artiesten lezen, zoeken. Wordt bewaard zodat
//! opnieuw opstarten met 2000+ liedjes direct gaat.

use crate::audio::is_audio_file;
use crate::util;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Track {
    pub path: PathBuf,
    pub title: String,
    pub artist: String,
    /// Seconden (0 als onbekend).
    pub duration: f64,
    pub size: u64,
    pub mtime: u64,
    /// Bekend tempo als het liedje al geanalyseerd is.
    #[serde(default)]
    pub bpm: Option<f32>,
    /// Hoesje uit een naamdatabase naast de map.
    #[serde(default)]
    pub art: Option<PathBuf>,
}

impl Track {
    pub fn display(&self) -> String {
        if self.artist.is_empty() { self.title.clone() } else { format!("{} – {}", self.artist, self.title) }
    }

    /// Sleutel waaronder analyses, covers en losse sporen bewaard worden (zonder het bestand te openen).
    pub fn key(&self) -> String {
        crate::util::key_from(&self.path, self.size, self.mtime)
    }

    /// Nog geen artiest bekend (geen tags, geen database, niet zelf benoemd).
    pub fn unnamed(&self) -> bool {
        self.artist.trim().is_empty()
    }

    /// De code in een titel die PadPlay zelf verzon ("Naamloos liedje · 085a20").
    pub fn nameless_code(&self) -> Option<&str> {
        NAMELESS.iter().find_map(|n| self.title.strip_prefix(n))
    }

    fn search_text(&self) -> String {
        format!("{} {} {}", self.title, self.artist, self.path.file_name().map(|f| f.to_string_lossy()).unwrap_or_default()).to_lowercase()
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Library {
    pub folders: Vec<PathBuf>,
    /// Losse bestanden die erin gesleept zijn.
    #[serde(default)]
    pub extra_files: Vec<PathBuf>,
    pub tracks: Vec<Track>,
    /// Liedjes die er eerst wel waren. Duiken ze ergens anders op, dan horen hun covers er weer bij.
    #[serde(default)]
    pub gone: Vec<Track>,
}

/// Voortgang van een scan (gedeeld met de interface).
#[derive(Clone, Default)]
pub struct ScanProgress {
    pub found: Arc<AtomicUsize>,
    pub done: Arc<AtomicUsize>,
    pub cancel: Arc<AtomicBool>,
}

fn file_stamp(path: &Path) -> (u64, u64) {
    let meta = std::fs::metadata(path).ok();
    let size = meta.as_ref().map(|m| m.len()).unwrap_or(0);
    let mtime = meta.and_then(|m| m.modified().ok()).and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_secs()).unwrap_or(0);
    (size, mtime)
}

/// Lees titel, artiest en duur. Valt terug op de bestandsnaam ("Artiest - Titel").
pub fn read_track(path: &Path) -> Track {
    use lofty::prelude::*;
    let (size, mtime) = file_stamp(path);
    let stem = path.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
    let (mut artist, mut title) = split_name(&stem);
    let mut duration = 0.0;
    let opts = lofty::config::ParseOptions::new().read_cover_art(false);
    if let Ok(tagged) = lofty::probe::Probe::open(path).and_then(|p| p.options(opts).read()) {
        duration = tagged.properties().duration().as_secs_f64();
        if let Some(tag) = tagged.primary_tag().or_else(|| tagged.first_tag()) {
            if let Some(t) = tag.title() {
                let t = t.trim();
                if !t.is_empty() {
                    title = t.to_string();
                }
            }
            if let Some(a) = tag.artist() {
                let a = a.trim();
                if !a.is_empty() {
                    artist = a.to_string();
                }
            }
        }
    }
    Track { path: path.to_path_buf(), title, artist, duration, size, mtime, bpm: None, art: None }
}

/// Namen uit een database naast de map toepassen (voor bestanden als `085a20…de2c.mp3`).
fn apply_names(tracks: &mut [Track], folders: &[PathBuf]) {
    let sets = super::names::for_folders(folders);
    if sets.is_empty() {
        return;
    }
    for t in tracks.iter_mut() {
        let Some(file) = t.path.file_name().map(|f| f.to_string_lossy().to_lowercase()) else { continue };
        if let Some(info) = sets.iter().filter(|(f, _)| t.path.starts_with(f)).find_map(|(_, n)| n.get(&file)) {
            t.title = info.title.clone();
            t.artist = info.artist.clone();
            t.art = info.art.clone();
        }
    }
}

/// Namen die je zelf in PadPlay geeft: bestandsnaam (kleine letters) → (titel, artiest).
/// Ze winnen van tags en databases en blijven bewaard als de map opnieuw gescand wordt.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct OwnNames(pub HashMap<String, (String, String)>);

impl OwnNames {
    fn path() -> PathBuf {
        util::data_dir().join("names.json")
    }

    pub fn load() -> Self {
        util::load_kept(&Self::path(), t!("Namen", "Names")).unwrap_or_default()
    }

    pub fn save(&self) {
        util::save_kept(&Self::path(), self, t!("Namen", "Names"));
    }

    fn key(p: &Path) -> Option<String> {
        p.file_name().map(|f| f.to_string_lossy().to_lowercase())
    }

    pub fn set(&mut self, p: &Path, title: &str, artist: &str) {
        let Some(k) = Self::key(p) else { return };
        let (title, artist) = (title.trim(), artist.trim());
        if title.is_empty() {
            self.0.remove(&k);
        } else {
            self.0.insert(k, (title.to_string(), artist.to_string()));
        }
    }

    pub fn apply(&self, t: &mut Track) {
        if let Some((title, artist)) = Self::key(&t.path).and_then(|k| self.0.get(&k)) {
            t.title = title.clone();
            t.artist = artist.clone();
        }
    }
}

/// Bestandsnaam die alleen een code is (zoals `085a20…de2c`), geen echte naam.
fn is_code_name(s: &str) -> bool {
    s.len() >= 16 && s.chars().all(|c| c.is_ascii_hexdigit())
}

/// Begin van de titel die PadPlay zelf verzint, in elke taal. Zo wordt hij herkend, ook als hij in de
/// andere taal bewaard is.
const NAMELESS: [&str; 2] = ["Naamloos liedje · ", "Untitled song · "];

/// Een liedje waarvan alleen een code bekend is, krijgt een leesbare titel met het begin van die code.
fn tidy_name(t: &mut Track) {
    if !t.unnamed() {
        return;
    }
    let code = match t.nameless_code() {
        Some(c) => c.to_string(),
        None if is_code_name(t.title.trim()) => t.title.trim()[..6].to_string(),
        None => return,
    };
    t.title = format!("{}{code}", t!(NAMELESS[0], NAMELESS[1]));
}

/// Kijkt op de achtergrond of er liedjes bij komen of verdwijnen in de mappen (ook netwerkschijven).
pub struct Watcher {
    folders: Arc<std::sync::Mutex<Vec<PathBuf>>>,
    reset: Arc<AtomicBool>,
    rx: crossbeam_channel::Receiver<()>,
}

impl Watcher {
    const INTERVAL: std::time::Duration = std::time::Duration::from_secs(3);

    pub fn start(folders: Vec<PathBuf>, wake: impl Fn() + Send + 'static) -> Self {
        let folders = Arc::new(std::sync::Mutex::new(folders));
        let reset = Arc::new(AtomicBool::new(false));
        let (tx, rx) = crossbeam_channel::bounded(1);
        let (f, r) = (folders.clone(), reset.clone());
        std::thread::Builder::new()
            .name("map-volgen".into())
            .spawn(move || {
                let mut last: Option<u64> = None;
                loop {
                    std::thread::sleep(Self::INTERVAL);
                    if r.swap(false, Ordering::Relaxed) {
                        last = None;
                    }
                    let list = f.lock().map(|l| l.clone()).unwrap_or_default();
                    let fp = fingerprint(&list);
                    if last.is_some_and(|l| l != fp) {
                        if tx.try_send(()).is_err() && tx.is_empty() {
                            break;
                        }
                        wake();
                    }
                    last = Some(fp);
                }
            })
            .ok();
        Self { folders, reset, rx }
    }

    /// Andere mappen volgen (de app scant zelf meteen).
    pub fn set_folders(&self, folders: &[PathBuf]) {
        if let Ok(mut l) = self.folders.lock() {
            *l = folders.to_vec();
        }
        self.reset.store(true, Ordering::Relaxed);
    }

    /// Is er sinds de vorige keer iets veranderd?
    pub fn changed(&self) -> bool {
        self.rx.try_recv().is_ok()
    }
}

/// Vingerafdruk van alle audiobestanden (naam, grootte, tijd) en de naamdatabases.
fn fingerprint(folders: &[PathBuf]) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    for folder in folders {
        folder.hash(&mut h);
        // Weg en leeg zijn twee verschillende dingen.
        std::fs::read_dir(folder).is_ok().hash(&mut h);
        let mut n = 0usize;
        for entry in walkdir::WalkDir::new(folder).follow_links(true).into_iter().filter_map(|e| e.ok()) {
            if entry.file_type().is_file() && is_audio_file(entry.path()) {
                let (size, mtime) =
                    entry.metadata().map(|m| (m.len(), m.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_secs()).unwrap_or(0))).unwrap_or((0, 0));
                entry.path().hash(&mut h);
                size.hash(&mut h);
                mtime.hash(&mut h);
                n += 1;
            }
        }
        n.hash(&mut h);
        super::names::stamp(folder).hash(&mut h);
    }
    h.finish()
}

fn split_name(stem: &str) -> (String, String) {
    for sep in [" - ", " – ", " — "] {
        if let Some((a, t)) = stem.split_once(sep) {
            let (a, t) = (a.trim(), t.trim());
            if !a.is_empty() && !t.is_empty() {
                return (a.to_string(), t.to_string());
            }
        }
    }
    (String::new(), stem.trim().to_string())
}

impl Library {
    pub fn path() -> PathBuf {
        util::data_dir().join("library.json")
    }

    pub fn load() -> Self {
        let mut lib: Self = util::load_kept(&Self::path(), t!("Muziek", "Music")).unwrap_or_default();
        lib.keep_one_folder();
        lib
    }

    pub fn save(&self) {
        util::save_kept(&Self::path(), self, t!("Muziek", "Music"));
    }

    /// De bibliotheek is precies je muziekmap: wat er niet in staat, hoort er niet bij.
    /// Van vroeger meerdere mappen of losse bestanden: alleen de laatst gekoppelde map blijft.
    fn keep_one_folder(&mut self) {
        if self.folders.len() > 1 {
            self.folders.drain(..self.folders.len() - 1);
        }
        if let Some(f) = self.folders.first() {
            let f = f.clone();
            self.extra_files.clear();
            let (keep, away) = std::mem::take(&mut self.tracks).into_iter().partition(|t| t.path.starts_with(&f));
            self.tracks = keep;
            self.gone.extend::<Vec<Track>>(away);
        }
    }

    /// De muziekmap (als er een gekoppeld is).
    pub fn folder(&self) -> Option<&Path> {
        self.folders.first().map(PathBuf::as_path)
    }

    /// Een andere muziekmap koppelen: alleen de liedjes daarin staan nog in de bibliotheek.
    pub fn set_folder(&mut self, dir: PathBuf) {
        self.folders = vec![dir];
        self.keep_one_folder();
    }

    /// Staat dit bestand in de muziekmap (of is er geen map gekoppeld)?
    pub fn allows(&self, path: &Path) -> bool {
        self.folder().is_none_or(|f| path.starts_with(f))
    }

    /// Alle audiobestanden in de mappen + losse bestanden, hergebruikt wat al bekend is.
    pub fn scan(folders: &[PathBuf], extra: &[PathBuf], old: &[Track], progress: &ScanProgress) -> Vec<Track> {
        let mut files: Vec<PathBuf> = Vec::new();
        // Een schijf die er even niet is (netwerk, usb) haalt je bibliotheek niet leeg.
        let mut away: Vec<Track> = Vec::new();
        for folder in folders {
            if std::fs::read_dir(folder).is_err() {
                away.extend(old.iter().filter(|t| t.path.starts_with(folder)).cloned());
                continue;
            }
            for entry in walkdir::WalkDir::new(folder).follow_links(true).into_iter().filter_map(|e| e.ok()) {
                if progress.cancel.load(Ordering::Relaxed) {
                    return old.to_vec();
                }
                if entry.file_type().is_file() && is_audio_file(entry.path()) {
                    files.push(entry.into_path());
                    progress.found.fetch_add(1, Ordering::Relaxed);
                }
            }
        }
        for f in extra {
            if f.is_file() && !files.contains(f) {
                files.push(f.clone());
                progress.found.fetch_add(1, Ordering::Relaxed);
            }
        }
        let known: HashMap<&Path, &Track> = old.iter().map(|t| (t.path.as_path(), t)).collect();
        let mut out = Vec::with_capacity(files.len());
        for f in files {
            if progress.cancel.load(Ordering::Relaxed) {
                return old.to_vec();
            }
            let (size, mtime) = file_stamp(&f);
            match known.get(f.as_path()) {
                Some(t) if t.size == size && t.mtime == mtime => out.push((*t).clone()),
                _ => out.push(read_track(&f)),
            }
            progress.done.fetch_add(1, Ordering::Relaxed);
        }
        apply_names(&mut out, folders);
        out.append(&mut away);
        let own = OwnNames::load();
        for t in out.iter_mut() {
            own.apply(t);
            tidy_name(t);
        }
        out.sort_by(|a, b| a.artist.to_lowercase().cmp(&b.artist.to_lowercase()).then(a.title.to_lowercase().cmp(&b.title.to_lowercase())));
        out.dedup_by(|a, b| a.path == b.path);
        out
    }

    /// Voeg één bestand toe (slepen). Geeft de index terug.
    pub fn add_file(&mut self, path: &Path) -> Option<usize> {
        if !is_audio_file(path) {
            return None;
        }
        if let Some(i) = self.tracks.iter().position(|t| t.path == path) {
            return Some(i);
        }
        // Met een muziekmap komt er niets van buiten die map bij.
        if !self.allows(path) {
            return None;
        }
        self.extra_files.push(path.to_path_buf());
        self.tracks.push(read_track(path));
        Some(self.tracks.len() - 1)
    }

    /// Indices van tracks die bij de zoekterm passen (alle woorden moeten voorkomen).
    pub fn search(&self, query: &str) -> Vec<usize> {
        let words: Vec<String> = query.to_lowercase().split_whitespace().map(String::from).collect();
        if words.is_empty() {
            return (0..self.tracks.len()).collect();
        }
        self.tracks
            .iter()
            .enumerate()
            .filter(|(_, t)| {
                let s = t.search_text();
                words.iter().all(|w| s.contains(w.as_str()))
            })
            .map(|(i, _)| i)
            .collect()
    }

    pub fn find(&self, path: &Path) -> Option<usize> {
        self.tracks.iter().position(|t| t.path == path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn name_splitting() {
        assert_eq!(split_name("Rhodes - Prayer in C"), ("Rhodes".into(), "Prayer in C".into()));
        assert_eq!(split_name("Tiffany"), (String::new(), "Tiffany".into()));
        assert_eq!(split_name("A – B"), ("A".into(), "B".into()));
    }

    fn track(path: &str, title: &str, artist: &str) -> Track {
        Track { path: PathBuf::from(path), title: title.into(), artist: artist.into(), duration: 0.0, size: 0, mtime: 0, bpm: None, art: None }
    }

    #[test]
    fn an_unplugged_drive_or_a_stopped_scan_keeps_the_songs() {
        let dir = tempfile::tempdir().unwrap();
        let (here, away) = (dir.path().join("hier"), dir.path().join("usb"));
        std::fs::create_dir_all(&here).unwrap();
        let old = [track(away.join("a.mp3").to_str().unwrap(), "A", "X"), track(here.join("weg.mp3").to_str().unwrap(), "Weg", "Y")];
        // De usb-stick is er niet: die liedjes blijven. Wat echt weg is uit een map die er wel is, gaat weg.
        let got = Library::scan(&[here.clone(), away.clone()], &[], &old, &ScanProgress::default());
        assert_eq!(got.iter().map(|t| t.path.clone()).collect::<Vec<_>>(), [away.join("a.mp3")]);
        // Halverwege gestopt: de lijst van daarvoor.
        std::fs::write(here.join("nieuw.mp3"), "x").unwrap();
        let stop = ScanProgress::default();
        stop.cancel.store(true, Ordering::Relaxed);
        assert_eq!(Library::scan(&[here], &[], &old, &stop).len(), 2);
    }

    #[test]
    fn only_the_music_folder_is_in_the_library() {
        let mut lib = Library {
            folders: vec![PathBuf::from(r"C:\Music"), PathBuf::from(r"D:\server\audio")],
            extra_files: vec![PathBuf::from(r"E:\los.mp3")],
            tracks: vec![track(r"C:\Music\Phas.mp3", "Phas", ""), track(r"D:\server\audio\abc.mp3", "Lied", "Artiest"), track(r"E:\los.mp3", "Los", "")],
            gone: vec![],
        };
        // Van vroeger twee mappen: de laatst gekoppelde blijft, de rest verdwijnt.
        lib.keep_one_folder();
        assert_eq!(lib.folder(), Some(Path::new(r"D:\server\audio")));
        assert!(lib.extra_files.is_empty());
        assert_eq!(lib.tracks.len(), 1);
        assert!(lib.allows(Path::new(r"D:\server\audio\sub\x.mp3")));
        assert!(!lib.allows(Path::new(r"C:\Music\Phas.mp3")));
        // Een los bestand van buiten de map komt er niet in.
        assert_eq!(lib.add_file(Path::new(r"C:\Music\Phas.mp3")), None);
        lib.set_folder(PathBuf::from(r"C:\Music"));
        assert!(lib.tracks.is_empty() && lib.folders.len() == 1);
    }

    #[test]
    fn code_names_get_a_readable_title_and_own_names_win() {
        let mut t = track(r"D:\a\0024430e16a2a7fa0fdff7a72a0121bb.mp3", "0024430e16a2a7fa0fdff7a72a0121bb", "");
        tidy_name(&mut t);
        assert_eq!(t.title, "Naamloos liedje · 002443");
        // De verzonnen titel volgt de taal, een echte titel nooit.
        crate::i18n::set(crate::i18n::Language::English);
        tidy_name(&mut t);
        assert_eq!(t.title, "Untitled song · 002443");
        crate::i18n::set(crate::i18n::Language::Dutch);
        tidy_name(&mut t);
        assert_eq!(t.title, "Naamloos liedje · 002443");
        assert!(t.unnamed());
        let mut own = OwnNames::default();
        own.set(&t.path, " Parano ", "DDB");
        own.apply(&mut t);
        assert_eq!((t.title.as_str(), t.artist.as_str()), ("Parano", "DDB"));
        assert!(!t.unnamed());
        // Gewone titels blijven zoals ze zijn.
        let mut n = track(r"D:\a\Tiffany.wav", "Tiffany", "");
        tidy_name(&mut n);
        assert_eq!(n.title, "Tiffany");
        // Lege titel = eigen naam weer weg.
        own.set(&t.path, "", "");
        assert!(own.0.is_empty());
    }

    #[test]
    fn scan_and_search() {
        let dir = std::env::temp_dir().join(format!("padplay-lib-test-{}", std::process::id()));
        let sub = dir.join("sub");
        std::fs::create_dir_all(&sub).unwrap();
        let audio = crate::audio::AudioData { samples: vec![0.0; 44100 * 2], sample_rate: 44100 };
        crate::audio::decode::write_wav(&dir.join("Artiest - Mooi Lied.wav"), &audio).unwrap();
        crate::audio::decode::write_wav(&sub.join("Ander.wav"), &audio).unwrap();
        std::fs::write(dir.join("notities.txt"), b"x").unwrap();
        let p = ScanProgress::default();
        let tracks = Library::scan(std::slice::from_ref(&dir), &[], &[], &p);
        assert_eq!(tracks.len(), 2);
        assert!((tracks.iter().find(|t| t.title == "Mooi Lied").unwrap().duration - 1.0).abs() < 0.05);
        let lib = Library { folders: vec![dir.clone()], extra_files: vec![], tracks, gone: vec![] };
        assert_eq!(lib.search("mooi artiest").len(), 1);
        assert_eq!(lib.search("").len(), 2);
        assert_eq!(lib.search("bestaatniet").len(), 0);
        // Tweede scan hergebruikt de gegevens.
        let again = Library::scan(std::slice::from_ref(&dir), &[], &lib.tracks, &p);
        assert_eq!(again, lib.tracks);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
