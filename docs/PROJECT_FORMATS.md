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
| Apollo `.approj` | **Nog niet ondersteund** | Herkend en geweigerd met de melding dat het nog niet kan. Het formaat is onderzocht (zie [REPOSITORY_RESEARCH.md](REPOSITORY_RESEARCH.md)). |
| UniPack (`keyLED`/`keySound`) | **Nog niet ondersteund** | Geen lezer. |

## Eigen formaat

`project.json` (model `Project`) met `format_version`. Assets worden in de projectbibliotheek
gekopieerd (alleen de gebruikte samples). Het rapport (`report`) reist mee, zodat de app altijd kan
laten zien wat niet werd nagebootst.
