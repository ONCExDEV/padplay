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
| embed-resource (build) | MIT |

Controleer bij een release de volledige afhankelijkheidsboom met een hulpmiddel als `cargo about`
of `cargo deny`; dat is nog niet gedaan.

## Data

- GeneralUser GS SoundFont (S. Christian Collins) – alleen gebruikt door het gearchiveerde
  Beat/Piano-deel; het bestand zelf wordt niet meegecommit (`*.sf2` staat in `.gitignore`).
- Geen samples of projecten van derden in de repository.

## Externe repositories

Er is geen code overgenomen uit de repositories in [REPOSITORY_RESEARCH.md](REPOSITORY_RESEARCH.md).
De formaatbeschrijvingen van Apollo Studio (BSD-3-Clause), UniPad (LGPL-2.1) en UniConverter
(Apache-2.0) zijn alleen als naslag gebruikt voor eigen lezers.
