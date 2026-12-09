# Agent 2: audio-effecten (A1/A2)

Branch `agent/2`, vertakt van main 33a4f75 (v45). `CONVERTER_VERSION` is niet verhoogd; dat doet
de hoofdsessie bij het samenvoegen. Bestaande omzettingen in de cache krijgen de nieuwe effecten
pas na een nieuwe omzetversie.

## Keuze: vooraf per klank, geen return-bus in de engine

Sends en returns worden vooraf in elke klank gerekend, niet als echte return-bus in de engine.

- **Waarom.** Alles wat PadPlay hier nabootst is lineair en tijdsinvariant: EQ Eight, vaste Auto
  Filter, Reverb, Delay en versterking. Voor lineaire effecten geldt: de som van (klank × send ×
  return-keten) per klank, met volledige staart, is gelijk aan de return-keten op de som van alle
  sends. Zo werkt het ook al voor de galm op spoorniveau (v36).
- **Voordelen.** Geen extra realtime-DSP per return in de audio-thread. Geen wijziging in
  `engine.rs`, dus geen extra vertraging. Het past op de bestaande route `Sample` → `load_sounds`.
- **Nadelen (daarom "Benaderd").**
  - Bij pads breekt loslaten of afknijpen (choke) ook de return-staart af. In Ableton klinkt de
    staart van de return dan door.
  - Niet-lineaire stappen na de send op het spoor of de groep (Compressor, Limiter in de bus)
    werken in PadPlay ook op de return-tak.
  - Meer geheugen: klanken met een send worden als fragment met staart geladen.

## Datamodel

`Sample` heeft een nieuw veld `fx: Vec<SoundFx>` (serde-standaard leeg, dus oude projecten blijven
leesbaar). Het wordt ná `eq` en `reverb` toegepast in `runtime::load_sounds`. `SoundFx` staat in
`src/audio/mastering.rs`:

- `Eq`, `Reverb`, `Delay`, `Saturator`, `Gain`;
- `GainEnvelope`: het volumeverloop van een fader-automatisering;
- `Split(Vec<Branch>)`: parallelle takken, opgeteld, elk met een niveau, een panorama en een eigen
  keten. De staart van de langste tak telt.

De volgorde voor een klank:

1. de padketen (EQ, galm, Delay, Saturator; de binnenste keten eerst);
2. Delay en Saturator op het spoor;
3. het faderverloop (alleen bij clips op de tijdlijn);
4. per groep, van binnen naar buiten: de lineaire effecten van die groep;
5. de splitsing voor de sends.

Bij een splitsing is de droge tak de rest van de route (de buitenste groepen) en is er één tak per
hoorbare send. Een send gaat in Ableton buiten de groep om naar de return. Daarom gelden de
effecten van de groep alleen voor de droge tak.

## Per punt

### 1. Sends en returns: gedaan (benaderd)

- Sends worden gelezen uit `DeviceChain/Mixer/Sends/TrackSendHolder` (`Send/Manual`, `Active`).
  De i-de houder hoort bij het i-de `ReturnTrack`. Een send onder −60 dB telt niet; Ableton's
  "−inf" is −70 dB.
- Pre- of post-fader komt uit `LiveSet/SendsPre/SendPreBool`, per return.
- De return-keten bevat EQ Eight, de vaste Auto Filter, Reverb, Delay of Simple Delay en het
  volume van een Utility. Volume en panorama van de return tellen mee; een return die uit staat
  (`Speaker`) telt niet.
- **Takniveau.** De fader van het padspoor en de versterking van de groepen zitten al in de bus
  na het optellen. Daarom is het niveau van een tak:
  `send × returnvolume × (fader bij post, 1 bij pre) / (fader × groepsversterking daarna)`.
  Zo komt bij de return precies `send × (klank na de devices, met of zonder fader)` aan.
  - Bij audioclips op de tijdlijn zit alleen de fader van het spoor in de versterking.
  - Groepen sturen ook naar returns: hun takken staan in de route ná de effecten van die groep.
- **Rapport.**
  - Een effect op een return met hoorbare sends dat verwerkt is: `<naam> (return met send)`,
    benaderd. Die naam is apart van `(return)`: het rapport voegt regels met dezelfde naam samen.
  - Is de return zonder hoorbare send, dan blijft het `(return)` "Niet nodig", net als eerst.
    Dat wordt nu per return bepaald, niet meer over de hele set.
  - Een effect dat in de return-keten niet na te bootsen is, of een return met hoorbare sends vanaf
    sporen zonder nagebootste klank, wordt "Niet ondersteund" met de reden en de plek.
  - Een send van een return naar een andere return, of een send die niet te bereiken is (fader of
    groep op −∞), geeft een waarschuwing met het aantal.

