# Masterplan "Universal Launchpad Studio": wat wel en niet gebouwd is

Stand 2026-12-05 (commit 22d74a5). Gebouwd = in de code en met tests gedekt. Deels = een deel
werkt, de rest staat in de kolom "Wat ontbreekt". Niet gebouwd = er is niets van in de code.
"Getest" zegt hoe het gecontroleerd is: unit-tests, gesimuleerd met de vijf eigen projecten
(`--compat-report`), of op de echte Mini MK3 (door de gebruiker).

## Oplopende aanwijzingen in Spelen en Projecten

- In Projecten → Leren → Op tempo wordt de volgende stap maximaal 1,2 seconde vooraf zichtbaar en steeds feller. In **Wacht op mij** blijft de stip helder tot de stap is gespeeld.
- **Aanloopkleur** en een optionele **Tweede kleur vlak vóór de druk** zijn gedeeld tussen Spelen en Projecten. De overgangsduur is instelbaar. De wijziging werkt op de schermstippen en RGB-uitvoer voor de Launchpad. De originele projectlichtclips gebruiken hun bestaande kleuren en timing.

## Lichtlagen tegelijk of na elkaar

- Studio → Licht biedt **Tegelijk** en **Na elkaar** per pad. Na elkaar volgt de volgorde van de lagenlijst en gebruikt de duur en wachttijd van elke laag. Alleen de laatste laag kan aan blijven tot de volgende druk. **Alleen deze laag** toont een afzonderlijk voorbeeld.
- De instelling wordt opgeslagen met de indeling en bij padfavorieten. Voorbeelden in Studio, Spelen en bij opnames gebruiken dezelfde planning in de lichtengine.

## Presets tussen lichtlagen slepen

- In Studio → Licht kan een presetkaart boven, tussen of onder de lagen van de geselecteerde pad(s) worden losgelaten. De lijn toont de invoegplek. Een combinatie wordt in haar bestaande volgorde tussengevoegd. De bestaande lagen blijven staan. Bij te weinig ruimte voor de gehele preset blijft de selectie ongewijzigd.

## Opnames hervatten en golfvorm

- **Studio → Opnemen** toont de golfvorm van het hele liedje, tijdverdeling, afspeelkop en opgenomen drukken. Klik of sleep op de golfvorm om de starttijd of het luisterpunt te kiezen.
- Opnameconcepten worden automatisch per liedje bewaard in `recordings/<song-key>.json` en bij het opnieuw openen van Opnemen teruggezet. **Verder opnemen** begint op het vorige stoppunt. **Vanaf afspeelkop** neemt vanaf een gekozen tijd op. Eerdere drukken en de opname na het opnieuw ingespeelde bereik blijven behouden.
- Toegepaste opnames bewaren hun stoppunt in de actieve indeling. Bij een oudere gedeeltelijke indeling met een niet-toegewezen staart kan PadPlay hervatten na het laatste toegewezen stukje. Toepassen blijft een expliciete handeling. De projectomzetversie blijft 36.

## Tekeningskleuren aanpassen per padlaag

- Een tekeningpreset in Studio → Licht heeft onder **Kleuren van de tekening** twee optionele laagkleuren, voor het speelveld en voor de randknoppen met het logo. Ze kleuren alleen de brandende cellen en behouden hun relatieve helderheid. Uitgeschakeld gebruikt de laag de getekende kleuren.
- De kleuren worden opgeslagen bij de laag en bij lichtfavorieten. De teken-editor en de bronbestanden van de tekeningen hebben hun oorspronkelijke werking. De omzetversie blijft 36.

## Eigen Launchpad-uitvoer voor Studio

- Studio levert het volledige Launchpad-beeld, inclusief een donkere bovenrij en logo als Studio daar geen licht instelt. Zonder Studio-beeld is de Launchpad donker. De licht- en tekenontwerper leveren hun eigen preview, inclusief randlicht van tekeningen.
- Bij binnenkomst in Studio stopt lopende titeltekst en pauzeert een lopend spel. Een achtergrondtaak kan in Studio geen spel of titeltekst starten. De instellingentest toont zijn patroon alleen in Instellingen.

## Zoeken naar lichtlagen per pad

- In Studio → Licht opent **+** bij de padlagen een zoekkiezer om licht toe te voegen. **Zoeken** bij een bestaande laag vervangt die laag. Overige lagen blijven behouden. Combinaties gebruiken maximaal de vrije plekken binnen de limiet van vier lagen.
- Dezelfde kiezer zoekt in basisvormen, ingebouwde en eigen presets, favorieten, eigen tekeningen en lichtclips uit geïmporteerde projecten. Projectclips worden bij het openen in de achtergrond gelezen. Favorieten behouden hun exacte instellingen en een standaardpreset gebruikt waar van toepassing de kleur van de pad.
- De kiezer staat in `src/ui/fx_search.rs`. `src/ui/editor.rs` past keuzes toe en bewaart de indeling en gebruikte tekeningen. De omzetversie blijft 36.
- Op 7 december 2026 is de standaardrelease gebouwd. De tests controleren zoekwoorden, effecten uit projecten, tekeningen, exacte instellingen van favorieten en behoud van overige lagen. 331 tests geslaagd, 7 genegeerd.

## Vijf onderdelen tegelijk (omzetversie 46, 2026-12-09)

Gebouwd door vijf agents in eigen worktrees, daarna samengevoegd en samen getest. Volledige
verslagen per onderdeel in `docs/rondes/agent1..5-*.md`.

- **Arrangement-audio (agent 1).** Gewarpte clips worden bij het laden vooraf gerenderd op het
  tempo en de tempokaart: Beats/Tones/Texture/Complex/Complex Pro met eigen WSOLA (toonhoogte
  blijft), Re-Pitch en clips zonder Warp met wisselende snelheid. Warpmarkers per stuk, cliplussen
  (overgang 2 ms), Fade In/Out lineair, crossfades tussen aangrenzende clips, declick 4 ms.
  Tempo Changer in de keten van een pad zet bij vrij spelen het tempo (Squid Game: pad 36 → 150
  BPM, pad 51 → 172 BPM in 12 s). Benaderd: geen Ableton-algoritmen, fadekromming niet,
  lopende klanken schuiven niet mee met een tempowissel.
- **Audio-effecten (agent 2).** Sends naar returns als parallelle stroom vooraf in de klank
  (send-niveau, pre/post, volume, panorama en aan/uit van de return); Delay en Simple Delay op
  spoor, padketen, groep en return, met staart; effecten van een groep in de klanken van alle
  sporen erin; volumeverloop van audiosporen met tijdlijnclips; Saturator benaderd. Overige
  effecten met eigen reden "Niet ondersteund". Beperking: loslaten van een pad breekt ook de
  return-staart af. Het corpus heeft geen hoorbare sends: alleen synthetische tests.
- **Kaskobi-lichtdevices (agent 3).** Resonator v3.0.1: Square, AutoStep, LPEdges, TriggerMode 1,
  ColourMode 0 en de uit-golf bij Hold (nieuw clipveld `takes_over`). Resonator v3.0 draait nu op
  dezelfde motor met de eigen paletten per project (het oude xenogenesis-profiel gaf Carol, Fork
  Funeral en Squid Game de verkeerde zeven kleuren); vergeleken met de xenogenesis-opname: kleuren,
  starttijden en herstart kloppen, 21,5 ms naloop voor v3.0 toegevoegd. Velocity met Random vóór
  een Iris telt als "Niet nodig". Geweigerd met reden: Launchpad Position ≠ 13, Device ≠ 0.
- **Project Control en MIDI (agent 5).** Play Mode Start/Stop/Toggle (`start_transport`,
  `toggle_transport`); triggermenu's eenduidig gelezen; Velocity Drive/Compand alleen waar de
  kromme vastligt, Random als middenwaarde (benaderd); Chord-factoren en Scale Fold. Save
  Yourself pagina 7: 53 Resonator-golven starten op de tijd van hun arp-noot. De lichtnoot 125
  (door toetszone-transpositie) wordt eerlijk weggelaten met een melding. Diagnose: per device
  welke knoppen geraakt worden, niet afgespeelde automatisering per lijn, ongebruikte MIDI-sporen.
- **Interface (agent 4).** Verschuifbare en inklapbare panelen (Spelen, projectspeler,
  Instellingen) met onthouden stand; zoeken en favorieten bij Projecten; audiobuffer instelbaar
  met nette terugval; verwerkingstijd binnen PadPlay in Instellingen → Geluid.
- **Samenvoegen.** Conflicten in `ableton.rs`, `runtime.rs`, `model.rs` opgelost (beide velden
  `fx` en `render`; cachesleutel met beide). Eén echte tegenstrijdigheid: agent 3 las Gate uit
  `Operation`, maar dat is noot-aan/loslaten; Gate is `Mode`. Gecorrigeerd met test.
- **Compat-rapport `target/v46`** (basislijn v45): alle 18 Speelbaar. Verschillen: Carol
  83.122 → 84.187 en xenogenesis 33.911 → 34.687 (eigen paletten); Fork Funeral 73.150 → 72.978
  (gemeld als regressie, verklaard: 3 kleuren i.p.v. 7, randknoppen pulseren nu ook, knoppen
  254 → 279); Squid Game 51.844 → 52.208 (+520 Tempo Changer, −156 palet); Save Yourself lichtclips
  315 → 360, gebeurtenissen 74.010 → 75.554, noot zonder knop 1 → 0. Extra waarschuwingen over
  ongebruikte sporen in Disciple, Bella Ciao, Squid Game, Somebody, Save Yourself en Vize.
- 415 tests geslaagd, 7 genegeerd. Niets hiervan is in Ableton nagemeten of op hardware gehoord,
  behalve de Resonator v3.0-vormen tegen de xenogenesis-opname.
- Open: Grid Filter wisselen tijdens het spelen (agent 6 loopt), Use Current Scale, Ping Pong /
  Filter Delay uit Live 9, effectautomatisering, Resonator Launchpad Position ≠ 13.

## Lichtbestanden volgen het tempo van het arrangement (omzetversie 45)

- Tot nu toe liepen lichtclips altijd op het begintempo, ook in Automatisch en Leren met een
  tempolijn. Klanken, paginawissels en stippen volgden die lijn al wel.
- **Nu volgt een clip de tempokaart** als hij in tellen is geschreven en er een tijdlijn met
  tempowissels loopt. Dat geldt voor:
  - originele lichtbestanden (`follows_tempo`): Lightweight, MIDI Launcher, MIDIext en Kaskobi;
  - noten uit Note Length en Arpeggiator.
  - De clip volgt de kaart vanaf de tel van de druk.
- **Vaste tijden blijven op het projecttempo,** zoals in Ableton: Resonator, Iris, Apollo en
  andere clips in milliseconden.
- Bij vrij spelen verandert er niets.
- Speler: de cursor rekent in tellen met een klok (vast tempo of tempokaart). De herhaling en de
  uit-golf van v44 gebruiken dezelfde klok.
- Compat-rapport `target/v45` (basislijn v44): geen regressies.
  - Alleen Senorita verandert. Die heeft een tempolijn op de master; lichtgebeurtenissen gingen van
    87.339 naar 89.529, met 0 lampjes na Stop.
  - Squid Game en Save Yourself veranderen niet. Hun Tempo Changer werkt per druk; hun lichtclips
    vallen niet onder deze regel of lopen niet over een wissel.
- Test: `light_files_follow_the_tempo_of_the_timeline`. 371 tests geslaagd.
- Niet in Ableton nagemeten of de Max-spelers van lichtbestanden het tempo van Live volgen.
  Aangenomen, omdat ze in tellen lezen.

## Randlicht uit bij Spelen (2026-12-09)

- **Nieuwe instelling** "Randlicht op de Launchpad" (Instellingen → Spelen), standaard uit.
- **Uit:** bovenrij, rechterkolom en logo blijven donker op de Launchpad. Dat geldt voor
  knopkleuren, VU-meter, logopuls en randlicht uit de Studio en van pads.
- De knoppen werken gewoon, en het scherm toont ze nog wel.
- Test: `jam_looper_via_right_column` controleert beide standen.
- Niet op hardware gecontroleerd.

## Resonator v3.0.1: uit-golf en lus voor de hele golf (omzetversie 44)

De patch is statisch gelezen; er is niets uitgevoerd.

- **Een noot-uit maakt een eigen golf.**
  - Na `zl.rev` scheidt `routepass 0` de noten met aanslag 0 af. Die gaan door dezelfde
    generatoren als de aan-golf, met de richting uit `NoteOffStyle` (de gates op `+ 1` daarvan).
  - In `p Colour` vallen berichten met aanslag 0 weg (`routepass 0`, uitgang 0 onverbonden). De
    uit-golf kleurt dus zelf niets.
- **`ActiveButtons`.** `p PressBehaviour` schrijft per lampje 1 (aan-golf) of 0 (uit-golf) in de
  tabel.
- **De lus.**
  - Aan het eind van een kleurronde kijkt `p Colour` met `NoteOnLoop` naar de stand van **dat
    lampje**: bij 1 begint de ronde opnieuw, anders gaat het uit.
  - Dat geldt voor de hele golf. PadPlay herhaalde tot nu toe alleen de pad zelf.
- **Zonder lus** verandert de uit-golf niets. De eenmalige exemplaren waren al goed; wel gaat een
  lampje nu uit als zijn ronde eindigt vóór een volgende start (eerder bleef de laatste kleur staan).

**Nagebootst.**

- **Time** (`InputMode` Time, lus aan).
  - De noot-uit komt na de makenote-tijd. Elk lampje herhaalt zijn ronde tot de uit-golf het heeft
    bereikt en gaat dan uit aan het eind van die ronde.
  - Dit wordt vooraf in de clip uitgerekend, met hooguit 256 rondes per start.
- **Hold** (lus aan). Eén clip:
  - De clip bouwt de golf op tot de laatste start van alle lampjes en herhaalt daarna per periode
    van één ronde (`loop_from` en `repeat_ticks`).
  - Bij loslaten dooft de speler elk lampje aan het eind van de ronde waarin de uit-golf het
    bereikt (`release_wave`: fase en vertraging per lampje).
  - Naar binnen met Hold is nu ook toegestaan.
- **Speler en model.**
  - `LightClip.loop_from` en `LightClip.release_wave` zijn nieuw. Oude projectbestanden blijven
    geldig: beide velden zijn standaard leeg.
  - De validatie controleert het herhaalpunt.

**Resultaat** (`target/v44`, basislijn v43):

- Bilewater:
  - 38 eenmalig, 4 "herhalend, tijd" (eerder als eenmalig geteld) en 3 herhalend.
  - Speelbaar, 307 Resonator-pads, 0 lampjes na Stop.
  - Lichtgebeurtenissen gingen van 131.870 naar 132.945.
  - Lichtclips gingen van 389 naar 385. Het rapport meldt dat als regressie, maar het is bedoeld:
    een herhalende pad had eerst twee clips (golf en herhaling van de pad) en heeft er nu één.
- Alle 18 projecten blijven Speelbaar.

Tests: 370 geslaagd. Nieuw of herschreven:

- `note_on_loop_repeats_every_led_until_the_off_wave`
- `release_wave_lets_each_led_finish_its_round`

Niet bewezen:

- Er is geen opname uit Ableton.
- Aangenomen: de uit-golf gebruikt dezelfde spreidingstijd als de aan-golf.
- Een tweede start herstart de kleurteller van een lampje. Volgens `pipe` kan Max ook parallelle
  reeksen laten lopen.
- In Max kan een lampje dat de uit-golf eerder bereikt dan de aan-golf (gemengde richtingen) blijven
  herhalen. PadPlay laat het na één ronde uitgaan.

## Updates via GitHub Releases (2026-12-09)

- Bij elke start controleert PadPlay of er een nieuwere versie is in de publieke repo
  `ONCExDEV/padplay` (broncode en releases samen; eerder gepland als aparte repo
  `padplay-releases`). `scripts\release.ps1 -Publish` bouwt en zet een release met de exe.
- Bovenin staat dan de balk "Update beschikbaar" met "Bijwerken en herstarten": downloaden,
  controleren (grootte, MZ, SHA-256), bestanden omwisselen en opnieuw starten.
- De werking staat in `docs/UPDATES.md`, de release-stappen in `scripts/release.ps1`.
- Unittests: versies vergelijken, release-JSON lezen, het `.sha256`-bestand lezen en het omwisselen
  (met terugzetten bij een fout).
- Echt getest: de GitHub-API geeft nu 404, omdat de releases-repo nog niet bestaat; de app toont dan
  geen balk.
- Nog niet getest: de volledige download en herstart met een echte release, want die bestaat nog
  niet.

## Apollo zonder Connector en namen met plustekens (omzetversie 43)

- **Worry!** (nieuw in de projectmap) toonde "Geen originele lichteffecten".
  - De lichten zitten in `Worry.approj` (Apollo Studio).
  - De Set stuurt de padnoten via het MIDI-spoor "1-MIDI" naar de poort "Launchpad Open 2" van
    Apollo. Er staat geen Apollo Connector-device in.
- **Nu:** als er een `.approj` naast de Set staat, telt een MIDI-spoor zonder eigen lichtbron dat
  naar een externe MIDI-poort stuurt ook als Apollo-route. Het Apollo-project wordt dan op dezelfde
  manier samengevoegd als bij de Connector (Alone).
  - Devices op dat spoor (hier een Velocity die de aanslag op 1–3 zet) bewerken alleen wat naar
    Apollo gaat. Apollo's lichten worden per toets doorgerekend, dus ze tellen niet als los
    lichtdevice.
  - Zonder `.approj` verandert er niets.
- **Uitkomst Worry!:**
  - 200 knoppen krijgen licht (1105 lichtclips).
  - Apollo heeft 8 pagina's, de Set 4. Apollo-pagina's 5–8 zijn identieke kopieën van een vol
    raster en vallen weg (368 knoppen); de Set heeft daar geen pagina met klank.
  - Apollo's Switches op gewone pads (81 en 50) komen overeen met de twee Wormhole+Lite-devices in
    de Set. Die wisselen de pagina; de paginaknoppen 100–103 van de Set blijven leidend.
- **Namen met plustekens:** devicenamen worden herkend met `+` als spatie. "Page+Switcher" was
  "Onbekend" en is nu de Page Switcher.
- **Compat-rapport** (`target\v43`, tegen `target\v42`):
  - Alle 18 projecten zijn Speelbaar; niets staat op "Niet ondersteund".
  - Alleen Worry! is nieuw (24147 lichtgebeurtenissen); de overige 17 zijn ongewijzigd.
- **Controle:** 365 tests geslaagd (nieuw: `midi_track_to_an_external_port_takes_the_lights_from_the_approj`,
  herkenning met plustekens); fmt en clippy zijn schoon. Niet tegen Apollo of Ableton gemeten en
  niet op de Launchpad gecontroleerd.

