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
| UniPack (`keyLED`/`keySound`) | **Nog niet ondersteund** | Geen lezer. |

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

## Eigen formaat

`project.json` (model `Project`) met `format_version`. Assets worden in de projectbibliotheek
gekopieerd (alleen de gebruikte samples). Het rapport (`report`) reist mee, zodat de app altijd kan
laten zien wat niet werd nagebootst.
