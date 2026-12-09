# Ronde Agent 4: interface en instellingen

Branch `agent/4`, vertakt van 33a4f75. Alle interface-wijzigingen zijn niet visueel gecontroleerd
(geen schermtoegang tot PadPlay); alleen de logica heeft unittests.

## C2: verschuifbare en inklapbare panelen

- Nieuw `src/ui/panes.rs`: één hulpstuk `Pane` met een scheiding van 24 px. Slepen verandert de
  breedte, dubbelklik zet de standaardbreedte terug, het pijltje bovenaan klapt het paneel in of
  uit. De stand staat in `Config::panes` (`id -> { width: Option<f32>, open }`, serde default).
  Zonder eigen breedte geldt de standaard van vroeger, dus de indeling verandert niet tot de
  gebruiker iets verschuift.
- Spelen: rechterkolom (`play_side`). De Launchpad wordt groter als de kolom smaller of dicht is.
- Projecten (speler): status en diagnose (`project_side`).
- Instellingen: categorielijst (`settings_nav`); ingeklapt blijven de pictogrammen staan.
- Bibliotheek en de lijst van Projecten hebben geen zijpaneel (één lijst over de volle breedte);
  daar valt niets te verschuiven, dus niets veranderd. De Studio-scheiding is niet aangeraakt.

## Zoeken en favorieten (Projecten)

- Zoekveld op titel, maker, bron en bestandsnaam (alle woorden moeten passen), filter Alles /
  Favorieten, ster per project (`icon::STAR` / `STAR_FILL`). Favorieten staan als project-id in
  `Config::project_favorites`, het filter in `project_only_favorites`.
- Logica: `visible_projects` in `src/ui/projects.rs`.

## Audiobuffer (Instellingen, Geluid)

- Keuze Standaard / 128 / 256 / 512 / 1024 frames in `Config::audio_buffer`.
- `AudioEngine::start_with(device, buffer)`; `start` blijft bestaan. Past de keuze niet bij het
  bereik van het apparaat (`plan_buffer`) of weigert het apparaat de stream, dan start de engine
  met de standaardbuffer en staat de reden in `buffer_note` (getoond in Instellingen en als
  melding). `buffer_frames` toont wat echt in gebruik is.

## Verwerkingstijd binnen PadPlay

- `DeviceManager::poll_events` geeft nu `TimedPadEvent` (moment van de MIDI-callback).
- `src/ui/timing.rs`: gemiddelde en maximum van (a) druk binnen tot het spel hem verwerkt heeft
  (klank en licht zijn dan ingepland) en (b) druk binnen tot het lichtbeeld klaarstaat. Getoond in
  Instellingen, Geluid, met de uitgangsvertraging van de geluidskaart en de tekst dat USB,
  Launchpad en geluidskaart er nog bijkomen. Geen hardware-latentie.
- Alleen de hoofdpad (echte Launchpad, buiten Studio en projectspeler). De projectspeler heeft
  zijn eigen meting (Diagnose) en is niet gewijzigd.

## Tests

`pane_*` en `widths_*` (panes.rs), `old_config_gets_new_defaults`, `pane_state_roundtrip_and_reset`,
`project_favorites_toggle` (config.rs), `project_search_and_favorites_filter` (projects.rs),
`buffer_plan_follows_device_range` (engine.rs), twee tests in timing.rs.

## Niet geverifieerd

- Alle schermen en het gedrag van slepen, dubbelklik en inklappen zijn niet bekeken.
- De buffer is niet op echte audiohardware geprobeerd; het terugvallen is alleen via de logica
  (`plan_buffer`) getest.
