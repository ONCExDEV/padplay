//! De eigen omgeving van de AI: een map naast die van de gebruiker (`data` → `data-ai`) met een
//! kopie van alles. De map van de gebruiker wordt alleen gelezen. Bij het starten komt erbij wat de
//! gebruiker intussen gemaakt of veranderd heeft; wat de AI zelf deed blijft staan.

use anyhow::{Context, bail};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::sync::{Condvar, Mutex};
use std::time::UNIX_EPOCH;

/// Hier komt wat de AI voor de gebruiker maakt.
pub const EXPORT: &str = "voor-jou";
const HISTORY: &str = "geschiedenis";
/// De versie van de gebruiker zoals die bij het kopiëren was, om later samen te kunnen voegen.
const BASE: &str = "basis";
const PLAN: &str = "kopie.json";
/// Grote mappen: die komen na de rest.
const BIG: [&str; 4] = ["projects", "onderdelen", "soundfonts", "sporen"];
/// Wat niet mee hoeft: slot, back-ups, foutrapporten en half teruggezette back-ups.
const SKIP: [&str; 5] = ["padplay.lock", crate::backup::AUTO, "fouten", "herstel", "vorige"];
/// Lijsten die van twee kanten aangevuld mogen worden.
const LISTS: [&str; 13] =
    ["list", "trash", "drawings", "drawings_trash", "user_presets", "light_favorites", "edge_presets", "playlists", "cover_folders", "project_folders", "favorites", "tracks", "gone"];
const HISTORY_KEEP: usize = 60;

/// Grootte en wijzigtijd (ms): verandert er een, dan is het bestand veranderd.
type Stamp = (u64, u64);

fn stamp(p: &Path) -> Option<Stamp> {
    let m = fs::metadata(p).ok().filter(|m| m.is_file())?;
    let t = m.modified().ok()?.duration_since(UNIX_EPOCH).ok()?.as_millis() as u64;
    Some((m.len(), t))
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
struct Copied {
    /// Het bestand van de gebruiker toen het gekopieerd werd.
    theirs: Stamp,
    /// Onze kopie direct daarna.
    ours: Stamp,
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Plan {
    files: BTreeMap<String, Copied>,
}

/// Wat er bij het bijwerken gebeurde.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Synced {
    pub copied: usize,
    pub merged: usize,
    /// Door allebei veranderd: de versie van de AI bleef staan.
    pub kept: usize,
    pub failed: Vec<String>,
}

/// De map van de AI bij een map van de gebruiker.
pub fn beside(user: &Path) -> PathBuf {
    let name = user.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| "data".into());
    user.with_file_name(format!("{name}-ai"))
}

#[derive(Clone, Copy, PartialEq, PartialOrd)]
pub enum Stage {
    Nothing,
    /// Instellingen, bibliotheek, covers, samples en looper-sessies.
    Small,
    /// Ook projecten, losse sporen en onderdelen.
    All,
}

pub struct Env {
    pub user: PathBuf,
    pub root: PathBuf,
    stage: Mutex<(Stage, Synced)>,
    changed: Condvar,
}

impl Env {
    pub fn new(user: PathBuf) -> anyhow::Result<Self> {
        let root = beside(&user);
        for d in [EXPORT, HISTORY] {
            fs::create_dir_all(root.join(d)).with_context(|| format!("kan {} niet maken", root.display()))?;
        }
        Ok(Self { user, root, stage: Mutex::new((Stage::Nothing, Synced::default())), changed: Condvar::new() })
    }

    pub fn export_dir(&self) -> PathBuf {
        self.root.join(EXPORT)
    }

    /// Bijwerken vanuit de map van de gebruiker, eerst het kleine en dan het grote.
    pub fn sync(&self) {
        self.set(Stage::Nothing, Synced::default());
        let mut done = Synced::default();
        for (stage, big) in [(Stage::Small, false), (Stage::All, true)] {
            let s = pull(&self.user, &self.root, big);
            done.copied += s.copied;
            done.merged += s.merged;
            done.kept += s.kept;
            done.failed.extend(s.failed);
            self.set(stage, done.clone());
        }
    }

    /// Zonder bijwerken verder met wat er is (het venster van de AI staat nog open).
    pub fn skip_sync(&self) {
        self.set(Stage::All, Synced::default());
    }

    fn set(&self, stage: Stage, s: Synced) {
        *self.stage.lock().unwrap_or_else(|e| e.into_inner()) = (stage, s);
        self.changed.notify_all();
    }

