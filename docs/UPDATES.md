# Updates via GitHub Releases

PadPlay kijkt bij elke start of er een nieuwere versie is. Is die er, dan verschijnt bovenin de balk
**Update beschikbaar** met de knoppen **Bijwerken en herstarten** en **Later**.

## Privé broncode, publieke releases

- De broncode blijft in de **private** repo `ONCExDEV/padplay`.
- De releases staan in een aparte **publieke** repo `ONCExDEV/padplay-releases`, met alleen
  `padplay.exe` en `padplay.exe.sha256`. Daar staat geen broncode in.
- Waarom niet de private repo zelf: bestanden van een private repo kun je alleen met een token
  downloaden. Dat token zou in de `.exe` moeten zitten, en iedereen met de `.exe` zou er je
  broncode mee kunnen lezen.

## Hoe de app bijwerkt (`src/update.rs`, `src/ui/updater.rs`)

1. **Bij het opstarten:** een achtergrondvraag aan
   `https://api.github.com/repos/ONCExDEV/padplay-releases/releases/latest`.
   - De vraag gaat via `curl.exe` uit Windows (`System32`), zonder token en met als User-Agent
     alleen "PadPlay-updater".
   - Geen internet of nog geen release (404): geen balk en geen foutmelding.
2. **Of het een update is:** de tag (bijv. `v0.2.0`) wordt als versienummer vergeleken met de
   versie in `Cargo.toml`. Concepten (draft) en pre-releases tellen niet mee.
3. **Bijwerken en herstarten:**
   - `padplay.exe` wordt gedownload naar `padplay.exe.new`, naast de huidige exe. Alleen
     `https://github.com/...`-adressen worden gebruikt.
   - Controle: dezelfde grootte als in de release, het moet een Windows-programma zijn ("MZ"), en
     de SHA-256 moet kloppen als de release `padplay.exe.sha256` heeft. Bij een fout wordt het
     bestand gewist en blijft alles zoals het was.
   - De draaiende exe wordt hernoemd naar `padplay.exe.old` (Windows staat dat toe) en de nieuwe
     komt op zijn plek. Lukt dat niet, dan komt de oude terug.
   - De nieuwe exe start met `--after-update`. Die wacht tot de oude versie is afgesloten; de oude
     sluit netjes af en bewaart instellingen en bibliotheek.
   - Bij de volgende start worden `padplay.exe.old` en een eventuele `padplay.exe.new` opgeruimd.
4. Met de omgevingsvariabele `PADPLAY_NO_UPDATE` wordt niet gecontroleerd.

## Een release maken

1. Verhoog `version` in `Cargo.toml` (bijv. `0.1.0` → `0.2.0`) en bouw één keer zonder `--locked`,
   zodat `Cargo.lock` de nieuwe versie krijgt.
2. Sluit PadPlay en voer `scripts\release.ps1` uit. In `target\dist` komen `padplay.exe` en
   `padplay.exe.sha256`.
3. Maak op GitHub in `ONCExDEV/padplay-releases` een nieuwe release met tag `v0.2.0` en upload
   beide bestanden.

## Beperkingen

- Windows SmartScreen kan een niet-ondertekende `.exe` uit het internet de eerste keer
  waarschuwen.
- Staat PadPlay in een map zonder schrijfrechten (bijv. `Program Files`), dan kan het bestand niet
  vervangen worden. De app meldt dat en blijft op de oude versie.
- GitHub staat zonder login 60 vragen per uur per IP-adres toe; één vraag per start is ruim
  genoeg.
