# Agent 3: resterende Kaskobi-lichtdevices

Branch `agent/3`, vanaf main 33a4f75. Alles statisch: de .amxd-bestanden zijn alleen gelezen
(Latin-1, `"patcher"` gezocht, accolades buiten strings geteld), nooit uitgevoerd. De opname
`ableton-main-out.mid` van xenogenesis (96 per tel, 145 BPM) is alleen gelezen.
`CONVERTER_VERSION` is niet verhoogd.

## 1. Resonator v3.0.1

Eén model (`SyncedGradient` in `src/project/resonator.rs`) voor de hele patch. Wat de patch
eenduidig laat zien, wordt nagebootst; de rest wordt geweigerd met een reden in het rapport
(`Resonator::read` geeft die reden, het rapport zet hem achter de vaste uitleg).

| Instelling | Uitkomst | Gevolgde patchobjecten |
| --- | --- | --- |
| Square | nagebootst: ring k = alle pads op Chebyshev-afstand k (`InvSquare` gespiegeld zoals `InvDiamond`) | `p Square`, `p InvSquare`, `uzi`-bereik dx, dy ∈ [−10, 9] |
| SingleLED, `pictctrl[16]` | worden niet gelezen: ze hebben geen patchkabels | obj-386, obj-258 |
| AutoStep | nagebootst: stappen = grootste van x+1, 10−x, 10−y, y+1 over de assen die openstaan | obj-4 → `+ 1` → gates 30/40, `p GetDistanceFromEdge` (obj-46/52), `p AxisMeasurement` |
| LPEdges | nagebootst: 0 = alleen noten 36–99, 1 = ook de randknoppen die de tabel kent en PadPlay kan tonen | obj-100 (gate), `split 36 99`, `p XYtonote` (`table[10]`, `table[6]`) |
| TriggerMode 1 | nagebootst: een noot-uit van de golf wordt noot-aan 127 en na de makenote-duur een noot-uit | `p PressBehaviour` (obj-89): `zl.rev`, `route 0`, `t i 127`, `makenote` |
| ColourMode 0 | nagebootst: de golfnoten gaan zonder `p Colour` naar `midiformat`; de aanslag is de kleur, 0 = uit | obj-250 → `+ 1` → gate obj-248 |
| Launchpad Position ≠ 13 | geweigerd: de verschuiving van `p PositionCorrection` geeft indexen buiten de tabel; het gedrag hangt af van hoe Max `table` dan afkapt | `join` obj-190, `p PositionCorrection` |
| Device ≠ 0 | geweigerd (Launchpad Extended, Piano, Raw MIDI: andere indeling) | `live.menu` Device, `---ResonatorMode` |

Verder:

- Naar binnen zonder vorm geeft geen lampjes: `p Single` (obj-244) geeft de pad alleen naar buiten.
  Een uit-golf naar binnen zonder vorm bereikt de pad dus nooit. Met NoteOnLoop en `Time` loopt de
  lus dan door, tot de grens van 256 rondes in PadPlay.
- `Hold` met ColourMode 0 of TriggerMode 1: de uit-golf na het loslaten is een eigen lichtclip in
  `release` van de pad. Het nieuwe clipveld `takes_over` (serde-standaard `false`) laat de speler het
  lampje overnemen van de clip van de druk, op het moment dat de uit-golf het bereikt.
- ColourMode 0 met `Time` stuurt noten uit (`sends_notes`), zodat een Iris direct erna ze kleurt. Met
  `Hold` niet, want de uit-golf hangt dan aan het loslaten.
- De aanslag van de route gaat nu mee naar de Resonator. Hij telt alleen bij ColourMode 0.
- Randen in `p XYtonote`: codes 1..8 geven ook 12..19 (`table[6]`), en code 99 geeft 27. Die hebben
  geen plek in de lay-out en worden overgeslagen. Noten 0..25 zouden op (0,0) vallen; PadPlay laat ze weg.

