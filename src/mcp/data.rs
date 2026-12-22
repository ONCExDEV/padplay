//! Overzicht, en alle gegevens tot in detail lezen en veranderen; ongedaan maken en de eigen kopie.

use super::covers;
use super::env::{self, Stage};
use super::friendly::{edit, fit, read as unfriendly, show};
use super::music;
use super::tools::{Args, Out, State};
use super::window;
use crate::config::Config;
use crate::download::{Extra, fmt_size};
use crate::mix::{self, Session};
use crate::samples::{self, Board};
use crate::song::library::Library;
use crate::song::map::SongMap;
use crate::song::parts;
use crate::song::versions::Versions;
use crate::util;
use anyhow::{Context, bail, ensure};
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use std::fmt::Write;
use std::sync::Arc;

pub const KINDS: &[&str] = &["config", "library", "scores", "cover", "analysis", "session", "board", "project"];
/// Zo lang mag een antwoord zijn (tekens): meer past niet in het geheugen van een klein model.
const MOST: usize = 12_000;
/// Instellingen die de afscherming of de computer van de gebruiker raken.
const FIXED: [&str; 5] = ["backup_dir", "backup_auto", "manual_ports", "input_device", "audio_device"];

pub fn save_config(cfg: &Config) -> anyhow::Result<()> {
    util::save_json(&Config::path(), cfg)
}

pub fn overview(st: &State) -> anyhow::Result<Out> {
    let (lib, cfg) = (Library::load(), Config::load());
    let mut covers = Vec::new();
    for t in &lib.tracks {
        let v = Versions::load(&t.key());
        if !v.list.is_empty() {
            covers.push(format!("{} ({})", t.display(), v.list.len()));
        }
    }
    let projects = crate::project::store::list();
    let (sessions, boards) = (mix::list(), samples::list());
    let some = |l: Vec<String>| {
        let n = l.len();
        let mut s = l.into_iter().take(12).collect::<Vec<_>>().join("; ");
        if n > 12 {
            let _ = write!(s, "; … {} more", n - 12);
        }
        if s.is_empty() { "none".to_string() } else { s }
    };
    let mut o = format!("Songs: {} (music folder: {})\n", lib.tracks.len(), lib.folder().map_or("not set".into(), |f| f.display().to_string()));
    let _ = writeln!(o, "Songs with covers: {}. {}", covers.len(), some(covers.clone()));
    let _ = writeln!(o, "Songs split into parts: {}", parts::all().len());
    let _ = writeln!(o, "Imported projects: {}. {}", projects.len(), some(projects.iter().map(|p| p.meta.title.clone()).collect()));
    let _ = writeln!(o, "Looper sessions: {}. {}", sessions.len(), some(sessions.iter().map(|s| s.name.clone()).collect()));
    let _ = writeln!(o, "Sample boards: {}. {}", boards.len(), some(boards.iter().map(|b| b.name.clone()).collect()));
    let _ = writeln!(
        o,
        "Own lights: {} single, {} combinations, {} drawings. Built-in lights: {}",
        cfg.user_presets.len(),
        cfg.light_favorites.len(),
        cfg.drawings.len(),
        crate::lights::presets::all().len()
    );
    for x in Extra::ALL {
        let _ = writeln!(o, "Component {x:?}: {}", if x.ready() { "installed".into() } else { format!("not installed ({} download)", fmt_size(x.size())) });
    }
    let _ = writeln!(o, "Volume {:.0}%, light brightness {:.0}%, stage brightness {:.0}%", cfg.volume * 100.0, cfg.brightness * 100.0, cfg.stage_brightness * 100.0);
    let made = env::files_in(&st.env.export_dir());
    let _ = writeln!(o, "Files you made for the user: {}", some(made.iter().filter_map(|p| Some(p.file_name()?.to_string_lossy().to_string())).collect()));
    for j in st.jobs.active() {
        let _ = writeln!(o, "Running: job {} ({})", j.id, j.label);
    }
    Ok(Out::text(o))
}

