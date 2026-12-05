# Muziekbronnen

## Huidige stand

PadPlay heeft **geen** koppeling met Spotify, YouTube Music of een andere online dienst, en geen
netwerkcode. Muziek komt uit lokale bestanden die de gebruiker zelf toevoegt (één muziekmap die
gevolgd wordt, of slepen).

## Uitgangspunten voor later

- Alleen officiële, geautoriseerde API's en voorbeeldfragmenten (previews) die de dienst zelf
  aanbiedt.
- Geen downloaden of omzetten van beschermde streams. Omzetten naar MP3 (192 kbps) alleen voor
  audio waarvoor de gebruiker de rechten heeft.
- Sleutels en tokens in de beveiligde opslag van Windows, nooit in projectbestanden of logboeken.
- Muziekbibliotheek en projectbibliotheek blijven gescheiden (dat is nu al zo: `song/library.rs`
  tegenover `project/store.rs`).

Niets hiervan is gebouwd; zie [IMPLEMENTATION_PROGRESS.md](IMPLEMENTATION_PROGRESS.md).