## 2. Resonator v3.0 (xenogenesis, Carol of the BASS, Fork Funeral, Squid Game)

v3.0 is dezelfde patch met andere parameternamen. Die zijn per object gelezen; zie `V30_NAMES`,
bijvoorbeeld `lppos` = `live.numbox[1]`, links = `pictctrl[8]` en NoteOnLoop = `live.text[34]`.
v3.0 gebruikt nu hetzelfde model als v3.0.1, met de opgeslagen kleuren, tijden en NoteOnLoop. De
vingerafdruk van de standaardtabellen en de menucontrole blijven. Het oude gemeten profiel (vaste
cyaan/gele reeks per helft, Family/Look) is verwijderd; het was fout voor Carol (palet 3,2,1),
Fork Funeral, Squid Game (palet 3,2,1, LPEdges) en de losse richtingen.

Ik heb het model met de opgeslagen instellingen van xenogenesis vergeleken met de Ableton-opname
(test `v30_model_matches_the_ableton_recordings`):

- Losse puls op noot 99: zelfde kleuren, 8 tick per stap, uit op 60–62.
- Kruis met twee stappen vanaf 99: zelfde kleuren, buren één stap later, uit op 41,5.
- Kruis naar binnen vanaf 36: 15 lampjes, 71 en 64 op 0, 36 op 83. De kleurstap van 87,3 ms is
  20,26 tick; PadPlay rondt die af op 1/192 tel, waardoor de derde kleur 1,5 tick afwijkt.
- Lijn vanaf 67 met NoteOnLoop: noot 99 start op 54, herstart op 148 en gaat uit op 248, zoals in de
  opname. Het oude model miste die lus.
- Het laatste "uit" van een ronde komt in Ableton steeds ongeveer 5 tick (21,5 ms) later dan de
  patch voorspelt. Een herstart komt niet later. Die vertraging is alleen voor v3.0 overgenomen
  (`V30_OFF_LAG_US`). Bilewater (v3.0.1) blijft daardoor ongewijzigd.

De namen in het rapport blijven per vorm gelijk: puls, lijn, kruis, één richting. Bijzondere
standen staan in de uitleg, bijvoorbeeld "ook: randknoppen".

## 3. Grid Filter (Toggle/Filter tijdens het spelen): niet gedaan

De patch heb ik wel gelezen:

- `gate 2` (`modetoggle[3]` + 1).
- Filter: opzoeken in `table ---Filters` en `route 1`. Noot-aan en noot-uit gaan door als de cel 1 is.
- Toggle: aanslag 0 valt weg. Een noot-aan draait de cel om (`sel 0 1` → `t 1` / `t 0`) en stuurt niets door.

Met een vaste stand doet PadPlay al wat de patch doet:

- In Filter kan de matrix niet veranderen, want alleen Toggle verandert hem.
- In Toggle gaat er niets door.

Het verschil bestaat alleen als de stand geautomatiseerd of via MIDI-toewijzing wordt gewisseld. Dat
komt niet voor in de 18 projecten. Nabootsen vraagt een actie die de hele keten na de Grid Filter per
toonhoogte achter een toestand zet (een matrix per Grid Filter in de speler), plus een keuze per druk
via de automatisering. Daarvoor moeten alle lichtdevices na de Grid Filter in `ableton.rs`, het model
(flat/validate/visit), `runtime.rs` en `apollo_play` worden aangepast. Dat is te breed naast het werk
van de andere agents in dezelfde bestanden. Zo'n Grid Filter blijft dus "onbekende matrix of
geautomatiseerde Grid Filter-stand" (Niet ondersteund) en de keten erna is niet direct. Er zijn geen
synthetische tests voor gemaakt.

## 4. Iris na dynamische MIDI-devices

