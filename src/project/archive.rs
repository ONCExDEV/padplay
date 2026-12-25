//! Veilig uitpakken van een gedownload project (ZIP).
//!
//! Bescherming tegen: paden buiten de doelmap (`../`, absolute paden), symlinks,
//! zip-bommen (opgegeven grootte, echte grootte én compressieverhouding worden gecontroleerd),
//! te veel bestanden, macOS-rommel (`__MACOSX`, `._*`, `.DS_Store`).

use super::limits::Limits;
use anyhow::{Context, bail};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

#[derive(Debug, Default)]
pub struct Extracted {
    pub files: usize,
    pub bytes: u64,
    /// Overgeslagen onderdelen met reden (getoond in de diagnose).
    pub skipped: Vec<String>,
}

fn is_junk(name: &str) -> bool {
    let lower = name.replace('\\', "/").to_ascii_lowercase();
    lower.starts_with("__macosx/") || lower.contains("/__macosx/") || lower.rsplit('/').next().is_some_and(|f| f.starts_with("._") || f == ".ds_store" || f == "thumbs.db")
}

/// Pak `zip` uit in `dest` (moet een nieuwe, lege map zijn). `progress` krijgt 0..1.
pub fn extract_zip(zip: &Path, dest: &Path, limits: &Limits, cancel: &AtomicBool, progress: &mut dyn FnMut(f32)) -> anyhow::Result<Extracted> {
    let file = std::fs::File::open(zip).with_context(|| tf!("kan {} niet openen", "cannot open {}", zip.display()))?;
    let mut archive = zip::ZipArchive::new(std::io::BufReader::new(file)).context(t!("dit is geen geldig ZIP-bestand", "this is not a valid ZIP file"))?;
    if archive.len() > limits.max_archive_entries {
        bail!(tf!("de ZIP bevat {} bestanden (maximaal {})", "the ZIP has {} files (at most {} allowed)", archive.len(), limits.max_archive_entries));
    }
    std::fs::create_dir_all(dest)?;
    let mut out = Extracted::default();
    let n = archive.len();
    for i in 0..n {
        if cancel.load(Ordering::Relaxed) {
            bail!(super::importer::CANCELLED);
        }
        progress(i as f32 / n.max(1) as f32);
        let mut entry = archive.by_index(i).with_context(|| tf!("onderdeel {i} van de ZIP is beschadigd", "item {i} in the ZIP is damaged"))?;
        let name = entry.name().map(|n| n.into_owned()).unwrap_or_else(|_| format!("#{i}"));
        if is_junk(&name) {
            continue;
        }
        if entry.is_symlink() {
            out.skipped.push(tf!("{name}: snelkoppeling overgeslagen", "{name}: shortcut skipped"));
            continue;
        }
        let Some(rel) = entry.enclosed_name() else {
            out.skipped.push(tf!("{name}: pad buiten de projectmap geweigerd", "{name}: path outside the project folder refused"));
            continue;
        };
        if rel.is_absolute() || rel.components().any(|c| !matches!(c, std::path::Component::Normal(_))) {
            out.skipped.push(tf!("{name}: onveilig pad geweigerd", "{name}: unsafe path refused"));
            continue;
        }
        let target = dest.join(&rel);
        if entry.is_dir() {
            std::fs::create_dir_all(&target)?;
            continue;
        }
        let declared = entry.size();
        if declared > limits.max_file_bytes {
            bail!(tf!("{name} is groter dan {} MB", "{name} is larger than {} MB", limits.max_file_bytes / 1_000_000));
        }
        let packed = entry.compressed_size().max(1);
        if declared > 50_000_000 && declared / packed > limits.max_ratio {
            bail!(tf!("{name} pakt verdacht sterk uit (mogelijk een zip-bom); import gestopt", "{name} expands suspiciously (possibly a zip bomb); import stopped"));
        }
        if out.bytes + declared > limits.max_unpacked_bytes {
            bail!(tf!("het project wordt uitgepakt groter dan {} MB", "the unpacked project is larger than {} MB", limits.max_unpacked_bytes / 1_000_000));
        }
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent)?;
        }
        if target.exists() {
            out.skipped.push(tf!("{name}: dubbele naam overgeslagen", "{name}: duplicate name skipped"));
            continue;
        }
        let mut f = std::fs::File::create_new(&target).with_context(|| tf!("kan {} niet schrijven", "cannot write {}", target.display()))?;
        // Niet vertrouwen op de opgegeven grootte: hooguit `declared` bytes lezen.
        let mut limited = (&mut entry).take(declared + 1);
        let mut buf = vec![0u8; 64 * 1024];
        let mut written = 0u64;
        loop {
            let k = limited.read(&mut buf).with_context(|| tf!("{name} is beschadigd", "{name} is damaged"))?;
            if k == 0 {
                break;
            }
            written += k as u64;
            if written > declared {
                drop(f);
                let _ = std::fs::remove_file(&target);
                bail!(tf!("{name} is groter dan opgegeven (beschadigd of zip-bom)", "{name} is larger than stated (damaged or a zip bomb)"));
            }
            f.write_all(&buf[..k])?;
        }
        out.files += 1;
        out.bytes += written;
    }
    progress(1.0);
    Ok(out)
}