/// Wat er gevraagd wordt, als gewone JSON.
fn load(a: &Args, what: &str) -> anyhow::Result<Value> {
    Ok(match what {
        "config" => serde_json::to_value(Config::load())?,
        "library" => serde_json::to_value(Library::load())?,
        "scores" => util::load_json(&util::data_dir().join("scores.json")).unwrap_or_else(|| json!({})),
        "cover" => {
            let (_, v, i) = covers::pick(a)?;
            serde_json::to_value(&v.list[i].map)?
        }
        "analysis" => serde_json::to_value(covers::analysis(&covers::song(a)?)?)?,
        "session" => serde_json::to_value(music::session(&a.need("id")?)?)?,
        "board" => serde_json::to_value(music::board(&a.need("id")?)?)?,
        "project" => serde_json::to_value(crate::project::store::load(&music::project(&a.need("id")?)?.id)?)?,
        _ => bail!("unknown data '{what}'"),
    })
}

pub fn read(st: &State, a: &Args) -> anyhow::Result<Out> {
    let what = a.need("what")?;
    let _ = st;
    let whole = show(load(a, &what)?);
    let path = a.text("path").filter(|p| p != "/").unwrap_or_default();
    let v = whole.pointer(&path).with_context(|| format!("'{path}' does not exist. The top has: {}", keys(&whole)))?;
    let v = match v {
        Value::Array(l) => {
            let (from, n) = (a.count("offset", 0), a.count("limit", 50).max(1));
            json!({"total": l.len(), "offset": from, "items": l.iter().skip(from).take(n).collect::<Vec<_>>()})
        }
        v => v.clone(),
    };
    Ok(Out::text(fit(&v, MOST)))
}

fn keys(v: &Value) -> String {
    match v {
        Value::Object(o) => o.keys().cloned().collect::<Vec<_>>().join(", "),
        Value::Array(l) => format!("{} items", l.len()),
        _ => "a single value".into(),
    }
}

/// De wijzigingen toepassen en nakijken of PadPlay alles ervan begrijpt.
fn changed<T: Serialize + DeserializeOwned>(now: &T, edits: &[Value]) -> anyhow::Result<T> {
    let mut v = show(serde_json::to_value(now)?);
    let mut set = Vec::new();
    for (i, e) in edits.iter().enumerate() {
        let e = Args(e.clone());
        let (op, path) = (e.text("op").unwrap_or_else(|| "set".into()), e.need("path")?);
        edit(&mut v, &op, &path, e.0.get("value").cloned()).with_context(|| format!("edit {}", i + 1))?;
        if op != "remove" && !path.ends_with("/-") {
            set.push(path);
        }
    }
    let new: T = serde_json::from_value(unfriendly(v)).map_err(|e| anyhow::anyhow!("PadPlay does not accept this: {e}. Look at the present value with read_data"))?;
    // Een onbekend veld valt bij het inlezen stil weg; dat moet de AI weten.
    let back = show(serde_json::to_value(&new)?);
    for p in set {
        ensure!(back.pointer(&p).is_some(), "'{p}' is not something PadPlay knows; nothing was changed");
    }
    Ok(new)
}

/// Staat er ergens een pad naar een andere computer in?
fn has_far_path(v: &Value) -> bool {
    match v {
        Value::String(s) => super::friendly::elsewhere(s),
        Value::Array(l) => l.iter().any(has_far_path),
        Value::Object(o) => o.values().any(has_far_path),
        _ => false,
    }
}

