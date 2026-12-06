# Leren en Automatisch instelbaar maken — implementatieplan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** In de Projecten-tab krijgt Leren een wachtstand die akkoorden als één stap behandelt.
Daarnaast komen er eigen kleuren voor de huidige en de volgende stip, lichteffecten aan/uit, en
een stip bij Automatisch.

**Architecture:**

- Nieuw bestand `src/project/learn.rs` met `LearnOptions` (instellingen, serde) en
  `steps(&Timeline) -> Vec<Step>` (tutorialnoten gegroepeerd per tel).
- `Rt` in `runtime.rs` houdt opties, stappen, voortgang en rode foutflitsen bij.
  - `press` controleert de wachtstand.
  - `compose` tekent de stippen en laat projectlichten weg als dat gevraagd is.
- De UI stuurt de opties via een nieuw `Cmd::Learn` naar de speler-thread. De opties staan in
  `Config`.

**Tech Stack:** Rust 2024, egui, serde. De tests staan in de bestaande `#[cfg(test)]`-modules.

**Spec:** `docs/superpowers/specs/2026-12-06-leren-instellingen-design.md`

## Global Constraints

- **UI:** Nederlands, strak en professioneel, geen emoji.
- **Bron bewerken:** alleen met Edit/Write; `cargo fmt` mag.
- **Akkoordmarge:** 1/16 tel (`0.0625`). **Rood knipperen:** 0,25 s, paletkleur 5.
- **Standaardwaarden:** lichteffecten aan (Leren en Automatisch), volgende stip uit, wachtstand
  uit, stip bij Automatisch uit, rood knipperen aan.
- **Geen muziek** in de wachtstand.
- **Een stap is compleet** als elke noot van de stap sinds het begin van de stap minstens één
  keer is gedrukt. Tegelijk vasthouden hoeft niet.
- **Commits:** geen commit zonder toestemming van de gebruiker. Commitstappen vervallen.
- **Elke taak eindigt met** `cargo test --locked --offline`, `cargo fmt --check` en
  `cargo clippy --locked --offline --all-targets -- -D warnings`, alle groen.

## Review Focus

1. **Paginaknop als stap.** De tutorial bevat paginaknoppen (noten van de rechterkolom). Die
   moeten als gewone stapnoot tellen en ook echt van pagina wisselen.
2. **Dezelfde pad twee keer achter elkaar** (stap n en n+1 dezelfde noot). Eén druk mag niet
   beide stappen afvinken.
3. **Opties wijzigen tijdens een lopende Leren-sessie.** Kleuren en lichten moeten meteen
   veranderen. Wachtstand aan/uit geldt vanaf de volgende start, zodat de voortgang niet
   halverwege verspringt.
4. **Lege of ontbrekende tutorial.** Dan zijn er geen stappen. Leren start niet, net als nu,
   en er komt geen paniek bij index 0.
5. **Stop/Reset tijdens de wachtstand.** Stippen, foutflitsen en voortgang zijn weg, en er
   branden 0 lampjes.

---

### Task 1: `learn.rs` — opties en stappen

**Files:**
- Create: `src/project/learn.rs`
- Modify: `src/project/mod.rs` (voeg `pub mod learn;` toe)

**Interfaces:**
- Produces:
  - `#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)] #[serde(default)] pub struct LearnOptions { pub wait: bool, pub guide_color: Option<u8>, pub next_color: Option<u8>, pub wrong_flash: bool, pub lights_learn: bool, pub lights_auto: bool, pub guide_auto: bool }`
    met `Default`: `wait false, guide_color None, next_color None, wrong_flash true, lights_learn true, lights_auto true, guide_auto false`.
  - `#[derive(Clone, Debug, PartialEq)] pub struct Step { pub beat: f64, pub len: f64, pub notes: Vec<u8>, pub page: Option<usize> }`
  - `pub const CHORD_BEATS: f64 = 0.0625;`
  - `pub fn steps(t: &Timeline) -> Vec<Step>`:
    - noten gesorteerd op tel;
    - een noot hoort bij de lopende stap als `beat - step.beat <= CHORD_BEATS`;
    - noten binnen een stap uniek en oplopend;
    - `len` = de langste noot;
    - `page` = pagina van de laatste `t.page_changes` met `beat <= step.beat + CHORD_BEATS`,
      anders `None`.