/// Relatief pad binnen een map, met `/` (voor opslag en weergave).
pub fn rel_path(base: &Path, p: &Path) -> Option<String> {
    let r = p.strip_prefix(base).ok()?;
    Some(r.components().map(|c| c.as_os_str().to_string_lossy().into_owned()).collect::<Vec<_>>().join("/"))
}

/// Een pad uit een projectbestand (Windows `\` of Mac `/`) veilig binnen `base` oplossen.
/// `None` als het pad uit de map zou ontsnappen.
pub fn resolve_inside(base: &Path, rel: &str) -> Option<PathBuf> {
    let mut out = base.to_path_buf();
    for part in rel.split(['/', '\\']) {
        match part {
            "" | "." => {}
            ".." => return None,
            p if p.contains(':') => return None,
            p => out.push(p),
        }
    }
    (out != base).then_some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use zip::write::SimpleFileOptions;

    fn make_zip(path: &Path, entries: &[(&str, &[u8])]) {
        let f = std::fs::File::create(path).unwrap();
        let mut w = zip::ZipWriter::new(f);
        for (name, data) in entries {
            w.start_file(*name, SimpleFileOptions::default()).unwrap();
            w.write_all(data).unwrap();
        }
        w.finish().unwrap();
    }

    #[test]
    fn extracts_safely_and_skips_junk_and_traversal() {
        let dir = std::env::temp_dir().join(format!("padplay-zip-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let z = dir.join("p.zip");
        make_zip(
            &z,
            &[("Song Project/Song.als", b"als"), ("Song Project/Lights/a1.mid", b"MThd"), ("__MACOSX/Song Project/._Song.als", b"junk"), ("../evil.txt", b"x"), ("Song Project/.DS_Store", b"x")],
        );
        let dest = dir.join("out");
        let cancel = AtomicBool::new(false);
        let r = extract_zip(&z, &dest, &Limits::default(), &cancel, &mut |_| {}).unwrap();
        assert_eq!(r.files, 2);
        assert!(dest.join("Song Project/Lights/a1.mid").is_file());
        assert!(!dir.join("evil.txt").exists());
        assert!(r.skipped.iter().any(|s| s.contains("evil")));
        // Te klein maximum: stopt.
        let small = Limits { max_unpacked_bytes: 3, ..Limits::default() };
        assert!(extract_zip(&z, &dir.join("out2"), &small, &cancel, &mut |_| {}).is_err());
        cancel.store(true, Ordering::Relaxed);
        assert!(extract_zip(&z, &dir.join("out3"), &Limits::default(), &cancel, &mut |_| {}).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn project_paths_stay_inside() {
        let base = Path::new("C:/p");
        assert_eq!(resolve_inside(base, "Samples\\Crop\\a.wav"), Some(base.join("Samples").join("Crop").join("a.wav")));
        assert_eq!(resolve_inside(base, "Lights/a1.mid"), Some(base.join("Lights").join("a1.mid")));
        assert_eq!(resolve_inside(base, "../x.wav"), None);
        assert_eq!(resolve_inside(base, "C:/Windows/x.wav"), None);
        assert_eq!(resolve_inside(base, ""), None);
    }
}
