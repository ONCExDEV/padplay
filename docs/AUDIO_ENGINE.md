# Audio-engine

Code: `src/audio/engine.rs` (mixer), `decode.rs` (symphonia), `resample.rs`, `fx.rs`, `drums.rs`.

- Uitvoer via cpal op het gekozen of standaard-apparaat, stereo f32.
- De mixer werkt met **slots** (liedje, melodie, drums, metronoom, eigen samples) en **groepen** voor
  choke: een nieuwe stem kan eerst zijn groep stoppen. Groepen 70–127 zijn voor geïmporteerde
  projecten (choke per pagina, opnieuw starten per pad).
- Geplande stemmen en gebeurtenissen zijn sample-precies (`schedule` op een frame).
- De audio-callback gebruikt geen locks; gedeelde toestand (positie, luidheid, vertraging) via atomics.
- `output_latency()` geeft de geschatte vertraging tussen callback en hoorbaar geluid; die schatting
  komt van de host en is niet onafhankelijk gemeten.
- Samples van een project worden bij laden volledig gedecodeerd naar f32 in het geheugen, met een
  grens van 20 minuten per sample en 3 GB in totaal (`limits.rs`).
- Offline mengen (`render_offline`) voor WAV-export gebruikt dezelfde mixer.

## Niet aanwezig

- Geen ASIO-keuze in de interface (cpal gebruikt WASAPI).
- Geen meting van knop-tot-geluid-vertraging; zie [PERFORMANCE_BENCHMARKS.md](PERFORMANCE_BENCHMARKS.md).
- Ableton-audio-effecten (EQ, filters, compressie) worden niet nagebootst; alleen versterking.