### 2. Delay en Simple Delay: gedaan (benaderd)

- **Live 10+ Delay** (tag `Delay`):
  - tijd per kant: met sync `DelayLine_SyncedSixteenth{L,R}` als index in 1, 2, 3, 4, 5, 6, 8 of
    16 zestienden, plus `DelayLine_Offset`; zonder sync `DelayLine_Time{L,R}` in seconden;
  - verder Link, `DelayLine_PingPong`, Feedback en DryWet;
  - het filter als banddoorlaat rond `Filter_Frequency` met `Filter_Bandwidth` octaven, in de
    terugkoppeling.
- **Simple Delay** (tag `CrossDelay`): `SyncModeLeft/Right`, `BeatDelayEnumL/R`,
  `NoteOffsetLeft/Right`, `MsDelayLeft/Right`, Linked, Feedback en DryWet.
- **Bewijs voor de indeling.**
  - In Worry! staat preset "Dotted Eighth Note" op index 2, dus 3 zestienden.
  - `DelayLine_TimeL` 0,0221 hoort bij `SimpleDelayTimeL` 22,1 ms in dezelfde set, dus de tijd
    staat in seconden.
  - Ook Simple Delay staat in die preset op `BeatDelayEnumL` 2.
- **DSP.** `apply_delay`: twee lijnen met terugkoppeling. Bij ping-pong gaat de invoer mono naar
  links en wisselt elke echo van kant. De staart loopt tot de echo's onder −80 dB zijn, hooguit
  12 s.
- **Waar het werkt:** op het padspoor, op een audiospoor met clips op de tijdlijn, in de keten van
  een pad (ook in een "All Notes"-pad), op een groep en op een return.
- **Valt af ("Niet ondersteund" met reden):** Freeze en een geautomatiseerde parameter.
- **Benaderd:**
  - modulatie wordt genegeerd;
  - sync volgt alleen het projecttempo, geen tempowissels;
  - de vorm van Dry/Wet is lineair.
- **Ping Pong Delay en Filter Delay uit Live 9 en Echo:** eigen melding "Niet ondersteund". Hun
  parameterindeling is in geen set gecontroleerd, dus ze worden niet gegokt.

### 3. Effecten op een groepsspoor: gedaan (benaderd)

- Reverb, EQ Eight, de vaste Auto Filter, Delay en het Utility-volume op een `GroupTrack` gaan in
  elke klank van de sporen in die groep. Dat geldt voor de pads van het padspoor en voor
  audioclips op de tijdlijn, ook bij geneste groepen.
- Rapport: `Reverb (op de groep)` en `Delay (op de groep)`, benaderd.
- **Niet gedaan:** de fader van een groep voor clips op de tijdlijn. Die werd al niet toegepast;
  bij het padspoor zit hij in de bus, zoals eerst.

### 4. Automatisering: deels gedaan

- **Gedaan:** de volume-automatisering van de fader van een audiospoor met clips op de tijdlijn.
  - Per clip wordt het een `GainEnvelope`: de verhouding tot de opgeslagen fader, die al in de
    versterking zit. Op het projecttempo, lineair tussen de punten, met de staart erbij.
  - De lijn telt in het rapport als gevolgd. In de categorie Automatisering staat
    "N volumelijn(en) …".
- **Benaderd:** Ableton rekent tussen de punten waarschijnlijk niet lineair in versterking. Dat is
  niet gemeten.
- **Niet gedaan, eerlijk gemeld:**
  - **Volume-automatisering van het padspoor.** Die zit in de bus en pads worden live gespeeld,
    dus ze is niet vooraf te rekenen. Ze telt nog als "niet afgespeeld".
  - **Automatisering van effectparameters** (Reverb, Delay, Auto Filter). Het device valt dan af
    en wordt "Niet ondersteund", zoals eerst.
  - **Automatisering van sends en van groepsfaders.** Die tellen als "niet afgespeeld"; het
    send-niveau is de opgeslagen waarde.
  - **Een fader op −∞ met automatisering.** Die blijft stil.

### 5. Overige audio-effecten

- **Saturator: benaderd.**
  - Werkt in de keten van een pad en op het spoor.
  - Leest Drive (`PreDrive`), Output (`PostDrive`), DryWet en Type. Analog Clip, Soft Sine,
    Medium Curve en Hard Curve worden samen één tanh-kromme; Digital Clip wordt een harde grens.
  - Het is niet lineair: per klank klinkt het anders dan op de som zodra klanken overlappen.
  - De volgorde van de type-index en de namen `PreDrive`/`PostDrive` zijn niet in het corpus
    gecontroleerd. Daarom: zonder `PreDrive` geen nabootsing.
  - Sinoid Fold, Waveshaper, automatisering, op een groep of op een return: "Niet ondersteund"
    met reden.