    /// Wachten tot dit deel er staat, hooguit zo lang.
    pub fn wait(&self, wanted: Stage, max: std::time::Duration) -> bool {
        let g = self.stage.lock().unwrap_or_else(|e| e.into_inner());
        self.changed.wait_timeout_while(g, max, |g| g.0 < wanted).is_ok_and(|(g, _)| g.0 >= wanted)
    }

    pub fn status(&self) -> (Stage, Synced) {
        self.stage.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// Alles van de AI weg en opnieuw beginnen. Wat er voor de gebruiker klaarstaat blijft.
    pub fn reset(&self) -> anyhow::Result<()> {
        wipe(&self.root)?;
        self.sync();
        Ok(())
    }

    // ---------- ongedaan maken ----------

    /// Deze bestanden bewaren zoals ze nu zijn, vóór een wijziging.
    pub fn remember(&self, label: &str, files: &[PathBuf]) -> anyhow::Result<()> {
        let dir = self.root.join(HISTORY);
        let next = steps(&dir).last().map_or(1, |n| n + 1);
        let step = dir.join(format!("{next:06}"));
        fs::create_dir_all(&step)?;
        let mut names = Vec::new();
        for (i, f) in files.iter().enumerate() {
            let rel = f.strip_prefix(&self.root).context("dit bestand hoort niet bij de omgeving van de AI")?;
            if rel.components().any(|c| !matches!(c, Component::Normal(_))) {
                bail!("ongeldig pad");
            }
            let there = f.is_file();
            if there {
                fs::copy(f, step.join(i.to_string()))?;
            }
            names.push((rel.to_string_lossy().replace('\\', "/"), there));
        }
        crate::util::save_json(&step.join("stap.json"), &(label, names))?;
        let all = steps(&dir);
        for old in &all[..all.len().saturating_sub(HISTORY_KEEP)] {
            let _ = fs::remove_dir_all(dir.join(format!("{old:06}")));
        }
        Ok(())
    }

    /// De laatste wijziging terugdraaien; geeft wat het was.
    pub fn undo(&self) -> anyhow::Result<Option<String>> {
        let dir = self.root.join(HISTORY);
        let Some(last) = steps(&dir).pop() else { return Ok(None) };
        let step = dir.join(format!("{last:06}"));
        let (label, names): (String, Vec<(String, bool)>) = crate::util::load_json(&step.join("stap.json")).context("deze stap is niet te lezen")?;
        for (i, (rel, there)) in names.iter().enumerate() {
            let to = self.root.join(rel);
            if *there {
                if let Some(p) = to.parent() {
                    fs::create_dir_all(p)?;
                }
                fs::copy(step.join(i.to_string()), &to)?;
            } else if to.is_file() {
                fs::remove_file(&to)?;
            }
        }
        fs::remove_dir_all(&step)?;
        Ok(Some(label))
    }

    /// Wat er ongedaan gemaakt kan worden, nieuwste eerst.
    pub fn undo_list(&self) -> Vec<String> {
        let dir = self.root.join(HISTORY);
        steps(&dir).iter().rev().filter_map(|n| crate::util::load_json::<(String, Vec<(String, bool)>)>(&dir.join(format!("{n:06}")).join("stap.json"))).map(|s| s.0).collect()
    }
}

fn steps(dir: &Path) -> Vec<u32> {
    let mut v: Vec<u32> = fs::read_dir(dir).into_iter().flatten().flatten().filter_map(|e| e.file_name().to_str()?.parse().ok()).collect();
    v.sort_unstable();
    v
}

/// Alles weg, behalve wat voor de gebruiker klaarstaat. Alleen in een map die echt van de AI is.
pub fn wipe(root: &Path) -> anyhow::Result<()> {
    if !root.file_name().is_some_and(|n| n.to_string_lossy().ends_with("-ai")) || !root.join(HISTORY).is_dir() {
        bail!("dit is niet de map van de AI");
    }
    for e in fs::read_dir(root)?.flatten() {
        let (p, name) = (e.path(), e.file_name());
        // Het slot is in gebruik zolang de server draait.
        if name == EXPORT || name == "padplay.lock" || name == LOCK {
            continue;
        }
        // Een koppeling zelf weghalen, nooit wat erachter zit.
        if e.file_type()?.is_dir() { fs::remove_dir_all(&p)? } else { fs::remove_file(&p)? }
    }
    fs::create_dir_all(root.join(HISTORY))?;
    Ok(())
}

pub const LOCK: &str = "bijwerken.lock";

/// Eén ronde bijwerken: het kleine (`big` uit) of de grote mappen.
fn pull(user: &Path, root: &Path, big: bool) -> Synced {
    let mut out = Synced::default();
    // Twee servers tegelijk (twee chatprogramma's): om de beurt.
    let lock = fs::OpenOptions::new().create(true).truncate(false).write(true).open(root.join(LOCK)).ok();
    if let Some(l) = &lock {
        let _ = l.lock();
    }
    let mut plan: Plan = crate::util::load_json(&root.join(PLAN)).unwrap_or_default();
    let mut found = std::collections::HashSet::new();
    let mut whole = true;
    let walk = walkdir::WalkDir::new(user).follow_links(false).into_iter().filter_entry(|e| {
        let name = e.file_name().to_string_lossy();
        e.depth() != 1 || (!SKIP.contains(&name.as_ref()) && BIG.contains(&name.as_ref()) == big)
    });
    for e in walk {
        let Ok(e) = e else {
            whole = false;
            continue;
        };
        if !e.file_type().is_file() || e.path().extension().is_some_and(|x| x == "tmp" || x == "part") {
            continue;
        }
        let Ok(rel) = e.path().strip_prefix(user) else { continue };
        let name = rel.to_string_lossy().replace('\\', "/");
        found.insert(name.clone());
        let Some(theirs) = stamp(e.path()) else { continue };
        let (to, now) = (root.join(rel), stamp(&root.join(rel)));
        let before = plan.files.get(&name).copied();
        if before.is_some_and(|b| b.theirs == theirs) {
            // Bij de gebruiker is niets veranderd: ook niet terugzetten wat de AI weggooide.
            continue;
        }
        let touched = match (before, now) {
            (Some(b), Some(n)) => n != b.ours,
            (Some(_), None) => true,
            (None, Some(_)) => true,
            (None, None) => false,
        };
        let r = if merges(&name) {
            merge_file(e.path(), &root.join(BASE).join(rel), &to, touched && now.is_some()).map(|m| if m { out.merged += 1 } else { out.copied += 1 })
        } else if touched && now.is_some() {
            out.kept += 1;
            Ok(())
        } else {
            copy(e.path(), &to).map(|_| out.copied += 1)
        };
        match r.map(|_| stamp(&to)) {
            // Bleef de versie van de AI staan, dan blijft die als "veranderd" gelden.
            Ok(Some(ours)) => {
                let ours = if touched && now.is_some() { (0, 0) } else { ours };
                plan.files.insert(name, Copied { theirs, ours });
            }
            Ok(None) => {}
            Err(err) => out.failed.push(format!("{name}: {err:#}")),
        }
    }
    // Bij de gebruiker weg en door de AI niet aangeraakt: hier ook weg.
    if whole {
        let gone: Vec<String> = plan.files.keys().filter(|k| BIG.contains(&k.split('/').next().unwrap_or("")) == big && !found.contains(*k)).cloned().collect();
        for k in gone {
            let (Some(c), p) = (plan.files.remove(&k), root.join(&k)) else { continue };
            if stamp(&p) == Some(c.ours) {
                let _ = fs::remove_file(&p);
            }
        }
    }
    if let Err(e) = crate::util::save_json(&root.join(PLAN), &plan) {
        out.failed.push(format!("{e:#}"));
    }
    out
}

fn copy(from: &Path, to: &Path) -> anyhow::Result<()> {
    if let Some(d) = to.parent() {
        fs::create_dir_all(d)?;
    }
    fs::copy(from, to)?;
    Ok(())
}

/// Bestanden die van twee kanten aangevuld worden.
fn merges(name: &str) -> bool {
    matches!(name, "config.json" | "library.json" | "scores.json") || (name.starts_with("versions/") && name.ends_with(".json"))
}

/// Nieuwe versie van de gebruiker in die van de AI verwerken. Geeft of er echt samengevoegd is.
fn merge_file(from: &Path, base: &Path, to: &Path, touched: bool) -> anyhow::Result<bool> {
    let read = |p: &Path| -> Option<Value> { serde_json::from_slice(&fs::read(p).ok()?).ok() };
    let mut theirs: Value = serde_json::from_slice(&fs::read(from)?).context("niet te lezen")?;
    if from.file_name().is_some_and(|n| n == "config.json") {
        tame(&mut theirs);
    }
    let mine = read(to).filter(|_| touched);
    let (new, merged) = match mine {
        Some(m) => (merge(&read(base).unwrap_or(Value::Null), &theirs, &m), true),
        None => (theirs.clone(), false),
    };
    crate::util::save_json(to, &new)?;
    crate::util::save_json(base, &theirs)?;
    Ok(merged)
}

/// Instellingen die in de omgeving van de AI niet mogen gelden: geen back-ups naar mappen van de
/// gebruiker en geen vaste aansluitingen.
fn tame(cfg: &mut Value) {
    if let Some(o) = cfg.as_object_mut() {
        o.insert("backup_dir".into(), Value::Null);
        o.insert("backup_auto".into(), Value::Bool(false));
        o.insert("manual_ports".into(), Value::Null);
        o.insert("input_device".into(), Value::Null);
    }
}

/// Drie kanten samenvoegen. Wat maar één kant veranderde geldt; veranderden ze het allebei, dan die
/// van de AI, en lijsten krijgen erbij wat de gebruiker toevoegde.
fn merge(base: &Value, theirs: &Value, mine: &Value) -> Value {
    if mine == base {
        return theirs.clone();
    }
    if theirs == base {
        return mine.clone();
    }
    let (Value::Object(t), Value::Object(m)) = (theirs, mine) else { return mine.clone() };
    let none = Value::Null;
    let mut out = m.clone();
    for (k, tv) in t {
        let b = base.get(k).unwrap_or(&none);
        let Some(mv) = m.get(k) else {
            // Bij de AI weg: alleen terug als het bij de gebruiker nieuw of anders is.
            if tv != b {
                out.insert(k.clone(), tv.clone());
            }
            continue;
        };
        let v = match (b, tv, mv) {
            (b, Value::Array(tl), Value::Array(ml)) if LISTS.contains(&k.as_str()) && mv != b && tv != b => {
                let known = |x: &Value| ml.contains(x) || b.as_array().is_some_and(|l| l.contains(x));
                Value::Array(ml.iter().chain(tl.iter().filter(|x| !known(x))).cloned().collect())
            }
            _ => merge(b, tv, mv),
        };
        out.insert(k.clone(), v);
    }
    // Bij de gebruiker weg en door de AI niet veranderd.
    out.retain(|k, v| t.contains_key(k) || base.get(k) != Some(&*v));
    Value::Object(out)
}

/// De bestanden in een map van de AI (niet dieper), nieuwste eerst.
pub fn files_in(dir: &Path) -> Vec<PathBuf> {
    let mut v: Vec<(std::time::SystemTime, PathBuf)> =
        fs::read_dir(dir).into_iter().flatten().flatten().filter_map(|e| Some((e.metadata().ok().filter(|m| m.is_file())?.modified().ok()?, e.path()))).collect();
    v.sort_by(|a, b| b.cmp(a));
    v.into_iter().map(|x| x.1).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// Inhoud en wijzigtijd van alles in een map.
    pub fn picture(dir: &Path) -> BTreeMap<PathBuf, (Vec<u8>, Stamp)> {
        walkdir::WalkDir::new(dir).into_iter().flatten().filter(|e| e.file_type().is_file()).map(|e| (e.path().to_path_buf(), (fs::read(e.path()).unwrap(), stamp(e.path()).unwrap()))).collect()
    }

    fn put(root: &Path, rel: &str, text: &str) {
        let p = root.join(rel);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, text).unwrap();
    }

