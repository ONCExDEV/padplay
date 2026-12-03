# Novation Launchpad — onderzoek naar alle generaties

Datum: 2026-12-03. Bronnen: de officiële Novation/Focusrite *Programmer's Reference*-handleidingen
(zelf gelezen, inclusief de tabellen die als plaatje in de PDF staan), de Rust-crate `launchy`,
de Python-library `launchpad.py`, de app LPHK en Microsoft-documentatie over Windows MIDI.
Alles wat niet uit een officiële handleiding komt staat gemarkeerd met **(niet officieel)**.

Doelapparaat: **Launchpad Mini MK3** (bol.com-link = "Launchpad Mini MK3", MPN `LAUNCHPAD-MINI-MK3`,
USB-C, 64 RGB-pads, niet aanslaggevoelig, ~€85).

---

## 1. Overzicht van alle generaties

| Model | Jaar | Lampjes | Aanslag/druk | SysEx-header | Knoppen buiten 8x8 | Poorten |
|---|---|---|---|---|---|---|
| Launchpad (origineel, "MK1") | 2009 | rood/groen, 4 standen per kleur | nee | (alleen CC/notes) | 8 boven, 8 rechts | 1, niet class-compliant (driver nodig), traag: max ~400 berichten/s |
| Launchpad S | 2012 | rood/groen, helderder | nee | `F0 00 20 29 09` (tekst) | 8 boven, 8 rechts | 1, class-compliant, ~40× sneller |
| Launchpad Mini (MK1 en MK2) | 2013/2015 | rood/groen | nee | zelfde als S | 8 boven, 8 rechts | 1 |
| Launchpad MK2 | 2015 | RGB (128-palet + RGB 0–63) | nee | `F0 00 20 29 02 18` | 8 boven, 8 rechts | 1 ("Launchpad MK2") |
| Launchpad Pro | 2015 | RGB (palet + RGB 0–63) | ja + aftertouch | `F0 00 20 29 02 10` | 8 boven, 8 onder, 8 links, 8 rechts, zij-LED | 3 (Live / Standalone / MIDI-DIN) |
| Launchpad X | 2019 | RGB (palet + RGB 0–127) | ja + aftertouch | `F0 00 20 29 02 0C` | 8 boven, 8 rechts, logo | 2 (DAW / MIDI) |
| **Launchpad Mini MK3** | 2019 | RGB (palet + RGB 0–127) | **nee** | `F0 00 20 29 02 0D` | 8 boven, 8 rechts, logo | 2 (DAW / MIDI) |
| Launchpad Pro MK3 | 2019 | RGB (palet + RGB 0–127) | ja + aftertouch | `F0 00 20 29 02 0E` | boven, links, rechts, 2 rijen onder, Shift, logo | 3 (MIDI / DIN / DAW) |

Er is geen nieuwer Launchpad-model uitgekomen (stand december 2026). Novation bracht in oktober 2026
wel de **FLpad / FLpad Mini** uit voor FL Studio; dat is geen Launchpad en valt buiten deze lijst.

**Drie protocolfamilies:**
1. **Oud (rood/groen):** Launchpad, S, Mini MK1/MK2. Alles via note-on/CC op kanaal 1.
2. **RGB eerste generatie:** MK2 en Pro (2015). Eigen SysEx-commando's (`0A`, `0B`, `0E`, `14`, …).
3. **RGB "MK3-familie":** X, Mini MK3, Pro MK3. Bijna identiek, met hetzelfde LED-commando `03`.

---

## 2. Launchpad Mini MK3 (hoofddoel) — volledige referentie

### 2.1 USB-MIDI-poorten
- **LPMiniMK3 DAW In/Out** (onder Windows de *eerste* interface): voor DAW's (Ableton Session-modus).
- **LPMiniMK3 MIDI In/Out** (onder Windows de *tweede* interface): voor custom modes, **Programmer-modus** en lichtbesturing.
  **Onze app gebruikt deze poort.**
- Windows-namen (klassiek WinMM): de eerste poort krijgt de apparaatnaam, de rest krijgt `MIDIIN2 (...)` / `MIDIOUT2 (...)`.
  Verwacht dus iets als `LPMiniMK3 MIDI` + `MIDIIN2 (LPMiniMK3 MIDI)` / `MIDIOUT2 (LPMiniMK3 MIDI)`. Namen zijn
  maximaal 31 tekens. **(niet officieel, eerst controleren op een echt apparaat)**