## Iris na een rack met Resonator (omzetversie 42)

- **Virtual Riot, pagina 7, toets 36.** De keten is: Note Length → Arpeggiator → Note Length →
  rack met Resonator v1.0 → rack dat uit staat → Iris.
- De Resonator stuurt zijn golf als noten het rack uit, en de Iris kleurt die. Eerst kreeg de Iris
  "niet nagebootst".
- **Nu:** een Resonator v1.0 of v2.0 die als laatste in een rack-keten staat, gebruikt de Iris die
  direct na het rack staat. Racks die uit staan, tellen niet mee. Ook geneste racks die als
  laatste staan, geven de Iris door. De Iris wordt dan niet nog eens als los device omgezet.
- Andere ketens in hetzelfde rack zonder Resonator krijgen die Iris niet. Bij Virtual Riot speelt
  alleen de keten van de gedrukte toets.
- De Arpeggiator-timing vóór de Resonator wordt, zoals eerder, niet in de golf meegenomen.
- **Compat-rapport** (`target\v42`, tegen `target\v41`): alleen Virtual Riot verandert
  (lichtgebeurtenissen 73146 → 74010). Alle 17 projecten zijn Speelbaar; niets staat op
  "Niet ondersteund".
- **Controle:** 364 tests geslaagd (nieuw: `iris_after_a_rack_colors_the_resonator_wave_inside`);
  fmt en clippy zijn schoon. Niet in Ableton gemeten en niet op de Launchpad gecontroleerd.

## Lichtsets voor andere Launchpads en uitgeschakelde Utility (omzetversie 41)

- **Lichtsporen voor een andere Launchpad** (Somebody: Lights LL, LR, ML, MR naar Launchpad Pro 2
  en 3) worden nu omgezet als aparte **lichtsets** (`Project.light_sets`). Eerst kregen ze "Niet
  ondersteund".
  - Ze worden niet vanzelf gespeeld. In de speler (Projecten-tab) staat rechtsboven een keuzelijst
    **Lichten**: "Hoofdlichten" of een van de sets.
  - Bij een set maakt `Project::with_light_set` een afgeleid project:
    - de klanken, paginawissels en tijdlijnen blijven;
    - alle lichtacties van de gewone knoppen vervallen;
    - de lichten van de set komen erbij, met een eigen paginakeuze als het spoor die heeft.
  - Er wordt niets stil samengevoegd. De hoofdlichten blijven de standaard.
  - Een set bevat alleen licht. Een paginawissel uit zo'n spoor hoort bij die andere Launchpad en
    vervalt. `validate` weigert een set met iets anders dan licht.
  - Somebody: 7–8 knoppen per set. Die sporen lichten alleen "wormhole"-pads op; de keten voor het
    hele bereik staat uit.
  - LL en LR luisteren in Ableton naar de knoppen van de tweede Launchpad. Hier luisteren ze naar
    dezelfde knoppen van de eigen Launchpad; het rapport zegt dat.
  - Status Benaderd.
- **Uitgeschakelde Utility, Limiter of EQ Eight** krijgt "Niet nodig" (Disciple, El Profesor,
  Somebody). Eerst stond er "alleen het volume". Ook de oudere Utility-parameters (Panorama,
  StereoSeparation, Source) tellen nu mee bij "alleen volume".
- **Compat-rapport** (`target\v41`, tegen `target\v40`):
  - Alle 17 projecten blijven Speelbaar.
  - **"Niet ondersteund" in het hele corpus: 0** (was 4).
- **Controle:**
  - 363 tests geslaagd (nieuw: `a_light_set_replaces_only_the_lights`); fmt en clippy zijn schoon.
  - De keuzelijst in de speler is niet in de app bekeken, want PadPlay draaide al. Niet op de
    Launchpad gecontroleerd.

## Compressor, Note Length vóór Twist, uitgeschakelde ketens en "waar" in het rapport (omzetversie 40)

- **Compressor op de som** (Alone, spoor "Samples"): Ableton's Compressor in de Peak-stand wordt
  een stap in de projectbus (`BusStage.compressor`), vóór de Limiter en de fader van dat spoor.
  - Gelezen: drempel (lineair in de set, omgerekend naar dB), ratio, attack, release, knie,
    makeup, Dry/Wet.
  - Nagebootst als feed-forward piekcompressor met zachte knie en gekoppeld links/rechts.
  - Automatische makeup is niet gedocumenteerd. Aangenomen: 0 dBFS blijft 0 dBFS (bij Alone
    +0,375 dB).
  - Een sidechain zonder bron ("AudioIn/None") telt als uit. Niet nagebootst: de RMS- en
    Expand-stand, een sidechain met echte bron en automatisering.
  - Status Benaderd, omdat dit niet in Ableton is gemeten.
- **Note Length vóór Twist** in een klankketen (Disciple): de paginawissel van Twist schuift op
  naar het begin van de noot na de Note Length-devices, bijvoorbeeld 100 ms na de druk. Status
  "Note Length (paginawissel)": Benaderd.
- **Uitgeschakelde ketens:** devices in een rack-keten waarvan de luidspreker uit staat, krijgen
  "Niet nodig". Ze doen in Ableton niets. Dit geldt voor Random, Twist, Multi Light en
  notendevices; bij Virtual Riot zijn dat de toonhoogte-devices op toetsen 60–62.
- **Automatiseringslijnen** die niet afgespeeld hoeven te worden, tellen nu als gevolgd:
  - Een macro die kiest tussen ketens met alleen Tempo Changers (Virtual Riot, "Tempo Adjust").
    Het tempo zelf volgt al uit de tempolijn van de master.
  - Een menu van Project Control zonder PadPlay-functie (xenogenesis, `umenu[10]` = kleurtabel
    voor Video Palette).
- **"Waar" in het rapport:** bij elk device met "Niet ondersteund" of "Onbekend" staat de plek,
  bijvoorbeeld spoor › rack › keten (toets) [kiezer]. Maximaal 12 plekken per device; ook in de
  diagnose.
- **Iris na een niet-gevolgde route:** het rapport noemt nu de pagina en de plek (Virtual Riot,
  pagina 7: een Iris na een rack waarin Resonators hun golf als noten uitsturen).
- **Compat-rapport** (`target\v40`, tegen `target\v39`):
  - Alle 17 projecten blijven Speelbaar.
  - "Niet ondersteund": van 7 naar 4. Wat overblijft, zijn de vier lichtsporen voor andere
    Launchpads in Somebody.
  - Gebieden "Deels": van 35 naar 33. Automatisering staat in alle projecten op "Werkt".
- **Controle:**
  - 362 tests geslaagd, 7 genegeerd. Nieuwe tests: compressorkromme, compressor in de busketen
    (ook weigeren bij RMS en echte sidechain), en de soorten automatisering.
  - fmt en clippy zijn schoon; de release is gebouwd in `target\rel2`.
  - Niet in Ableton gemeten en niet op de Launchpad gecontroleerd.

## Multi Effect in de MIDI-stand, Eyedrop en MIDI+LED+Setup (omzetversie 39)

- **Multi Effect, MIDI-stand** (`Multi Sample Mode` 0; ook zonder opgeslagen blob, want dat is de
  standaardwaarde in de patch). Statisch uit de patch gelezen:
  - alleen noot-aan telt;
  - de teller loopt 0 … `Multi Sample Cycle Length` − 1 en wordt bij de toonhoogte opgeteld;
  - aanslag 127, lengte 150 ms;
  - Multi Reset zet de teller terug.
- PadPlay bootst dit na in twee gevallen:
  - **Lichtketen:** vóór een MIDI Effect Rack dat als laatste in de keten staat. Elke druk kiest de
    volgende toetszone. Dit is het geval in Squid Game.
  - **Klankketen:** dezelfde telling als Multi in de Note-stand.
- In het rapport heet het device "Multi Effect (MIDI)", status Benaderd. Aanslag 127 en de 150 ms
  worden niet apart nagebootst.
- **Eyedrop v1.0.5** krijgt "Niet nodig". Volgens de patch is het een hulpmiddel dat via de Live API
  kleuren in geselecteerde lichtclips omzet tijdens het maken.
- **MIDI+LED+Setup v5.0.2** krijgt "Benaderd". Het device doet drie dingen:
  - SysEx naar de Launchpad om de stand te kiezen;
  - kanaal- en CC-beheer;
  - kleurtabellen voor oudere modellen.
  PadPlay stuurt de Mini MK3 zelf aan en geeft het palet ongewijzigd door. Color Imitation Mode wordt
  niet nagebootst. Het device heeft geen blob in Vize, dus welk apparaat er gekozen was, is onbekend.
- **Compat-rapport** (`target\v39`, tegen `target\v38`):
  - Squid Game en Vize gaan van "Gedeeltelijk ondersteund" naar **Speelbaar**; Squid heeft 1
    lichtclip meer.
  - Alle 17 projecten zijn nu Speelbaar. Bij de andere projecten verandert niets.
- **Controle:**
  - 359 tests geslaagd: de Multi Effect-test is uitgebreid met de MIDI-stand en de
    herkenningstest met beide devices.
  - Clippy is schoon; de release is gebouwd in `target\rel2`, omdat PadPlay nog draaide.
  - Niet in Ableton gemeten en niet op de Launchpad gecontroleerd.

## Lagen verslepen, meer lagen tegelijk kiezen en rechtsklikmenu

- **Verslepen:** in de lijst Lichteffect sleep je een laag naar een andere plek, bijvoorbeeld een
  randlicht boven een pijl. Gekozen lagen gaan samen mee. Bij meer pads tegelijk verschuift het
  op elke pad.
- **Meer lagen kiezen:** Ctrl+klik = laag erbij of eraf, Shift+klik = reeks. Wat je daarna in de
  inspector verandert, gaat naar alle gekozen lagen (alleen het veranderde veld). De titel toont
  "Laag 2 + 2 andere".
- **Rechtsklikmenu** op de gekozen lagen:
  - Dupliceren;
  - Verplaatsen (omhoog, omlaag, helemaal boven, helemaal onder);
  - Kleur (snelkleuren, recente en eigen kleur);
  - Snelheid, Helderheid;
  - Blijven (één keer, seconden, tot de volgende pad);
  - Vanaf (ingedrukte pad of altijd deze pad);
  - Neon aan/uit;
  - Verwijderen.
- **Controle:**
  - 359 tests, met nieuwe tests voor verplaatsen door slepen, samen verplaatsen en de
    menuacties op meerdere lagen.
  - Clippy is schoon en de release-build is gemaakt.
  - Niet visueel en niet op de Launchpad gecontroleerd.

## Effecten van andere pads kiezen en lagen ankeren aan een pad

- **Anker ("Vanaf"):** elke lichtlaag kan beginnen bij de ingedrukte pad (zoals altijd) of bij
  een vaste pad. Die pad kies je op een 8×8-raster. Het effect blijft precies hetzelfde, alleen
  het middelpunt ligt vast.
  - Te vinden in de Studio-inspector (vak "Vanaf") en in de licht-ontwerper (Timing).
  - In de lagenlijst staat erbij "· vanaf <pad>". Het werkt overal: Studio-voorbeeld, Spelen en
    de Launchpad.
  - Tekeningen die niet met de pad meeschuiven, blijven op hun eigen plek.
- **"Van andere pads" in het zoekmenu (+ en Zoeken):** elk effect dat al op een andere pad van het
  liedje staat, met drie keuzes:
  - alle lagen samen;
  - dezelfde lagen geankerd aan die pad ("vanaf die pad");
  - bij meer lagen ook elke laag apart.
- **Controle:**
  - 358 tests, met nieuwe tests voor het anker (zelfde kleur op de ankerpad als vrij op de
    ingedrukte pad, bewaren en laden) en voor "Van andere pads".
  - Clippy is schoon en de release-build is gemaakt.
  - Niet visueel en niet op de Launchpad gecontroleerd.

## Onbeperkt lagen, randlagen die werken en alle kleuren aanpasbaar

- **Geen grens meer aan lagen:** de grens van vier lagen per pad is weg (toevoegen, slepen,
  combinaties en ingebouwde combinatiepresets).
- **Randlaag-fouten opgelost:**
  - Een randkaartje loslaten in de lagenlijst deed niets. egui gooide de sleepdata weg omdat eerst
    naar het verkeerde soort werd gevraagd.
  - Het vaste randlicht van een liedje overschreef het licht van een randlaag. Nu gaat licht van
    een pad voor, in de Studio en tijdens het spelen.
  - Animatie en zwakste stand van een randlaag veranderen werkte niet: die velden werden niet
    naar de laag overgenomen.
  - Klik op een randkaartje met een gekozen pad (en geen randknop) zet het als laag op die pad.
  - Een randkaartje op een lege pad geeft een melding.
- **Kleuren bij tekeningen en projectlichten:** een tekeninglaag kiest uit:
  - Origineel;
  - Eigen kleur (speelveld en/of rand);
  - Kleurenpalet: alle paletten van gewone lagen (verloop, regenboog, kleurenlijst, …) met een
    richting. De getekende vormen en helderheid blijven.
- **Getekend randlicht** in het randpaneel kiest uit: Origineel, Eigen kleur, of een
  kleurenlijst rond de rand. Als laag op een pad gaat die keuze mee.
- **Controle:**
  - 356 tests, met nieuwe tests voor het slepen van randkaartjes in de lagenlijst, meer dan vier
    lagen, herkleuren van tekeningen en randlicht, en voorrang van padlicht op de rand.
  - Clippy is schoon en de release-build is gemaakt.
  - Niet visueel en niet op de Launchpad gecontroleerd.

## Randlicht als lichtlaag van een pad

- **Nieuwe laagvorm "Randlicht":** een pad kan in zijn **Lichteffect**-lijst een randlichtlaag
  hebben, naast de gewone lagen. Die laag laat alleen de bovenrij, de rechterkolom en het logo
  branden, en start bij een druk op die pad.
- **Toevoegen:**
  - via **+** of **Zoeken**: de groepen "Randlicht" (ingebouwde looks), "Randlicht · mijn
    presets" en "Randlicht uit projecten";
  - door een kaartje uit de presetlijst "Randlicht" op een pad of in de lagenlijst te slepen.
    Bestaande lagen blijven staan. Op een randknop slepen werkt zoals eerder.
- **Bewerken:**
  - De laag kiest een animatie (dezelfde 14 als bij het randlicht), een kleurenlijst en de
    zwakste stand.
  - De vakken **Blijven** (Eén keer / Seconden / Tot de volgende pad) en **Snelheid en
    helderheid** gelden ook voor deze laag.
  - Een randlicht uit een project is een getekende laag, met eigen kleur voor de randknoppen.
- **Controle:**
  - 355 tests, waaronder een nieuwe: de randlaag brandt alleen op de rand, gaat na de gekozen
    tijd uit en blijft bij "tot de volgende pad".
  - Clippy is schoon en de release-build is gemaakt.
  - Niet visueel en niet op de Launchpad gecontroleerd.

## Blijven voor alle lichten, startpads voor randlicht en randpresets slepen

- **Padeffecten:** een eigen blok **Blijven** in de Studio en in de licht-ontwerper, met drie
  keuzes:
  - Eén keer;
  - Seconden (snelkeuzes en een schuif tot 60 s);
  - Tot de volgende pad (met groep 1–8).
  Dit gebruikt de bestaande duur en "blijven tot de volgende"; bewaarde lichten blijven gelijk.
- **Randlicht "Wanneer en hoe lang":** Altijd, Seconden na een druk, of Tot de volgende pad.
  - Startpads kies je op een 8×8-raster; ze gelden op elke pagina. Zonder keuze start elke pad
    het randlicht.
  - Bij "Tot de volgende pad" gaat het uit bij een druk op een pad die geen startpad is.
  - Een getekende randanimatie begint na de druk bij het eerste beeldje.
  - Een preset kiezen houdt het startmoment van de knop, behalve als de preset een eigen
    startmoment heeft.
- **Eigen kleur** voor een getekende randanimatie, met de getekende helderheid.
- **Slepen:** een kaartje uit de presetlijst "Randlicht" kun je op één randknop slepen. Die knop
  wordt meteen gekozen, zodat je kleur, snelheid en blijven ernaast aanpast.
- **Controle:** 354 tests, clippy schoon, release-build gemaakt. Niet visueel en niet op de
  Launchpad gecontroleerd.

## Randlicht in de presets en kleuren bij tekenen (omzetversie blijft 38)

- **Presetvoorbeelden:** de kaartjes in Studio → Licht tonen de hele Launchpad: 8×8 met
  bovenrij, rechterkolom en logo. De rand brandt bij tekeningen met randlicht (zoals lichtclips
  uit projecten). Bij andere effecten brandt de rand alleen als "Effecten lopen door over de rand"
  aan staat.
- **Randlicht uit projecten:** van elke projectclip die de rand gebruikt, wordt alleen het
  randlicht een aparte randanimatie (dubbele weggelaten). In de huidige bibliotheek zijn dat 553
  uit 16 projecten.
- **Nieuwe randlook "Getekend":** een randanimatie speelt per knop zijn eigen plek uit de
  tekening, steeds herhaald, met snelheid, helderheid en verschuiving. Een klik zet hem op alle
  randknoppen die hij gebruikt. Gebruikte randtekeningen gaan met de cover mee.
- **Waar:**
  - presetlijst, filter **Randlicht**: alle randpresets als kaartjes, met bewaren, verwijderen en
    bewerken;
  - randpaneel (klik op een randknop): Mijn presets, Mijn tekeningen, de ingebouwde looks en
    "Uit projecten" met zoeken.
- **Zelf maken:** "Randanimatie tekenen" opent de teken-editor voor de rand. "Op de rand zetten"
  bewaart de tekening en zet hem op de rand. Een randanimatie uit een project wordt als kopie
  bewerkt. Ook een eigen randlook kan bij Mijn presets bewaard worden.
- **Kleuren bij tekenen:**
  - één kleur, **Verloop** (eigen kleurenlijst met snelle sets, zoals in de licht-ontwerper) of
    **Regenboog**;
  - zes richtingen: →, ↓, ↘, ↙, vanuit het midden en rondom;
  - penseel, vullen, "Alles kleur" en "Kleur vervangen" kleuren elke pad naar zijn plek;
  - nieuw: "Regenboog door de tijd", "Verloop door de tijd" en "Regenboog laten draaien" over
    alle beeldjes.
- **Controle:** 352 tests, clippy schoon. Niet visueel gecontroleerd en niet op de Launchpad
  getest.

## Alone: Multi, Apollo Connector en Apollo-pagina's (omzetversie 38)