- [ ] **Step 1: Schrijf de tests in `learn.rs`**

```rust
#[test]
fn chords_within_a_sixteenth_are_one_step() {
    // noten: (0.0, 36), (0.05, 37), (1.0, 36), (1.0, 36), (2.0, 89)
    let s = steps(&timeline(&[(0.0, 36), (0.05, 37), (1.0, 36), (1.0, 36), (2.0, 89)], &[]));
    assert_eq!(s.iter().map(|s| s.notes.clone()).collect::<Vec<_>>(), vec![vec![36, 37], vec![36], vec![89]]);
    assert_eq!(s[0].beat, 0.0);
}
#[test]
fn page_changes_join_the_step_they_fall_in() {
    let s = steps(&timeline(&[(0.0, 36), (4.0, 40)], &[(4.0, 2)]));
    assert_eq!((s[0].page, s[1].page), (None, Some(2)));
}
#[test]
fn defaults_and_empty() {
    let o = LearnOptions::default();
    assert!(o.lights_learn && o.lights_auto && o.wrong_flash && !o.wait && !o.guide_auto && o.next_color.is_none());
    assert!(steps(&timeline(&[], &[])).is_empty());
    // Oude config zonder veld: standaardwaarden.
    assert_eq!(serde_json::from_str::<LearnOptions>("{}").unwrap(), o);
}
```

`timeline(notes, changes)` is een testhulp die een `Timeline` maakt (kind `Tutorial`, origin
`Original`, start_page 0, `len` 0.25, velocity 100).

- [ ] **Step 2:** `cargo test --locked --offline learn`. Verwacht: compileerfout of FAIL.
- [ ] **Step 3:** Implementeer de interfaces hierboven.
- [ ] **Step 4:** `cargo test --locked --offline learn`. Verwacht: 3 geslaagd.

### Task 2: Wachtstand in `Rt`

**Files:**
- Modify: `src/project/runtime.rs` (`Rt`-velden ~487, `new` ~540, `press` ~679, `start` ~885,
  `stop` ~938, `View` ~67)

**Interfaces:**
- Consumes: `learn::{LearnOptions, Step, steps}`
- Produces:
  - `Rt`-velden: `pub learn: LearnOptions`, `steps: Vec<Step>`, `step: usize`,
    `step_hits: Vec<u8>`, `wait: bool` (vastgezet bij `start`), `wrong: [Option<Instant>; 128]`
  - `pub fn set_learn(&mut self, o: LearnOptions)`: zet de opties en maakt het beeld vuil
  - `View.learn_step: Option<(usize, usize)>` (huidige stap, aantal), alleen in de wachtstand

Gedrag:

- **`start(Learn)`:**
  - `self.steps = steps(&t)` voor dezelfde tijdlijn als nu.
  - Met `learn.wait`: zet `wait = true` en `step = 0`, plan geen `GuideOn`/`GuideOff`/`End`,
    zet `run_start` niet en zet de pagina zoals nu.
  - Heeft stap 0 een `page`, dan wisselt de pagina daarnaar.
- **`press`:** in `Learn` met `wait` en `step < steps.len()`, vóór de bestaande verwerking:
  - noot in de huidige stap: toevoegen aan `step_hits` (uniek);
  - noot niet in de stap en `learn.wrong_flash`: `wrong[note] = Some(at)`;
  - na de bestaande verwerking, als alle stapnoten in `step_hits` zitten:
    - `step += 1`, `step_hits.clear()`;
    - pagina van de nieuwe stap toepassen als die `Some` is;
    - na de laatste stap: `End` doen, dus hetzelfde als de bestaande `What::End`-afhandeling.
- **`stop`:** `steps`, `step`, `step_hits`, `wait` en `wrong` leegmaken.
- **`running`** in `View` is waar in de wachtstand zolang `step < steps.len()`.

- [ ] **Step 1: Schrijf de tests in `runtime.rs`**

