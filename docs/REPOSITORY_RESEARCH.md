# Onderzoek externe repositories

Gecontroleerd op 2026-12-05 via de openbare GitHub-pagina's (README, licentiebestand, mappen).
Er is **geen code gekopieerd**. GPL-code is alleen als naslag bekeken; PadPlay neemt er niets uit over.

| Repository | Taal | Licentie | Wat het echt doet | Bruikbaar voor PadPlay |
|---|---|---|---|---|
| Amethyst (Launchpad-app) | Kotlin | GPL-3.0 | Launchpad-lichtshows, Apollo-conversie; volgens de README ook Ableton/UniPad-import. | Bevestigt de Mini MK3 SysEx-kop `F0 00 20 29 02 0D 03` en `3,index,R,G,B` per lampje, max. 81 per bericht – dat stond al in PadPlay (uit Novation's Programmer's Reference). Verder alleen naslag (GPL). |
| apollo-studio | C# | BSD-3-Clause | Lichtshow-editor. `.approj` is binair: magic `APOL`, int32-versie (nu 32), per object een typebyte (0 Preferences … 36 UndoManager), velden afhankelijk van de versie; een Frame is tijd + 101 kleuren. Geen audio. | Op basis hiervan is een eigen Rust-lezer gebouwd (`src/project/apollo.rs`, 2026-12-05). Ook de werking van de devices (`Apollo/Devices/*.cs`) en de knopnummering (`Converter.cs`, `Launchpad.cs`) zijn nagelezen. |
| DawVert | Python | GPL-3.0 | Omzetten tussen DAW-formaten, inclusief Ableton lezen/schrijven. Geen Launchpad-code. | Naslag voor het `.als`-formaat. |
| jake-g/ableton-parser | Python | geen licentie | Scripts die een `.als` uitlezen en rapporten maken. | Alleen ideeën; zonder licentie niet hergebruiken. |
| maranedah/pyableton | Python | geen licentie | Objectmodel voor `.als` met tests. | Alleen ideeën. |
| MineEric64/UniConverter-Project | VB.NET | Apache-2.0 | Ableton → UniPack (`keyLED`, `keySound`). Laatst bijgewerkt 2023. | Beschrijving van het UniPack-formaat; als naslag gebruikt voor PadPlay's eigen UniPack-lezer. |
| live-daw-tools/als-parser | JavaScript | MIT | `.als` inlezen, met tests. | Naslag. |
| suhina-daw | Rust | GPL-3.0 | Clip-launching DAW met een eigen `als`-crate. | Naslag (GPL). |
| tcrigdon1/Tessera_DAW | Rust | MIT | DAW; bevat een mp3-encoder-crate. | Mogelijk bruikbaar voor de 192 kbps-conversie; nog niet beoordeeld op kwaliteit of licenties van afhankelijkheden. |
| loombridge/beatlayer | Rust | GPL-3.0 | DAW. | Naslag (GPL). |

Alle tien bestaan. UniConverter bevat ook Launchpad-specifieke code voor UniPack-export.

## Git-bronnen bij de overdracht

Git-geschiedenis en beschikbare werkmappen bevestigden geen eerdere clones. De vorige notitie
beschrijft controle via openbare GitHub-pagina's. Alle tien repositories zijn als ondiepe
Git-clones opgehaald in de aparte `research`-map bij de Codex-uitvoer van deze chat. Alleen
bronbestanden en licenties zijn gelezen. Geen builds van derden, installaties of Max-patches
zijn uitgevoerd. Uit deze repositories is geen code geïntegreerd.

