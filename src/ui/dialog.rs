//! Vragen om bestanden en mappen. In het venster van de AI gaat er nooit een venster van Windows
//! open: bewaren gaat naar zijn eigen map, en openen kan alleen wat hij vooraf klaarzette.

use crate::util;
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// Bestanden die de AI klaarzette voor de volgende vraag.
static READY: Mutex<VecDeque<PathBuf>> = Mutex::new(VecDeque::new());
/// Waar het laatst om gevraagd werd, en wat het antwoord was.
static ASKED: Mutex<Option<String>> = Mutex::new(None);

pub fn prepare(files: Vec<PathBuf>) {
    let mut r = READY.lock().unwrap_or_else(|e| e.into_inner());
    r.clear();
    r.extend(files);
}

pub fn take_asked() -> Option<String> {
    ASKED.lock().unwrap_or_else(|e| e.into_inner()).take()
}

fn told(text: String) {
    *ASKED.lock().unwrap_or_else(|e| e.into_inner()) = Some(text);
}

fn prepared(title: &str) -> Vec<PathBuf> {
    let files: Vec<PathBuf> = READY.lock().unwrap_or_else(|e| e.into_inner()).drain(..).collect();
    told(match files.len() {
        0 => format!("The app asked for a file ('{title}'), but none was prepared. Use action 'files' first, then click again."),
        n => format!("The app asked for a file ('{title}') and got the {n} prepared file(s)."),
    });
    files
}

fn dialog(title: &str, kinds: &[(&str, &[&str])]) -> rfd::FileDialog {
    kinds.iter().fold(rfd::FileDialog::new().set_title(title), |d, (label, ext)| d.add_filter(*label, ext))
}

/// Vragen waar een bestand heen moet.
pub fn save(title: &str, name: &str, kinds: &[(&str, &str)]) -> Option<PathBuf> {
    if util::ai_home().is_some() {
        let to = crate::mcp::free_export(name);
        told(format!("Saved to {}", to.display()));
        return Some(to);
    }
    kinds.iter().fold(rfd::FileDialog::new().set_title(title).set_file_name(name), |d, (label, ext)| d.add_filter(*label, &[ext])).save_file()
}

pub fn open(title: &str, kinds: &[(&str, &[&str])]) -> Option<PathBuf> {
    open_from(title, kinds, None)
}

pub fn open_from(title: &str, kinds: &[(&str, &[&str])], dir: Option<&Path>) -> Option<PathBuf> {
    if util::ai_home().is_some() {
        return prepared(title).into_iter().next();
    }
    let d = dialog(title, kinds);
    match dir.filter(|d| d.is_dir()) {
        Some(dir) => d.set_directory(dir),
        None => d,
    }
    .pick_file()
}

pub fn open_many(title: &str, kinds: &[(&str, &[&str])]) -> Option<Vec<PathBuf>> {
    if util::ai_home().is_some() {
        return Some(prepared(title)).filter(|f| !f.is_empty());
    }
    dialog(title, kinds).pick_files()
}

pub fn folder(title: &str, dir: Option<&Path>) -> Option<PathBuf> {
    if util::ai_home().is_some() {
        return prepared(title).into_iter().find(|p| p.is_dir());
    }
    let d = rfd::FileDialog::new().set_title(title);
    match dir {
        Some(dir) => d.set_directory(dir),
        None => d,
    }
    .pick_folder()
}

/// Een map in de verkenner openen.
pub fn show_folder(dir: &Path) {
    if util::ai_home().is_some() {
        return told(format!("Folder: {}", dir.display()));
    }
    let _ = std::process::Command::new("explorer").arg(dir).spawn();
}

/// Een bestand in de verkenner aanwijzen.
pub fn reveal(path: &Path) {
    if util::ai_home().is_some() {
        return told(format!("File: {}", path.display()));
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let _ = std::process::Command::new("explorer").raw_arg(format!("/select,\"{}\"", path.display())).spawn();
    }
}
