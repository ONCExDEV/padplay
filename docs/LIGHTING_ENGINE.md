# Licht-engine

## Eigen liedjes (`src/lights/`)

- `fx.rs`: lichteffecten per pad (golven, uitdijen, regen, enz.), gesynchroniseerd met de tellen uit
  de analyse. `presets.rs`: benoemde presets.
- `edge.rs`: randlicht voor de knoppen boven (8), rechts (8) en het logo – 17 lampjes met 14
  animaties (Vast, Ademen, Tel, Maat, Knipper, Kleurwissel, Stroom, Regenboog, Golf, Achtervolging,
  Fonkel, Volume, Sectie, Druk) en 18 presets. Per knop in te stellen in de Studio.
- Een frame heeft twee uitgangen: het apparaat en het scherm; beide krijgen hetzelfde resultaat.

## Geïmporteerde projecten (`src/project/runtime.rs`)

- Lichtclips uit MIDI-bestanden spelen paletkleuren (velocity = kleur) op `leds[128]`.
- Lichtclips uit Apollo-projecten hebben echte RGB-kleuren (0–63 per kanaal); die gaan buiten het
  palet om naar het apparaat (Mini MK3: SysEx-type 3).
- Resonator v3.0-vormen worden nagebootst uit metingen in Ableton (`resonator.rs`).
- Na Stop gaan alle lampjes uit; de diagnose controleert dat (0 lampjes aan in alle 5 projecten).
- PadPlay maakt **nooit stil een andere lichtshow** in plaats van het origineel: wat niet wordt
  nagebootst, staat in het rapport.

## Virtuele Launchpad

`src/ui/pad_view.rs` tekent een Mini MK3: 64 pads, de bovenrij met pijlen en Session/Drums/Keys/User,
de rechterkolom met pijltjes en Stop/Solo/Mute, en het logo. Randknoppen lichten op via hun rand en
opdruk, niet als volledige vulling.
