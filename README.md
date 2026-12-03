# PadPlay

PadPlay turns any song into a playable cover for your **Novation Launchpad**, automatically.
Drop a song in and the app works out the tempo, beats, bars and song sections (intro, verse, chorus…).
It then cuts the song into pieces, puts them on the pads and adds a matching RGB light show.
After that you just follow the lights.

Works with **every Launchpad generation**:
- Launchpad (MK1), S and Mini
- MK2, Pro
- X, Mini MK3 and Pro MK3

The **Launchpad Mini MK3** is the main target. Without a Launchpad you can play everything with the mouse or the keyboard.

---

## Getting started

1. Start `padplay.exe` (or `cargo run --release`).
2. The first time, PadPlay looks in your *Music* folder by itself. You can also:
   - pick a different folder via **Map toevoegen** (*Add folder*), or
   - drag songs or whole folders into the window.
3. **Double-click** a song. It is analysed (once, usually in under a second) and opens on the **Spelen** (*Play*) tab.
4. Plug in your Launchpad. It is detected on its own (plug and play). Unplugging and plugging back in works too.

Supported formats: mp3, flac, wav, ogg, m4a/aac, aiff.

## Play modes

| Mode | What it does |
|---|---|
| **Speel het liedje** (*Play the song*) | Each press plays the next piece of the song. The Launchpad shows which pad is next (a blinking white pad, brighter as the moment gets closer). If you press nothing, the song stays silent. |
| **Ritme** (*Rhythm*) | The song keeps playing. Pads light up on the beat and you hit them in time. Scoring is PERFECT / GOED (*good*) / OK / MIS (*miss*), with a combo and a grade (S–D). |
| **Volg de stip** (*Follow the dot*) | Same fixed order as *Speel het liedje*, but the guidance is only on screen (a dot with a shrinking ring, plus a note lane). The Launchpad itself only shows the light show. |
| **Vrij spelen** (*Free play*) | Each pad plays its own piece. Jam freely. The right-hand buttons switch pages. |

Difficulty (*Moeilijkheid*) sets how big the pieces are:

| Level | One pad press = |
|---|---|
| Makkelijk (*Easy*) | 1 bar |
| Normaal (*Normal*) | half a bar |
| Moeilijk (*Hard*) | 1 beat |
| Expert | half a beat |

In Ritme it sets how many targets come up.

**Demo** lets the computer play the song for you.

## Buttons on the Launchpad

Top row, left to right:

| 1 | 2 | 3 | 4 | 5 | 6 | 7 | 8 |
|---|---|---|---|---|---|---|---|
| restart | start/pause | previous song | next song | Speel het liedje | Ritme | Volg de stip | Vrij spelen |

The right-hand column shows the **pages** (more than 64 pads); in Ritme mode it is a **VU meter**.
The logo pulses along with the beat.

## Keyboard (handy without a Launchpad)

| Key | Action |
|---|---|
| **Space** | start / pause |
| **R** | start over |
| **Esc** | stop |
| **F1–F4** | switch mode |
| **Ctrl + ← / →** | previous / next song |
| **Any letter key** | taps the correct pad (Play/Follow) or the nearest target (Rhythm) |

## Studio (design every pad yourself)

Load a song and open **Studio**. Dragging a single song into the window opens it there straight away.

### Licht (*Light*)

