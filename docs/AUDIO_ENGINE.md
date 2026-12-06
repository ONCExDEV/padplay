# Audio-engine

Code: `src/audio/engine.rs` (mixer), `decode.rs` (symphonia), `resample.rs`, `fx.rs`, `drums.rs`.

- Uitvoer via cpal op het gekozen of standaard-apparaat, stereo f32.
- De mixer werkt met **slots** (liedje, melodie, drums, metronoom, eigen samples) en **groepen** voor
  choke: een nieuwe stem kan eerst zijn groep stoppen. Groepen 70–127 zijn voor geïmporteerde
  projecten (choke per pagina, opnieuw starten per pad).
- Arrangementclips krijgen een eigen groep voor Stop. Hun audio kan overlappen en de clips
  lopen op dezelfde transportklok als geplande padacties en paginawissels.
- Geplande stemmen en gebeurtenissen zijn sample-precies (`schedule` op een frame).
- De audio-callback gebruikt geen locks; gedeelde toestand (positie, luidheid, vertraging) via atomics.
- `output_latency()` geeft de geschatte vertraging tussen callback en hoorbaar geluid; die schatting
  komt van de host en is niet onafhankelijk gemeten.
- Samples van een project worden bij laden volledig gedecodeerd naar f32 in het geheugen, met een
  grens van 20 minuten per sample en 3 GB in totaal (`limits.rs`).
- Vaste grove en fijne Simpler-transpositie wordt vooraf geresampled. Start- en eindposities
  schalen mee. Clips op de arrangementtijdlijn gebruiken hun eigen bronpositie en lengte.
- Offline mengen (`render_offline`) voor WAV-export gebruikt dezelfde mixer.

## Ableton-effecten van geïmporteerde projecten (`src/audio/mastering.rs`)

Projectklanken en arrangement-audio spelen op een gedeeld mixerkanaal (`BUS_PROJECT`).
De keten bevat voor het padspoor de volgende stappen:

1. devices van het audiospoor (Limiter, Utility), dan de fader;
2. de groepen waar het spoor in zit;
3. de master (devices, dan fader).

Arrangementclips nemen het opgeslagen clipvolume, spoorvolume en panorama over. Eigen
apparaten en effecten per arrangementspoor ontbreken.

Lineaire versterking tussen twee Limiters wordt samengevoegd. Gemeten in de vijf projecten: overal
Limiter +3/+4 dB met plafond −0,3 dB, 3 ms vooruitkijken, release 300 ms (auto), plus een Limiter op
de master.

- **Limiter**: eigen begrenzer met vooruitkijken. Hij komt nooit boven het plafond: een
  minimumfilter over het vooruitkijkvenster, daarna gladgemaakt over hetzelfde venster. Links en
  rechts zijn gekoppeld. Ableton's automatische release wordt benaderd met de ingestelde release.
  Het vooruitkijken (3 ms) komt bovenop de vertraging van dat kanaal, net als in Ableton.
- **EQ Eight**: bij het laden toegepast op de klank. Een EQ is lineair, dus vooraf of live rekenen
  maakt geen verschil. Alleen de stereostand (L/R en M/S worden gemeld).
  - Filters volgens de bekende "Audio EQ Cookbook"-formules.
  - 48 dB-filters zijn vier Butterworth-stappen; de Q schaalt die stappen. Dat laatste is een aanname.
  - De volgorde van de filtertypes is aangenomen zoals in de keuzelijst (0 = 48 dB low cut … 7 = 48 dB
    high cut).
  - Niet vergeleken met Ableton's eigen uitvoer.
- **Utility**: alleen volume en dempen. Als breedte, balans, mono en fase op hun neutrale waarde staan
  (zo in alle vijf projecten), is dat exact.

## Niet aanwezig

- Geen ASIO-keuze in de interface (cpal gebruikt WASAPI).
- Geen meting van knop-tot-geluid-vertraging; zie [PERFORMANCE_BENCHMARKS.md](PERFORMANCE_BENCHMARKS.md).
- Andere Ableton-audio-effecten (Auto Filter, compressie, galm …) worden niet nagebootst.
- Geen klankvergelijking met Ableton (geen golden audio-bestanden).