- Note-off stuurt hij als note-on met velocity 0. Hij accepteert zowel `8x` als `9x` met velocity 0.

### 2.2 Identificatie
- Device Inquiry: `F0 7E 7F 06 01 F7`
- Antwoord (applicatie): `F0 7E 00 06 02 00 20 29 13 01 00 00 <4 bytes versie> F7`
- Antwoord (bootloader): `... 20 29 13 11 00 00 <4 bytes versie> F7`
- Let op: de handleidingen van X en Pro MK3 tonen exact hetzelfde antwoord (`13 01`). Het model herken je dus
  betrouwbaarder aan de **poortnaam** (`LPMiniMK3`, `LPX`, `LPProMK3`).

### 2.3 SysEx-commando's (header `F0 00 20 29 02 0D`, dan commando, data, `F7`)
Bijna alles heeft een "readback": stuur het commando zonder data en het apparaat antwoordt met de huidige waarde.

| Cmd | Functie | Data |
|---|---|---|
| `00` | Layout kiezen | `00` Session (alleen DAW-modus), `04` Custom 1 (Drums), `05` Custom 2 (Keys), `06` Custom 3 (User/licht), `0D` DAW Faders, `7F` Programmer |
| `01` | DAW-fader-bank instellen | `00 <oriëntatie 0=verticaal 1=horizontaal>` + max 8× `<index 0-7> <type 0=uni 1=bi> <CC> <paletkleur>` |
| `03` | **LED's aansturen** | max 81× `<type> <LED-index> <data>`; type `0` palet (1 byte), `1` knipperen (2 bytes: kleur B, kleur A), `2` pulseren (1 byte), `3` RGB (3 bytes, 0–127) |
| `07` | Lichtkrant | `<loop 0/1> <snelheid> <kleur> <ASCII-tekst>`; kleur = `00 <palet>` of `01 <R> <G> <B>`; snelheid ≥ `40` = negatief (scrollt de andere kant op); leeg bericht `…07 F7` stopt |
| `08` | Helderheid | `0`–`127` |
| `09` | Slaapstand | `0` = LED's uit, `1` = weer aan |
| `0A` | LED-feedback | `<intern 0/1> <extern 0/1>` |
| `0E` | **Programmer/Live-schakelaar** | `0` = Live, `1` = Programmer |
| `10` | DAW/Standalone | `0` standalone, `1` DAW |
| `12` | DAW-status wissen | `<session> 00 <cc>` (elk 0/1) |
| `14` | Session-knopkleur | `<actief> <inactief>` (paletnummers) |

**Belangrijk:** in Programmer-modus (via SysEx) werkt het Setup-menu niet. **Altijd terugzetten naar Live
(`…0E 00 F7`) als de app afsluit**, anders blijft de Launchpad "dood" tot je de kabel eruit trekt.

### 2.4 Knopnummering in Programmer-modus (uit de handleiding, p.10)
```
 CC91 CC92 CC93 CC94 CC95 CC96 CC97 CC98 | CC99 (logo)
  81   82   83   84   85   86   87   88  | CC89
  71   72   73   74   75   76   77   78  | CC79
  61   62   63   64   65   66   67   68  | CC69
  51   52   53   54   55   56   57   58  | CC59
  41   42   43   44   45   46   47   48  | CC49
  31   32   33   34   35   36   37   38  | CC39
  21   22   23   24   25   26   27   28  | CC29
  11   12   13   14   15   16   17   18  | CC19
```
- Formule: `nummer = 10 × rij + kolom`, rij 1 = onder, kolom 1 = links. Bovenrij = rij 9, rechterkolom = kolom 9.
- Het 8x8-raster stuurt **notes** (`90 nn 7F` bij indrukken, `90 nn 00` bij loslaten). De boven- en zijknoppen sturen **CC's** (`B0 cc 7F` / `B0 cc 00`).
- Voor de lampjes werken note en CC allebei, voor elke knop.
- Bovenrij op het apparaat: ↑ ↓ ← → Session Drums Keys User. Rechterkolom: scene-launch/Stop-Solo-Mute.
- Het logo (index 99) kan alleen een kleur krijgen. Het is geen knop.

