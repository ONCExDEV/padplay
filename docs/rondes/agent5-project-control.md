# Agent 5: Project Control, Velocity/Chord/Scale, Resonator-timing, diagnose

Branch `agent/5` (vanaf main 33a4f75). `CONVERTER_VERSION` niet verhoogd.

## 1. Project Control (Kaskobi)

Statisch gelezen uit de patch (5 versies in het corpus, zelfde transportblok):

- Transportblok: `live.text[8]` aan, `umenu[1]` Play Mode 0 = Start (`start_playing`),
  1 = Stop (`stop_playing`), 2 = Toggle (`is_playing` → 0/1).
- Triggermenu's: de patch gebruikt voor alle menu's dezelfde `sel 0..4`: 0 = bij afspelen
  starten, 1 = bij stoppen, 2 = beide, 3 = paginawissel, 4 = spoorkeuze; noten/CC daarna.
  `project_control_trigger` volgt dat nu voor elk menu (ook het menu met offset 2).
- Nieuw in PadPlay: `start_transport` en `toggle_transport` (knop start Automatisch zonder
  aftellen, of wisselt start/stop). Alleen als er een Uitvoering- of Tutorial-tijdlijn is.
- Niet uitvoerbaar en zo gemeld (Niet nodig, met reden): trigger "bij spoorkeuze" (bestaat
  niet in PadPlay); transportactie die op afspelen start/stop zelf reageert (zou het afspelen
  direct omkeren).
- Reset Tempo (`live.text[31]`, tempo `live.dial[2]`): gelijk aan het projecttempo → Niet nodig;
  anders gemeld als ontbrekend (PadPlay verandert het tempo niet vanaf een knop).
- Corpus: geen enkel project gebruikt Start, Toggle, spoorkeuze of Reset Tempo; het gedrag is
  dus alleen met unit-tests bewezen (`project_control_transport_menu_follows_the_patch_selectors`,
  `project_control_start_and_toggle_follow_the_transport`).

## 2. Velocity, Chord, Scale

- Velocity Random: deterministisch benaderd met het midden van het bereik; gemeld als
  "MidiVelocity (licht, benaderd)".
- Drive/Compand: de curve zelf is niet gedocumenteerd. PadPlay rekent alleen exact waar de
  curve vastligt (begin en eind van het bereik, Out Hi = Out Lo, Clip-modus). Valt een noot
  daartussen, dan wordt het device niet statisch toegepast (zelfde gedrag als vroeger).
  Corpus: alleen Vize heeft Drive=1 met Out 127/127, dat blijft exact.
- Chord: snelheidsfactoren per noot (1–200 %, afgerond, begrensd 1–127).
- Scale Fold: noten die meer dan 6 halve tonen verschuiven, gaan een octaaf terug (handleiding:
  C3 → A3 wordt A2). Use Current Scale (toonladder uit de clip) wordt niet geraden en blijft
  niet statisch; geen corpusproject gebruikt het.

## 3. Virtual Riot - Save Yourself, pagina 7: Arpeggiator vóór Resonator

De Resonator startte alle golven bij indrukken. Nu start elke golf op de tel van zijn noot uit
de Arpeggiator/Note Length ervoor: een vertraagde kopie van de golfclip ("(+N tikken)").
Golven waarvan de noot pas bij loslaten komt, of die herhalen, blijven bij indrukken starten en
worden geteld in een Info-melding. Save Yourself: 53 golven op tijd, 0 bij indrukken.
Lichtclips 315 → 360 en lichtgebeurtenissen 74010 → 75554 komen hiervan (kopieën per tijdstip).

## 4. Save Yourself: lichtnoot zonder knop

Oorzaak: clip "Resonator v1.0 40 (rack)" op pagina 7, knop 36. De golfnoten gaan door een rack
met MidiPitchers per toetszone (0–62: −12, 63–103: −40, 104–127: +19); noot 106 wordt 125.
Noot 125 bestaat niet op een Launchpad (ook niet in de MIDI+LED-setup, die 124–127 alleen voor
Push gebruikt). Keuze: weglaten en melden (Info), niet op een andere knop leggen.
`led_notes_without_pad` 1 → 0; de melding noemt 6 weggelaten lichtnoten op noot 125.

## 5. Diagnose

- Plek van een device (`place`) noemt nu welke knoppen de omringende toetszones raken
  (" → 4 knop(pen), noot 40–43", " → geen knop op de Launchpad", " → alle knoppen").
  Rapportformaat ongewijzigd (zelfde velden, langere tekst).
- Niet afgespeelde automatisering: per lijn parameter, device en plek (Waarschuwing,
  maximaal 12 lijnen + aantal).
- MIDI-sporen met clips, instrumenten of lichtdevices die PadPlay niet volgt: naam, MIDI-in/uit,
  aantal instrumenten, lichtdevices, andere devices en clips (Waarschuwing). Sporen met alleen
  hulpdevices (Main IN/OUT, Device Setup) staan al per device in het rapport en worden hier
  niet herhaald.

## Compat (tegen v45)

Geen regressies; 18 van 18 Speelbaar.

- Save Yourself: lichtclips 315 → 360, lichtgebeurtenissen 74010 → 75554 (punt 3),
  `led_notes_without_pad` 1 → 0 (punt 4); lichtregel "2 → 7 lichtclips door een notenrack"
  (de vertraagde rackkopieën). Nieuwe waarschuwing: spoor "Tempo Adjust" doet niet mee.
- Nieuwe waarschuwing "MIDI-sporen doen niet mee" in Disciple, Bella Ciao (Production-sporen
  naar een Launchpad Pro), Squid Game (Main IN met clip), Somebody (o.a. "Lights LM" met een
  lichtdevice), Vize (Lights Production, uit). Geen status- of tellerwijziging.

## Niet bewezen

- Start/Toggle/spoorkeuze/Reset Tempo: geen corpusgebruik, niet in Ableton nagemeten.
- Drive/Compand tussen de uiteinden en Use Current Scale: niet nagebootst.
- Resonator-timing: tijden komen uit de bestaande notenbewerking (Arpeggiator/Note Length);
  niet tegen een Ableton-opname gemeten.