- **Onderzoek:** Alone (Ableton 10.1, 97 BPM) speelt klanken in Ableton en haalt de lichten uit
  Apollo Studio via de Apollo Connector. In het Instrument Rack staan 21 Multi-devices
  (mat1jaczyyy) vóór geneste Drum Racks, 4 MidiPitchers en één Multi Reset. Alle devices zijn
  statisch gelezen; er is geen Max-patch uitgevoerd.
- **Gebouwd (Ableton):**
  - Multi in de Note-stand: elke druk speelt de volgende noot (0 … aantal − 1 erbij) in de keten
    erna, als wisselende varianten. De Macro-stand blijft Niet ondersteund.
  - Multi Reset op een vaste toets zet de tellers terug. PadPlay zet daarbij alle wisselende
    varianten terug, dus ook die van andere devices.
  - Een vaste MidiPitcher in de klankketen verschuift de noot naar de geneste Drum Rack.
  - Een MidiVelocity die alles op 127 zet, telt als Niet nodig: de Mini MK3 stuurt al 127.
  - Paginaknoppen van een Instrument Rack met ketens voor lege pagina's.
  - Apollo Connector: de enige .approj naast de Set (of die met dezelfde naam) wordt omgezet en
    zijn lichten worden na de klanken aan dezelfde pads gehangen. Tijden worden omgerekend naar
    het tempo van de Set.
- **Gebouwd (Apollo):**
  - Switch en Macro Filter op dezelfde macro worden PadPlay-pagina's (macro v = pagina v).
  - Clear wordt benaderd. Mode 1 = Multi is bevestigd; 0 = lichten en 2 = beide zijn aangenomen.
- **Resultaat Alone:**
  - Gedeeltelijk ondersteund → Speelbaar;
  - 0 → 31606 lichtgebeurtenissen;
  - 6 pagina's;
  - 235 knoppen.
  - 182 knoppen van de lege Apollo-pagina's 7 en 8 vallen weg; daar geeft Apollo alleen de druk terug.
- **Open:** Compressor2 (niet lineair), Multi in de Macro-stand, Apollo Choke en Move.
- **Regressie:**
  - corpus en JY zonder regressie tegen `target/v37-verified*`;
  - alleen het rapport van Vize verandert (MidiVelocity);
  - niet beluisterd, niet tegen Ableton of Apollo gemeten, niet op hardware getest.

## Tempowissels en Tempo Changer (omzetversie 37)

- **Onderzoek A3:** de Tempo Changer (Kaskobi, v1.0 en 2020) zet het tempo van Live. In het
  arrangement staat het resultaat in de mastertempo-automatisering. Squid Game wisselt tussen 150
  en 172 BPM, met een overgang. Save Yourself springt op tel 228 van 160 naar 155. Tot nu toe
  speelde PadPlay alles op één tempo: het tempo waar de afspeelkop bij het opslaan stond. Daardoor
  liep Save Yourself tot tel 228 op 155 in plaats van 160 (ongeveer 2,8 s achter bij tel 228), en
  Squid Game liep op 171,9 in plaats van 150.
- **Gebouwd:**
  - `tempo.rs` met een tempokaart per tijdlijn: sprongen, lineaire overgangen in tellen en de
    omrekening van tellen naar seconden en terug;
  - de import leest de tempo-envelope van de master (of de oudere ArrangerAutomation) en
    verschuift die met de oorsprong van de tijdlijn;
  - Automatisch en Leren plannen er alles op: noten, audioclips, paginawissels, groepswissels,
    stippen en het einde. Ook de huidige tel, ketenkiezer-automatisering, de transportstop,
    knipperen/pulseren tijdens een run en de tijdweergave in Projecten volgen de kaart.
- **Begintempo:** met tempowissels gebruikt PadPlay het tempo aan het begin van het arrangement
  als projecttempo (Squid 150, Save Yourself 160). Dat geldt voor vrij spelen, lichtclips en
  tijden in ms.
- **Rapport:** Tempo Changer staat nu als Benaderd. Een informatieregel noemt het aantal
  tempopunten, het bereik en het opgeslagen tempo.
- **Niet nagebootst:**
  - een druk op de Tempo Changer bij vrij spelen verandert het tempo niet;
  - lichtclips spelen op het begintempo, ook na een tempowissel in Automatisch;
  - Warp, tijdrekken, cliploops en fades.
- **Resultaat:**
  - Save Yourself: Gedeeltelijk ondersteund → Speelbaar.
  - Tempo Changer: Onbekend → Benaderd (Squid 3×, Save Yourself 5×).
  - Save Yourself −48 lichtgebeurtenissen (73194 → 73146). Vermoedelijke oorzaak, niet apart
    nagemeten: het meetvenster per druk is 4 tellen en is op 160 BPM korter in seconden, dus
    effecten met een vaste ms-stap passen er iets minder vaak in. Het tempo is de enige wijziging
    in dit project.
  - Verder geen verschillen in het corpus; JY zonder regressie.
  - Niet beluisterd en niet tegen Ableton gemeten.

## Galm, EQ en vaste filters op spoorniveau (omzetversie 36)

- **Onderzoek A1:** in de 16 corpusprojecten en in JY staat geen enkele hoorbare send. Alle
  sends staan op −60 dB of lager, dus echte send/return-routes zouden in deze sets niets
  hoorbaars veranderen. Ze blijven open tot er een set met hoorbare sends is.
- **Wel gebouwd:** lineaire effecten op het spoor zelf, vooraf in elke klank van dat spoor
  gerekend (`track_effects`):
  - audioclips op de tijdlijn krijgen de Reverb, EQ Eight en vaste Auto Filter van hun
    audiospoor, met volledige staart;
  - het padspoor geeft dezelfde effecten door aan elke pad (buitenste laag, na de padketen).
- **Waarom dit klopt:** galm en filters zijn lineair en tijdsinvariant. Per clip vooraf rekenen,
  met de hele staart, is gelijk aan het effect op het hele spoor; de volgorde onderling doet er
  niet toe. Geautomatiseerde galm en Freeze tellen niet mee.
- **Niet nagebootst:** niet-lineaire effecten vóór de galm (Compressor, Phaser op het JY-spoor
  "PHASER"). De galm komt dan na de ongewijzigde klank. Bij pads breekt loslaten of afknijpen
  de staart af (zoals al bij padgalm).
- **Rapport:** "Reverb (op het spoor)" als benaderd. De regels voor filters en galm worden nu pas
  na het lezen van de tijdlijn gemaakt. In de samenvatting van de audio-effecten staat hoeveel
  Reverbs in de klank berekend zijn.
- **Resultaat:**
  - JY: "Reverb niet ondersteund" ×2 → "Reverb (op het spoor)" benaderd ×2.
  - Samplegeheugen van JY van 134 naar 66 MB: met galm wordt alleen het clipfragment met staart
    geladen in plaats van het hele bestand.
  - Corpus ongewijzigd (geen spooreffecten).
  - Regressie: corpus en JY zonder regressie tegen `target/v35-verified*`.
  - Niet beluisterd en niet tegen Ableton gemeten.

## Losse notendevices na een lichtbestand en lichtsporen voor andere Launchpads (omzetversie 35)

- **Losse devices:** niet alleen een notenrack, maar ook een losse Note Length, Arpeggiator,
  Pitch, Scale of Chord direct na een lichtbestand bewerkt nu de noten van die lichtclips
  (`device_notes`, gedeeld met `rack_notes`). Een losse Velocity houdt de bestaande omkleuring.
  - Samuel Robinson: "MidiPitcher (transponeert)" niet nagebootst 9 → 0 (6 extra verschoven lichtclips).
  - Save Yourself: 4 → 3.
- **Somebody:** de 16 resterende Note Length-devices staan niet op een onbekende plek. Ze staan op
  de sporen "Lights MR" en "Lights ML", die hun lichten naar een tweede en derde Launchpad Pro
  sturen (uitgangen "Launchpad Pro 3" en "2- Launchpad Pro 2"). Het project is voor meerdere
  Launchpads gemaakt; PadPlay speelt er één.
  - Het rapport noemt zulke sporen nu per spoor ("Lichtspoor Lights MR", Niet ondersteund, met
    poort en het aantal devices), in plaats van hun devices los als "niet nagebootst" of zelfs
    "benaderd" te tellen. In de samenvatting van de lichten staat het als "4 lichtsporen voor
    andere Launchpads of MIDI-apparaten niet getoond".
  - Een spoor telt alleen als het een lichtbron heeft, niet in de gekozen lichtsporen zit, en
    naar een andere externe MIDI-poort stuurt dan het hoofdlichtspoor (`other_controller_tracks`).
  - De onbekende Flip-devices van Somebody stonden ook op die sporen; de totaalstatus wordt
    daardoor "Speelbaar" in plaats van "Gedeeltelijk ondersteund". De lichten voor de andere
    Launchpads worden bewust niet op de ene Launchpad samengevoegd (dat zou een niet-originele
    lichtshow zijn).
- **Regressie:** corpus en JY zonder regressie tegen `target/v34-verified*`; lichtgebeurtenissen
  alleen in Samuel Robinson gewijzigd (26616 → 27288). Niet in Ableton gemeten.

## Notenrack na een lichtbestand (omzetversie 34)

- **Patroon in het corpus:**
  - een lichtbestand (Lightweight of MIDI Launcher) speelt noten af;
  - een MIDI Effect Rack erachter bewerkt die noten met Velocity, Note Length en keyranges per keten;
  - de bewerkte noten gaan als licht naar de Launchpad.
- **Eerder:** dat rack werd overgeslagen. De gevormde noten werden teruggedraaid, zodat de devices als "niet nagebootst" in het rapport stonden.
- **Nu stuurt `rack_on_light_clips` de noten van die lichtclips door het rack:**
  - kleur = aanslag; een nieuwe kleur of uit = noot-uit (`notefx::clip_notes`);
  - per keten keyrange en aanslagbereik;
  - Velocity, Note Length, Arpeggiator, vaste toonhoogte-effecten en geneste racks (`rack_notes`);
  - de uitkomst wordt een nieuwe clip (`notefx::notes_clip`).
- **Racks met lichtbestanden in hun ketens** geven de lichtclips die ze maken door aan het volgende device (`tail_generated`).
- **Niet nagebootst** (de clip blijft dan zoals hij was):
  - RGB-, knipper- en pulslichten;
  - clips in een Depths-laag;
  - geautomatiseerde ketenkiezers;
  - devices die geen vaste notenbewerking zijn.
- **Resultaat in het rapport:** "MidiNoteLength niet nagebootst" daalt van 5 naar 2 projecten:

  | Project | Voor | Na |
  |---|---|---|
  | Samuel Robinson | 24 | 0 |
  | Bring Me Joy | 8 | 0 |
  | Everybody Hates Me | 8 | 0 |
  | Somebody | 56 | 16 |

- **Verandering in Fork Funeral:**
  - er zijn minder lichtgebeurtenissen (88.810 → 73.150);
  - oorzaak: een rack met één keten (MidiPitcher op 0, keyrange 36–99) na een lichtbestand. Dat rack laat in Ableton alleen de pad-noten door. Het randlicht uit dat lichtbestand brandde in v33 ten onrechte;
  - de regressievergelijking meldt dit als daling. Het is een bewuste correctie, niet gemeten in Ableton.
- **Controle:**
  - unittests `a_note_rack_after_a_light_file_reshapes_its_notes` en `light_clips_become_notes_and_back`, 324 tests in totaal;
  - JY zonder regressie.

## Project Control volledig per functie (omzetversie 33)

- `kaskobi::project_controls` leest alle acht functies en meldt ze afzonderlijk: nagebootst, niet nodig in PadPlay, of ontbrekend.
- **Nieuw nagebootst:**
  - "Reset To Page" (`live.text[33]`, pagina `live.dial[3]`, trigger `umenu[8]`) wordt `ProjectControl.reset_page`;
  - de gebeurtenistriggers bij afspeelstart, afspeelstop, beide en paginawissel (`ProjectControl.event`).
- **Runtime:**
  - `Rt::run_controls` voert knopacties uit vóór de gewone binding;
  - `Rt::control_event` reageert op `set_page`, `start` en `stop_transport`;
  - binnen een gebeurtenis start geen nieuwe gebeurtenis;
  - "afspelen stoppen" werkt bij een afspeelgebeurtenis niet.
- **Niet nodig, met reden in het rapport:**
  - automatisering weer aan: PadPlay volgt de automatisering altijd;
  - opnemen in Ableton;
  - tempo terugzetten: het tempo staat vast;
  - kleurtabel voor Video Palette.
- **Ontbreekt nog:**
  - afspelen starten of omschakelen vanaf een knop;
  - triggers bij spoorkeuze in Ableton.
- **Corpus:** in alle 9 sets staan "Reset To Page" en "Reset Tempo" uit. De gebruikte functies (lichten stoppen, tellers resetten, afspelen stoppen) waren al nagebootst. Het rapport zegt dat nu precies, in plaats van "overige functies ontbreken".
- **Controle:**
  - 322 unit-tests;
  - corpus- en JY-rapport (`target/v33pc-verified*`) zonder regressie tegenover v32;
  - de volgorde "pagina eerst, dan de binding" is een aanname, niet gemeten in Ableton.

## Kleuren, verlopen, presets bewerken en randlicht (2026-12-06, ongewijzigde omzetversie 32)

- **Eigen kleuren**: een rechtsklik haalt een zelf gekozen kleur uit de rij met recente kleuren. De kleurkiezer (`editor::custom_color_button`) laat je slepen in het kleurvlak en de tintbalk, toont oud en nieuw naast elkaar en past de kleur pas toe na **Toepassen**. Deze kiezer wordt nu overal gebruikt: padkleur, kleurenlijsten, sectiekleuren, opnamekleur en drumpads.
- **Verlopen**: de paletnamen zeggen nu wat ze doen, met een uitleg eronder. "Verloop (meer kleuren)" en de andere paletten met meer kleuren hebben een eigen kleurenlijst met toevoegen, verwijderen en harde of zachte overgangen. Vanuit een tweekleurig verloop leidt een knop naar meer kleuren.
- **Presetkleur op de pad**: in de presetlijst zet de knop "Effectkleur op de pad" de gekozen effectkleur ook op de pad, ook als die grijs was. De schuif "Voorbeeld" vertraagt of versnelt de voorbeelden (0,1–2×) zonder sprong.
- **Preset bewerken**: het rechtsklikmenu van een preset opent hem in de licht-ontwerper. "Uit elkaar halen in de teken-editor" zet alle lagen om naar losse beeldjes (`drawing::bake_layers`), die je per pad kunt aanpassen.
- **Tekenen**: snel slepen trekt nu een doorlopende lijn (`DrawEditor::stroke_to`) in plaats van losse stippen. Het canvas toont de bovenrij, de rechterkolom en het logo, en die kun je ook tekenen. Tekeningen die met de pad meeschuiven gebruiken de rand niet.
- **Randlicht**: 84 randpresets in vier groepen (Rustig, Op de muziek, Bewegend, Bij indrukken). Je eigen looks bewaar je als preset in `Config.edge_presets`; een rechtsklik verwijdert ze. Het logo is los te kiezen, en de knop "Ook het logo" geeft het dezelfde look.
- **Projectlichten op de rand**: lichtclips uit projecten nemen nu ook de bovenrij, de rechterkolom en het logo mee (`DrawFrame.edge`, 17 plekken). Ook clips met alleen randlicht worden een preset. De lichtengine laat die randknoppen branden, ook zonder "doorlopen over de rand" (`render_drawn_edges`). In de bekende Ableton-notenindeling heeft het logo geen noot, dus projectclips sturen het logo niet aan.
- Getest met 320 unit-tests. Formatter en Clippy slagen. Corpus- en JY-rapport (`target/v33-verified*`) tonen geen regressie. Niet visueel of op de Mini MK3 gecontroleerd.

## Projectbibliotheek vernieuwen en leegmaken

- **Alles opnieuw omzetten** start de normale importstappen per project, ook als het project al met de huidige omzetter is omgezet. De import bewaart het oorspronkelijke pad. Bij oudere imports of verplaatste bronnen vraagt PadPlay om een bronmap en zoekt daar op de bewaarde naam. De bron moet dezelfde project-ID opleveren. Bij ontbrekende bestanden, een fout of annulering blijft de vorige versie behouden voor het betreffende project.
- **Alles verwijderen** vraagt om bevestiging en verwijdert de geïmporteerde projectmappen. De oorspronkelijke bestanden en de muziekbibliotheek blijven beschikbaar.
- De interface staat in `src/ui/projects.rs`. `src/project/importer.rs` behandelt de bronpaden, identificatie en vervanging. `src/project/store.rs` beperkt wissen tot geldige projectmappen. De omzetversie blijft 30.
- De acceptatietest `refresh_library_acceptance` heeft kopieën van alle 16 lokale imports van versie 29 naar 30 omgezet, met behoud van hun project-ID. De echte bibliotheek is daarbij niet gewijzigd.

## Lichtpresets en timing in Studio

- **Xenogenesis · Sweep naar het midden** gebruikt de richting van de vier armen uit clip `b3` op pagina 2. In de geïmporteerde clip begint die beweging op tick 72 met noten 39, 67, 68 en 96. De Studio-vorm speelt de convergentie als een zelfstandig effect met bewerkbare timing en kleuren.
- **Favorieten** onder Studio → Licht bewaart complete `LightFx`-instellingen in `Config.light_favorites`. De exacte waarden bepalen of twee varianten gelijk zijn. Klikken en slepen herstellen alle opgeslagen lagen en hun kleuren. Het hartje bij de padinstellingen bewaart de lagen van die pad. In de Licht-ontwerper bewaart het hartje het actieve ontwerp.
- Tests verifiëren de gelijktijdige beweging op beide assen, het apart bewaren van een snelheidsverschil van 0,001, het teruglezen uit JSON en het toepassen van alle lagen met vaste kleuren. De volledige suite telt 302 geslaagde en vier genegeerde tests.

- `src/lights/fx.rs` bevat negen extra animatievormen. De inkomende plus verplaatst
  zich naar de ingedrukte pad. Hoeksweeps bewegen tussen die pad en een gekozen hoek,
  in beide richtingen. `presets.rs` biedt onder Vormen & beweging 706 nieuwe
  presets met de padkleur, inclusief gelijktijdige en opeenvolgende lagen.
- `LightEngine` laat een blijvende groep pas overnemen als het volgende effect
  start. Nieuwere drukken vervangen nog niet gestarte overnames. De vorige groep
  gebruikt haar ingestelde uitfade. Blijvende effecten hebben geen tijdslimiet.
- Een expliciete tijd is de totale duur vanaf de start na de ingestelde wachttijd.
  Een duur korter dan één cyclus versnelt de animatie. De ontwerpweergave en
  de miniaturen gebruiken een eindig voorbeeld bij blijvende effecten.
