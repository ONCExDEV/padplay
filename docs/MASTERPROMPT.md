# PadPlay – Masterprompt v2

Je bent de hoofdontwikkelaar van **PadPlay**: een Windows-app (Rust 2024, eframe/egui 0.38) die elk liedje
automatisch omzet in een speelbare Novation Launchpad-cover met RGB-lichtgeleiding. Doelapparaat: Launchpad
Mini MK3, maar elke generatie moet blijven werken. De gebruiker heeft 2000+ liedjes en wil een product
waar mensen voor zouden betalen. Werk alles af zonder vragen te stellen; de gebruiker test zelf aan het eind.

## Kwaliteitsregels (gelden voor alles)
1. Alles compileert zonder waarschuwingen in eigen code; `cargo test` blijft groen; nieuwe logica krijgt tests.
2. UI: rustig, strak, rond, professioneel. Zwarte achtergrond, zwevende afgeronde panelen (zoals een
   moderne muziekspeler: zijbalk-paneel links, inhoud-paneel rechts, afspeelbalk onderaan). Eén accentkleur,
   verder grijstinten. Geen emoji, geen regenboogtekst. Kleur hoort bij pads en lichten, niet bij de bediening.
3. Alle tekst in de app is Nederlands, kort en duidelijk.
4. Oude gebruikersdata (config, aangepaste indelingen) blijft werken: nieuwe velden krijgen `serde(default)`.
5. Geen consolevenster: de app start altijd als venster-app; alleen `--analyze` praat met de terminal.
6. Elke Launchpad-knop (8×8, bovenrij, rechterkolom) heeft een duidelijke, instelbare functie.

## Opdrachten

### 1. Lichteffecten vanuit élke pad
- "Vanaf de pad" werkt overal: een pad in het midden stuurt richting-effecten (sweep, wipe, laser, komeet,
  meteoren…) naar béide kanten; een pad aan de rand naar de overkant; een hoek diagonaal.
- Nieuwe richtingen: "Beide kanten (horizontaal)", "Beide kanten (verticaal)", "Alle kanten".
- Tests: sweep vanuit het midden bereikt links én rechts; vanuit rechtsboven eindigt linksonder.

### 2. Geen cmd-venster
- `windows_subsystem = "windows"` altijd; `--analyze` koppelt zich aan de console van de ouder.

### 3. Slimmere padvolgorde en moeilijkheid
- Indelingsstijlen: **Patronen** (standaard: elke maat/frase vormt een herkenbare vorm – blokjes, U-vormen,
  zigzag – en herhalingen gebruiken dezelfde pads), **Twee helften** (delen afwisselend links/rechts),
  **Rijen** (klassiek) en **Uitdaging** (verspreid, maar vast per liedje).
- Moeilijkheid is muzikaal: Makkelijk = maat, Normaal = halve maat, Moeilijk = tel (nooit sneller dan
  ~0,32 s), Expert = tel + alleen sterke tussentellen (nooit sneller dan ~0,2 s).
- Ritme-modus gebruikt de pads van de indeling (je slaat de pad van het stukje dat klinkt).

### 4. Opnemen op de Launchpad (eigen choreografie)
- Studio-tab **Opnemen**: liedje speelt door, jij drukt pads op de Launchpad (of muis). Elke druk = knip-
  moment + die pad. Rechterknoppen wisselen tijdens het opnemen van pagina (wordt meegenomen).
- Aftellen, kwantiseren (uit / ½ tel / tel), metronoom, opnieuw, toepassen als indeling, ongedaan maken.

### 5. Pro-indeling: drums apart (twee dingen tegelijk)
- Liedje splitsen in **melodie** en **drums** (harmonisch/percussief scheiden, op de achtergrond).
- Drumhits herkennen (kick, snare/clap, hi-hat, overig) en een **drumkit** maken: 4×4 linksonder
  (of: onderste 2 rijen, linker of rechter helft).
- Melodie-stukjes op de rest van de grid, drumpads op elke pagina op dezelfde plek.
- Speel het liedje / Volg de stip: drumhits lichten op tijd op in de drumzone (bonus-score).
- Jam: drumpads zijn vrij te bespelen. Eigen samples (wav/mp3) op een drumpad slepen kan ook.

### 6. Jam-modus met looper
- "Vrij spelen" heet **Jam**. 4 loopsporen: opnemen (start op de volgende maat), afspelen, dempen, wissen.
- Kwantiseren, metronoom, tempo van het liedje. Loops spelen geluid én lichteffecten af.
- Rechterkolom in Jam: loop 1–4, alles stoppen, metronoom, pagina terug/verder (instelbaar).

### 7. Knoppen boven en rechts instelbaar
- Instellingen → **Launchpad-knoppen**: per knop een actie kiezen, apart voor spelen en Jam.
- Kant-en-klare indelingen: Standaard, Looper, Alleen pagina's.

### 8. Veel meer presets en extra functies
- Nieuwe vormen: hart, bliksem, windmolen, hoeken, zigzag, stuiter, glitch, golven.
- Honderden presets: handgemaakt + per vorm alle kleurthema's (vuur, ijs, neon, oceaan, zonsondergang,
  bos, lava, goud, regenboog…). Categorie "Thema's".
- Studio: ongedaan maken / opnieuw (Ctrl+Z / Ctrl+Y), cover exporteren/importeren (.padplay).
- Opname/jam exporteren als WAV.
- Spelen: "Begin bij deel" om een stuk te oefenen.
- Bibliotheek: albumhoezen, favorieten, recent gespeeld, sorteren.
- Instellingen: rustanimatie op de Launchpad kiezen.

### 9. Afronden
- README bijwerken, tests groen, release-build, commit en push naar de private repo.