```rust
#[test]
fn learn_wait_needs_every_pad_of_a_chord_and_ignores_wrong_pads() {
    // tutorial: (0.0, 36), (0.0, 37), (1.0, 38); learn.wait = true
    rt.start(Mode::Learn, t);
    rt.press(38, 100, t); // fout
    rt.press(36, 100, t);
    assert_eq!(rt.step, 0, "één van twee is niet genoeg");
    rt.release(36, t); rt.press(37, 100, t);
    assert_eq!(rt.step, 1);
    rt.press(38, 100, t);
    assert_eq!(rt.step, 2);
    assert!(!rt.view_running(), "klaar na de laatste stap");
}
#[test]
fn learn_wait_same_pad_twice_needs_two_presses() {
    // tutorial: (0.0, 36), (1.0, 36)
    rt.press(36, 100, t);
    assert_eq!(rt.step, 1);
    rt.press(36, 100, t);
    assert_eq!(rt.step, 2);
}
#[test]
fn learn_wait_stop_clears_everything() {
    rt.press(38, 100, t); rt.stop(t, true);
    assert_eq!((rt.step, rt.steps.len()), (0, 0));
    assert!(rt.compose_leds_all_off());
}
```

`view_running()` en `compose_leds_all_off()` zijn testhulpen op basis van de bestaande
`View`/`compose`. Bouw het project met de bestaande testhulp `project()` uit de testmodule en
een `Tutorial`-tijdlijn.

- [ ] **Step 2:** `cargo test --locked --offline learn_wait`. Verwacht: FAIL.
- [ ] **Step 3:** Implementeer het gedrag hierboven.
- [ ] **Step 4:** `cargo test --locked --offline`. Verwacht: alles groen.

### Task 3: Stippen, volgende stip, lichten uit, rood knipperen, stip bij Automatisch

**Files:**
- Modify: `src/project/runtime.rs` (`compose` ~1086, `animating`, `start(Autoplay)`)

**Interfaces:**
- Consumes: velden uit Task 2.
- Produces: `fn guides(&self) -> ([u8; 128], [u8; 128])`. Dat zijn (huidige, volgende)
  paletkleuren per noot, 0 = geen.

Regels voor `guides`:

- **Huidige kleur:** `learn.guide_color`, anders `t.guide_color`, anders 3. Dezelfde regel geldt
  in de tijdstand voor de bestaande `GuideOn`.
- **Wachtstand:** de huidige stap krijgt de huidige kleur. Met `learn.next_color = Some(c)`
  krijgt de stap erna kleur `c`, behalve waar de huidige al brandt.
- **Leren op tempo:** de huidige kleur komt uit `self.guide`. De volgende stip is de eerste
  stap met `beat` > de huidige tel waarvan geen noot al in `self.guide` brandt.
- **Automatisch met `guide_auto`:**
  - `start(Autoplay)` vult `self.steps` uit dezelfde tijdlijn.
  - De huidige stip is de eerste stap met `beat + len >= huidige tel`; de stap erna is de
    volgende stip.
- **Lichten uit:** in `compose` wordt de basiskleur 0 (geen Flash of Pulse) als
  `(mode == Learn && !lights_learn) || (mode == Autoplay && !lights_auto)`.
  - De stippen gaan erboven, de huidige vóór de volgende.
  - `wrong[n]` jonger dan 0,25 s gaat boven alles, met kleur 5.
- **`animating()`** is ook waar zolang er een `wrong` jonger dan 0,25 s is.

- [ ] **Step 1: Schrijf de tests**

```rust
#[test]
fn guide_colors_next_dot_and_lights_off() {
    // tutorial (0.0,36),(1.0,37); wait; guide_color Some(45); next_color Some(9); lights_learn false
    rt.start(Mode::Learn, t);
    let (_, pal) = rt.compose();
    assert_eq!(pal[pad(36)], 45);
    assert_eq!(pal[pad(37)], 9);
    // Projectlicht van een druk op 38 blijft weg; wel rood knipperen.
    rt.press(38, 100, t);
    assert_eq!(rt.compose().1[pad(38)], 5);
    rt.process(t + Duration::from_millis(300));
    assert_eq!(rt.compose().1[pad(38)], 0);
}
#[test]
fn autoplay_can_show_the_dot_without_lights() {
    // performance (0.0,36),(1.0,37); guide_auto true; lights_auto false
    rt.start(Mode::Autoplay, t);
    rt.process(t);
    let (_, pal) = rt.compose();
    assert_eq!(pal[pad(36)], 3);
    assert!(Pad::all_grid().all(|p| p == pad_of(36) || pal[p.index()] == 0));
}
```

