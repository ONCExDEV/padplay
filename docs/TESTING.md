# Testen

## Unit- en regressietests

```powershell
cargo test
```

Stand 2026-12-05: 204 geslaagd, 0 mislukt, 3 genegeerd (twee hebben de lokale projecten
nodig, één is een hulpje voor Resonator-tabellen). Onder meer:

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
wordt aangeraakt.

## Niet geautomatiseerd

- Hardware-uitvoer (lampjes op een echte Launchpad).
- Klankvergelijking met Ableton (geen golden audio-bestanden).
- Vertragingsmeting.
