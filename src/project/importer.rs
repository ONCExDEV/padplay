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

/// Foutmelding van een import die je zelf afbreekt: om te herkennen, niet om te tonen.
pub const CANCELLED: &str = "geannuleerd";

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
    /// Niet leeg: deze import miste bestanden die de bestaande versie wél had. De vorige
    /// versie (met assets en cache) is behouden; dit zijn de ontbrekende bestanden.
    pub kept_previous: Vec<String>,
}

pub struct ImportJob {
    pub rx: Receiver<Msg>,
    pub cancel: Arc<AtomicBool>,
    pub request: Arc<Request>,
    pub step: String,
    pub frac: f32,
}

pub enum Request {
    Import(PathBuf),
    Refresh { project: Box<store::Summary>, search: Option<PathBuf> },
}

impl Request {
    pub fn label(&self) -> String {
        match self {
            Self::Import(path) => path.file_name().unwrap_or(path.as_os_str()).to_string_lossy().into_owned(),
            Self::Refresh { project, .. } => project.meta.title.clone(),
        }
    }

    pub fn import_source(&self) -> Option<&PathBuf> {
        match self {
            Self::Import(path) => Some(path),
            Self::Refresh { .. } => None,
        }
    }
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
        return if find_als(path).is_some() || super::unipack::find(path).is_some() || find_apollo(path).is_some() { Detected::Folder } else { Detected::Other };
    }
    let ext = path.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
    let mut magic = [0u8; 4];
    let head = std::fs::File::open(path).and_then(|mut f| std::io::Read::read(&mut f, &mut magic)).unwrap_or(0);
    match ext.as_str() {
        "zip" | "uni" => Detected::Zip,
        "als" => Detected::Als,
        "mid" | "midi" => Detected::MidiFile,
        "amxd" => Detected::MaxDevice,
        "approj" | "apollo" | "aptrk" => Detected::Apollo,
        _ if head == 4 && &magic == b"PK\x03\x04" => Detected::Zip,
        _ if head == 4 && &magic == b"APOL" => Detected::Apollo,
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

/// Een Apollo-project in een map: het minst diep geneste `.approj` (of `.aptrk`), bij gelijke diepte het grootste.
pub fn find_apollo(base: &Path) -> Option<PathBuf> {
    let mut best: Option<(usize, u64, PathBuf)> = None;
    for e in walkdir::WalkDir::new(base).max_depth(6).follow_links(false).into_iter().filter_map(|e| e.ok()).take(50_000) {
        let p = e.path();
        let ok = p.extension().is_some_and(|x| x.eq_ignore_ascii_case("approj") || x.eq_ignore_ascii_case("aptrk"));
        if !e.file_type().is_file() || !ok || p.file_name().is_some_and(|n| n.to_string_lossy().starts_with("._")) {
            continue;
        }
        let (depth, size) = (e.depth(), e.metadata().map(|m| m.len()).unwrap_or(0));
        if best.as_ref().is_none_or(|(d, s, _)| depth < *d || (depth == *d && size > *s)) {
            best = Some((depth, size, p.to_path_buf()));
        }
    }
    best.map(|b| b.2)
}

/// Een Apollo-bestand importeren (alleen licht; geen bijbehorende bestanden).
fn run_apollo(file: &Path, source: &Path, ctx: &ImportContext<'_>) -> anyhow::Result<Outcome> {
    let ImportContext { library, limits, cancel, tx, refresh } = *ctx;
    step(tx, t!("Apollo-project lezen…", "Reading Apollo project…"), 0.4);
    if std::fs::metadata(file)?.len() > limits.max_xml_bytes {
        bail!(t!("het Apollo-project is te groot", "the Apollo project is too large"));
    }
    let bytes = std::fs::read(file).context(t!("kan het Apollo-project niet lezen", "cannot read the Apollo project"))?;
    let id = format!("{:016x}", crate::util::fnv1a(&bytes));
    check_identity(refresh, &id)?;
    std::fs::create_dir_all(library)?;
    let existing = library.join(&id);
    if existing.join("project.json").is_file()
        && let Some(s) = crate::util::load_json::<store::Summary>(&existing.join("summary.json"))
        && use_cached(&s, refresh)?
    {
        return Ok(Outcome { id, title: s.meta.title, status: s.status, already: true, kept_previous: Vec::new() });
    }
    if cancel.load(Ordering::Relaxed) {
        bail!(CANCELLED);
    }
    step(tx, t!("Ketens doorrekenen…", "Calculating chains…"), 0.55);
    let name = file.file_name().map(|f| f.to_string_lossy().into_owned()).unwrap_or_default();
    let mut project = super::apollo_play::convert(&bytes, &name)?.project;
    if cancel.load(Ordering::Relaxed) {
        bail!(CANCELLED);
    }
    step(tx, t!("Opslaan…", "Saving…"), 0.95);
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
    let tmp = TempDir(library.join(format!(".import-{}-{nanos}", std::process::id())));
    let stage = tmp.0.join("project");
    std::fs::create_dir_all(&stage)?;
    project.id = id.clone();
    project.meta.source_file = source.file_name().map(|f| f.to_string_lossy().into_owned()).unwrap_or_default();
    project.meta.source_path = std::path::absolute(source).ok();
    project.meta.imported_at = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    project.meta.converter = CONVERTER_VERSION;
    project.validate().map_err(|e| anyhow::anyhow!(tf!("het omgezette project klopt niet: {e}", "the converted project is not right: {e}")))?;
    store::write(&stage, &project)?;
    check_cancel(cancel)?;
    let backup = library.join(format!(".backup-{id}-{nanos}"));
    publish(&stage, &existing, &backup, &|a, b| std::fs::rename(a, b))?;
    step(tx, t!("Klaar", "Done"), 1.0);
    Ok(Outcome { id, title: project.meta.title.clone(), status: project.report.status, already: false, kept_previous: Vec::new() })
}

/// De gebruikte bestanden naar `stage` kopiëren, binnen de grenzen. Geeft het aantal bytes terug.
fn copy_assets(assets: &[ableton::Asset], stage: &Path, limits: &Limits, cancel: &AtomicBool, tx: &Sender<Msg>) -> anyhow::Result<u64> {
    let total = assets.len().max(1);
    let mut bytes_copied = 0u64;
    for (i, a) in assets.iter().enumerate() {
        if cancel.load(Ordering::Relaxed) {
            bail!(CANCELLED);
        }
        step(tx, &tf!("Samples kopiëren ({}/{})…", "Copying samples ({}/{})…", i + 1, assets.len()), 0.6 + 0.35 * i as f32 / total as f32);
        let len = std::fs::metadata(&a.source).map(|m| m.len()).unwrap_or(0);
        if len > limits.max_file_bytes {
            bail!(tf!("{} is te groot", "{} is too large", a.source.display()));
        }
        bytes_copied += len;
        if bytes_copied > limits.max_unpacked_bytes {
            bail!(t!("de samples zijn samen te groot", "the samples together are too large"));
        }
        let dest = super::archive::resolve_inside(stage, &a.dest).context(t!("ongeldig doelpad", "invalid target path"))?;
        if let Some(parent) = dest.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::copy(&a.source, &dest).with_context(|| tf!("kan {} niet kopiëren", "cannot copy {}", a.source.display()))?;
    }
    Ok(bytes_copied)
}

/// Een UniPack (map `dir` met info en keySound) importeren.
fn run_unipack(dir: &Path, source: &Path, ctx: &ImportContext<'_>) -> anyhow::Result<Outcome> {
    let ImportContext { library, limits, cancel, tx, refresh } = *ctx;
    step(tx, t!("UniPack lezen…", "Reading UniPack…"), 0.42);
    let uni = super::unipack::convert(dir, limits)?;
    let id = format!("{:016x}", uni.identity);
    check_identity(refresh, &id)?;
    std::fs::create_dir_all(library)?;
    let existing = library.join(&id);
    if existing.join("project.json").is_file()
        && let Some(s) = crate::util::load_json::<store::Summary>(&existing.join("summary.json"))
        && use_cached(&s, refresh)?
    {
        return Ok(Outcome { id, title: s.meta.title, status: s.status, already: true, kept_previous: Vec::new() });
    }
    if cancel.load(Ordering::Relaxed) {
        bail!(CANCELLED);
    }
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
    let tmp = TempDir(library.join(format!(".import-{}-{nanos}", std::process::id())));
    let stage = tmp.0.join("project");
    std::fs::create_dir_all(&stage)?;
    let bytes_copied = copy_assets(&uni.conv.assets, &stage, limits, cancel, tx)?;
    step(tx, t!("Opslaan…", "Saving…"), 0.97);
    let mut project = uni.conv.project;
    project.id = id.clone();
    project.meta.source_file = source.file_name().map(|f| f.to_string_lossy().into_owned()).unwrap_or_default();
    project.meta.source_path = std::path::absolute(source).ok();
    project.meta.imported_at = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    project.meta.asset_bytes = bytes_copied;
    project.meta.converter = CONVERTER_VERSION;
    project.validate().map_err(|e| anyhow::anyhow!(tf!("het omgezette project klopt niet: {e}", "the converted project is not right: {e}")))?;
    store::write(&stage, &project)?;
    check_cancel(cancel)?;
    let backup = library.join(format!(".backup-{id}-{nanos}"));
    publish(&stage, &existing, &backup, &|a, b| std::fs::rename(a, b))?;
    step(tx, t!("Klaar", "Done"), 1.0);
    Ok(Outcome { id, title: project.meta.title.clone(), status: project.report.status, already: false, kept_previous: Vec::new() })
}

/// Tijdelijke map die zichzelf opruimt (ook bij een fout of annuleren).
struct TempDir(PathBuf);

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

pub fn start(request: Request) -> ImportJob {
    let (tx, rx) = unbounded();
    let cancel = Arc::new(AtomicBool::new(false));
    let c = cancel.clone();
    let request = Arc::new(request);
    let work = request.clone();
    let progress = tx.clone();
    let spawned = std::thread::Builder::new().name("project-import".into()).spawn(move || {
        let library = store::root();
        let limits = Limits::default();
        let result = match work.as_ref() {
            Request::Import(path) => run(path, &library, &limits, &c, &progress),
            Request::Refresh { project, search } => refresh_project(project, search.as_deref(), &library, &limits, &c, &progress),
        };
        let _ = progress.send(Msg::Done(result.map_err(|e| format!("{e:#}"))));
    });
    if let Err(e) = spawned {
        let _ = tx.send(Msg::Done(Err(tf!("Kan de import niet starten: {e}", "Could not start the import: {e}"))));
    }
    ImportJob { rx, cancel, request, step: t!("Voorbereiden…", "Preparing…").into(), frac: 0.0 }
}

fn step(tx: &Sender<Msg>, text: &str, frac: f32) {
    let _ = tx.send(Msg::Step(text.into(), frac));
}

/// De hele import naar `library` (de map met projecten).
pub fn run(path: &Path, library: &Path, limits: &Limits, cancel: &AtomicBool, tx: &Sender<Msg>) -> anyhow::Result<Outcome> {
    run_source(path, &ImportContext { library, limits, cancel, tx, refresh: None })
}

struct ImportContext<'a> {
    library: &'a Path,
    limits: &'a Limits,
    cancel: &'a AtomicBool,
    tx: &'a Sender<Msg>,
    refresh: Option<&'a str>,
}

