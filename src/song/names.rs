//! Namen voor liedjes waarvan de bestandsnaam niets zegt (zoals `085a20…de2c.mp3`).
//! PadPlay zoekt in de map, of tot twee mappen erboven, een SQLite-database met de tabellen
//! `assets(path, track_id)` en `tracks(id, title, artist, artwork)`, zoals een muziekserver
//! die bijhoudt. De database wordt alleen gelezen, nooit aangepast.

use rusqlite::{Connection, OpenFlags};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct NameInfo {
    pub title: String,
    pub artist: String,
    /// Hoesje dat al naast de database staat (map `art`).
    pub art: Option<PathBuf>,
}

/// Bestandsnaam (kleine letters) → naam.
pub type Names = HashMap<String, NameInfo>;

const DB_EXTENSIONS: [&str; 3] = ["db", "sqlite", "sqlite3"];

fn is_db(p: &Path) -> bool {
    p.extension().map(|e| e.to_string_lossy().to_lowercase()).is_some_and(|e| DB_EXTENSIONS.contains(&e.as_str()))
}

fn mtime(p: &Path) -> u64 {
    std::fs::metadata(p)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Mappen waarin naar een database gezocht wordt: de map zelf en twee erboven.
pub fn search_dirs(folder: &Path) -> Vec<PathBuf> {
    folder.ancestors().take(3).map(Path::to_path_buf).collect()
}

/// Stempel van alle databases bij deze map (verandert als er iets aan de namen verandert).
pub fn stamp(folder: &Path) -> u64 {
    let mut s = 0u64;
    for d in search_dirs(folder) {
        let Ok(rd) = std::fs::read_dir(&d) else { continue };
        for e in rd.flatten() {
            let p = e.path();
            let wal = p.to_string_lossy().ends_with("-wal");
            if is_db(&p) || wal {
                let len = e.metadata().map(|m| m.len()).unwrap_or(0);
                s = s.wrapping_mul(31).wrapping_add(mtime(&p) ^ len.rotate_left(17));
            }
        }
    }
    s
}

/// Percent-codering voor een `file:`-URI.
fn file_uri(p: &Path) -> String {
    let mut out = String::from("file:///");
    for ch in p.to_string_lossy().replace('\\', "/").trim_start_matches('/').chars() {
        match ch {
            ' ' => out.push_str("%20"),
            '%' => out.push_str("%25"),
            '#' => out.push_str("%23"),
            '?' => out.push_str("%3F"),
            c => out.push(c),
        }
    }
    out
}

fn open(p: &Path) -> Option<Connection> {
    let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX | OpenFlags::SQLITE_OPEN_URI;
    if let Ok(c) = Connection::open_with_flags(p, flags)
        && c.query_row("select count(*) from sqlite_master", [], |r| r.get::<_, i64>(0)).is_ok()
    {
        return Some(c);
    }
    // In gebruik of op een netwerkschijf: lezen zonder vergrendeling.
    Connection::open_with_flags(format!("{}?immutable=1", file_uri(p)), flags).ok()
}

fn has_name_tables(c: &Connection) -> bool {
    c.query_row("select count(*) from sqlite_master where type='table' and name in ('assets','tracks')", [], |r| r.get::<_, i64>(0))
        .is_ok_and(|n| n == 2)
}

/// De nieuwste geschikte database, zo dicht mogelijk bij de map.
pub fn find_db(folder: &Path) -> Option<PathBuf> {
    find_dbs(folder).into_iter().next()
}

/// Alle geschikte databases in de dichtstbijzijnde map die er een heeft, nieuwste eerst
/// (bijvoorbeeld de database van de muziekserver én een verse kopie van de server).
pub fn find_dbs(folder: &Path) -> Vec<PathBuf> {
    for d in search_dirs(folder) {
        let Ok(rd) = std::fs::read_dir(&d) else { continue };
        let mut cands: Vec<(u64, PathBuf)> = rd.flatten().map(|e| e.path()).filter(|p| p.is_file() && is_db(p)).map(|p| (mtime(&p), p)).collect();
        cands.sort_by_key(|c| std::cmp::Reverse(c.0));
        let found: Vec<PathBuf> = cands.into_iter().map(|c| c.1).filter(|p| open(p).is_some_and(|c| has_name_tables(&c))).collect();
        if !found.is_empty() {
            return found;
        }
    }
    Vec::new()
}

/// Namen uit meerdere databases samenvoegen: de eerste (nieuwste) wint, de rest vult aan
/// (ook een hoesje dat alleen een oudere database kent).
pub fn merge(sets: impl IntoIterator<Item = Names>) -> Names {
    let mut out = Names::new();
    for set in sets {
        for (file, info) in set {
            match out.get_mut(&file) {
                Some(have) => {
                    if have.art.is_none() {
                        have.art = info.art;
                    }
                    if have.artist.is_empty() {
                        have.artist = info.artist;
                    }
                }
                None => {
                    out.insert(file, info);
                }
            }
        }
    }
    out
}

/// Laatste deel van een pad of url, zonder `?…`.
fn last_segment(s: &str) -> &str {
    let s = s.split(['?', '#']).next().unwrap_or(s);
    s.rsplit(['/', '\\']).next().unwrap_or(s)
}

/// Alle namen uit een database.
pub fn load(db: &Path) -> Names {
    let mut out = Names::new();
    let Some(c) = open(db) else { return out };
    let art_dir = db.parent().map(|d| d.join("art"));
    let Ok(mut st) = c.prepare("select a.path, t.title, t.artist, t.artwork from assets a join tracks t on t.id = a.track_id") else {
        return out;
    };
    let rows = st.query_map([], |r| {
        Ok((r.get::<_, String>(0)?, r.get::<_, Option<String>>(1)?, r.get::<_, Option<String>>(2)?, r.get::<_, Option<String>>(3)?))
    });
    let Ok(rows) = rows else { return out };
    for (path, title, artist, artwork) in rows.flatten() {
        let file = last_segment(&path).to_lowercase();
        let title = title.unwrap_or_default().trim().to_string();
        if file.is_empty() || title.is_empty() {
            continue;
        }
        let art = artwork.as_deref().map(last_segment).filter(|id| !id.is_empty()).and_then(|id| {
            let dir = art_dir.as_ref()?;
            [format!("{id}-320.jpg"), format!("{id}-src.jpg"), format!("{id}-128.jpg"), format!("{id}.jpg")].into_iter().map(|n| dir.join(n)).find(|p| p.is_file())
        });
        out.insert(file, NameInfo { title, artist: artist.unwrap_or_default().trim().to_string(), art });
    }
    out
}

/// Namen voor alle mappen (alle databases bij een map samengevoegd, nieuwste eerst).
pub fn for_folders(folders: &[PathBuf]) -> Vec<(PathBuf, Names)> {
    let mut out = Vec::new();
    for f in folders {
        let dbs = find_dbs(f);
        if dbs.is_empty() {
            continue;
        }
        out.push((f.clone(), merge(dbs.iter().map(|db| load(db)))));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_from_database() {
        let dir = std::env::temp_dir().join(format!("padplay-names-{}", std::process::id()));
        let audio = dir.join("audio");
        std::fs::create_dir_all(audio.join("x")).unwrap();
        std::fs::create_dir_all(dir.join("art")).unwrap();
        std::fs::write(dir.join("art").join("abc123-320.jpg"), b"jpg").unwrap();
        let db = dir.join("muziek.db");
        {
            let c = Connection::open(&db).unwrap();
            c.execute_batch(
                "create table tracks (id text primary key, title text not null, artist text not null, artwork text);
                 create table assets (track_id text primary key, path text not null);
                 insert into tracks values ('t1', 'Forever Young', 'Alphaville', 'https://img.example/image/abc123');
                 insert into tracks values ('t2', '2002', 'Anne-Marie', null);
                 insert into assets values ('t1', 'F00D.mp3');
                 insert into assets values ('t2', 'sub/beef.mp3');",
            )
            .unwrap();
        }
        // Gevonden vanuit een submap van de audiomap (twee niveaus omhoog).
        assert_eq!(find_db(&audio.join("x")), Some(db.clone()));
        let names = load(&db);
        let a = &names["f00d.mp3"];
        assert_eq!((a.title.as_str(), a.artist.as_str()), ("Forever Young", "Alphaville"));
        assert_eq!(a.art, Some(dir.join("art").join("abc123-320.jpg")));
        assert_eq!(names["beef.mp3"].title, "2002");
        assert_eq!(names["beef.mp3"].art, None);
        assert_ne!(stamp(&audio), 0);
        assert!(file_uri(Path::new(r"C:\a b\c#.db")).starts_with("file:///C:/a%20b/c%23.db"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn newest_database_wins_and_older_ones_fill_gaps() {
        let info = |t: &str, a: &str, art: Option<&str>| NameInfo { title: t.into(), artist: a.into(), art: art.map(PathBuf::from) };
        let newest: Names = [("a.mp3".to_string(), info("Nieuw", "X", None)), ("b.mp3".to_string(), info("Alleen nieuw", "Y", None))].into();
        let older: Names = [("a.mp3".to_string(), info("Oud", "Z", Some("a.jpg"))), ("c.mp3".to_string(), info("Alleen oud", "W", None))].into();
        let m = merge([newest, older]);
        assert_eq!(m.len(), 3);
        assert_eq!(m["a.mp3"].title, "Nieuw");
        assert_eq!(m["a.mp3"].art, Some(PathBuf::from("a.jpg")), "hoesje uit de oudere database");
        assert_eq!(m["c.mp3"].title, "Alleen oud");
    }
}
