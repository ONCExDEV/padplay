//! Van gedownload bestand tot opgeslagen project, op een achtergrondthread.
//!
//! ZIP, map of `.als` → veilig uitpakken → hoofd-Live Set kiezen → omzetten → alleen de
//! gebruikte samples kopiëren → opslaan in de projectbibliotheek. Bij een fout of annuleren
//! blijft er niets half achter. Hetzelfde project twee keer importeren geeft het bestaande terug,
//! maar alleen als ook de gebruikte bronbestanden gelijk zijn (zie [`super::cache`]).

use super::ableton::{self, Resolver};
use super::archive::extract_zip;
use super::cache::Fingerprint;
use super::limits::Limits;
use super::model::{CONVERTER_VERSION, Compat};
use super::store;
use super::xml::{self, Doc};
use anyhow::{Context, bail};
use crossbeam_channel::{Receiver, Sender, unbounded};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

pub enum Msg {
    Step(String, f32),
    Done(Result<Outcome, String>),
}

#[derive(Clone, Debug)]
pub struct Outcome {
    pub id: String,
    pub title: String,
    pub status: Compat,
    /// Was al eerder geïmporteerd (niets opnieuw gedaan).
    pub already: bool,
}

pub struct ImportJob {
    pub rx: Receiver<Msg>,
    pub cancel: Arc<AtomicBool>,
    pub source: PathBuf,
    pub step: String,
    pub frac: f32,
}

/// Wat er gesleept werd.
#[derive(Debug, PartialEq, Eq)]
pub enum Detected {
    Zip,
    Als,
    Folder,
    MidiFile,
    MaxDevice,
    Apollo,
    Other,
}

pub fn detect(path: &Path) -> Detected {
    if path.is_dir() {
        return if find_als(path).is_some() { Detected::Folder } else { Detected::Other };
    }
    let ext = path.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
    let mut magic = [0u8; 4];
    let head = std::fs::File::open(path).and_then(|mut f| std::io::Read::read(&mut f, &mut magic)).unwrap_or(0);
    match ext.as_str() {
        "zip" => Detected::Zip,
        "als" => Detected::Als,
        "mid" | "midi" => Detected::MidiFile,
        "amxd" => Detected::MaxDevice,
        "approj" | "apollo" => Detected::Apollo,
        _ if head == 4 && &magic == b"PK\x03\x04" => Detected::Zip,
        _ => Detected::Other,
    }
}

/// Hoort dit bij de projectimport (en niet bij de muziekbibliotheek)?
pub fn is_project_drop(path: &Path) -> bool {
    !matches!(detect(path), Detected::Other)
}

/// De hoofd-Live Set in een map: niet in `Backup/`, zo hoog mogelijk, bij gelijke diepte de grootste.
pub fn find_als(base: &Path) -> Option<PathBuf> {
    let mut best: Option<(usize, u64, PathBuf)> = None;
    for e in walkdir::WalkDir::new(base).max_depth(6).follow_links(false).into_iter().filter_map(|e| e.ok()).take(50_000) {
        let p = e.path();
        if !e.file_type().is_file() || !p.extension().is_some_and(|x| x.eq_ignore_ascii_case("als")) {
            continue;
        }
        if p.file_name().is_some_and(|n| n.to_string_lossy().starts_with("._")) {
            continue;
        }
        let rel = p.strip_prefix(base).unwrap_or(p);
        if rel.components().any(|c| {
            let s = c.as_os_str().to_string_lossy().to_ascii_lowercase();
            s == "backup" || s == "__macosx"
        }) {
            continue;
        }
        let depth = rel.components().count();
        let size = e.metadata().map(|m| m.len()).unwrap_or(0);
        let better = match &best {
            None => true,
            Some((d, s, _)) => depth < *d || (depth == *d && size > *s),
        };
        if better {
            best = Some((depth, size, p.to_path_buf()));
        }
    }
    best.map(|b| b.2)
}

/// Tijdelijke map die zichzelf opruimt (ook bij een fout of annuleren).
struct TempDir(PathBuf);

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

