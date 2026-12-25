# PadPlay-interface

Hoe de schermen in elkaar zitten en waar ze in de code staan. Voor gebruikers: [README.nl.md](../README.nl.md).

## Opbouw van het venster
- Alles ligt als losse, afgeronde vlakken op een rustige achtergrond: navigatie, browser, werkvlak en afspeelbalk. Kaarten liggen daar weer op. Van achter naar voor: `BG`, `PANEL`, `RAISED`.
- **Navigatie** (links, `src/ui/shell.rs`): Start · Muziek · Covers · Studio · Samples · Podium · Projecten, onderaan Zoeken en Instellingen. **Spelen** en **Looper** staan er alleen als je ze aanzet bij Instellingen (`Config::play_tab`, `Config::looper_tab`).
- **Bovenbalk**: paneelknop (browser in/uit, Ctrl+B) en de naam van het scherm. Een scherm herhaalt die naam dus niet. In de Studio ook het geladen liedje, de cover-kiezer en afspelen/stop met de tijd. Rechts het volume en de Launchpad.
- **Browser** (naast de navigatie) hangt af van het scherm; op Start en het Podium is hij er niet.
  - Muziek: alle liedjes, favorieten, onlangs gespeeld en eigen afspeellijsten.
  - Covers en Projecten: alles, favorieten en eigen mappen (slepen, hernoemen, verwijderen); bij Covers ook Onlangs verwijderd.
  - Studio › Licht: presets. Studio › Indeling: wat nog niet op een pad staat.
  - Samples: borden en liedjes. Instellingen: categorieën.
  - Bij een smal venster gaat de browser vanzelf dicht.
- **Afspeelbalk** onderaan (`src/ui/player.rs`): vorige, speel/pauze, volgende, doorspoelen, en welk liedje het is. Hij staat los van het spel en pauzeert vanzelf in de Studio, op het Podium en in een project.
- **Launchpad buiten het spelen om**: de rustige animatie, of muziekbalken zolang er een liedje speelt.
- **Volume** (overal): 0–150 % voor alles wat PadPlay laat horen. Klik op de luidspreker of Ctrl+M = dempen, Ctrl+pijl omhoog/omlaag = 5 % harder/zachter, scrollen boven de regelaar werkt ook.

## Thema's
Zes thema's (`ThemeMode` in `src/config.rs`, de kleuren in `src/ui/theme.rs`): donker zijn **Nacht**, **Grafiet**, **Oceaan** en **Gloed**; licht zijn **Dag** en **Zand**. **Zoals Windows** kiest Nacht of Dag. Oude instellingen (`Dark`, `Light`) worden vanzelf Nacht en Dag.
- Gebruik altijd de kleurfuncties uit `theme.rs`, nooit een vaste kleur. Op de accentkleur hoort `ON_ACCENT`.
- De accentkleur is er alleen voor de ene hoofdknop, wat gekozen is en voortgang. Andere kleur hoort bij pads en lichten.
- Eén `primary_button` per scherm of venster. Afstanden gaan in stappen van 4; knoppen zijn 32 hoog.

## Taal
Nederlands en Engels (`src/i18n.rs`). Elke zichtbare tekst gaat door `t!("Opslaan", "Save")` of `tf!("{n} van {m}", "{n} of {m}")`; aantallen door `i18n::count`.
- Wat bewaard of vergeleken wordt, blijft altijd gelijk. Staat een bewaarde tekst ook op het scherm, dan vertaalt PadPlay hem pas bij het tonen, zoals `src/project/shown.rs` doet met het rapport van een omgezet project.
- De MCP-server en de opdrachtregel blijven Nederlands.