    fn read(root: &Path, rel: &str) -> Value {
        serde_json::from_slice(&fs::read(root.join(rel)).unwrap()).unwrap()
    }

    fn setup() -> (tempfile::TempDir, Env) {
        let d = tempfile::tempdir().unwrap();
        let user = d.path().join("data");
        put(&user, "config.json", r#"{"volume":1.0,"backup_dir":"D:\\kluis","backup_auto":true,"user_presets":[{"name":"a"}]}"#);
        put(&user, "versions/ab.json", r#"{"active":0,"list":[{"name":"Cover 1"}]}"#);
        put(&user, "looper/s.json", r#"{"name":"beat"}"#);
        put(&user, "projects/0f/project.json", "{}");
        put(&user, "padplay.lock", "");
        put(&user, "back-ups/oud.zip", "zip");
        let env = Env::new(user).unwrap();
        (d, env)
    }

    #[test]
    fn everything_is_copied_and_the_user_folder_stays_untouched() {
        let (_d, env) = setup();
        let before = picture(&env.user);
        env.sync();
        assert!(env.status().1.failed.is_empty(), "{:?}", env.status().1.failed);
        assert!(env.root.join("projects/0f/project.json").is_file());
        assert!(!env.root.join("back-ups").exists() && !env.root.join("padplay.lock").exists());
        let cfg = read(&env.root, "config.json");
        assert_eq!((&cfg["backup_dir"], &cfg["backup_auto"]), (&Value::Null, &json!(false)), "geen back-ups naar mappen van de gebruiker");
        put(&env.root, "looper/s.json", "{}");
        env.remember("test", &[env.root.join("looper/s.json")]).unwrap();
        env.reset().unwrap();
        assert_eq!(read(&env.root, "looper/s.json")["name"], "beat");
        assert_eq!(picture(&env.user), before);
    }

    #[test]
    fn new_work_of_the_user_arrives_and_work_of_the_ai_stays() {
        let (_d, env) = setup();
        env.sync();
        put(&env.root, "config.json", r#"{"volume":0.5,"backup_dir":null,"backup_auto":false,"manual_ports":null,"input_device":null,"user_presets":[{"name":"a"},{"name":"ai"}]}"#);
        put(&env.root, "versions/ab.json", r#"{"active":1,"list":[{"name":"Cover 1"},{"name":"AI"}]}"#);
        put(&env.root, "looper/s.json", r#"{"name":"van de AI"}"#);
        fs::remove_file(env.root.join("projects/0f/project.json")).unwrap();
        put(&env.user, "config.json", r#"{"volume":1.0,"theme":"Light","user_presets":[{"name":"a"},{"name":"nieuw"}]}"#);
        put(&env.user, "versions/ab.json", r#"{"active":0,"list":[{"name":"Cover 1"},{"name":"Cover 2"}]}"#);
        put(&env.user, "looper/s.json", r#"{"name":"beat 2, langer"}"#);
        put(&env.user, "looper/t.json", r#"{"name":"nieuw"}"#);
        env.sync();
        let cfg = read(&env.root, "config.json");
        assert_eq!((&cfg["volume"], &cfg["theme"]), (&json!(0.5), &json!("Light")));
        assert_eq!(cfg["user_presets"], json!([{"name":"a"},{"name":"ai"},{"name":"nieuw"}]));
        assert_eq!(read(&env.root, "versions/ab.json"), json!({"active":1,"list":[{"name":"Cover 1"},{"name":"AI"},{"name":"Cover 2"}]}));
        assert_eq!(read(&env.root, "looper/s.json")["name"], "van de AI");
        assert_eq!(read(&env.root, "looper/t.json")["name"], "nieuw");
        assert!(!env.root.join("projects/0f/project.json").exists(), "wat de AI weggooide komt niet terug");
        assert_eq!(env.status().1.kept, 1);
        // Nog een keer: er is niets veranderd.
        let ours = picture(&env.root);
        env.sync();
        assert_eq!(env.status().1, Synced::default());
        assert_eq!(picture(&env.root).keys().collect::<Vec<_>>(), ours.keys().collect::<Vec<_>>());
        // Nog iets nieuws na het samenvoegen: ook dat komt erbij zonder iets te verliezen.
        put(&env.user, "versions/ab.json", r#"{"active":0,"list":[{"name":"Cover 1"},{"name":"Cover 2"},{"name":"Cover 3"}]}"#);
        env.sync();
        assert_eq!(read(&env.root, "versions/ab.json")["list"].as_array().unwrap().len(), 4);
        // Weg bij de gebruiker en niet aangeraakt: hier ook weg.
        fs::remove_file(env.user.join("looper/t.json")).unwrap();
        env.sync();
        assert!(!env.root.join("looper/t.json").exists());
    }

    #[test]
    fn undo_puts_files_back_one_step_at_a_time() {
        let (_d, env) = setup();
        env.sync();
        let (a, b) = (env.root.join("looper/s.json"), env.root.join("looper/nieuw.json"));
        env.remember("eerste", std::slice::from_ref(&a)).unwrap();
        fs::write(&a, "1").unwrap();
        env.remember("tweede", &[a.clone(), b.clone()]).unwrap();
        fs::write(&a, "2").unwrap();
        fs::write(&b, "2").unwrap();
        assert_eq!(env.undo_list(), ["tweede", "eerste"]);
        assert_eq!(env.undo().unwrap().as_deref(), Some("tweede"));
        assert_eq!(fs::read_to_string(&a).unwrap(), "1");
        assert!(!b.exists());
        env.undo().unwrap();
        assert_eq!(read(&env.root, "looper/s.json")["name"], "beat");
        assert_eq!(env.undo().unwrap(), None);
    }

    #[test]
    fn only_files_inside_the_ai_folder_can_be_changed() {
        let (_d, env) = setup();
        env.sync();
        assert!(env.remember("x", &[env.user.join("config.json")]).is_err());
        assert!(env.remember("x", &[env.root.join("../data/config.json")]).is_err());
        assert!(wipe(&env.user).is_err());
        assert!(env.user.join("config.json").is_file());
    }
}
