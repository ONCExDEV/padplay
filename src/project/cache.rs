//! Vingerafdruk van de importcache: wanneer mag PadPlay een eerder omgezet project hergebruiken?
//!
//! De hash van de Live Set blijft de identiteit van het project (de map in de bibliotheek).
//! Hergebruik mag alleen als ook alles waarvan de omzetting afhangt hetzelfde is: de
//! cacheversie, de converterversie, de bytes van de Set en elk bestand dat de converter heeft
//! opgezocht (samples en lichtbestanden), met hoe het gevonden is en de SHA-256 van de inhoud.
//! Een ontbrekend bestand is een eigen toestand in de vingerafdruk; een dubbelzinnige
//! opzoeking (meerdere bestanden met dezelfde naam) maakt hergebruik altijd onmogelijk.

use super::ableton::Resolver;
use super::archive::rel_path;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::io::Read;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

/// Versie van de opbouw van de vingerafdruk zelf.
pub const CACHE_SCHEMA: u32 = 1;

/// Bestandsnaam in de projectmap.
pub const FILE: &str = "cache.json";

/// Hoe een verwijzing uit de Set is opgelost.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum Resolution {
    /// Precies één bestand gevonden (pad relatief aan de projectmap).
    Found { path: String, bytes: u64, sha256: String },
    /// Niet gevonden.
    Missing,
    /// Op bestandsnaam gekozen tussen meerdere bestanden.
    Ambiguous { chosen: String, candidates: Vec<String>, sha256: String },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AssetEntry {
    /// De verwijzing zoals in de Set (`relatief|absoluut`).
    pub reference: String,
    pub resolution: Resolution,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Fingerprint {
    pub schema: u32,
    pub converter: u32,
    pub set_sha256: String,
    /// Gesorteerd op verwijzing.
    pub assets: Vec<AssetEntry>,
}

impl Fingerprint {
    /// Vingerafdruk na een omzetting: hasht elk opgezocht bestand.
    pub fn build(set_bytes: &[u8], converter: u32, resolver: &Resolver, cancel: &AtomicBool) -> anyhow::Result<Self> {
        let base = resolver.base();
        let rel = |p: &Path| rel_path(base, p).unwrap_or_else(|| p.to_string_lossy().into_owned());
        let mut assets = Vec::new();
        for (reference, lookup) in resolver.lookups() {
            if cancel.load(Ordering::Relaxed) {
                anyhow::bail!(super::importer::CANCELLED);
            }
            let resolution = match lookup.found {
                None => Resolution::Missing,
                Some(p) => {
                    let (bytes, sha256) = sha256_file(&p)?;
                    if lookup.candidates.len() > 1 {
                        let mut candidates: Vec<String> = lookup.candidates.iter().map(|c| rel(c)).collect();
                        candidates.sort();
                        Resolution::Ambiguous { chosen: rel(&p), candidates, sha256 }
                    } else {
                        Resolution::Found { path: rel(&p), bytes, sha256 }
                    }
                }
            };
            assets.push(AssetEntry { reference, resolution });
        }
        Ok(Self { schema: CACHE_SCHEMA, converter, set_sha256: hex(&Sha256::digest(set_bytes)), assets })
    }

    /// Mag een project met deze vingerafdruk later hergebruikt worden?
    pub fn reusable(&self) -> bool {
        !self.assets.iter().any(|a| matches!(a.resolution, Resolution::Ambiguous { .. }))
    }

    /// Een eerder opgeslagen vingerafdruk komt overeen en is hergebruikbaar.
    pub fn matches(&self, stored: Option<&Fingerprint>) -> bool {
        self.reusable() && stored == Some(self)
    }

    /// Verwijzingen die nu ontbreken maar in `previous` wel gevonden waren (leesbare namen).
    pub fn newly_missing(&self, previous: &Fingerprint) -> Vec<String> {
        let mut out: Vec<String> = self
            .assets
            .iter()
            .filter(|a| a.resolution == Resolution::Missing)
            .filter(|a| previous.assets.iter().any(|p| p.reference == a.reference && p.resolution != Resolution::Missing))
            .map(|a| display_reference(&a.reference))
            .collect();
        out.sort();
        out.dedup();
        out
    }

    pub fn load(project_dir: &Path) -> Option<Self> {
        crate::util::load_json(&project_dir.join(FILE))
    }

    pub fn save(&self, project_dir: &Path) -> anyhow::Result<()> {
        crate::util::save_json(&project_dir.join(FILE), self)
    }
}

fn sha256_file(p: &Path) -> anyhow::Result<(u64, String)> {
    let mut f = std::fs::File::open(p).map_err(|e| anyhow::anyhow!(tf!("kan {} niet lezen: {e}", "cannot read {}: {e}", p.display())))?;
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 1 << 16];
    let mut total = 0u64;
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        total += n as u64;
        h.update(&buf[..n]);
    }
    Ok((total, hex(&h.finalize())))
}

