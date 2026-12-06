# Overdracht PadPlay (2026-12-06)

## Gedaan en gecommit (niet gepusht)
- 52770b1 – pagina-wijzigingen.
- 47a4a8d – Top Lights herkend en nagebootst (noten 28–35 naar bovenrij, 36–123 door).
- 58cc63d – Resonator v1.0 (golf) en v2.0 (lijnen), eventueel met Iris erna. Omzetversie 27.
- 20f10ca – Arpeggiator (Up/Down, vrije snelheid, Gate, transpositie) in lichtketens; Iris op getimede noten, gevolgd door Depths; Iris in uitgeschakelde keten = "niet nodig". Omzetversie 28.

Gemeten in het gesimuleerde compat-rapport (niet op hardware, niet vergeleken met Ableton):
- Among Us: 9 naar 52 lichtclips.
- Virtual Riot: 138 naar 310 lichtclips.
- Vize: 51 naar 193 lichtclips.
- Iris niet nagebootst: 0.
- Geen regressies; na Stop blijven 0 leds aan.
- 286 tests slagen, 3 genegeerd.

## Onderzocht, nog niet gebouwd: Project Control (9 projecten)
De patch is statisch gelezen. Er zijn 8 functies, elk met een AAN-knop en een trigger-menu.

| Functie | AAN-param | Trigger-param | Offset | Wat de patch doet |
|---|---|---|---|---|
| Ableton Playback | live.text[8] | umenu (index−2 = noot, ≥130 = CC), modus umenu[1] (0 Start, 1 Stop, 2 Toggle) | 2 | `call stop_playing` |
| Stop MIDIext Lights | live.text[27] | umenu[5] | 5 | `s kaskobimutenotes`, `s kaskobilightsreset` |
| Reset Multi Cycles | live.text[29] | umenu[6] | 5 | `s multireset`, `s kaskobimultireset` |
| Re-enable Automation | live.text[35] | umenu[9] | 5 | Bij Playback Start; niet nodig |
| Reset To Page | live.text[33] | umenu[8] | 5 | Pagina live.dial[3] |
| Recording | live.text[25] | umenu[3] | 2 | Niet nodig |
| Reset Tempo | live.text[31] | umenu[7] | 5 | Tempo live.dial[2] |
| Color Chart | live.text[10] | umenu[10] | 5 | `s kaskobiapplychart` naar Video Palette; niet nodig |

Bij de menu's met offset 5 zijn index 0–4 gebeurtenissen: On Playback Start, On Playback Stop, Playback Start/Stop, On Page Change en On Select Track. Bij offset 2 zijn index 0–1 On Page Change en On Select Track.

Instellingen in de 9 projecten:
- In 8 projecten gaat interne noot 28 (de bovenste knop links) naar "MIDIext-lichten stoppen" en "Multi-tellers resetten".
- Bij een deel van die projecten zet noot 28 ook het afspelen stop:
  - aan bij Among Us, Bilewater, Dash, Senorita en xenogenesis;
  - uit bij Carol, Fork Funeral en Squid Game.
- xenogenesis gebruikt CC 91 als trigger (umenu = 221), wat ook de bovenste knop links is.
- Virtual Riot heeft alles uit, dus daar is Project Control "niet nodig".

Ontvangers van de signalen:
- `kaskobilightsreset` en `kaskobimutenotes`: MIDI Launcher (Lite), MIDIext 2.3–5.1, Multi Light v3.0, MultiMIDI 4.0 en Output Manager.
- `kaskobimultireset`: Multi Effect, MultiMIDI 4.0 en Multi Light v3.0.

Voorstel voor de bouw:
1. `model.rs`: een projectveld `controls: Vec<Control { note, stop_lights, reset_cycles }>` (serde default). Dit los houden van pagina's, want het werkt op elke pagina.
2. `kaskobi.rs` of `ableton.rs`: Project Control uitlezen met `kaskobi::param` en `blob_num`, op de longnames uit de tabel hierboven.
3. `runtime.rs` `press()`: eerst de controls toepassen, daarna de gewone binding (dit is een aanname).
   - `stop_lights`: `plays`, `leds`, `fx` en `layers` leegmaken, maar de gids laten staan.
   - `reset_cycles`: `cycles.clear()`.
   - Het Ableton-transport niet stoppen en dat als "Benaderd" melden.
4. Melden:
   - Project Control met alles uit: NotNeeded.
   - Anders: Approx, met een notitie.
5. CONVERTER_VERSION naar 29, tests toevoegen, het compat-rapport opnieuw draaien met `--baseline scratchpad\compat-t3\compat-report.json`, de docs bijwerken en committen.

## Nog open (masterplan)
1. Project Control (hierboven).
2. Grid Filter Toggle-stand, en de resterende Resonator-modi (v3.0 in één richting, de uit-golf).
3. Somebody: Arpeggiator-stijl 7 (waarschijnlijk Diverge), 8 stuks.
4. Onbekende devices:
   - Twist (3 projecten)
   - Tempo Changer (2)
   - Eyedrop
   - Flip
   - Multi Light v3.0
   - MIDI+LED+Setup v5.0.2
5. Audio-effecten (Reverb, CrossDelay) en audio uit het arrangement.
6. Leren: kleine punten, docs, release (`target\release\padplay.exe`).
7. Nog "Gedeeltelijk ondersteund", om andere oorzaken: Disciple, Bella Ciao, Squid Game, Somebody, Virtual Riot en Vize.

## Werkafspraken
- Antwoord in het Nederlands. Professionele UI, geen emoji.
- Projectdata alleen statisch lezen:
  - geen Max-patches, AMXD-bestanden of scripts uitvoeren;
  - geen Max-graaf-interpreter bouwen.
- Geen licentiecontroles omzeilen.
- Geen firmware flashen.
- Andere apps niet sluiten.
- Geen ongemerkte alternatieve lichtshow genereren.
- Geen test als geslaagd melden zonder dat hij echt is uitgevoerd. Beperkingen niet verbergen.
- Nooit pushen. Commit alleen afgewerkte delen, en alleen de specifieke bestanden.
- Niet committen: `docs/research/`, `docs/rea-ghidra-technisch-rapport.txt` en de testcorpora.
- Verander je de importuitvoer, verhoog dan CONVERTER_VERSION (nu 28).
- Controles:
  - `cargo test --locked --offline`
  - `cargo fmt --check`
  - `cargo clippy --locked --offline --all-targets -- -D warnings`
- Compat-rapport: `padplay.exe --compat-report "Launchpad Projects" --out <dir> --no-decode --baseline <json>`.