## Projecten
Code: `src/ui/projects.rs`; inlezen, omzetten en afspelen in `src/project`.
- **Overzicht**: tegels met zoeken en sorteren, rechts **Importeren** (meerdere tegelijk; slepen naar het venster kan ook). In het menu ernaast: een projectmap importeren, alles opnieuw omzetten, alles verwijderen en de hardwaretest.
- Tegel: klik = openen, hartje = favoriet, F2 = naam, slepen = naar een map, rechtsklik = de rest.
- **Open project**: de Launchpad staat centraal. Zelf drukken kan altijd meteen. Ernaast **Afspelen** en **Leren**, de pagina's en, bij projecten voor meerdere Launchpads, welke lichten je ziet.
- Ingeklapt: *Leren en lichten* (op tempo of wachten, stippen, kleuren), *Over dit project* (herkomst en wat er werkt) en *Technische details* (devices, opmerkingen, metingen).
- De toon is rustig: een project is speelbaar, en wat anders gaat dan in het origineel staat bij *Over dit project*.

## Podium
Alleen de Launchpad, op zwart. Kies een eigen cover, een liedje of een project.
- Alles is uit tot je drukt, ook op de echte Launchpad: geen knopkleuren, aanwijzingen of indeling. Alleen de lichten van de cover of het project branden.
- Elke pad speelt altijd zijn eigen stukje; er zijn geen fouten en geen score. Aan het eind begint het liedje weer vooraan.
- Op de randknoppen werken alleen pagina's, opnieuw, pauze en stop.
- **Helderheid** (zonnetje in de balk): 5–150 %, op het scherm en de Launchpad, los van de rest van de app. Shift+pijl omhoog/omlaag = 5 % feller/zwakker. Boven 100 % worden alleen zwakke kleuren feller.
- De balk bovenaan verschijnt als de muis daar is. Esc = terug, F11 = volledig scherm, spatie of R = opnieuw.

- **Opnemen** in de balk: neemt je spel op (beeld en geluid, hooguit 15 minuten). Nog eens = klaar, dan komt het venster "Als video bewaren". Weggeklikt? Dan staat er "Ongedaan maken".
- **Live effecten** (schuifjes in de balk, `Config::stage_fx`): de rechterrij is dan echo, galm, opbouw, dof, stotter, hakken, achteruit en platenstop. Vasthouden = aan.

## Samples
- Elk liedje heeft zijn eigen bord: een liedje aanklikken opent zijn bord, of maakt het. Eigen borden blijven daarnaast bestaan.
- Links: borden en liedjes. Code: `src/ui/samples.rs` (geluid, lampjes, bediening) en `src/ui/samples_view.rs` (scherm); het verdelen over de pads staat in `src/samples/lay.rs`, het ritme lezen in `src/samples/rhythm.rs`.
- Golf: links slepen kiest een stuk, rechts (of met de middelste knop) slepen schuift het liedje; in het overzicht net zo.
- Een klap aanklikken, of een stukje korter dan een maat slepen, pakt precies die klank (`Pick`): zeggen wat het is, kiezen wat erin zit (eigen spoor, alle drums, alles), de randen verslepen en op een pad zetten.
- Een liedje van de vorige AI krijgt **Opnieuw splitsen**. Pads die PadPlay zelf maakte krijgen dan de losse klanken (`samples::lay::renew`); wat je zelf koos of knipte blijft.
- Boven: afspelen, soorten (Alles, Drums, Bas, Melodie, Zang) en Meekijken/Meespelen. Daaronder het hele liedje; een deel aanklikken of slepen kiest een stuk.
- Losse kicks, snares en hi-hats klinken allemaal goed hoorbaar, ook als ze in het liedje zacht zijn (`samples::lift`); Volume op de pad komt daar bovenop. Beats en hun delen blijven zoals in het liedje.
- Midden: de Launchpad met per rij één soort, en rechts op dezelfde hoogte waar die soort in het liedje zit. Een naam aanklikken = alleen die soort.
- Onder: het gekozen stuk (aantal maten, wat de beat doet, losse klanken of op volgorde, waar op de Launchpad), of de gekozen pad.
- Bovenrij van de Launchpad: Drums, Bas, Melodie, Zang, dan 7 = Meespelen en 8 = afspelen. Rechterrij: live effecten.
- **Uit elkaar halen** (bij een beat-pad): kick, snare, hi-hat en percussie van diezelfde maat elk op een eigen pad, als groep met een lijn eromheen en als het kan met een lege kolom ertussen (`src/samples/apart.rs`). Een drum die niet meeklinkt krijgt geen pad. Beat en delen zijn hetzelfde stuk: ze wisselen elkaar af en vallen in op dezelfde plek. **Bij elkaar halen** ruimt de delen weer op.
- **Beat maken** (`src/ui/beat_maker.rs`, de beat zelf in `src/samples/beat.rs`): vakjes per drum, al ingevuld met de klappen uit het liedje. Het wordt een nieuwe pad "Mijn beat 1"; de beat van het liedje verandert niet. Zonder wijziging blijft er niets achter. Op de Launchpad heeft elke drum twee rijen (boven tel 1 en 2, onder tel 3 en 4); boven 3/4 = maat, 7 = klaar, 8 = afspelen, rechtsonder = stop.
- Herhalende pads: de eerste begint meteen, een volgende op de maat, en alles blijft daarna op het sample gelijk (`PlayOpts::lock`).

