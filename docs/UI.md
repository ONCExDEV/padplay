# PadPlay-interface (vanaf 0.3)

## Indeling
- **Bovenbalk**: paneelknop (browser in/uit, Ctrl+B), PadPlay, de onderdelen Bibliotheek · Spelen · Podium · Studio · Projecten. Rechts staan het geladen liedje, de cover-kiezer, afspelen/stop met de tijd, het volume, de Launchpad-status en Instellingen. In een smaller venster vallen de bijzaken weg (tijd, namen, liedje).
- **Volume** (overal): 0–150 % voor alles wat PadPlay laat horen. Klik op de luidspreker of Ctrl+M = dempen, Ctrl+pijl omhoog/omlaag = 5 % harder/zachter, scrollen boven de regelaar werkt ook.
- **Browser** (links): hangt af van het scherm.
  - Bibliotheek: lijsten met aantallen, Mijn covers en de muziekmap.
  - Spelen: modus, niveau en oefenen per deel.
  - Studio Licht: presets.
  - Instellingen: categorieën.
  - Bij een venster smaller dan 1000 px gaat de browser vanzelf dicht.
- **Werkvlak** (midden), met een **inspector** rechts waar dat nodig is:
  - Spelen: Sessie / Looper / Opties.
  - Studio Licht: pad en lagen / laaginstellingen.

## Podium
Alleen de Launchpad, op zwart. Kies een eigen cover, een liedje of een project.
- Alles is uit tot je drukt, ook op de echte Launchpad: geen knopkleuren, aanwijzingen of indeling. Alleen de lichten van de cover of het project branden.
- Elke pad speelt altijd zijn eigen stukje; er zijn geen fouten en geen score. Aan het eind begint het liedje weer vooraan.
- Op de randknoppen werken alleen pagina's, opnieuw, pauze en stop.
- **Helderheid** (zonnetje in de balk): 5–150 %, op het scherm en de Launchpad, los van de rest van de app. Shift+pijl omhoog/omlaag = 5 % feller/zwakker. Boven 100 % worden alleen zwakke kleuren feller.
- De balk bovenaan verschijnt als de muis daar is. Esc = terug, F11 = volledig scherm, spatie of R = opnieuw.

## Begrippen
- **Cover**: jouw indeling van een liedje (welk stukje op welke pad, kleuren, lichten).
  - **PadPlay-cover** is de automatische indeling.
  - Eigen covers heten "Cover 1", "Cover 2", … en kun je een andere naam geven.
  - Oude namen ("Versie 3", "Profiel 2") worden als "Cover 3" / "Cover 2" getoond; de data blijft gelijk.
- **Stukje**: een deel van het liedje dat bij een druk speelt.
- **Akkoord**: een stukje met meer pads (samen ingedrukt bij het opnemen). Jij beslist welke pads samen horen: bij *Opname nakijken* staat bij drukken die vlak na de vorige komen (binnen 0,13 s) een melding; met **Samen met vorige** (S) of **Allemaal samen maken** worden ze één moment, met **Los maken** (L) weer een eigen druk. In de lijst staat 'samen met vorige', in de tijdlijn het aantal pads (2×). Bij het opnemen zelf telt hoe dicht je ze echt na elkaar drukte (0,08 s).
- **Klinkt** (Indeling, bij een stukje met meer pads): *Meteen* = het geluid komt bij de eerste pad, de andere pads geven alleen hun licht (er valt nooit iets stil); *Als alle pads gedrukt zijn* = pas als je ze allemaal binnen 0,6 s gedrukt hebt. Geldt voor de hele cover; standaard Meteen.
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
  - Blijft zolang je vasthoudt
  - Lengte automatisch
  - Direct beginnen
  - Geen faden

## Blijven (Studio › Licht, per laag)
- Eén keer · Seconden · Tot de volgende pad · **Zolang je vasthoudt**.
- Zolang je vasthoudt: het licht (ook een tekening) blijft zolang de pad ingedrukt is en dooft uit met de uitdoof-tijd als je loslaat. Minstens één keer de animatie (tot het stilstaanpunt), ook bij een korte tik of bij automatisch afspelen.
- "Stilstaan op het volle beeld" gaat er vanzelf bij aan: de animatie loopt tot dat punt en blijft dan op die kleur staan tot je loslaat. Zet hem uit als de animatie moet blijven doorlopen.
- In "na elkaar" kan alleen de laatste laag blijven.

## Licht per druk (Studio › Licht)
Speelt een pad meer stukjes, dan staat onder de padnaam de rij "Elke druk · 1 · 2 · 3 …".
- Elke druk: het gewone licht van de pad.
- Een nummer: alles in Studio Licht verandert alleen die druk. Een streepje in kleur = eigen licht.
- Nog eens op de pad drukken gaat naar de volgende druk.
- "Zelfde als de pad" haalt het eigen licht weg. De padkleur hoort bij de pad, niet bij een druk.
- Vanuit Indeling: "Licht van dit stukje".
- In de cover: `Slice.own`; tijdens het bewerken wisselt `SongMap::focus_press` / `unfocus_press` het licht om.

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
