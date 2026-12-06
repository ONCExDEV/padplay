# Ableton- en Kaskobi-devices

De register-logica staat in `src/project/ableton.rs` (Ableton-devices) en `src/project/kaskobi.rs`
(Max for Live-devices, herkend aan naam en opgeslagen parameters; ze worden nooit uitgevoerd).
Elk device komt in het projectrapport met een van deze niveaus:

- **Nagebootst** – gedrag zoals in Ableton (voor zover getest).
- **Benaderd** – het belangrijkste deel; afwijkingen staan in de notitie.
- **Niet nodig** – heeft in deze opstelling geen hoorbaar of zichtbaar effect.
- **Niet nagebootst** – herkend, maar het effect ontbreekt.
- **Onbekend** – niet herkend.

## Ableton-eigen devices

| Device | Niveau | Notitie |
|---|---|---|
| Simpler | Nagebootst | Klank per pad (start/eind, volume, gate). |
| Drum Rack, Instrument/MIDI/Audio Effect Rack | Nagebootst | Pagina's en pads, ketenkiezer. |
| Utility (StereoGain) | Benaderd | Alleen volume. |
| Limiter | Benaderd | Versterking; begrenzing door PadPlay. |
| EQ Eight | Benaderd | Bekende filtertypes in stereo; L/R- en M/S-stand ontbreken. |
| Pitch (MidiPitcher) | Benaderd | Vaste positieve en negatieve transpositie en notenbereik in ondersteunde lichtketens. De oorspronkelijke noot bepaalt of Pitch hem doorlaat. |
| Random (MidiRandom) | Benaderd / Niet nagebootst | Oplopende Alternate-stand, Chance 100%, Scale 1, 2–24 keuzes vóór ondersteunde racks. Andere modi, parameterautomatisering en geneste varianten blijven open. |
| Velocity (MidiVelocity) | Nagebootst / Niet nagebootst | Nagebootst als vaste uitkomst (Fixed, of Clip met Out Low = Out Hi, Random 0) op het tutorialspoor: die waarde wordt de gidskleur. Elke andere instelling: niet nagebootst. |
| Chord, Scale | Benaderd | Chord met ongewijzigde aanslag per interval en Scale met vaste opgeslagen matrix, zonder Fold of projecttoonladder. In ondersteunde lichtketens. |
| Arpeggiator | Benaderd / Niet nagebootst | In lichtketens: stijl Up/Down, vrije snelheid, Gate en transpositie (lijnen en golven). Eén Repeat = één doorgang door alle transposities aangenomen. Andere stijlen, sync, Retrigger, Hold en toonladders: niet nagebootst. |
| Note Length en overige | Niet nagebootst | |

## Kaskobi / Max for Live (selectie)

| Device | Niveau |
|---|---|
| MIDI Manager | Herkend (bron van het project) |
| MIDI Launcher (Lite) | Nagebootst (lichtclips) |
| Lightweight | Benaderd voor het opgeslagen MIDI-bestand en gedeelde lichtgroepen. Aanslagfilter en exacte timing staan open. |
| LaunchpadLights MIDIFire 1.0b | Benaderd voor het bekende profiel met één lichtbestand, neutrale kleuren en remix uit |
| Page Switcher, Auto-Page | Nagebootst |
| Set Notes | Nagebootst (gidskleur) |
| Multi Effect, MultiMIDI 4.0 | Benaderd (round-robin) |
| Resonator v3.0 (puls, lijn, kruis) | Benaderd (vormen gemeten in Ableton) |
| Resonator v3.0.1 | Benaderd voor eenmalige gesynchroniseerde pulsen, richtingen en ruiten |
| Resonator v1.0 | Benaderd: losse richtingen, vierkant en ruit, met opgeslagen vertraging, notenlengte en randknoppen; aanslag 127, of de kleurreeks van een Iris direct erna. Statisch uit de patch afgeleid, niet gemeten |
| Resonator v2.0 | Benaderd voor menu "First", zonder Inverse, "Time", Gradients aan, losse richtingen links/rechts/omhoog/omlaag, 8×8 en 10×10; eventueel met een Iris erna. Diagonalen, Hold, Inverse, Gradients uit en de andere menustanden blijven gemeld |
| Grid Filter | Vaste Filter-stand voor MIDI-noten in lichtketens, ook na een Iris-reeks. Toggle en overige routes ontbreken |
| Iris | Benaderd voor eenmalige en aangehouden reeksen, ook in lichtketens met statische Pitch, Scale en Chord, na een Resonator v1.0/v2.0, na Arpeggiator/Note Length (elke noot start de reeks) en gevolgd door Depths. Overige routes blijven gemeld |
| Depths Mixer / Selector | Benaderd (lagen nagebootst, afgeleid uit de patch, niet gemeten) |
| Top Lights (ook TopLights2.x) | Nagebootst: noten 28–35 komen op de bovenste rij (de patch maakt er CC 91–98 van), noten 36–123 gaan ongewijzigd door. Statisch uit de patch gelezen (`split 36 123`, `+ 63`) |
| Project Control | Niet nagebootst |

De volledige lijst met notities staat in `kaskobi.rs` (`adapter`).

## Apollo Studio-devices

| Device | Niveau | Notitie |
|---|---|---|
| Key Filter, Delay, Paint, Group, Flip, Rotate, Layer Filter, Preview, Refresh, Loop | Nagebootst | |
| Hold | Nagebootst | Alle standen, ook loslaten en "minimaal". |
| Pattern | Nagebootst / Benaderd | Frames, herhalingen, grondtoon, oneindig. Benaderd: pinch (tijdsvervorming) en de lus-stand (stopt bij loslaten, uiterlijk na 30 s). |
| Multi | Nagebootst / Benaderd | Vooruit, achteruit en per knop. Willekeurig wordt een vaste volgorde. De teller is per knop, niet gedeeld. |
| Output | Nagebootst | Alleen naar dezelfde Launchpad. |
| Fade | Benaderd | 60 stappen per seconde; andere curves dan lineair benaderd. |
| Choke | Benaderd | Andere knoppen in dezelfde groep worden niet afgekapt. |
| Layer | Benaderd | De laatste kleur wint; mengmodi genegeerd. |
| Copy, Move | Benaderd | Verschuivingsregels aangenomen; Copy-animatie wordt "alle kopieën tegelijk". |
| Tone, Color Filter | Benaderd | Volgorde van de instellingen aangenomen. |
| Macro Filter | Benaderd | Beginwaarde van de macro. |
| Switch, Clear | Niet nagebootst | Macro's wisselen en wissen worden niet gevolgd. |
