# Compatibiliteitsmatrix

Gemeten op 2026-12-05 met `padplay --compat-report` op 5 lokale projecten (Bilewater, Carol of the
BASS, Dash, Senorita, xenogenesis). **Alles gesimuleerd, niet op hardware.** De projecten zelf worden
niet meegeleverd.

## Resultaat per project

| Project | Status | Pagina's | Knoppen ingedrukt | Stil | Lampjes na Stop | Automatisch: noten zonder knop |
|---|---|---|---|---|---|---|
| Bilewater | Speelbaar | 7 | 226 | 0 | 0 | 0 |
| Carol of the BASS | Speelbaar | 6 | 318 | 0 | 0 | 0 |
| Dash | Speelbaar | 5 | 219 | 0 | 0 | 0 |
| Senorita | Speelbaar | 5 | 186 | 0 | 0 | 0 (1 druk op een lege pad, zie onder) |
| xenogenesis | Speelbaar | 3 | 144 | 0 | 0 | 0 (1 druk op een lege pad, zie onder) |

**Lege pads (onderzocht 2026-12-05).** In Senorita (pagina 3, noot 38) en xenogenesis (pagina 2,
noot 49) drukt het arrangement één keer op een pad die in de Live Set bestaat maar leeg is:
- Senorita: een Instrument Rack zonder Simpler.
- xenogenesis: een Simpler zonder sample.

In Ableton is die druk dus ook stil. PadPlay legt zulke pads vast (`Project.empty_pads`), en de
diagnose telt ze apart in plaats van als indelingsfout. Regressietests: `empty_pads_are_remembered`
en `simulation_on_a_small_project`.

"Stil" = knoppen die bij indrukken geen geluid en geen licht geven. "Speelbaar" betekent dat er geen
blokkerende oorzaak is; het betekent niet dat alles klinkt en oplicht als in Ableton.

**Bangarang (omzetversie 49, 2026-12-16).** Twee dingen die eerder ontbraken:
- Een MIDI-spoor dat rechtstreeks naar een Launchpad stuurt en alleen Ableton's eigen
  MIDI-effecten heeft (Chord, Pitch, Arpeggiator, Velocity, Note Length in racks), telt nu als
  lichtspoor, ook zonder Max-devices en zonder de naam "Lights Channel".
- Een macro van de Drum Rack die via de macro's van de Instrument Racks in de pads de
  ketenkiezers stuurt, is de paginakeuze: elke waarde is een pagina, en de automatisering ervan
  zijn de paginawissels.

Resultaat (gesimuleerd): van 1 pagina, 14 knoppen en 0 lichtgebeurtenissen naar 5 pagina's,
126 knoppen, 131 klanken en 2076 lichtgebeurtenissen. Eén knop (pagina 3, noot 89) is bij de eerste
druk stil: een MIDI Random met 4 keuzes voor een rack met 3 samples, dus ook in Ableton één keer
op de vier stil. De andere 28 lokale projecten gaven exact dezelfde uitkomst als met v0.3.27.

## Gedeelde oorzaken (meest geraakte eerst)

