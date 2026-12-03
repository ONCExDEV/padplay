# PadPlay

PadPlay turns any song into a playable cover for your **Novation Launchpad**, automatically.
Drop a song in and the app works out the tempo, beats, bars and song sections (intro, verse, chorus…).
It then cuts the song into pieces, puts them on the pads and adds a matching RGB light show.
After that you just follow the lights — or design, record and loop your own cover.

Works with **every Launchpad generation**:
- Launchpad (MK1), S and Mini
- MK2, Pro
- X, Mini MK3 and Pro MK3

The **Launchpad Mini MK3** is the main target. Without a Launchpad you can play everything with the mouse or the keyboard.

---

## Getting started

1. Start `padplay.exe` (or `cargo run --release`). It opens as a normal window, without a console.
2. The first time, PadPlay looks in your *Music* folder by itself. You can also:
   - pick a different folder via **Map toevoegen** (*Add folder*), or
   - drag songs, whole folders or `.padplay` covers into the window.
3. **Double-click** a song. It is analysed (once, usually in under a second) and opens on the **Spelen** (*Play*) tab.
4. Plug in your Launchpad. It is detected on its own (plug and play). Unplugging and plugging back in works too.

Supported formats: mp3, flac, wav, ogg, m4a/aac, aiff.

## Library

- Album covers (from the file tags, or `cover.jpg` / `folder.jpg` next to the song).
- **Favourites** (heart), **recently played**, **edited in the Studio**.
- Sort by title, artist, BPM, length or date added; search across title and artist.
- Built for big libraries (thousands of songs): only the visible rows are drawn.

## Play modes

| Mode | What it does |
|---|---|
| **Speel het liedje** (*Play the song*) | Each press plays the next piece of the song. The Launchpad shows which pad is next (a blinking white pad, brighter as the moment gets closer). If you press nothing, the song stays silent. |
| **Ritme** (*Rhythm*) | The song keeps playing. The pad of the piece that is sounding lights up and you hit it in time. Scoring is PERFECT / GOED (*good*) / OK / MIS (*miss*), with a combo and a grade (S–D). |
| **Volg de stip** (*Follow the dot*) | Same order as *Speel het liedje*, but the guidance is only on screen (a dot with a shrinking ring, plus a note lane). The Launchpad itself only shows the light show. |
| **Jam** | Each pad plays its own piece. Drum pads are free to play, and there is a **4-track looper**. |

Difficulty (*Moeilijkheid*) is musical:

| Level | One pad press = |
|---|---|
| Makkelijk (*Easy*) | 1 bar |
| Normaal (*Normal*) | half a bar |
| Moeilijk (*Hard*) | 1 beat (never faster than ~0.32 s) |
| Expert | a beat plus strong off-beats (never faster than ~0.2 s) |

**Pad layout styles** (Settings → *Indeling van de pads*):

| Style | Result |
|---|---|
| **Patronen** (*Patterns*, default) | Every bar forms a recognisable little shape (blocks, U-shapes, zigzags); repeats use the same pads. Not boring, not random. |
| **Twee helften** (*Two halves*) | Sections alternate left and right, e.g. verse left, chorus right. |
| **Rijen** (*Rows*) | Row after row, left to right. |
| **Uitdaging** (*Challenge*) | Spread over the whole grid, but fixed per song. |

Other options on the Play tab:
- **Begin bij** (*Start at*): start from any section to practise one part. Clicking the progress bar does the same.
- **Demo** lets the computer play the song for you.
- **Sessie opnemen** (*Record session*): everything you play is saved as a WAV afterwards.

## Drums apart (pro layout)

In the Studio → **Drums** tab (or the drum buttons on the Play tab), PadPlay splits the song into
**melody** and **drums** (harmonic/percussive separation) and finds the drum hits (kick, snare/clap, hi-hat, other).
It builds a **drum kit** in a fixed zone — 4×4 bottom left, 4×4 bottom right, or the left/right half — on every page.
The melody pieces go on the rest of the grid, so you play two things at once, like the pros.

- *Speel het liedje* / *Volg de stip*: drum hits light up on time in the drum zone (bonus score), or let them play automatically.
- *Jam*: drum pads are free to play.
- Per drum pad: name, type, volume, colour, light effect, length, or your own sample (wav/mp3).

## Looper (Jam)

Four loop tracks. Press a loop button: it **records** from the next bar, press again to **play**, again to **mute**.
Quantise (off, 1/16, 1/8, 1/4), metronome, song tempo. Loops replay both the sound and the light effects.

## Buttons on the Launchpad

Every button around the grid has a function, and you can change all of them in
Settings → **Knoppen boven en rechts** (*Top and right buttons*), separately for the play modes and for Jam.

Default top row, left to right:

| 1 | 2 | 3 | 4 | 5 | 6 | 7 | 8 |
|---|---|---|---|---|---|---|---|
| restart | start/pause | previous song | next song | Speel het liedje | Ritme | Volg de stip | Jam |

Default right column: **pages 1–8** in the play modes; in Jam **loop 1–4, mute loops, metronome, page back/forward**.

Ready-made button layouts: **Standaard**, **Looper** (loops on the top row in Jam) and **Alleen pagina's** (*pages only*).
Actions you can pick: restart, start/pause, stop, previous/next song, any mode, next mode, page 1–8, page back/forward,
loop 1–4, mute loops, clear loops, metronome, quantise, demo.

When nothing is loaded the Launchpad shows an idle animation (wave, plasma, stars, breathing, or off).

## Keyboard (handy without a Launchpad)

| Key | Action |
|---|---|
| **Space** | start / pause |
| **R** | start over |
| **Esc** | stop (also stops a recording) |
| **F1–F4** | switch mode |
| **Ctrl + ← / →** | previous / next song |
| **Ctrl+Z / Ctrl+Y** | undo / redo in the Studio |
| **Any letter key** | taps the correct pad (Play/Follow) or the nearest target (Rhythm) |

