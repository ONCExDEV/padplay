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
| EQ Eight | Niet nagebootst | |
| Pitch (MidiPitcher) | Niet nodig / Niet nagebootst | Pitch 0 over het hele bereik is alleen een notenfilter; anders niet nagebootst. |
| Velocity (MidiVelocity) | Nagebootst / Niet nagebootst | Nagebootst als vaste uitkomst (Fixed, of Clip met Out Low = Out Hi, Random 0) op het tutorialspoor: die waarde wordt de gidskleur. Elke andere instelling: niet nagebootst. |
| Chord, Scale, overige | Niet nagebootst | |

## Kaskobi / Max for Live (selectie)

| Device | Niveau |
|---|---|
| MIDI Manager | Herkend (bron van het project) |
| MIDI Launcher (Lite) | Nagebootst (lichtclips) |
| Page Switcher, Auto-Page | Nagebootst |
| Set Notes | Nagebootst (gidskleur) |
| Multi Effect, MultiMIDI 4.0 | Benaderd (round-robin) |
| Resonator v3.0 (puls, lijn, kruis) | Benaderd (vormen gemeten in Ableton) |
| Resonator v3.0.1, Iris, Grid Filter | Niet nagebootst |
| Depths Mixer / Selector | Benaderd (lagen nagebootst, afgeleid uit de patch, niet gemeten) |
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