pub fn start(path: PathBuf) -> ImportJob {
    let (tx, rx) = unbounded();
    let cancel = Arc::new(AtomicBool::new(false));
    let c = cancel.clone();
    let src = path.clone();
    let _ = std::thread::Builder::new().name("project-import".into()).spawn(move || {
        let result = run(&src, &store::root(), &Limits::default(), &c, &tx).map_err(|e| format!("{e:#}"));
        let _ = tx.send(Msg::Done(result));
    });
    ImportJob { rx, cancel, source: path, step: "Voorbereiden…".into(), frac: 0.0 }
}

fn step(tx: &Sender<Msg>, text: &str, frac: f32) {
    let _ = tx.send(Msg::Step(text.into(), frac));
}

/// De hele import naar `library` (de map met projecten).
pub fn run(path: &Path, library: &Path, limits: &Limits, cancel: &AtomicBool, tx: &Sender<Msg>) -> anyhow::Result<Outcome> {
    let kind = detect(path);
    match kind {
        Detected::MidiFile => bail!("Een los MIDI-bestand is een lichtbestand zonder geluid. Sleep het hele project (ZIP, map of .als) erin."),
        Detected::MaxDevice => bail!("Dit is een Max for Live-device, geen project. PadPlay voert geen devices uit; sleep het project zelf erin."),
        Detected::Apollo => bail!("Apollo-projecten worden nog niet ondersteund."),
        Detected::Other => bail!("Dit bestand wordt niet herkend als Launchpad-project (verwacht: ZIP, map of .als)."),
        _ => {}
    }
    std::fs::create_dir_all(library)?;
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
    let tmp = TempDir(library.join(format!(".import-{}-{nanos}", std::process::id())));
    std::fs::create_dir_all(&tmp.0)?;
    let check = || -> anyhow::Result<()> {
        if cancel.load(Ordering::Relaxed) {
            bail!("geannuleerd");
        }
        Ok(())
    };

    // 1. Bronmap bepalen.
    let search_base = match kind {
        Detected::Zip => {
            step(tx, "ZIP veilig uitpakken…", 0.02);
            let out = tmp.0.join("src");
            let ex = extract_zip(path, &out, limits, cancel, &mut |f| step(tx, "ZIP veilig uitpakken…", 0.02 + f * 0.38))?;
            if ex.files == 0 {
                bail!("de ZIP is leeg");
            }
            out
        }
        Detected::Als => path.parent().context("ongeldig pad")?.to_path_buf(),
        _ => path.to_path_buf(),
    };
    check()?;
    let als = if kind == Detected::Als { path.to_path_buf() } else { find_als(&search_base).context("geen Ableton Live Set (.als) gevonden in het project")? };
    let project_dir = als.parent().context("ongeldig pad")?.to_path_buf();

    // 2. Live Set lezen.
    step(tx, "Live Set lezen…", 0.42);
    let size = std::fs::metadata(&als)?.len();
    if size > limits.max_xml_bytes {
        bail!("de Live Set is te groot");
    }
    let bytes = std::fs::read(&als).context("kan de Live Set niet lezen")?;
    // De hash van de Set is de identiteit (de map in de bibliotheek); of het eerdere resultaat
    // nog klopt, bepaalt de vingerafdruk hieronder.
    let id = format!("{:016x}", crate::util::fnv1a(&bytes));
    let als_name = als.file_name().map(|f| f.to_string_lossy().into_owned()).unwrap_or_default();
    let xml_bytes = if xml::is_gzip(&bytes) { xml::gunzip(&bytes, limits.max_xml_bytes)? } else { bytes.clone() };
    check()?;
    let doc = Doc::parse(&xml_bytes, limits)?;
    drop(xml_bytes);
    check()?;

    // 3. Omzetten.
    step(tx, "Project omzetten…", 0.55);
    let resolver = Resolver::new(&project_dir);
    let conv = ableton::convert(&doc, &resolver, limits, &als_name)?;
    drop(doc);
    check()?;

    // Eerder resultaat alleen hergebruiken als Set, converter en alle opgezochte bestanden
    // (gevonden, ontbrekend, inhoud) precies overeenkomen.
    step(tx, "Bronbestanden controleren…", 0.58);
    let fingerprint = Fingerprint::build(&bytes, CONVERTER_VERSION, &resolver, cancel)?;
    drop(bytes);
    let existing = library.join(&id);
    if existing.join("project.json").is_file()
        && let Some(s) = crate::util::load_json::<store::Summary>(&existing.join("summary.json"))
        && s.meta.converter >= CONVERTER_VERSION
        && fingerprint.matches(Fingerprint::load(&existing).as_ref())
    {
        return Ok(Outcome { id, title: s.meta.title, status: s.status, already: true });
    }

    // 4. Gebruikte samples kopiëren.
    let stage = tmp.0.join("project");
    std::fs::create_dir_all(&stage)?;
    let total = conv.assets.len().max(1);
    let mut bytes_copied = 0u64;
    for (i, a) in conv.assets.iter().enumerate() {
        check()?;
        step(tx, &format!("Samples kopiëren ({}/{})…", i + 1, conv.assets.len()), 0.6 + 0.35 * i as f32 / total as f32);
        let len = std::fs::metadata(&a.source).map(|m| m.len()).unwrap_or(0);
        if len > limits.max_file_bytes {
            bail!("{} is te groot", a.source.display());
        }
        bytes_copied += len;
        if bytes_copied > limits.max_unpacked_bytes {
            bail!("de samples zijn samen te groot");
        }
        let dest = super::archive::resolve_inside(&stage, &a.dest).context("ongeldig doelpad")?;
        if let Some(parent) = dest.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::copy(&a.source, &dest).with_context(|| format!("kan {} niet kopiëren", a.source.display()))?;
    }

    // 5. Opslaan.
    step(tx, "Opslaan…", 0.97);
    let mut project = conv.project;
    project.id = id.clone();
    project.meta.source_file = path.file_name().map(|f| f.to_string_lossy().into_owned()).unwrap_or_default();
    project.meta.imported_at = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    project.meta.asset_bytes = bytes_copied;
    project.meta.converter = CONVERTER_VERSION;
    project.validate().map_err(|e| anyhow::anyhow!("het omgezette project klopt niet: {e}"))?;
    store::write(&stage, &project)?;
    fingerprint.save(&stage)?;
    check()?;
    let final_dir = library.join(&id);
    // Een bestaande versie (verouderd, of met andere bronbestanden) eerst opzij zetten, zodat
    // hij terugkomt als het vervangen mislukt; daarna ruimt de tijdelijke map hem op.
    let old = tmp.0.join("previous");
    let moved = final_dir.exists() && std::fs::rename(&final_dir, &old).is_ok();
    if final_dir.exists() {
        let _ = std::fs::remove_dir_all(&final_dir);
    }
    if let Err(e) = std::fs::rename(&stage, &final_dir) {
        if moved {
            let _ = std::fs::rename(&old, &final_dir);
        }
        return Err(anyhow::Error::new(e).context("kan het project niet opslaan"));
    }
    step(tx, "Klaar", 1.0);
    Ok(Outcome { id, title: project.meta.title.clone(), status: project.report.status, already: false })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_non_projects_with_clear_messages() {
        let dir = std::env::temp_dir().join(format!("padplay-imp-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let lib = dir.join("lib");
        let (tx, _rx) = unbounded();
        let cancel = AtomicBool::new(false);
        for (name, want) in [("x.mid", "lichtbestand"), ("d.amxd", "Max for Live"), ("s.approj", "Apollo"), ("a.txt", "niet herkend")] {
            let p = dir.join(name);
            std::fs::write(&p, b"data").unwrap();
            let e = run(&p, &lib, &Limits::default(), &cancel, &tx).unwrap_err().to_string();
            assert!(e.contains(want), "{name}: {e}");
        }
        // Map met alleen een back-up: geen project.
        std::fs::create_dir_all(dir.join("P/Backup")).unwrap();
        std::fs::write(dir.join("P/Backup/old.als"), b"x").unwrap();
        assert_eq!(find_als(&dir.join("P")), None);
        std::fs::write(dir.join("P/Song.als"), b"x").unwrap();
        assert_eq!(find_als(&dir.join("P")), Some(dir.join("P/Song.als")));
        // Geen tijdelijke mappen achtergebleven.
        let left: Vec<_> = std::fs::read_dir(&lib).map(|r| r.filter_map(|e| e.ok()).collect()).unwrap_or_default();
        assert!(left.is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Lokale fixtures uit E10 (`test-projects/padplay-compatibility/`, niet in Git).
    fn fixtures() -> Option<PathBuf> {
        let d = Path::new(env!("CARGO_MANIFEST_DIR")).join("test-projects/padplay-compatibility");
        if d.join("Controlled/Controlled.als").is_file() && d.join("Controlled/Samples/pulse.wav").is_file() && d.join("Missing/Controlled.als").is_file() {
            Some(d)
        } else {
            eprintln!("fixtures in {} ontbreken; overgeslagen", d.display());
            None
        }
    }

    /// Eigen werkmap per test, met kopieën van de fixtures (zodat de test ze mag wijzigen).
    struct Work(PathBuf);
    impl Drop for Work {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    fn work(name: &str, fx: &Path, with_wav: &[&str], without_wav: &[&str]) -> Work {
        let w = std::env::temp_dir().join(format!("padplay-cache-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&w);
        for dir in with_wav {
            std::fs::create_dir_all(w.join(dir).join("Samples")).unwrap();
            std::fs::copy(fx.join("Controlled/Controlled.als"), w.join(dir).join("Controlled.als")).unwrap();
            std::fs::copy(fx.join("Controlled/Samples/pulse.wav"), w.join(dir).join("Samples/pulse.wav")).unwrap();
        }
        for dir in without_wav {
            std::fs::create_dir_all(w.join(dir)).unwrap();
            std::fs::copy(fx.join("Missing/Controlled.als"), w.join(dir).join("Controlled.als")).unwrap();
        }
        Work(w)
    }
    fn import(src: &Path, lib: &Path) -> Outcome {
        let (tx, _rx) = unbounded();
        run(src, lib, &Limits::default(), &AtomicBool::new(false), &tx).expect("import")
    }
    fn project(lib: &Path, id: &str) -> crate::project::model::Project {
        crate::util::load_json(&lib.join(id).join("project.json")).expect("project.json")
    }
    /// De gekopieerde pulse.wav in de bibliotheek.
    fn library_wav(lib: &Path, id: &str) -> Option<Vec<u8>> {
        walkdir::WalkDir::new(lib.join(id)).into_iter().filter_map(|e| e.ok()).find(|e| e.file_name().eq_ignore_ascii_case("pulse.wav")).map(|e| std::fs::read(e.path()).unwrap())
    }

    #[test]
    fn cache_hit_for_unchanged_source() {
        let Some(fx) = fixtures() else { return };
        let w = work("hit", &fx, &["A"], &[]);
        let lib = w.0.join("lib");
        let first = import(&w.0.join("A/Controlled.als"), &lib);
        assert!(!first.already);
        let p = project(&lib, &first.id);
        assert_eq!((p.bindings.len(), p.samples.len()), (1, 1));
        assert!(p.report.missing_files.is_empty());
        let again = import(&w.0.join("A/Controlled.als"), &lib);
        assert!(again.already, "ongewijzigde bron moet uit de cache komen");
        assert_eq!(again.id, first.id);
        // Ook vanuit een andere map met dezelfde Set en dezelfde WAV.
        let w2 = work("hit2", &fx, &["B"], &[]);
        let other = import(&w2.0.join("B/Controlled.als"), &lib);
        assert!(other.already);
    }

    /// E10: eerst met WAV, daarna dezelfde Set zonder WAV in dezelfde bibliotheek.
    #[test]
    fn missing_wav_is_reported_even_after_earlier_import() {
        let Some(fx) = fixtures() else { return };
        let w = work("missing", &fx, &["Controlled"], &["Missing"]);
        let lib = w.0.join("lib");
        let with = import(&w.0.join("Controlled/Controlled.als"), &lib);
        assert_eq!(project(&lib, &with.id).samples.len(), 1);
        let without = import(&w.0.join("Missing/Controlled.als"), &lib);
        assert_eq!(without.id, with.id, "zelfde Set, zelfde identiteit");
        assert!(!without.already, "ontbrekende WAV mag niet uit de cache komen");
        let p = project(&lib, &without.id);
        assert!(p.report.missing_files.iter().any(|m| m.contains("pulse.wav")), "{:?}", p.report.missing_files);
        assert!(p.bindings.is_empty() && p.samples.is_empty());
        assert!(library_wav(&lib, &without.id).is_none());
        // Opnieuw zonder WAV: nu wel uit de cache, met dezelfde melding.
        assert!(import(&w.0.join("Missing/Controlled.als"), &lib).already);
        // En terug met WAV: opnieuw beoordeeld, weer speelbaar.
        let back = import(&w.0.join("Controlled/Controlled.als"), &lib);
        assert!(!back.already);
        assert_eq!(project(&lib, &back.id).samples.len(), 1);
    }

    #[test]
    fn changed_wav_content_is_used() {
        let Some(fx) = fixtures() else { return };
        let w = work("changed", &fx, &["A"], &[]);
        let lib = w.0.join("lib");
        let first = import(&w.0.join("A/Controlled.als"), &lib);
        let wav = w.0.join("A/Samples/pulse.wav");
        let original = std::fs::read(&wav).unwrap();
        assert_eq!(library_wav(&lib, &first.id).as_deref(), Some(original.as_slice()));
        // Zelfde lengte en kop, andere PCM-inhoud: de laatste sample wordt een impuls.
        let mut changed = original.clone();
        let n = changed.len();
        changed[n - 2..].copy_from_slice(&0x4000i16.to_le_bytes());
        assert_ne!(changed, original);
        std::fs::write(&wav, &changed).unwrap();
        let again = import(&w.0.join("A/Controlled.als"), &lib);
        assert!(!again.already, "gewijzigde WAV mag niet uit de cache komen");
        assert_eq!(again.id, first.id);
        assert_eq!(library_wav(&lib, &again.id).as_deref(), Some(changed.as_slice()), "bibliotheek moet de bijgewerkte audio bevatten");
    }

    #[test]
    fn ambiguous_sample_is_never_reused() {
        let Some(fx) = fixtures() else { return };
        let w = work("ambiguous", &fx, &["A"], &[]);
        // Het relatieve pad klopt niet meer; twee bestanden met dezelfde naam elders.
        for d in ["X", "Y"] {
            std::fs::create_dir_all(w.0.join("A").join(d)).unwrap();
            std::fs::copy(w.0.join("A/Samples/pulse.wav"), w.0.join("A").join(d).join("pulse.wav")).unwrap();
        }
        std::fs::remove_file(w.0.join("A/Samples/pulse.wav")).unwrap();
        let lib = w.0.join("lib");
        assert!(!import(&w.0.join("A/Controlled.als"), &lib).already);
        assert!(!import(&w.0.join("A/Controlled.als"), &lib).already, "dubbelzinnige opzoeking moet steeds opnieuw beoordeeld worden");
    }

    /// Corpuscontrole met lokale projecten (niet in Git): importeert elk project twee keer en
    /// schrijft per project een samenvatting en het project.json naar `PADPLAY_CORPUS_OUT`.
    /// `PADPLAY_CORPUS="a.als;b.zip" PADPLAY_CORPUS_OUT=map cargo test corpus -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn corpus_report() {
        let (Ok(list), Ok(out)) = (std::env::var("PADPLAY_CORPUS"), std::env::var("PADPLAY_CORPUS_OUT")) else {
            eprintln!("PADPLAY_CORPUS of PADPLAY_CORPUS_OUT niet gezet; overgeslagen");
            return;
        };
        let out = PathBuf::from(out);
        std::fs::create_dir_all(&out).unwrap();
        let lib = std::env::temp_dir().join(format!("padplay-corpus-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&lib);
        for src in list.split(';').filter(|s| !s.is_empty()) {
            let t = std::time::Instant::now();
            let first = import(Path::new(src), &lib);
            let t1 = t.elapsed();
            let t = std::time::Instant::now();
            let again = import(Path::new(src), &lib);
            let p = project(&lib, &first.id);
            let mut j: serde_json::Value = crate::util::load_json(&lib.join(&first.id).join("project.json")).unwrap();
            j["meta"]["imported_at"] = serde_json::Value::Null;
            let name = Path::new(src).file_stem().unwrap().to_string_lossy().into_owned();
            std::fs::write(out.join(format!("{name}.project.json")), serde_json::to_string_pretty(&j).unwrap()).unwrap();
            eprintln!(
                "{name}: status {:?} | pagina's {} knoppen {} samples {} lichten {} ontbrekend {} | 1e import {:?} already={} | 2e import {:?} already={} zelfde id={}",
                p.report.status,
                p.pages.len(),
                p.bindings.len(),
                p.samples.len(),
                p.lights.len(),
                p.report.missing_files.len(),
                t1,
                first.already,
                t.elapsed(),
                again.already,
                again.id == first.id
            );
        }
        let _ = std::fs::remove_dir_all(&lib);
    }

    /// Acceptatietest met het echte Bilewater-project (niet in de repository; alleen als het bestand er is).
    /// `PADPLAY_TEST_PROJECT=pad\naar\Bilewater.zip cargo test bilewater -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn bilewater_acceptance() {
        let Ok(src) = std::env::var("PADPLAY_TEST_PROJECT") else {
            eprintln!("PADPLAY_TEST_PROJECT niet gezet; overgeslagen");
            return;
        };
        let lib = std::env::temp_dir().join(format!("padplay-accept-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&lib);
        let (tx, _rx) = unbounded();
        let cancel = AtomicBool::new(false);
        let t = std::time::Instant::now();
        let out = run(Path::new(&src), &lib, &Limits::default(), &cancel, &tx).expect("import");
        eprintln!("import in {:?}: {:?}", t.elapsed(), out);
        let p: crate::project::model::Project = crate::util::load_json(&lib.join(&out.id).join("project.json")).unwrap();
        eprintln!(
            "bpm {} pagina's {} knoppen {} samples {} lichten {} paginaknoppen {} tijdlijnen {:?}",
            p.bpm,
            p.pages.len(),
            p.bindings.len(),
            p.samples.len(),
            p.lights.len(),
            p.page_buttons.len(),
            p.timelines.iter().map(|t| (t.kind, t.notes.len())).collect::<Vec<_>>()
        );
        for a in &p.report.areas {
            eprintln!("  {:22} {:14} {}", a.name, a.level.label(), a.detail);
        }
        for d in &p.report.devices {
            eprintln!("  device {:28} x{:3} {:16} {}", d.name, d.count, d.support.label(), d.note);
        }
        for i in &p.report.issues {
            eprintln!("  {:?}: {}", i.severity, i.text);
        }
        eprintln!("status: {}", p.report.status.label());
        assert_eq!(p.bpm, 174.0);
        assert_eq!(p.pages.len(), 7);
        assert_eq!(p.page_buttons.len(), 7);
        assert!(p.report.missing_files.is_empty(), "{:?}", p.report.missing_files);
        assert!(p.report.status.can_play());
        let perf = p.timeline(crate::project::model::TimelineKind::Performance).unwrap();
        eprintln!("paginawissels {:?}", perf.page_changes);
        assert_eq!(perf.page_changes.len(), 6);
        // Tweede keer: herkend, niets opnieuw.
        let again = run(Path::new(&src), &lib, &Limits::default(), &cancel, &tx).unwrap();
        assert!(again.already);
        let _ = std::fs::remove_dir_all(&lib);
    }
}
