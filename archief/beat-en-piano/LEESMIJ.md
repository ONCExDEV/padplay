# Archief: Beat maken en Piano

Op 2026-12-05 zijn "Beat maken" en "Piano" uit PadPlay gehaald. De code is hier bewaard, zodat je
die onderdelen later terug kunt zetten. Deze map wordt niet meegebouwd.

## Wat hier staat

| Bestand | Wat het is |
|---|---|
| `src/beat/mod.rs`, `src/beat/pads.rs` | Beat maken: project, sequencer, pads op de Launchpad |
| `src/ui/beatmaker.rs` | Scherm van Beat maken |
| `src/piano.rs` | Piano: instellingen, spelen, opnemen |
| `src/ui/piano.rs` | Scherm van de piano |
| `src/ui/fxview.rs` | Knoppen voor de mixereffecten (gedeeld door beide) |
| `src/audio/instruments.rs` | Ingebouwde synthesizers en SoundFont-instrumenten (rustysynth) |
| `src/smf.rs` | MIDI-bestanden schrijven (export) |
| `src/device/keys.rs` | MIDI-keyboards via USB |

## SoundFont (GeneralUser GS)

De app downloadde de SoundFont pas als je erom vroeg, naar
`%APPDATA%\PadPlay\data\soundfonts\GeneralUser-GS.sf2` (op deze computer gedownload op 2026-12-04,
32 MB). Een kopie staat hier in `soundfont/GeneralUser-GS.sf2`. Die kopie staat alleen op deze
computer: `*.sf2` staat in `.gitignore`, omdat het bestand groot is en niet van ons. Het origineel in
`%APPDATA%` is niet weggehaald.

De download-code staat in `src/audio/instruments.rs` (`GENERALUSER_URL`, `download_generaluser`).
Zet je de piano terug, dan werkt die download weer zoals vroeger; of zet de kopie terug in de map
hierboven.

GeneralUser GS is gemaakt door S. Christian Collins en mag vrij gebruikt worden
([licentie](https://github.com/mrbumpy409/GeneralUser-GS)).

## Wat er in PadPlay is blijven staan

- De geluidsmotor (`src/audio/engine.rs`) heeft nog alles wat Beat maken en de piano nodig hebben:
  stemmen op een vast moment, mixereffecten en de live synthesizer. Die onderdelen zijn gemarkeerd
  met `#[allow(dead_code)]` en een verwijzing naar dit archief.
- `rustysynth` staat nog in `Cargo.toml` (de geluidsmotor gebruikt het type `LiveSynth`).
- Je eerder gemaakte beats en piano-opnames staan nog in `%APPDATA%\PadPlay\data\beats` en
  `%APPDATA%\PadPlay\data\piano`. PadPlay raakt die niet aan.
- De instellingen van de piano, de gekozen SoundFont en "MIDI-keyboards verbinden" zijn uit
  `Config` gehaald. Bij terugzetten krijgen ze weer hun standaardwaarden.

## Terugzetten

1. Verplaats de bestanden terug naar dezelfde plek onder `src/`.
2. `src/main.rs`: `mod beat;`, `mod piano;` en `mod smf;` terug.
3. `src/audio/mod.rs`: `pub mod instruments;` terug. `src/device/mod.rs`: `pub mod keys;` terug.
4. `src/config.rs`: de velden `beat_last`, `soundfont`, `piano` en `midi_keys` terug.
5. `src/ui/mod.rs`: `mod beatmaker; mod fxview; mod piano;`, de tabbladen `Tab::Beat` en
   `Tab::Piano`, de velden `beat`, `beat_tab_was`, `piano`, `piano_tab_was`, `midi_keys` en
   `midi_names` op `App`, en hun aanroepen in `tick`, `keyboard`, `ui` en `on_exit`. In de
   git-geschiedenis (de commit vóór het archiveren) staat precies hoe dat eruitzag.
