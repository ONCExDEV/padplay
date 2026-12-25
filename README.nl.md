# PadPlay

[English](README.md) · **Nederlands**

Speel je eigen muziek op een **Novation Launchpad**. PadPlay luistert naar een liedje, vindt het tempo, de maten en de
delen, knipt het in stukjes, zet die op de pads en maakt er een lichtshow bij. Jij speelt het, past het aan, neemt je
eigen versie op of bewaart het als video.

Het is een Windows-app: één bestand, geen installatie, geen account. Alles gebeurt op je eigen computer.

Gemaakt voor de **Launchpad Mini MK3**, en ook geschikt voor de MK1, S, Mini, MK2, Pro, X en Pro MK3. Geen Launchpad bij
de hand? Gebruik de muis of het toetsenbord.

## Wat je ermee kunt

- **Covers van elk liedje.** Sleep een mp3, flac, wav, ogg, m4a of aiff erin en je hebt een speelbare indeling met
  lichten.
- **Je eigen versie.** Verplaats pads, kies kleuren, teken lichten en neem je eigen volgorde op. Alles bewaart zichzelf en
  je kunt het ongedaan maken.
- **Zelf drummen.** Haal de kick, snare of hi-hat uit een liedje en speel ze zelf. Je pad geeft de echte klap uit het
  liedje terug.
- **Samples.** Knip een liedje in drums, bas, melodie en zang, en speel ze in de maat.
- **Projecten van anderen.** Open Launchpad-projecten van Ableton Live, UniPad en Apollo Studio, zonder die programma's.
- **Podium.** Het hele scherm, alleen je Launchpad. Neem jezelf op en bewaar het als video voor YouTube, TikTok of Reels.
- **Jouw uiterlijk.** Zes thema's: Nacht, Grafiet, Oceaan, Gloed, Dag en Zand. PadPlay kan ook Windows volgen.
- **Nederlands en Engels.** Wissel wanneer je wilt bij Instellingen; je gegevens blijven gelijk.

## Beginnen

1. Download PadPlay van de [releasepagina](https://github.com/ONCExDEV/padplay/releases) en start `padplay.exe`.
2. Sluit je Launchpad aan. PadPlay vindt hem vanzelf.
3. Kies je muziekmap bij **Muziek**, of sleep een liedje in het venster.
4. Dubbelklik op een liedje om te luisteren. Open het in de **Studio** om het aan te passen, of op het **Podium** om te
   spelen.

Reageert je Launchpad niet? Sluit eerst Ableton en andere muziekprogramma's: Windows laat maar één programma tegelijk toe.

## De weg vinden

De schermen staan links.

| Scherm | Waarvoor |
|---|---|
| **Start** | Verder waar je was |
| **Muziek** | Je liedjes, favorieten en afspeellijsten. PadPlay volgt één map en verandert je bestanden nooit. |
| **Covers** | Al je eigen covers, in mappen |
| **Studio** | Een cover maken: Licht, Indeling, Opnemen en Drums |
| **Samples** | Klanken uit je liedjes spelen |
| **Podium** | Optreden, op het hele scherm |
| **Projecten** | Launchpad-projecten van anderen spelen |

Instellingen en de staat van je Launchpad zijn altijd dichtbij. **Ctrl + K** vindt elk liedje, elke cover, elk project en
elke instelling, en **F1** toont alle sneltoetsen.

### Studio

- **Licht**: een kleur en lichteffect voor elke pad, tot vier lagen tegelijk. Kies uit 10.000 patronen, teken er zelf een,
  of laat PadPlay het hele liedje in één keer verlichten.
- **Indeling**: welk stukje van het liedje op welke pad zit, en hoe lang de stukjes zijn.
- **Drums**: kies welke drums je wilt spelen en op welke pads ze zitten.
- **Opnemen**: de enige plek om op te nemen. Speel de pads en de drums samen, luister het terug en zet het als je wilt
  *Gelijk met het liedje*. Kies dan **Bewaren** of **Opnieuw**. Je andere hand kun je er later overheen opnemen.

### Samples

Elk liedje heeft zijn eigen bord, zodat niets elkaar in de weg zit. Klik op een liedje en zijn klanken staan klaar: kick,
snare, hi-hat, hele beats, bas, melodie en zang. Haal een beat uit elkaar, of maak er zelf een.

### Projecten

Kies **Importeren**, of sleep bestanden in het venster. PadPlay opent:

| Van | Bestanden |
|---|---|
| Ableton Live | `.als`, een projectmap of een ZIP, ook Kaskobi-projecten |
| UniPad (UniPack) | een map, `.zip` of `.uni` |
| Apollo Studio | `.approj` en `.aptrk` (alleen licht) |

Klanken, pagina's, lichten en de tutorial komen mee. Speel het zelf, leer het stap voor stap, of laat het vanzelf spelen.
PadPlay leest projecten alleen: devices en scripts die erin zitten, worden nooit uitgevoerd.
Meer in [docs/projecten-speler.md](docs/projecten-speler.md).

## Goed om te weten

- **Je gegevens** staan in `%APPDATA%\PadPlay`. Instellingen → **Back-up** zet alles in één bestand; er is ook elke dag
  vanzelf een back-up.
- **Optionele downloads** bij Instellingen: een model dat liedjes netjes splitst in zang, bas, melodie en losse drums
  (288 MB), en een set instrumenten (32 MB). PadPlay werkt ook zonder.
- **De Looper en de spelvormen** staan eerst uit. Zet ze aan bij Instellingen.
- **Voor andere programma's**: PadPlay heeft een ingebouwde MCP-server (`padplay.exe --mcp`). Die werkt in een eigen kopie
  van je gegevens; bij jou verandert er niets tot je het overneemt bij Instellingen.

## Zelf bouwen

Je hebt Windows en [Rust](https://rustup.rs) nodig.

```powershell
cargo build --release
cargo test
```

Het resultaat is `target\release\padplay.exe`, één los bestand. De analyse van een liedje in de terminal bekijken:

```powershell
.\target\release\padplay.exe --analyze "liedje.mp3"
```

De code staat uitgelegd in [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) en de schermen in [docs/UI.md](docs/UI.md). De
licenties van anderen staan in [docs/THIRD_PARTY_LICENSES.md](docs/THIRD_PARTY_LICENSES.md).

## Licentie

Copyright (C) 2026 ONCExDEV

[GNU Affero General Public License v3.0](LICENSE). Je mag PadPlay gebruiken, aanpassen en delen. Verspreid je iets dat erop
gebaseerd is, of bied je het aan via een netwerk, dan moet de broncode onder dezelfde licentie beschikbaar zijn.
