//! Wat er misging als PadPlay vastloopt. Het venster heeft geen console, dus zonder dit verdwijnt
//! een fout spoorloos. Het rapport blijft op deze computer.

use crate::util;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

/// Zoveel rapporten blijven bewaard.
const KEEP: usize = 10;
const MARK: &str = "nieuw";

pub fn dir() -> PathBuf {
    util::data_dir().join("fouten")
}

/// Vanaf nu elke fout opschrijven.
pub fn watch() {
    let main = std::thread::current().id();
    let before = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        // Een fout tijdens het opschrijven mag niet opnieuw hier uitkomen.
        static BUSY: AtomicBool = AtomicBool::new(false);
        if !BUSY.swap(true, Ordering::SeqCst) {
            let thread = std::thread::current();
            let text = format!(
                "PadPlay {}\n{}\nthread: {}\n\n{info}\n\n{}\n",
                env!("CARGO_PKG_VERSION"),
                crate::backup::Moment::now().text(),
                thread.name().unwrap_or("naamloos"),
                std::backtrace::Backtrace::force_capture()
            );
            // Alleen op de hoofdthread stopt daarmee ook de app.
            let _ = write(&dir(), &text, thread.id() == main);
            BUSY.store(false, Ordering::SeqCst);
        }
        before(info);
    }));
}

fn write(dir: &Path, text: &str, stopped: bool) -> std::io::Result<PathBuf> {
    std::fs::create_dir_all(dir)?;
    let n = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis()).unwrap_or(0);
    let path = dir.join(format!("fout-{n}.txt"));
    std::fs::write(&path, text)?;
    if stopped {
        std::fs::write(dir.join(MARK), "")?;
    }
    let mut old = reports(dir);
    // De naam begint met de tijd: op naam is ook op volgorde.
    old.sort();
    for p in old.iter().take(old.len().saturating_sub(KEEP)) {
        let _ = std::fs::remove_file(p);
    }
    Ok(path)
}

fn reports(dir: &Path) -> Vec<PathBuf> {
    std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.file_name().is_some_and(|n| n.to_string_lossy().starts_with("fout-"))).collect()
}

pub fn any() -> bool {
    !reports(&dir()).is_empty()
}

/// Is PadPlay de vorige keer vastgelopen? (Eén keer waar.)
pub fn take_news() -> bool {
    std::fs::remove_file(dir().join(MARK)).is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_newest_reports_stay() {
        let d = tempfile::tempdir().unwrap();
        for i in 0..14 {
            std::fs::write(d.path().join(format!("fout-10000000000{i:02}.txt")), "oud").unwrap();
        }
        std::fs::write(d.path().join("iets-anders.txt"), "blijft").unwrap();
        let p = write(d.path(), "nieuw rapport", true).unwrap();
        assert_eq!(reports(d.path()).len(), KEEP);
        assert_eq!(std::fs::read_to_string(p).unwrap(), "nieuw rapport");
        assert!(d.path().join(MARK).exists() && d.path().join("iets-anders.txt").exists());
    }
}
