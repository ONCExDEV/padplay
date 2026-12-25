//! Back-up: alles wat je zelf maakte in één ZIP, en weer terug.
//!
//! Terugzetten gebeurt in twee stappen. Eerst wordt de hele ZIP uitgepakt en gecontroleerd naast de
//! huidige gegevens. Pas bij de volgende start, als er niets meer open is, wisselen de mappen van
//! plek. Wat er stond blijft bewaard in `vorige`, dus ook terugzetten is terug te draaien.

use crate::util;
use anyhow::{Context, bail, ensure};
use serde::{Deserialize, Serialize};
use std::fs::{self, File};
use std::io::{BufReader, BufWriter, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// Blijft altijd staan: opnieuw te downloaden of te berekenen, of van dit programma zelf.
const KEEP: [&str; 8] = ["onderdelen", "soundfonts", "sporen", "padplay.lock", STAGE, PREVIOUS, AUTO, "fouten"];
/// Hier komen de automatische back-ups als je zelf geen map koos.
pub const AUTO: &str = "back-ups";
const AUTO_NAME: &str = "PadPlay automatisch ";
const STAGE: &str = "herstel";
const PREVIOUS: &str = "vorige";
const PROJECTS: &str = "projects";
const MANIFEST: &str = "padplay-backup.json";
const FORMAT: u32 = 1;

/// Wat er in een back-up zit.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Manifest {
    pub format: u32,
    pub app: String,
    /// Leesbare datum.
    pub when: String,
    pub covers: usize,
    /// Geïmporteerde projecten; `None` = niet meegenomen (dan blijven de huidige staan).
    pub projects: Option<usize>,
}

const MONTHS: [&str; 12] = ["januari", "februari", "maart", "april", "mei", "juni", "juli", "augustus", "september", "oktober", "november", "december"];
const MONTHS_EN: [&str; 12] = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];

/// Een bewaarde datum in de taal van de app.
pub fn shown_when(when: &str) -> String {
    if !crate::i18n::english() {
        return when.to_string();
    }
    when.split(' ').map(|w| MONTHS.iter().position(|m| *m == w).map_or(w, |i| MONTHS_EN[i])).collect::<Vec<_>>().join(" ")
}

/// Datum en tijd op deze computer.
#[derive(Clone, Copy, Debug)]
pub struct Moment {
    pub year: u16,
    pub month: u16,
    pub day: u16,
    pub hour: u16,
    pub minute: u16,
}

impl Moment {
    pub fn now() -> Self {
        #[cfg(windows)]
        {
            // SAFETY: vult en geeft alleen een los blokje gegevens terug.
            let t = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
            Self { year: t.wYear, month: t.wMonth, day: t.wDay, hour: t.wHour, minute: t.wMinute }
        }
        #[cfg(not(windows))]
        Self { year: 2000, month: 1, day: 1, hour: 0, minute: 0 }
    }

    /// Zo staat het in back-ups en instellingen (altijd Nederlands); tonen gaat met `shown_when`.
    pub fn text(&self) -> String {
        format!("{} {} {}, {:02}:{:02}", self.day, MONTHS[usize::from(self.month.clamp(1, 12)) - 1], self.year, self.hour, self.minute)
    }

    pub fn file_name(&self) -> String {
        tf!("PadPlay back-up {}-{:02}-{:02} {:02}.{:02}.zip", "PadPlay backup {}-{:02}-{:02} {:02}.{:02}.zip", self.year, self.month, self.day, self.hour, self.minute)
    }
}

/// Zoveel automatische back-ups blijven er staan; samen niet groter dan `AUTO_BYTES`.
const AUTO_KEEP: usize = 7;
const AUTO_BYTES: u64 = 1_000_000_000;

/// De back-up van vandaag maken (zonder projecten) en de oudste opruimen. Alleen bestanden die hier
/// zelf gemaakt zijn worden ooit weggehaald.
pub fn save_auto(root: &Path, dir: &Path) -> anyhow::Result<()> {
    let m = Moment::now();
    let to = free_name(dir, &format!("{AUTO_NAME}{}-{:02}-{:02}.zip", m.year, m.month, m.day));
    save(root, &to, false, &mut |_| true)?;
    tidy_auto(dir, AUTO_KEEP, AUTO_BYTES);
    Ok(())
}