- **Pick pads.** Click a pad on the grid to choose it; you hear its piece and see its effect. **Ctrl+click** picks several pads at once. You can also press pads on the real Launchpad.
- **Padkleur** (*pad colour*): quick colours, recent colours, or any colour you like.
- **Lichteffect** (*light effect*): what happens when the pad is pressed.
  - Up to 4 **layers** play at the same time, for example a glow plus a rainbow sweep.
  - **Vorm** (*shape*): 36 shapes in 7 groups:
    - glow, pulse
    - rings, explosion, implosion, square, diamond
    - plus, cross, star, row, column, laser, comet
    - sweep, split, wipe
    - rain, sparkles, confetti, fireworks, meteors
    - radar, spiral, snake, border run
    - flash, strobe, checkerboard, fill, tunnel, equalizer, scanner, plasma
  - **Kleur** (*colour*): one colour, a gradient between two colours, rainbow, flowing rainbow, a random colour on every press, or the next colour on every press.
  - **Richting** (*direction*): *Vanaf de pad* (*from the pad*) moves across the whole grid towards the opposite side. Press top right and a sweep slides to bottom left. You can also pick a fixed direction: up, down, left, right or one of the 4 diagonals.
  - **Snelheid** (*speed*), **grootte** (*size*) and **helderheid** (*brightness*).
- **Presets**: more than 100 ready-made effects, each with a moving preview. They are grouped in categories: basic, rings, lines, sweeps, rainbow, particles, motion and full grid. Click a preset to apply it to the chosen pads.
- **Bewaren als eigen preset** (*save as your own preset*) puts your current effect under **Mijn presets** (*My presets*).
- **Dit effect ook gebruiken op** (*also use this effect on*) copies it to this page, to every pad of the same section, or to all pads.

### Indeling (*Layout*)

- **Timeline**:
  - Scroll with the wheel, zoom with Ctrl+wheel.
  - Drag a cut point. It snaps to beats; hold Alt to place it freely.
  - Right-click to cut, merge, or give a piece its own pad.
- **Pads**:
  - Drag a pad to another spot.
  - Click a pad to hear it.
  - **Koppelen** (*Link*): pick a piece in the timeline, then click a pad to have it play there.
- **Kleuren per deel** (*colours per section*): one colour for every chorus, verse and so on.
- **Tempo**: ×2, ÷2, shift the bar line, or nudge all beats by ±10 ms.
- **Opnieuw automatisch** (*Rebuild automatically*) throws away your changes.

Everything is saved automatically, separately for each song and each difficulty.
## Settings

- **Launchpad**:
  - Model (auto-detected or chosen manually).
  - MIDI ports, if auto-detection fails.
  - Brightness.
  - Test the lights and text.
- **Geluid** (*Sound*): output device, volume and test sound.
- **Spel** (*Game*): timing correction (ms), leniency (room for mistakes), count-in.
  After a Ritme game you can apply your average timing offset as the correction with one click.
- **Lichtshow** (*Light show*): amount, glow, VU meter, logo pulse.

## Tips

- **The Launchpad isn't responding?** Close Ableton and other music apps. Windows lets only one program use a MIDI port at a time.
- **The tempo is double or half?** In the Editor, press ×2 or ÷2.
- **Alles vooraf analyseren** (tandwiel in de bibliotheek) (*Analyse everything*) in the library prepares all songs in advance, so loading is instant.
- Data is stored in `%APPDATA%\PadPlay`:
  - settings
  - analysis cache
  - your changes
  - scores

## Building

```powershell
cargo build --release
```

The result is `target\release\padplay.exe`, a single standalone file.

```powershell
cargo test
```

The tests cover the light effects and presets, the protocols of all generations, port detection, tempo/beat/section detection, the pad layout, the light effects and all play modes.

```powershell
.\target\release\padplay.exe --analyze "song.mp3"
```

This shows the analysis in the terminal.

## How it works (short version)

- **Analysis**:
  1. Spectral flux, then tempo by autocorrelation.
  2. Beats via dynamic programming.
  3. Bars from bass and chord changes.
  4. Sections via a self-similarity matrix with novelty detection; repeats get the same label.
- **Pad layout**: identical parts of repeating sections (every chorus, for example) share the same pads, just like real Launchpad covers.
- **Launchpad**:
  - MK3 family: SysEx in Programmer mode, RGB.
  - MK2 / Pro: RGB SysEx.
  - Older models: notes and CCs with red/green colours, rate-limited.
  - Only changes are sent (diffs).
- **Sound**: a low-latency mixer (cpal) with short fades and "choke", so pieces join up seamlessly.
