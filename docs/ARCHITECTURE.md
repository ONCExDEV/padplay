# Architectuur

PadPlay is één Rust-programma (edition 2024) voor Windows met een egui/eframe-interface. Er is geen
eigen server. Het netwerk wordt alleen gebruikt om te kijken of er een nieuwe versie is (`update.rs`) en voor
onderdelen die je zelf kiest te downloaden (`download.rs`), beide via de `curl` van Windows.

## Modules

| Map | Wat |
|---|---|
| `audio/` | Decoderen (symphonia), resampling, de mixer met lage vertraging (`engine.rs`, cpal), ingebouwde drums, effecten, Ableton-Limiter en EQ Eight voor projecten (`mastering.rs`), de sporenspeler van de Looper (`rack.rs`), instrumenten (`instruments.rs`), live effecten (`perform.rs`) en opnemen via microfoon of line-in (`input.rs`). |
| `analysis/` | Tempo, tellen, maten, secties, toonsoort en stems van een liedje (eigen DSP, rustfft); splitsen met AI (`split.rs`: SCNet voor drums, bas, zang en rest, daarna DrumSep voor kick, snare, hi-hat en toms). |
| `song/` | De muziekbibliotheek (SQLite via rusqlite), het automatisch gemaakte padplan (`map.rs`), versies. |
| `lights/` | Lichteffecten per pad (`fx.rs`), presets, randlicht van de knoppen boven/rechts en het logo (`edge.rs`), de automatische lichtshow (`autoshow.rs`). |
| `game/` | Spelen: invoer van de Launchpad, timing, looper, opname, scores. |
| `samples/` | Sampleborden: wat er op elke pad staat en hoe een bord vanzelf gevuld wordt. |
| `mix/` | Looper-sessies: sporen, clips en noten; live loopen (`live.rs`) en uitrekenen naar geluid (`render.rs`). |
| `video/` | Een optreden als MP4: beeldjes tekenen (`paint.rs`) en coderen met Windows (`encode.rs`). |
| `backup.rs` | Back-up maken en terugzetten. Terugzetten wisselt de mappen pas bij de volgende start. |
| `device/` | Launchpad-modellen, MIDI-poorten (midir), het protocol per generatie, kleurpalet. |
| `project/` | Projecten van anderen importeren en afspelen (Ableton Live Sets met Kaskobi-devices, Apollo, UniPack). |
| `ui/` | Alle schermen. `pad_view.rs` tekent de virtuele Launchpad. |

## Projectpijplijn

```
bestand / map / ZIP
  → importer::detect          (ZIP, map, .als, UniPack, .approj; .amxd en losse .mid worden met uitleg geweigerd)
  → archive (veilig uitpakken) / xml (begrensde GZIP+XML-boom)
  → ableton::convert + kaskobi (devices herkennen) + resonator (lichtvormen)
  → model::Project            (eigen, geversioneerd formaat: format_version, report)
  → store (projectbibliotheek op schijf, project.json + assets/)
  → runtime::Rt               (afspelen op een eigen thread, één monotone klok, event-heap)
```

`model::Project` bevat een `Report` met per onderdeel een niveau (Volledig / Deels / Afwezig) en per
device een `Support` (Nagebootst, Benaderd, Niet nodig, Niet nagebootst, Onbekend). Niets wordt stil
weggelaten: elk device dat niet wordt nagebootst staat in dat rapport.

## Diagnose

`project/diagnose.rs` lichtte een of meer projecten door zonder hardware: importeren, samples
decoderen, elke knop indrukken op een virtuele Launchpad (`runtime::CountingOut` telt geluiden),
controleren of lampjes uitgaan na Stop, en de Automatisch-tijdlijn in gesimuleerde tijd afspelen.
Problemen worden gegroepeerd per oorzaak. Zie [TESTING.md](TESTING.md).

## Draden

- UI-thread (eframe).
- Audio-callback (cpal) – zonder locks, gedeelde toestand via atomics.
- Projectspeler (`runtime`) – eigen thread, stuurt audio via een kloonbare handle en lampjes via de
  device-manager.
- Device-manager – MIDI in/uit, apparaten zoeken.
- Import en analyse – achtergrondthreads met voortgang.

## Interne formaten

- `SongMap` (padplan van een eigen liedje) en `Project` (geïmporteerd project) zijn serde-JSON met
  standaardwaarden voor nieuwe velden, zodat oudere bestanden blijven laden.
- `Project.format_version` wordt bij laden gecontroleerd.
