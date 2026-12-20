# Licht-engine

## Eigen liedjes (`src/lights/`)

- `fx.rs`: lichteffecten per pad (golven, uitdijen, regen, enz.), gesynchroniseerd met de tellen uit
  de analyse. `presets.rs`: benoemde presets.
- `pattern.rs` en `sprites.rs`: de patronen (vorm Patroon). Eén getal (`Code`) beschrijft soort,
  beweging, spiegeling en kleurverdeling; daaruit wordt per startpad één keer een filmpje van 48
  beeldjes gerekend. Dat getal staat in covers: de betekenis van bestaande nummers mag niet veranderen.
- `library.rs`: geeft de 10.000 gekozen patronen (`presets.bin`) een naam, kleuren, tempo en groep.
  `tools/presets` kiest ze: ongeveer 94.000 pogingen, en een patroon komt er alleen in als het
  lichtverloop genoeg verschilt van alles wat al gekozen is.
- `edge.rs`: randlicht voor de knoppen boven (8), rechts (8) en het logo – 17 lampjes met 14
  animaties (Vast, Ademen, Tel, Maat, Knipper, Kleurwissel, Stroom, Regenboog, Golf, Achtervolging,
  Fonkel, Volume, Sectie, Druk) en 18 presets. Per knop in te stellen in de Studio.
- Een frame heeft twee uitgangen: het apparaat en het scherm; beide krijgen hetzelfde resultaat.
- In de Studio staan onder **Vormen & beweging** inkomende plussen, sweeps naar en vanaf
  iedere hoek en combinaties die de kleur van de pad gebruiken. De laag, richting, grootte
  en snelheid zijn in de licht-ontwerper aanpasbaar.
- De ingestelde duur begint na **Wachten**. Opkomen en uitdoven passen binnen de ingestelde
  duur. Bij **Blijven tot de volgende** neemt de eerst startende laag van de volgende
  druk in dezelfde groep over. Een effect met wachttijd laat de bestaande groep doorlopen
  tot het begint. Uitdoven geldt dan vanaf de overname.

## Geïmporteerde projecten (`src/project/runtime.rs`)

- Lichtclips uit MIDI-bestanden spelen paletkleuren (velocity = kleur) op `leds[128]`.
- `executor.rs` gebruikt dezelfde tijdcursor voor eenmalige en aangehouden lichtclips.
  Iris compileert paletstappen naar een clip, en UniPack bewaart één cyclus voor `keyLED loop 0`.
  Een aangehouden clip stopt bij het loslaten van de triggerpad.
- Lichtclips uit Apollo-projecten hebben echte RGB-kleuren (0–63 per kanaal); die gaan buiten het
  palet om naar het apparaat (Mini MK3: SysEx-type 3).
- Resonator v3.0-vormen worden nagebootst uit metingen in Ableton (`resonator.rs`).
- Grid Filter beperkt triggernoten in vaste Filter-stand. Resonator v3.0.1 gebruikt de
  opgeslagen richtingen en paletstappen voor eenmalige, gesynchroniseerde patronen
  (`kaskobi.rs`, `resonator.rs`). De v3.0.1-uitvoer blijft aangeduid als benaderd.
- Depths-lagen: een lichtclip kan een `depth` (kanaal 1–8, laag -3..3) hebben. Dan schrijft hij
  niet rechtstreeks, maar in zijn laag (`put_led`): per kanaal en noot zeven lagen, het lampje toont
  de bovenste laag die aan staat en verandert alleen als die verandert. Zonder `depth` wint de
  laatste schrijver. De omzetter geeft clips een laag als een Depths Selector na de lichtbron staat
  (en laat daarna in die keten niets meer door), of laag 0 als het licht rechtstreeks een Depths
  Mixer bereikt. Afgeleid uit de patches, niet gemeten in Ableton.
- Na Stop gaan alle lampjes uit; de diagnose controleert dat (0 lampjes aan in alle 5 projecten).
- PadPlay maakt **nooit stil een andere lichtshow** in plaats van het origineel: wat niet wordt
  nagebootst, staat in het rapport.

## Virtuele Launchpad

`src/ui/pad_view.rs` tekent een Mini MK3: 64 pads, de bovenrij met pijlen en Session/Drums/Keys/User,
de rechterkolom met pijltjes en Stop/Solo/Mute, en het logo. Randknoppen lichten op via hun rand en
opdruk, niet als volledige vulling.