| Oorzaak | Projecten | Gevolg |
|---|---|---|
| Audio-effecten werken deels | 5 | Limiter en EQ Eight nagebootst (zie onder); niet tegen Ableton vergeleken. |
| Limiter benaderd | 5 | Begrenzer met vooruitkijken op spoor, groep en master; automatische release benaderd. |
| EQ Eight benaderd | 1 | Bilewater: low cut 48 dB + high shelf op de "Sample"-pads, vooraf toegepast. |
| Project Control niet nagebootst | 5 | Kaskobi-bediening; geen invloed op klank of licht gevonden. |
| RGB-lichteffecten deels | 4 | Een deel van de RGB-lichten speelt met paletkleuren. |
| Depths Mixer / Selector benaderd | 3 | Lagen nagebootst (per kanaal en noot de bovenste laag); gedrag afgeleid uit de patch, niet gemeten in Ableton. |
| Automatisering deels | 1 | xenogenesis: één lijn op Project Control (niet nagebootst). Paginawissels en geautomatiseerde ketenkiezers worden gevolgd; sinds omzetversie 23 per spoor (lichtspoor met een eigen lijn volgt die in Automatisch, niet in Ableton nagemeten). Zie [masterplan](MASTERPLAN_STATUS.md#paginastand-per-spoor-omzetversie-23). |
| Multi Effect benaderd | 2 | Round-robin nagebootst, overige opties niet. |
| Resonator v3.0 (kruis/lijn/puls) benaderd | 1–2 | Vormen nagebootst uit metingen in Ableton. |
| Resonator v3.0.1 benaderd | 1 (Bilewater, 45 van 45) | Vormen, richting, lus en tijden statisch uit de patch afgeleid (omzetversie 25); niet gemeten in Ableton. |
| Iris, Grid Filter, MidiChord, MidiScale, MidiPitcher (transponeert) | 1 elk | Niet nagebootst. |
| MidiVelocity (xenogenesis, lichtspoor) | 1 | Sinds omzetversie 22 benaderd: pad 69 op pagina 3 krijgt aanslag 126 (kleur 126) zolang hij vastgehouden wordt. Bereikomrekening niet gemeten in Ableton. Zie [masterplan](MASTERPLAN_STATUS.md#velocity-en-note-length-in-lichtketens-omzetversie-22). |

## Opgelost in deze ronde

- **Automatisering van ketenkiezers (Carol of the BASS).** De vier lijnen die "niet gevolgd" werden,
  zitten op macro 1 van geneste Instrument Racks op pagina 6 (pads 40, 41, 42, 49). Vóór elk rack
  staat een Multi Effect. Elke wissel in de lijn valt 0,03–0,05 tel ná een druk op die pad: het zijn
  opnames van het Multi Effect dat na elke druk doorschakelt. PadPlay bootst dat al na (druk 1
  keten 0, druk 2 keten 1), en dat klopt met de lijn. Het rapport telt ze nu als gevolgd.
  Daarnaast volgt PadPlay nu een geautomatiseerde ketenkiezer zonder Multi Effect (`Action::Select`):
  bij een druk telt de waarde van de lijn op die tel van de tijdlijn, bij vrij spelen de beginwaarde.
  In de vijf projecten komt dat niet voor; het is alleen met tests gedekt.
- **MidiChord, MidiScale en MidiPitcher (Senorita) bewust niet gebouwd.** Ze staan allemaal ná Iris
  in de lichtketen en bewerken dus Iris-uitvoer. Zolang Iris niet wordt nagebootst, verandert
  nabootsen ervan niets aan het beeld.

- **Depths-lichtlagen (Bilewater, Carol of the BASS, xenogenesis).** Eerst won de laatst gezette
  kleur. Nu krijgt elk licht dat door een Depths Selector loopt zijn kanaal en laag (-3..3), en licht
  dat rechtstreeks een Depths Mixer binnenkomt laag 0 van diens kanaal. De speler houdt per kanaal en
  noot zeven lagen bij en toont de bovenste die aan staat. Gaat een hogere laag uit, dan komt de
  lagere terug. Gemeten (gesimuleerd): Carol 64 van 214 lichtclips in een laag, xenogenesis 79 van
  125, Bilewater 22 van 99. In Bilewater zitten de meeste Selectors achter Resonator v3.0.1, die toen nog
  niet werd nagebootst; daar veranderde dus weinig (sinds omzetversie 25 wel nagebootst, zie
  MASTERPLAN_STATUS). Het gedrag is afgeleid uit de opbouw van de patches
  (alleen gelezen, niet uitgevoerd) en niet tegen Ableton of een echte Launchpad vergeleken. Niet
  nagebootst: het wissen van alle lagen als een Selector-instelling verandert.

- **Audio na het optellen (alle 5 projecten).** Eerst werd alleen de Gain van de Limiter van het
  audiospoor als versterking in de klanken gezet. Daardoor:
  - werd er niet begrensd;
  - stond de spoorfader op de verkeerde plek (vóór in plaats van na de Limiter);
  - telden de groep-Limiter van Senorita (+3 dB) en de master niet mee.

  Nu volgt PadPlay de keten spoor → groep → master met echte begrenzers (`Project.bus`).
  Hermeting: geen regressies; alle 5 Speelbaar. Regressietest:
  `limiters_eq_and_utility_follow_ableton_order`.
- **EQ Eight (Bilewater, 6×)** wordt toegepast in plaats van genegeerd.
- **Utility** met alleen volume (alle 6 in Bilewater) heet nu "Nagebootst".

- **MidiVelocity met vaste uitkomst op het tutorialspoor** (Dash: Out Low = Out Hi = 57). Dat is de
  gidskleur van de tutorial; PadPlay gebruikte daar eerst de standaardkleur. Nu: gidskleur 57,
  device "Nagebootst". Regressietest: `fixed_velocity_on_tutorial_sets_guide_color`.
- Kopieën als "Project Control-1" vallen nu onder dezelfde oorzaak als "Project Control".

## Formaten

Zie [PROJECT_FORMATS.md](PROJECT_FORMATS.md).