| Repository | Revisie | Licentie in clone | Relevante bron |
|---|---|---|---|
| anthonyhfm/Amethyst | `50e14f71c937911465a4be433a38363d4eb3ce16` | GPL-3.0 | `conversion/ableton/AbletonConverter.kt` routeert devices via `adapters/ableton/MxDeviceMidiEffectAdapter.kt`. `adapters/kaskobi/Resonator3Adapter.kt` leest verschillende velden voor v3.0 en v3.0.1. `GridFilterAdapter.kt` leest de opgeslagen matrix. `adapters/outbreak/IrisAdapter.kt` modelleert kleurtabellen, tempo/ms en aanhouden. Geen Project Control-adapter gevonden in de doorzochte Ableton-adapters. |
| mat1jaczyyy/apollo-studio | `fca034e0bad8430bc3802fa01530b404627f23e0` | BSD-3-Clause | `Apollo/Binary/Decoder.cs`, `Apollo/Devices/Flip.cs`, `Rotate.cs`; logo 100 passeert eenmaal, ook in bypass. De rotatie-/spiegelrichtingen van PadPlay komen overeen. |
| DawVert/DawVert | `c6c8be9e0660` | GPL-3.0 | `plugins/input/r_ableton.py` heeft omzetting voor devices, sampleverwijzingen en automation. |
| jake-g/ableton-parser | `50620978ac6e` | Geen hoofdlicentie aangetroffen | `parse_projects.py::parse_als_info` inventariseert sets en bestanden. |
| maranedah/pyableton | `6739e29b7bbd` | Geen hoofdlicentie aangetroffen | `src/pyableton/Ableton.py` biedt onder meer XML-, MusPy- en MIDI-export. |
| MineEric64/UniConverter-Project | `6b592a166ed0` | Apache-2.0 | `MainProject.vb` gebruikt aparte keySound- en keyLED-modules voor conversie. |
| live-daw-tools/als-parser | `94fe482d66e9` | MIT | `index.js`, `lib/` en echte Live Set-fixtures in Git. Windows kan het fixturepad met `Icon?` niet uitchecken. Licentie, bron en fixtures zijn via Git-objecten in te zien. |
| suhina-daw/suhina-daw | `0d9bbec850ac` | GPL-3.0 | `crates/als/src/lib.rs::{read_file,read_gzip,read_xml}`; aparte device- en automation-modules. |
| tcrigdon1/Tessera_DAW | `0ba37099dea0` | MIT | `crates/mp3/src/lib.rs::encode` biedt configureerbare bitrate. Kwaliteit en eventuele aanvullende licenties moeten vóór gebruik worden beoordeeld. |
| loombridge/beatlayer | `214ec2968450` | GPL-3.0 | `crates/midi-io/src/lib.rs` en `crates/midi-tools/` voor algemene MIDI-functionaliteit. |

De Kotlin-paden hierboven zijn relatief aan
`composeApp/src/commonMain/kotlin/dev/anthonyhfm/amethyst/`. Apollo-ontwikkelaars leveren
hier een lichtengine, zonder sample-audioketen. Deze broncontrole richtte zich op import,
device-instellingen en de eerste compatibiliteitsreparaties. Prestatieclaims en de dekking
van de overige upstream backends zijn hiermee nog niet bevestigd.

### Eigen apparaatonderzoek

- **Grid Filter** — Bilewater bewaart `matrixctrl` als reeksen `kolom, rij, waarde`, met
  oorsprong linksboven en coördinaten 0–9. De patch koppelt het interne pad via
  `---GridRemap`; de rijrichting staat daarom omgekeerd ten opzichte van `Pad.y`.
  `Multi Sample Mode[3] = 0` kiest de vaste allowlist; stand 1 werkt als Toggle.
  Statische patch-SHA-256 `2d07d456a791fbc8fefaa97783e289e2bbb27cdd89fe2a2d85e8315b9e801a2e`.
- **Resonator v3.0.1** — De opgeslagen `ParameterList` bevat `Steps`, `ColourSteps` en
  tijdparameters; de kleurvolgorde is statisch gecontroleerd via de genummerde kleurvakken
  `nu1`–`nu16`. De onderverdelingen omvatten 1/48, 1/24 en 1/12, bevestigd in de drie
  timingmenu's van de originele patch. De ruit volgt Manhattan-afstand. Bewijs voor
  exacte release, kleurpulsduur en gelijktijdige events ontbreekt. Statische patch-SHA-256
  `e29f0c1db95f8e951bac8b61dd06fadb8210165105abc22192930f676b789767`.