## Looper (staat uit, `Config::looper_tab`)
- **Loopen**: kolommen zijn sporen, vakjes zijn loops. **Tijdlijn**: sporen onder elkaar met blokken.
- Links: sessies, geluid (opnames en borden) en liedjes, te slepen naar de tijdlijn.
- Launchpad: de bovenrij kiest Loops, Spelen of Effecten.
- **Twee liedjes mixen** (bij Liedjes, of op een lege tijdlijn): `src/ui/blend.rs`.

## Lichtshow (Studio › Licht)
Eén knop, met sfeer (Rustig, Levendig, Feest), kleuren en "Randknoppen doen mee". Elke keuze rekent vanaf het begin; alles samen is één stap terug.

## Video en back-up
- Cover → rechtsklik → **Als video bewaren**. Venster sluiten mag: in de bovenbalk staat dan "Video 43%".
- Instellingen › **Back-up**: maken met één klik, terugzetten, terugdraaien.
- Instellingen › **Onderdelen**: optionele downloads.

## Bewaren
Alles bewaart zichzelf, behalve een opname: daar kies je zelf voor Bewaren of Opnieuw. De eerste aanpassing aan een automatische indeling wordt vanzelf "Cover 1"; elke aanpassing daarna gaat daarin. Ctrl+Shift+S = verder in een kopie. Wordt een muziekbestand verplaatst of opnieuw getagd, dan gaan de covers, het hartje en de plek in afspeellijsten mee (`src/song/moved.rs`).

## Begrippen
- **Cover**: jouw indeling van een liedje (welk stukje op welke pad, kleuren, lichten).
  - **PadPlay-cover** is de automatische indeling.
  - Eigen covers heten "Cover 1", "Cover 2", … en kun je een andere naam geven.
  - Oude namen ("Versie 3", "Profiel 2") worden als "Cover 3" / "Cover 2" getoond; de data blijft gelijk.
- **Stukje**: een deel van het liedje dat bij een druk speelt.
- **Akkoord**: een stukje met meer pads (samen ingedrukt bij het opnemen). Jij beslist welke pads samen horen: bij *Opname nakijken* staat bij drukken die vlak na de vorige komen (binnen 0,13 s) een melding; met **Samen met vorige** (S) of **Allemaal samen maken** worden ze één moment, met **Los maken** (L) weer een eigen druk. In de lijst staat 'samen met vorige', in de tijdlijn het aantal pads (2×). Bij het opnemen zelf telt hoe dicht je ze echt na elkaar drukte (0,08 s).
- **Klinkt** (Indeling, bij een stukje met meer pads): *Meteen* = het geluid komt bij de eerste pad, de andere pads geven alleen hun licht (er valt nooit iets stil); *Als alle pads gedrukt zijn* = pas als je ze allemaal binnen 0,3 s gedrukt hebt. Geldt voor de hele cover; standaard Meteen.
- **Laag**: één lichteffect van een pad; een pad kan meerdere lagen hebben.

