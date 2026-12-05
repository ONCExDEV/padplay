//! Launchpad-projecten van anderen (bijv. Ableton Live Sets met Kaskobi MIDI Manager)
//! importeren en zelfstandig afspelen: audio, pagina's, originele lichteffecten en tutorial.
//!
//! Lagen:
//! - `archive`, `xml`, `midifile`: veilig inlezen (ZIP, gzip-XML, MIDI) met harde limieten.
//! - `ableton` + `kaskobi`: een Live Set omzetten naar het eigen `model`.
//! - `importer`: de hele stap van bestand tot opgeslagen project, op de achtergrond.
//! - `runtime`: het afspelen op een eigen thread met één monotone klok.
//! - `store`: de projectbibliotheek op schijf.

pub mod ableton;
pub mod archive;
pub mod cache;
pub mod diagnose;
pub mod importer;
pub mod kaskobi;
pub mod layout;
pub mod limits;
pub mod midifile;
pub mod model;
pub mod resonator;
pub mod runtime;
pub mod store;
pub mod xml;
