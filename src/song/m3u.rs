//! Afspeellijsten uitwisselen met andere muziekprogramma's (M3U).

use super::library::Track;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// Een lijst als M3U8-tekst. Wat in de map van de lijst staat krijgt een kort pad, zodat de lijst
/// met de muziek mee kan verhuizen.
pub fn write(tracks: &[&Track], base: &Path) -> String {
    let mut out = String::from("#EXTM3U\r\n");
    for t in tracks {
        let line = |s: String| s.replace(['\r', '\n'], " ");
        out += &format!("#EXTINF:{},{}\r\n", if t.duration > 0.0 { t.duration.round() as i64 } else { -1 }, line(t.display()));
        out += &format!("{}\r\n", t.path.strip_prefix(base).unwrap_or(&t.path).display());
    }
    out
}

/// De bestanden in een M3U, in volgorde. Korte paden horen bij de map waar de lijst in staat.
pub fn read(bytes: &[u8], base: &Path) -> Vec<PathBuf> {
    // Oude lijsten zijn geen UTF-8 maar Windows-tekst.
    let text = match std::str::from_utf8(bytes) {
        Ok(t) => t.to_string(),
        Err(_) => bytes.iter().map(|b| *b as char).collect(),
    };
    text.trim_start_matches('\u{feff}')
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#') && !l.starts_with("http://") && !l.starts_with("https://"))
        .map(|l| base.join(l.replace('/', "\\")))
        .collect()
}

/// Welke liedjes uit de bibliotheek zijn dat? Eerst op pad, en anders op bestandsnaam (als er maar
/// één zo heet). Geeft ook hoeveel er niet gevonden zijn.
pub fn find(files: &[PathBuf], tracks: &[Track]) -> (Vec<PathBuf>, usize) {
    let lower = |p: &Path| p.to_string_lossy().to_lowercase();
    let name = |p: &Path| p.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default();
    let by_path: HashMap<String, &Track> = tracks.iter().map(|t| (lower(&t.path), t)).collect();
    let mut by_name: HashMap<String, Vec<&Track>> = HashMap::new();
    for t in tracks {
        by_name.entry(name(&t.path)).or_default().push(t);
    }
    let (mut out, mut missing) = (Vec::new(), 0);
    for f in files {
        let hit = by_path.get(&lower(f)).copied().or_else(|| match by_name.get(&name(f)).map(Vec::as_slice) {
            Some([t]) => Some(*t),
            _ => None,
        });
        match hit {
            Some(t) if !out.contains(&t.path) => out.push(t.path.clone()),
            Some(_) => {}
            None => missing += 1,
        }
    }
    (out, missing)
}

pub fn is_playlist(p: &Path) -> bool {
    p.extension().is_some_and(|e| e.eq_ignore_ascii_case("m3u") || e.eq_ignore_ascii_case("m3u8"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn track(path: &str) -> Track {
        Track { path: PathBuf::from(path), title: "Titel".into(), artist: "Artiest".into(), duration: 61.4, size: 0, mtime: 0, bpm: None, art: None }
    }

    #[test]
    fn a_list_survives_writing_and_reading() {
        let all = [track(r"D:\muziek\a\Één.mp3"), track(r"E:\elders\twee.flac")];
        let base = Path::new(r"D:\muziek");
        let text = write(&all.iter().collect::<Vec<_>>(), base);
        assert!(text.contains("#EXTINF:61,") && text.contains("\r\na\\Één.mp3\r\n"));
        let files = read(text.as_bytes(), base);
        assert_eq!(find(&files, &all), (all.iter().map(|t| t.path.clone()).collect(), 0));
    }

    #[test]
    fn foreign_lists_are_matched_by_file_name_without_guessing() {
        let all = [track(r"D:\muziek\x.mp3"), track(r"D:\muziek\1\dubbel.mp3"), track(r"D:\muziek\2\dubbel.mp3")];
        let files = read("\u{feff}#EXTM3U\n../Music/X.MP3\n\nhttps://radio.example/live\nC:/oud/dubbel.mp3\nx.mp3\n".as_bytes(), Path::new(r"C:\lijst"));
        assert_eq!(files.len(), 3);
        assert_eq!(find(&files, &all), (vec![all[0].path.clone()], 1));
        // Oude Windows-tekst.
        assert_eq!(read(b"caf\xe9.mp3", Path::new(r"D:\")), [PathBuf::from(r"D:\café.mp3")]);
    }
}
