# Projecten-speler: Launchpad-projecten importeren en spelen

Doel: **Downloaden. Importeren. Aansluiten. Spelen.** Je sleept een Launchpad-project (een ZIP met een Ableton Live Set,
of een losse `.als`) in PadPlay. PadPlay zet het om naar een eigen projectformaat, regelt de Launchpad en het geluid
zelf, en het project staat klaar met **Spelen**, **Leren** en **Automatisch**. Ableton en Max for Live zijn niet nodig.

Dit document beschrijft wat er gebouwd is, wat getest is, wat gedeeltelijk werkt en wat niet ondersteund wordt.

---

## 1. Hoe het werkt

```
ZIP / ALS ──► importer ──► archive (veilig uitpakken) ──► xml (veilig parsen) ──► ableton (omzetten)
                                                                                     │  kaskobi-adapters
                                                                                     ▼
                                     store (projectbibliotheek) ◄── eigen projectmodel (project.json + assets/)
                                                │
                                                ▼
                       runtime (eigen thread, monotone klok) ──► audio-engine (sample-exact)
                                                            └──► Launchpad (palet + RGB)
```

| Module | Wat het doet |
|---|---|
| `src/project/importer.rs` | Herkent het bestandstype, pakt uit in een tijdelijke map, zoekt de juiste `.als`, zet om, kopieert de samples en zet het project in de bibliotheek. Draait op een eigen thread, met voortgang en annuleren. |
| `src/project/archive.rs` | Veilig uitpakken van ZIP's (zie §4). |
| `src/project/xml.rs` | Veilige XML-parser voor Live Sets (gzip-XML), geen DOCTYPE en geen externe entiteiten. |
| `src/project/ableton.rs` | Zet een Live Set om naar het eigen model: pagina's, pads, samples, lichtclips, tutorial, automatisch spelen, paginawissels. |
| `src/project/kaskobi.rs` | Adapters voor de Max for Live-devices die in Launchpad-projecten voorkomen. Er wordt **niets uitgevoerd**: alleen de opgeslagen instellingen worden gelezen. |
| `src/project/layout.rs` | Notenindeling (interne noot ↔ knop op de Launchpad), afgeleid uit de tabellen van Input Manager v7 in een echt project. |
| `src/project/model.rs` | Het eigen projectmodel en het compatibiliteitsrapport. |
| `src/project/store.rs` | De projectbibliotheek in `%APPDATA%\PadPlay\projects\<id>\`, met `project.json`, `summary.json` en `assets/`. |
| `src/project/runtime.rs` | De speler: eigen thread, gebeurtenissenwachtrij op absolute tijd, sample-exacte audio, lichten op de monotone klok. |
| `src/project/midifile.rs` | Lezen van MIDI-lichtbestanden. |
| `src/ui/projects.rs` | Tabblad **Projecten**: bibliotheek, importeren, speler, diagnose en hardwaretest. |

### Het eigen projectformaat

`project.json` (versie `FORMAT_VERSION = 1`) bevat alles wat de speler nodig heeft. Na het importeren is het
oorspronkelijke project niet meer nodig.

- `pages`: de pagina's, met de startpagina en de paginaknoppen.
- `samples`: de klanken, met begin/eind, versterking, pan, aanslaggevoeligheid, fade-in/-uit en gate.
- `lights`: de originele lichtclips, met ticks, noot en paletkleur.
- `bindings`: per pagina en noot de acties bij indrukken en loslaten:
  - `PlaySample`;
  - `StartLight`;
  - `SetPage`, met vertraging in tellen of milliseconden;
  - een choke-groep.
- `timelines`:
  - *Tutorial* (de tutorialnoten);
  - *Performance* (wat er gespeeld wordt, met paginawissels uit de automatisering).

  Elke tijdlijn draagt een herkomst: *Origineel* of *Gegenereerd*.
- `report`: de compatibiliteitsstatus, per onderdeel het niveau, alle devices met hun ondersteuning, en de ontbrekende bestanden.

### Eén runtime voor alle modi

**Spelen**, **Leren** en **Automatisch** gebruiken precies dezelfde code (`Rt::press` / `Rt::release`):

- **Automatisch** drukt de pads uit de tijdlijn in via dezelfde weg als een echte druk.
- **Leren** zet gidskleuren op de pads die je moet indrukken. De kleur komt uit het project (Set Notes) of is de standaardkleur.

Details van de timing:

- Gebeurtenissen staan in een `BinaryHeap` op absolute `Instant`s.
- Audio wordt 30 ms vooruit ingepland op een exacte sample-positie (`EngineRemote::at`), zodat de timing niet afhangt van de UI.
- Lichten lopen op de monotone klok en volgen het projecttempo. De laatste kleur wint.
- De UI leest alleen een momentopname (`View`). Zonder venster blijft de speler gewoon lopen.
- Op Windows wordt `timeBeginPeriod(1)` gezet zolang de speler actief is.

### Lichten: origineel, nooit stil vervangen

Lichtclips worden in het originele palet afgespeeld. Velocity is de paletindex, via de palet-laag van de DeviceManager.

PadPlay maakt **geen** eigen lichtshow als het project er een heeft. Als er geen lichten zijn, of als er
lichtgebeurtenissen zijn zonder bekende plek, staat dat in het rapport en in het spelerscherm.

---

## 2. Compatibiliteitsstatussen

| Status | Betekenis |
|---|---|
| **Volledig ondersteund** | Alle onderdelen worden volledig nagebootst. |
| **Speelbaar** | Pads, klank en pagina's werken; sommige effecten zijn benaderd of ontbreken (staat in het rapport). |
| **Gedeeltelijk ondersteund** | Een belangrijk onderdeel ontbreekt of werkt maar deels. |
| **Bestanden ontbreken** | Samples of lichtbestanden zijn niet gevonden. |
| **Niet-ondersteunde devices** | Devices die het spelen bepalen worden niet herkend. |
| **Niet-ondersteund project** | Herkend bestand, maar (nog) niet om te zetten (bijv. Apollo/APPROJ, een losse `.mid` of `.amxd`). |
| **Ongeldig project** | Beschadigd of geen Launchpad-project. |

Elk device krijgt een eigen ondersteuning: *Nagebootst*, *Benaderd*, *Niet nodig*, *Niet ondersteund* of *Onbekend*.
Het rapport staat in het spelerscherm onder **Diagnose**.

---

## 3. Stand van zaken

### Gedaan en getest (automatische tests)

- **DeviceManager**:
  - geen halve verbinding meer;
  - duidelijke statussen;
  - palet-laag naast RGB;
  - een directe `DeviceLink` voor de speler;
  - een *tap* die invoer met tijdstempel rechtstreeks aan de speler geeft.
- **Hoesvalidatie**: gerepareerd.
- **Herkenning bij het slepen**: ZIP, ALS, MID, AMXD en Apollo-bestanden worden herkend. Bij niet-ondersteunde typen komt een duidelijke Nederlandse melding.
- **Veilig uitpakken** (`archive.rs`, getest):
  - geen `../` en geen absolute paden;
  - geen symlinks;
  - limieten op het aantal bestanden, de totale grootte, de grootte per bestand en de ratio (zip-bom);
  - `__MACOSX` en `._`-bestanden worden overgeslagen.
- **Veilige XML** (`xml.rs`, getest):
  - een DOCTYPE wordt geweigerd, dus geen XXE;
  - alleen de vijf standaardentiteiten;
  - limieten op grootte, aantal nodes en diepte.
- **Omzetten van een Live Set** (`ableton.rs`, getest met kunstmatige sets en met Bilewater):
  - Drum Racks per pagina (Instrument Rack met ketenkiezer);
  - `ReceivingNote`;
  - choke-groepen;
  - Simpler met begin/eind, volume (dB), pan, aanslaggevoeligheid, one-shot fades, gate en voices;
  - Utility en StereoGain voor de versterking;
  - het volume en mute van de rack-ketens.
- **Lichten**: MIDI Launcher-lichtbestanden per pad, via `KeyRange` binnen de pagina-rack van het lichtenspoor.
- **Paginaknoppen**: uit Page Switcher (rechterkolom).
- **Auto-Page**: doelpagina en vertraging, synchroon of in milliseconden, uit de opgeslagen toestand (getest). Een uitgeschakeld device wordt genegeerd.
- **Wormhole Lite** (xenogenesis): heeft dezelfde opgeslagen velden als Auto-Page, plus een aan/uit-schakelaar. Het wordt dus net zo behandeld.
  - Aangetoond in het arrangement: elke paginawissel valt 1/16 na een druk op de pad met dit device (tel 78 → 78,26 en 127,5 → 127,69).
- **Practice Mode**: telt als "niet nodig" als hij in het project uit staat. Staat hij aan, dan blijft hij "onbekend".
- **Pitch (MidiPitcher)**:
  - Met toonhoogte 0 en het volle bereik is het alleen een notenfilter vóór het volgende effect (de Resonator). Dat telt als "niet nodig".
  - Een rack met alleen zulke Pitch-ketens wordt ook echt als filter toegepast: de effecten erna (lichtbestanden en Resonator) krijgen alleen de noten binnen de toetsbereiken van die ketens. In xenogenesis valt zo pad 55 weg vóór de Resonator op 52–67, en speelt `b43.mid` op pagina 3 alleen op de 16 doorgelaten pads (eerder op 58).
  - Een Pitch die echt transponeert wordt apart gemeld als niet ondersteund.
- **Resonator v3.0** (benaderd, sinds omzetversie 4; kleurregel sinds versie 5): de vorm komt uit de opgeslagen instellingen. Kleuren en tijden zijn gemeten in de MIDI-uitvoer van Ableton (`ableton-main-out.mid`, `ableton-right-corner.mid`, zie `research/padplay-compatibility/XENOGENESIS_LED_TRACE.md`).
  - Alleen exemplaren met versie v3.0, de standaardtabellen (vaste vingerafdruk, dezelfde in alle exemplaren van xenogenesis en Bilewater), `live.numbox[1]` = 13 en menu's op 0.
  - **Kleurregel:** de kolom van de pad die het effect start bepaalt de familie: kolom 1–4 cyaan, kolom 5–8 geel. Alle pads van dat effect krijgen die familie, ook in de andere helft. Alle exemplaren hebben dezelfde instellingen, dus het verschil zit niet in de instellingen.
  - Geen richting aan: alleen de pad zelf, lange reeks.
  - Richtingen 8 en 9: een lijn vanaf de pad naar links en rechts, één kleurstap per pad, lange reeks.
  - Richtingen 8, 9, 10 en 11: een kruis met de korte reeks. Start links: de armen in rij en kolom lopen vanaf afstand 7 naar de pad toe (ongeveer 12 tick per stap), de pad als laatste. Start rechts: de pad zelf, één kleurstap later de vier buren.
  - Reeksen (96 tick per tel):

    | | Lang (puls, lijn) | Kort (kruis) |
    | --- | --- | --- |
    | Cyaan | 3, 36, 37, 41, 81, 57, 7 om de 13,5 tick, uit na ~100 | 3, 36, 37, 39 om de 20 tick, uit op 86 |
    | Geel | 3, 113, 13, 9, 5, 57, 51 om de 8 tick, uit op 61 | 3, 113, 13, 15 om de 9 tick, uit op 41,5 |

  - Niet nagebootst: herhaling bij lang vasthouden (de cyaan lijn liep in de meting twee keer, 108 tick uit elkaar), een enkele richting (8 of 9 alleen, xenogenesis pagina 3), andere combinaties van richtingen, afwijkende tabellen en Resonator v3.0.1 (Bilewater).
  - De Depths-lagen veranderen de kleur niet. Ze bepalen alleen welke laag zichtbaar is; PadPlay bootst dat sinds omzetversie 12 na (zie Depths hieronder).
- **Bestandsverwijzingen uit Live 10 en Live 11/12** (sinds omzetversie 6): één lezer (`ableton::file_ref`) voor samples, lichtbestanden en Max-devices.
  - Live 11/12: `RelativePath Value="Lights/a1.mid"` plus `Path`.
  - Live 10: mappen als `RelativePathElement Dir="…"` met de bestandsnaam los in `Name`; een lege `Dir` is de bovenliggende map. Lichtbestanden staan in een geneste `FileRef/FileRef`.
  - De zoekhint (`SearchHint/PathHint`, de map op de computer van de maker) en de Mac-alias in `Data` worden niet gebruikt. Daarna gelden dezelfde zoekvolgorde en dezelfde melding bij dubbele bestandsnamen als voor Live 11.
  - Getest met synthetische sets in beide vormen, uit een map en uit een ZIP. Carol of the BASS (Live 10.1.30) importeert nu met 6 pagina's, 318 pads met geluid, 317 klanken en 210 lichtclips. Daarvoor was dat nul.
- **Multi Effect en MultiMIDI: per druk de volgende variant** (sinds omzetversie 7). Nieuwe actie `Cycle { variants }`: elke druk op de pad voert de volgende variant uit, daarna weer de eerste. De teller per pad gaat terug naar het begin bij Stop/Opnieuw met reset.
  - **Multi Effect** (opgeslagen als `Multi Sample Mode` = 1, `Release Trigger` = 0) vóór een Instrument Rack of MIDI Effect Rack: één variant per kiezerwaarde van de ketens, oplopend. De opgeslagen ketenkiezer wordt dan niet gebruikt. Met andere instellingen blijft het device "onbekend" en klinkt het rack zoals opgeslagen.
  - **MultiMIDI** (`Release Trigger` = 0): de gevulde lichtvakken `dropfile1`, `dropfile2` … op volgorde van hun nummer; lege vakken tellen niet mee. Stilte aan het begin wordt niet overgeslagen.
  - Aangetoond uit de projecten:
    - Dash, pad 71 (pagina 1): zes ketens met aansluitende stukken van één audiobestand. De lengtes (0,5 en 0,75 tel bij 128 BPM) zijn precies de tussenpozen tussen de zes drukken in het arrangement, dat twee rondes van zes speelt. Het MIDI Effect Rack met lichtbestanden a7–a12 erachter hangt aan een tweede Multi Effect, dus licht en geluid wisselen gelijk op. Vroeger startte PadPlay alle zes lichten tegelijk.
    - Carol of the BASS, pads 40, 41, 42 en 49 (pagina 6): de tweede keten speelt het stuk audio dat 317.520 samples (24 tellen bij 200 BPM) verder ligt, en het arrangement drukt elke pad twee keer, 24 tellen uit elkaar.
    - Carol of the BASS, pads 86 en 87 (pagina 2): lichtbestand b4a eindigt waar b4b begint (en b5a/b5b), en het arrangement drukt elke pad twee keer, 3 tellen uit elkaar. Op 2026-12-05 door de gebruiker op de Mini MK3 vergeleken met Ableton: het wisselen klopt.
  - Afgeleid, niet gemeten: de volgorde bij meer dan twee lichtvakken, en dat de teller bij een reset teruggaat. Een geneste wisseling (Multi Effect binnen een Multi Effect) wordt niet nagebootst; dan speelt alles tegelijk, zoals voorheen.
  - Resultaat: Carol of the BASS en Dash staan nu op **Speelbaar** in plaats van "Niet-ondersteunde devices". Bilewater, Senorita en xenogenesis importeren gelijk (alleen het omzetnummer verandert).
- **Opnieuw omzetten**: elk project onthoudt met welke versie van de omzetting het gemaakt is (`CONVERTER_VERSION`). Importeer je een ouder omgezet project opnieuw, dan wordt het opnieuw omgezet in plaats van "staat er al".
- **Tutorial**: noten uit de arrangement-clip van het tutorialspoor (ook herhalende clips), met de gidskleur uit Set Notes.
- **Automatisch spelen**:
  - noten uit de arrangement-clip van het audiospoor;
  - **paginawissels uit de ketenkiezer-automatisering** (Bilewater: 6 wissels);
  - de startpagina uit de beginwaarde.
- **Projectbibliotheek**:
  - een eigen map met een id op basis van de inhoud;
  - opnieuw importeren levert "staat er al" op;
  - verwijderen met bevestiging;
  - de nieuwste projecten staan bovenaan;
  - het formaat wordt gevalideerd bij het laden.
- **Runtime** (getest met een opname-`AudioOut`):
  - pads spelen;
  - choke;
  - paginawissel met vertraging;
  - lichten volgen het tempo en slaan stilte over;
  - automatisch spelen gebruikt dezelfde weg en is sample-exact ingepland.
- **UI**:
  - tabblad **Projecten**, met slepen of de knop *Project importeren*;
  - voortgang met annuleren;
  - projectkaarten met status;
  - speler met Spelen / Leren / Automatisch, Stop / Opnieuw / Reset;
  - een virtuele Launchpad;
  - het diagnosepaneel;
  - de **hardwaretest**.
- **Metingen in de speler**:
  - invoerlatentie: van de tijdstempel van de MIDI-invoer tot de verwerking (laatste, gemiddeld en maximum);
  - de gerapporteerde audio-uitvoerlatentie;
  - het aantal gestarte klanken en lichtgebeurtenissen;
  - het samplegeheugen en de laadtijd.

### Acceptatietest Bilewater (Kaskobi, MIDI Manager v7)

Uitgevoerd met `cargo test bilewater -- --ignored --nocapture` (zie §5).

| | Resultaat |
|---|---|
| Importtijd | ± 0,7 s (uitpakken, omzetten en kopiëren) |
| Tempo | 174 BPM |
| Pagina's | 7 |
| Paginaknoppen | 7 |
| Pads met acties | 226 |
| Samples | 211, geen ontbrekende bestanden |
| Lichtbestanden | 99 |
| Tutorialnoten | 681 |
| Automatisch-noten | 674 |
| Paginawissels | 6, op tel 178, 251,5, 396, 467,5, 516 en 587,5 |
| Status | **Speelbaar** |
| Opnieuw importeren | "staat er al" |

### Gedeeltelijk (benaderd)

- **Depths (Mixer/Selector)**: per kanaal en noot zeven lagen; het lampje toont de bovenste laag die aan staat (afgeleid uit de patch, niet gemeten). Licht buiten de lagen: de laatste kleur wint.
- **Limiter**: begrenzer met vooruitkijken op spoor, groep en master; automatische release benaderd.
- **Utility**: alleen het volume.
- **Lichtgebeurtenissen op knoppen zonder bekende plek op de Mini MK3**: worden niet getoond en wel gemeld.
  - Het gaat om noten 12–19, 27, 126 en 127 (voor grotere Launchpads).
  - Bilewater heeft er 6188.
  - Er wordt niet geraden waar ze zouden moeten staan.

### Niet ondersteund (eerlijk gemeld in het rapport)

- **Resonator** (behalve de vormen van v3.0 hierboven) en **Grid Filter**: de gegenereerde rimpeleffecten worden niet nagebootst. Daarvoor zou het gedrag van de Max-patch nagebouwd moeten worden, en dat is niet aantoonbaar uit de Set af te leiden.
- **Project Control**: Ableton-bediening (transport, opnemen, maskers).
- **EQ Eight** en andere audio-effecten.
- **Video Palette**: niet nodig voor de Launchpad.
- **Transpose en warp** van samples. Gewarpte samples spelen ongewarpt.
- **Tempo-automatisering**: het projecttempo is vast.
- **Apollo / APPROJ**, losse `.mid` en losse `.amxd`: worden herkend, met een duidelijke melding.

### Niet getest

- **Er is geen fysieke test met een echte Launchpad Mini MK3 gedaan.**
  - De palet-SysEx, de LED-weergave, de knopindeling op het apparaat en de echte latentie (druk → geluid) zijn dus niet op hardware gecontroleerd.
  - De **hardwaretest** in PadPlay is er precies voor om dit te doen.
- De audio-uitvoer is getest via een opname-`AudioOut` en een gecompileerde engine, niet door te luisteren.

---

## 4. Veiligheid

- **AMXD en Max-patches worden nooit uitgevoerd.** Alleen de opgeslagen instellingen in de Live Set worden gelezen (`MxDBlob`, parameters).
- **Geen scripts of externe code.** Niets uit een project wordt uitgevoerd of geladen als code.
- **De firmware van de Launchpad wordt nooit gewijzigd.** PadPlay stuurt alleen gewone LED- en modusberichten (Programmer-modus).
- **Geen andere programma's afsluiten.** Is een MIDI-poort bezet, dan zegt PadPlay dat.
- **ZIP-bestanden** worden uitgepakt in een nieuwe tijdelijke map, met:
  - padcontrole;
  - geen symlinks;
  - limieten op het aantal bestanden, de grootte en de compressieverhouding.

  De tijdelijke map wordt altijd opgeruimd.
- **XML**: geen DOCTYPE en geen externe entiteiten (XXE). Er zijn limieten op grootte, nodes en diepte.
- **Samples** worden alleen gezocht binnen de map van het project. Paden die daarbuiten wijzen worden geweigerd.
- **Testprojecten staan niet in git** (zie `.gitignore`). Er worden geen samples of projecten van anderen verspreid.

---

## 5. Testen

```powershell
cargo fmt --check
cargo clippy --all-targets
cargo test
cargo build --release
```

Acceptatietest met een echt project. Het project zelf staat niet in de repository:

```powershell
$env:PADPLAY_TEST_PROJECT = "$env:USERPROFILE\Downloads\Bilewater (Rameses B DnB Remix) Project.zip"
cargo test bilewater -- --ignored --nocapture
```

Deze test importeert in een tijdelijke bibliotheek en print het volledige rapport. Hij controleert:

- 174 BPM, 7 pagina's en 7 paginaknoppen;
- geen ontbrekende bestanden;
- het project is speelbaar;
- 6 paginawissels;
- opnieuw importeren levert "staat er al" op.

### Hardwaretest (met de echte Launchpad)

**Projecten → Hardwaretest**:

1. **Knoppen**: druk elke knop één keer in. Elke bevestigde knop licht op en de teller loopt naar 80/80. Zo controleer je de knopindeling en de invoer.
2. **Kleuren 0–63** en **Kleuren 64–127**: het palet wordt op het apparaat getoond. Vergelijk dit met de kleuren in het venster.

Daarna: open Bilewater, kies **Automatisch**, en controleer of geluid, lichten en paginawissels gelijk lopen.
De diagnose toont de gemeten invoerlatentie.

---

## 6. Volgende stappen

- De resultaten van de fysieke test op de Mini MK3 verwerken.
- Resonator v3.0 op de Mini MK3 vergelijken met de opname; v3.0.1 (Bilewater) en Grid Filter alleen met een eigen opname van het gedrag.
- Depths-lagen vergelijken met een opname uit Ableton.
- Tempo-automatisering, transpose en warp.
- Apollo / APPROJ-importer.
- Indelingen voor grotere Launchpads (Pro MK3, X), zodat de extra knoppen een plek krijgen.
