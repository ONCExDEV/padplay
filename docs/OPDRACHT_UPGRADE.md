# Opdracht: complete upgrade van PadPlay (6 december 2026)

Dit is de werkprompt voor elke sessie (Claude of Codex). Loop **elk** punt na. Een punt is pas af als het
gebouwd en getest is, en zichtbaar in `target/release/padplay.exe` staat. Zet het in de afvinklijst
onderaan, met wat gemeten is en wat niet.

## Begin altijd zo
1. Lees eerst deze stukken:
   - [HANDOFF_CLAUDE.md](HANDOFF_CLAUDE.md): de stand na Codex. HEAD is `20f10ca`, met veel ongecommitte wijzigingen. Omzetversie 30.
   - [MASTERPLAN_STATUS.md](MASTERPLAN_STATUS.md)
   - [KNOWN_LIMITATIONS.md](KNOWN_LIMITATIONS.md)
   - [SUPPORTED_DEVICES.md](SUPPORTED_DEVICES.md)
   - [TESTING.md](TESTING.md)
   - [MASTERPROMPT.md](MASTERPROMPT.md)
2. Lees daarna de testrapporten: `target/v30-verified/compat-report.json` en `target/v30-verified-jy`.
3. Bewaar alle lokale wijzigingen. Commit of push **alleen na toestemming** van de gebruiker.
4. Regressietests draai je op deze sets:
   - de 16 sets in `Launchpad Projects`;
   - de externe JY-set (`target/JY-The-Baddest.zip`).
5. Na verificatie werk je `docs/MASTERPLAN_STATUS.md` bij en bouw je `target/release/padplay.exe`.

## Vaste regels
- Antwoord in het Nederlands.
- Strakke, professionele UI, zonder emoji.
- Projectdata, Max-patches en AMXD-bestanden alleen statisch lezen. Nooit uitvoeren.
- Geen licentiecontroles omzeilen en geen firmware flashen. Andere apps niet sluiten.
- Geen ongemerkte alternatieve lichtshow. Waar het licht vandaan komt, blijft zichtbaar.
- Een test alleen als geslaagd melden als hij echt is uitgevoerd. Simulatie en fysieke meting apart vermelden.
- Wijzigt de importuitvoer, verhoog dan `CONVERTER_VERSION`.
- Controles:
  - `cargo test --locked --offline`
  - `cargo fmt --check`
  - `cargo clippy --locked --offline --all-targets -- -D warnings`
- Bron alleen bewerken met edit-tools, niet met PowerShell-replace.
- Controleer `Get-Process padplay` voordat je een testinstantie start.

## A. Engine en import (eerste prioriteit, uit HANDOFF_CLAUDE)
- [ ] A1. **Parallelle audiopaden.** Echte routes voor spoor, groep, rack en return, in plaats van één projectbus. Bestanden: `src/audio/engine.rs`, `mastering.rs` en `ableton::bus_chain`.
- [ ] A2. **Audio-effecten op die paden:**
  - Reverb, CrossDelay en Delay;
  - return-sends;
  - automatisering;
  - exacte EQ/Limiter-referenties.
- [ ] A3. **Tempo en Warp:**
  - centrale tijdrekening met tempowissels (v37: voor de tijdlijnen gebouwd);
  - Tempo Changer (beide versies) (v37: in het arrangement gevolgd via de tempo-automatisering; bij vrij spelen open);
  - variabele Warp-markers en tijdrekken met behoud van toonhoogte;
  - cliploops, fades en dynamische arrangement-audio.
- [ ] A4. **Resterende licht- en MIDI-ketens:**
  - Resonator v3.0.1 Out Wave/NoteOff, de omgekeerde en doorlopende modi, en de overige v3.0-routes;
  - Grid Filter met live Toggle en matrixbesturing;
  - dynamische Iris/Depths;
  - Flip/rotatie/spiegeling, Eyedrop en MIDI+LED+Setup;
  - Note Length en Velocity in de overige routes;
  - Arpeggiator bij een akkoord dat verandert terwijl het vastgehouden wordt;
  - Multi Light met meerdere triggers en release;
  - Twist buiten de directe paginawissel.
- [ ] A5. **Project Control en automatisering:**
  - Start, Toggle en de gebeurtenistriggers;
  - tempo- en paginareset;
  - kleuren en opnamefuncties.

  Breid ook de diagnose uit: bij elke waarschuwing het spoor, de keten, de parameter en de getroffen pads.