- **Iris** — Senorita gebruikt meerdere paletstappen en zowel eenmalige als lusprofielen.
  De tabel en tempo-instellingen zijn statisch te lezen. De plaatsing achter andere
  MIDI-apparaten vraagt om doorgifte van hun uitvoernoten en loslaatmomenten. Statische
  patch-SHA-256 `6bac4c2e3125689f2c13bf6489edd41fd41f6359687aebeceebd7cc1d9007d99`.

## Eerder eigen onderzoek

Het diepere formaatonderzoek (Ableton-XML, MIDI-routing, Kaskobi-devices, LED-protocol, onbekend
gedrag) staat lokaal in `docs/research/padplay-compatibility/` en wordt bewust niet meegecommit.
`docs/projecten-speler.md` beschrijft de staat van de projectspeler.

## Vervolgonderzoek voor de openstaande enginefuncties (2026-12-06)

Vijf extra repositories zijn opgehaald in dezelfde aparte onderzoeksmap. De bronbestanden en
licenties zijn direct uit Git gelezen. Er is geen externe code uitgevoerd of geïntegreerd.
De licenties hieronder zijn gecontroleerd op de opgehaalde revisie.

| Repository | Revisie en licentie | Gelezen bron en technisch resultaat |
|---|---|---|
| [lpminimk3](https://github.com/obeezzy/lpminimk3/tree/1633721ff43aaa1629850141155fc4b54f0613f1) | `1633721ff43aaa1629850141155fc4b54f0613f1`, MIT | `lpminimk3/midi_messages.py` scheidt MIDI-statusbytes van SysEx-kleurtypes. `Colorspec` kan verschillende kleurtypes bundelen. `components.py` heeft voor gewone statusberichten alleen Off/Static/Flash in de mapping. Gebruik de Novation-specificatie ook voor Pulse en tempo. |
| [LMMS](https://github.com/LMMS/lmms/tree/8996951c0b03c8e088164e9a35c0a652d6408f92) | `8996951c0b03c8e088164e9a35c0a652d6408f92`, GPL-2.0-or-later voor de gelezen bestanden | `src/core/InstrumentFunctions.cpp` maakt afgeleide noten voor akkoorden en arpeggio's. `src/core/NotePlayHandle.cpp::noteOff` laat die ook los en biedt bescherming tegen dubbele releases. Architectuurnaslag voor het levensverloop van gegenereerde noten. |
| [Tracktion Engine](https://github.com/Tracktion/tracktion_engine/tree/a0d03c5d7f2c6c24c7c25f6e8ead39e7cccf2d99) | `a0d03c5d7f2c6c24c7c25f6e8ead39e7cccf2d99`, GPL-3.0-or-later of commerciële licentie | `modules/tracktion_engine/model/clips/tracktion_WarpTimeManager.cpp` deelt de clip op bij markers en rekent tussen bron- en afspeeltijd. `tracktion_WarpTimeRenderJob.h` geeft die segmenten aan een aparte audio-renderer. Naslag voor de scheiding tussen timing en DSP. |
| [Signalsmith Stretch](https://github.com/Signalsmith-Audio/signalsmith-stretch/tree/88061fd4eda56a2353c5d65c74aa3f4ccf76f9da) | `88061fd4eda56a2353c5d65c74aa3f4ccf76f9da`, MIT | `signalsmith-stretch.h` biedt invoer- en uitvoerlatentie, voorbereidende samples, verschillende invoer-/uitvoerlengtes en onafhankelijk transponeren. Kandidaat voor audio uitrekken met behoud van toonhoogte. Klank en prestaties zijn hier niet gemeten. |
| [Signalsmith Linear](https://github.com/Signalsmith-Audio/linear/tree/0.6.6) | tag `0.6.6`, `7bb1c8f36794d6980080ce817c91f8da8fe56a66`, MIT | Stretch verwijst in `CMakeLists.txt` naar precies deze tag. Linear biedt optionele externe FFT-backends. Bij selectie van een backend moeten ook diens afhankelijkheden en licenties gecontroleerd worden. |

### MIDI-ketens en paginaroutering

- De Amethyst-adapters `MidiPitcherAdapter.kt`, `MidiChordAdapter.kt`, `MidiVelocityAdapter.kt`
  en `MidiNoteLengthAdapter.kt` bevestigen welke XML-velden en rackmacro-koppelingen nuttig
  zijn. Hun dekking verschilt. Pitch leest de verschuiving, Chord dedupliceert intervallen
  zonder diens individuele aanslagpercentages te laden, en Note Length zet de gekozen timing
  om in een Hold-device. Gebruik Abletons handleiding voor semantiek die de adapters
  weglaten. Pitch filtert vóór transpositie. Scale laat noten buiten het gekozen bereik
  ongewijzigd door en kan noten in het bereik blokkeren. Note Length kan een nieuwe noot
  genereren bij loslaten, met eigen timing en aanslag. [Ableton MIDI Effect Reference](https://www.ableton.com/en/live-manual/11/live-midi-effect-reference/).
- Apollo laat in `Apollo/Devices/KeyFilter.cs` ieder binnenkomend signaal door de filter
  gaan, ook na een effect dat nieuwe signalen produceert. `Hold.cs` koppelt een geplande
  reset aan de huidige noot en leegt zijn geheugen bij Stop. `Rotate.cs` en `Flip.cs`
  geven index 100 één keer door. Het BSD-voorbeeld voor geometrie is al vergeleken met
  PadPlay. Gebruik dezelfde garanties bij verdere routering. [Apollo-bron op de vastgelegde revisie](https://github.com/mat1jaczyyy/apollo-studio/tree/fca034e0bad8430bc3802fa01530b404627f23e0/Apollo/Devices).
- PadPlay bewaart bij import nu onder meer keuzes in `ableton.rs::NoteRoute` en
  `append_variants`. Voor een keten moeten de oorspronkelijke padinvoer en de uitvoernoot,
  aanslag, loslaatwaarde, het kanaal en de timing uit elkaar blijven. Een losgelaten pad moet
  zijn daadwerkelijk gestarte noten beëindigen, ook na een paginawissel. Een gelijknamige noot
  uit een andere keten mag daarbij zelfstandig actief blijven. Behoud `runtime.rs::Rt` en
  `executor.rs::Cursor` voor bestaande afspeelroutes.
- Relevantie in omzetversie 20. Bella Ciao en Bring Me Joy hebben samen 107 gemelde
  MidiVelocity- en 88 MidiNoteLength-instanties. Señorita heeft onder andere zes
  transponerende Pitch-instanties en vier niet nagebootste Iris-instanties. Vier lokale
  projecten hebben verschillende pagina-automatisering per spoor. De terugkerende oorzaak
  vraagt om route- en spoorstatus. Verifieer een samengestelde keten met toetszones en
  press/release, gevolgd door een test waarin twee sporen tegelijk verschillende pagina's
  selecteren. Dit zijn aantallen device-instanties uit het v20-rapport, geen aantallen
  aantoonbaar defecte pads.

### Resonator, Iris, Grid Filter en Project Control

- **Resonator**. `Resonator3Adapter.kt` onderscheidt v3.0 van v3.0.1 in parameter-ID's voor
  richting, rand, drie tijden en kleurslots. De adapter leest velden voor cirkel, vierkant
  en ruit, terwijl het uitvoerblok slechts acht rechte richtingen met Copy opbouwt. De
  ms-conversie bevat een afgeleide formule en de tabel voor tempodelingen bevat geen
  trioolwaarden. Gebruik de bestaande lokale v3.0.1-patchanalyse voor de menuvolgorde
  inclusief triolen. Kaskobi bevestigt dat v3 de nieuwe vormen ondersteunt en dat v4 het
  overlap- en releasesysteem heeft gewijzigd. Verifieer bij v3.0 en v3.0.1 afzonderlijk
  geometrie, omgekeerde richting, vroeg loslaten, herhaling en overlap. Bilewater bevat in
  v20 nog 18 niet nagebootste v3.0.1-instanties. [Kaskobi Resonator en versiegeschiedenis](https://www.kaskobi.com/resonator).
- **Iris**. Amethyst zet de niet-nul kleuren om in een gradient met een vaste tijd per stap
  en kan bij een lus herhalen zolang de noot vastgehouden wordt. De code gebruikt de
  binnenkomende signalen zoals ze na voorafgaande devices in de keten aankomen.
  De rechtstreekse PadPlay-variant in
  `kaskobi.rs::iris` en `executor.rs` heeft al een palet en lus. De ontbrekende routes
  horen op de algemene MIDI-keten. Test timing, stop bij loslaten en het verschil tussen
  afzonderlijke gelijktijdige noten. De upstream-filter op nul is specifiek voor de
  interpretatie van deze Iris-tabel. [Amethyst IrisAdapter](https://github.com/anthonyhfm/Amethyst/blob/50e14f71c937911465a4be433a38363d4eb3ce16/composeApp/src/commonMain/kotlin/dev/anthonyhfm/amethyst/conversion/ableton/adapters/outbreak/IrisAdapter.kt).
- **Grid Filter**. Amethyst zet alleen matrixcoördinaten om in een vaste filter. Kaskobi
  specificeert dat Toggle de opgeslagen selectie wijzigt die bij terugkeer naar Filter
  wordt toegepast. Dezelfde filter kan na een lichtgenerator staan. Modelleer modus en
  matrix per device-instantie en test of de selectie behouden blijft na terugschakelen.
  Een tweede test moet het filter toepassen op de uitvoer van een generator.
  [Kaskobi Grid Filter](https://www.kaskobi.com/grid-filter).
- **Project Control**. De Amethyst-dispatcher heeft geen Project Control-adapter. De
  changelog beschrijft versieafhankelijke transportfuncties, stoppen van effecten, reset
  van cycli, pagina en tempo, en hervatten van automatisering. Zeven lokale sets melden dit
  device. De bestaande patchnotities bewijzen nog geen koppeling van de gevonden generieke
  Max-velden aan die opdrachten. De importer mag een ingang pas koppelen wanneer de
  versie, mapping en actie uit projectdata zijn vastgesteld. Bestaande Stop- en
  paginabediening in `runtime.rs` kan dan de opdracht uitvoeren. Verifieer resetten van
  cycli, Stop tijdens een lus en herstart met actieve pagina-automatisering.
  [Kaskobi Project Control](https://www.kaskobi.com/project-control).

### Flash, Pulse, Top Lights en Warp

- **Flash/Pulse**. Novation specificeert voor de Mini MK3 in Programmer-modus
  `90/B0` voor statisch, `91/B1` voor Flash en `92/B2` voor Pulse. Flash wisselt de
  vorige statische of pulserende kleur A en de nieuwe kleur B in één beat, ieder een halve
  beat. Pulse duurt twee beats. De hardware gebruikt de MIDI-klok, de laatst ontvangen
  klok of 120 BPM. SysEx 03 heeft afzonderlijke types voor statisch, Flash met twee
  paletwaarden, Pulse en RGB. PadPlay reduceert in `ableton.rs::light_file` iedere
  niet-nul MIDI-kanaalindex tot dezelfde statische kleur. Bewaar expliciete lichtmodi
  vanaf aantoonbare Launchpad-uitvoer via `model.rs::LightEvent`, de compositor,
  `device/protocol.rs::encode` en replay. Een intern MIDI-kanaal kan bijvoorbeeld een
  Depths-laag aanduiden. Verifieer dat de poort/routering de betekenis levert. Voor
  hardwaretests zijn een vaste kleur gevolgd door Flash, Pulse op CC en Stop de eerste
  referentiegevallen. [Novation Programmer's Reference, pp. 12–14](https://fael-downloads-prod.focusrite.com/customer/prod/s3fs-public/downloads/Launchpad%20Mini%20-%20Programmers%20Reference%20Manual.pdf#page=12).
- **Top Lights**. Kaskobi's beschrijving bevestigt de omzetting van MIDI-noten naar CC
  voor de bovenste rij. Het v20-rapport noemt Top Lights in Bella Ciao en Bring Me Joy
  en TopLights2.1.3 in JY's project. Behandel de omzetting als protocol- en
  routegerelateerd. Verifieer eerst de projectvariant en het bijbehorende apparaatprofiel
  voordat een bestaand padnummer als CC wordt hergecodeerd.
  [Kaskobi Top Lights](https://www.youtube.com/watch?v=M7Cf4pQMsZc).
- **Warp**. DawVert leest `SecTime` en `BeatTime` in `plugins/input/r_ableton.py`
  en onderscheidt Re-Pitch (`WarpMode == 3`) en Warp met behoud van toonhoogte.
  PadPlay accepteert in `ableton.rs::audio_clip_start` nu markers met vrijwel constante
  snelheid die overeenkomt met het projecttempo. Tracktion laat zien hoe markersegmenten
  van de renderstap te scheiden. Re-Pitch kan als clippositie naar bronsample worden
  gemodelleerd en met de bestaande audio-resampler worden onderzocht. Voor varianten die
  toonhoogte bewaren is Signalsmith een MIT-kandidaat voor een begrensde proef tijdens
  import/voorbereiding. Ableton beschrijft afzonderlijke algoritmes en parameters voor
  Beats, Tones, Texture en Complex/Pro. Een algemene stretcher bewijst geen klankgelijkheid.
  Vergelijk markeruitlijning, pitch, transiënten, loops en overgangen tegen WAV-referenties.
  [DawVert-importbron](https://github.com/DawVert/DawVert/blob/c6c8be9e0660/plugins/input/r_ableton.py) · [Ableton Warp Modes](https://www.ableton.com/en/live-manual/11/audio-clips-tempo-and-warping/#warp-modes).
- **Audio-effecten per spoor**. JY's project meldt Compressor2, Delay, Phaser en drie
  Reverbs. De gelezen Tracktion-effecten in `modules/tracktion_engine/plugins/effects/`
  illustreren de verschillende toestanden. Delay bewaart feedback in een buffer,
  Phaser werkt met filtertoestand en modulatie, Reverb gebruikt apart mono/stereo en
  Compressor kan een aparte sidechain volgen. Gebruik dit als architectuurnaslag voor
  generalisatie van PadPlays bestaande busketen in `src/audio/mastering.rs` en behoud
  de volgorde en mixpositie uit de Live Set. Test effectstaarten met een impuls en
  compressorrespons met een aparte testsignaal-ingang. De Tracktion-bron bepaalt de
  klank en parameterconversie van Ableton niet.
  [Tracktion-effecten op de opgehaalde revisie](https://github.com/Tracktion/tracktion_engine/tree/a0d03c5d7f2c6c24c7c25f6e8ead39e7cccf2d99/modules/tracktion_engine/plugins/effects).

Aanbevolen volgende implementatie op basis van het corpus is volledige doorgifte van
MIDI-noten en releases door racks, beginnend met Pitch, Velocity en Note Length. Flash/Pulse
kan als apart hardwareprotocol met replay worden gevalideerd. Deze ronde was brononderzoek.
De genoemde afspeelresultaten en aantallen komen uit de bestaande v20-rapporten.

### Aanvullende lokale formaatcontrole bij omzetversie 21

- De ingebouwde Live 12 Trial-presets `Major.adv`, `Minor.adv`, `Whole Tone.adv` en
  `Major Pentatonic.adv` onder `Resources/Core Library/Devices/MIDI Effects/Scale`
  bevestigen dat `Mapping.0`–`Mapping.11` doeltoonklassen bevatten. In Major is invoer
  C♯ bijvoorbeeld opgeslagen als 0 (C), en D als 2 (D). Het all-zero profiel in Señorita
  is daarmee een omzetting naar C per octaaf. De presetbestanden zijn alleen als XML gelezen.
- In de Live 9-sets die Velocity en Note Length veel gebruiken staat de werkelijke
  instelling ook in omliggende rackmacro's. `MaxOut` en `MinOut` delen in verschillende
  ketens dezelfde `KeyMidi` op kanaal 16, met macro-index in `NoteOrController`. De 88
  actieve `MidiNoteLength`-instanties gebruiken diezelfde vorm voor `SyncedLength`,
  telkens macro 0 met opgeslagen parameterbereik 1–9. De bijbehorende rackmacro heeft
  onder andere opgeslagen waarden 0, 30 en 60. Dit verklaart waarom alleen de
  `Manual`-waarde van het device gebruiken onvolledig is. De macro en zijn
  automatisering moeten via de bijbehorende rackcontext worden gelezen.