fn check_cancel(cancel: &AtomicBool) -> anyhow::Result<()> {
    if cancel.load(Ordering::Relaxed) {
        bail!(CANCELLED);
    }
    Ok(())
}

fn check_identity(expected: Option<&str>, actual: &str) -> anyhow::Result<()> {
    if expected.is_some_and(|id| id != actual) {
        bail!(t!("de bron hoort bij een ander of gewijzigd project. Importeer die bron afzonderlijk", "the source belongs to another or changed project. Import that source separately"));
    }
    Ok(())
}

fn use_cached(summary: &store::Summary, refresh: Option<&str>) -> anyhow::Result<bool> {
    if refresh.is_some() && summary.meta.converter > CONVERTER_VERSION {
        bail!(t!("dit project is omgezet met een nieuwere PadPlay", "this project was converted with a newer PadPlay"));
    }
    Ok(refresh.is_none() && summary.meta.converter >= CONVERTER_VERSION)
}

fn refresh_project(project: &store::Summary, search: Option<&Path>, library: &Path, limits: &Limits, cancel: &AtomicBool, tx: &Sender<Msg>) -> anyhow::Result<Outcome> {
    let ctx = ImportContext { library, limits, cancel, tx, refresh: Some(&project.id) };
    check_cancel(cancel)?;
    if let Some(path) = project.meta.source_path.as_deref().filter(|p| p.exists()) {
        return run_source(path, &ctx);
    }
    let name = &project.meta.source_file;
    if let Some(dir) = search {
        step(tx, t!("Oorspronkelijk project zoeken…", "Finding the original project…"), 0.01);
        let mut last_error = None;
        let entries = walkdir::WalkDir::new(dir).max_depth(6).follow_links(false);
        for entry in entries.into_iter().take(50_000).filter_map(Result::ok) {
            check_cancel(cancel)?;
            if (entry.file_type().is_file() || entry.file_type().is_dir()) && entry.file_name().to_string_lossy().eq_ignore_ascii_case(name) {
                match run_source(entry.path(), &ctx) {
                    Ok(result) => return Ok(result),
                    Err(e) => last_error = Some(e),
                }
            }
        }
        check_cancel(cancel)?;
        if let Some(e) = last_error {
            return Err(e);
        }
    }
    bail!(tf!("oorspronkelijke bron ‘{name}’ niet gevonden. De bestaande versie is behouden", "original source ‘{name}’ not found. The existing version was kept"));
}