fn tidy_auto(dir: &Path, keep: usize, bytes: u64) {
    let mut own: Vec<(std::time::SystemTime, PathBuf, u64)> = fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.file_name().to_str().is_some_and(|n| n.starts_with(AUTO_NAME) && n.ends_with(".zip")))
        .filter_map(|e| e.metadata().ok().and_then(|m| Some((m.modified().ok()?, e.path(), m.len()))))
        .collect();
    own.sort_by(|a, b| b.cmp(a));
    let mut total = 0;
    for (i, (_, p, size)) in own.into_iter().enumerate() {
        total += size;
        // De twee nieuwste altijd, hoe groot ook.
        if i >= 2 && (i >= keep || total > bytes) {
            let _ = fs::remove_file(p);
        }
    }
}

/// Een bestandsnaam die nog niet bestaat.
pub fn free_name(dir: &Path, name: &str) -> PathBuf {
    let stem = name.strip_suffix(".zip").unwrap_or(name);
    (1..).map(|i| dir.join(if i == 1 { format!("{stem}.zip") } else { format!("{stem} ({i}).zip") })).find(|p| !p.exists()).expect("er is altijd een vrije naam")
}

fn files(root: &Path, dir: &Path, out: &mut Vec<(PathBuf, u64)>) -> std::io::Result<()> {
    for e in fs::read_dir(dir)? {
        let e = e?;
        let (path, meta) = (e.path(), e.metadata()?);
        if dir == root && KEEP.iter().any(|k| e.file_name().eq_ignore_ascii_case(k)) {
            continue;
        }
        if meta.is_dir() {
            files(root, &path, out)?;
        } else if meta.is_file() && !path.extension().is_some_and(|x| x == "tmp" || x == "part") {
            out.push((path, meta.len()));
        }
    }
    Ok(())
}

/// Aantal covers en projecten in een gegevensmap.
fn count(root: &Path) -> (usize, usize) {
    let covers = fs::read_dir(root.join("versions"))
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| util::load_json::<serde_json::Value>(&e.path()))
        .filter_map(|v| v.get("list").and_then(|l| l.as_array()).map(Vec::len))
        .sum();
    let projects = fs::read_dir(root.join(PROJECTS)).into_iter().flatten().flatten().filter(|e| e.path().is_dir()).count();
    (covers, projects)
}

/// Alles uit `root` in `to` bewaren. `tell` krijgt de voortgang (0..1); `false` = stoppen.
pub fn save(root: &Path, to: &Path, projects: bool, tell: &mut dyn FnMut(f32) -> bool) -> anyhow::Result<Manifest> {
    ensure!(util::may_write(to), t!("de AI bewaart alleen in zijn eigen map", "the AI only saves in its own folder"));
    let part = to.with_extension("zip.part");
    let r = write(root, &part, projects, tell).and_then(|m| {
        // Pas een echte back-up als hij ook weer te lezen is.
        read_manifest(&part)?;
        fs::rename(&part, to)?;
        Ok(m)
    });
    if r.is_err() {
        let _ = fs::remove_file(&part);
    }
    r
}

fn write(root: &Path, to: &Path, projects: bool, tell: &mut dyn FnMut(f32) -> bool) -> anyhow::Result<Manifest> {
    let mut list = Vec::new();
    files(root, root, &mut list)?;
    if !projects {
        list.retain(|(p, _)| !p.starts_with(root.join(PROJECTS)));
    }
    let (covers, n) = count(root);
    let manifest = Manifest { format: FORMAT, app: env!("CARGO_PKG_VERSION").into(), when: Moment::now().text(), covers, projects: projects.then_some(n) };
    if let Some(dir) = to.parent() {
        fs::create_dir_all(dir).context(t!("de map kan niet gemaakt worden", "cannot create the folder"))?;
    }
    let mut zip = zip::ZipWriter::new(BufWriter::new(File::create(to).context(t!("hier kan niets bewaard worden", "cannot save here"))?));
    let small = zip::write::SimpleFileOptions::default();
    // Geluid en plaatjes zijn al zo klein als ze worden.
    let plain = small.compression_method(zip::CompressionMethod::Stored);
    zip.start_file(MANIFEST, small)?;
    zip.write_all(&serde_json::to_vec_pretty(&manifest)?)?;
    let total: u64 = list.iter().map(|f| f.1).sum::<u64>().max(1);
    let mut done = 0u64;
    let mut buf = vec![0u8; 1 << 18];
    for (path, size) in list {
        let name = path.strip_prefix(root)?.components().map(|c| c.as_os_str().to_string_lossy()).collect::<Vec<_>>().join("/");
        let text = path.extension().is_some_and(|e| e == "json");
        // Net weggegooid of vervangen terwijl we bezig waren: overslaan.
        let Ok(mut f) = File::open(&path) else { continue };
        zip.start_file(name, if text { small } else { plain }.large_file(size > 2_000_000_000))?;
        loop {
            let n = f.read(&mut buf)?;
            if n == 0 {
                break;
            }
            zip.write_all(&buf[..n])?;
            done += n as u64;
            ensure!(tell((done as f64 / total as f64).min(1.0) as f32), "gestopt");
        }
    }
    zip.finish()?.flush()?;
    Ok(manifest)
}

