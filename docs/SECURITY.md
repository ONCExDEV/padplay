# Beveiliging

Projecten komen van internet en worden als onbetrouwbaar behandeld.

## ZIP (`src/project/archive.rs`)

- Paden buiten de doelmap (`../`, absolute paden) en symlinks worden overgeslagen en gemeld.
- Zip-bommen: opgegeven grootte, werkelijk uitgepakte grootte en compressieverhouding (max. 200×
  voor grote bestanden) worden gecontroleerd.
- Grenzen: 20.000 bestanden, 3 GB uitgepakt, 1 GB per bestand.
- macOS-rommel (`__MACOSX`, `._*`, `.DS_Store`) wordt genegeerd.
- Uitpakken alleen in een nieuwe, lege map.

## XML (`src/project/xml.rs`)

- GZIP wordt begrensd uitgepakt (max. 600 MB XML).
- Max. 12 miljoen knopen en nestdiepte 400.
- `<!DOCTYPE>` wordt geweigerd: geen (externe) entiteiten. Alleen de vijf standaardentiteiten en
  tekenverwijzingen.

## Bestandsverwijzingen

Paden uit een projectbestand (Windows- of Mac-stijl) worden binnen de projectmap opgelost; een pad dat
zou ontsnappen wordt niet gebruikt.

## Uitvoeren van code

- Max for Live-devices (`.amxd`), JavaScript, Max-patches en scripts worden **nooit** uitgevoerd.
  Kaskobi-devices worden herkend aan hun opgeslagen parameters.
- Geen licentiecontroles omzeild; geen firmware aangepast.

## Overig

- MIDI-bestanden: max. 32 MB en 4 miljoen gebeurtenissen.
- Netwerk: alleen de controle op een nieuwe versie en downloads die je zelf start. Elke download heeft een vaste
  SHA-256; klopt die niet, dan wordt het bestand weggegooid. Er worden geen sleutels of tokens opgeslagen.
- Een back-up terugzetten (`src/backup.rs`): alleen ZIP's van PadPlay, geen paden buiten de gegevensmap, en eerst
  helemaal uitpakken en controleren voor er iets vervangen wordt.
- Elke importstap draait op een achtergrondthread; de diagnose vangt een paniek op per project.
