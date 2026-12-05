# Bekende beperkingen

## Formaten
- UniPack: alleen getest met zelfgemaakte testpacks. Alleen het 8×8-deel (geen grotere rasters).
  `loop` > 1 bij een klank speelt één keer. Eindeloos licht (`loop 0`) stopt uiterlijk na 30 s.
  Koreaanse CP949-tekst wordt niet omgezet, dus zulke bestandsnamen worden niet gevonden.
  Ketenopdrachten binnen lichtbestanden en het logo worden genegeerd.
- Apollo: alleen licht (Apollo heeft geen geluid). Alleen getest met zelfgemaakte testbestanden,
  niet met echte projecten. Macro's wisselen (Switch), Clear en Choke tussen knoppen worden niet
  gevolgd; lussen stoppen uiterlijk na 30 s; meerdere Launchpads in één project: alleen de meest
  gebruikte speelt.
- `.amxd` wordt nooit uitgevoerd; alleen bekende Kaskobi-devices in een Live Set worden nagebootst.

## Nabootsing
- Limiter (spoor, groep, master) en EQ Eight worden nagebootst, maar niet tegen Ableton's uitvoer
  vergeleken. Benaderd zijn de automatische release van de Limiter en de vorm van 48 dB-filters met
  een Q anders dan 0,71. Utility: alleen volume. Andere audio-effecten (Auto Filter, compressie,
  galm) worden niet toegepast. Alleen het audiospoor met de pads gaat door deze keten.
- Tempowijzigingen: PadPlay speelt op een vast tempo.
- Automatisering: alleen ketenkiezers worden gevolgd (paginawissels en geneste racks). Een
  geautomatiseerde kiezer zonder Multi Effect volgt bij vrij spelen de beginwaarde, want dan loopt
  er geen arrangement. Dat geval komt in de vijf projecten niet voor en is alleen met tests gedekt.
  Andere lijnen (volume, effectparameters, Project Control) worden niet afgespeeld.
- Niet nagebootst: Resonator v3.0.1, Iris, Grid Filter, Project Control, Chord, Scale, Pitch met
  transpositie, Velocity behalve een vaste uitkomst op het tutorialspoor.
- Multi Effect is benaderd.
- Depths: de lagen volgen de opbouw van de patch, maar zijn niet tegen Ableton gemeten. Een
  wijziging van een Selector-instelling (die in Ableton alle lagen wist) gebeurt in PadPlay niet.
  Licht dat niet via een Selector of Mixer loopt, staat buiten de lagen: daar wint de laatste kleur,
  ook boven een laag. Lagen achter een niet-nagebootste Resonator v3.0.1 blijven donker.
- Automatisering wordt als trappen gelezen; Ableton verloopt tussen twee punten geleidelijk.
  Bij de vijf projecten zijn alle paginawissels echte sprongen. Eén open vondst is xenogenesis: de
  ketenkiezer van het lichtrek (Lights Channel) loopt geleidelijk van 0 naar 2 over tel 0–257,5.
  Wat dat in Ableton precies doet met de lichtpagina's, is niet gemeten. PadPlay volgt daar de
  pagina van het audiorek.

## Hardware
- Alleen de Launchpad Mini MK3 is aangesloten geweest; andere modellen zijn niet getest.
- Randlicht op het echte apparaat is niet visueel gecontroleerd.
- Geen vertragingsmeting.

## Platform en diensten
- Alleen Windows gebouwd en getest.
- Geen online muziekdiensten, previews of MP3-conversie.
- Geen aparte schermen "Discover" en "Now Playing" zoals in het masterplan.
