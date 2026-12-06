# Bekende beperkingen

## Formaten
- UniPack: alleen getest met zelfgemaakte testpacks. Alleen het 8×8-deel (geen grotere rasters).
  `loop` > 1 bij een klank speelt één keer. Eindeloos licht (`loop 0`) herhaalt zolang de pad
  wordt vastgehouden.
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
  galm) worden niet toegepast. Padklanken en arrangement-audio delen de projectbus.
- Arrangement-audio ondersteunt fragmenten op de originele tijdlijn, inclusief ongewijzigd
  tempo, constante Re-Pitch en transpositie zonder Warp. Wisselende warpverhoudingen,
  pitch-behoudend tijdrekken, cliploops, fades, clipautomatisering en effecten per
  arrangementspoor zijn nog niet volledig ondersteund.
- Tempowijzigingen: PadPlay speelt op een vast tempo.
- Automatisering: alleen ketenkiezers worden gevolgd (paginawissels en geneste racks). Een
  geautomatiseerde kiezer zonder Multi Effect volgt bij vrij spelen de beginwaarde, want dan loopt
  er geen arrangement.
  Andere lijnen (volume, effectparameters, Project Control) worden niet afgespeeld.
- Resonator v3.0.1: eenmalige gesynchroniseerde pulsen, richtingen en ruiten worden benaderd.
  Lopende, omgekeerde en overige modi ontbreken. Grid Filter beperkt triggernoten in de vaste
  Filter-stand, ook na een Iris-reeks. Een vaste Toggle-stand blokkeert MIDI-noten.
  De matrix live wijzigen, omschakelen en overige routes met gegenereerde events staan open.
- Iris benadert paletstappen met vaste timing of tempo. Ondersteunde lichtketens geven vaste
  Pitch-, Scale- en Chord-bewerkingen door. Aanslagfactoren van Chord, Fold bij Scale en
  dynamisch bestuurde parameters blijven open.
- Project Control ondersteunt licht en tellers resetten bij drukken. De reset wist alle
  actieve lichteffecten of alle varianttellers van PadPlay, afhankelijk van de opgeslagen
  instelling. De gids blijft zichtbaar bij alleen een lichtreset. Een aparte transportstop
  beëindigt Automatisch of Leren. Transport starten/omschakelen, gebeurtenistriggers,
  tempo- en paginareset, opnemen, automatisering en videokleurtabellen staan open.
- Note Length en Velocity worden benaderd in ondersteunde lichtketens. Dynamische
  instellingen en de overige routes blijven gemeld.
- Multi Effect is benaderd.
- Depths: de lagen volgen de opbouw van de patch, maar zijn niet tegen Ableton gemeten. Een
  wijziging van een Selector-instelling (die in Ableton alle lagen wist) gebeurt in PadPlay niet.
  Licht dat niet via een Selector of Mixer loopt, staat buiten de lagen: daar wint de laatste kleur,
  ook boven een laag. Lagen achter nog niet ondersteunde Resonator-instellingen blijven donker.
- Paginakeuzes gebruiken de opgeslagen automatiseringspunten als stappen. Ableton kan tussen
  punten interpoleren. Als audio- en lichtsporen verschillende tijdlijnen gebruiken, volgt
  PadPlay één gedeelde pagina en meldt het die afwijking.

## Hardware
- Alleen de Launchpad Mini MK3 is aangesloten geweest; andere modellen zijn niet getest.
- Randlicht op het echte apparaat is niet visueel gecontroleerd.
- Geen vertragingsmeting.

## Platform en diensten
- Alleen Windows gebouwd en getest.
- Geen online muziekdiensten, previews of MP3-conversie.
- Geen aparte schermen "Discover" en "Now Playing" zoals in het masterplan.
