# PadPlay-interface (vanaf 0.3)

## Indeling
- **Bovenbalk**: paneelknop (browser in/uit, Ctrl+B), PadPlay, de onderdelen Bibliotheek · Spelen · Studio · Projecten. Rechts staan het geladen liedje, de cover-kiezer, afspelen/stop met de tijd, de Launchpad-status en Instellingen.
- **Browser** (links): hangt af van het scherm.
  - Bibliotheek: lijsten met aantallen, Mijn covers en de muziekmap.
  - Spelen: modus, niveau en oefenen per deel.
  - Studio Licht: presets.
  - Instellingen: categorieën.
  - Bij een venster smaller dan 1000 px gaat de browser vanzelf dicht.
- **Werkvlak** (midden), met een **inspector** rechts waar dat nodig is:
  - Spelen: Sessie / Looper / Opties.
  - Studio Licht: pad en lagen / laaginstellingen.

## Begrippen
- **Cover**: jouw indeling van een liedje (welk stukje op welke pad, kleuren, lichten).
  - **PadPlay-cover** is de automatische indeling.
  - Eigen covers heten "Cover 1", "Cover 2", … en kun je een andere naam geven.
  - Oude namen ("Versie 3", "Profiel 2") worden als "Cover 3" / "Cover 2" getoond; de data blijft gelijk.
- **Stukje**: een deel van het liedje dat bij een druk speelt.
- **Laag**: één lichteffect van een pad; een pad kan meerdere lagen hebben.

## Lichttijdlijn (Studio › Licht)
Onder de Launchpad staan de lagen van de gekozen pad als balken op een secondeliniaal.
- Midden slepen: later of eerder beginnen.
- Rechterrand slepen: korter of langer.
- Linkerrand slepen: het begin verschuiven, terwijl het einde blijft staan.
- Hoekjes bovenaan slepen: in- en uitfaden.
- Shift: zonder afronden (anders wordt afgerond op 0,05 s).
- Rechtsklik:
  - Blijft tot de volgende druk
  - Lengte automatisch
  - Direct beginnen
  - Geen faden

## Bouwstenen (`src/ui/theme.rs`)
- `tab_strip`
- `browser_heading` / `browser_row`
- `search_field`
- `prop_row`
- `hairline`
- `empty_hint`
- `sidebar_toggle`
- `card`

Het palet (grafiet) gaat via `BG/PANEL/RAISED/HOVER/BORDER/TEXT/MUTED/FAINT/ACCENT`.

Instellingen › Weergave › **Grootte van de interface** (85–130 %) maakt alles kleiner voor een laptop of groter voor een groot scherm.