fn open(zip: &Path) -> anyhow::Result<zip::ZipArchive<BufReader<File>>> {
    zip::ZipArchive::new(BufReader::new(File::open(zip)?)).context(t!("dit bestand is geen back-up of is beschadigd", "this file is not a backup or is damaged"))
}

/// Wat zit erin? Meteen de controle of dit echt een back-up van PadPlay is.
pub fn read_manifest(zip: &Path) -> anyhow::Result<Manifest> {
    let mut z = open(zip)?;
    let Ok(f) = z.by_name(MANIFEST) else { bail!(t!("dit is geen back-up van PadPlay", "this is not a PadPlay backup")) };
    let mut text = Vec::new();
    f.take(1 << 20).read_to_end(&mut text)?;
    let m: Manifest = serde_json::from_slice(&text).context(t!("deze back-up is beschadigd", "this backup is damaged"))?;
    ensure!(m.format >= 1, t!("deze back-up is beschadigd", "this backup is damaged"));
    ensure!(m.format <= FORMAT, t!("deze back-up komt uit een nieuwere PadPlay. Werk PadPlay eerst bij", "this backup comes from a newer PadPlay. Update PadPlay first"));
    Ok(m)
}

/// De back-up uitpakken en klaarzetten. Bij de volgende start wisselt `finish` hem om.
pub fn prepare(root: &Path, zip: &Path, tell: &mut dyn FnMut(f32) -> bool) -> anyhow::Result<()> {
    let manifest = read_manifest(zip)?;
    let stage = root.join(STAGE);
    let _ = fs::remove_dir_all(&stage);
    let r = unpack(&stage, zip, tell).and_then(|_| util::save_json(&stage.join("plan.json"), &Plan { projects: manifest.projects.is_some() }));
    if r.is_err() {
        let _ = fs::remove_dir_all(&stage);
    }
    r
}