- 2.646 presets in totaal, 90 animatievormen. De test controleert alle presets op
  unieke namen en zichtbare uitvoer per laag. 293 tests geslaagd, drie genegeerd.
  Formatter en Clippy slagen. Geen fysieke lichtmeting.

## Compatibiliteit (omzetversie 30)

- Project Control leest de opgeslagen transportstop uit `live.text[8]`, `umenu[1]`
  en `umenu`. Stop gebruikt het gewone tijdstip van de knop, cancelt de resterende
  tijdlijn, stopt arrangement-audio en laat tijdlijnnoten los. Handmatig gestarte
  effecten blijven lopen zolang de betreffende lichtreset uit staat. De actuele pagina
  en tellers blijven staan tenzij een aparte actie ze wijzigt.
- Vijf van de lokale sets koppelen deze stop aan de bovenste linkerknop.
  Release-replays met `action: autoplay` geven in alle vijf nul verdere
  ledveranderingen na die druk. Carol en Fork Funeral hebben op dezelfde knop alleen
  resets en blijven in de replay nieuwe lichteffecten starten. Een test met een
  virtuele audio-uitgang controleert ook dat arrangement-audio wordt losgelaten.
- Resonator v3.0 ondersteunt de enkele pijlen. In de lokale `.amxd`
  (SHA-256 `c5c0c49c5d70e075f12aca2306fea0991644f17fbd34349359e227facd87df74`)
  voedt `pictctrl[8]` de linkertakken en `pictctrl[9]` de rechtertakken.
  De nieuwe lijnen gebruiken het reeds gemeten kleurverloop van de tweerichtingslijn.
- Grid Filter gebruikt voor een vaste Toggle-stand een leeg uitvoermasker. In de patch
  (SHA-256 `2d07d456a791fbc8fefaa97783e289e2bbb27cdd89fe2a2d85e8315b9e801a2e`)
  gaat `gate 2` uitgang 2 via `route 0` naar `table ---Filters` en de matrix,
  zonder aansluiting op `midiformat`. Schakelen en matrixbewerking tijdens afspelen
  blijven open.
