# Testen

## Unit- en regressietests

```powershell
cargo test
```

Stand bij 0.11.0: 652 geslaagd, 0 mislukt, 14 genegeerd (die hebben eigen projecten, een download of een
map voor de uitvoer nodig). Onder meer:

- `ableton::tests::converts_a_kaskobi_style_set` – een synthetische Live Set van begin tot eind.
- `ableton::tests::fixed_velocity_on_tutorial_sets_guide_color` – regressie voor Dash.
- `diagnose::tests::*` – groeperen van oorzaken, regressies, simulatie van een klein project.
- `apollo::tests::*` en `apollo_play::tests::*` – Apollo-lezer (ook oude versies en afgekapte
  bestanden) en omzetting (Pattern, Multi-varianten, Group+Delay, Hold bij loslaten).
- `importer::tests::apollo_project_imports` – Apollo los en in een map.
- `unipack::tests::*` en `importer::tests::unipack_imports_from_zip` – coördinaten en ronde
  knoppen, kleuren, tekstcodering, een testpack met wisselende klanken en lichten, wormhole, lussen,
  autoPlay, ontbrekende klank, en import uit een ZIP.
- `mastering::tests::*`:
  - EQ-banden (bell, shelf, 48 dB low cut, de Bilewater-EQ);
  - de limiter komt nooit boven het plafond, laat zachte audio ongemoeid en herstelt na een piek;
  - de keten zet de versterking vóór de limiter.
- `engine::tests::project_chain_limits_only_the_project_bus` en
  `ableton::tests::limiters_eq_and_utility_follow_ableton_order`.
- `runtime::tests::stop_light_on_release_and_looped_sample` – eindeloos licht en lus-klank stoppen
  bij loslaten.
- `runtime::tests::depth_layers_show_the_top_layer_and_reveal_below` en
  `ableton::tests::depths_selector_puts_lights_in_a_layer` – Depths-lagen: verborgen onder een
  hogere laag, terug als die uitgaat, kanalen los van elkaar; Selector, bypass en Mixer in de omzetter.
- `runtime::tests::select_follows_the_automation_at_the_press` en
  `ableton::tests::automated_chain_selector_becomes_select` – geautomatiseerde ketenkiezer: waarde
  op de tel van de druk, wissel op dezelfde tel, vrij spelen, loslaten volgens de gekozen variant;
  met een Multi Effect ervoor blijft het wisselen per druk en telt de lijn als gevolgd.
- Tests voor ZIP-beveiliging, XML-grenzen, MIDI-bestanden, Resonator-vormen, randlicht.
- `ableton::tests::grid_filter_routes_only_selected_notes_to_resonator_301` controleert de
  importroute, kleuren, tijden en de melding over benaderde ondersteuning.
- `apollo_play::tests::flip_and_rotate_preserve_one_logo_event_in_bypass` controleert gespiegeld
  en gedraaid licht naast het oorspronkelijke signaal.
- `replay::tests::replay_records_rgb_palette_page_and_stop` vergelijkt een virtuele trace met
  verwachte kleuren, tijden, paginawissels en reset.
- `ableton::tests::iris_compiles_only_on_a_direct_light_route` controleert de tabelstappen en
  behoud van de waarschuwing bij een onbekende voorliggende MIDI-bewerking.
- `runtime::tests::light_executor_repeats_until_release_even_after_a_page_change` controleert
  een aangehouden reeks met een paginawissel vóór loslaten.
- `capture::tests::only_pad_input_is_normalized_to_replay_notes` controleert opname-invoer
  uit Mini MK3 Programmer Mode tegen de interne Replay-noten.
- `ableton::tests::maker_named_light_tracks_share_routing_and_supply_pages` controleert
  onafhankelijke spoornamen, gedeelde invoer en uitvoer, paginakeuze en toetszones.
- `kaskobi::tests::midi_fire_requires_the_known_single_file_profile` controleert het
  MIDIFire-hoofdslot en houdt afwijkende instellingen gemeld.
- `ableton::tests::lightweight_reuses_a_midi_file_only_with_the_same_settings` controleert
  het Lightweight-bestand, verschillende lichtgroepen, hergebruik en afwijzing van een onbekende groep.
- `runtime::tests::grouped_light_clips_clear_their_predecessor_across_pages` controleert
  zichtbare kleuren en het annuleren van geplande events binnen dezelfde groep.

## Schermen

Met `PADPLAY_REMOTE=1` leest een debug-versie opdrachten van stdin, één JSON-regel per keer (`Ask` in
`src/ui/remote.rs`: klikken, toetsen, pads, schermafdruk), en antwoordt op stdout met de tekst op het scherm. Gebruik
daarbij `PADPLAY_DATA_DIR` (eigen gegevens) en `PADPLAY_NO_DEVICE=1` (laat de echte Launchpad met rust).

## MCP-server

`cargo test --test mcp` start het echte programma met `--mcp` op tijdelijke gegevens en controleert ook dat de map van
de gebruiker byte voor byte gelijk blijft. Met `-- --include-ignored` ook het venster van de AI (beeldscherm nodig).

