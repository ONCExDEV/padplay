# Ronde agent 1 — arrangement-audio (A3)

Branch `agent/1` (vanaf main 33a4f75). Omzetversie niet verhoogd (blijft 45).

## Wat er gedaan is

### 1. Warp-modi — gedaan, benaderd

- Nieuw: `src/audio/warp.rs`. Een arrangement-audioclip wordt bij het laden één keer
  voorberekend tot een klank die precies zo lang duurt als in het arrangement
  (`Sample.render`, een lijst stukken met tijd, bronpositie en snelheid).
- Beats (0), Tones (1), Texture (2), Complex (4) en Complex Pro (6) houden de toonhoogte:
  eigen WSOLA-tijdrekken (Hann-venster 46 ms, 50 % overlap, zoeken ±11 ms, grof op
  gedecimeerd mono en daarna fijn). Re-Pitch (3) en clips zonder Warp lezen varispeed
  (nieuwe `resample::Reader`, venster-sinc met wisselende snelheid): toonhoogte gaat mee.
- Warp volgt het tempo van het arrangement inclusief de tempokaart (sprongen en
  hellingen; een helling wordt per 1/8 tel in stukken gedeeld).
- Transpositie (PitchCoarse/PitchFine) gaat daarna via de bestaande herbemonstering.
- Clips die al exact waren (één stuk, geen fades, eigen tempo) blijven de oude snelle weg
  gaan (`ClipSound::Plain`), dus niets verandert voor het corpus.
- Benaderd: Ableton's eigen algoritmen (transiënten bij Beats, korrels bij Texture,
  formanten bij Complex Pro) worden niet nagebootst; alle modi met toonhoogtebehoud
  gebruiken dezelfde WSOLA. Gemeld als `Warp <modus> (tijdrekken)`.

### 2. Warpmarkers met wisselende verhoudingen — gedaan

- Tussen elk paar markers een eigen snelheid; stukken worden gesplitst op markers,
  tempopunten en luspassages. Kapotte markers (niet stijgend, NaN) → clip overgeslagen
  met waarschuwing. Re-Pitch met wisselende snelheid gemeld als benaderd
  (`Warp Re-Pitch (wisselende snelheid)`): snelheid en toonhoogte springen per stuk,
  niet in Ableton nagemeten.

### 3. Cliplussen — gedaan, benaderd

- LoopOn, LoopStart/LoopEnd en StartRelative; gewarpt in clip-tellen, zonder Warp in
  seconden van het bestand. Bij elke lussprong een vloeiende overgang van 2 ms.
  Gemeld als `Cliplus (arrangement)` (die 2 ms is een eigen keuze).

### 4. Fades — gedaan, benaderd

- Fade In/Out uit `Fades` (FadeInLength/FadeOutLength), lineair. Kromming
  (CurveSkew/Slope ≠ 0) wordt lineair benaderd en apart gemeld.
- Crossfade (`CrossfadeInState`) tussen aangrenzende clips op hetzelfde spoor: de vorige
  clip loopt half over de grens door, de volgende begint half ervoor.
- Standaardfades / oude `Fade`-vlag: 4 ms declick.
- Niet nagemeten, aannames: lengte in tellen bij Warp aan en in seconden bij Warp uit;
  symmetrische crossfade over FadeInLength; 4 ms declick.

### 5. Tempo Changer bij vrij spelen — deels

- Statisch gelezen uit de Set (de .amxd is alleen als tekst bekeken, nooit uitgevoerd):
  - v1.0: tempo = parameter "Multi Sample Cycle Length", direct bij een noot-aan;
  - 2020: blob `live.dial` (tempo), `live.dial[1]` (overgang, ms), `live.dial[2]`
    (vertraging, ms); de patch zet het tempo elke 50 ms lineair richting het doel.
- Nieuwe actie `Action::SetTempo { bpm, ramp_ms, delay_ms }`, alleen in Spelen (niet in
  Automatisch/Leren, daar geldt de tempokaart). De runtime houdt een eigen vrij tempo
  bij, telt de overgang in stappen van 50 ms af, laat knipperen/pulseren zonder sprong
  doorlopen en zet bij opnieuw starten het projecttempo terug. Lichtclips in tellen die
  ná de wissel starten volgen het nieuwe tempo; lopende clips en klanken niet.
- Werkt alleen als de Tempo Changer in de keten van een pad staat (Squid Game: pad 36
  op pagina 1 → 150 BPM; pad 51 op pagina 2 → 172 BPM in 11,95 s).
- Niet gedaan: Tempo Changers op een eigen spoor achter een ketenkiezer (Save Yourself,
  "Tempo Adjust") en die op de Main IN van Squid Game (noot 28, geen pad). Bij Save
  Yourself zou een druk bij vrij spelen met de opgeslagen kiezer toch 160 BPM zetten, gelijk
  aan het begintempo; de geautomatiseerde kiezer wordt niet gevolgd. Eerlijk gemeld in het
  rapport.

## Getest

- `cargo test --locked --offline`: 387 geslaagd, 0 mislukt, 7 genegeerd (16 nieuwe tests:
  13 in `warp.rs`/`clip_audio.rs`, 2 in `ableton.rs`, 1 in `runtime.rs`).
- `cargo fmt --check` en `cargo clippy --locked --offline --all-targets -- -D warnings`: schoon.
- Tests met synthetische WAV's: toonhoogte en lengte bij rekken, Re-Pitch 300→450 Hz,
  wisselende markers, tempokaart met sprong en helling, lussen, fades, crossfades,
  declick, ongeldige renders geweigerd, volledige import + `load_sounds` (400 Hz blijft
  400 Hz bij Complex op 90 BPM; Re-Pitch-lus 300 Hz), Tempo Changer v1.0 en 2020 in een
  padketen, runtime-overgang in 50 ms-stappen.

## Compat-rapport (t.o.v. v45)

Alle 18 Speelbaar, `regressions` leeg. Verschillen:

- Vize - Stars: 4 clips met fade → `Clipfades (arrangement)` benaderd; gebied Audio
  "Werkt" → "Deels". De fades klinken nu (eerder genegeerd); het label is lager omdat de
  eenheid en kromming niet nagemeten zijn.
- El Profesor: idem met 1 clip.
- Squid Game: 2 Tempo Changers in padketens nu `Tempo Changer (vrij spelen)` (benaderd),
  1 (Main IN) blijft benaderd met nieuwe toelichting; licht-events in de simulatie
  51844 → 52364, omdat na de druk op pad 36/51 lichtclips op het nieuwe tempo lopen.
- Save Yourself: alleen de toelichting van `Tempo Changer` is aangepast.
- Nieuwe oorzaken: `area:Audio:partial`, `device:Clipfades (arrangement)`,
  `device:Tempo Changer (vrij spelen)` (57 → 60).

## Open / niet bewezen

- Niets is in Ableton nagemeten of met een echte Launchpad/geluidskaart beluisterd.
- Het corpus bevat geen lussen, wisselende markers, transpositie of crossfades: die paden
  zijn alleen met synthetische tests gecontroleerd.
- Fade-eenheden, crossfade-vorm en declicklengte zijn aannames.
- WSOLA klinkt anders dan Ableton's Beats/Complex(-Pro); transiënten kunnen uitsmeren.
- Tempo Changer op een eigen spoor of via Main IN, en geautomatiseerde kiezers ervoor:
  niet gevolgd bij vrij spelen.
- Klanken die al spelen of later starten worden niet verschoven bij een tempowissel.
