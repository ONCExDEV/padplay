//! Kleine hulpmiddelen: opslagmappen, hashes en een simpele random-generator.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};

/// De map van de AI, als dit programma voor de AI werkt (zie `mcp`).
static AI_HOME: OnceLock<PathBuf> = OnceLock::new();

/// Vanaf nu werkt alles in dit programma in de map van de AI. Meteen bij het starten aanroepen.
pub fn enter_ai_home(dir: PathBuf) {
    let _ = AI_HOME.set(dir);
}

/// `Some` als dit programma voor de AI werkt: dan mag er niets buiten deze map geschreven worden.
pub fn ai_home() -> Option<&'static Path> {
    AI_HOME.get().map(PathBuf::as_path)
}

/// Mag hier geschreven worden? Voor de gebruiker altijd, voor de AI alleen in zijn eigen map.
pub fn may_write(path: &Path) -> bool {
    ai_home().is_none_or(|home| path.starts_with(home) && !path.components().any(|c| c == std::path::Component::ParentDir))
}

/// Map waar PadPlay zijn gegevens bewaart (%APPDATA%\PadPlay op Windows).
pub fn data_dir() -> PathBuf {
    if let Some(home) = ai_home() {
        let _ = std::fs::create_dir_all(home);
        return home.to_path_buf();
    }
    if let Ok(dir) = std::env::var("PADPLAY_DATA_DIR") {
        let p = PathBuf::from(dir);
        let _ = std::fs::create_dir_all(&p);
        return p;
    }
    let p = directories::ProjectDirs::from("", "", "PadPlay").map(|d| d.data_dir().to_path_buf()).unwrap_or_else(|| std::env::temp_dir().join("PadPlay"));
    let _ = std::fs::create_dir_all(&p);
    p
}

pub fn sub_dir(name: &str) -> PathBuf {
    let p = data_dir().join(name);
    let _ = std::fs::create_dir_all(&p);
    p
}