- Diverge gebruikt de volgorde middenboven, middenonder, verder boven, verder onder
  uit het vierstemmige diagram van de maker. Oneven akkoorden volgen dezelfde
  uitbreiding vanuit het midden. Vaste rackmacro's gebruiken de opgeslagen
  apparaatwaarde. Alle acht instanties in Somebody worden herkend en benaderd.
  [Ableton Live 11](https://www.ableton.com/en/live-manual/11/live-midi-effect-reference/#arpeggiator)
- Arrangement-audio gebruikt bestaande bandbegrensde resampling voor transpositie
  zonder Warp en constante Re-Pitch. De verhouding van de warpmarkers bepaalt de
  snelheid en het benodigde bronbereik. Verspringende markers, pitch-behoudend
  tijdrekken, cliploops en fades blijven open. `WarpMode=3` bevestigd in
  `plugins/input/r_ableton.py` en `plugins/output/ableton.py` van DawVert (GPL-3.0).
  Alleen het formaatgegeven gebruikt. [Warp-modi van Ableton](https://www.ableton.com/en/live-manual/11/audio-clips-tempo-and-warping/#warp-modes)
- In zeven lokale sets staan vertragingen en galm op returnsporen. De hoofdmixer-sends
  staan er op `0.0003162277571` (circa −70 dB). In de gecontroleerde sends is geen
  toegewezen tijdlijn- of MIDI-besturing gevonden. Galm in rackketens is een
  afzonderlijke ontbrekende route. De diagnose vermeldt de plaatsing en behoudt de
  waarschuwing voor beide gevallen.
- Multi Light v3.0 gebruikt de opgeslagen lengte en slotposities van zijn
  `counter → + 1 → sel 1 … 32`. Testfixture bevestigt dat een leeg slot de
  teller wel verhoogt. De import gebruikt de bestaande variantspeler voor
  één inkomende noot. De patch van Virtual Riot heeft vier ingevulde slots
  (`BuildD1.mid` tot `BuildD4.mid`) op interne noot 38.
- Twist gebruikt `table[13]` voor de actieve macro's, `table[7]` voor de vloeiende
  stand en `table[1]` voor het doel. Alleen één directe opdracht naar macro 0 van
  een herkend paginarack wordt als paginawissel omgezet. Referentie was
  `conversion/ableton/adapters/outbreak/TwistAdapter.kt` in Amethyst (GPL-3.0),
  vergeleken met lokale Live Sets. Geen broncode overgenomen.
- Releaseverificatie in `target/v30-verified` en `target/v30-verified-jy`.
  Alle 16 lokale sets en de JY-set zijn gesimuleerd. De lokale vergelijking met
  versie 29 en de JY-vergelijking geven geen regressies. 4.176 lokale klanken
  decoderen zonder fouten. Na Stop staan alle virtuele lampjes uit. Disciple
  en Bella Ciao gaan naar Speelbaar (nu 12 van de 16 lokaal). Alle 23 Twist-
  instanties in drie sets worden benaderd. Release-replays bevestigen een directe
  wissel van pagina 1 naar 2 in Disciple en Vize.
- Tegenover versie 29 telt Xenogenesis 142 in plaats van 126 lichtclips,
  Virtual Riot 314 in plaats van 310 en Somebody 318 in plaats van 317.
  296 tests geslaagd, drie genegeerd. Formatter en Clippy slagen.
  `target/release/padplay.exe` is opnieuw gebouwd. De Mini MK3 MIDI-poorten
  zijn zichtbaar. De replay verifieert de virtuele uitvoer.

## Project Control (omzetversie 29)

- `kaskobi.rs::project_controls` leest de aan-schakelaars en triggermenu's, zoals vastgelegd
  in [de overdracht](HANDOFF_CODEX.md). De aan-schakelaars staan in `MxDBlob`, de menu's
  in `ParameterList/ParameterList`. Menu 33 is interne noot 28 en menu 224 is CC 91.
  Beide komen overeen met de linkerknop op de bovenste rij. De import gebruikt de
  opgeslagen trigger per functie, dus de knop en de functies kunnen per Live Set verschillen.
- Projectbrede knopacties draaien vóór een gewone binding op dezelfde knop en wissen
  effectlicht of varianttellers op iedere pagina. Ze laten de tutorialgids en audio staan.
  De lichtreset wist ook gegenereerde effecten en de tellerreset omvat ook andere
  varianten dan Multi. Deze benaderingen zijn nog niet tegen Ableton gemeten.
- Transport staat aan in vijf van de acht sets die de resetknop gebruiken. Die actie
  wordt nog niet uitgevoerd. Racks met Project Control, geautomatiseerde instellingen,
  gebeurtenistriggers en de overige functies blijven gemeld.
- Baseline op commit `20f10ca`: 286 tests geslaagd, drie genegeerd. Met de nieuwe
  regressietests voor Project Control en Arpeggiator: 289 geslaagd, nul mislukt en drie
  genegeerd. Formatter en Clippy slagen.
- Release `target/release/padplay.exe` gebouwd. `target/v29-final/compat-report.json`
  vergelijkt 16 lokale sets met de eigen versie-28-nulmeting in `target/v28-project-control`.
  Geen gerapporteerde regressies. Acht sets hebben een resetbinding. Virtual Riot heeft
  alle Project Control-functies uit staan. In Xenogenesis verandert automatisering van
  `umenu[10]` de videokleurtabel en laat de resettriggers ongemoeid. Release-replays
  van Dash (interne noot als brontrigger) en Xenogenesis (CC 91 als brontrigger)
  bevestigen dat knop 28 actief effectlicht onmiddellijk wist en dat de afgebroken
  clip daarna geen licht meer stuurt.
- De decodetest in `target/v29-audio-check` laadde 4.176 klanken zonder decodeerfouten.
  Na Stop brandden er in de simulator nul leds. Hardware en Ableton zijn niet gebruikt
  voor deze verificatie.

## Arpeggiator Diverge (omzetversie 29)

De acht Arpeggiators in Somebody met `Mode=7` staan op 20 ms, Gate 50%, één herhaling
en nul transpositiestappen. `notefx.rs::Arpeggiator::apply` ondersteunt Diverge met één
invoernoot en zonder transpositiestappen. Bij één invoernoot hoeft de stijl geen noten
te herschikken. Akkoorden in Diverge en andere dynamische opties blijven gemeld.
[Handleiding Ableton Live 11](https://www.ableton.com/en/live-manual/11/live-midi-effect-reference/#arpeggiator)

De acht echte instanties in Somebody krijgen invoer na Pitch en twee Chord-devices in
geneste racks. On, Mode en FreeRate zijn ook gemapt. De geslaagde eennoot-test dekt
dat profiel niet. De corpusmeting blijft op 317 lichtclips en acht niet-nagebootste
instanties. Voor Somebody zijn de akkoordvolgorde en de verwerking van die
bedieningstoewijzingen nog open.

## Overdracht aan Codex

De gedeelde chat en het 26-delige masterplan zijn gelezen. Werkbasis: `main` op
`22d74a5`, met bestaande lokale wijzigingen aan hardware- en onderzoeksdocumentatie.
`cargo test --locked --offline` gaf aan het begin 204 geslaagd, 0 mislukt en 3 genegeerd.
Het oorspronkelijke corpusrapport bevestigt dat alle vijf projecten importeren, hun samples
decoderen en na Stop geen brandende leds hebben in de simulatie. De kolom “Gebouwd” in de
historische telling zegt niets over getrouwheid in Ableton of op echte hardware.

Broncontrole van de belangrijkste paden:

| Pad | Bevinding bij de overdracht |
|---|---|
| `src/project/importer.rs`, `cache.rs`, `store.rs` | Invoerherkenning, omzetversie, bronvingerafdruk en behoud van eerdere import bij ontbrekende assets. |
| `src/project/ableton.rs`, `kaskobi.rs` | Vertakt ondersteunde lichtsporen naar padacties. De conversie bevat nog geen algemene MIDI-effectketen waarmee iedere downstream-device de getransformeerde MIDI-stroom ontvangt. |
| `src/project/runtime.rs`, `src/audio/engine.rs`, `mastering.rs` | Gedeelde scheduler, kleurstatus en samplemix. De importer bewaart sampletranspose, maar `load_sounds` past het veld nog niet toe. |
| `src/project/apollo.rs`, `apollo_play.rs`, `unipack.rs` | Werkende importeurs met synthetische tests. Echte Apollo- en UniPack-referentieprojecten staan nog open. |
| `src/device/protocol.rs`, `manager.rs` | Virtuele kleuren gaan naar hardware via een aparte controllerlaag. Import van originele MIDI-kanaalmodi voor flash en pulse ontbreekt. |
| `src/project/diagnose.rs`, `replay.rs` | De corpuscheck telt gedrag en kan regressies vergelijken. Replay kan nu ook zichtbare kleur- en paginaveranderingen tijdstempelen. |
| `src/song/library.rs`, `src/ui/library.rs`, `src/ui/projects.rs` | Lokale bibliotheken en bestaande afspeelinterface. De scripts in `tools/` voor servermetadata staan los van de app en vormen geen Spotify- of YouTube Music-provider. |

Omzetversie 14 leest Grid Filter in vaste Filter-stand en speelt een beperkte, eenmalige
Resonator v3.0.1-configuratie met de opgeslagen kleuren af. In Bilewater stijgt het aantal
lichtclips van 99 naar 334, inclusief laagkopieën. Het rapport toont 27 benaderde en 18
niet-nagebootste Resonator v3.0.1-instanties. De 211 samples en 674 autoplay-noten van
Bilewater bleven gelijk. Alle vijf projecten bleven speelbaar in de simulatie en de vergelijking
rapporteerde geen regressies. Een Ableton-uitvoermeting en een fysieke Mini MK3-test blijven open.

De nieuwe `--replay-project`-opdracht neemt een tijdgestempelde JSON-invoerreeks en vergelijkt
virtuele led- en paginaveranderingen met een optionele verwachting. Live MIDI-opname, vergelijking
van raw MIDI-pakketten en automatische tijdtolerantie blijven open. Zie [Testen](TESTING.md)
en [Brononderzoek](REPOSITORY_RESEARCH.md).

Eindcontrole voor deze ronde: 207 tests geslaagd, 0 mislukt en 3 standaard genegeerd.
De afzonderlijk uitgevoerde Bilewater-acceptatietest slaagde. Formatter en Clippy slaagden.
Een CLI-proef met padnoot 39 op de eerste Bilewater-pagina gaf 36 zichtbare veranderingen.
Herhaling met dezelfde verwachting gaf exitcode 0 en een opzettelijk afwijkende verwachting
gaf exitcode 2. Dit verifieert de replay en vergelijking met eigen uitvoer.

## Interne executor (omzetversie 15)

`src/project/executor.rs` voert getypeerde lichtprogramma's uit met de monotone projectklok.
Een lichtclip kan een herhaalperiode bewaren. De runtime speelt één cyclus telkens opnieuw,
stopt bij het loslaten van de oorspronkelijke knop en wist de lampen van het effect bij Stop.
De periode is optioneel zodat eerdere projectbestanden blijven laden. UniPack gebruikt deze
route voor `keyLED loop 0` en bewaart één cyclus. Iris gebruikt deze route voor directe
paletstappen, met gesynchroniseerde of vaste tijd en optioneel herhalen. Bestaande clips blijven
hetzelfde cursorpad gebruiken. De importer leest device-instellingen uit de Live Set.
Ingebouwde Rust-bewerkingen voeren die instellingen uit.

Iris blijft benaderd. In Señorita gaf de corpustest 324 nieuwe Iris-clips en acht benaderde
instanties, met vier nog niet ondersteunde instanties. Routes achter een MIDI-genererende
keten of met een volgend bewerkend device behouden hun waarschuwing. Alle vijf projecten
bleven speelbaar in simulatie. Er zijn 210 tests geslaagd, drie standaard genegeerd.

`--capture-midi` legt gespiegelde padinvoer en referentie-uitvoer op twee aparte MIDI-poorten
vast met één klok. Mini MK3-padinvoer kan direct naar `--replay-project`. De oorspronkelijke
referentiepakketten worden bewaard. Automatische omzetting van die pakketten naar verwachte
led- en pagina-uitvoer en een fysieke opnameproef staan nog open.

Een algemene MIDI-keten, Project Control, de resterende Resonator-modi en de muziekdiensten
blijven open.

Release geverifieerd met `target/release/padplay-executor.exe`. Windows weigerde het oudere
`target/release/padplay.exe` te vervangen. De vijf projecten zijn met de nieuwe release
vergeleken met omzetversie 14 zonder gerapporteerde regressies. Een replay van een echte
Señorita-binding gaf 52 zichtbare kleurveranderingen en de led ging bij loslaten uit.
De release kon de aanwezige MIDI-poorten opsommen. De opname zelf is nog niet op hardware getest.

## Compatibiliteit buiten het oorspronkelijke corpus (omzetversie 16)

- De Ableton-importer herkent lichtbronnen aan de devices. Actieve extra lichtsporen worden
  meegenomen als de opgeslagen MIDI-invoer én -uitvoer gelijk zijn aan die van het primaire
  lichtspoor. Tutorialsporen en andere bestemmingen worden buiten deze groep gehouden.
- Een lichtrack met meerdere verschillende selectorwaarden kan pagina's toevoegen. Een
  rack met meerdere toetszones op dezelfde selectorwaarde behoudt de oorspronkelijke zones.
- Lichtprojecten met afspeelbare pads kunnen worden geopend. Een onbekend device in een
  afspeelbaar project blijft zichtbaar in de details en maakt de al ondersteunde pads niet
  ontoegankelijk. Die wijziging geldt ook voor eerdere imports met de status
  `UnsupportedDevices`.
- `LaunchpadLights_MIDIFire_1.0b`: ondersteunt het bekende hoofdslot met één MIDI-lichtbestand
  en neutrale kleurinstellingen zonder remix. De exacte uitvoerindeling, timing en
  stopmodi blijven te controleren tegen een opname van het origineel.
- Externe praktijkfixture: JY Launchpads *K/DA – The Baddest*, Ableton Live 11.0.2.
  SHA-256 van het originele ZIP-bestand
  `e8e185be28d30068957483e45caa4e6d8efa323e17036da6c68fad088a4c0625`.
  De oude build kon het project niet openen. De huidige import speelt delen van het
  licht af. De audio op de Ableton-tijdlijn en de overige lichtdevices missen nog.
  De bronbestanden worden lokaal getest en staan buiten Git.
  [Projectpagina van JY Launchpad](https://sites.google.com/view/jylaunchpad/project-files)
- De release `target/release/padplay.exe` is gebouwd en getest. De vijf bestaande
  Live Sets bleven speelbaar in de simulatie, zonder gerapporteerde regressies.
  De JY-import bevat 91 lichtclips. De originele MIDIFire-toetszones bleven intact
  (Kick op noot 36 en Snare op noot 48). 212 tests slaagden, drie zijn standaard genegeerd.

### Uitgebreid lokaal corpus met negen projecten

De release met omzetversie 16 is opnieuw op de volledige map `Launchpad Projects` getest.
Alle negen projecten importeren en zijn afspeelbaar in simulatie. Geen sampledecodeerfouten
en geen achterblijvende leds na Stop. Zes krijgen de status Speelbaar en drie Gedeeltelijk
ondersteund. Rapport: `target/local-nine-report/compat-report.md`.

- Bella Ciao en Bring Me Joy (Live 9.7) gebruiken respectievelijk 61 en 65
  `Lightweight.amxd`-instanties met een gevuld MIDI-slot. Alle 36 respectievelijk 55 unieke
  MIDI-bestandsnamen uit die slots zijn in hun projectmap aanwezig. De importer kent het
  device nog niet en produceert voor beide projecten nul lichtclips. Top Lights, enkele
  MIDI-effecten en fysieke paginabediening blijven ook open. Bella Ciao gebruikt aanvullend
  audio op de Ableton-tijdlijn.
- Squid Game heeft 167 lichtclips. Tempo Changer, twee afwijkende Multi Effect-instanties
  en Project Control blijven gemeld.
- Among Us heeft negen ingelezen lichtclips. Resonator v2.0, algemene Velocity, Project
  Control en Reverb staan nog open.

### Gedeelde MIDI-lichtspelers (omzetversie 17)

De Ableton-importer gebruikt dezelfde bestandslezer en lichtengine voor MIDI Launcher,
MIDIext, MIDIFire, Lightweight en MultiMIDI. Een hergebruikte clip deelt alleen cache met
dezelfde afspeelinstellingen. De runtime kan effecten in een gedeelde lichtgroep stoppen
en hun actieve leds wissen als de volgende clip uit die groep start.

Lightweight leest het opgeslagen hoofdslot `live.drop[23]`. `umenu=0` betekent zonder groep,
`1`–`5` zijn gedeelde groepen. Die opties zijn statisch gecontroleerd in twee verschillende
lokale versies van de patch (SHA-256
`f046de13e3bc32ad25fb9d8e95275d399af6fd83deabc87e045587f93f942c08` en
`75f0ea8f2fd78fe5cf9072cf87cceacf5ed48f067353debd0569cead9097edcb`).
De afspeler is benaderd. De aanslagfilter op 127 in de patch, voorliggende MIDI-bewerkingen
en de timing in Ableton moeten nog apart worden vergeleken.

Releaseproef: Bella Ciao heeft 39 clips uit 36 unieke bronbestanden en Bring Me Joy 53
clips. Beide hadden met omzetversie 16 nul lichtclips. In Bring Me Joy staan de twee
overige bestanden (`c10.mid`, `c14.mid`) achter `MidiRandom` in Alternate-stand.
De binnenkomende toetszones 80/82 worden daar getransformeerd voordat de binnenste
zones 81/83 aan bod komen. Dit vereist een algemene MIDI-transformatie vóór de volgende rack.
Alle negen lokale projecten en de referentie van JY zijn met `target/release/padplay.exe`
getest zonder gerapporteerde regressies. 214 tests slaagden, drie standaard genegeerd.
Het lokale batchrapport staat in `target/shared-light-report/compat-report.md`.

## MIDI-routering, arrangement-audio en oudere Live Sets (omzetversie 20)

- Live Random in de oplopende Alternate-stand met Chance 100%, Scale 1 en 2–24 keuzes
  gebruikt per pad de bestaande runtime voor opeenvolgende varianten. De verzonden noot
  bepaalt de toetszone van het volgende Instrument Rack of afsluitende MIDI Effect Rack.
  Een variant kan stil zijn. De fysieke knop blijft dezelfde en lichtdevices die hun positie
  uit de ontvangen noot halen krijgen de verschoven noot. Andere instellingen,
  parameterautomatisering en geneste dynamische routes blijven gemeld. De volgorde en fase
  zijn nog niet met een Ableton-opname vergeleken.
  [Ableton Live 11 MIDI Effect Reference](https://www.ableton.com/en/live-manual/11/live-midi-effect-reference/#random)
- Autoplay speelt oorspronkelijke arrangement-audio op dezelfde klok als MIDI en pagina's.
  De afgespeelde bronselectie volgt de startpositie en lengte van de clip. Clips met
  tempo-gelijke warpmarkers werken ook. Afwijkende warping, lussen, cliptranspositie,
  fades en clipautomatisering hebben nog beperkingen en blijven in de diagnose zichtbaar.
  Automatische en handmatige padklanken kunnen tegelijk spelen. Stop beëindigt beide.
  Eerste corpusmeting na deze wijziging: 405 clips in Bella Ciao en drie in JY Launchpads
  project starten werkelijk in de audio-uitvoersimulatie, met nul mislukte sampledecodes.
- Live 9 bewaart macro-automatisering ook direct bij de parameter. De importer leest
  die vorm, kiest vóór de eerste padactie op hetzelfde tijdstip de juiste pagina en neemt
  een opgeslagen rechtstreekse nootbereikkoppeling voor de rechterkolom over. Als audio
  en licht verschillende paginalijnen hebben, meldt de app dat zij één paginakeuze deelt.
- De runtime verwerkt grove en fijne Simpler-transpositie met de bestaande resampler.
  Zowel toonhoogte als de duur schuiven mee. Alleen het bronfragment wordt getransponeerd,
  met hergebruik van de decode. De warpingwaarschuwing blijft staan voor time-stretching.
  De batchvergelijking meldt nieuw mislukte audiodecodes en verlies van arrangementclips.
- `--replay-project <id> opname.json --verify-midi <microseconden>` vergelijkt normale
  MIDI-ledberichten en statische RGB/kleuren uit Mini MK3 Programmer SysEx met de simulator.
  Vergelijking volgt per led de volgorde en toegestane timingmarge. Knipperen, pulseren
  en onbekende referentieberichten worden expliciet geweigerd. Fysieke MIDI Capture en
  end-to-endvergelijking met echte Ableton/Apollo-opnamen staan open.

Releasecontrole van `target/release/padplay.exe`: 221 tests geslaagd, 0 mislukt en 3 standaard
genegeerd. Formatter en Clippy slaagden. Negen lokale projecten en JY Launchpads externe project
vertonen in de batchvergelijking met omzetversie 17 nul regressies, nul audiolaadfouten en nul leds
na Stop. Rapporten staan in `target/v20-final-local/compat-report.md` en
`target/v20-final-jy/compat-report.md`. In Bring Me Joy daalt het aantal automatische drukken
zonder binding van 290 naar 26. De 55 lichtclips bevatten nu ook `c10` en `c14`. De release
is op noot 102 naar pagina 3 gewisseld en een replay van tweemaal pad 80 en tweemaal pad 82
gaf vier verschillende afspeeltraces binnen de twee paren. Een synthetisch MIDI-referentiebestand
gaf exitcode 0 bij overeenkomst, 2 bij kleur- of timingverschil, en 1 bij pakketverlies.

## Vervolgonderzoek naar de openstaande enginefuncties (2026-12-06)

Vijf extra GitHub-repositories zijn lokaal opgehaald. Hun broncode en licenties zijn
gecontroleerd en vergeleken met eerdere bronnen en omzetversie 20. Versies, paden,
gedragsgrenzen en voorgestelde verificatiegevallen staan in
[Onderzoek externe repositories](REPOSITORY_RESEARCH.md#vervolgonderzoek-voor-de-openstaande-enginefuncties-2026-12-06).

De algemene MIDI-keten heeft voorrang. Bella Ciao en Bring Me Joy delen 195 openstaande
Velocity- en Note Length-instanties. De keten moet getransformeerde noten en releases
doorgeven aan volgende racks en apparaten, met onafhankelijke status per spoor. Dit
vormt ook de basis voor Iris achter MIDI-processors en Grid Filter achter lichtgenerators.
De Flash/Pulse-protocolwaarden zijn vastgesteld voor Mini MK3 Programmer-uitvoer.
Voor Resonator zijn aanvullende Ableton-referentietraces voor v3.0 en v3.0.1 nodig.
Project Control vereist bewezen mappings per deviceversie. Voor Warp is de
MIT-gelicentieerde Signalsmith-bron beoordeeld als kandidaat voor toonhoogtebehoud.
Deze onderzoeksronde wijzigt de uitvoerbare versie en de geteste compatibiliteitsstatus niet.

## Statische MIDI-routering voor lichteffecten (omzetversie 21)

`ableton.rs::NoteRoute` bewaart de fysieke trigger en de vervolgens gerouteerde
MIDI-noten afzonderlijk. Een statisch MIDI-rack kan noten verdergeven naar het volgende
device. Ondersteund zijn vaste positieve en negatieve Pitch, een opgeslagen Scale-matrix
zonder Fold of projecttoonladder en Chord met ongewijzigde aanslag per interval. Iris
gebruikt de noten uit de hele ondersteunde keten, inclusief een vaste Grid Filter na
Iris. De bestaande runtime stopt aangehouden reeksen op de fysieke loslaatnoot, ook
na een paginawissel. Audio-MIDI-ketens, algemene Velocity, Note Length en dynamische
parameters staan nog open. De gevonden Live 9-macrovelden staan in het
[repositoryonderzoek](REPOSITORY_RESEARCH.md#aanvullende-lokale-formaatcontrole-bij-omzetversie-21).

Senorita speelt nu alle 12 Iris-instanties benaderd af (eerder 8). De import bevat
1.408 lichtclips (eerder 368). Het verschil bevat meerdere uitvoernoten per pad.
Release-replay op pagina 1 liet 33 virtuele pads oplichten. Na een wissel naar pagina 2
gingen alle 33 bij het loslaten van de oorspronkelijke knop uit. De gebeurtenissen zijn
gecontroleerd in `target/v21-replay-data/routed-iris-trace.json`. Er is geen
Ableton- of fysieke Launchpad-referentie gebruikt.

Release gebouwd als `target/release/padplay.exe`. 221 tests geslaagd, 0 mislukt en
3 genegeerd. Formatter en Clippy slaagden. De simulaties met negen lokale projecten
en het externe JY-project tonen nul regressies ten opzichte van v20. Aantallen gestarte
klanken, autoplay-klanken, ongebonden autoplay-drukken en arrangement-audioclips zijn
gelijk gebleven. Nul audiodecodefouten en nul leds na Stop. De rapporten staan in
`target/v21-local/compat-report.md` en `target/v21-jy/compat-report.md`.

## Velocity en Note Length in lichtketens (omzetversie 22)

`NoteRoute` bewaart per fysieke knop nu de uitgaande noten met toonhoogte, aanslag, start
en einde. Start en einde liggen op het indrukken of het loslaten plus een aantal tellen.
Nieuwe module: `src/project/notefx.rs`. Wat er gebouwd is:

- **Velocity** in Clip-, Gate- en Fixed-stand, met Lowest/Range en Out Low/Out Hi. Bij
  Operation "Rel. Vel." blijft de noot-aan gelijk. Een uitkomst 0 geldt als noot-uit. Random,
  Drive en Compand ongelijk aan 0 worden niet nagebootst; het device blijft dan gemeld.
- **Note Length** bij noot-aan of noot-uit, gesynchroniseerd of in ms (op projecttempo), met
  Gate. Key Scale in noot-uit-stand wordt niet nagebootst.
- **Parameterwaarden in de werkelijke rackcontext.**
  - `KeyMidi` op kanaal 16 leest de macro van het omringende rack, geschaald naar
    `MidiControllerRange`. Ook een macro die zelf aan een buitenste macro hangt, wordt zo
    gelezen.
  - De Live 9-beginwaarde (gebeurtenis vóór het arrangement) gaat voor `Manual`.
  - Automatisering of een gewone MIDI-toewijzing maakt de waarde dynamisch. Het device wordt
    dan niet nagebootst en blijft gemeld.
- **Racks.** Ketens filteren nu ook op hun velocityzone. Racks met alleen notenbewerkingen
  (Pitch, Scale, Chord, Velocity, Note Length, geneste racks, lege doorgeefketens) leveren
  hun noten aan het volgende device.
- **Licht uit gevormde noten.** Noten die door Velocity of Note Length gevormd zijn en het
  eind van de lichtketen halen, worden lichtclips op die pad.
  - Een clip bij indrukken voor noten met een vaste lengte.
  - Een clip die bij loslaten stopt voor noten die zo lang duren als de knop.
  - Een clip bij loslaten voor noten die Note Length pas bij noot-uit start.
  - Lichtdevices nemen hun invoernoten op.
  - Top Lights laat padnoten door (sinds 2026-12-06 bevestigd uit de patch, zie onder).
- **Lightweight start alleen bij aanslag 127.** Statisch gecontroleerd in beide lokale
  patchversies: `notein` → `sel 127` → start, en de invoernoot gaat niet door. Een vaste
  Velocity vóór Lightweight met een andere waarde blokkeert hem dus. Een Velocity direct
  ná een lichtbestand-device kleurt de clip om (kopie per bron en device).
- **Rapport.** Velocity/Note Length in een gedempte keten, of in een keten die een vaste
  ketenkiezer niet kiest, staat als "niet nodig".

Gemeten met dezelfde code (debugbuild), aparte bibliotheek, tegen de v21-rapporten.

| Project | Knoppen v21 → v22 | Lichtclips v21 → v22 |
|---|---|---|
| Bella Ciao | 124 → 539 | 39 → 208 |
| Bring Me Joy | 78 → 434 | 55 → 157 |
| xenogenesis | 144 → 144 | 125 → 126 |
| Andere zes lokale projecten | gelijk | gelijk |
| JY (extern) | 89 → 89 | 91 → 91 |

- **Bella Ciao.** 20 Velocity- en 16 Note Length-instanties nagebootst. Op 496 pads komt licht
  uit gevormde noten. Er zijn 140 kleurreeksen 13 → 14 → 9 → 10 → 57 → 58, elke stap
  ongeveer 1 tel. Daarnaast 356 pads met kleur 3 zolang ze vastgehouden worden.
- **Bring Me Joy.** 70 Velocity- en 64 Note Length-instanties nagebootst. Er zijn 13
  "Color Arp"-reeksen 5 → 6 → 81 → 50, elk 1/8, uit de macro's van het buitenste rack.
  De keten "Production" (alleen Velocity 3/1) staat op pagina 1–4 gedempt en op pagina 5–8
  aan. Daar geeft elke druk kleur 3 zolang de knop vast is, zoals in Ableton.
- **Statussen.** Alle statussen zijn gelijk gebleven. Het aantal oorzaken daalde van 35 naar
  34, met 0 lampjes na Stop. Rapporten: `target/v22-local/compat-report.md` en
  `target/v22-jy/compat-report.md`; replay-invoer en -uitvoer in `target/v22-replay/`.

Simulator-replay (`--replay-project`, Bring Me Joy, 170 BPM):

- Een druk op pad 38 van pagina 1 gaf 5 → 6 → 81 → 50 → uit, elke 174,6 ms. De reeks loopt
  door na vroeg loslaten.
- Een tweede druk midden in de reeks start de reeks opnieuw.
- Kleur 3 op pagina 5 bleef aan na een paginawissel en ging uit bij loslaten.
- Stop zette alles uit.

Tests: 227 geslaagd, 0 mislukt, 3 genegeerd. `cargo fmt --check` en Clippy met
`-D warnings` slaagden. Nieuwe tests dekken de notefx-rekenregels, macroresolutie in een
geneste Color Arp, het 127-filter, omkleuren, een gedempte keten en de runtime. In de
runtime: druk-, vast- en loslaatclips, een paginawissel terwijl vast, een herhaalde druk en
Stop.

Bewezen is alleen het gedrag in de simulator. Nog open, met de meldingen in het rapport:

- **Gesynchroniseerde lengtes van Note Length.** Alleen index 5 = 1/16 is bevestigd (Live
  12-preset "16th Notes"). De aanname is dat elke indexstap de lengte halveert (4 = 1/8,
  1 = een maat). Afronden van een gemapte tussenwaarde, Gate in noot-uit-stand, Release
  Velocity en Decay zijn niet gemeten.
- **Velocity.** De formule voor de bereikomrekening is niet gemeten. Ook onbekend is of Live
  een uitkomst 0 weglaat of op 1 zet. De 8 Note Length-instanties achter Bring Me Joy's
  "Rate Preview" (Out Hi 0) blijven daarom gemeld.
- **Overlap.** Een herhaalde druk start de reeks opnieuw, terwijl Ableton overlappende noten
  laat lopen. Een noot-uit van een eerdere noot op dezelfde pad zet het lampje uit.
- **Invoeraanslag 127 aangenomen** (Mini MK3). Op aanslaggevoelige Launchpads hangt
  Lightweight in Ableton van de echte aanslag af; PadPlay rekent bij import met 127.
- **Niet nagebootst.**
  - Lightweight dat via Note Length later start: wordt bij de druk gestart, met een melding.
  - Gevormde noten in Multi Effect/Alternate-varianten en in Depths-lagen.
  - Top Lights' omzetting van de bovenste rij.
- **Referentie.** Er is een Ableton-opname met Mini MK3 nodig van een Color Arp-pad en een
  "Production"-pad.

Release gebouwd als `target/release/padplay.exe` (omzetversie 22). De rapporten in
`target/v22-local` en `target/v22-jy` zijn met deze exe gemaakt en geven dezelfde aantallen
als de debugbuild: 34 en 12 oorzaken, statussen gelijk aan v21, 0 lampjes na Stop.

### Meerdere projecten tegelijk importeren

De knop "Project importeren" accepteert meerdere bestanden. Meerdere projecten tegelijk
erin slepen werkt ook. PadPlay zet ze in een rij en importeert ze één voor één. Tegelijk
importeren zou bij hetzelfde project in dezelfde projectmap schrijven. Dubbele bronnen en
bronnen die al wachten of lopen vallen weg. De kaart toont "(2 van 5)". Annuleren stopt ook
de rest van de rij. Aan het eind komt één samenvatting (geïmporteerd, al aanwezig, vorige
versie behouden, geannuleerd, mislukt); de mislukte staan met hun foutmelding in de foutkaart.
Een enkele import werkt zoals eerder en opent het project. Unit-test voor het ontdubbelen;
de schermflow is niet automatisch getest.

## Paginastand per spoor (omzetversie 23)

In Ableton heeft elk spoor zijn eigen ketenkiezer met een eigen automatiseringslijn. PadPlay
volgde tot nu toe één gedeelde paginakeuze en gaf een waarschuwing als de lijnen verschilden.

Wat er gebouwd is:

- **Model.** `Project.page_groups` (leeg = oud gedrag; oudere projecten laden ongewijzigd).
  Een `PageGroup` heeft de knoppen van een lichtspoor, de startpagina en de paginawissels in
  het arrangement.
- **Import.** De eerste ketenkiezer met automatisering bepaalt de gedeelde pagina. Dat is het
  audiorack als dat er is. Een lichtspoor met een andere automatisering wordt een paginagroep;
  sporen met precies dezelfde lijn komen in dezelfde groep. Een spoor zonder automatisering, of
  met dezelfde lijn, blijft gedeeld.
- **Speler.**
  - Een druk speelt de knop van elke groep op de pagina van die groep.
  - Loslaten hoort bij de knoppen van de druk, ook als een groep intussen van pagina wisselde.
  - In Automatisch volgt elke groep zijn eigen lijn.
  - Een paginaknop of een Kaskobi Auto Page-pad wisselt alle sporen samen. Net als een
    handmatige wijziging in Ableton zet dat de lijnen van de groepen buiten werking tot de
    volgende start. Stop wist de groepspagina's.
  - De gedeelde lijn blijft na een handmatige wissel lopen, zoals in eerdere versies.
- **Rapport.** De waarschuwing "Pagina-automatisering verschilt tussen sporen" is vervangen door
  een waarschuwing die de sporen noemt en zegt dat het niet in Ableton is nagemeten. De
  simulatie telt de drukken waarbij een lichtspoor op een andere pagina stond.

Gemeten met de release-exe (omzetversie 23), aparte bibliotheek, tegen de v22-rapporten. De
debugbuild gaf dezelfde aantallen. De map "Launchpad Projects" bevat nu 15 projecten; 6 zijn
sinds v22 toegevoegd en hebben geen vergelijking. Rapporten: `target/v23-local/compat-report.md`
(43 oorzaken, door de nieuwe projecten) en `target/v23-jy/compat-report.md` (12 oorzaken).

| Project | Groep | Eigen wissels | Drukken op een eigen lichtpagina |
|---|---|---|---|
| Bring Me Joy | Lights | start 4, tel 0 → 1, tel 128 → 3, tel 192 → 4 | 41 |
| Dash | Lights Channel | vanaf tel 309 | 0 |
| xenogenesis | Lights Channel | tel 257,5 → 3 | 0 |
| Bilewater | Lights Channel | geen (vast op pagina 1) | 0 |

- **Dash, xenogenesis en Bilewater.** Het arrangement drukt vóór de eerste afwijking op een Auto
  Page-pad, en dat wisselt alle sporen samen. Daarna volgen de lichten de gedeelde pagina, zoals
  eerder. Bilewater laat zien waarom dat klopt. Beide kiezers staan opgeslagen op stand 7, terwijl
  de automatisering op de afspeelpositie (tel 4) pagina 1 zegt. Ze zijn dus met de hand gezet.
- **Bring Me Joy.** De paginalijnen zijn Live 9-macrowaarden met breuken. Audio heeft 1,25,
  2,82, 3 en 2,50; licht heeft 1,88, 3,44, 3 en 2,82. PadPlay rondt af, zoals al voor de gedeelde
  pagina.
  - Afkappen als controle gaf 98 in plaats van 26 drukken zonder knop. Afronden past dus beter.
  - Tussen tel 128 en 192 staat het licht op pagina 3 en de audio op pagina 2.
  - Van die 41 drukken vinden er 35 een lichtknop op de eigen pagina en 40 op de gedeelde. Dat
    wijst licht op een gedeelde bedoeling, maar is geen bewijs.
- **Overige projecten en JY.** Knoppen, klanken, lichtclips, statussen, stille knoppen en
  drukken zonder knop zijn gelijk aan v22. Er staan 0 lampjes aan na Stop.
- **Rapportwaarden.** Bij paginawissels in Automatisch tellen de groepswissels nu mee: Dash 9 →
  13, Bring Me Joy 2 → 5, xenogenesis 3 → 4.

Tests: 230 geslaagd, 0 mislukt, 3 genegeerd. `cargo fmt --check` en Clippy met `-D warnings`
slaagden. Nieuwe tests:

- `light_tracks_with_their_own_page_automation_become_page_groups` (import met twee lijnen en een
  kopie).
- `page_groups_follow_their_own_automation_until_a_page_button` (runtime: eigen wissels,
  vasthouden over een groepswissel, paginaknop, Stop, vrij spelen daarna).

Bewezen is alleen het gedrag in de simulator. Nog open:

- **Ableton na het openen.** Onbekend is of Live een overschreven automatisering na het openen
  weer volgt. De Live Set heeft daar geen vlag voor (alleen `ReEnableAutomationKeyMidi`).
  PadPlay neemt aan van wel.
- **Auto Page.** Aangenomen is dat Auto Page alle ketenkiezers wisselt, zoals een paginaknop.
- **Afronding.** Hoe Live een gebroken waarde van een ketenkiezer afrondt, is niet gemeten.
- **Referentie.** Een Ableton-opname van Bring Me Joy tussen tel 128 en 192 zou de vraag over
  Joy beslissen.

Release gebouwd als `target/release/padplay.exe` (omzetversie 23). Alle 15 projecten en JY:
0 lampjes na Stop. Van de nieuwe projecten heeft Disciple - Get Lemon 102 drukken zonder knop
in Automatisch; dat is nog niet onderzocht.

## Flash en Pulse (omzetversie 24)

Een Launchpad Mini MK3 in Programmer-modus leest het MIDI-kanaal van een lichtnoot:

| Kanaal | Betekenis |
|---|---|
| 1 | vaste kleur |
| 2 | Flash: wisselt elke tel tussen de vorige kleur en de nieuwe, elk een halve tel |
| 3 | Pulse: dezelfde kleur, twee tellen per golf |

PadPlay maakte van elk kanaal een vaste kleur.

Wat er gebouwd is:

- **Model.** `LightEvent.mode` (`Static`, `Flash`, `Pulse`), standaard vast. Oudere projecten
  laden ongewijzigd.
- **Import.** In lichtbestanden (`ableton.rs::light_file`) wordt kanaal 2 Flash en kanaal 3
  Pulse. Kanaal 4–16 blijft vast en wordt in het rapport met aantal genoemd.
  - Een melding (Info) telt de knipper- en pulsnoten.
- **Speler.** PadPlay bootst Flash en Pulse in het beeld na, en dus ook op de Launchpad.
  - Flash toont in de eerste helft van elke tel de nieuwe kleur, daarna de vorige. Als die
    vorige pulseerde, pulseert hij ook in die helft.
  - Pulse dimt de kleur met een cosinusgolf van twee tellen. Daarvoor gaat het lampje via
    RGB, buiten het palet om.
  - Een nieuwe vaste kleur, uit of Stop beëindigt knipperen en pulseren. Opnieuw knipperen
    houdt dezelfde onderliggende kleur.
  - In een arrangement lopen de tellen vanaf het begin, zoals de MIDI-klok uit Ableton. Bij vrij
    spelen lopen ze vanaf het openen van het project, op het projecttempo.
  - Licht in een Depths-laag blijft een vaste kleur.
  - Het beeld werkt ongeveer elke 30 ms bij zolang er iets knippert of pulseert.

Corpus: alle 518.955 lichtnoten in de lichtbestanden van "Launchpad Projects" staan op kanaal 1.
JY heeft ook geen knipper- of pulsnoten. De rapporten in `target/v24-local` en `target/v24-jy`
(release-exe) zijn daarom gelijk aan v23: 43 en 12 oorzaken, 0 lampjes na Stop.

Tests: 232 geslaagd, 0 mislukt, 3 genegeerd. `cargo fmt --check` en Clippy met `-D warnings`
slaagden. Nieuwe tests:

- `light_file_channels_become_flash_and_pulse` (kanaal 1–4 en noot-uit).
- `flash_and_pulse_animate_on_the_project_tempo` (afwisselen per halve tel, pulsniveau,
  bijwerken van het beeld, uitzetten en Stop).

Bewezen is alleen het gedrag in de simulator. Nog open:

- **Pulsvorm en fase.** Hoe ver de hardware dimt, en of Flash met de nieuwe of de vorige kleur
  begint, is niet gemeten.
- **Echte hardware.** PadPlay stuurt de vorm als kleurwissels, niet als de eigen Flash/Pulse-
  berichten van de Launchpad (`91h`/`92h`). Dat is gekozen omdat het beeld en de replay
  hetzelfde moeten tonen.
- **Andere bronnen.** Of Kaskobi-lichtdevices het kanaal uit het bestand ongewijzigd naar de
  Launchpad sturen, is niet nagegaan. Er was geen project met kanaal 2/3 om dat te toetsen.
- **Referentie.** Een opname van een vaste kleur gevolgd door Flash en Pulse op een Mini MK3
  ontbreekt nog.

Release gebouwd als `target/release/padplay.exe` (omzetversie 24).

## Resonator v3.0.1-modi (omzetversie 25)

Bron: statische lezing van `Resonator v3.0.1.amxd` (JSON van de patch, niets uitgevoerd) en de
opgeslagen parameters van de 45 exemplaren in Bilewater. In v24 werden 27 exemplaren nagebootst,
18 niet.

**Timingcorrectie.** De patch heeft drie timingblokken (bpatchers):

| Blok | Schakelaar | Gebruikt voor |
|---|---|---|
| obj-41 | `live.text[40]` | tijd tussen de stappen van de golf (`TimeMode3ms` / `TimeMode3sync`) |
| obj-42 | `live.text[42]` | tijd per kleur (`TimeMode2ms` / `TimeMode2sync`) |
| obj-109 | `TimeMode1` | makenote-duur, bepaalt hoe lang een pad "actief" is (`TimeMode1ms` / `TimeMode1sync`) |

- Stand 0 ("Time") kiest het ms-vak, stand 1 de notenwaarde.
- Alle exemplaren in Bilewater staan op 0 (ms).
- v24 las `TimeMode1sync` als stap- en `TimeMode2sync` als kleurtijd, beide op notenwaarde
  1/64. Dat was fout.
- Het ms-vak heeft bereik 10–60000 met exponent 10. Live bewaart de lineaire knopstand: de
  standaard van 100 ms staat er als 31320,877, en dat klopt met de formule
  `10 + 59990·((v−10)/59990)^10`.
- In Bilewater worden de echte tijden daarmee 12–171 ms per kleur en 40–100 ms per stap. In v24
  was dat 21,5 ms bij 174 BPM, dus de golven liepen 2 tot 8 keer te snel.

**Nieuwe modi**, zoals afgeleid uit de patch:

- **Naar binnen** (`NoteOnStyle` = 1). Stap d start op (stappen−1−d) × staptijd, de pad zelf
  als laatste. Naar binnen zonder enige vorm wordt niet nagebootst.
- **Cirkel.**
  - Ring k bevat de pads met (k−0,75)² < dx²+dy² < (k+0,75)².
  - Ringen overlappen, en een pad kan ook in een richting of de ruit liggen.
  - Elke start begint de kleurreeks van dat lampje opnieuw. Dat geldt nu ook voor een diagonaal
    in richting én ruit; in v24 telde daar alleen de richting.
- **NoteOnLoop.** Aan het eind van een ronde begint de kleurreeks opnieuw als de eigen pad nog
  actief is.
  - Met `InputMode` Time is de pad actief gedurende de makenote-duur. De rondes worden vooraf
    uitgerold, en bij de standaard van 100 ms is dat één ronde.
  - Met `InputMode` Hold krijgt de pad een eigen herhalende lichtclip die stopt bij loslaten.
  - Hold met naar binnen wordt niet nagebootst.
- **`NoteOffStyle`** kiest alleen de richting van de uit-golf na een noot-uit. Die golf wordt in
  geen van beide standen nagebootst, dus beide standen zijn toegelaten. In het rapport staat dat
  bij elk exemplaar.

**Resultaat.**

- Bilewater: 45 van 45 exemplaren nagebootst (42 "eenmalig", 3 "herhalend"). Resonator-pads
  gingen van 238 naar 307, knoppen van 227 naar 247 en lichtclips van 334 naar 389. Status
  Speelbaar, 0 lampjes na Stop, 0 regressies.
- De oorzaak "Resonator v3.0.1 niet nagebootst" is weg. Nieuw is de benaderde regel "herhalend".
- In het lokale corpus staat nu ook het project "Vize - Stars (Ableton 11)". Dat brengt nieuwe
  oorzaken mee: Delay, Eyedrop v1.0.5, MIDI+LED+Setup v5.0.2, MidiVelocity, Resonator+v1.0 en
  Resonator+v2.0.
- Totaal: 49 oorzaken lokaal, 12 bij JY (ongewijzigd).
- Rapporten: `target/v25-local` en `target/v25-jy`, gemaakt met een release-build uit
  `target/v25build`.

Tests: 236 geslaagd, 0 mislukt, 3 genegeerd. `cargo fmt --check` en Clippy met `-D warnings`
slaagden. Nieuwe tests:

- `saved_ms_knob_is_linear_and_converts_at_the_project_tempo`
- `inwards_runs_from_the_last_step_to_the_pad`
- `circle_rings_overlap_and_restart_the_colours`
- `note_on_loop_repeats_the_pad_itself`

De Grid Filter-test gebruikt nu de notenwaarde-stand.

Niet bewezen, nog open:

- Er is geen opname uit Ableton van v3.0.1. De vormen en tijden zijn uit de patch afgeleid, niet
  gemeten.
- **Uit-golf.** Wat de noot-uit-generatoren met lampjes doen die nog in hun kleurreeks zitten.
- **Opnieuw starten.** Of een tweede start dezelfde kleurteller herstart (aangenomen) of een
  tweede reeks parallel laat lopen.
- **Hold-lus.** Max maakt bij loslaten de lopende ronde af. PadPlay zet het lampje meteen uit.
- **Overige instellingen.** Square, SingleLED, AutoStep, LPEdges, TriggerMode, andere
  Launchpad-posities en ColourMode ≠ 1 komen in het corpus niet voor en worden niet nagebootst.
- **Andere versies.** Resonator v1.0, v2.0 (ook als `Resonator+v1.0`/`+v2.0` in Vize) en de
  v3.0-exemplaren met één richting in xenogenesis staan nog open.

Release gebouwd als `target/release/padplay.exe` (omzetversie 25).

## Studio en Spelen gescheiden (2026-12-06)

Als een spel in Spelen liep, gingen drukken op de Launchpad in de Studio naar het spel. Nu:

- Bij het openen van de Studio pauzeert een lopend spel.
- In de Studio hoort de Launchpad altijd bij de Studio.
- Spatie, R en F1–F4 starten daar niets.
- Verder spelen kan weer in Spelen.

Alleen gebouwd en met de bestaande tests gecontroleerd. Er is geen fysieke test gedaan.

## Leren en Automatisch instelbaar (Projecten-tab)

Ontwerp: `docs/superpowers/specs/2026-12-06-leren-instellingen-design.md`. Plan:
`docs/superpowers/plans/2026-12-06-leren-instellingen.md`.

Nieuw blok "Instellingen" in de speler. Het wordt bewaard in de config en geldt voor alle
projecten.

- **Leren "Op tempo" of "Wacht op mij".**
  - In de wachtstand is de tutorial een reeks stappen. Noten binnen 1/16 tel vormen samen één
    stap (akkoord).
  - Een stap is pas goed als elke pad van die stap sinds het begin van de stap gedrukt is. Eén
    van twee is niet genoeg.
  - Een paginaknop in de tutorial is een gewone stap en wisselt de pagina.
  - Dezelfde pad in twee stappen achter elkaar vraagt twee drukken.
  - Er klinkt alleen wat je zelf drukt. De voortgang staat als "Stap n / totaal" bij de status.
  - De wachtstand geldt vanaf de volgende start.
- **Rood knipperen** bij een verkeerde pad in de wachtstand: 0,25 s, paletkleur 5. Kan uit.
- **Kleur van de stip:** die van het project of een eigen paletkleur.
- **Volgende stip:** uit, of in een eigen kleur. Werkt in de wachtstand, bij Leren op tempo en
  bij Automatisch.
- **Lichteffecten aan/uit**, apart voor Leren en voor Automatisch. Uit betekent dat alleen de
  stippen (en het rode knipperen) branden.
- **Stip bij Automatisch:** toont de pad die het project nu drukt, en eventueel de volgende.

Na een onafhankelijke review zijn deze punten opgelost:

- Rood knipperen ging op het apparaat niet meer uit.
- De stip bij Automatisch bleef hangen op een lange noot en ververste niet vanzelf.
- Een herhaalde pad werd als volgende stip overgeslagen.
- Een verkeerde paginaknop wisselde in de wachtstand toch de pagina.
- In de Studio konden de bovenste knoppen en "volgende liedje automatisch" het spel nog
  starten.

Bewust open gelaten:

- Een Select-keten in de wachtstand kiest de beginwaarde van de automatisering, niet die op de
  tel van de stap.
- Als een paginaknop en zijn paginawissel op dezelfde tel vallen, wisselt de pagina al bij de
  stap ervoor.

Tests: 251 geslaagd, 0 mislukt, 3 genegeerd. `cargo fmt --check` en Clippy met `-D warnings`
slaagden. Nieuwe tests:

- uit de review: `red_flash_turns_off_on_the_device_too`,
  `autoplay_dot_moves_on_time_without_light_events`, `autoplay_dot_moves_past_a_long_note`,
  `timed_learn_next_dot_keeps_a_repeated_pad`, `learn_wait_wrong_page_button_keeps_the_page`;
- in `learn.rs`: `chords_within_a_sixteenth_are_one_step`,
  `page_changes_join_the_step_they_fall_in`, `defaults_and_empty`;
- in `runtime.rs`: `learn_wait_needs_every_pad_of_a_chord_and_ignores_wrong_pads`,
  `learn_wait_same_pad_twice_needs_two_presses`,
  `learn_wait_page_button_is_a_step_and_switches_the_page`, `learn_wait_stop_clears_everything`,
  `guide_colors_next_dot_and_lights_off`, `autoplay_can_show_the_dot_without_lights`,
  `changing_options_while_running_updates_the_picture`.

Niet getest: het instellingenblok zelf (alleen gebouwd) en het gedrag op de Mini MK3.

## Veel meer lichteffecten, blijvende lichten en combinaties (Studio)

Geldt voor de lichten die je zelf in de Studio op liedjes zet; de omzetting van Ableton-projecten
verandert niet (omzetversie blijft 25).

- **29 nieuwe vormen** (52 → 81), in `src/lights/fx.rs`:
  - één knop: Stip, Knipperen, Ademen, Vizier, Kader;
  - figuren (8×8-plaatjes over de hele grid): Smiley, Muzieknoot, Vinkje, Kroon, Zon, Maan,
    Bloem, en een Pijl die de gekozen richting volgt;
  - cijfers en letters: Aftellen (3-2-1), Teller (elke druk +1, tot 99, met kleine cijfers vanaf
    10), Letters (elke druk de volgende letter A–Z), met een eigen 5×7- en 3×5-lettertype;
  - beweging: Klok, Laden, Propeller, Spot, Typemachine, Hartslag;
  - deeltjes: Sterrenveld, Sneeuwvlokken, Zeepbellen, Ruis;
  - grid: Gordijn, Stapelen, Strepen.
  Twee nieuwe vormgroepen in de vormkiezer: "Figuren" en "Cijfers en letters".
- **Blijven tot de volgende** (`LightFx::latch`, groep 1–8): het licht loopt door (maximaal een uur)
  tot een pad met een effect in dezelfde groep wordt ingedrukt; dat neemt het over. Lagen van één
  druk in dezelfde groep blijven samen staan. Instelbaar in het inspectiepaneel (Timing en
  helderheid) en in de licht-ontwerper (Timing). Oude opgeslagen effecten laden met "uit".
- **Combinaties**: presets kunnen meerdere lagen hebben (hoogstens 4 per pad). "Combinaties" speelt
  ze tegelijk, "Na elkaar" gebruikt de wachttijd van de latere lagen. Klikken of slepen zet alle
  lagen vanaf de gekozen laag. Het voorbeeld op de kaart toont alle lagen samen.
- **Presets: 1940** (was ruim 900). Nieuwe categorieën: Eén knop, Iconen, Cijfers en letters,
  Blijven staan, Combinaties, Na elkaar; Thema's gelden nu ook voor alle nieuwe vormen. Zoeken
  vindt ook op categorienaam.

Tests (`cargo test`: 257 geslaagd, 3 genegeerd): `letters_and_numbers_are_readable`,
`icons_cover_the_grid_and_dot_stays_on_the_pad`, `latched_light_keeps_going`,
`latched_lights_stay_until_the_next_pad_in_the_group_takes_over`,
`far_more_presets_with_latches_and_combinations`,
`combination_presets_fill_the_layers_from_the_chosen_one`; de bestaande tests lopen automatisch
alle 81 vormen en alle 1940 presets (elke laag) na. Clippy en fmt schoon, release gebouwd.

Niet getest: hoe de nieuwe vormen er op de Mini MK3 uitzien en de nieuwe knoppen in de interface
(alleen gebouwd). Beperkingen: een blijvend licht stopt ook bij het stoppen van het liedje; er is
nog geen "nogmaals drukken = uit"; de lichten van geïmporteerde Ableton-projecten gebruiken deze
vormen niet.

## Licht tekenen (teken-editor, Studio)

Een eigen licht maken, beeldje voor beeldje (`src/lights/drawing.rs`, `src/ui/drawing.rs`).

- **Model**: een `Drawing` is een reeks beeldjes van 8×8 pads met elk een eigen duur (20 ms – 10 s,
  tot 256 beeldjes), met optioneel zacht overlopen en "vanaf de pad" (een ankerpunt dat op de
  ingedrukte pad komt). `LightFx` blijft `Copy`: de vorm `Tekening` bewaart alleen het nummer
  (`LightFx::drawing`); de tekeningen staan in een gedeeld register. Helderheid, duur/herhalen,
  blijven tot de volgende, wachten, opkomen/uitdoven, kloppen, flikkeren, kleurtoon en neon werken
  ook op tekeningen.
- **Opslag**: "Mijn tekeningen" in de instellingen (`Config::drawings`). Elke cover bewaart een kopie
  van de tekeningen die zijn pads gebruiken (`SongMap::drawings`, `keep_drawings` bij elk opslaan),
  zodat een geëxporteerde `.padplay` op zichzelf staat en verwijderen uit de bibliotheek de pads niet
  leeg maakt.
- **Editor**: groot canvas met penseel, gum (ook rechtermuisknop), vullen, kleur pakken en
  ankerpunt; vorige beeldje doorschijnend; beeldjesrij; kopie/leeg erbij, weg, verschuiven,
  kopiëren/plakken; duur per beeldje of voor allemaal; schuiven, spiegelen, draaien, wissen,
  alles één kleur, kleur vervangen; snel maken: laten lopen/vallen/stijgen, uitdoven, heen en terug,
  en het effect van de gekozen pad omzetten naar beeldjes (50 ms per beeldje, maximaal 10 s).
  Ongedaan maken/opnieuw (200 stappen, één streep = één stap), sneltoetsen (Ctrl+Z/Y/S, Spatie,
  ←/→, B/E/F/I/A, N). Met "Op Launchpad" staat de tekening op het apparaat en tekent een druk op een
  pad mee.
- **Openen**: knop "Licht tekenen" in de presetlijst, in het inspectiepaneel en in het
  rechtsklikmenu van een pad. Bewaarde tekeningen staan ook als kaart bij "Mijn presets".

Tests (`cargo test`: 266 geslaagd, 3 genegeerd), nieuw: `frames_play_in_order_with_their_own_duration`,
`smooth_blends_and_follow_pad_moves_the_anchor`, `tools_shift_mirror_rotate_and_fill`,
`registry_and_old_json`, `drawn_light_plays_its_frames_and_can_repeat`,
`painting_is_one_undo_step_per_stroke_and_redo_works`, `frames_add_copy_move_and_delete`,
`an_effect_can_be_baked_into_frames`, `used_drawings_travel_with_the_cover`. Clippy en fmt schoon,
release gebouwd.

Niet getest: het venster zelf (alleen gebouwd, niet op het scherm bekeken) en tekenen op de Mini MK3.
Beperking: een tekening in een preset-combinatie of in de lichten van geïmporteerde projecten kan nog
niet.

## Opname nakijken (Studio → Opnemen)

Na het stoppen gaat een opname niet meer direct in de indeling, maar eerst naar een nakijkscherm
(`Take` in `src/game/record.rs`, scherm in `src/ui/take.rs`).

- **Per druk**: tijd tot op honderdsten, pad en pagina, deel van het liedje, hoe lang het geluid
  klinkt en welk licht de pad krijgt (bestaande pad: zijn kleur en lichtlagen; nieuwe pad: zoals
  nieuwe pads bij het opnemen). Beluisteren speelt precies het stukje van die druk met zijn licht.
- **Verbeteren**: een pad klikken zet de gekozen druk op die pad ("Vervangt"), of kiest de druk op
  die pad ("Zoekt"), of voegt een druk toe op de afspeelkop ("Voegt toe"). Eerder/later schuiven
  per 20 ms, halve tel of tel; slepen in de tijdlijn (klikt vast op hetzelfde raster). Een druk
  blijft altijd tussen zijn buren. Weghalen.
- **Opnieuw vanaf hier**: speelt vanaf een druk opnieuw in, met een paar tellen aanloop. Wat je
  inspeelt vervangt alleen het stuk tot je stopt; wat erna kwam blijft staan. "Verder opnemen" gaat
  na het einde verder. Stoppen tijdens het aftellen laat de opname zoals hij was.
- **Ongedaan maken/opnieuw** (200 stappen, ook opnieuw inspelen is één stap). Toepassen is daarna
  nog met Ctrl+Z in de Studio terug te draaien. Weggooien vraagt een tweede klik.
- **Sneltoetsen**: ←/→ vorige/volgende druk, Shift+←/→ eerder/later, Enter beluisteren, Spatie
  afspelen, Delete weghalen, Ctrl+Z/Ctrl+Y. De Launchpad werkt mee: pads en rechterknoppen doen
  hetzelfde als op het scherm.
- **Niets kwijt**: wisselen van liedje, versie of profiel past een opname die nog nagekeken wordt
  eerst toe. Naar een ander tabblad gaan laat hem gewoon klaarstaan.

Tests (`cargo test`: 272 geslaagd, 3 genegeerd), nieuw: `take_cleans_and_finds_segments`,
`take_edits_can_be_undone_and_redone`, `moving_keeps_the_order_of_cuts`, `grid_steps_follow_beats`,
`punching_in_replaces_only_the_part_you_play_again`, `a_fresh_recording_becomes_a_take`. Clippy en
fmt schoon, release gebouwd.

Op het scherm getest met de muis (release-build, liedje "#thatPOWER", alleen testopnames die daarna
zijn weggegooid; de indeling is niet veranderd): opnemen en stoppen, druk kiezen in de lijst, druk op
een andere pad zetten, Ctrl+Z, Delete, opnieuw inspelen vanaf een druk, slepen in de tijdlijn en
weggooien. Slepen pakte eerst de streep niet (egui begint een sleep pas na een paar pixels); dat is
hersteld en opnieuw getest. Niet getest: Toepassen en "Opslaan als versie" op het scherm (wel door de
bestaande opnametests gedekt), "Voegt toe", en alles op de Mini MK3.

## Paginawissels in Automatisch (omzetversie 26)

Het compatibiliteitsrapport over de 16 lokale projecten gaf drie projecten waar Automatisch
drukken speelde op een pagina waar die pad niet bestaat. Alle drie zijn statisch uit de Live Set
onderzocht; daarna speelt Automatisch in alle 16 projecten geen enkele druk zonder knop meer.

| Project | Oorzaak in de Set | Oplossing | Zonder knop |
|---|---|---|---|
| Vize - Stars | De opname (spoor "Audio") bevat alleen padnoten; de paginaknoppen gaan via een MIDI-mapping (noten 100–107 op macro 1) buiten de opname om. Het spoor "Tutorial" drukt 100–107 wel, op dezelfde tellen. | Paginawissels van Automatisch overgenomen uit de tutorial als de opname zelf er geen heeft (melding in het rapport). | 345 → 0 (14 wissels) |
| Disciple - Get Lemon | Zelfde MIDI-mapping (kanaal 5), maar geen tutorial en geen automatisering: de Set bewaart de paginawissels nergens. In Ableton blijft Automatisch daardoor ook op één pagina. | Afgeleid: per druk een pagina waar die pad klinkt, met zo min mogelijk wissels (`Project::infer_page_changes`). Gemeld als afgeleid en niet nagemeten. | 102 → 0 (5 wissels), klanken 540 → 643 |
| Bring Me Joy | Automatisering van de paginamacro met waarden 1,25 / 2,815 / 3 / 2,50. Tel 320–448 (waarde 3) geeft pagina 4, maar 26 van de 37 drukken bestaan daar niet en op pagina 3 allemaal; geen enkele oplopende omrekening van de waarden verklaart dat. | Per stuk tussen twee automatiseringspunten nakijken (`Project::correct_page_segments`): alleen als een andere pagina minstens de helft minder drukken zonder knop geeft. Wisseltijden blijven gelijk; gemeld in het rapport. | 26 → 0, klanken 448 → 474 |

De controle telt zoals de diagnose: lichtsporen met een eigen paginaplanning en pads die in het
origineel leeg zijn, gelden niet als fout. Een eerdere versie paste daardoor ten onrechte Virtual
Riot aan; dat is gevonden in de meting en hersteld (Virtual Riot is nu ongewijzigd). De afleiding
voor Disciple kijkt alleen naar pads met klank: een eerste versie koos een pagina met alleen licht
(klanken 540 → 246) en is daarop aangepast.

Vize start in Automatisch nu 788 in plaats van 814 klanken: drukken op pagina 2–8 raken ook pads
met alleen licht. Dat is geen verlies; voorheen klonk op die momenten de verkeerde pagina of niets.

Tests (`cargo test`: 275 geslaagd, 3 genegeerd), nieuw: `tutorial_page_buttons_give_page_changes_for_autoplay`,
`page_changes_are_inferred_only_when_presses_need_them`,
`a_page_segment_that_leaves_presses_silent_follows_the_page_where_they_sound`. Gemeten met
`--compat-report` (gesimuleerd, zonder hardware). Niet in Ableton nagemeten en niet beluisterd.

## Top Lights herkend (2026-12-06)

Top Lights stond als "Onbekend device" in zes projecten (Disciple, Bella Ciao, Bring Me Joy,
Samuel Robinson, Everybody Hates Me, Somebody). De opgeslagen patch is statisch gelezen, niet
uitgevoerd: `p Mod_CC_Pro` splitst met `split 36 123`. Noten 36–123 gaan ongewijzigd door; de
rest krijgt `+ 63` en gaat als CC naar buiten, dus 28–35 wordt CC 91–98 (de bovenste rij).
`router 1 2` kiest tussen een Pro- en MK2-indeling. PadPlay zet noot 28–35 zelf al op de bovenste
rij, dus het device is nu Nagebootst; de doorgave van padnoten was al zo en is nu bevestigd in
plaats van aangenomen. Geen nieuwe omzetversie: alleen het rapport verandert. Na de wijziging
staat Top Lights in geen enkel project meer als onbekend. Bring Me Joy, Samuel Robinson en
Everybody Hates Me gaan van "Gedeeltelijk ondersteund" naar "Speelbaar"; geen enkel project
ging achteruit (gesimuleerd rapport, zonder hardware). De MK2-indeling (`router`) is niet nagebootst: de Mini MK3 gebruikt CC 91–98.

## Resonator v1.0 en v2.0 (omzetversie 27)

Beide patches zijn statisch gelezen (JSON uit het `.amxd`-bestand; niets uitgevoerd). De
exemplaren in de projecten gebruiken het projectbestand van het device zelf, met dezelfde
inhoud in Virtual Riot en Vize (v1.0) en in Among Us en Vize (v2.0).

- **v1.0** (Virtual Riot 13×, Vize 1×): een golf van noten met aanslag 127. Per richting een
  keten `pipe` → `if`-grens → stap; de eerste uitvoer is de pad zelf, daarna één stap per
  vertraging (`live.dial[1]`). Vierkant: de horizontale en verticale ketens starten bij elke
  stap twee diagonalen (Chebyshev-afstand); ruit: de horizontale ketens starten een keten omhoog
  en omlaag (Manhattan-afstand). "Include edge buttons" schuift de grenzen naar kolom/rij 0–9.
  Elke noot duurt `live.dial` ms (`makenote`). De tabellen (noot ↔ Programmer-code) worden
  gecontroleerd; andere tabellen worden niet nagebootst.
- **v2.0** (Among Us 3×, Vize 2×): per richting een lijn van `live.numbox` pads (de pad zelf
  meegeteld) met `Step Delay` per stap, en elke uitgestuurde noot loopt het kleurverloop af
  (Gradients: tot twaalf kleuren, `Time Between Colors` per stap, daarna uit). 8×8 laat alleen
  het speelveld door, 10×10 ook de randknoppen. Nagebootst voor de stand die de projecten
  gebruiken; diagonalen, Hold, Inverse, Gradients uit en de menustanden Second/Third worden
  niet nagebootst en blijven gemeld.
- **Iris erna.** In Virtual Riot en Vize staat een Iris direct achter de Resonator. De
  uitgestuurde noten starten dan de Iris-kleurreeks: een aangehouden reeks stopt bij het einde
  van de noot, een eenmalige loopt af tot de volgende noot op die pad. Zo'n Iris telt als
  "Iris (direct)". Met onbekende Iris-instellingen wordt de golf niet gemaakt (geen golf in een
  verkeerde kleur).

Gemeten met `--compat-report` (gesimuleerd, zonder hardware), tegen het rapport van Top Lights:

| Project | Lichtclips | Lichtgebeurtenissen | Iris niet nagebootst |
|---|---|---|---|
| Among Us Theme | 9 → 52 | 36 982 → 39 049 | – |
| Virtual Riot - Save Yourself | 138 → 298 | 50 440 → 69 632 | 19 → 8 |
| Vize - Stars | 51 → 185 | 69 892 → 74 660 | 4 → 1 |

Geen statuswijzigingen of achteruitgang in de andere projecten; 0 lampjes na Stop. De
overgebleven Iris-exemplaren zitten op andere routes (zie "Iris-routes"). Tests: 283 geslaagd,
3 genegeerd; nieuw onder meer `ripple_square_and_diamond_reach_every_pad_by_distance`,
`ripple_with_iris_plays_its_sequence_per_note`, `sweep_lines_take_the_saved_number_of_steps` en
`sweep_runs_the_gradient_on_every_note`. Niet nagemeten in Ableton en niet op de Launchpad
bekeken: kleur 127 zonder Iris, de volgorde bij gelijktijdige noot-uit en noot-aan, en het
gedrag van Iris bij een tweede noot op dezelfde pad zijn aannames.

## Iris-routes en Arpeggiator in lichtketens (omzetversie 28)

Na Resonator v1.0/v2.0 bleven 8 Iris in Virtual Riot en 1 in Vize over. Statisch uit de Live
Sets gelezen:

- **Virtual Riot.** Keten Pitch (−20) → Note Length (4352 ms) → Arpeggiator (22 ms, Gate 200%,
  Steps 7, Distance ±4, Repeats 15) → Note Length (400 ms) → rack met acht ketens op één
  toets elk (36, 40, …, 64), elk met een Arpeggiator (Steps 3, Distance +1, Repeats 1) → Iris.
  De eerste Arpeggiator loopt de kolom op of af, de tweede maakt per rij een lijn van vier pads;
  Iris kleurt elke noot.
- **Arpeggiator** (`notefx::Arpeggiator`) volgt nu noten in lichtketens en in racks met alleen
  notenbewerkingen: stijl Up/Down, vrije snelheid (ms), Gate als percentage van de Rate (Ableton-
  handleiding) en transpositie (eerst de oorspronkelijke toonhoogte, dan Steps keer Distance
  hoger, uit de handleiding). Aangenomen en niet gemeten: één Repeat = één doorgang door alle
  transposities (lichtprojecten gebruiken Repeats 1 met Steps 3 voor een lijn), een eigen patroon
  per binnenkomende noot, en een knop die tot het loslaten duurt als lang genoeg vastgehouden.
  Andere stijlen, gesynchroniseerde snelheid, Retrigger, Hold en toonladders blijven gemeld
  (Somebody: 8× stijl 7).
- **Iris op getimede noten.** Na een Arpeggiator of Note Length start elke noot-aan de
  Iris-kleurreeks (dezelfde regel als na een Resonator). Na de Iris mogen behalve vaste
  notenbewerkingen ook Depths-devices volgen; die zetten de Iris-lichten in hun laag (Vize).
- **Rapport.** Iris in een keten die uit staat of die de vaste ketenkiezer niet kiest, staat nu
  als "niet nodig" (4× in Virtual Riot, in dezelfde ketens als 35 Arpeggiators).

Gemeten met `--compat-report` (gesimuleerd): Iris niet nagebootst Virtual Riot 8 → 0, Vize
1 → 0; Arpeggiator in Virtual Riot 37× benaderd en 35× niet nodig. Lichtclips Virtual Riot
298 → 310, Vize 185 → 193; geen statuswijzigingen of achteruitgang, 0 lampjes na Stop.
Tests: 286 geslaagd, 3 genegeerd; nieuw `arpeggiator_transposes_one_note_into_a_line`,
`arpeggiator_stops_at_the_end_of_the_input_note`, `arpeggiator_plays_a_chord_up_or_down`.
Niet in Ableton nagemeten.

## Historische samenvatting bij commit 22d74a5

| Status | Aantal onderdelen |
|---|---|
| Gebouwd | 49 |
| Deels | 11 |
| Niet gebouwd | 21 |

## 1–4. Opzet, regels, onderzoek

| # | Onderdeel | Status | Getest | Wat ontbreekt |
|---|---|---|---|---|
| 2 | Bestaande code onderzocht, geen herschrijving van wat werkt | Gebouwd | Tests blijven groen (204) | – |
| 3 | REA-onderzoek gelezen en getoetst | Gebouwd | – | – |
| 4 | GitHub-repositories onderzocht (licentie, code) | Deels | Tien Git-repositories lokaal gekloond; gerichte broncontrole | Zie REPOSITORY_RESEARCH.md voor dekking en revisies |

## 5. Projectformaten

| Onderdeel | Status | Getest | Wat ontbreekt |
|---|---|---|---|
| Ableton `.als`, projectmap, ZIP | Gebouwd | 5 eigen projecten, gesimuleerd | – |
| Apollo `.approj` | Gebouwd | Alleen zelfgemaakte testbestanden | Geen echt Apollo-project getest |
| UniPad / UniPack (map, ZIP, `.uni`) | Gebouwd | Alleen zelfgemaakte testpacks | Geen echt pack getest; CP949-namen |
| Losse MIDI-bestanden | Deels | Tests | Alleen als lichtbestand in een project; los wordt geweigerd met uitleg |
| WAV, MP3, FLAC, OGG, AIFF | Gebouwd | Tests | – |
| `.amxd` (Max for Live) | Deels | Tests | Wordt nooit uitgevoerd (masterplan §23); bekende Kaskobi-devices worden uit hun opgeslagen instellingen nagebootst; los `.amxd` wordt geweigerd |
| Automatisch type, versie en structuur herkennen | Gebouwd | Tests | – |
| Niets stil weglaten | Gebouwd | Rapport per device, compat-rapport v46 | Per device welke knoppen geraakt worden, niet afgespeelde automatisering per lijn en ongebruikte MIDI-sporen met clips, instrumenten of lichtdevices (v46) |

## 6–7. Kaskobi- en Ableton-compatibiliteit

| Onderdeel | Status | Getest | Wat ontbreekt |
|---|---|---|---|
| Drum Rack, Instrument Rack, MIDI Effect Rack, geneste ketens | Gebouwd | Gesimuleerd | – |
| Simpler (start/eind, gate, trigger, lus, volume, aanslag, vaste transpositie) | Gebouwd | Gesimuleerd | Volledige warping en slices ontbreken |
| Sampler (multisample) | Niet gebouwd | – | Komt in de vijf projecten niet voor |
| Key zones, velocity zones, chain selectors | Gebouwd | Gesimuleerd | – |
| Choke-groepen, polyfonie | Gebouwd | Tests | – |
| Paginawissels (Page Switcher, Auto-Page, Wormhole, automatisering) | Gebouwd | Gesimuleerd | – |
| Macro's en geautomatiseerde ketenkiezers | Gebouwd | Tests + Carol | Andere macro-doelen dan de ketenkiezer niet |
| Automatiseringslijnen (overige) | Deels | Unittests, compat-rapport | Paginawissels, ketenkiezers (Select) en mastertempo gevolgd; overige lijnen geclassificeerd als niet nodig of elders gevolgd (v40); volume van audiosporen met tijdlijnclips (v46). Effectautomatisering en padspoorvolume open |
| Tempowijzigingen | Deels | Unittests `tempo::*`, compat-rapport v45 | Tempokaart uit de mastertempo-automatisering (v37); klanken, pagina's, stippen en lichtbestanden volgen hem in Automatisch/Leren (v45); Tempo Changer in een padketen bij vrij spelen en warpclips op de tempokaart (v46). Lopende klanken schuiven niet mee |
| Pitch | Deels | Import- en simulatietests | Vaste transpositie en ingangsbereik in ondersteunde lichtketens. Dynamische instellingen en audioketens staan open |
| Velocity | Deels | Import- en simulatietests | Vaste waarde op het tutorialspoor (gidskleur); in lichtketens en notenracks na een lichtbestand nagebootst (v34); 127 op de Mini MK3 "Niet nodig" (v38); Drive/Compand waar exact, Random als middenwaarde, vóór een Iris "Niet nodig" (v46). Drive/Compand tussen de uiteinden open |
| Chord, Scale | Deels | Import- en simulatietests | Vaste nootmapping in ondersteunde lichtketens. Aanslagfactoren van Chord, Fold en projecttoonladder bij Scale staan open |
| Arpeggiator, Note Length | Deels | Import- en simulatietests | Nagebootst in lichtketens en notenracks na een lichtbestand (v34/v35), Note Length vóór Twist (v40); niet tegen Ableton gemeten |
| Random | Deels | Import- en simulatietests | Vaste oplopende Alternate-instellingen voor ondersteunde racks |
| MIDI-kanaalfilter | Deels | Gesimuleerd | Andere kanalen tellen als "knipperen/pulseren" en worden vaste kleur |
| Audio-effecten: Limiter, EQ Eight, Utility (volume) | Gebouwd | Tests + gesimuleerd | Niet tegen Ableton-audio vergeleken |
| Andere audio-effecten (compressor, filter, galm) | Deels | Unittests, compat-rapport | Reverb en vaste Auto Filter vooraf in de klank (v31/v36), Compressor na het optellen (v40); uitgeschakelde effecten "Niet nodig"; sends/returns, Delay, groepseffecten en Saturator benaderd (v46). Glue, Chorus, Phaser e.d. met reden "Niet ondersteund" |
| Kaskobi: MIDI Launcher, MIDIext, MultiMIDI, Multi Effect | Gebouwd / benaderd | Gesimuleerd | Volgorde MultiMIDI/Multi Effect afgeleid uit projecten |
| Kaskobi: Resonator v3.0 (puls, lijn, kruis) | Deels | Gemeten in Ableton, gesimuleerd | Kleur en tempo benaderd; herhalen bij vasthouden niet |
| Kaskobi: Depths Mixer/Selector | Gebouwd | Tests + gesimuleerd | Afgeleid uit de patch, niet gemeten |
| Kaskobi: Resonator v3.0.1 | Deels | Statisch uit de patch, importregressie en simulatie met Bilewater (45 van 45) | Richtingen, ruit, cirkel, naar binnen, NoteOnLoop (Time/Hold) voor de hele golf, uit-golf (omzetversie 44) en ms-timing. Square, AutoStep, LPEdges, TriggerMode en referentiemeting staan open |
| Kaskobi: Grid Filter | Deels | Importregressie en statische patchinspectie | Vaste Filter-stand volgt de matrix. Vaste Toggle-stand verbruikt noten. Wisselen en bewerken tijdens afspelen staan open |
| Kaskobi: Iris | Deels | Import- en runtimetests | Paletstappen op oorspronkelijke of gerouteerde noten. Dynamische MIDI-apparaten en Ableton-referentiemetingen staan open |
| Kaskobi: Project Control | Deels | Import- en runtimetests, replay van vijf sets | Knoptriggers voor transportstop, licht- en tellerreset werken; Start en Toggle (v46). Spoorkeuze-trigger en transport bij afspeelgebeurtenissen "Niet nodig" met reden; Reset Tempo naar ander tempo ontbreekt |
| Device-register (nieuwe devices los toevoegen) | Gebouwd | Tests | – |

## 8. Lichtengine

| Onderdeel | Status | Getest | Wat ontbreekt |
|---|---|---|---|
| RGB en palet, per hardware | Gebouwd | Tests | – |
| Aanslag naar kleur | Gebouwd | Tests | – |
| Originele lichtbestanden op projecttempo | Gebouwd | Gesimuleerd | – |
| Lagen (Depths), gelijktijdige en overlappende effecten | Gebouwd | Tests | – |
| Fades, patronen, keyframes, lussen, vertragingen (Apollo) | Gebouwd | Tests | Pinch en lus-stand benaderd |
| Pulseren, knipperen (MIDI-kanalen) | Deels | Runtimetests | Kanaal 2 knipperen, kanaal 3 pulseren op het projecttempo (v24); pulsvorm benaderd, niet op hardware vergeleken |
| Rotatie, spiegelen, schalen | Deels | Tests | Alleen via Apollo (Flip, Rotate) en eigen liedjes |
| Licht bij loslaten, per pagina | Gebouwd | Tests | – |
| Lampjes uit na Stop, effect afbreken | Gebouwd | Gesimuleerd: 0 lampjes aan in alle 5 | – |
| Geen gegenereerd licht in plaats van het origineel | Gebouwd | – | – |

## 9. Launchpad-hardware

| Onderdeel | Status | Getest | Wat ontbreekt |
|---|---|---|---|
| Mini MK3 herkennen, poorten kiezen, Programmer-modus | Gebouwd | Op de Mini MK3 (gebruiker) | – |
| Noten, CC, SysEx, RGB-berichten, coördinaten, boven- en zijknoppen | Gebouwd | Op de Mini MK3 (gebruiker) | – |
| Opnieuw zoeken, lampjes resetten bij afsluiten | Gebouwd | – | Loskoppelen tijdens spelen niet apart getest |
| Helderheid | Gebouwd | – | – |
| Andere Launchpad-modellen | Deels | – | Code aanwezig, nooit aangesloten geweest |

## 10. Audio-engine

| Onderdeel | Status | Getest | Wat ontbreekt |
|---|---|---|---|
| Lage vertraging, gelijktijdig afspelen, mixen | Gebouwd | Op hardware door gebruiker ("werkt prima") | – |
| Volume per pad en master, voorladen, cache | Gebouwd | Tests | – |
| Start/eind, lussen, polyfonie, choke | Gebouwd | Tests | – |
| Audio-apparaat kiezen | Gebouwd | – | – |
| Buffergrootte instelbaar | Niet gebouwd | – | – |
| Golfvorm | Gebouwd | – | – |
| Vertraging gemeten (knop → geluid, MIDI → licht) | Niet gebouwd | – | Alleen de verwerkingstijd in de app wordt gemeten |

## 11–13. Muziek ontdekken, previews, bibliotheek

| Onderdeel | Status | Getest | Wat ontbreekt |
|---|---|---|---|
| Spotify / YouTube Music zoeken | Niet gebouwd | – | Geen netwerkcode in PadPlay |
| Previews van zoekresultaten | Niet gebouwd | – | – |
| MP3-conversie 192 kbps | Niet gebouwd | – | – |
| Lokale bibliotheek: map volgen, slepen, metadata, hoezen | Gebouwd | Tests | – |
| Zoeken, sorteren, favorieten, recent gespeeld | Gebouwd | Tests | – |
| Afspeellijsten | Niet gebouwd | – | – |
| Dubbele nummers herkennen | Deels | – | – |

## 14–17. Bibliotheken, licht voor liedjes, editor, formaat

| Onderdeel | Status | Getest | Wat ontbreekt |
|---|---|---|---|
| Muziek- en projectbibliotheek gescheiden | Gebouwd | – | – |
| Automatisch licht voor gewone liedjes (beat, BPM, secties, stems) | Deels | Tests | Licht volgt de analyse; geen live reactief licht op willekeurige audio |
| Editor voor eigen liedjes (Studio: licht, indeling, opnemen, drums, ongedaan maken) | Gebouwd | Tests | – |
| Editor voor geïmporteerde projecten | Niet gebouwd | – | Projecten zijn alleen af te spelen |
| Eigen, geversioneerd projectformaat met cache en omzetversie | Gebouwd | Tests | – |

## 18–20. Diagnose en testen

| Onderdeel | Status | Getest | Wat ontbreekt |
|---|---|---|---|
| Rapport per project (devices, samples, onderdelen) | Gebouwd | – | Plek in het project en getroffen pads nog niet per device |
| Batch-diagnose `--compat-report` (JSON + Markdown, oorzaken gegroepeerd, regressies) | Gebouwd | 5 projecten | – |
| Virtuele Launchpad | Gebouwd | Tests | – |
| Unit-, importer-, audio-, licht- en regressietests | Gebouwd | 204 tests | – |
| Golden-tests tegen Ableton of Apollo | Deels | Xenogenesis heeft tests voor uitgeschreven kleurreeksen uit Ableton | Gepaarde input- en uitvoeropname en geautomatiseerde vergelijking staan open |
| Tijdgestempelde replay en vergelijking | Deels | Virtuele trace, padnormalisatie en vergelijking van statische Mini MK3-referentiepakketten | Fysieke opnameproef, flash/pulse en Ableton- of Apollo-referentieopnamen |
| Hardware-test in de pijplijn | Niet gebouwd | – | – |
| Prestatiemetingen | Deels | Debug-build | Release-build, CPU en opstarttijd niet gemeten |

## 21–23. Interface, prestaties, beveiliging

| Onderdeel | Status | Getest | Wat ontbreekt |
|---|---|---|---|
| Schermen: Bibliotheek, Spelen, Studio, Projecten, Instellingen, Profielen | Gebouwd | – | – |
| Schermen Home, Discover, Now Playing | Niet gebouwd | – | – |
| Slepen om te importeren, verbindingsstatus, virtuele Launchpad, donker | Gebouwd | – | – |
| Zoeken en favorieten in de projectbibliotheek | Niet gebouwd | – | – |
| Offline werken, geen cloud | Gebouwd | – | – |
| ZIP-, XML- en padbeveiliging, geen code uitvoeren | Gebouwd | Tests | – |

## Gebruikersronde 6 december 2026 (zie OPDRACHT_UPGRADE.md)

Volledige lijst en volgorde staan in [OPDRACHT_UPGRADE.md](OPDRACHT_UPGRADE.md). Eerste deel van deze ronde
(geen omzetversie nodig, importuitvoer ongewijzigd):

| Punt | Wat | Bewijs |
|---|---|---|
| B1 staart/anker | Tekening met ankerpunt spiegelt naar de vrije kant als anders een deel buiten de Launchpad valt (optie, standaard aan). Bepaald per druk. | Test `a_trail_drawn_on_the_left_turns_toward_the_free_side` |
| B3 verticale knop | "Uit effect van de pad" op een eigen regel, zonder tekstomloop. | Gebouwd; niet visueel nagekeken in de app |
| C1 zoekbalk | Zoekbalk in Studio even hoog als de knoppen, tekst verticaal gecentreerd. | Gebouwd; niet visueel nagekeken in de app |
| D1 haperen | Stukjes zonder pad na de laatste druk klinken als één doorlopende stem in plaats van een herstart per stukje (een beeldje te laat). | Test `the_tail_after_the_last_pad_plays_as_one_voice`; niet beluisterd |
| F1 dubbel profiel | Een opname op een leeg profiel vult dat profiel in plaats van een extra "Versie 1" te maken. | Test `a_recording_fills_the_blank_profile_instead_of_adding_a_second` |

Tweede deel van deze ronde (details en bewijs in de afvinklijst van OPDRACHT_UPGRADE.md):

| Punt | Wat | Bewijs |
|---|---|---|
| D2 start bij eerste pad | Optie naast Aftellen; opname en liedje beginnen bij de eerste druk. | Unittest; niet visueel |
| B2 helderheid | Tekeningen niet meer geschaald met de aanslag en bovenop andere effecten. Gamma tussen scherm en LED niet gecorrigeerd. | Unittest; meting op de Mini MK3 open |
| B4 xenogenesis | Vorm "Armen naar de pad" met 13 presets. | Unittest; vergeleken met videoframes |
| B5 projectlichten | Presetfilter "Uit projecten": alle lichtclips uit de bibliotheek als tekeningen. | Unittests; 2529 lichten uit 16 projecten |
| E1/E2 Spelen | Doelen volgen onsets en secties met ritmepatronen; combo- en reekslichten (gegenereerd, alleen Spelen). | Unittest; niet gespeeld |
| C2 UI | Inklapbaar linkermenu en verschuifbare scheiding in Studio Licht, beide onthouden. | Gebouwd; niet visueel |

### Audio-effecten, omzetversie 31

| Onderdeel | Wat | Bewijs |
|---|---|---|
| Reverb in een padketen | `ReverbParams` uit Ableton's Reverb (galmtijd, voorvertraging, grootte, Dry/Wet, invoerfilter, high shelf, breedte); vooraf berekend in de klank met een eigen galmnetwerk (8 lijnen), de staart klinkt na het fragment. Geen vroege reflecties, chorus of Freeze; loslaten en afknijpen breken de staart af. | Tests `reverb_rings_out_for_about_its_decay_time`, `reverb_dry_wet_keeps_the_dry_sound`, `pad_reverb_and_nested_drum_racks_reach_the_sound`; alle 7 rack-Reverbs in het corpus (Among Us, Virtual Riot, Vize ×4) nu Benaderd; niet gemeten tegen Ableton |
| Drum Rack in een pad | De pad geeft zijn noot door aan de binnenste Drum Rack; een pad op "All Notes" laat elke noot door. | Test `all_notes_drum_pad_passes_through_to_the_inner_rack`; Vize: 263 i.p.v. 247 pads met geluid, Automatisch 1066 i.p.v. 788 gestarte klanken |
| Returns | In alle 16 sets staan alle sends op −70 dB: returneffecten worden als "Niet nodig (return)" gemeld in plaats van niet ondersteund. Hoorbare sends blijven niet nagebootst. | Corpus |
| Regressie | `target/v31-verified` tegen `target/v30-verified`, JY `target/v31-verified-jy` tegen `target/v30-verified-jy`: geen regressies (exitcode 0); statussen gelijk (12 van 16 Speelbaar, JY Gedeeltelijk). Gesimuleerd, geen hardware. | Rapporten |

### Omzetversie 32

| Onderdeel | Wat | Bewijs |
|---|---|---|
| Auto Filter in een padketen | Vaste laag- of hoogdoorlaat (geen LFO, envelop, drive, automatisering; Clean) als EQ-stappen vooraf in de klank: 12 dB = één stap, 24 dB = twee (Butterworth); frequentie uit de nootwaarde (69 = 440 Hz); resonantie benaderd. | Test `static_auto_filter_becomes_a_filter_in_the_sound`; Everybody Hates Me ×2 nu Benaderd; niet gemeten tegen Ableton |
| Uitgezette audio-effecten | Gemeld als "(uit) · Niet nodig" in plaats van niet ondersteund (Disciple: Compressor2). | Zelfde test |
| C2 categorieën | Open/dicht van uitklapbare categorieën blijft bewaard na herstarten (`Config.folds`). | Gebouwd; niet visueel |
| Studio-zoekbalk | Rij met vaste hoogte; stond sinds C1 midden in de kolom met de categorieknoppen onderaan (door de gebruiker gemeld). | Commit d77d2da |
| Regressie | `target/v32-verified` tegen v31 en `target/v32-verified-jy` tegen v31-jy: geen regressies (exitcode 0). Gesimuleerd. | Rapporten |

Bewust niet gedaan: de modale vensters (Licht tekenen, Licht-ontwerper) zijn niet verschuifbaar of vergrootbaar gemaakt; ze schalen al met het venster mee (tot 1160×800). Delay/CrossDelay en effecten op spoorniveau komen in geen van de 17 sets hoorbaar voor (alleen op returns met sends op −70 dB).

Nog open: echte parallelle sends/returns bij hoorbare sends, Delay/CrossDelay, Reverb op spoor- of groepniveau, automatisering van effecten, A3–A8 en de LED-gamma van B2.

## 25. Documentatie

| Document | Status |
|---|---|
| ARCHITECTURE, REPOSITORY_RESEARCH, COMPATIBILITY_MATRIX, SUPPORTED_DEVICES, PROJECT_FORMATS, LAUNCHPAD_HARDWARE, AUDIO_ENGINE, LIGHTING_ENGINE, MUSIC_PROVIDERS, SECURITY, TESTING, PERFORMANCE_BENCHMARKS, KNOWN_LIMITATIONS, THIRD_PARTY_LICENSES, IMPLEMENTATION_PROGRESS | Alle 15 aanwezig |

## Open gedragsvragen

De bestaande Xenogenesis-MIDI bevat gemeten kleurreeksen uit Ableton, beschreven in
[Xenogenesis LED-trace](research/padplay-compatibility/XENOGENESIS_LED_TRACE.md). De invoer is
daarbij niet afzonderlijk getijdstempeld. Voor v3.0.1 moet een geïsoleerde opname de aanvang,
de laatste kleurstap en het overlapgedrag nog bevestigen. Iris staat in Senorita ook achter
andere MIDI-processors en racks. Het huidige convertermodel geeft hun uitvoernoten en
loslaatgedrag alleen in de ondersteunde routes door aan Iris. Voor Project Control staan
een hardwarecontrole van de resetknop en een vergelijking met Ableton nog open.
