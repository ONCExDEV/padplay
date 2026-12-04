# Onderzoek: instrumenten, drums en een "FL Studio"-achtige PadPlay

Stand: 3 december 2026.

**Update 4 december 2026:** deze punten zijn nu gebouwd:

- **Stap 1:** GeneralUser GS met rustysynth, als download in de app.
- 11 ingebouwde synths.
- De stappen-sequencer (tab *Beat maken*) met patronen, rij, pianorol, opnemen, swing,
  WAV-export en de Launchpad-weergaven Stappen, Drumpads en Toetsen.

**Update 4 december 2026 (later die dag):** ook deze punten zijn gebouwd:

- **MIDI-export** van beats en van piano-opnames.
- **Effecten per spoor** zonder extra crate: galm, echo, helderheid, lage tonen weg, vervorming en
  links/rechts. Galm en echo zijn een gedeelde eenheid voor alle sporen.
- Een **virtuele piano** (tab *Piano*), te bespelen met het pc-toetsenbord, de muis, de Launchpad of
  een USB-MIDI-keyboard (plug and play).

Nog open zijn de instrumentenwinkel (stap 2), HT-Demucs en sidechain voor de kick.

Het oorspronkelijke onderzoek staat hieronder.
Licenties en groottes komen uit de bronnen onderaan. Controleer de licentie in het bestand zelf
voordat iets echt in de app komt.

## Korte conclusie

1. **Drums**: PadPlay heeft nu ingebouwde, berekende drumklanken (22 stuks, 0 MB extra). Die
   werken altijd. Een goede **AI-scheiding** (HT-Demucs) maakt "drums uit het liedje" pas echt
   bruikbaar, maar kost ongeveer 200 MB extra download.
2. **Instrumenten (piano, strijkers, trompet, synth, gitaar…)**: de beste eerste stap is **één
   SoundFont**, namelijk *GeneralUser GS* (ongeveer 30 MB, alle 128 General-MIDI-instrumenten
   plus drumkits). Die speel je af met de Rust-bibliotheek **rustysynth** (MIT, puur Rust, geen
   extra DLL's).
3. **Mooiere losse instrumenten** zijn optionele grote downloads: VCSL en VSCO 2 CE (CC0, dus
   helemaal vrij) en Salamander Grand Piano (CC-BY, naam vermelden).
4. **"FL Studio, maar makkelijk"**: bouw dit op de engine die PadPlay al heeft, met een
   stappen-sequencer op het Launchpad-raster, patronen, een kleine pianorol en de bestaande
   looper. Gebruik bestaande open-source DAW's alleen als inspiratie: hun code is GPL, en
   overnemen zou PadPlay ook GPL maken.

## 1. Drums

| Optie | Grootte | Kwaliteit | Licentie | Opmerking |
|---|---|---|---|---|
| Ingebouwde synthese (nu in PadPlay) | 0 MB | schoon, 808/909-achtig | eigen code | per pad te stemmen, korter of langer te maken |
| HPSS-scheiding (nu in PadPlay) | 0 MB | matig: stemmen en gitaar lekken mee | eigen code | alleen goed genoeg om klappen aan te wijzen |
| HT-Demucs via ONNX (`stem-splitter-core`) | ongeveer 209 MB model + ONNX Runtime | zeer goed: 4 sporen (drums, bas, overig, zang) | MIT (Demucs); controleer de licentie van de modelbestanden | duurt op de CPU ongeveer even lang als het liedje of korter; resultaat per liedje bewaren |
| Alleen het drum-model (`htdemucs-ft-drums-onnx`) | kleiner per model | best voor drums | zie de modelpagina | alleen het drumspoor is betrouwbaar |
| Virtuosity Drums (Versilian) | grote download | echt akoestisch drumstel | CC0 | SFZ-formaat |

Gratis 808/909-sample-packs (MusicRadar, Bedroom Producers Blog) zijn **niet** CC0. Je mag ze
vaak in muziek gebruiken, maar niet in een app meeleveren. Iemand kan ze wel zelf per pad laden:
dat kan al via "Eigen bestand".

**Advies:** een optionele knop "AI-scheiding downloaden (± 200 MB)" in Instellingen. Daarna
gebruiken "Melodie zonder drums" en "Uit het liedje" automatisch Demucs in plaats van HPSS.

## 2. Instrumenten

| Bron | Wat | Grootte | Licentie | Afspelen |
|---|---|---|---|---|
| **GeneralUser GS** | 128 GM-instrumenten + drumkits | ongeveer 30 MB | eigen licentie, ruim (ook commercieel); de maker weet niet van elk sample de herkomst zeker | `rustysynth` (SF2) |
| MuseScore_General / FluidR3_GM | zelfde soort GM-set, groter | 35–140 MB | MIT | `rustysynth` |
| **VCSL** (Versilian Community Sample Library) | orkest- en wereldinstrumenten, percussie | ongeveer 5 GB | CC0 | SFZ + WAV (eigen eenvoudige SFZ-lezer nodig) |
| VSCO 2 Community Edition | kamerorkest | ongeveer 3 GB | CC0 | SFZ |
| Salamander Grand Piano | concertvleugel | 1–2 GB | CC-BY 3.0 (naam vermelden) | SFZ (FLAC-versie) |
| Freesound | losse geluiden | per geluid | per geluid CC0, CC-BY of CC-BY-NC | de API-voorwaarden verbieden het doorgeven van geluiden; alleen laten zoeken en laten downloaden door de gebruiker zelf |

**Advies:**
- **Stap 1:** GeneralUser GS als één optionele download, met rustysynth. Daarmee heb je in één
  keer piano, strijkers, trompet, synths, bas, gitaar en orgel, en ook General-MIDI-drumkits.
  rustysynth rendert realtime naar dezelfde mixer als de drums.
- **Stap 2:** een "Instrumentenwinkel" in de app, met per instrument een losse download uit VCSL
  of VSCO 2 (CC0, dus zonder gedoe). Salamander alleen met naamsvermelding in "Over".

## 3. Rust-bouwstenen

| Crate | Waarvoor | Licentie |
|---|---|---|
| `rustysynth` | SoundFont (SF2) afspelen, ook MIDI-bestanden | MIT |
| `fundsp` | synthesizers en effecten (filter, galm, delay, chorus) als graaf | MIT/Apache |
| `cpal` | geluidskaart (gebruikt PadPlay al) | Apache-2.0 |
| `stem-splitter-core` | Demucs-scheiding via ONNX Runtime | zie de crate |
| `kira` | geluid voor games; niet nodig, onze eigen mixer kan meer | MIT/Apache |

## 4. Een makkelijke "FL Studio" in PadPlay

Bestaande open-source DAW's zijn LMMS (C++, GPL), Zrythm (C++, AGPL) en Meadowlark (Rust,
onaf). Ze zijn handig om ideeën op te doen. Hun code overnemen maakt PadPlay ook GPL, dus
**niet kopiëren**.

