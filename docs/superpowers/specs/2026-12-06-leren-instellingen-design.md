# Leren en Automatisch instelbaar maken (Projecten-tab)

## Waarom

De gebruiker wil een geïmporteerd project echt kunnen instuderen:

- de volgende stip goed zien;
- in zijn eigen tempo de juiste volgorde leren, ook als je twee pads tegelijk moet drukken;
- zelf kiezen wat er bij Leren en Automatisch te zien is.

Dat volgt uit zijn wens "veel functies bij alles".

## Hoe het nu werkt

- **Leren** zet de tutorial (of de uitvoering) om in een tijdlijn. Elke noot laat op zijn tel de
  pad oplichten in de gidskleur van het project, of wit als die ontbreekt. Wat je zelf drukt,
  klinkt en licht op zoals in Spelen. Het loopt door, ook als je niets drukt.
- **Automatisch** speelt de uitvoering af. Er is geen stip te zien.
- Er zijn geen instellingen.

## Doelen

1. **Wachtstand.** Leren met twee standen:
   - "Op tempo" (zoals nu);
   - "Wacht op mij": de stip blijft staan tot je goed drukt.
2. **Akkoorden.** Noten die (bijna) tegelijk vallen, vormen één stap. De stap is pas goed als
   alle pads van die stap zijn ingedrukt. Eén pad van twee is niet genoeg.
3. **Fout drukken.** Een pad die niet bij de stap hoort, gaat niet door. De pad knippert kort
   rood (uitzetbaar). Het geluid en licht van die pad zelf blijven gewoon spelen.
4. **Kleuren.**
   - Kleur van de huidige stip: projectkleur of zelf kiezen.
   - Een optionele "volgende stip" in een eigen, zelf te kiezen kleur, om vooruit te kijken.
5. **Lichteffecten aan/uit** bij Leren en bij Automatisch. Uit betekent dat alleen de stippen
   branden, en eventueel het rode knipperen.
6. **Stip bij Automatisch** aan of uit, los van de lichteffecten. Zo kun je de stip volgen
   zonder lichtshow, of andersom.

## Geen doel

- Score of punten bijhouden in de Projecten-tab.
- De muziek laten meelopen in de wachtstand. Er klinkt alleen wat je zelf drukt.

## Gekozen aanpak

De runtime (`project/runtime.rs`) krijgt naast de tijdlijn een stappenlijst:

- de tutorialnoten, gegroepeerd per tel met een marge van 1/16 tel;
- de paginawissels gaan mee in de stap waarin ze vallen.

Daarbij:

- In "Wacht op mij" controleert `press` de pad tegen de huidige stap. Is de stap compleet, dan
  gaat de volgende in. Als de stap om een andere pagina vraagt, wisselt de pagina eerst.
- `compose` tekent de huidige en de volgende stap in hun eigen kleur en laat de projectlichten
  weg als lichteffecten uit staan.
- De instellingen staan in de config van PadPlay. Ze gelden voor alle projecten en blijven
  bewaard.
- In de Projecten-tab komt naast Spelen/Leren/Automatisch een klein uitklapblok "Instellingen"
  met deze keuzes.

Afgewezen alternatief: per project eigen instellingen. Dat is meer werk en niet gevraagd.

## Keuzes van de bouwer (aanpasbaar)

- Akkoordmarge 1/16 tel.
- Rood knipperen 0,25 s.
- Standaard staan de lichteffecten aan en de volgende stip uit.
- Als de stap compleet is, telt alleen de volgorde. Je hoeft de pads niet tegelijk vast te
  houden; ze moeten wel allemaal sinds het begin van de stap gedrukt zijn.