/// `relatief|absoluut` → het relatieve pad, anders het absolute.
fn display_reference(r: &str) -> String {
    let (rel, abs) = r.split_once('|').unwrap_or((r, ""));
    if rel.is_empty() { abs } else { rel }.to_string()
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sha256_known_value() {
        assert_eq!(hex(&Sha256::digest(b"abc")), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
    }

    #[test]
    fn fingerprint_tracks_found_missing_and_ambiguous() {
        let dir = std::env::temp_dir().join(format!("padplay-fp-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("A")).unwrap();
        std::fs::create_dir_all(dir.join("B")).unwrap();
        std::fs::write(dir.join("one.wav"), b"1").unwrap();
        std::fs::write(dir.join("A/two.wav"), b"2a").unwrap();
        std::fs::write(dir.join("B/two.wav"), b"2b").unwrap();
        let r = Resolver::new(&dir);
        assert!(r.resolve(Some("one.wav"), None).is_some());
        assert!(r.resolve(Some("gone.wav"), None).is_none());
        let cancel = AtomicBool::new(false);
        let fp = Fingerprint::build(b"set", 3, &r, &cancel).unwrap();
        assert!(fp.reusable());
        assert_eq!(fp.assets.len(), 2);
        assert!(fp.assets.iter().any(|a| a.resolution == Resolution::Missing));
        assert!(fp.assets.iter().any(|a| matches!(&a.resolution, Resolution::Found { path, bytes: 1, .. } if path == "one.wav")));
        // Opgeslagen en teruggelezen: gelijk.
        fp.save(&dir).unwrap();
        assert!(fp.matches(Fingerprint::load(&dir).as_ref()));
        // Andere converterversie of andere Set: geen hergebruik.
        assert!(!Fingerprint::build(b"set", 4, &r, &cancel).unwrap().matches(Some(&fp)));
        assert!(!Fingerprint::build(b"set2", 3, &r, &cancel).unwrap().matches(Some(&fp)));
        // Twee bestanden met dezelfde naam: dubbelzinnig, nooit hergebruiken.
        assert!(r.resolve(Some("Samples/two.wav"), None).is_some());
        let amb = Fingerprint::build(b"set", 3, &r, &cancel).unwrap();
        assert!(!amb.reusable());
        assert!(!amb.matches(Some(&amb.clone())));
        // Nieuw ontbrekend ten opzichte van een vorige versie waarin het bestand er wel was.
        std::fs::remove_file(dir.join("one.wav")).unwrap();
        let r2 = Resolver::new(&dir);
        r2.resolve(Some("one.wav"), None);
        r2.resolve(Some("gone.wav"), None);
        let now = Fingerprint::build(b"set", 3, &r2, &cancel).unwrap();
        assert_eq!(now.newly_missing(&fp), vec!["one.wav".to_string()], "gone.wav ontbrak al");
        assert!(fp.newly_missing(&now).is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
