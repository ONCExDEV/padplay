# Prestaties

Gemeten op 2026-12-05 met `--compat-report`, **debug-build** (opt-level 1, afhankelijkheden 3),
Windows 11. Release zal sneller zijn; dat is niet apart gemeten. Eén meting per project, geen
gemiddelde.

| Project | Import (ms) | Samples | Samples decoderen (ms) | Samplegeheugen (MB) | Lichtgebeurtenissen |
|---|---|---|---|---|---|
| Bilewater | 606 | 211 | 2897 | 88 | 100.457 |
| Carol of the BASS | 474 | 321 | 2341 | 138 | 83.122 |
| Dash | 326 | 224 | 1310 | 74 | 91.056 |
| Senorita | 345 | 186 | 4408 | 252 | 20.968 |
| xenogenesis | 144 | 125 | 670 | 40 | 33.398 |

## Niet gemeten

- Vertraging van knop tot geluid en tot licht op echte hardware.
- CPU-belasting van de audio-callback.
- Opstarttijd van de app.