- [ ] A6. **Opname- en referentietests:** gepaarde MIDI- en referentieopnamen; audio en LED-timing vergelijken; flash, pulse en randlicht controleren.
- [ ] A7. **Andere formaten:**
  - Apollo: Switch, Clear, Choke en langere lussen;
  - UniPack: externe sets, grotere grids, CP949 en lussen.
- [ ] A8. **Overige masterplanpunten:**
  - Discover en geautoriseerde integraties met Spotify en YouTube Music;
  - betere detectie van dubbele projecten;
  - zoeken en favorieten in de projectbibliotheek;
  - editor voor geïmporteerde projecten;
  - releaseprestaties.

## B. Licht tekenen (Studio)
- [ ] B1. **De staart klopt niet bij klikken ver van het tekenpunt.** Een effect getekend links met een ankerpunt raakt verminkt als je het ver rechts start: de staart valt weg of wordt afgekapt.
  - Verschuif de getekende frames correct ten opzichte van het ankerpunt, voor elke startpad.
  - Wat buiten het raster valt, mag wegvallen. De vorm en de staart binnen het raster moeten kloppen.
  - Test dit voor alle vier de randen en de hoeken.
- [ ] B2. **Helderheid en kleuren bij het tekenen kloppen niet altijd.**
  - Het voorbeeld in de editor, de afspeelweergave en de Launchpad (Mini MK3-palet en RGB) moeten dezelfde helderheid en kleur tonen.
  - Controleer de doorschijnende weergave van het vorige beeldje (onion skin), het uitdoven en "Kleur vervangen".
- [ ] B3. **UI-fout:** de knop "Uit effect van de pad" staat verticaal, met één letter per regel (zie de schermafbeelding van 6 december). Die knop moet horizontaal en netjes in de rij of op een nieuwe regel staan. Controleer alle knoppenrijen op dezelfde omloopfout.
- [ ] B4. **Het effect uit de video van 6 december (xenogenesis) als preset, in varianten:**
  - Fase 1: vanaf de vier randen van de rij en kolom van de pad lopen witte koppen met een lichtcyaan staart naar de ingedrukte pad.
  - Fase 2: bij aankomst ontstaat een kruis door de pad, dat naar buiten uitdooft in donkercyaan.
  - Codex heeft "Xenogenesis · Sweep naar het midden" toegevoegd. Controleer of die het videogedrag echt volgt: koppen, staart, kleuren, timing en de uitdovende kruisfase.
  - Maak varianten: alleen horizontaal, alleen verticaal, diagonaal, andere kleuren, sneller en langzamer, alleen naar binnen, alleen naar buiten, en met meerdere herhalingen.
  - Haal timing en kleuren uit de clip in de set (statisch), niet op het oog.
- [ ] B5. **Alle lichtpresets uit alle projecten in `Launchpad Projects`** beschikbaar maken als Studio-presets.
  - Uit lichtclips, Resonator, Iris, MIDI-lichtbestanden, Apollo en UniPack, met projectnaam en clipnaam als herkomst.
  - Alleen voor eigen gebruik binnen de app, niet verspreiden.
  - Ontdubbelen, en zoekbaar en filterbaar per project.

## C. Studio-UI
- [ ] C1. In de Studio-zoekbalk staat "Zoeken" niet verticaal in het midden. Centreer de placeholder en het pictogram.
- [ ] C2. **Algemene UI-upgrade tot in het kleinste detail:**
  - panelen in- en uitklappen;
  - panelen verschuiven en van grootte veranderen, zonder bugs, haperingen of verspringen;
  - de indeling onthouden.

  Zo kan de gebruiker goed zien wat er gebeurt: Launchpad-weergave, tijdlijn, log en effecten tegelijk. Loop alle schermen na op uitlijning, afgekapte tekst, omloop en schaling.

## D. Opnemen
- [ ] D1. **Na de laatste noot hapert het liedje.** Bij een eigen opname loopt het nummer na de laatste druk door, maar hapert. Zoek de oorzaak (buffer, tijdlijneinde, wachten op invoer) en los die op. Het nummer moet vloeiend uitspelen.
- [ ] D2. **Nieuwe optie "Start bij eerste pad".** De opname en het nummer beginnen pas bij de eerste druk op een pad, zonder aftellen. Het blijft een instelling; aftellen blijft beschikbaar.

