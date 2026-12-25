//! De projectbibliotheek: elk geïmporteerd project in een eigen map onder `projects/<id>/`
//! met `project.json` (alles), `summary.json` (voor de lijst) en `assets/` (gekopieerde samples).
//! Los van de muziekbibliotheek.

use super::model::*;
use anyhow::{Context, bail};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Summary {
    pub id: String,
    pub meta: Meta,
    pub bpm: f64,
    pub pages: usize,
    pub pads: usize,
    pub lights: usize,
    pub status: Compat,
    pub has_tutorial: bool,
    pub has_autoplay: bool,
}

impl Summary {
    pub fn of(p: &Project) -> Self {
        Self {
            id: p.id.clone(),
            meta: p.meta.clone(),
            bpm: p.bpm,
            pages: p.pages.len(),
            pads: p.bindings.iter().filter(|b| b.press_actions().any(|a| matches!(a, Action::PlaySample { .. }))).count(),
            lights: p.lights.len(),
            status: p.report.status,
            has_tutorial: p.timeline(TimelineKind::Tutorial).is_some(),
            has_autoplay: p.timeline(TimelineKind::Performance).or(p.timeline(TimelineKind::Tutorial)).is_some(),
        }
    }
}

pub fn root() -> PathBuf {
    crate::util::sub_dir("projects")
}

fn valid_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 32 && id.chars().all(|c| c.is_ascii_hexdigit())
}

pub fn dir(id: &str) -> Option<PathBuf> {
    valid_id(id).then(|| root().join(id))
}

/// Alle projecten, nieuwste eerst.
pub fn list() -> Vec<Summary> {
    let mut out: Vec<Summary> = std::fs::read_dir(root())
        .into_iter()
        .flatten()
        .filter_map(|e| e.ok())
        .filter(|e| e.file_name().to_str().is_some_and(valid_id))
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
        .filter_map(|e| {
            let s = crate::util::load_json::<Summary>(&e.path().join("summary.json"))?;
            (e.file_name() == s.id.as_str()).then_some(s)
        })
        .collect();
    out.sort_by(|a, b| b.meta.imported_at.cmp(&a.meta.imported_at).then(a.meta.title.cmp(&b.meta.title)));
    out
}

pub fn load(id: &str) -> anyhow::Result<Project> {
    let d = dir(id).context(t!("ongeldig project", "invalid project"))?;
    let bytes = std::fs::read(d.join("project.json")).context(t!("het project is niet (meer) aanwezig", "the project is no longer there"))?;
    let p: Project = serde_json::from_slice(&bytes).context(t!("het projectbestand is beschadigd", "the project file is damaged"))?;
    if p.format_version > FORMAT_VERSION {
        bail!(t!("dit project is gemaakt met een nieuwere PadPlay", "this project was made with a newer PadPlay"));
    }
    p.validate().map_err(|e| anyhow::anyhow!(tf!("het project is ongeldig: {e}", "the project is invalid: {e}")))?;
    Ok(p)
}

static GENERATION: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Telt op bij elk opgeslagen of verwijderd project: wie een lijst van de projecten bijhoudt
/// (zoals de lichtpresets uit projecten), weet zo dat hij die opnieuw moet inlezen.
pub fn generation() -> u64 {
    GENERATION.load(std::sync::atomic::Ordering::Relaxed)
}

/// Een project is op zijn plek gezet (na een import).
pub fn changed() {
    GENERATION.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
}

/// `project.json` en `summary.json` schrijven in `dir`.
pub fn write(dir: &std::path::Path, p: &Project) -> anyhow::Result<()> {
    crate::util::save_json(&dir.join("project.json"), p)?;
    crate::util::save_json(&dir.join("summary.json"), &Summary::of(p))?;
    GENERATION.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    Ok(())
}

pub fn delete(id: &str) -> anyhow::Result<()> {
    let r = delete_at(&root(), id);
    GENERATION.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    r
}

fn delete_at(root: &std::path::Path, id: &str) -> anyhow::Result<()> {
    if !valid_id(id) {
        bail!(t!("ongeldig project", "invalid project"));
    }
    let dir = root.join(id);
    match std::fs::symlink_metadata(&dir) {
        Ok(meta) if meta.file_type().is_dir() => std::fs::remove_dir_all(dir)?,
        Ok(_) => bail!(t!("de opgeslagen projectmap is ongeldig", "the stored project folder is invalid")),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(e.into()),
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deletion_is_limited_to_project_directories() {
        let parent = std::env::temp_dir().join(format!("padplay-delete-test-{}", std::process::id()));
        let root = parent.join("projects");
        let original = parent.join("source.als");
        std::fs::create_dir_all(root.join("a01/assets")).unwrap();
        std::fs::create_dir_all(root.join("b02/assets")).unwrap();
        std::fs::write(&original, b"source").unwrap();
        for id in ["a01", "b02"] {
            std::fs::write(root.join(id).join("assets/sample.wav"), b"copy").unwrap();
            delete_at(&root, id).unwrap();
            assert!(!root.join(id).exists());
        }
        assert!(delete_at(&root, "../source.als").is_err());
        assert_eq!(std::fs::read(&original).unwrap(), b"source");
        std::fs::remove_dir_all(parent).unwrap();
    }
}