## Opslag (Instellingen › Opslag)
- Gesplitste liedjes en projecten met naam en grootte (`src/ui/storage.rs`), met per regel een weghaalknop. Worden losse sporen nog gebruikt door een cover, een samplebord of de Looper, dan staat dat eronder en komt er eerst een vraag.
- De lijst wordt op de achtergrond gemaakt bij het openen en na elke verandering.

## Drums zelf spelen (Studio › Drums)
- Dit tabblad is er om te kiezen: welke drums je speelt en op welke pads. Opnemen doe je bij **Opnemen**.
- Zonder drums: is het liedje al gesplitst, dan staan de Launchpad en **Klanken uit het liedje** er meteen. Anders een kaart met **Klanken zelf kiezen** en **Klaarzetten** (Kick, Snare, Hi-hat), en eronder de hele drumkit in een vaste zone. `src/ui/drums.rs`; de klok en de rondes staan los in `src/game/drumrun.rs`.
- **Klanken** (`samples::lay::Heard::voices`): dezelfde klanken met dezelfde namen als bij Samples. Klik en wijs een pad aan (op het scherm of de Launchpad), of sleep hem erheen. Op een pad met dezelfde soort drum verandert alleen de klank; op een andere soort komt hij in de plaats.
- **Welke slag bij welke pad** (`Kit::arrange`): elke klap van het liedje hoort bij de pad van die soort die er het meest op lijkt (`KitPad::tone`). Eén kick speelt alle kicks; twee keer dezelfde klank gaat om en om.
- **Tijdlijn**: per drum een balk van–tot (`KitPad::span`, op hele maten, dubbelklik = hele liedje) en de rijen met slagen. Buiten de balk speelt het liedje die drum zelf; slagen die daar staan wachten in `Kit::parked`.
- Speel je een opname in één keer door en drum je meer dan twee maten niet aan het begin of het eind, dan wordt de balk vanzelf zo kort (`Kit::fit_spans`). Alle pads van één soort gaan dan samen.
- **Nieuwe drumset**: vanaf dat punt in het liedje andere drums, ook op dezelfde pads (`Kit::sets`, `KitPad::set`). Begint waar je klikte, of na je laatste drums. De strook onder de golfvorm toont de sets: klik = die set, sleep de grens = eerder of later wisselen. Welke set onder je vingers ligt (`Kit::shown`) volgt de plek in het liedje, ook op het Podium en bij Opnemen; is een set uitgespeeld, dan ligt de volgende al klaar.
- **Elke klap is een eigen stukje geluid** (`src/analysis/pieces.rs`): van net voor de tik tot de volgende klap van die soort. Alleen de klappen die jij speelt gaan uit het liedje (`Kit::gone`), en je pad speelt precies dat stukje terug (`LoadedSong::real_hit`). Alles op tijd gespeeld = het origineel. Is er geen klap in de buurt, dan klinkt de eigen klank van de pad; speelt het liedje hem al, dan blijft de pad stil. Een ingebouwd of eigen geluid blijft altijd dat geluid.
- Slagen die PadPlay speelt lopen tot op het sample gelijk met het liedje (`PlayOpts::sync`).
- Bij **Licht** staan de drums tussen de andere pads, met naam, klank en eigen licht. Ze zijn dan tijdelijk een groep (`SongMap::lend_drums` tot `take_back_drums`), zodat alles er ook op werkt. Meer drumsets: kies onder de Launchpad welke je ziet.
- Met drums: kop, golfvorm (slepen = deel kiezen op hele maten, dubbelklik = hele liedje), Launchpad (slepen = drum verleggen) en per drum een rij met slagen (klik = erbij of weg). Vol = zelf gespeeld, zacht = gevonden in het liedje.
- **Deel van het liedje** (`SongMap::part`): keuze rechtsboven in de Studio, geldt ook op het Podium en in een video.
- Het liedje zonder jouw klappen wordt op de achtergrond gemaakt (`App::rest_tick`).

