//! Launchpad-projecten van anderen (bijv. Ableton Live Sets met Kaskobi MIDI Manager)
//! importeren en zelfstandig afspelen: audio, pagina's, originele lichteffecten en tutorial.
//!
//! Lagen:
//! - `archive`, `xml`, `midifile`: veilig inlezen (ZIP, gzip-XML, MIDI) met harde limieten.
//! - `ableton` + `kaskobi`: een Live Set omzetten naar het eigen `model`.
//! - `apollo` + `apollo_play`: een Apollo Studio-project (alleen licht) omzetten.
//! - `unipack`: een UniPack (UniPad) omzetten: klanken, lichtbestanden en autoPlay.
//! - `importer`: de hele stap van bestand tot opgeslagen project, op de achtergrond.
//! - `runtime`: het afspelen op een eigen thread met één monotone klok.
//! - `store`: de projectbibliotheek op schijf.

pub mod ableton;
pub mod apollo;
pub mod apollo_play;
pub mod archive;
pub mod cache;
pub mod capture;
pub mod clip_audio;
pub mod diagnose;
mod executor;
pub mod importer;
pub mod kaskobi;
pub mod layout;
pub mod learn;
pub mod light_presets;
pub mod limits;
pub mod midifile;
pub mod model;
mod notefx;
pub mod replay;
pub mod resonator;
pub mod runtime;
pub mod shown;
pub mod store;
pub mod tempo;
pub mod unipack;
pub mod xml;