pub fn change(st: &State, a: &Args) -> anyhow::Result<Out> {
    let (what, edits) = (a.need("what")?, a.list("edits"));
    ensure!(!edits.is_empty(), "edits is empty");
    ensure!(!edits.iter().any(has_far_path), "paths on another computer are not allowed");
    let label = format!("change {what}");
    let mut notes = Vec::new();
    match what.as_str() {
        "config" => {
            for e in &edits {
                let p = e.get("path").and_then(Value::as_str).unwrap_or_default();
                let first = p.trim_start_matches('/').split('/').next().unwrap_or_default();
                ensure!(!first.is_empty(), "change one setting at a time, like /show/intensity");
                ensure!(!FIXED.contains(&first), "'{first}' cannot be changed here: it belongs to the user's own computer");
            }
            let _g = st.write(&label, &[Config::path()])?;
            save_config(&changed(&Config::load(), &edits)?)?;
        }
        "cover" => {
            let (track, mut v, i) = covers::pick(a)?;
            let mut map: SongMap = changed(&v.list[i].map, &edits)?;
            notes = map.sanitize();
            ensure!(!map.slices.is_empty(), "this would leave a cover without any pieces");
            map.edited = true;
            v.list[i].map = map;
            covers::store(st, &label, &track, &v)?;
        }
        "session" => {
            let now = music::session(&a.need("id")?)?;
            let mut s: Session = changed(&now, &edits)?;
            s.id = now.id;
            music::store_session(st, &label, &mut s)?;
        }
        "board" => {
            let now = music::board(&a.need("id")?)?;
            let mut b: Board = changed(&now, &edits)?;
            b.id = now.id;
            music::store_board(st, &label, &mut b)?;
        }
        _ => bail!("'{what}' cannot be changed"),
    }
    let extra = if notes.is_empty() { String::new() } else { format!(" PadPlay corrected: {}.", notes.join("; ")) };
    Ok(Out::text(format!("Changed ({} edit(s)).{extra}", edits.len())))
}

pub fn undo(st: &State, a: &Args) -> anyhow::Result<Out> {
    let list = st.env.undo_list();
    if a.flag("list", false) {
        return Ok(Out::text(if list.is_empty() { "Nothing to undo.".into() } else { format!("Can be undone, newest first: {}", list.join("; ")) }));
    }
    if window::close(st) {
        st.note("The app window was closed first. Use window_open to look at the result.");
    }
    Ok(Out::text(match st.env.undo()? {
        Some(what) => format!("Taken back: {what}. {} more step(s) can be undone.", list.len().saturating_sub(1)),
        None => "Nothing to undo.".into(),
    }))
}

pub fn environment(st: &Arc<State>, a: &Args) -> anyhow::Result<Out> {
    let about = |s: &env::Synced| {
        let mut t = format!("{} files copied, {} merged, {} left as you changed them", s.copied, s.merged, s.kept);
        if !s.failed.is_empty() {
            let _ = write!(t, ", {} failed: {}", s.failed.len(), s.failed.iter().take(5).cloned().collect::<Vec<_>>().join("; "));
        }
        t
    };
    match a.need("action")?.as_str() {
        "status" => {
            let (stage, s) = st.env.status();
            Ok(Out::text(format!(
                "Your own environment: {}\nThe user's folder is only read, never changed: {}\nFiles for the user: {}\nCopying: {}. Last time: {}.\nSteps you can undo: {}",
                st.env.root.display(),
                st.env.user.display(),
                st.env.export_dir().display(),
                if stage == Stage::All { "ready" } else { "still busy" },
                about(&s),
                st.env.undo_list().len()
            )))
        }
        what @ ("refresh" | "reset") => {
            let reset = what == "reset";
            ensure!(
                !reset || a.flag("user_agreed", false),
                "reset throws away everything you made in your own environment (the user's own data is safe either way). Ask the user, then use user_agreed: true"
            );
            window::close(st);
            ensure!(!window::someone_else_has_it(), "another AI chat has the PadPlay AI window open. Close that window first");
            let s = st.clone();
            st.jobs.run(if reset { "reset the environment" } else { "refresh the environment" }, move |_| {
                if reset {
                    s.env.reset()?
                } else {
                    s.env.sync()
                }
                s.forget_lights();
                Ok(Out::text(format!("Done: {}.", about(&s.env.status().1))))
            })
        }
        _ => bail!("unknown action"),
    }
}

pub fn job(st: &State, a: &Args) -> anyhow::Result<Out> {
    let Some(id) = a.number("id") else {
        let l = st.jobs.active();
        return Ok(Out::text(if l.is_empty() { "Nothing is running.".into() } else { l.iter().map(|j| format!("job {}: {}", j.id, j.label)).collect::<Vec<_>>().join("\n") }));
    };
    let j = st.jobs.get(id as usize).with_context(|| format!("job {id} does not exist"))?;
    if a.flag("stop", false) && !j.finished() {
        j.stop();
        return Ok(Out::text(format!("Stopping job {}.", j.id)));
    }
    j.wait(super::jobs::PATIENCE)
}