### 2.5 Lampjes via gewone MIDI
- Kanaal 1 (`90`/`B0`) = vaste kleur, kanaal 2 (`91`/`B1`) = knipperen, kanaal 3 (`92`/`B2`) = pulseren.
- Velocity/CC-waarde = paletnummer (0–127, 0 = uit).
- Knipperen: wisselt tussen kleur A (de vaste/pulserende kleur) en kleur B, 50% van de tijd elk. Eén periode = 1 tel.
- Pulseren: van donker naar vol, één periode = 2 tellen.
- Tempo volgt **MIDI-clock** (`F8`, 24 per tel). Zonder clock gebruikt hij 120 BPM of het laatst ontvangen tempo.
- Voorbeelden: `90 0B 05` = linksonder rood, `91 51 13` = linksboven groen knipperend, `92 12 2D` = rechtsonder blauw pulserend.

### 2.6 Kleurenpalet (128 kleuren)
Notabele nummers: 0 uit, 1–3 grijs→wit, 5 rood, 9 oranje, 13 geel, 21 groen, 37 turquoise/cyaan, 45 blauw,
49 paars, 53 roze/magenta, 57 roze-rood. Rijen van 4 lopen telkens van licht naar donker (bv. 4 lichtrood,
5 rood, 6 en 7 donkerder). Het volledige palet staat op p.11 van de handleiding.
- Hetzelfde palet geldt voor MK2, Pro, X en Pro MK3.
- Voor de app: liever **RGB via SysEx `03`** gebruiken, dan heb je elke kleur. Het palet heb je alleen nodig voor knipperen en pulseren.