fn unpack(stage: &Path, zip: &Path, tell: &mut dyn FnMut(f32) -> bool) -> anyhow::Result<()> {
    let fresh = stage.join("nieuw");
    fs::create_dir_all(&fresh)?;
    let mut z = open(zip)?;
    let total: u64 = (0..z.len()).filter_map(|i| z.by_index_raw(i).ok().map(|f| f.size())).sum::<u64>().max(1);
    let mut done = 0u64;
    let mut buf = vec![0u8; 1 << 18];
    for i in 0..z.len() {
        let mut f = z.by_index(i)?;
        let label = f.name().context(t!("deze back-up is beschadigd", "this backup is damaged"))?.into_owned();
        if label == MANIFEST || f.is_dir() {
            continue;
        }
        // Geen paden die buiten de map uitkomen.
        let name = f.enclosed_name().with_context(|| tf!("vreemd bestand in de back-up: {label}", "unexpected file in the backup: {label}"))?;
        let top = name.components().next().map(|c| c.as_os_str().to_os_string()).unwrap_or_default();
        if KEEP.iter().any(|k| top.eq_ignore_ascii_case(k)) {
            continue;
        }
        let to = fresh.join(&name);
        if let Some(dir) = to.parent() {
            fs::create_dir_all(dir)?;
        }
        let mut out = BufWriter::new(File::create(&to)?);
        loop {
            // Aan het eind van elk bestand controleert de ZIP zelf of alles klopt.
            let n = f.read(&mut buf).context(t!("deze back-up is beschadigd", "this backup is damaged"))?;
            if n == 0 {
                break;
            }
            out.write_all(&buf[..n]).context(t!("er is te weinig ruimte op de schijf", "there is not enough space on the disk"))?;
            done += n as u64;
            ensure!(tell((done as f64 / total as f64).min(1.0) as f32), "gestopt");
        }
        out.flush()?;
    }
    Ok(())
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Plan {
    /// Worden de projecten ook vervangen?
    projects: bool,
}

/// Staat er nog iets van vóór het terugzetten?
pub fn can_undo(root: &Path) -> bool {
    root.join(PREVIOUS).join("plan.json").is_file()
}

/// Klaarzetten wat er stond vóór de laatste keer terugzetten.
pub fn prepare_undo(root: &Path) -> anyhow::Result<()> {
    let (stage, prev) = (root.join(STAGE), root.join(PREVIOUS));
    let plan: Plan = util::load_json(&prev.join("plan.json")).context(t!("er is niets om terug te draaien", "there is nothing to undo"))?;
    let _ = fs::remove_dir_all(&stage);
    fs::create_dir_all(&stage)?;
    fs::rename(prev.join("data"), stage.join("nieuw"))?;
    let _ = fs::remove_dir_all(&prev);
    util::save_json(&stage.join("plan.json"), &plan)
}

/// Alles uit `from` naar `to`; gaat er iets mis, dan gaat alles weer terug.
fn move_all(from: &Path, to: &Path, skip: &dyn Fn(&str) -> bool) -> anyhow::Result<()> {
    fs::create_dir_all(to)?;
    let names: Vec<_> = fs::read_dir(from)?.flatten().map(|e| e.file_name()).filter(|n| !skip(&n.to_string_lossy())).collect();
    let mut moved = Vec::new();
    for n in names {
        // Een virusscanner houdt een bestand soms heel even vast.
        let r = (0..10).find_map(|k| match fs::rename(from.join(&n), to.join(&n)) {
            Ok(()) => Some(Ok(())),
            Err(e) if k == 9 => Some(Err(e)),
            Err(_) => {
                std::thread::sleep(std::time::Duration::from_millis(100));
                None
            }
        });
        if let Some(Err(e)) = r {
            for m in moved {
                let _ = fs::rename(to.join(&m), from.join(&m));
            }
            return Err(e).with_context(|| tf!("{} is nog in gebruik", "{} is still in use", n.to_string_lossy()));
        }
        moved.push(n);
    }
    Ok(())
}

/// Bij het opstarten, voor er iets gelezen wordt: een klaargezette back-up omwisselen.
/// `None` = er stond niets klaar.
pub fn finish(root: &Path) -> Option<anyhow::Result<()>> {
    let stage = root.join(STAGE);
    if !stage.exists() {
        return None;
    }
    let Some(plan) = util::load_json::<Plan>(&stage.join("plan.json")) else {
        // Nooit afgemaakt: opruimen.
        let _ = fs::remove_dir_all(&stage);
        return None;
    };
    let (fresh, old, half) = (stage.join("nieuw"), stage.join("oud"), stage.join("halverwege"));
    let keep = |n: &str| KEEP.iter().any(|k| k.eq_ignore_ascii_case(n)) || (!plan.projects && n == PROJECTS);
    let r = (|| {
        if !half.exists() {
            move_all(root, &old, &keep)?;
            fs::write(&half, b"")?;
        }
        if let Err(e) = move_all(&fresh, root, &|_| false) {
            move_all(&old, root, &|_| false)?;
            return Err(e);
        }
        let prev = root.join(PREVIOUS);
        let _ = fs::remove_dir_all(&prev);
        fs::create_dir_all(&prev)?;
        fs::rename(&old, prev.join("data"))?;
        util::save_json(&prev.join("plan.json"), &plan)
    })();
    // Nooit weggooien wat nog niet terug op zijn plek staat; de volgende start probeert het opnieuw.
    if fs::read_dir(&old).map_or(true, |mut d| d.next().is_none()) {
        let _ = fs::remove_dir_all(&stage);
    }
    Some(r)
}

static OUTCOME: OnceLock<Result<(), String>> = OnceLock::new();

/// `finish` voor de echte gegevensmap; de app vertelt daarna hoe het ging.
pub fn finish_at_start() {
    if let Some(r) = finish(&util::data_dir()) {
        let _ = OUTCOME.set(r.map_err(|e| format!("{e:#}")));
    }
}

pub fn outcome() -> Option<&'static Result<(), String>> {
    OUTCOME.get()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_are_stored_in_dutch_and_shown_in_the_chosen_language() {
        let when = Moment { year: 2026, month: 3, day: 5, hour: 9, minute: 7 }.text();
        assert_eq!((when.as_str(), shown_when(&when).as_str()), ("5 maart 2026, 09:07", "5 maart 2026, 09:07"));
        crate::i18n::set(crate::i18n::Language::English);
        assert_eq!(shown_when(&when), "5 March 2026, 09:07");
        assert_eq!(Moment { year: 2026, month: 3, day: 5, hour: 9, minute: 7 }.text(), when);
    }

    fn put(root: &Path, name: &str, text: &str) {
        let p = root.join(name);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, text).unwrap();
    }

    fn get(root: &Path, name: &str) -> Option<String> {
        fs::read_to_string(root.join(name)).ok()
    }

    /// Een gevulde gegevensmap.
    fn filled(root: &Path) {
        put(root, "config.json", "oud");
        put(root, "versions/a.json", r#"{"list":[{},{}]}"#);
        put(root, "projects/p1/project.json", "{}");
        put(root, "projects/p1/samples/a.wav", "geluid");
        put(root, "sporen/a/drums.flac", "groot");
        put(root, "onderdelen/splitsen/liedje.onnx", "model");
        put(root, "padplay.lock", "");
        put(root, "maps/half.tmp", "weg");
    }

    #[test]
    fn a_backup_comes_back_whole_and_can_be_undone() {
        let dir = tempfile::tempdir().unwrap();
        let (root, zip) = (dir.path().join("data"), dir.path().join("b.zip"));
        filled(&root);
        let m = save(&root, &zip, true, &mut |_| true).unwrap();
        assert_eq!((m.covers, m.projects), (2, Some(1)));
        assert_eq!(read_manifest(&zip).unwrap(), m);
        let names: Vec<String> = open(&zip).unwrap().file_names().map(|n| n.unwrap().into_owned()).collect();
        assert!(!names.iter().any(|n| n.contains("sporen") || n.contains("onnx") || n.contains("lock") || n.contains("tmp")), "{names:?}");

        put(&root, "config.json", "nieuw");
        put(&root, "looper/later.json", "x");
        fs::remove_dir_all(root.join("projects")).unwrap();
        prepare(&root, &zip, &mut |_| true).unwrap();
        // Tot de volgende start verandert er niets.
        assert_eq!(get(&root, "config.json").as_deref(), Some("nieuw"));
        finish(&root).unwrap().unwrap();
        assert_eq!(get(&root, "config.json").as_deref(), Some("oud"));
        assert_eq!(get(&root, "projects/p1/samples/a.wav").as_deref(), Some("geluid"));
        assert_eq!(get(&root, "looper/later.json"), None);
        assert_eq!(get(&root, "sporen/a/drums.flac").as_deref(), Some("groot"));
        assert!(finish(&root).is_none() && !root.join(STAGE).exists());

        assert!(can_undo(&root));
        prepare_undo(&root).unwrap();
        finish(&root).unwrap().unwrap();
        assert_eq!(get(&root, "config.json").as_deref(), Some("nieuw"));
        assert_eq!(get(&root, "looper/later.json").as_deref(), Some("x"));
        assert!(get(&root, "projects/p1/project.json").is_none());
    }

    #[test]
    fn without_projects_the_current_ones_stay() {
        let dir = tempfile::tempdir().unwrap();
        let (root, zip) = (dir.path().join("data"), dir.path().join("b.zip"));
        filled(&root);
        assert_eq!(save(&root, &zip, false, &mut |_| true).unwrap().projects, None);
        put(&root, "projects/p2/project.json", "later");
        prepare(&root, &zip, &mut |_| true).unwrap();
        finish(&root).unwrap().unwrap();
        assert_eq!(get(&root, "projects/p2/project.json").as_deref(), Some("later"));
        assert_eq!(get(&root, "projects/p1/samples/a.wav").as_deref(), Some("geluid"));
    }

    #[test]
    fn a_crash_halfway_is_finished_next_time() {
        let dir = tempfile::tempdir().unwrap();
        let (root, zip) = (dir.path().join("data"), dir.path().join("b.zip"));
        filled(&root);
        save(&root, &zip, true, &mut |_| true).unwrap();
        put(&root, "config.json", "nieuw");
        prepare(&root, &zip, &mut |_| true).unwrap();
        // Alsof de stroom uitviel nadat het oude opzij ging en het eerste nieuwe er al stond.
        let stage = root.join(STAGE);
        move_all(&root, &stage.join("oud"), &|n| KEEP.contains(&n)).unwrap();
        fs::write(stage.join("halverwege"), b"").unwrap();
        fs::rename(stage.join("nieuw/config.json"), root.join("config.json")).unwrap();
        finish(&root).unwrap().unwrap();
        assert_eq!(get(&root, "config.json").as_deref(), Some("oud"));
        assert_eq!(get(&root, "versions/a.json").as_deref(), Some(r#"{"list":[{},{}]}"#));
        prepare_undo(&root).unwrap();
        finish(&root).unwrap().unwrap();
        assert_eq!(get(&root, "config.json").as_deref(), Some("nieuw"));
    }

    #[test]
    fn foreign_and_damaged_files_are_refused() {
        let dir = tempfile::tempdir().unwrap();
        let (root, zip) = (dir.path().join("data"), dir.path().join("b.zip"));
        filled(&root);
        // Een gewone ZIP.
        let make = |files: &[(&str, &str)]| {
            let mut z = zip::ZipWriter::new(File::create(&zip).unwrap());
            for (n, t) in files {
                z.start_file(*n, zip::write::SimpleFileOptions::default()).unwrap();
                z.write_all(t.as_bytes()).unwrap();
            }
            z.finish().unwrap();
        };
        make(&[("liedje.mp3", "x")]);
        assert!(prepare(&root, &zip, &mut |_| true).is_err());
        make(&[(MANIFEST, r#"{"format":99}"#)]);
        assert!(prepare(&root, &zip, &mut |_| true).unwrap_err().to_string().contains("nieuwere"));
        // Een pad dat naar buiten wijst.
        make(&[(MANIFEST, r#"{"format":1}"#), ("../buiten.txt", "x")]);
        assert!(prepare(&root, &zip, &mut |_| true).is_err());
        assert!(!dir.path().join("buiten.txt").exists());
        // Beschadigd onderweg.
        save(&root, &zip, true, &mut |_| true).unwrap();
        let mut data = fs::read(&zip).unwrap();
        let at = data.windows(6).position(|w| w == b"geluid").unwrap();
        data[at] ^= 0xff;
        fs::write(&zip, data).unwrap();
        assert!(prepare(&root, &zip, &mut |_| true).is_err());
        assert!(finish(&root).is_none());
        assert_eq!(get(&root, "config.json").as_deref(), Some("oud"));
    }

    #[test]
    fn automatic_backups_only_clean_up_after_themselves() {
        let dir = tempfile::tempdir().unwrap();
        let (root, to) = (dir.path().join("data"), dir.path().join("data").join(AUTO));
        filled(&root);
        put(&to, "PadPlay back-up 2026-01-01 10.00.zip", "zelf gemaakt");
        for i in 0..9 {
            put(&to, &format!("PadPlay automatisch 2026-01-0{i}.zip"), "oud");
            std::thread::sleep(std::time::Duration::from_millis(15));
        }
        save_auto(&root, &to).unwrap();
        let mut names: Vec<String> = fs::read_dir(&to).unwrap().flatten().map(|e| e.file_name().to_string_lossy().to_string()).collect();
        names.sort();
        assert_eq!(names.iter().filter(|n| n.starts_with(AUTO_NAME)).count(), AUTO_KEEP);
        assert!(names.contains(&"PadPlay back-up 2026-01-01 10.00.zip".to_string()));
        assert!(names.contains(&"PadPlay automatisch 2026-01-08.zip".to_string()) && !names.contains(&"PadPlay automatisch 2026-01-00.zip".to_string()));
        // De nieuwe is echt te lezen, en bevat de andere back-ups niet.
        let new = names.iter().filter(|n| n.starts_with(AUTO_NAME)).map(|n| to.join(n)).find(|p| read_manifest(p).is_ok()).unwrap();
        let z = open(&new).unwrap();
        assert!(z.file_names().filter_map(Result::ok).all(|n| !n.starts_with(AUTO)));
        // Te groot samen: de twee nieuwste blijven.
        tidy_auto(&to, AUTO_KEEP, 1);
        assert_eq!(fs::read_dir(&to).unwrap().count(), 3);
    }

    #[test]
    fn stopping_leaves_nothing_behind() {
        let dir = tempfile::tempdir().unwrap();
        let (root, zip) = (dir.path().join("data"), dir.path().join("b.zip"));
        filled(&root);
        assert!(save(&root, &zip, true, &mut |_| false).is_err());
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
    }
}
