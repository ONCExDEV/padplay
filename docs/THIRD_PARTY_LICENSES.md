# Licenties van derden

## Rust-afhankelijkheden (Cargo.toml)

| Crate | Licentie (volgens crates.io) |
|---|---|
| anyhow, crossbeam-channel, directories, serde, serde_json, walkdir, flate2, sha2, image, rustfft | MIT of Apache-2.0 |
| eframe, egui | MIT of Apache-2.0 |
| cpal, midir | Apache-2.0 / MIT |
| symphonia | MPL-2.0 |
| lofty | MIT of Apache-2.0 |
| quick-xml | MIT |
| rfd | MIT |
| rusqlite (met gebundelde SQLite, publiek domein) | MIT |
| rustysynth | MIT |
| zip | MIT |
| ort (verbinding met ONNX Runtime) | MIT of Apache-2.0 |
| flacenc | Apache-2.0 |
| windows | MIT of Apache-2.0 |
| embed-resource (build) | MIT |

Controleer bij een release de volledige afhankelijkheidsboom met een hulpmiddel als `cargo about`
of `cargo deny`; dat is nog niet gedaan.

## Data

Deze onderdelen zitten niet in PadPlay. Je kunt ze in de app downloaden (Instellingen › Onderdelen); elk
bestand wordt met een vaste SHA-256 gecontroleerd (`src/download.rs`).

- SCNet XL IHF als ONNX-model (halve precisie), om liedjes te splitsen – MIT (github.com/ZFTurbo/Music-Source-Separation-Training en github.com/starrytong/SCNet).
- DrumSep als ONNX-model (halve precisie), om de drums te splitsen – MIT (github.com/inagoy/drumsep). De licentieteksten staan bij de download, in release `ai-1`.
- ONNX Runtime – MIT, met DirectML van Microsoft uit hetzelfde pakket (rekenen op de videokaart).
- GeneralUser GS SoundFont – eigen licentie: vrij te gebruiken, ook voor muziek die je verkoopt.

Video's worden gemaakt met Media Foundation, een onderdeel van Windows.

- Geen samples of projecten van derden in de repository.

## Externe repositories

Er is geen code overgenomen uit de repositories in [REPOSITORY_RESEARCH.md](REPOSITORY_RESEARCH.md).
De formaatbeschrijvingen van Apollo Studio (BSD-3-Clause), UniPad (LGPL-2.1) en UniConverter
(Apache-2.0) zijn alleen als naslag gebruikt voor eigen lezers.