## Opnemen (Studio › Opnemen)
- De enige plek om op te nemen: pads en drums samen in één opname. Daarna luister je hem terug, zet je hem als je wilt **Gelijk met het liedje**, en kies je **Bewaren** of **Opnieuw**.
- Tijdens het opnemen zijn er geen lichteffecten. Pads die je al gedrukt hebt zijn wit, op het scherm en op de Launchpad; haal je een druk weg, dan gaat hij weer uit.
- **Start bij eerste pad**: het liedje wacht, de pads van de eerste hand op dat moment knipperen, en je eerste druk start het. Klik op de golfvorm = ergens anders beginnen (`Recording::wait_at`).
- Drumpads die je erbij speelt, staan na het stoppen in de cover. Hun namen staan op het scherm; bij de andere hand lichten ze ook zacht op.
- Knop **Andere hand opnemen**: bij een bestaande cover, en bij het nakijken van een opname. Het liedje begint opnieuw; de pads van de eerste hand lichten op en de pagina's wisselen vanzelf mee.
- Wat dichter dan **Samen binnen** (0,05–0,30 s, standaard 0,15) bij een moment van de eerste hand komt, hoort daarbij en krijgt de tijd van de eerste hand. De rest wordt een eigen moment. Elk moment krijgt hooguit één druk van die hand: de dichtstbijzijnde. Er wordt met de echte tijden vergeleken, niet met de afgeronde.
- Nakijken: elke hand heeft een eigen rij in de tijdlijn, een groene streep = samen. Scrollen verschuift, Ctrl+scrollen zoomt. Zelf samengevoegd of losgemaakt blijft zo als je de schuif verzet.
- **Klinkt alleen samen** zet bij Toepassen `SongMap::chord_play` op Alle pads (hele cover).
- Bij een bestaande cover blijft al het andere gelijk, ook stukjes die nog op geen pad staan (`Take::from_cover`, `SongMap::apply_take`). Verandert de cover intussen, dan komt de hand op de nieuwe cover (`Take::onto`).
- Het concept wordt per cover bewaard.

## Lichttijdlijn (Studio › Licht)
Onder de Launchpad staan de lagen van de gekozen pad als balken op een secondeliniaal.
- Midden slepen: later of eerder beginnen.
- Rechterrand slepen: korter of langer.
- Linkerrand slepen: het begin verschuiven, terwijl het einde blijft staan.
- Hoekjes bovenaan slepen: in- en uitfaden.
- Shift: zonder afronden (anders wordt afgerond op 0,05 s).
- Rechtsklik:
  - Blijft tot de volgende druk
  - Blijft zolang je vasthoudt
  - Lengte automatisch
  - Direct beginnen
  - Geen faden

## Blijven (Studio › Licht, per laag)
- Eén keer · Seconden · Tot de volgende pad · **Zolang je vasthoudt**.
- Zolang je vasthoudt: het licht (ook een tekening) blijft zolang de pad ingedrukt is en dooft uit met de uitdoof-tijd als je loslaat. Minstens één keer de animatie (tot het stilstaanpunt), ook bij een korte tik of bij automatisch afspelen.
- "Stilstaan op het volle beeld" gaat er vanzelf bij aan: de animatie loopt tot dat punt en blijft dan op die kleur staan tot je loslaat. Zet hem uit als de animatie moet blijven doorlopen.
- In "na elkaar" kan alleen de laatste laag blijven.