fn run_source(path: &Path, ctx: &ImportContext<'_>) -> anyhow::Result<Outcome> {
    let ImportContext { library, limits, cancel, tx, refresh } = *ctx;
    check_cancel(cancel)?;
    let kind = detect(path);
    match kind {
        Detected::MidiFile => bail!(t!(
            "Een los MIDI-bestand is een lichtbestand zonder geluid. Sleep het hele project (ZIP, map of .als) erin.",
            "A single MIDI file is a light file without sound. Drop the whole project (ZIP, folder or .als) here."
        )),
        Detected::MaxDevice => bail!(t!(
            "Dit is een Max for Live-device, geen project. PadPlay voert geen devices uit; sleep het project zelf erin.",
            "This is a Max for Live device, not a project. Drop the project itself here."
        )),
        Detected::Apollo => return run_apollo(path, path, ctx),
        Detected::Other => bail!(t!(
            "Dit bestand wordt niet herkend als Launchpad-project (verwacht: ZIP, UniPack, map, .als of .approj).",
            "This is not recognised as a Launchpad project (expected: ZIP, UniPack, folder, .als or .approj)."
        )),
        _ => {}
    }
    std::fs::create_dir_all(library)?;
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
    let tmp = TempDir(library.join(format!(".import-{}-{nanos}", std::process::id())));
    std::fs::create_dir_all(&tmp.0)?;
    let check = || check_cancel(cancel);

    // 1. Bronmap bepalen.
    let search_base = match kind {
        Detected::Zip => {
            step(tx, t!("ZIP veilig uitpakken…", "Unpacking the ZIP…"), 0.02);
            let out = tmp.0.join("src");
            let ex = extract_zip(path, &out, limits, cancel, &mut |f| step(tx, t!("ZIP veilig uitpakken…", "Unpacking the ZIP…"), 0.02 + f * 0.38))?;
            if ex.files == 0 {
                bail!(t!("de ZIP is leeg", "the ZIP is empty"));
            }
            out
        }
        Detected::Als => path.parent().context(t!("ongeldig pad", "invalid path"))?.to_path_buf(),
        _ => path.to_path_buf(),
    };
    check()?;
    let als = if kind == Detected::Als {
        path.to_path_buf()
    } else {
        match find_als(&search_base) {
            Some(a) => a,
            None => {
                if let Some(uni) = super::unipack::find(&search_base) {
                    return run_unipack(&uni, path, ctx);
                }
                match find_apollo(&search_base) {
                    Some(ap) => return run_apollo(&ap, path, ctx),
                    None => bail!(t!(
                        "geen Ableton Live Set (.als), UniPack (info + keySound) of Apollo-project (.approj) gevonden in het project",
                        "no Ableton Live Set (.als), UniPack (info + keySound) or Apollo project (.approj) found in the project"
                    )),
                }
            }
        }
    };
    let project_dir = als.parent().context(t!("ongeldig pad", "invalid path"))?.to_path_buf();

    // 2. Live Set lezen.
    step(tx, t!("Live Set lezen…", "Reading Live Set…"), 0.42);
    let size = std::fs::metadata(&als)?.len();
    if size > limits.max_xml_bytes {
        bail!(t!("de Live Set is te groot", "the Live Set is too large"));
    }
    let bytes = std::fs::read(&als).context(t!("kan de Live Set niet lezen", "cannot read the Live Set"))?;
    // De hash van de Set is de identiteit (de map in de bibliotheek); of het eerdere resultaat
    // nog klopt, bepaalt de vingerafdruk hieronder.
    let id = format!("{:016x}", crate::util::fnv1a(&bytes));
    check_identity(refresh, &id)?;
    let als_name = als.file_name().map(|f| f.to_string_lossy().into_owned()).unwrap_or_default();
    let xml_bytes = if xml::is_gzip(&bytes) { xml::gunzip(&bytes, limits.max_xml_bytes)? } else { bytes.clone() };
    check()?;
    let doc = Doc::parse(&xml_bytes, limits)?;
    drop(xml_bytes);
    check()?;

    // 3. Omzetten.
    step(tx, t!("Project omzetten…", "Converting project…"), 0.55);
    let resolver = Resolver::new(&project_dir);
    let conv = ableton::convert(&doc, &resolver, limits, &als_name)?;
    drop(doc);
    check()?;

    // Eerder resultaat alleen hergebruiken als Set, converter en alle opgezochte bestanden
    // (gevonden, ontbrekend, inhoud) precies overeenkomen.
    step(tx, t!("Bronbestanden controleren…", "Checking source files…"), 0.58);
    let fingerprint = Fingerprint::build(&bytes, CONVERTER_VERSION, &resolver, cancel)?;
    drop(bytes);
    let existing = library.join(&id);
    if existing.join("project.json").is_file()
        && let Some(s) = crate::util::load_json::<store::Summary>(&existing.join("summary.json"))
    {
        let stored = Fingerprint::load(&existing);
        if use_cached(&s, refresh)? && fingerprint.matches(stored.as_ref()) {
            return Ok(Outcome { id, title: s.meta.title, status: s.status, already: true, kept_previous: Vec::new() });
        }
        // Mist deze bron iets wat de bestaande versie wél had? Dan die versie houden.
        let lost = match &stored {
            Some(prev) => fingerprint.newly_missing(prev),
            // Oudere import zonder vingerafdruk: vergelijk de lijsten met ontbrekende bestanden.
            None => {
                let before = crate::util::load_json::<crate::project::model::Project>(&existing.join("project.json")).map(|p| p.report.missing_files).unwrap_or_default();
                let mut l: Vec<String> = conv.project.report.missing_files.iter().filter(|m| !before.contains(m)).cloned().collect();
                l.sort();
                l.dedup();
                l
            }
        };
        if !lost.is_empty() {
            return Ok(Outcome { id, title: s.meta.title, status: s.status, already: false, kept_previous: lost });
        }
    }

    // 4. Gebruikte samples kopiëren.
    let stage = tmp.0.join("project");
    std::fs::create_dir_all(&stage)?;
    let bytes_copied = copy_assets(&conv.assets, &stage, limits, cancel, tx)?;

    // 5. Opslaan.
    step(tx, t!("Opslaan…", "Saving…"), 0.97);
    let mut project = conv.project;
    project.id = id.clone();
    project.meta.source_file = path.file_name().map(|f| f.to_string_lossy().into_owned()).unwrap_or_default();
    project.meta.source_path = std::path::absolute(path).ok();
    project.meta.imported_at = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    project.meta.asset_bytes = bytes_copied;
    project.meta.converter = CONVERTER_VERSION;
    project.validate().map_err(|e| anyhow::anyhow!(tf!("het omgezette project klopt niet: {e}", "the converted project is not right: {e}")))?;
    store::write(&stage, &project)?;
    fingerprint.save(&stage)?;
    check()?;
    // De back-up staat naast de projecten (niet in de tijdelijke importmap), zodat hij bij een
    // mislukte terugzetactie blijft bestaan. De bibliotheek toont alleen mappen met een hex-ID.
    let backup = library.join(format!(".backup-{id}-{nanos}"));
    publish(&stage, &library.join(&id), &backup, &|a, b| std::fs::rename(a, b))?;
    step(tx, t!("Klaar", "Done"), 1.0);
    Ok(Outcome { id, title: project.meta.title.clone(), status: project.report.status, already: false, kept_previous: Vec::new() })
}

