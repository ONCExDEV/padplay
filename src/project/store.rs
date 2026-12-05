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
        .filter_map(|e| crate::util::load_json::<Summary>(&e.path().join("summary.json")))
        .collect();
    out.sort_by(|a, b| b.meta.imported_at.cmp(&a.meta.imported_at).then(a.meta.title.cmp(&b.meta.title)));
    out
}

pub fn load(id: &str) -> anyhow::Result<Project> {
    let d = dir(id).context("ongeldig project")?;
    let bytes = std::fs::read(d.join("project.json")).context("het project is niet (meer) aanwezig")?;
    let p: Project = serde_json::from_slice(&bytes).context("het projectbestand is beschadigd")?;
    if p.format_version > FORMAT_VERSION {
        bail!("dit project is gemaakt met een nieuwere PadPlay");
    }
    p.validate().map_err(|e| anyhow::anyhow!("het project is ongeldig: {e}"))?;
    Ok(p)
}

/// `project.json` en `summary.json` schrijven in `dir`.
pub fn write(dir: &std::path::Path, p: &Project) -> anyhow::Result<()> {
    crate::util::save_json(&dir.join("project.json"), p)?;
    crate::util::save_json(&dir.join("summary.json"), &Summary::of(p))?;
    Ok(())
}

pub fn delete(id: &str) -> anyhow::Result<()> {
    let d = dir(id).context("ongeldig project")?;
    if d.is_dir() {
        std::fs::remove_dir_all(&d)?;
    }
    Ok(())
}