## Licht tekenen (teken-editor)
Openen: "Tekenen" of het kaartje "Nieuwe tekening" bij Van mij, of "Bewerken" bij een tekening-laag.
- Kop: naam, of hij bewaard is, Ongedaan/Opnieuw, **Bewaren** en **Op pad B4 zetten** (de pad(s) die in de Studio gekozen waren; vervangt de gekozen laag). Zonder gekozen pad staat die knop uit met uitleg.
- Links **Mijn tekeningen**: klik = openen, rechtsklik = Kopie maken · Omhoog · Omlaag · Verwijderen. Verwijderen gaat naar **Onlangs verwijderd** (laatste 30, `Config::drawings_trash`) met Terugzetten.
- Openen, Nieuw of Sluiten met niet bewaarde veranderingen vraagt eerst: Bewaren · Niet bewaren · Annuleren.
- Midden: gereedschap (Penseel B, Gum E, Vullen F, Kleur pakken I, Startpunt A), het canvas (met de bovenrij, rechterkolom en het logo), Afspelen, ← Beeldje n van m →, **Leeg beeldje** (Shift+N, zonder kopie) en **Kopie** (N).
- Rechts drie tabbladen: Kleur · Beeldje (duur, kopiëren/plakken, bewerken, snel maken) · Tekening.
- Onder: de beeldjes op een rij; voorbeeldjes tonen ook de randknoppen als de tekening die gebruikt.

### Waar begint het licht? (tabblad Tekening, en in de Studio bij een tekening-laag)
- **Vanaf de pad die je indrukt** (standaard voor nieuwe tekeningen): het startpunt (witte cirkel) komt op de ingedrukte pad, net als bij de presets. Wat buiten de Launchpad valt, zie je niet.
- Het startpunt is vanzelf de eerste pad of randknop die je tekent; met Startpunt kiezen (A) of Automatisch (midden van het eerste beeldje) zet je het zelf. Het mag ook een randknop of het logo zijn.
- **Omdraaien als er geen ruimte is** staat standaard uit; aan = spiegelen naar de kant waar ruimte is.
- **Altijd op dezelfde plek**: voor een vast plaatje.
- De hele tekening schuift als één geheel mee, ook de randknoppen en het logo: een lijn die op een bovenknop begint, begint op de ingedrukte pad. Wat op de plek van een randknop terechtkomt, brandt op die randknop.
- Op een vaste plek blijft alles waar het getekend is, ook de rand.
- Het kaartje "Probeer het" laat zien waar de tekening komt bij een druk op een andere pad.
- De keuze geldt voor de tekening op alle pads (`Drawing::follow_pad`); in de Studio past hij ook de kopie in de cover aan.

## Licht per druk (Studio › Licht)
Speelt een pad meer stukjes, dan staat onder de padnaam de rij "Elke druk · 1 · 2 · 3 …".
- Elke druk: het gewone licht van de pad.
- Een nummer: alles in Studio Licht verandert alleen die druk. Een streepje in kleur = eigen licht.
- Nog eens op de pad drukken gaat naar de volgende druk.
- "Zelfde als de pad" haalt het eigen licht weg. De padkleur hoort bij de pad, niet bij een druk.
- Vanuit Indeling: "Licht van dit stukje".
- In de cover: `Slice.own`; tijdens het bewerken wisselt `SongMap::focus_press` / `unfocus_press` het licht om.

## Bouwstenen (`src/ui/theme.rs`)
- Knoppen: `primary_button`, `button`, `icon_button`, `segmented`, `split_tabs`, `pill`, `dropdown`, `toggle`.
- Vlakken: `card`, `section`, `fold` (inklapbaar, onthoudt of hij open stond), `modal`, `hairline`.
- Tekst: `title` (hooguit één per scherm), `strong`, `dim`, `small_label`, `overline`.
- Lijsten: `browser_heading`, `browser_row`, `name_field_at`, `search_field`, `row`, `prop_row`.
- Leeg of bezig: `empty_state`, `empty_hint`, `progress_bar`.
- `typing`: sneltoetsen mogen niet afgaan tijdens het typen.

Instellingen › Weergave › **Grootte van de interface** (85–130 %) maakt alles kleiner voor een laptop of groter voor een groot scherm.
