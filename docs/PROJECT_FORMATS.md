# Projectformaten

| Formaat | Status | Opmerking |
|---|---|---|
| Ableton Live Set `.als` (Live 10, 11, 12) | Ondersteund | GZIP + XML, begrensd ingelezen. Live 10-bestandsverwijzingen (`RelativePathElement`) worden omgezet. |
| Projectmap met `.als` | Ondersteund | De hoofd-Live Set wordt gekozen: niet in `Backup/`, zo hoog mogelijk, bij gelijke diepte de grootste. |
| ZIP met een project | Ondersteund | Veilig uitgepakt (zie [SECURITY.md](SECURITY.md)). Herkend aan extensie of `PK\x03\x04`. |
| Kaskobi MIDI Manager-sets | Ondersteund met rapport | Devices herkend aan naam en parameters; zie [SUPPORTED_DEVICES.md](SUPPORTED_DEVICES.md). |
| MIDI-lichtbestanden (`.mid`) in een project | Ondersteund | Als lichtclip. Een los `.mid` wordt geweigerd met uitleg (geen geluid). |
| Audio in projecten | WAV, AIFF, FLAC, MP3, OGG, M4A/AAC via symphonia | Warp, transpositie, slices en multisample worden gemeld. |
| Max for Live-device `.amxd` | Geweigerd met uitleg | PadPlay voert nooit Max-devices of scripts uit. Bekende devices in een `.als` worden herkend aan hun opgeslagen parameters. |
| Apollo `.approj` / `.aptrk` | Ondersteund (alleen licht) | Los, in een map of in een ZIP. Formaatversies 0 t/m 32. Zie hieronder. |
| UniPack (UniPad): map, `.zip` of `.uni` | Ondersteund | Herkend aan een map met `info` en `keySound`. Zie hieronder. |

## Apollo Studio

Code: `src/project/apollo.rs` (lezer) en `src/project/apollo_play.rs` (omzetting). Eigen code,
geschreven naar de formaatbeschrijving in Apollo Studio (BSD-3-Clause); niets overgenomen.

- Binair: `APOL`, int32-versie, daarna typebytes per object. Velden per versie zoals Apollo ze
  schrijft (bijv. 100 → 101 kleuren per frame vanaf versie 20). De undo-geschiedenis wordt niet gelezen.
- Apollo heeft geen geluid. PadPlay drukt bij het importeren elke knop virtueel in (en laat hem
  later los), rekent de keten door en bewaart het resultaat als RGB-lichtclips per knop
  (indrukken en loslaten apart).
- Multi kiest per druk een andere keten; dat wordt een reeks varianten die per druk rondgaat
  (maximaal 16).
- Sporen voor een andere Launchpad (meerdere apparaten) spelen niet mee; dat staat in het rapport.
- Per device staat in het rapport of het nagebootst of benaderd is; zie
  [SUPPORTED_DEVICES.md](SUPPORTED_DEVICES.md).

**Niet getest met echte Apollo-projecten**: alleen met zelfgemaakte testbestanden. Of echte
projecten van makers goed binnenkomen, moet nog blijken.

## UniPack (UniPad)

Code: `src/project/unipack.rs`. Eigen code, geschreven naar de formaatbeschrijving zoals UniPad
(LGPL-2.1) en UniConverter (Apache-2.0) die gebruiken; niets overgenomen.

- `info`: titel, maker, raster (`buttonX`/`buttonY`), aantal ketens. Alleen 8×8 wordt gespeeld.
- Ketens (chains) worden pagina's. Keten n kies je met ronde knop `mc 8+n` (rechterkolom voor 1–8,
  dan onder en links).
- `keySound`: klank per knop. Meerdere regels voor dezelfde knop wisselen per druk. `loop 0`
  herhaalt tot loslaten. Wormhole wisselt 100 ms na de druk van keten.
- `keyLED/`: lichtbestanden met RGB (`RRGGBB`) of paletkleur (`a 5`). Meerdere bestanden per knop
  wisselen per druk, op naam gesorteerd. Herhalingen worden uitgeschreven. `loop 0` loopt tot
  loslaten, maar uiterlijk 30 s.
- `autoPlay`: wordt de tijdlijn voor Automatisch spelen (en Leren). Ketenwissels worden drukken op
  de ketenknop.
- Tijd: 1 tik = 1 ms (60 BPM, 1000 tikken per tel); UniPack kent geen tempo.
- Tekst als UTF-8 of UTF-16 met BOM. Koreaanse CP949-tekst wordt niet omgezet en staat als
  waarschuwing in het rapport.

**Niet getest met echte UniPacks**: alleen met zelfgemaakte testpacks.

## Eigen formaat

`project.json` (model `Project`) met `format_version`. Assets worden in de projectbibliotheek
gekopieerd (alleen de gebruikte samples). Het rapport (`report`) reist mee, zodat de app altijd kan
laten zien wat niet werd nagebootst.
