# Onderzoek externe repositories

Gecontroleerd op 2026-12-05 via de openbare GitHub-pagina's (README, licentiebestand, mappen).
Er is **geen code gekopieerd**. GPL-code is alleen als naslag bekeken; PadPlay neemt er niets uit over.

| Repository | Taal | Licentie | Wat het echt doet | Bruikbaar voor PadPlay |
|---|---|---|---|---|
| Amethyst (Launchpad-app) | Kotlin | GPL-3.0 | Launchpad-lichtshows, Apollo-conversie; volgens de README ook Ableton/UniPad-import. | Bevestigt de Mini MK3 SysEx-kop `F0 00 20 29 02 0D 03` en `3,index,R,G,B` per lampje, max. 81 per bericht – dat stond al in PadPlay (uit Novation's Programmer's Reference). Verder alleen naslag (GPL). |
| apollo-studio | C# | BSD-3-Clause | Lichtshow-editor. `.approj` is binair: magic `APOL`, int32-versie (nu 32), per object een typebyte (0 Preferences … 36 UndoManager), velden afhankelijk van de versie; een Frame is tijd + 101 kleuren. Geen audio. | Op basis hiervan is een eigen Rust-lezer gebouwd (`src/project/apollo.rs`, 2026-12-05). Ook de werking van de devices (`Apollo/Devices/*.cs`) en de knopnummering (`Converter.cs`, `Launchpad.cs`) zijn nagelezen. |
| DawVert | Python | GPL-3.0 | Omzetten tussen DAW-formaten, inclusief Ableton lezen/schrijven. Geen Launchpad-code. | Naslag voor het `.als`-formaat. |
| jake-g/ableton-parser | Python | geen licentie | Scripts die een `.als` uitlezen en rapporten maken. | Alleen ideeën; zonder licentie niet hergebruiken. |
| maranedah/pyableton | Python | geen licentie | Objectmodel voor `.als` met tests. | Alleen ideeën. |
| MineEric64/UniConverter-Project | VB.NET | Apache-2.0 | Ableton → UniPack (`keyLED`, `keySound`). Laatst bijgewerkt 2023. | Beschrijving van het UniPack-formaat; als naslag gebruikt voor PadPlay's eigen UniPack-lezer. |
| live-daw-tools/als-parser | JavaScript | MIT | `.als` inlezen, met tests. | Naslag. |
| suhina-daw | Rust | GPL-3.0 | Clip-launching DAW met een eigen `als`-crate. | Naslag (GPL). |
| tcrigdon1/Tessera_DAW | Rust | MIT | DAW; bevat een mp3-encoder-crate. | Mogelijk bruikbaar voor de 192 kbps-conversie; nog niet beoordeeld op kwaliteit of licenties van afhankelijkheden. |
| loombridge/beatlayer | Rust | GPL-3.0 | DAW. | Naslag (GPL). |

Alle tien bestaan. Alleen Amethyst en apollo-studio bevatten Launchpad-specifieke code.

## Eerder eigen onderzoek

Het diepere formaatonderzoek (Ableton-XML, MIDI-routing, Kaskobi-devices, LED-protocol, onbekend
gedrag) staat lokaal in `docs/research/padplay-compatibility/` en wordt bewust niet meegecommit.
`docs/projecten-speler.md` beschrijft de staat van de projectspeler.