/// FNV-1a 64-bit hash.
pub fn fnv1a(bytes: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in bytes {
        h ^= *b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

/// Sleutel voor een audiobestand: pad + grootte + wijzigdatum.
pub fn file_key(path: &Path) -> String {
    let meta = std::fs::metadata(path).ok();
    let size = meta.as_ref().map(|m| m.len()).unwrap_or(0);
    let mtime = meta.and_then(|m| m.modified().ok()).and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_secs()).unwrap_or(0);
    key_from(path, size, mtime)
}

/// Zelfde sleutel als `file_key`, maar met grootte en tijd die al bekend zijn (geen schijftoegang).
pub fn key_from(path: &Path, size: u64, mtime: u64) -> String {
    let s = format!("{}|{size}|{mtime}", path.to_string_lossy().to_lowercase());
    format!("{:016x}", fnv1a(s.as_bytes()))
}

/// Schrijf JSON veilig weg: eerst naar een tijdelijk bestand, dat echt op de schijf staat voordat
/// het de plek van het oude inneemt. Valt de stroom uit, dan is of het oude of het nieuwe er nog.
/// Een bestand dat eerder niet te lezen was, wordt eerst opzij gezet (zie [`load_kept`]).
pub fn save_json<T: serde::Serialize>(path: &Path, value: &T) -> anyhow::Result<()> {
    use std::io::Write;
    static NEXT: AtomicU64 = AtomicU64::new(0);
    if !may_write(path) {
        anyhow::bail!(t!("dit hoort niet bij de map van de AI", "this is not part of the AI's folder"));
    }
    let bytes = serde_json::to_vec(value)?;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    set_aside(path)?;
    // Een eigen naam per keer: twee threads die hetzelfde bewaren schrijven niet door elkaar.
    let tmp = path.with_extension(format!("{}-{}.tmp", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
    let write = || -> std::io::Result<()> {
        let mut f = std::fs::File::create(&tmp)?;
        f.write_all(&bytes)?;
        f.sync_all()?;
        drop(f);
        std::fs::rename(&tmp, path)
    };
    if let Err(e) = write() {
        let _ = std::fs::remove_file(&tmp);
        return Err(e.into());
    }
    Ok(())
}

pub fn load_json<T: serde::de::DeserializeOwned>(path: &Path) -> Option<T> {
    let bytes = std::fs::read(path).ok()?;
    serde_json::from_slice(&bytes).ok()
}

// ---------- gegevens van de gebruiker ----------

/// Bestanden met gegevens van de gebruiker die er wel zijn, maar niet (helemaal) te lezen waren.
static UNREADABLE: Mutex<Option<HashSet<PathBuf>>> = Mutex::new(None);
/// Bestanden die bij de laatste poging niet bewaard konden worden.
static UNSAVED: Mutex<Option<HashSet<PathBuf>>> = Mutex::new(None);
/// Wat de gebruiker hierover moet weten.
static PROBLEMS: Mutex<Vec<String>> = Mutex::new(Vec::new());

fn with<R>(set: &Mutex<Option<HashSet<PathBuf>>>, f: impl FnOnce(&mut HashSet<PathBuf>) -> R) -> R {
    f(set.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_default())
}

/// De volgende melding over bewaren of laden (elke melding komt één keer).
pub fn next_problem() -> Option<String> {
    let mut p = PROBLEMS.lock().unwrap_or_else(|e| e.into_inner());
    (!p.is_empty()).then(|| p.remove(0))
}

fn problem(text: String) {
    PROBLEMS.lock().unwrap_or_else(|e| e.into_inner()).push(text);
}

/// Gegevens van de gebruiker lezen. Is een deel niet te lezen (beschadigd, of uit een andere
/// versie), dan blijft de rest gewoon behouden, en gaat het oorspronkelijke bestand opzij voordat
/// er iets overheen geschreven wordt. `what` is hoe het in de melding heet.
pub fn load_kept<T: serde::de::DeserializeOwned>(path: &Path, what: &str) -> Option<T> {
    let bytes = match std::fs::read(path) {
        Ok(b) => b,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return None,
        Err(e) => {
            // Even bezet of geen toegang: niet doen alsof er niets was.
            if with(&UNREADABLE, |s| s.insert(path.to_path_buf())) {
                problem(tf!("{what}: het bestand is nu niet te lezen ({e})", "{what}: the file cannot be read right now ({e})"));
            }
            return None;
        }
    };
    if let Ok(v) = serde_json::from_slice(&bytes) {
        with(&UNREADABLE, |s| s.remove(path));
        return Some(v);
    }
    let fixed = serde_json::from_slice::<serde_json::Value>(&bytes).ok().and_then(mend);
    if with(&UNREADABLE, |s| s.insert(path.to_path_buf())) {
        let rest = if fixed.is_some() { t!("de rest is behouden", "the rest was kept") } else { t!("PadPlay begint daar opnieuw", "PadPlay starts fresh there") };
        problem(tf!("{what}: een deel was beschadigd; {rest}. Het oude bestand blijft bewaard", "{what}: part of the file was damaged; {rest}. The old file is still there"));
    }
    fixed
}

/// Gegevens van de gebruiker bewaren; lukt het niet, dan krijgt de gebruiker dat één keer te zien.
pub fn save_kept<T: serde::Serialize>(path: &Path, value: &T, what: &str) -> bool {
    match save_json(path, value) {
        Ok(()) => {
            with(&UNSAVED, |s| s.remove(path));
            true
        }
        Err(e) => {
            if with(&UNSAVED, |s| s.insert(path.to_path_buf())) {
                problem(tf!("{what} bewaren lukt niet: {e}", "Cannot save {what}: {e}"));
            }
            false
        }
    }
}

/// Een leeg geworden bestand weghalen, behalve als het alleen leeg lijkt doordat het niet te lezen was.
pub fn remove_kept(path: &Path) {
    if !with(&UNREADABLE, |s| s.contains(path)) {
        let _ = std::fs::remove_file(path);
    }
}

/// Een onleesbaar bestand een andere naam geven, zodat bewaren het niet overschrijft.
fn set_aside(path: &Path) -> std::io::Result<()> {
    if !with(&UNREADABLE, |s| s.contains(path)) {
        return Ok(());
    }
    if path.exists() {
        let name = path.file_name().map(|f| f.to_string_lossy().to_string()).unwrap_or_default();
        let free = (1..).map(|n| path.with_file_name(format!("{name}.beschadigd-{n}"))).find(|p| !p.exists());
        std::fs::rename(path, free.unwrap_or_else(|| path.with_extension("beschadigd")))?;
    }
    with(&UNREADABLE, |s| s.remove(path));
    Ok(())
}

/// Alles uit `v` houden wat wel past: van een object de goede velden, van een lijst de goede
/// onderdelen. `None` als zelfs een leeg object niet past.
fn mend<T: serde::de::DeserializeOwned>(v: serde_json::Value) -> Option<T> {
    use serde_json::Value;
    /// Probeert steeds een heel stel tegelijk en deelt dat pas op als er iets in niet past: zo blijft
    /// het ook bij duizenden liedjes vlot.
    fn fill(root: &mut Value, at: &str, from: Value, fits: &dyn Fn(&Value) -> bool) {
        let (mut todo, list): (Vec<Vec<(String, Value)>>, bool) = match from {
            Value::Object(m) => (vec![m.into_iter().collect()], false),
            Value::Array(l) => (vec![l.into_iter().map(|v| (String::new(), v)).collect()], true),
            _ => return,
        };
        while let Some(mut part) = todo.pop() {
            match root.pointer_mut(at) {
                Some(Value::Object(here)) => here.extend(part.iter().cloned()),
                Some(Value::Array(here)) => here.extend(part.iter().map(|p| p.1.clone())),
                _ => return,
            }
            if part.is_empty() || fits(root) {
                continue;
            }
            match root.pointer_mut(at) {
                Some(Value::Object(here)) => part.iter().for_each(|p| drop(here.remove(&p.0))),
                Some(Value::Array(here)) => here.truncate(here.len() - part.len()),
                _ => return,
            }
            if part.len() > 1 {
                let rest = part.split_off(part.len() / 2);
                todo.push(rest);
                todo.push(part);
            } else if !list && let Some((k, v)) = part.pop() {
                // Eén veld dat niet past: misschien past een deel van de inhoud wel.
                let empty = match &v {
                    Value::Object(_) => Value::Object(Default::default()),
                    Value::Array(_) => Value::Array(Vec::new()),
                    _ => continue,
                };
                let Some(Value::Object(here)) = root.pointer_mut(at) else { return };
                here.insert(k.clone(), empty);
                if fits(root) {
                    fill(root, &format!("{at}/{}", k.replace('~', "~0").replace('/', "~1")), v, fits);
                } else if let Some(Value::Object(here)) = root.pointer_mut(at) {
                    here.remove(&k);
                }
            }
        }
    }
    let fits = |v: &Value| T::deserialize(v).is_ok();
    let mut root = Value::Object(Default::default());
    if !v.is_object() || !fits(&root) {
        return None;
    }
    fill(&mut root, "", v, &fits);
    T::deserialize(root).ok()
}

/// Deterministische random-generator (xorshift64*), zodat dezelfde song steeds hetzelfde patroon geeft.
#[derive(Clone, Debug)]
pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u64) -> Self {
        Self(seed.max(1) ^ 0x9E3779B97F4A7C15)
    }

    pub fn next_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545F4914F6CDD1D)
    }

    pub fn below(&mut self, n: usize) -> usize {
        if n == 0 { 0 } else { (self.next_u64() % n as u64) as usize }
    }

    pub fn float(&mut self) -> f32 {
        (self.next_u64() >> 40) as f32 / (1u64 << 24) as f32
    }
}

