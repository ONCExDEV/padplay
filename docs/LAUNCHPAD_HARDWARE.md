# Launchpad-hardware

Code: `src/device/` (`model.rs`, `protocol.rs`, `ports.rs`, `manager.rs`). Alle bytes komen uit de
officiële Programmer's Reference van Novation.

## Modellen

| Model | Familie | Lampjes per bericht | Status |
|---|---|---|---|
| Launchpad (2009), S, Mini MK1/MK2 | Legacy (rood/groen) | 1 | Code aanwezig, niet op hardware getest |
| Launchpad MK2 | Mk2 | 80 | Code aanwezig, niet op hardware getest |
| Launchpad Pro | Pro | 78 | Code aanwezig, niet op hardware getest |
| Launchpad X | Mk3 | 81 | Code aanwezig, niet op hardware getest |
| **Launchpad Mini MK3** | Mk3 | 81 | Hoofddoel. Wordt herkend en aangesloten; zie onder. |
| Launchpad Pro MK3 | Mk3 | 106 | Code aanwezig, niet op hardware getest |

Het model wordt herkend aan de MIDI-poortnaam en via een Device Inquiry (`F0 7E 7F 06 01 F7`).

## Mini MK3

- Start: Programmer-modus aan (`F0 00 20 29 02 0D 0E 01 F7`).
- Afsluiten: lampjes uit en Programmer-modus uit (`…0D 07 F7`, `…0D 0E 00 F7`), zodat het apparaat
  niet "dood" lijkt.
- Lampjes: één SysEx `…0D 03` met per lampje `0, index, palet` of `3, index, R, G, B` (0–127).
- Indeling: 10×10-raster, index = 10·rij + kolom. Raster 11–88, bovenrij 91–98, rechterkolom
  19–89, logo 99.
- De firmware wordt **nooit** aangepast of geflasht.

## Wat wel en niet op echte hardware is gecontroleerd

- Een echte Mini MK3 was aangesloten en werd door PadPlay herkend en verbonden.
- De gebruiker meldt (2026-12-05) dat op de Mini MK3 alles goed werkt, behalve dat de lichten het
  niet altijd doen. Welke projecten en pads dat zijn, is nog niet vastgesteld.
- Het randlicht (knoppen boven/rechts, logo) is alleen op het scherm bekeken; **de uitvoer op het
  apparaat is niet visueel gecontroleerd**.
- Vertraging van knop tot geluid is **niet gemeten** op hardware.