Wat PadPlay al heeft: een mixer met slots en choke-groepen, een drumkit, een looper met 4
sporen en quantize, een metronoom, opnemen naar WAV, lichteffecten per pad en de Launchpad als
invoer.

Voorstel, in volgorde:
1. **Stappen-sequencer (Beat maken):** het Launchpad-raster wordt 16 stappen × 4 rijen per
   kitpad, of 8×8 met paginering. Tik een stap aan en hij gaat aan. Afspelen gaat met de
   bestaande looper-klok. Dit past perfect bij een Launchpad.
2. **Patronen:** meerdere beats bewaren (A, B, C…) en in een rijtje zetten (song-modus).
3. **Instrument-sporen:** een spoor speelt een SoundFont-instrument. Het raster is dan een
   toonladder-toetsenbord (8×8 in kwarten, zoals de "Note"-modus van de Launchpad). Inspelen
   gaat met de bestaande opname, en met quantize.
4. **Mini-pianorol** in de Studio om noten te verschuiven en langer of korter te maken.
5. **Effecten per spoor** met `fundsp`: filter, galm, delay en sidechain voor de kick.
6. **Export** naar WAV (bestaat al) en naar MIDI.

## Bronnen

- [GeneralUser GS (GitHub-spiegel)](https://www.github.com/ad-si/GeneralUser)
- [GeneralUser GS-licentie (ScanCode)](https://scancode-licensedb.aboutcode.org/generaluser-gs-2.0.html)
- [rustysynth (GitHub)](https://github.com/sinshu/rustysynth)
- [rustysynth (lib.rs)](https://lib.rs/crates/rustysynth)
- [stem-splitter-core (docs.rs)](https://docs.rs/crate/stem-splitter-core/1.2.0)
- [HT-Demucs drums-model, ONNX (Hugging Face)](https://huggingface.co/StemSplitio/htdemucs-ft-drums-onnx)
- [demucs-onnx (PyPI)](https://pypi.org/project/demucs-onnx/)
- [demucs-rs (GitHub)](https://github.com/nikhilunni/demucs-rs)
- [VCSL (GitHub)](https://github.com/sgossner/VCSL)
- [VCSL (Versilian Studios)](https://versilian-studios.com/vcsl/)
- [VSCO 2 Community Edition](https://versilian-studios.com/vsco-community/)
- [Salamander Grand Piano (SFZ Instruments)](https://sfzinstruments.github.io/pianos/salamander)
- [Salamander Grand Piano (GitHub)](https://github.com/sfzinstruments/SalamanderGrandPiano)
- [Freesound API-voorwaarden](https://freesound.org/help/tos_api)
- [Freesound (Wikipedia)](https://en.wikipedia.org/wiki/Freesound)
- [Gratis 808-samples (Bedroom Producers Blog)](https://bedroomproducersblog.com/2016/10/26/free-808-samples/)
- [fundsp (docs.rs)](https://docs.rs/fundsp)
- [cpal (docs.rs)](https://docs.rs/crate/cpal/latest)
- [Meadowlark (GitHub)](https://github.com/fwcd/meadowlark)
- [Zrythm (GitHub)](https://Github.com/zrythm/zrythm)