- **"Niet ondersteund", elk met een eigen reden en de plek:**
  - Glue Compressor en Multiband Dynamics: dynamiek op de som, parameters niet gecontroleerd;
  - Gate: hangt af van alle klanken samen;
  - Chorus, Phaser en Auto Pan: de LFO loopt in Ableton met de tijd door, dus vooraf rekenen gaat
    niet;
  - Redux en Overdrive: parameters niet gecontroleerd.
- **Uit:** een effect dat uit staat krijgt "(uit) · Niet nodig", ook Ping Pong Delay, Filter
  Delay en Echo.

### 6. Tests

- **Nieuw in `audio::mastering`, 6 DSP-tests:**
  - `delay_repeats_with_feedback_and_rings_out`
  - `ping_pong_delay_alternates_sides`
  - `delay_filter_takes_low_tones_out_of_the_echoes`
  - `saturator_rounds_off_loud_peaks`
  - `split_adds_a_return_branch_to_the_dry_sound`
  - `gain_envelope_follows_the_fader_line`
- **Nieuw in `project::ableton`, 4 tests met synthetische Live Set-XML:**
  - `delay_devices_are_read_in_ms`: Live 11 Delay en Simple Delay; Freeze en automatisering
    vallen af.
  - `audible_sends_become_parallel_branches_in_the_sound`: drie returns. Twee hebben een hoorbare
    send, één niet. Getest worden pre en post, het returnvolume en -panorama, een Utility op de
    return en het rapport.
  - `group_effects_and_fader_automation_reach_the_arrangement_audio`: een audiospoor met clip in
    een groep, met een Delay op het spoor, een faderverloop, Reverb en EQ op de groep, een send
    van de groep naar een return, en een Chorus met reden.
  - `pad_delay_and_saturator_reach_the_sound`.
- **Totaal:** 381 geslaagd, 7 genegeerd (was 371 + 7 op main). `cargo fmt --check` en
  `cargo clippy --all-targets -D warnings` zijn schoon.

## Compat-rapport

Commando: `--compat-report … --out target\agent2 --no-decode --baseline target\v45\compat-report.json`.

- Alle 18 projecten zijn Speelbaar. Er zijn 0 regressies.
- Er is per project vergeleken met v45 op devices (naam, status, aantal), categorieën (niveau,
  tekst), waarschuwingen, het aantal klanken en de status. Er zijn geen verschillen.
- Dat klopt met het corpus:
  - geen enkele send is hoorbaar; alle sends staan op −70 dB;
  - Delay en Simple Delay staan alleen op returns zonder hoorbare send;
  - op de groepen staat geen galm of Delay, anders was de rapportnaam veranderd in "(op de
    groep)".
- Een EQ Eight op een groep zou in het rapport niet opvallen: die stond al als "benaderd". Of het
  corpus er een heeft, is niet apart nagekeken. Het aantal klanken is wel gelijk gebleven.
- De nieuwe paden worden dus vrijwel alleen door de unittests gedekt.

## Niet bewezen

- Niets is beluisterd en niets is gemeten tegen Ableton: galm, delay, saturator, takniveaus en
  het faderverloop zijn eigen nabootsingen.
- Een set met echte hoorbare sends is er niet. De send-route is alleen met synthetische XML
  getest.
- Niet gecontroleerd, wel aangenomen:
  - de index van de Saturator-types en de namen `PreDrive`/`PostDrive`;
  - dat de offset van Delay als fractie wordt bewaard (bij |waarde| > 1 als procent gelezen).
- De volgorde tussen een Saturator op het spoor en de galm of EQ op hetzelfde spoor gaat
  verloren: EQ en galm staan in hun eigen velden en komen eerst. Voor lineaire effecten maakt dat
  niets uit, voor de Saturator wel.

## Samenvoegen

- **Raakvlak met agent 1 (arrangement-audio):** in `arrangement_clip` zijn twee regels gewijzigd:
  `timeline_effects(track, beat)` in plaats van `track_effects(track)`, en `fx` in de
  `Sample`-literal.
- **Alle `Sample`-literals hebben `fx: Vec::new()` gekregen:** `diagnose.rs`, `model.rs`,
  `runtime.rs` en `unipack.rs`.
- **`runtime::load_sounds`:** een klank met `fx` wordt net als met galm als fragment met staart
  geladen. `fx` zit ook in de cachesleutel.