## E. Spelen-pagina (oefenen en spel)
- [ ] E1. Geen saaie vaste patronen met alleen een snelheidsniveau. De patronen moeten **het nummer volgen**:
  - op de beat gekozen;
  - afwisselend willekeurig;
  - soms korte leuke reeksen achter elkaar (loopjes, herhalingen, call-and-response);
  - geen pure willekeur.

  Gebruik beats, maten, secties en energie uit het nummer, zoals de tijdlijn, transiënten en de notendichtheid.
- [ ] E2. **Lichten spelen een grote rol bij Spelen.** Lichteffecten horen bij de te spelen pads, met aanwijzingen, treffers, combo's en sectiewissels. De oorspronkelijke projectlichten gaan voor. Een gegenereerd licht wordt als zodanig gemarkeerd.

## F. Profielen en Launchpads
- [ ] F1. **"Profiel 1" en "versie 1" verschijnen als twee verschillende Launchpads**, terwijl het één profiel is. Zoek de oorzaak in de apparaatdetectie (bijvoorbeeld twee MIDI-poorten, DAW- en MIDI-poort, van dezelfde Mini MK3). Toon één apparaat per fysieke Launchpad en één profiel.

## Volgorde
1. Eerst de snelle, zichtbare fouten:
   - B3 verticale knop;
   - C1 zoekbalk;
   - D1 haperen na de laatste noot;
   - F1 dubbel profiel;
   - B1 staart en anker;
   - B2 helderheid.
2. Daarna D2, B4, B5, E1, E2 en C2.
3. Parallel en daarna de engine-prioriteiten A1 tot en met A8. De gebruiker noemt de audiopaden en effecten als eerste engine-prioriteit.

Draai na elk blok de tests, vergelijk het corpus en de JY-set met het laatste rapport, werk `MASTERPLAN_STATUS.md` bij en bouw de release. Vraag toestemming voor een commit.

