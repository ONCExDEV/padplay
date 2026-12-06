# Voortgang (masterplan "Universal Launchpad Studio")

Stand 2026-12-05. "Klaar" betekent gebouwd en met tests gedekt, tenzij anders vermeld.

| Onderdeel | Stand |
|---|---|
| Ableton `.als`, map, ZIP | Klaar |
| Kaskobi-devices (register met niveaus) | Klaar, met open punten (zie compatibiliteitsmatrix) |
| Veilig importeren (ZIP, XML, paden) | Klaar |
| Geen stil weglaten: rapport per device en onderdeel | Klaar |
| Batch-diagnose met oorzaken, JSON + Markdown, regressies | Klaar (deze ronde) |
| Virtuele Launchpad (Mini MK3-uiterlijk) met randlicht | Klaar, alleen op scherm gecontroleerd |
| Launchpad-protocollen alle generaties | Code aanwezig; alleen Mini MK3 aangesloten geweest |
| Audio-engine met lage vertraging | Aanwezig; vertraging niet gemeten |
| Lichteffecten voor eigen liedjes, editor | Klaar |
| Muziekbibliotheek en projectbibliotheek gescheiden | Klaar |
| Apollo `.approj` / `.aptrk` | Gebouwd (lezer, omzetting naar RGB-lichtclips, import); alleen met zelfgemaakte testbestanden getest |
| UniPack (UniPad) | Gebouwd (keySound, keyLED, autoPlay, ketens, wormhole); alleen met zelfgemaakte testpacks getest |
| Spotify / YouTube Music, previews | Niet gebouwd |
| MP3-conversie 192 kbps | Niet gebouwd |
| Reactieve lichtshow op willekeurige audio | Deels (lichteffecten op eigen liedjes volgen de analyse) |
| Hardware-verificatie in de testpijplijn | Niet gebouwd |
| Golden audio-tests tegen Ableton | Niet gebouwd |
| Depths-lichtlagen | Gebouwd; gedrag afgeleid uit de patch, niet tegen Ableton gemeten |
| Resonator v3.0.1 | Deels, eenmalige gesynchroniseerde patronen |
| Grid Filter | Vaste Filter-stand voor triggernoten |
| Iris | Niet gebouwd |
| Replay en vergelijking | CLI voor virtuele led- en paginatraces; opname staat open |

## Deze ronde

1. Repositories onderzocht ([REPOSITORY_RESEARCH.md](REPOSITORY_RESEARCH.md)).
2. `padplay --compat-report` gebouwd en op 5 projecten gedraaid.
3. Grootste oplosbare oorzaak: Velocity met vaste uitkomst op het tutorialspoor → gidskleur (Dash).
4. Devicekopieën ("-1") in één oorzaak.
5. Deze documentatie.
6. Apollo-import (alleen licht).
7. Lege pads in Senorita en xenogenesis onderzocht: in Ableton ook stil; apart geteld.
8. UniPack-import.
9. Audio-effecten (meest geraakte oorzaak, 5 projecten): Limiter-keten spoor → groep → master en EQ
   Eight nagebootst (`audio/mastering.rs`). Niet tegen Ableton's uitvoer vergeleken.
10. Depths-lichtlagen (3 projecten): Selector en Mixer geven lichtclips een kanaal en laag; de
    speler toont per noot de bovenste laag die aan staat. Geen regressies in het corpus.
11. Automatisering (2 projecten): lijnen op ketenkiezers achter een Multi Effect blijken opnames
    van dat Multi Effect (Carol) en tellen als gevolgd; geautomatiseerde ketenkiezers zonder Multi
    Effect worden een `Select` die de lijn volgt. Een Max-patch-executor is op verzoek niet gebouwd.