### 2.7 Overig
- Bootloader: Capture-MIDI-knop (rechtsonder, "Stop Solo Mute") ingedrukt houden tijdens het insteken.
  Daar stel je het device-ID (1–16, voor meerdere Mini's tegelijk), het "Onboarding" massaopslag-apparaat en de helderheid in.
- Er zijn geen aanslaggevoelige pads en geen aftertouch. Alleen aan/uit.

---

## 3. Oude rood/groen-familie (Launchpad MK1, S, Mini MK1/MK2)

- Alles op MIDI-kanaal 1, steeds 3 bytes.
- **Grid (X-Y-layout, standaard):** `note = 16 × rij + kolom`, oorsprong **linksboven**, rij 0–7, kolom 0–7.
  De scene-knoppen rechts zijn kolom 8 (notes 8, 24, 40, …, 120).
- **Bovenrij:** CC 104–111 (`B0 68`–`B0 6F`).
- **Drum-rack-layout:** `B0 00 02` (X-Y terug met `B0 00 01`).
- **Kleurbyte:** `16 × groen + rood + vlaggen`, waarbij groen en rood elk 0–3 zijn (uit/laag/midden/vol).
  Vlaggen: `12` normaal (Copy+Clear), `8` knipperen, `0` bij double-buffering.
  - Standaardwaarden: `0C` uit, `0D` rood laag, `0F` rood vol, `1D` amber laag, `3F` amber vol,
    `3E` geel vol, `1C` groen laag, `3C` groen vol.
  - Knipperend: `0B` rood, `3B` amber, `3A` geel, `38` groen.
- **Reset:** `B0 00 00`. **Alle LED's aan (test):** `B0 00 7D/7E/7F`.
- **Double buffering:** `B0 00 <20h + 4×update + display + 10h(copy) + 08h(flash)>`.
  Automatisch knipperen aan: `B0 00 28`.
- **Rapid update:** opeenvolgende `92 <kleur1> <kleur2>`, 2 LED's per bericht. Volgorde: 8x8 links→rechts en
  boven→onder, dan de 8 scene-knoppen, dan de 8 bovenknoppen.
- **Duty cycle/helderheid:** `B0 1E <16×(teller−1) + (noemer−3)>` (teller < 9) of `B0 1F …`. Standaard 1/5 = `B0 1E 02`.
  De S imiteert dit als helderheidscommando.
- **Lichtkrant (S en Mini):** `F0 00 20 29 09 <kleur(+64 = loop)> <tekst> F7`. Bytes 1–7 in de tekst = snelheid.
  Stoppen: `F0 00 20 29 09 00 F7`. Aan het einde stuurt hij `B0 00 03` terug.
- **Indrukken:** grid = `90 nn 7F` / `90 nn 00`, bovenrij = `B0 68..6F 7F/00`.
- Origineel MK1: max ~400 berichten/s (volledige refresh ≈ 200 ms), dus rapid update of double buffering gebruiken.
  De S en Mini zijn ~40× sneller.
- **Kleuren omzetten:** RGB naar rood/groen is verliesgevend. Blauw bestaat niet. Volgens Novation zijn alleen
  rood, amber en groen goed te onderscheiden.
- Windows: met de oude class-driver kan maar één programma tegelijk de Launchpad gebruiken. Op Windows 11 met de nieuwe
  "Windows MIDI Services" (uitgerold 2026) zijn alle poorten multi-client.

## 4. Launchpad MK2 (2015)
(Bron: `launchy`-broncode en de Pro-handleiding. De MK2-handleiding v1.03 is >10 MB en niet binnengehaald. **Nog verifiëren.**)
- Header `F0 00 20 29 02 18`. Poortnaam "Launchpad MK2".
- Grid: `note = 10 × rij + kolom` (11–88, rij 1 onder), net als de MK3. Rechterkolom: notes 19, 29, …, 89.
  **Bovenrij: CC 104–111** (anders dan MK3: 91–98!).
- Lampjes: `90`/`91`/`92` = vast/knipperen/pulseren (palet). SysEx: `0A` (LED+palet, max 80), `0B` (LED+RGB 0–63),
  `0C` kolom, `0D` rij, `0E` alles, `23` knipperen, `28` pulseren, `14` lichtkrant, `2B` faders, `22` layout.
- MIDI-clock: 40–240 BPM.

## 5. Launchpad Pro (2015, eerste generatie)
- Header `F0 00 20 29 02 10`. 3 poortparen: 1 = Live (Ableton), 2 = Standalone (Note/Drum/Fader/Programmer), 3 = MIDI-DIN.
- Standalone-layout: `…2C <0 Note | 1 Drum | 2 Fader | 3 Programmer> F7`. Modus: `…21 <0 Ableton | 1 Standalone> F7`.
- Programmer-layout: grid 11–88. Ronde knoppen: boven CC 91–98, onder CC 1–8, links CC 10–80, rechts CC 19–89.
  Zij-LED index 99.
- Lampjes: note-on/CC met paletnummer. In Programmer-modus gaan knipperen en pulseren **alleen via SysEx** (`23`, `28`),
  niet via kanaal 2/3.
- SysEx: `0A` LED+palet (max 97), `0B` LED+RGB 0–63 (max 78), `0C` kolom, `0D` rij, `0E` alles, `0F` raster-RGB
  (type 0 = 10×10, 1 = 8×8), `14` lichtkrant (`<kleur> <loop> <tekst>`, snelheid 1–7 in de tekst), `2B` faders.
- Aanslaggevoelig (velocity 1–127) + aftertouch. Device-inquiry-antwoord bevat `…20 29 51 00 00 00 <fw 4 bytes>`.

## 6. Launchpad X en Pro MK3 (zelfde familie als Mini MK3)
- **X** (`…02 0C`): commando's zoals de Mini MK3, plus `04` velocity-curve, `0B` aftertouch (poly/kanaal/uit + drempel),
  `0D` fader-velocity, `0F` DAW drum-rack, `13` drum-rackpositie, `15`/`16` Note-modus (schaal, octaaf,
  transponeren, kanaal), `17` Note-kleur. Layout `01` = Note-modus, `07` = Custom 4. Poorten "LPX DAW" / "LPX MIDI".
  Knopnummers zoals de Mini MK3.
- **Pro MK3** (`…02 0E`): **let op, de poortvolgorde is anders**: 1 = MIDI, 2 = DIN, 3 = DAW
  ("LPProMK3 MIDI/DIN/DAW"). Layout-commando heeft extra bytes: `…00 <layout> <pagina> 00 F7`, en Programmer is
  layout `11` (niet `7F`). Programmer/Live-schakelaar `0E` werkt ook. LED-SysEx `03` met max 106 entries.
  Knoppen: grid 11–88, boven CC 91–98, links CC 10–80, rechts CC 19–89, onderste rij 1 CC 101–108, onderste rij 2
  CC 1–8, Shift CC 90, logo CC 99. Faders hebben 4 banken (`01 <bank> <oriëntatie> …`).
  "Transmit Clock" moet soms uit (launchpad.py).

---

## 7. Gevolgen voor één gezamenlijk model in de app

- **Coördinaten:** gebruik een 10×10-raster (x 0–9, y 0–9) volgens het Programmer-nummer `10·y + x`. Dat past op
  MK2, Pro, X, Mini MK3 en Pro MK3 (`11`–`88` grid, `9x` boven, `x9` rechts, `x0` links, `0x` onder).
  Voor de oude familie vertaal je: rij_oud = 8 − y, kolom_oud = x − 1, note = 16·rij_oud + kolom_oud.
  Bovenrij 91–98 wordt CC 104–111.
- **Wat elk model heeft:** grid 8x8, bovenrij 8, rechterkolom 8. Pro/Pro MK3 hebben extra links en onder.
  Mini MK3/X/Pro MK3 hebben een logo-LED.
- **Kleur:** intern altijd RGB, en per model omzetten. Oude familie → rood/groen 0–3. MK2/Pro → 0–63.
  MK3-familie → 0–127.
- **Effecten:** knipperen/pulseren door het apparaat (beatsync) waar mogelijk, anders door de app zelf.
  De lichtkrant bestaat op alle modellen behalve het originele MK1.
- **Aanslag:** alleen Pro, X en Pro MK3. Op andere modellen is velocity altijd 127.
- **Opstarten per model:** MK3-familie = SysEx Programmer-modus aan, bij afsluiten Live. Pro = standalone +
  Programmer-layout. MK2 = Session-layout. Oud = reset `B0 00 00` + X-Y-layout.

## 8. Bestaande open-source software (ter inspiratie, niet om te kopiëren)
- **`launchy` (Rust, MIT, v0.4.1):** ondersteunt MK1, S, Mini, MK2, Mini MK3 (+ Launch Control).
  **Geen X, geen Pro, geen Pro MK3** (de README zegt van wel, maar de code heeft ze niet). Zoekt poorten met een vaste
  substring; voor de Mini MK3 is dat `"Launchpad Mini MK3 LPMiniMK3 MI"`. **Dat matcht onder Windows waarschijnlijk niet.**
  Eén onderhouder, weinig activiteit. Bruikbaar als naslag, maar beter zelf een dunne laag op `midir` bouwen.
- **`launchpad.py` (Python):** ondersteunt alle Launchpads plus meer. Zoekt poorten hoofdletterongevoelig
  ("MiniMK3", "Launchpad Pro", …). Is polling-gebaseerd.
- **LPHK (Python, GPL-3):** macro's/sneltoetsen/soundboard (toetsen, tekst typen, geluid, websites, muis) met een
  eigen scripttaal. Ondersteunt MK1/S/Mini/MK2, Pro in beta, **geen MK3-familie**. Laat zien wat gebruikers willen:
  soundboard voor streaming, sneltoetsen voor games en bewerken.
- **OpenLaunchDeck:** Stream Deck-achtig. Zet de Mini MK3 bij verbinden in Programmer-modus en bij sluiten terug.

## 9. Windows-aandachtspunten (gebruiker zit op Windows 11)
- Kies de **tweede** interface ("MIDI", niet "DAW") voor X/Mini MK3, en de **eerste** voor Pro MK3.
- Poortnamen kunnen per Windows-instelling verschillen (klassiek `MIDIIN2 (…)` of nieuwe stijl `… group N`,
  `(2)` voor een tweede apparaat). Match daarom op een stam (`LPMiniMK3`, `LPX`, `LPProMK3`, `Launchpad`) +
  rol (`MIDI`/`DAW`/`DIN`), hoofdletterongevoelig. Zoek opnieuw bij hot-plug en bied handmatige keuze als fallback.
- Windows 11 met Windows MIDI Services (2026): poorten zijn multi-client, dus de app en Ableton kunnen tegelijk open.
  Op oudere setups niet.
- `midir` op Windows: SysEx-invoer moet je expliciet toestaan (`ignore(Ignore::None)`).

## 10. Nog te verifiëren met de echte Mini MK3
1. De exacte Windows-poortnamen.
2. De 4 versiebytes in het device-inquiry-antwoord.
3. Of `03` met RGB 81 entries in één bericht vlot doorkomt (framerate voor animaties).
4. De MK2-details (officiële handleiding v1.03 nog lezen).