Pas de tuple-volgorde aan de echte terugkeerwaarde van `compose()` aan: `(Frame, PaletteLayer)`,
dus de paletlaag is `.1`. `pad(n)` is `note_to_pad(n).unwrap().index()`.

- [ ] **Step 2:** de tests draaien. Verwacht: FAIL.
- [ ] **Step 3:** Implementeer.
- [ ] **Step 4:** `cargo test --locked --offline`. Verwacht: alles groen.

### Task 4: Opties naar de speler, config en UI

**Files:**
- Modify: `src/project/runtime.rs` (`Cmd`, `Player`, `run`)
- Modify: `src/config.rs` (`Config`)
- Modify: `src/ui/projects.rs` (`player_view` ~488, `player_status` ~600, projectstatus-struct)

**Interfaces:**
- Consumes: `LearnOptions`, `Rt::set_learn`, `View.learn_step`
- Produces:
  - `Cmd::Learn(LearnOptions)` en `Player::set_learn(&self, o: LearnOptions)`.
  - `Config.learn: LearnOptions`, met serde-standaard via de bestaande `#[serde(default)]`.
  - In de projectstatus: `sent_learn: Option<LearnOptions>`. Stuur `cfg.learn` naar de speler
    zodra die verschilt van `sent_learn`, ook direct na het openen. Bewaar de config bij elke
    wijziging.

UI, onder de rij Spelen/Leren/Automatisch, een inklapbare kaart "Instellingen voor Leren en
Automatisch" (standaard ingeklapt) met:

- **Leren:**
  - segmented "Op tempo" / "Wacht op mij" (tip: "Gaat pas verder als je de juiste pads drukt;
    bij twee tegelijk moeten beide");
  - toggle "Lichteffecten";
  - toggle "Rood knipperen bij fout";
- **Stip:**
  - kleur: swatch "Project" plus een rij paletswatches (`theme::swatch`, kleuren uit
    `palette_rgb`): 3, 5, 9, 13, 21, 37, 45, 53, 57, 49;
  - "Volgende stip": swatch "Uit" plus dezelfde rij;
- **Automatisch:** toggle "Stip tonen" en toggle "Lichteffecten".

In `player_status` komt in de wachtstand "Stap {n} / {totaal}" met een voortgangsbalk.

- [ ] **Step 1:** Voeg een test toe in `runtime.rs` die via `Player`-loos `Rt` controleert dat
  `set_learn` met `lights_learn = false` direct het beeld verandert zonder herstart:

```rust
#[test]
fn changing_options_while_running_updates_the_picture() {
    rt.start(Mode::Learn, t); rt.press(40, 100, t); // project licht op 40
    rt.set_learn(LearnOptions { lights_learn: false, ..LearnOptions::default() });
    assert_eq!(rt.compose().1[pad(40)], 0);
}
```

- [ ] **Step 2:** `cargo test --locked --offline changing_options`. Verwacht: FAIL.
- [ ] **Step 3:** Implementeer de interfaces en de UI.
- [ ] **Step 4:** `cargo test`, `cargo fmt --check` en Clippy, alle groen. Start de app niet
  voor een fysieke test; dat doet de gebruiker.

### Task 5: Docs en release

**Files:**
- Modify: `docs/MASTERPLAN_STATUS.md` (nieuwe sectie "Leren en Automatisch instelbaar")

- [ ] **Step 1:** Beschrijf de opties, de akkoordregel, wat getest is (namen van de tests) en
  wat niet: geen fysieke test op de Mini MK3.
- [ ] **Step 2:** `cargo build --release --locked --offline`. Verwacht: `Finished`. Bij
  "Toegang geweigerd" de gebruiker vragen PadPlay te sluiten.