## Studio (design every pad yourself)

Load a song and open **Studio**. Dragging a single song into the window opens it there straight away.
Undo/redo, and **export/import** a whole cover as a `.padplay` file to share it.

### Licht (*Light*)

- **Pick pads.** Click a pad on the grid to choose it; you hear its piece and see its effect. **Ctrl+click** picks several pads at once. You can also press pads on the real Launchpad.
- **Padkleur** (*pad colour*): quick colours, recent colours, or any colour you like.
- **Lichteffect** (*light effect*): what happens when the pad is pressed.
  - Up to 4 **layers** play at the same time, for example a glow plus a rainbow sweep.
  - **Vorm** (*shape*): more than 40 shapes — glow, pulse, rings, explosion, diamond, star, laser, comet, sweep, split, wipe,
    zigzag, waves, bounce, rain, sparkles, confetti, fireworks, meteors, radar, spiral, snake, pinwheel, corners, heart,
    lightning, glitch, tunnel, plasma, equalizer, scanner and more.
  - **Kleur** (*colour*): one colour, a gradient, rainbow, flowing rainbow, random or next colour on every press.
  - **Richting** (*direction*):
    - *Vanaf de pad* (*from the pad*) works from **every** pad: a pad in the middle sends the effect to **both sides**
      (a rainbow sweep goes left and right at once), a pad on the edge goes to the opposite side, a corner goes diagonally.
    - Fixed directions: up, down, left, right, the 4 diagonals, **both sides horizontal**, **both sides vertical** and **all sides**.
  - **Snelheid** (*speed*), **grootte** (*size*) and **helderheid** (*brightness*).
- **Presets**: **more than 600** ready-made effects with a moving preview, in 12 categories
  (basic, rings, lines, sweeps, both sides, rainbow, particles, motion, shapes, full grid, drums, themes).
  Themes put every shape in fire, ice, neon, sunset, ocean, forest, lava, gold, candy, mint, purple, cyber, cherry, white and rainbow colours.
  Search by name (e.g. *vuur*, *regenboog*, *hart*).
- **Bewaren als eigen preset** (*save as your own preset*) puts your current effect under **Mijn presets** (*My presets*).
- **Dit effect ook gebruiken op** (*also use this effect on*) copies it to this page, to every pad of the same section, or to all pads.

### Indeling (*Layout*)

- **Timeline**: scroll with the wheel, zoom with Ctrl+wheel, drag a cut point (snaps to beats; Alt = free),
  right-click to cut, merge, or give a piece its own pad.
- **Pads**: drag a pad to another spot, click to hear it, **Koppelen** (*Link*) a piece to a pad.
- **Kleuren per deel** (*colours per section*): one colour for every chorus, verse and so on.
- **Tempo**: ×2, ÷2, shift the bar line, or nudge all beats by ±10 ms.
- **Opnieuw automatisch** (*Rebuild automatically*) throws away your changes.

### Opnemen (*Record*)

Make your own choreography live: the song plays and you press pads on the Launchpad (or with the mouse).
Every press becomes a cut point on that pad. The right-hand buttons switch pages while recording.
Count-in, quantise (off / ½ beat / beat), metronome, start from any section, redo, apply as layout — and undo.

### Drums

See *Drums apart* above.

Everything is saved automatically, separately for each song and each difficulty.

## Settings

- **Launchpad**: model (auto-detected or chosen manually), MIDI ports if auto-detection fails, brightness, test the lights and text.
- **Knoppen boven en rechts**: what every top/right button does (play modes and Jam).
- **Indeling van de pads**: the layout style.
- **Geluid** (*Sound*): output device, volume and test sound.
- **Spelen** (*Game*): timing correction (ms), leniency, count-in. After a Ritme game you can apply your average timing offset as the correction with one click.
- **Lichtshow** (*Light show*): idle animation, amount, glow, VU meter, logo pulse.

## Tips

- **The Launchpad isn't responding?** Close Ableton and other music apps. Windows lets only one program use a MIDI port at a time.
- **The tempo is double or half?** In the Studio, press ×2 or ÷2.
- **Alles vooraf analyseren** (*Analyse everything*) in the library prepares all songs in advance, so loading is instant.
- Data is stored in `%APPDATA%\PadPlay`: settings, analysis cache, your changes and scores.

## Building

```powershell
cargo build --release
```

The result is `target\release\padplay.exe`, a single standalone file.

```powershell
cargo test
```

The tests cover the light effects and presets, the protocols of all generations, port detection, tempo/beat/section detection,
the pad layouts, drum separation and the kit, the looper, recording, the button map and all play modes.

```powershell
.\target\release\padplay.exe --analyze "song.mp3"
```

This shows the analysis in the terminal you started it from.

## How it works (short version)

- **Analysis**:
  1. Spectral flux, then tempo by autocorrelation.
  2. Beats via dynamic programming.
  3. Bars from bass and chord changes.
  4. Sections via a self-similarity matrix with novelty detection; repeats get the same label.
- **Stems**: median-filter harmonic/percussive separation; drum onsets are classified by spectrum.
- **Pad layout**: identical parts of repeating sections share the same pads, just like real Launchpad covers.
- **Launchpad**:
  - MK3 family: SysEx in Programmer mode, RGB.
  - MK2 / Pro: RGB SysEx.
  - Older models: notes and CCs with red/green colours, rate-limited.
  - Only changes are sent (diffs).
- **Sound**: a low-latency mixer (cpal) with short fades, choke groups and separate melody/drum stems, so pieces join up seamlessly.
  Sessions are mixed offline to WAV.