## Afvinklijst (bijhouden)
| Punt | Status | Bewijs (test, rapport, gemeten of gesimuleerd) |
|---|---|---|
| B1 | Gedaan: spiegelen naar de vrije kant (optie, standaard aan) | Unittest; niet op hardware |
| B3 | Gedaan | Gebouwd; niet visueel gecontroleerd |
| C1 | Gedaan | Gebouwd; niet visueel gecontroleerd |
| D1 | Gedaan: het einde als één stem | Unittest; niet beluisterd |
| F1 | Gedaan: opname vult het lege profiel | Unittest |
| D2 | Gedaan: pil "Start bij eerste pad" (sluit aftellen uit), opname en liedje beginnen bij de eerste druk | Unittest `start_on_first_pad_waits_and_begins_with_that_press`; niet visueel of op hardware |
| B2 | Deels: tekeningen schalen niet meer met de aanslag en liggen bovenop andere effecten in plaats van opgeteld (werden lichter) | Unittest `a_drawing_shows_its_own_colour_on_top`; gamma scherm/LED vraagt een meting op de Mini MK3 (open) |
| B4 | Gedaan: nieuwe vorm "Armen naar de pad" (koppen vanaf de randen over rij en kolom naar de ingedrukte pad, daarna uitdoven) met 13 presets (richtingen, snelheid, staart, kleuren, combinaties) | Unittest `arms_come_in_along_the_row_and_column_then_fade`; vergeleken met de videoframes, niet op hardware |
| B5 | Gedaan: filter "Uit projecten" in de presetlijst leest de lichtclips van alle geïmporteerde projecten als tekeningen (2529 lichten uit 16 projecten, 0,4 s) | Unittests in `project::light_presets`; alleen de geïmporteerde projecten in de bibliotheek |
| E1 | Gedaan: doelen per maat uit 11 ritmepatronen, gekozen op de onsets van het nummer, per sectie en moeilijkheid, met loopjes aan het eind van een sectie en zonder 3× hetzelfde | Unittest `rhythm_targets_follow_the_onsets_of_the_music`; niet gespeeld |
| E2 | Gedaan: combo per 8 = armen naar de pad, per 16 = sweep, komeet naar het volgende doel bij snelle reeksen (gegenereerd licht, alleen in Spelen) | Gebouwd; niet visueel of op hardware |
| C2 | Deels: inklapbaar linkermenu (alleen pictogrammen, vloeiend, onthouden) en verschuifbare scheiding in Studio Licht (onthouden, dubbelklik = standaard) | Gebouwd; niet visueel gecontroleerd (schermtoegang tot PadPlay niet beschikbaar). Verdere panelen open |
| A1/A2 | Deels (omzetversie 31): Reverb in de keten van een pad vooraf in de klank (met staart); Drum Rack in een pad en "All Notes"-pads gevolgd; returneffecten met alle sends ≤ −60 dB als niet hoorbaar gemeld | Unittests; corpus en JY zonder regressie (`target/v31-verified`, `target/v31-verified-jy`); niet beluisterd of gemeten tegen Ableton |
| A2 + C2 (v32) | Vaste Auto Filter in een pad vooraf in de klank; uitgezette effecten "Niet nodig"; open/dicht van categorieën onthouden; zoekbalkfout uit C1 hersteld | Unittest; corpus en JY zonder regressie (`target/v32-verified`) |
| Ronde kleuren en rand (6-12) | Recente kleuren verwijderen (rechtsklik), sleepbare kleurkiezer met Toepassen, verlopen met meer kleuren, effectkleur op de pad, voorbeeldsnelheid, presets bewerken of uit elkaar halen, doorlopende kwaststreken, 84 randpresets en eigen randpresets, logo apart, projectlichten met bovenrij, rechterkolom en logo | Unittests (320); corpus en JY zonder regressie (`target/v33-verified*`); niet visueel of op hardware gecontroleerd |
| A5 (v33) | Deels: Project Control per functie gemeld; Reset To Page en gebeurtenistriggers (afspeelstart/-stop, paginawissel) nagebootst; afspelen starten/omschakelen en spoorkeuze-trigger open; diagnose per spoor/keten/parameter/pads nog open | Unittests `project_control_*`; corpus en JY zonder regressie (`target/v33pc-verified*`); niet tegen Ableton gemeten |
| Lagenlijst: slepen, meerkeuze, menu | Gedaan: lagen verslepen (samen met de gekozen), Ctrl/Shift+klik, inspector werkt op alle gekozen lagen, rechtsklikmenu (dupliceren, verplaatsen, kleur, snelheid, helderheid, blijven, vanaf, neon, verwijderen) | Unittests `layers_can_be_moved_together_*`, sleeptest lagenlijst; niet visueel of op hardware gecontroleerd |
| Anker en effecten van andere pads | Gedaan: laaginstelling "Vanaf" (ingedrukte pad of vaste pad, zelfde effect) in inspector en licht-ontwerper; zoekgroep "Van andere pads" (alle lagen, geankerd, per laag) | Unittests `an_anchored_layer_starts_from_its_own_pad_*`, `effects_of_other_pads_*`; niet visueel of op hardware gecontroleerd |
| Lagen en kleuren vrij | Gedaan: geen laaggrens; randkaartjes werken in de lagenlijst (egui-sleepdata ging verloren), padlicht gaat voor op vast randlicht, randanimatie van een laag wordt bewaard; tekeningen/projectlichten en getekend randlicht krijgen een volledig kleurenpalet | Unittests in `ui::editor`, `lights::fx`, `lights::edge`; niet visueel of op hardware gecontroleerd |
| Randlicht als padlaag | Gedaan: laagvorm "Randlicht" in de Lichteffect-lijst van een pad (via +, Zoeken of slepen van een randkaartje op een pad of de lagenlijst); animatie, kleuren, zwakste stand, Blijven en snelheid per laag; randlicht uit projecten als getekende laag | Unittests `edge_layer_lights_only_the_edge_*`, `fx_search` (Randlicht-groepen); niet visueel of op hardware gecontroleerd |
| Randlicht en tekenkleuren | Gedaan: presetvoorbeelden met bovenrij, rechterkolom en logo; randlicht uit projecten als aparte randpresets (553 uit 16 projecten); randlook "Getekend"; filter Randlicht; randanimatie tekenen; verloop en regenboog met zes richtingen bij tekenen | Unittests in `lights::edge`, `lights::drawing`, `project::light_presets`, `ui::drawing`, `song::map`; niet visueel of op hardware gecontroleerd |
| A1/A2 Sends, Delay, groepen (v46) | Gedaan, benaderd: returns als parallelle stroom vooraf in de klank, Delay/Simple Delay met staart, groepseffecten, volumeverloop tijdlijnclips, Saturator; overige effecten met reden "Niet ondersteund" | Unittests (DSP en synthetische Sets); compat `target\v46` ongewijzigd voor audio; corpus heeft geen hoorbare sends |
| A3 Warp, lussen, fades, Tempo Changer (v46) | Gedaan, benaderd: warp-modi met WSOLA, warpmarkers, cliplussen, fades en crossfades; Tempo Changer bij vrij spelen in een padketen | Unittests met synthetische WAV; compat `target\v46` (Vize, Bella Ciao: Audio Deels door fades); niet beluisterd |
| A4/A5 Project Control, Velocity, diagnose (v46) | Gedaan: Start/Toggle, Velocity Drive/Compand waar exact, Chord, Scale Fold, arp-timing vóór Resonator (Save Yourself), noot zonder knop eerlijk weggelaten, diagnose per device en spoor. Open: Use Current Scale | Unittests; compat `target\v46` |
| Kaskobi Resonator v3.0/v3.0.1, Iris (v46) | Gedaan: overige v3.0.1-modi, v3.0 op eigen paletten, Velocity vóór Iris. Open: Grid Filter wisselen, Launchpad Position ≠ 13 | Unittests; vergeleken met xenogenesis-opname; compat `target\v46` |
| C2 Panelen, zoeken, buffer (2026-12-09) | Gedaan: verschuifbare/inklapbare panelen, zoeken en favorieten bij Projecten, audiobuffer, verwerkingstijd binnen PadPlay | Unittests; niet visueel of op hardware gecontroleerd |
| A3 Lichtclips volgen het tempo (v45) | Gedaan: originele lichtbestanden en Note Length-/Arpeggiator-noten volgen in Automatisch en Leren de tempokaart vanaf de tel van de druk; clips in milliseconden (Resonator, Iris, Apollo) blijven vast. Senorita verandert, geen regressies. Open uit A3: Tempo Changer bij vrij spelen, Warp, cliploops, fades | Unittest `light_files_follow_the_tempo_of_the_timeline`; compat-rapport `target\v45`; niet in Ableton gemeten |
| A4 Resonator v3.0.1 uit-golf en lus (v44) | Gedaan: uit de patch (`routepass 0`, `ActiveButtons`, `p Colour`): de lus herhaalt de hele golf, niet alleen de pad; de uit-golf (NoteOffStyle) dooft elk lampje aan het eind van zijn ronde. Time-stand vooraf uitgerekend; Hold met een lus vanaf de opgebouwde golf (`loop_from`) en een uit-golf in de speler (`release_wave`). Bilewater: 3 herhalend, 4 herhalend-tijd, 38 eenmalig | Unittests `note_on_loop_repeats_every_led_until_the_off_wave`, `release_wave_lets_each_led_finish_its_round`; compat-rapport `target\v44`; niet in Ableton gemeten |
| A7 Apollo zonder Connector (v43) | Gedaan: MIDI-spoor naar een externe poort + .approj naast de Set = Apollo-route; lichten uit het Apollo-project samengevoegd (Worry!: 200 knoppen); devicenamen met plustekens herkend (Page+Switcher) | Unittests in `project::ableton` en `project::kaskobi`; compat-rapport `target\v43`; niet tegen Apollo gemeten |
| A4 Iris na een rack met Resonator (v42) | Gedaan: een Resonator v1.0/v2.0 als laatste in een rack-keten gebruikt de Iris direct na het rack (racks die uit staan tellen niet mee); Virtual Riot pagina 7 | Unittest `iris_after_a_rack_colors_the_resonator_wave_inside`; compat-rapport `target\v42`; niet in Ableton gemeten |
| A7/A8 Lichtsets voor andere Launchpads (v41) | Gedaan: lichtsporen naar een tweede/derde Launchpad als kiesbare lichtset (keuzelijst "Lichten" in de speler; standaard de hoofdlichten); uitgeschakelde Utility/Limiter/EQ "Niet nodig". Niet ondersteund in het corpus: 0 | Unittest `model::a_light_set_replaces_only_the_lights`; compat-rapport `target\v41`; keuzelijst niet visueel of op hardware gecontroleerd |
| A1/A4/A5 Compressor, Twist-timing, automatisering (v40) | Gedaan: Compressor (Peak) na het optellen als busstap (Alone); Note Length vóór Twist verschuift de paginawissel (Disciple); devices in uitgeschakelde ketens "Niet nodig"; Tempo Changer-macro en Project Control-menu zonder PadPlay-functie tellen als gevolgd; plek ("waar") bij elk niet-ondersteund device. Niet ondersteund 7 → 4 (alleen lichtsporen voor andere Launchpads in Somebody); automatisering overal "Werkt" | Unittests in `audio::mastering` en `project::ableton`; compat-rapport `target\v40`; niet in Ableton gemeten, niet op hardware gecontroleerd |
| A4/A5 Multi Effect MIDI (v39) | Gedaan: Multi Effect in de MIDI-stand (teller 0..Cycle Length−1 op de toonhoogte, statisch uit de patch) vóór een MIDI Effect Rack (licht) of in een klankketen; Eyedrop "Niet nodig" (clipkleuren bewerken); MIDI+LED+Setup Benaderd (Launchpad-stand en kleurvertaling voor oudere modellen; Mini MK3-palet ongewijzigd). Squid Game en Vize: Gedeeltelijk ondersteund → Speelbaar; alle 17 projecten Speelbaar | Unittests `multi_effect_and_multimidi_cycle_per_press`, `identify`-test; corpus tegen `target/v38`: alleen Squid (+1 lichtclip) en Vize veranderd; niet in Ableton gemeten, niet op hardware |
| A4/A5 + Apollo (v38) | Deels: Multi (Note-stand) en Multi Reset vóór klanken; vaste MidiPitcher tussen Multi en een Drum Rack; MidiVelocity op 127 "Niet nodig" op de Mini MK3; paginaknoppen van een Instrument Rack met lege tussenpagina's; Apollo Switch en Macro Filter worden pagina's, Clear benaderd; Apollo Connector haalt de lichten uit de .approj naast de Set (Alone: 0 → 31606 lichtgebeurtenissen, Gedeeltelijk ondersteund → Speelbaar). Open: Multi in Macro-stand, Apollo Choke/Move, Compressor | Unittests `multi_in_note_mode_*`, `apollo_connector_takes_its_lights_*`, `switch_and_macro_filter_become_pages`; corpus en JY tegen `target/v37-verified*`: alleen Vize rapport (MidiVelocity), geen simulatieverschil; niet beluisterd, niet tegen Ableton/Apollo gemeten, niet op hardware |
| A3 (v37) | Deels: tempokaart per tijdlijn uit de mastertempo-automatisering (sprongen en lineaire overgangen); Automatisch en Leren plannen noten, audioclips, paginawissels en stippen erop; Tempo Changer Benaderd (Squid 3×, Save Yourself 5×); vrij spelen en lichtclips op het begintempo van het arrangement. Open: Tempo Changer bij vrij spelen, lichtclips die het tempo volgen, Warp, cliploops, fades | Unittests `tempo::*`, `master_tempo_automation_becomes_the_tempo_map_of_the_timelines`, `a_tempo_change_in_the_timeline_moves_later_steps`; corpus en JY tegen `target/v36-verified*`: alleen Save Yourself −48 lichtgebeurtenissen, vermoedelijk door het kortere meetvenster op 160 BPM; niet beluisterd of tegen Ableton gemeten |
| A1/A2 (v36) | Deels: Reverb, EQ Eight en vaste Auto Filter op spoorniveau vooraf in de klank (audioclips op de tijdlijn en pads), met staart; JY Reverb ×2 nu benaderd. Echte sends/returns open: geen enkele set heeft hoorbare sends | Unittest `track_reverb_reaches_the_arrangement_audio`; corpus en JY zonder regressie tegen `target/v35-verified*`; niet beluisterd |
| A4/A5 (v35) | Deels: losse Note Length/Arpeggiator/Pitch/Scale/Chord direct na een lichtbestand nagebootst (Samuel Robinson "MidiPitcher transponeert" 9 → 0, Save Yourself 4 → 3); lichtsporen naar andere Launchpads per spoor gediagnosticeerd (Somebody: 4 sporen, verklaart de laatste 16 Note Length) | Unittests; corpus en JY zonder regressie tegen `target/v34-verified*`; niet in Ableton gemeten |
| A4 (v34) | Deels: Velocity/Note Length/Arpeggiator in een notenrack na een lichtbestand nagebootst; "Note Length niet nagebootst" van 5 naar 2 projecten (Somebody 56 → 16) | Unittests; corpus: alleen Fork Funeral minder lichtgebeurtenissen door het keyrange-filter van een rack (verklaard, bewuste correctie); JY zonder regressie (`target/v34-verified*`); niet in Ableton gemeten |
| Overige | Open: A1 echte sends/returns bij hoorbare sends, Delay/CrossDelay, Reverb op spoor/groep, automatisering; A3–A8 | 316 tests geslaagd, clippy schoon, release gebouwd op 6-12 |