De Iris-patch gebruikt de binnenkomende aanslag alleen als aan/uit (`> 0`) en haalt de kleuren uit
zijn tabellen. Een Velocity die PadPlay niet kan volgen (Random, Drive, Compand, of een
geautomatiseerde of via een macro bewogen instelling) blijft nu `direct` als aan alle drie de
voorwaarden is voldaan:

- de stand (`Operation`) staat vast en is niet Gate, dus er valt geen noot weg;
- er volgen alleen vaste notenbewerkingen;
- daarna komt een Iris.

Live-noten hebben aanslag 1–127, dus de Iris ziet steeds "aan". De route en de timing veranderen
niet. In het rapport heet het device "… (voor Iris)", Niet nodig. De test is
`dynamic_velocity_before_iris_does_not_change_the_light`: Clip en Fixed geven hetzelfde Iris-licht,
Gate wordt geweigerd.

Niet gedaan:

- MIDI Random met kans 0 vóór een Iris.
- Arpeggiator en Note Length met dynamische instellingen: die veranderen de timing, en die telt bij de Iris wel.

## Tests

- `cargo test --locked --offline`: 374 geslaagd, 7 genegeerd.
- `cargo fmt --check`: in orde.
- `cargo clippy --locked --offline --all-targets -- -D warnings`: in orde.

Nieuwe of herschreven tests:

- In `resonator.rs`:
  - `v301_settings_are_read_and_unclear_ones_refused_with_a_reason`
  - `v30_names_read_the_same_settings`
  - `v30_model_matches_the_ableton_recordings`
  - `square_rings_are_chebyshev_distances`
  - `auto_steps_reach_the_edge_on_the_open_axes`
  - `edges_start_and_light_the_border_buttons`
  - `colour_mode_zero_passes_the_velocity_as_colour`
  - `trigger_mode_restarts_the_colours_when_the_off_wave_arrives`
  - aangepast: `note_on_loop_…`, `inwards_…`, `every_pad_ends_dark_…`
- In `runtime.rs`: `release_clip_takes_over_the_leds_of_the_press`.
- In `ableton.rs`: `dynamic_velocity_before_iris_does_not_change_the_light`.

## Compat (tegen `target/v45/compat-report.json`)

Alle 18 projecten zijn Speelbaar. Alleen projecten met Resonator v3.0 veranderen:

| Project | Lichtgebeurtenissen | Verklaring |
| --- | --- | --- |
| xenogenesis | 33911 → 34687 | opgeslagen paletten en NoteOnLoop (zie de vergelijking met de opname) |
| Carol of the BASS | 83122 → 84187 | kruis met 10 stappen en palet 3,2,1 in plaats van het gemeten korte kruis van xenogenesis |
| Fork Funeral | 73150 → 72978 (gemeld als regressie) | palet 3,2,1: per puls 4 gebeurtenissen in plaats van 8 (het palet van xenogenesis had 7 kleuren). LPEdges = 1, dus ook 25 randknoppen geven nu hun puls: 68 → 93 pads, knoppen 254 → 279, lichtclips 223 → 248. 68·8 − 93·4 = 172, precies het verschil. |
| Squid Game | 51844 → 51688 (gemeld als regressie) | palet 3,2,1: 39 pads × 4 gebeurtenissen minder = 156, precies het verschil |

De twee gemelde regressies zijn dus geen verlies. Het oude model gaf deze projecten de zeven kleuren
van xenogenesis; nu krijgen ze hun eigen palet van drie kleuren.

## Niet bewezen

- Alles behalve de xenogenesis-vormen is alleen statisch uit de patch afgeleid en niet in Ableton
  gemeten. Dat geldt voor Square, AutoStep, LPEdges, TriggerMode, ColourMode 0, de clips bij
  loslaten, Carol, Fork Funeral en Squid Game.
- De vertraging van het laatste "uit" (21,5 ms) is alleen gemeten in xenogenesis bij 145 BPM. Of
  die bij een ander tempo gelijk blijft, weet ik niet.
- Op hardware niet getest.