/// Tijd als m:ss.
pub fn fmt_time(secs: f64) -> String {
    let s = secs.max(0.0) as u64;
    format!("{}:{:02}", s / 60, s % 60)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde::{Deserialize, Serialize};

    #[derive(Debug, Default, PartialEq, Serialize, Deserialize)]
    #[serde(default)]
    struct Inner {
        a: u32,
        b: u32,
    }

    #[derive(Debug, Default, PartialEq, Serialize, Deserialize)]
    #[serde(default)]
    struct Outer {
        name: String,
        inner: Inner,
        list: Vec<(u32, String)>,
    }

    fn problems_about(what: &str) -> usize {
        let mut p = PROBLEMS.lock().unwrap();
        let n = p.iter().filter(|t| t.starts_with(what)).count();
        p.retain(|t| !t.starts_with(what));
        n
    }

    #[test]
    fn one_bad_value_does_not_throw_away_the_rest() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("x.json");
        let text = r#"{"name":"mijn","inner":{"a":"kapot","b":7},"list":[[1,"een"],[2],[3,"drie"]],"later":true}"#;
        std::fs::write(&p, text).unwrap();
        let v: Outer = load_kept(&p, "Test-deel").unwrap();
        assert_eq!(v, Outer { name: "mijn".into(), inner: Inner { a: 0, b: 7 }, list: vec![(1, "een".into()), (3, "drie".into())] });
        assert_eq!(problems_about("Test-deel"), 1);
        // Bij het bewaren gaat het origineel opzij.
        assert!(save_kept(&p, &v, "Test-deel"));
        assert_eq!(std::fs::read_to_string(dir.path().join("x.json.beschadigd-1")).unwrap(), text);
        assert_eq!(load_kept::<Outer>(&p, "Test-deel").unwrap(), v);
        assert_eq!(problems_about("Test-deel"), 0);
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 2, "geen tijdelijke bestanden");
    }

    #[test]
    fn an_unreadable_file_is_never_deleted_or_overwritten() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("y.json");
        std::fs::write(&p, [0u8; 40]).unwrap();
        assert_eq!(load_kept::<Outer>(&p, "Test-heel"), None);
        load_kept::<Outer>(&p, "Test-heel");
        assert_eq!(problems_about("Test-heel"), 1, "maar één melding");
        remove_kept(&p);
        assert!(p.exists());
        save_json(&p, &Outer::default()).unwrap();
        assert_eq!(std::fs::read(dir.path().join("y.json.beschadigd-1")).unwrap(), [0u8; 40]);
        // Nu is het weer een gewoon bestand.
        remove_kept(&p);
        assert!(!p.exists());
    }

    #[test]
    fn a_failed_save_is_reported_once_until_it_works_again() {
        let dir = tempfile::tempdir().unwrap();
        // Op de plek van het bestand staat een map: hernoemen lukt niet.
        let p = dir.path().join("z.json");
        std::fs::create_dir_all(p.join("vol")).unwrap();
        assert!(!save_kept(&p, &1, "Test-schijf"));
        assert!(!save_kept(&p, &1, "Test-schijf"));
        assert_eq!(problems_about("Test-schijf"), 1);
        std::fs::remove_dir_all(&p).unwrap();
        assert!(save_kept(&p, &1, "Test-schijf"));
        std::fs::remove_file(&p).unwrap();
        std::fs::create_dir_all(p.join("vol")).unwrap();
        assert!(!save_kept(&p, &1, "Test-schijf"));
        assert_eq!(problems_about("Test-schijf"), 1);
    }
}