/// Zet `stage` op de plek van `final_dir`. Een bestaande versie gaat eerst naar `backup`; lukt
/// dat niet, dan stopt de import zonder iets te veranderen. Mislukt daarna het plaatsen, dan
/// komt de oude versie terug; mislukt ook dat, dan blijft de back-up staan voor herstel.
fn publish(stage: &Path, final_dir: &Path, backup: &Path, rename: &dyn Fn(&Path, &Path) -> std::io::Result<()>) -> anyhow::Result<()> {
    let had_previous = final_dir.exists();
    if had_previous {
        rename(final_dir, backup).map_err(|e| {
            anyhow::anyhow!(tf!("de vorige versie kan niet veilig opzij gezet worden ({e}); er is niets veranderd", "the previous version could not be set aside safely ({e}); nothing was changed"))
        })?;
    }
    if let Err(e) = rename(stage, final_dir) {
        if had_previous && let Err(e2) = rename(backup, final_dir) {
            bail!(tf!(
                "kan het project niet opslaan ({e}) en de vorige versie niet terugzetten ({e2}). De vorige versie staat veilig in {}",
                "cannot save the project ({e}) or restore the previous version ({e2}). The previous version is safe in {}",
                backup.display()
            ));
        }
        bail!(tf!("kan het project niet opslaan ({e}); de vorige versie is ongewijzigd", "cannot save the project ({e}); the previous version is unchanged"));
    }
    if had_previous {
        let _ = std::fs::remove_dir_all(backup);
    }
    store::changed();
    Ok(())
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
        for (name, want) in [("x.mid", "lichtbestand"), ("d.amxd", "Max for Live"), ("s.approj", "geen Apollo-bestand"), ("a.txt", "niet herkend")] {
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

    // ---------- importcache: zelfgemaakte fixtures (draaien ook in CI) ----------

    /// Eigen werkmap per test, opgeruimd na afloop.
    struct Work(PathBuf);
    impl Work {
        fn new(name: &str) -> Self {
            let w = std::env::temp_dir().join(format!("padplay-cache-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&w);
            std::fs::create_dir_all(&w).unwrap();
            Work(w)
        }
        fn lib(&self) -> PathBuf {
            self.0.join("lib")
        }
    }
    impl Drop for Work {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// PCM16-WAV, mono, 48 kHz, 960 frames met impulsen op frame 0 en 480 (zoals E10).
    fn pulse_wav() -> Vec<u8> {
        let mut pcm = vec![0i16; 960];
        pcm[0] = 32767;
        pcm[480] = 16384;
        let data: Vec<u8> = pcm.iter().flat_map(|s| s.to_le_bytes()).collect();
        let mut w = Vec::new();
        w.extend_from_slice(b"RIFF");
        w.extend_from_slice(&(36 + data.len() as u32).to_le_bytes());
        w.extend_from_slice(b"WAVEfmt ");
        for v in [16u32, 1 | (1 << 16), 48_000, 96_000, 2 | (16 << 16)] {
            w.extend_from_slice(&v.to_le_bytes());
        }
        w.extend_from_slice(b"data");
        w.extend_from_slice(&(data.len() as u32).to_le_bytes());
        w.extend_from_slice(&data);
        w
    }

    const WAV: &str = "Samples/pulse.wav";
    const MID: &str = "Lights/pad.mid";

    /// Projectmap `dir` met `Song.als`, en (naar keuze) de WAV en het lichtbestand.
    fn gen_project(dir: &Path, wav: bool, mid: bool) -> PathBuf {
        let put = |rel: &str, bytes: &[u8]| {
            let p = dir.join(rel);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, bytes).unwrap();
        };
        put("Song.als", crate::project::ableton::tests::mini_set(WAV, MID).as_bytes());
        if wav {
            put(WAV, &pulse_wav());
        }
        if mid {
            put(MID, &crate::project::midifile::tests::build(&[(0, 0x90, 36, 5), (96, 0x80, 36, 0)]));
        }
        dir.join("Song.als")
    }

    /// Apollo-project: los bestand en in een map; tweede import hergebruikt het resultaat.
    #[test]
    fn apollo_project_imports() {
        use crate::project::apollo::tests as ap;
        let w = Work::new("apollo");
        let lib = w.lib();
        let bytes = ap::project(120, &[ap::key_filter(&[11]), ap::pattern(&[(100, vec![(11, [63, 0, 0])])], false)]);
        let file = w.0.join("Show.approj");
        std::fs::write(&file, &bytes).unwrap();
        let (tx, _rx) = unbounded();
        let cancel = AtomicBool::new(false);
        let o = run(&file, &lib, &Limits::default(), &cancel, &tx).unwrap();
        assert!(!o.already);
        assert!(o.status.can_play(), "{:?}", o.status);
        let p = project(&lib, &o.id);
        assert_eq!(p.meta.source_format, crate::project::model::SourceFormat::Apollo);
        assert_eq!(p.bindings.len(), 1);
        assert!(p.lights[0].events.iter().any(|e| e.rgb == Some([63, 0, 0])));
        // In een map (zoals uit een ZIP): zelfde inhoud = zelfde project, niets opnieuw.
        let dir = w.0.join("Folder/Sub");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("show.approj"), &bytes).unwrap();
        assert_eq!(detect(&w.0.join("Folder")), Detected::Folder);
        let o2 = run(&w.0.join("Folder"), &lib, &Limits::default(), &cancel, &tx).unwrap();
        assert_eq!(o2.id, o.id);
        assert!(o2.already);
    }

    /// UniPack als ZIP: klanken gekopieerd, tweede import hergebruikt het resultaat.
    #[test]
    fn unipack_imports_from_zip() {
        let w = Work::new("unipack");
        let lib = w.lib();
        let dir = w.0.join("src/My Pack");
        crate::project::unipack::tests::sample_pack(&dir);
        std::fs::write(dir.join("sounds/a.wav"), pulse_wav()).unwrap();
        assert_eq!(detect(&w.0.join("src")), Detected::Folder);
        let zip = w.0.join("My Pack.zip");
        {
            use std::io::Write;
            let mut z = zip::ZipWriter::new(std::fs::File::create(&zip).unwrap());
            for e in walkdir::WalkDir::new(&dir).into_iter().filter_map(|e| e.ok()).filter(|e| e.file_type().is_file()) {
                let rel = e.path().strip_prefix(&dir).unwrap().to_string_lossy().replace('\\', "/");
                z.start_file(format!("My Pack/{rel}"), zip::write::SimpleFileOptions::default()).unwrap();
                z.write_all(&std::fs::read(e.path()).unwrap()).unwrap();
            }
            z.finish().unwrap();
        }
        let o = import(&zip, &lib);
        assert!(!o.already);
        assert_eq!(o.status, Compat::MissingAssets, "missing.wav ontbreekt in de testpack");
        let p = project(&lib, &o.id);
        assert_eq!(p.meta.source_format, crate::project::model::SourceFormat::UniPack);
        assert_eq!(p.meta.title, "Test Pack");
        assert_eq!(library_file(&lib, &o.id, "a.wav"), Some(pulse_wav()));
        assert!(library_file(&lib, &o.id, "b.wav").is_some());
        let again = import(&zip, &lib);
        assert!(again.already);
        assert_eq!(again.id, o.id);
        assert!(leftovers(&lib).is_empty(), "{:?}", leftovers(&lib));
    }

    /// Live 10-Set (oude bestandsverwijzingen) uit een map en uit een ZIP: pad, klank en licht.
    #[test]
    fn live10_set_imports_from_folder_and_zip() {
        let w = Work::new("live10");
        let lib = w.lib();
        let dir = w.0.join("Old Project");
        gen_project(&dir, true, true);
        let als = dir.join("Song.als");
        std::fs::write(&als, crate::project::ableton::tests::live10(&crate::project::ableton::tests::mini_set(WAV, MID))).unwrap();
        let check = |o: &Outcome| {
            let p = project(&lib, &o.id);
            assert_eq!((p.bindings.len(), p.samples.len(), p.lights.len()), (1, 1, 1), "{:?}", p.report.missing_files);
            assert!(p.report.missing_files.is_empty(), "{:?}", p.report.missing_files);
            assert!(p.report.devices.iter().any(|d| d.name == "MIDI Launcher"));
            assert!(library_file(&lib, &o.id, "pulse.wav").is_some());
            assert_eq!(p.lights[0].name, "pad");
        };
        let from_dir = import(&als, &lib);
        check(&from_dir);
        // Zelfde project als ZIP (met een __MACOSX-kopie die genegeerd moet worden).
        let zip = w.0.join("Old Project.zip");
        {
            use std::io::Write;
            let mut z = zip::ZipWriter::new(std::fs::File::create(&zip).unwrap());
            for (rel, file) in [("Song.als", als.clone()), (WAV, dir.join(WAV)), (MID, dir.join(MID))] {
                z.start_file(format!("Old Project/{rel}"), zip::write::SimpleFileOptions::default()).unwrap();
                z.write_all(&std::fs::read(file).unwrap()).unwrap();
            }
            z.start_file("__MACOSX/Old Project/._Song.als", zip::write::SimpleFileOptions::default()).unwrap();
            z.write_all(b"junk").unwrap();
            z.finish().unwrap();
        }
        let from_zip = import(&zip, &lib);
        check(&from_zip);
    }

    fn import(src: &Path, lib: &Path) -> Outcome {
        let (tx, _rx) = unbounded();
        run(src, lib, &Limits::default(), &AtomicBool::new(false), &tx).expect("import")
    }
    fn project(lib: &Path, id: &str) -> crate::project::model::Project {
        crate::util::load_json(&lib.join(id).join("project.json")).expect("project.json")
    }
    /// Een gekopieerd bestand in de bibliotheek, op bestandsnaam.
    fn library_file(lib: &Path, id: &str, name: &str) -> Option<Vec<u8>> {
        walkdir::WalkDir::new(lib.join(id)).into_iter().filter_map(|e| e.ok()).find(|e| e.file_name().eq_ignore_ascii_case(name)).map(|e| std::fs::read(e.path()).unwrap())
    }
    /// Alle bestanden van een projectmap met inhoud, om "ongewijzigd" te controleren.
    fn snapshot(dir: &Path) -> Vec<(PathBuf, Vec<u8>)> {
        let mut v: Vec<_> = walkdir::WalkDir::new(dir)
            .into_iter()
            .filter_map(|e| e.ok())
            .filter(|e| e.file_type().is_file())
            .map(|e| (e.path().strip_prefix(dir).unwrap().to_path_buf(), std::fs::read(e.path()).unwrap()))
            .collect();
        v.sort();
        v
    }
    /// Achtergebleven tijdelijke mappen en back-ups in de bibliotheek.
    fn leftovers(lib: &Path) -> Vec<String> {
        std::fs::read_dir(lib).unwrap().filter_map(|e| e.ok()).map(|e| e.file_name().to_string_lossy().into_owned()).filter(|n| n.starts_with('.')).collect()
    }

    /// Handmatig: een echt project (PADPLAY_SRC) omzetten in een tijdelijke bibliotheek en tellen
    /// wat er aan licht in zit. Leest de bron alleen.
    #[test]
    #[ignore]
    fn real_project_lights() {
        let Ok(src) = std::env::var("PADPLAY_SRC") else { return };
        let w = Work::new("real-lights");
        let out = import(Path::new(&src), &w.lib());
        let p = project(&w.lib(), &out.id);
        let events: usize = p.lights.iter().map(|c| c.events.len()).sum();
        println!("{}: {} lichtclips, {} lichtgebeurtenissen", p.meta.title, p.lights.len(), events);
        for d in &p.report.devices {
            if d.name.contains("Apollo")
                || d.name.contains("Iris")
                || d.name.contains("Resonator")
                || matches!(d.support, crate::project::model::Support::Unsupported | crate::project::model::Support::Unknown)
            {
                println!("  {} · {:?} · {}", d.name, d.support, d.note);
            }
        }
        for area in &p.report.areas {
            if area.name.contains("RGB") {
                println!("  {} · {:?} · {}", area.name, area.level, area.detail);
            }
        }
        let presets = crate::project::light_presets::from_project(&p, &mut std::collections::HashSet::new());
        println!("  {} presets, {} met randlicht", presets.iter().filter(|l| l.listed).count(), presets.iter().filter(|l| l.edge.is_some()).count());
    }

    #[test]
    fn cache_hit_for_unchanged_source() {
        let w = Work::new("hit");
        let lib = w.lib();
        let als = gen_project(&w.0.join("A"), true, true);
        let first = import(&als, &lib);
        assert!(!first.already && first.kept_previous.is_empty());
        let p = project(&lib, &first.id);
        assert_eq!((p.bindings.len(), p.samples.len(), p.lights.len()), (1, 1, 1));
        assert!(p.report.missing_files.is_empty(), "{:?}", p.report.missing_files);
        assert!(lib.join(&first.id).join(crate::project::cache::FILE).is_file());
        let again = import(&als, &lib);
        assert!(again.already, "ongewijzigde bron moet uit de cache komen");
        assert_eq!(again.id, first.id);
        // Ook vanuit een andere map met dezelfde Set en dezelfde bestanden.
        assert!(import(&gen_project(&w.0.join("B"), true, true), &lib).already);
        assert!(leftovers(&lib).is_empty(), "{:?}", leftovers(&lib));
    }

    #[test]
    fn refresh_finds_legacy_source_and_ignores_cache() {
        let w = Work::new("refresh-legacy");
        let lib = w.lib();
        let originals = w.0.join("Originals");
        let als = gen_project(&originals.join("Nested"), true, true);
        let first = import(&als, &lib);
        let installed = lib.join(&first.id);
        let mut legacy = project(&lib, &first.id);
        legacy.meta.source_path = None;
        legacy.meta.converter = CONVERTER_VERSION - 1;
        store::write(&installed, &legacy).unwrap();
        let (tx, _) = unbounded();
        let limits = Limits::default();
        let cancel = AtomicBool::new(false);
        let refresh = |p: &store::Summary, dir| refresh_project(p, dir, &lib, &limits, &cancel, &tx);
        let refreshed = refresh(&store::Summary::of(&legacy), Some(&originals)).unwrap();
        assert_eq!(refreshed.id, first.id);
        assert!(!refreshed.already);
        let updated = project(&lib, &first.id);
        assert_eq!(updated.meta.converter, CONVERTER_VERSION);
        assert_eq!(updated.meta.source_path.as_deref(), Some(als.as_path()));
        assert!(import(&als, &lib).already);
        assert!(!refresh(&store::Summary::of(&updated), None).unwrap().already);
    }

    #[test]
    fn refresh_preserves_project_when_source_is_wrong_or_incomplete() {
        let w = Work::new("refresh-preserve");
        let lib = w.lib();
        let als = gen_project(&w.0.join("Original"), true, true);
        let first = import(&als, &lib);
        let mut summary = store::Summary::of(&project(&lib, &first.id));
        let dir = lib.join(&first.id);
        let before = snapshot(&dir);
        let incomplete = gen_project(&w.0.join("Incomplete"), false, true);
        let (tx, _) = unbounded();
        let limits = Limits::default();
        let cancel = AtomicBool::new(false);
        let refresh = |p: &store::Summary| refresh_project(p, None, &lib, &limits, &cancel, &tx);
        summary.meta.source_path = Some(incomplete);
        assert_eq!(refresh(&summary).unwrap().kept_previous, [WAV]);
        let wrong = gen_project(&w.0.join("Wrong"), true, true);
        let mut bytes = std::fs::read(&wrong).unwrap();
        bytes.push(0);
        std::fs::write(&wrong, bytes).unwrap();
        summary.meta.source_path = Some(wrong);
        assert!(refresh(&summary).unwrap_err().to_string().contains("ander of gewijzigd project"));
        summary.meta.source_path = None;
        assert!(refresh(&summary).unwrap_err().to_string().contains("niet gevonden"));
        assert_eq!(snapshot(&dir), before);
        assert_eq!(std::fs::read_dir(&lib).unwrap().count(), 1);
    }

    /// Oefent de bibliotheekacties met echte bestanden in een wegwerpmap.
    #[test]
    #[ignore = "vereist originele projecten en een kopie van een bestaande bibliotheek"]
    fn refresh_library_acceptance() {
        let originals = PathBuf::from(std::env::var_os("PADPLAY_REFRESH_ORIGINALS").expect("originele projecten"));
        let legacy = PathBuf::from(std::env::var_os("PADPLAY_REFRESH_LEGACY").expect("bestaande bibliotheek"));
        let work = Work::new("refresh-library");
        let lib = work.lib();
        let mut summaries = Vec::new();
        for entry in std::fs::read_dir(legacy).unwrap().filter_map(Result::ok) {
            let Some(summary) = crate::util::load_json::<store::Summary>(&entry.path().join("summary.json")) else { continue };
            let dest = lib.join(entry.file_name());
            std::fs::create_dir_all(&dest).unwrap();
            for name in ["project.json", "summary.json", super::super::cache::FILE] {
                let source = entry.path().join(name);
                if source.is_file() {
                    std::fs::copy(source, dest.join(name)).unwrap();
                }
            }
            summaries.push(summary);
        }
        assert!(!summaries.is_empty());
        let (tx, _) = unbounded();
        for summary in &summaries {
            let result = refresh_project(summary, Some(&originals), &lib, &Limits::default(), &AtomicBool::new(false), &tx).unwrap();
            assert!(!result.already && result.kept_previous.is_empty(), "{result:?}");
            assert_eq!(result.id, summary.id);
            let refreshed = project(&lib, &result.id);
            assert_eq!(refreshed.meta.converter, CONVERTER_VERSION);
            assert!(refreshed.meta.source_path.is_some_and(|p| p.starts_with(&originals) && p.exists()));
        }
        assert_eq!(std::fs::read_dir(&lib).unwrap().count(), summaries.len());
        eprintln!("{} bestaande projecten opnieuw omgezet", summaries.len());
    }

    /// Herimport die een eerder aanwezig bestand mist: vorige versie blijft, inclusief assets en cache.
    fn assert_keeps_previous(name: &str, wav: bool, mid: bool, missing: &str) {
        let w = Work::new(name);
        let lib = w.lib();
        let full = import(&gen_project(&w.0.join("Full"), true, true), &lib);
        let before = snapshot(&lib.join(&full.id));
        let partial = import(&gen_project(&w.0.join("Partial"), wav, mid), &lib);
        assert_eq!(partial.id, full.id, "zelfde Set, één projectkaart");
        assert!(!partial.already, "deze poging is geen cachehit");
        assert_eq!(partial.kept_previous, vec![missing.to_string()]);
        assert_eq!(snapshot(&lib.join(&full.id)), before, "project, assets en cache ongewijzigd");
        assert!(leftovers(&lib).is_empty(), "{:?}", leftovers(&lib));
        // Ook een oudere import zonder cache.json blijft behouden.
        std::fs::remove_file(lib.join(&full.id).join(crate::project::cache::FILE)).unwrap();
        let legacy = import(&gen_project(&w.0.join("Partial"), wav, mid), &lib);
        assert_eq!(legacy.kept_previous, vec![missing.to_string()]);
        // In een lege bibliotheek wordt het bestand gewoon als ontbrekend gemeld.
        let clean = w.0.join("clean");
        let alone = import(&gen_project(&w.0.join("Partial"), wav, mid), &clean);
        assert!(alone.kept_previous.is_empty());
        let p = project(&clean, &alone.id);
        assert!(p.report.missing_files.iter().any(|m| m.contains(missing)), "{:?}", p.report.missing_files);
    }

    #[test]
    fn missing_sample_keeps_previous_version() {
        assert_keeps_previous("keep-wav", false, true, WAV);
    }

    #[test]
    fn missing_light_file_keeps_previous_version() {
        assert_keeps_previous("keep-mid", true, false, MID);
    }

    #[test]
    fn full_reimport_with_changed_wav_replaces_previous_version() {
        let w = Work::new("changed");
        let lib = w.lib();
        let als = gen_project(&w.0.join("A"), true, true);
        let first = import(&als, &lib);
        let original = pulse_wav();
        assert_eq!(library_file(&lib, &first.id, "pulse.wav"), Some(original.clone()));
        // Zelfde lengte en kop, andere PCM-inhoud: de laatste frame wordt een impuls.
        let mut changed = original.clone();
        let n = changed.len();
        changed[n - 2..].copy_from_slice(&0x4000i16.to_le_bytes());
        std::fs::write(w.0.join("A").join(WAV), &changed).unwrap();
        let again = import(&als, &lib);
        assert!(!again.already, "gewijzigde WAV mag niet uit de cache komen");
        assert!(again.kept_previous.is_empty());
        assert_eq!(again.id, first.id);
        assert_eq!(library_file(&lib, &again.id, "pulse.wav"), Some(changed), "bibliotheek moet de bijgewerkte audio bevatten");
        assert!(leftovers(&lib).is_empty(), "back-up opgeruimd na geslaagd vervangen: {:?}", leftovers(&lib));
        assert!(import(&als, &lib).already);
    }

    #[test]
    fn ambiguous_sample_is_never_reused() {
        let w = Work::new("ambiguous");
        let dir = w.0.join("A");
        let als = gen_project(&dir, false, true);
        // Het relatieve pad klopt niet; twee bestanden met dezelfde naam elders.
        for d in ["X", "Y"] {
            std::fs::create_dir_all(dir.join(d)).unwrap();
            std::fs::write(dir.join(d).join("pulse.wav"), pulse_wav()).unwrap();
        }
        let lib = w.lib();
        assert!(!import(&als, &lib).already);
        assert!(!import(&als, &lib).already, "dubbelzinnige opzoeking moet steeds opnieuw beoordeeld worden");
    }

    /// Mappen voor de publish-tests: bestaande versie, nieuwe versie, back-uplocatie.
    fn publish_dirs(w: &Work) -> (PathBuf, PathBuf, PathBuf) {
        let (fin, stage, backup) = (w.0.join("final"), w.0.join("stage"), w.0.join(".backup"));
        std::fs::create_dir_all(&fin).unwrap();
        std::fs::write(fin.join("project.json"), b"old").unwrap();
        std::fs::create_dir_all(&stage).unwrap();
        std::fs::write(stage.join("project.json"), b"new").unwrap();
        (fin, stage, backup)
    }

    #[test]
    fn publish_stops_when_previous_cannot_be_set_aside() {
        let w = Work::new("pub-aside");
        let (fin, stage, backup) = publish_dirs(&w);
        let e = publish(&stage, &fin, &backup, &|a, b| if a == fin.as_path() { Err(std::io::Error::other("vergrendeld")) } else { std::fs::rename(a, b) }).unwrap_err().to_string();
        assert!(e.contains("niet veilig opzij"), "{e}");
        assert_eq!(std::fs::read(fin.join("project.json")).unwrap(), b"old");
        assert!(!backup.exists());
    }

    #[test]
    fn publish_restores_previous_when_placing_fails() {
        let w = Work::new("pub-restore");
        let (fin, stage, backup) = publish_dirs(&w);
        let e = publish(&stage, &fin, &backup, &|a, b| if a == stage.as_path() { Err(std::io::Error::other("schijf vol")) } else { std::fs::rename(a, b) }).unwrap_err().to_string();
        assert!(e.contains("ongewijzigd"), "{e}");
        assert_eq!(std::fs::read(fin.join("project.json")).unwrap(), b"old");
        assert!(!backup.exists());
    }

    #[test]
    fn publish_keeps_backup_when_restore_fails() {
        let w = Work::new("pub-backup");
        let (fin, stage, backup) = publish_dirs(&w);
        let e = publish(&stage, &fin, &backup, &|a, b| if a == stage.as_path() || a == backup.as_path() { Err(std::io::Error::other("geweigerd")) } else { std::fs::rename(a, b) })
            .unwrap_err()
            .to_string();
        assert!(e.contains("staat veilig in") && e.contains(".backup"), "{e}");
        assert_eq!(std::fs::read(backup.join("project.json")).unwrap(), b"old", "back-up blijft bestaan voor herstel");
    }

    /// E10 met de lokale fixtures (`test-projects/padplay-compatibility/`, niet in Git).
    #[test]
    fn e10_local_fixtures_keep_previous_version() {
        let fx = Path::new(env!("CARGO_MANIFEST_DIR")).join("test-projects/padplay-compatibility");
        if !fx.join("Controlled/Samples/pulse.wav").is_file() || !fx.join("Missing/Controlled.als").is_file() {
            eprintln!("E10-fixtures in {} ontbreken; overgeslagen (de zelfgemaakte varianten draaien wel)", fx.display());
            return;
        }
        let w = Work::new("e10");
        let lib = w.lib();
        let with = import(&fx.join("Controlled/Controlled.als"), &lib);
        assert_eq!(project(&lib, &with.id).samples.len(), 1);
        assert!(import(&fx.join("Controlled/Controlled.als"), &lib).already);
        let without = import(&fx.join("Missing/Controlled.als"), &lib);
        assert_eq!(without.id, with.id);
        assert!(!without.already);
        assert_eq!(without.kept_previous, vec!["Samples/pulse.wav".to_string()]);
        assert_eq!(project(&lib, &with.id).samples.len(), 1, "vorige versie behouden");
        let clean = import(&fx.join("Missing/Controlled.als"), &w.0.join("clean"));
        assert!(project(&w.0.join("clean"), &clean.id).report.missing_files.iter().any(|m| m.contains("pulse.wav")));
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