## Video

`PADPLAY_VIDEO_OUT=<map> cargo test video_samples -- --ignored` maakt van elke vorm een voorbeeld.

Splitsen op een echt liedje: `PADPLAY_DATA_DIR=<map met onderdelen/splitsen> PADPLAY_SONG=<mp3> PADPLAY_OUT=<map>
cargo test splits_a_real_song -- --ignored --nocapture` (`PADPLAY_CPU=1` = zonder videokaart, `PADPLAY_SECS` = hoeveel).
`PADPLAY_KEY=<sleutel> … cargo test a_real_cover_with -- --ignored` maakt van een gesplitst liedje een cover met eigen
drums en schrijft die naast het origineel.

## Batch-diagnose van projecten

```powershell
padplay --compat-report "Launchpad Projects" --out compat-report --baseline vorige\compat-report.json
```

Schrijft `compat-report.json` (machineleesbaar) en `compat-report.md` (leesbaar). Per project:
import, samples, elke knop indrukken op een virtuele Launchpad, lampjes na Stop, en de
Automatisch-tijdlijn in gesimuleerde tijd. Oorzaken worden gegroepeerd en gesorteerd op het aantal
geraakte projecten. Met `--baseline` worden regressies gemeld en is de exitcode 2.

**Elk rapport zegt `verification: "simulated"`.** Er is geen hardware-test in deze pijplijn.

Zet bij testen `PADPLAY_DATA_DIR` op een kopie van de gegevens, zodat de echte bibliotheek niet
wordt aangeraakt. Met `PADPLAY_NO_DEVICE=1` blijft de testkopie ook van de Launchpad af.

## Tijdgestempelde replay

`padplay --replay-project <project-id> <opname.json>` gebruikt het geïmporteerde project uit
`PADPLAY_DATA_DIR/projects/<project-id>/project.json` of de normale projectbibliotheek.
De uitvoer is JSON. `expected` is optioneel. Bij een vergelijking is de exitcode 2 voor een
verschil, 1 voor een fout bij het inlezen of afspelen, en 0 voor een match. De uitvoer bevat
alle gemeten zichtbare veranderingen en de eerste afwijking met beide waarden.

```json
{
  "duration_us": 250000,
  "inputs": [
    {"at_us": 1000, "action": "press", "note": 36, "velocity": 100},
    {"at_us": 90000, "action": "release", "note": 36},
    {"at_us": 210000, "action": "stop"}
  ]
}
```

Gebruik `"action": "autoplay"` om tijdens een herhaling het oorspronkelijke arrangement
te starten. Invoernoten gebruiken de interne Launchpad-indeling van PadPlay. De uitvoer is een genormaliseerde
trace van het zichtbare bord. Voorbeelden van veranderingen zijn
`{"at_us":1000,"event":"led","pad":11,"color":{"palette":3}}` en
`{"at_us":12000,"event":"page","page":1}`. Pagina's beginnen bij 0. De padindex is
`10*y+x` vanaf linksonder, palette 0 is uit en RGB-waarden lopen van 0 tot 255.
Replay vergelijkt het eindbeeld per tijdstip, met pagina eerst en leds in volgorde van index.
De simulator gebruikt dezelfde projectruntime als de speler en geen fysieke MIDI-poort.
Een onafhankelijke referentie moet in hetzelfde formaat worden aangeleverd. Gebruik uitvoer
van PadPlay zelf alleen voor een regressie van bestaand gedrag.

## MIDI Capture

`padplay --capture-midi --list` geeft de namen van de beschikbare MIDI-invoerpoorten.
Spiegel Mini MK3-padinvoer en de MIDI-uitvoer van de referentieomgeving naar twee afzonderlijke
poorten. Leg ze samen vast met
`padplay --capture-midi "<padpoort>" "<referentiepoort>" 30 opname.json`.
De opname gebruikt aankomsttijden op één monotone klok. De JSON bevat raw MIDI-pakketten
van beide poorten en genormaliseerde padinvoer voor Replay.

`padplay --replay-project <project-id> opname.json` kan dit bestand direct afspelen.
Voor een vergelijking met de MIDI-uitvoer in de opname gebruik je
`padplay --replay-project <project-id> opname.json --verify-midi 5000`. De laatste waarde
is de tijdmarge in microseconden. Het rapport bevat bij een afwijking het lampje en de
verwachte en waargenomen gebeurtenis. Uitgangscode 0 betekent overeenkomst, 2 een verschil
en 1 een ongeldige of onvolledige opname. Deze vergelijking ondersteunt statische kleuren
in Mini MK3 Programmer-modus. Flash, pulse en onbekende MIDI-commando's geven een fout.
De exacte vergelijking met een optionele `expected`-lijst van led- en paginaveranderingen
blijft beschikbaar.
Bij een opname met gemiste pakketten geven Capture en Replay een foutmelding.

## Niet geautomatiseerd

- Hardware-uitvoer (lampjes op een echte Launchpad).
- Klankvergelijking met Ableton (geen golden audio-bestanden).
- Vertragingsmeting.
