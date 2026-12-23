# PadPlay

PadPlay turns any song into a playable cover for your **Novation Launchpad**, automatically.
Drop a song in and the app works out the tempo, beats, bars and song sections (intro, verse, chorus…).
It then cuts the song into pieces, puts them on the pads and adds a matching RGB light show.
Design your own cover in the Studio, play it on the Podium, or just listen to your music from the player bar.
There are separate places to **sample** songs, **loop** with your Launchpad and keyboard, and **mix** songs together,
and you can save a performance as a **video**.

Works with **every Launchpad generation**:
- Launchpad (MK1), S and Mini
- MK2, Pro
- X, Mini MK3 and Pro MK3

The **Launchpad Mini MK3** is the main target. Without a Launchpad you can play everything with the mouse or the keyboard.

---

## Getting started

1. Start `padplay.exe` (or `cargo run --release`). It opens as a normal window, without a console.
   PadPlay runs once at a time: starting it again brings the open window to the front.
2. The first time, PadPlay looks in your *Music* folder by itself. You can also:
   - pick your music folder via the folder button at the top of the library (or drag a folder into the window), or
   - drag `.padplay` covers into the window.
3. **Double-click** a song to listen to it. The **pencil** in the player bar opens it in the **Studio**, the **grid** button on the **Podium**
   (it is analysed once, usually in under a second).
4. Plug in your Launchpad. It is detected on its own (plug and play). Unplugging and plugging back in works too.

Supported formats: mp3, flac, wav, ogg, m4a/aac, aiff.

## Player bar

At the bottom of the Library, Covers, Projects and Settings: what is playing, previous, play/pause, next, and a progress
bar you can drag (time played on the left, time left on the right). It goes on with the next song of the list you are looking at.

- Shuffle and repeat are in the **…** menu; the heart makes it a favourite; click the title to find the song in the library.
- **Space** = play/pause, **← / →** = 5 seconds back/forward, **Ctrl + ← / →** = previous/next song.
- **Queue**: right-click a song → **Hierna spelen** (*play next*) or **In de wachtrij** (*add to queue*). The list button in the
  player bar shows what comes next.
- **Sleep timer** in the **…** menu: stop after this song, or after 15 to 90 minutes.
- On the Launchpad: ▲▼ volume, ◀▶ previous/next, the fifth top button play/pause. While a song plays the pads show
  **music bars** in the colour of the album cover (Settings → Licht).
- It pauses by itself as soon as you play in the Studio, on the Podium or in a project.

## Quick search

**Ctrl + K** (or the magnifier at the top right) finds songs, covers, projects, playlists, screens and settings from anywhere.
Enter plays or opens it, **Ctrl + Enter** opens a song in the Studio. On the Podium it opens the list of what you can play.

## Library

- **Your music folder** (in the **…** menu at the top right of the library): the library is exactly that one folder,
  including its subfolders. What is not in the folder is not in the library. PadPlay keeps watching it (every few
  seconds, also on a network drive): songs that are added or removed show up or disappear by themselves. Nothing is
  copied or downloaded. Picking another folder replaces the old one. Without a linked folder you can still add
  loose songs. Older libraries with several folders keep only the folder that was linked last.
- **Names from a database**: files with a meaningless name (like `085a20…de2c.mp3`) get their real title and artist
  from a SQLite database in the folder or up to two folders above it, with the tables `assets(path, track_id)` and
  `tracks(id, title, artist, artwork)` (like a typical self-hosted music server). The database is only read, never changed.
  Covers that are already stored next to it in an `art` folder are used too. When there are several such databases
  in that folder, they are combined: the newest wins and older ones fill in what it lacks (like a cover).
  The file names are SHA-256 fingerprints of the file contents, so only the music server's own database knows which
  song they are. `tools\namen-van-server.ps1` fetches the names from the server (read-only over `ssh dev`, only the
  tables `tracks` and `assets`, no accounts) and stores them as `padplay-namen.db` next to the local database;
  run it again after new downloads. `tools\hoesjes-van-server.ps1` then fetches the covers: one per song in the music
  folder (320 px when there is one), skipping covers that are already there, into the `art` folder next to the
  database. An open PadPlay shows them within a few seconds.
- **Songs without a name**: a song with no tags and no database entry is shown as *Naamloos liedje · 0024ab*
  (the start of its file name). The **Zonder naam** (*Without name*) filter lists them. Right-click → **Naam aanpassen**
  (*Rename*) to type a title and artist yourself; **Luisteren** (*Listen*) plays 40 seconds from the middle so you know
  which song it is, and **Opslaan en volgende zonder naam** saves and moves straight on to the next one (which starts
  playing by itself). These names are kept in PadPlay (`names.json`); the file and the music server are not changed.
  Names you type win over tags and the database.
- Album covers (from the file tags, or `cover.jpg` / `folder.jpg` next to the song).
- **Favourites** (heart), **recently played** and your own **playlists**: make one with the plus on the left, drag songs
  onto it, rename or delete it with a right-click. Ctrl or Shift + click picks several songs at once.
- **M3U playlists**: open one from the **…** menu or drop it on the window; right-click a playlist → **Bewaren als M3U** to use it
  in another player. Songs that moved are found by their file name.
- Moved or re-tagged a music file? Its covers, heart and place in playlists move along.
- Sort by title, artist, BPM, length, date added or most played; search across title and artist.
- Built for big libraries (thousands of songs): only the visible rows are drawn.

## Samples

Cut a song into sounds and play them. Every kind has its own colour and its own row on the Launchpad, from the bottom up:
**kick, snare, hi-hat, percussion, whole bars of the beat, bass, melody and vocals**.

- With the optional AI (see *Optional downloads*) the song is first split into its parts; needed for the separate kinds.
- Next to the Launchpad you see, on the same rows, **where every sound is in the song**. Click a name to see and hear only
  that kind. **Drums** (orange), **Bas**, **Melodie** and **Zang** do the same for a group; the first four buttons on top of the
  Launchpad too.
- **Meekijken** (*watch*): the pads light up while the song plays. **Meespelen** (*play along*): the pads warn you just before
  each hit, and the kinds you chose drop out of the song so that you play them yourself.
- **Choose a piece**: click a part of the song, drag over the bars, or take 1, 2, 4 or 8 bars. The button at the bottom then puts
  only that piece, and only the kinds you chose, on the pads. **Losse klanken** gives every different sound once;
  **Op volgorde** cuts the piece into equal blocks that you play from top-left to bottom-right. Use the whole Launchpad or
  one half, so two songs fit on one board.
- Click a pad to change it: volume, pitch, how it plays, backwards. Drag a pad to move it.
- **Uit elkaar halen** (*take apart*), on a beat: the kick, snare and hi-hat of that same bar each get their own pad, side by
  side in a group. They run exactly in time, so you can switch one off and on while the rest keeps going.
- **Beat maken** (*make a beat*), on a beat: boxes per drum, already filled in with the beat of the song. Switch hits on and off,
  with the mouse or on the Launchpad, and hear it at once. It becomes a new pad; the beat of the song stays as it is.

## Looper

Make your own tracks, live or on a timeline. The Looper is hidden at first: switch it on under **Instellingen** >
**Weergave** > **Onderdelen**. **Naar de Looper** in Samples then takes the whole board along.

- **Loopen**: a grid of loops. Click an empty slot and play; click again and it keeps going, in time.
  On the Launchpad the pads are the loops, and the top row switches between *Loops*, *Spelen* (play notes or drums) and
  *Effecten*.
- **Tijdlijn** (*timeline*): tracks under each other, like a video editor. Drag songs, samples and recordings onto it,
  cut, copy, stretch, fade and snap to the beat. Songs follow the tempo and key of the session.
- **Keyboard**: plug in a USB MIDI keyboard (such as a Yamaha PSR) and it plays the chosen track, with the sounds of
  PadPlay or its own. You can also record through a microphone or line-in.
- Double-click a loop with notes to change them.
- **Bewaren als geluid** saves the timeline as WAV or FLAC.

### Mix two songs

In the Looper choose **Twee liedjes mixen**, pick two songs and which part of each you want (for example the music of one
and the vocals of the other). PadPlay matches tempo and key and lines up the choruses. It warns you when the tempos are
far apart.

## Podium

Full screen, just your Launchpad. **Kiezen** picks a cover, song or project. **PageDown / PageUp** (or the arrows in the bar) go
to the next or previous cover in the same folder, so a folder works as a set list: sorted by name, with *2* before *10*.

## Live effects

Echo, reverb, build-up, muffle, stutter, chop, reverse and tape stop, on the right-hand buttons of the Launchpad.
Hold = on, let go = off; the rhythm effects stay in time. On the Podium you switch them on with the sliders button in the bar;
in Samples and the Looper they are always there.

## Video

- **Record yourself**: on the Podium press **Opnemen**, play, and press it again. Silence at the start and end is cut off.
- **Any cover**: right-click it → **Als video bewaren**. PadPlay plays it perfectly on time, the whole song or just
  30 or 60 seconds starting at the chorus.
- Portrait (TikTok, Reels, Shorts), square or landscape (YouTube), 60 frames per second, with or without a title. You get a normal MP4.
  It is made in the background, with the video encoder that is part of Windows.

## Backup

Settings → **Back-up** → **Back-up maken**: all your covers, drawings, samples, sessions, projects, playlists and settings in one
file. Restoring replaces what is there now, and can be undone. Your music files are not in it.

**Elke dag vanzelf** (*every day by itself*, on by default) also makes one a day, without the projects, and keeps the last seven.
They go to the folder you picked, or else to `back-ups` in PadPlay's data folder.

If PadPlay ever crashes, it tells you at the next start and keeps a report on your own computer (Settings → **Back-up** → **Rapporten**).
Nothing is sent anywhere.

## Let an AI use PadPlay (MCP)

PadPlay has a built-in MCP server, so an AI model, also one that runs on your own computer, can use it: make and change
covers, design and check lights, build beats and mixes, split songs, read your imported projects and even operate its
own PadPlay window.

The AI works in its **own copy** of your data (`data-ai`, next to your own data folder). Your songs are only read, and
nothing in your own PadPlay changes until you click *Overnemen* (*Take over*). The first start copies everything, so it
needs as much free disk space as your PadPlay data.

1. In PadPlay: **Instellingen** (*Settings*) > **AI** > **Kopiëren** (*Copy*).
2. In [LM Studio](https://lmstudio.ai) (0.3.17 or newer): **Program** > **Install** > **Edit mcp.json**, paste and save.
   Other programs with MCP support use the same text. Already have servers there? Add only the `padplay` part.
3. Load a model that can use tools, turn on `padplay` in the chat and ask for something, for example: *make a cover of
   Night Drive with blue lights for the verse and a fire effect for the drop, and share it with me*.
4. What the AI shares appears under **Instellingen** > **AI**. Take it over, or throw it away.

Good to know:

- The guide for the AI is built in; it explains the app, the lights, drums, the Looper and more. It also
  explains how a song works (beats, bars, sections), with example beats.
- The AI can read the beat of a song step by step. Ask for example: *put only the drums of the chorus on my pads*; it is told
  to ask you first which drums you want and where.
- Pictures are sent for models that can see. Add `"--no-pictures"` after `"--mcp"` for a model that cannot.
- Give the model a context length of at least 32,000 tokens; the list of tools takes about 7,000 of them.
- Downloads and playing sound are left to you: the AI is told to ask first, and LM Studio asks before each tool.
- The window of the AI never uses your Launchpad, your microphone or your clipboard.

## Optional downloads

PadPlay works without them. Get or remove them in Settings → **Onderdelen**; everything runs on your own computer.

| What | Size | For |
|---|---|---|
| AI to split songs (SCNet and DrumSep) | 288 MB | clean vocals, bass, melody and drums, with kick, snare, hi-hats and toms apart |
| Instruments and drum kits (GeneralUser GS) | 32 MB | piano, strings, guitar, brass and real drum kits in the Looper |

## Play modes (off by default)

The **Spelen** (*Play*) tab is hidden. Turn it on in Settings → Weergave → *Onderdelen*; everything below is still there.

| Mode | What it does |
|---|---|
| **Speel het liedje** (*Play the song*) | Each press plays the next piece of the song. The Launchpad shows which pad is next: it goes **from dark to bright** and you press when it is at its brightest. If you press nothing, the song stays silent. |
| **Ritme** (*Rhythm*) | The song keeps playing. The pad of the piece that is sounding lights up and you hit it in time. Scoring is PERFECT / GOED (*good*) / OK / MIS (*miss*), with a combo and a grade (S–D). |
| **Volg de stip** (*Follow the dot*) | Same order as *Speel het liedje*, with a dot with a shrinking ring and a note lane on screen. With *Hulp op de Launchpad* on, the Launchpad shows only the next pad getting brighter; with it off, a light show. |
| **Jam** | Each pad plays its own piece. Drum pads are free to play, and there is a **4-track looper**. |

Difficulty (*Niveau*) is musical:

| Level | One pad press = |
|---|---|
| Makkelijk (*Easy*) | 1 bar |
| Normaal (*Normal*) | half a bar |
| Moeilijk (*Hard*) | 1 beat (never faster than ~0.32 s) |
| Expert | a beat plus strong off-beats (never faster than ~0.2 s) |

**Hulp op de Launchpad** (*hints on the Launchpad*), on the Play tab and in Settings → Spelen:
on = the Launchpad stays dark and only the pad that is coming up lights up, brighter and brighter; press it when it
is at its brightest, so you never have to look at the screen. This works in *Speel het liedje*, *Volg de stip* and
*Ritme* (no light show or VU meter on the Launchpad then). Off = guidance only on screen.
Style: *Donker → licht* (fade) or *Knipperen* (blink).

**An empty Launchpad** (Settings → Spelen → *Indeling op de Launchpad*, off by default): the screen shows all pads with
a piece, but the Launchpad itself does not. In the Studio and in Jam only pads you gave **your own colour** light up
(the neutral grey of a recorded pad stays off), plus drum pads and your light effects. Turn the setting on to see the
whole layout dimmed on the Launchpad again.

**Pad layout styles** (Settings → Spelen → *Automatische indeling*):

| Style | Result |
|---|---|
| **Patronen** (*Patterns*, default) | Every bar forms a recognisable little shape (blocks, U-shapes, zigzags); repeats use the same pads. Not boring, not random. |
| **Twee helften** (*Two halves*) | Sections alternate left and right, e.g. verse left, chorus right. |
| **Rijen** (*Rows*) | Row after row, left to right. |
| **Uitdaging** (*Challenge*) | Spread over the whole grid, but fixed per song. |

Other options on the Play tab:
- **Oefenen** (*Practise*): start from any section. Turn on **Deel herhalen** (*repeat section*) and that part loops
  until you stop, in time with the music, so you can drill a hard bit. Clicking the progress bar also jumps to a spot.
- **Demo** lets the computer play the song for you.
- The red dot next to the title records your **session**: everything you play is saved as a WAV afterwards.

## Covers

All your own covers of all songs, as cards with a small Launchpad preview.

- **Folders** on the left: make one with the plus, drag covers onto it, rename or delete it with a right-click.
- **Your own names**: click the name of a cover (or press F2).
- Ctrl or Shift + click picks several covers: favourite, move or delete them together.
- Deleted covers go to **Onlangs verwijderd** (*recently deleted*), with undo, until you empty it.

- **Nieuwe cover** (*new cover*): first pick a song, then you get an **empty Launchpad**. All pieces of the song
  are ready in the Studio timeline (grey = not on a pad yet). Pick a piece and click an empty pad: the piece and its
  repeats go on that pad, and the next grey piece is selected right away. **Volgende plaatsen** (*place next*) jumps to
  the first piece that is still grey; **Leegmaken** (*clear*) takes a piece off its pad again.
- Pieces that are not on a pad yet simply play by themselves when you play the song, so you can test while you build.
- Click a card to open it in the Studio; right-click for play, another empty Launchpad for the same song, or delete.
- A badge like `12/73` shows how many pieces are on a pad so far.

## Versions (presets per song)

Every song can have as many **versions** as you like: the same song in a different pad order, with different colours and lights.
You switch with the cover picker at the top of the Studio.

- **Automatisch** (*Automatic*) is the layout PadPlay makes itself.
- Click a version to play it; the last one you played opens again next time.
- **+** → **Lege Launchpad** (*empty Launchpad*): the same as a new cover (see *Covers*) for the song that is open.
- **+** → **Leeg inspelen** (*record from empty*): an empty Launchpad. The song plays from the start and every pad you
  press becomes your new version. Or pick an automatic style for a new version in a different order.
- **+** → **Verrassing** (*Surprise*): a new version with the pads of every page shuffled. Same pads, same colours,
  a new order to learn.
- Everything saves itself. The first change to the automatic layout becomes a cover of its own, and every change after
  that goes into it. **Ctrl+Shift+S** continues in a copy.
- Double-click a version to rename it; right-click to rename, duplicate or delete it.

## Play the drums yourself

In the Studio → **Drums** tab you choose which drums of the song you play: **Kick**, **Snare**, **Hi-hat**. Press
**Klaarzetten** (*get ready*): those drums are taken out of the song and put on your pads. Everything is optional, per cover.

- **Pick the sounds yourself**: under **Klanken** (*sounds*) you see the drum sounds of the song, with the same names as in
  Samples: *Kick 1*, *Kick 2*, *Snare 1*… Click one and then a pad, or drag it there. Every hit of the song belongs to the pad
  that sounds most like it: one kick plays all kicks, more kicks share them.
- **From where to where**: under **Tijdlijn** (*timeline*) every drum has a bar. Drag an end, and outside the bar the song plays
  that drum itself. Stop drumming halfway while recording and the bar gets that length by itself.
- **Other drums later in the song**: click in the song where they should start and press **Nieuwe drumset** (*new drum set*).
  Every set has its own sounds, its own hits and its own pads, and may use the same pads again. PadPlay switches by itself
  while you play. Drag the border under the waveform to switch earlier or later.
- **Lights**: your drums are in the Studio → **Licht** tab too. Press them to hear them, and give them any color or effect.
- **Put them where you like**: drag a drum to another pad, or press **Andere pad** and then the pad on your Launchpad.
  A pad of the song that was there moves to a free spot, and comes back when you take the drum away.
- **Drums opnemen** (*record drums*): play along, with a count-in or with **Start bij eerste pad** (*start on first pad*):
  the song waits, and your first hit starts it and counts. Choose a part and it repeats, so you can record one drum per
  round. A drum you play again replaces its old hits; the others stay. **Backspace** removes the last hit.
- While recording there are no light effects. Pads you already pressed stay white, on the screen and on your Launchpad.
- **Rechtzetten** (*straighten*, on by default) moves your hits onto the real drum hits of the song. Off = exactly as
  you pressed.
- Every drum has a row with its hits: bright = yours, dim = found in the song. Click to add or remove a hit.
- **The real hit on your pad**: only the hits you play leave the song, and your pad plays back exactly that hit. Played on
  time, it sounds like the original. Between the hits of the song you hear the sound you chose for the pad.
- **Andere drums horen** (*hear the other drums*): every hit you do not play keeps sounding in the song. No drumming today?
  Choose **Speelt PadPlay** and PadPlay plays your hits.
- You can also hit your drum pads while recording with **Andere hand opnemen**; they are saved along.

**Only a part of the song**: choose a section at the top of the Studio, or drag over the waveform in *Drums*. The cover
then plays just that part, also on the Podium and in a video.

## Drumkit

Want a whole kit? In the same tab you add a **drum kit** in a fixed zone — 4×4 bottom left, 4×4 bottom right, or the
left/right half (4×8) — on every page. The melody pieces go on the rest of the grid, so you play two things at once.

- **Built-in sounds, no download**: kick, 808 kick, hard kick, snare, tight snare, clap, rimshot, snap, closed/pedal/open
  hi-hat, shaker, tambourine, low/mid/high tom, conga, clave, cowbell, crash, ride and zap. They are calculated by
  PadPlay itself (like a drum machine), so they always sound clean. The layout is like a drum machine: kick, snare and
  hi-hats on the bottom row. A closed hi-hat cuts off an open one.
- **Drumkit maken** is ready instantly: the song plays as normal and you drum along.
- **Zonder de drums van het liedje** (*without the drums of the song*) first separates melody and drums
  (harmonic/percussive separation, a few seconds). Then the melody pads play without drums, and the drum pads light up
  right before a kick, snare or hi-hat in the song. You can turn this on later too with **Melodie zonder drums**.
  With the optional AI the separation is clean; without it, some drums stay in the melody.
- **Klanken uit het liedje** (*sounds from the song*) gives every drum pad a hit from the song itself.
- Per drum pad: **Ingebouwd** (pick any sound, **pitch** ±12 semitones, **length** 25–300 %), **Uit het liedje**
  (*from the song*, a hit cut from the drum part) or **Eigen bestand** (*your own file*, wav/mp3/flac). Also a name,
  type, volume, colour and light effect.
- *Speel het liedje* / *Volg de stip*: drum hits light up on time (bonus score), or let the computer play the drums.
  *Jam*: drum pads are free to play and can be looped.
- Adding or removing a kit keeps your own layout: pads that were in the drum zone move to a free spot.

## Hold and fast repeats

- **Vasthouden = doorspelen** (*hold = keep playing*): hold a pad down (longer than 0.3 s) and the song keeps playing
  by itself until you let go. This gives no points and no misses. In Jam, holding a pad plays on into the next pieces
  of the song.
- **Snel herhalen** (*fast repeats*): press the pad of the piece you just played again and that piece starts again
  (a stutter or roll). It does not count as a mistake.
- Studio → Indeling (*Layout*) → **Tikken op deze pad** (*taps on this pad*): chop a piece into taps that all stay on
  the **same pad**, per beat, ½ beat, ¼ beat or 2×/3×/4×. Fast passages then become quick repeated taps on one pad.
- **Doorgaan op deze pad** (*continue on this pad*), in Studio → Indeling or by right-clicking a pad in Studio → Licht:
  the next pieces of the song go on the same pad. Pressing that pad several times plays the song onwards,
  piece after piece, instead of repeating one piece.
- Both options can be switched off in Settings → Spelen.

## Loops in Jam

Four loop tracks. Press a loop button: it **records** from the next bar, press again to **play**, again to **mute**.
Quantise (off, 1/16, 1/8, 1/4), metronome, song tempo. Loops replay both the sound and the light effects.

## Buttons on the Launchpad

Every button around the grid has a function, and you can change all of them in
Settings → **Knoppen** (*Buttons*), separately for the play modes and for Jam.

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
| **Space** | play / pause |
| **R** | start over |
| **Esc** | stop (also stops a recording) |
| **F1–F4** | switch mode |
| **Ctrl + ← / →** | previous / next song |
| **Ctrl+Z / Ctrl+Y** | undo / redo in the Studio |
| **Ctrl+Shift+S** | continue in a copy of this cover (everything is saved by itself) |
| **Ctrl+C / Ctrl+V** | copy / paste a pad's style (colour + light effect) in the Studio |
| **Ctrl+A** | select every pad on the page in the Studio |
| **Delete** | remove the light effects of the selected pads |
| **Any letter key** | taps the correct pad (Play/Follow) or the nearest target (Rhythm) |

## Studio (design every pad yourself)

Load a song and open **Studio**. Dragging a single song into the window opens it there straight away.
Undo/redo, and **export/import** a whole cover as a `.padplay` file to share it.

### Licht (*Light*)

- **Lichtshow** (*light show*): one button lights the whole cover to the music. Choose calm, lively or party and a set of
  colours; you see it right away, and Ctrl+Z takes it back.

- **Pick pads.** Click a pad on the grid to choose it; you hear its piece and see its effect. **Ctrl+click** picks several pads at once. You can also press pads on the real Launchpad.
- **Padkleur** (*pad colour*): quick colours, recent colours, or any colour you like.
- **Lichteffect** (*light effect*): what happens when the pad is pressed.
  - Up to 4 **layers** play at the same time, for example a glow plus a rainbow sweep.
  - **Vorm** (*shape*): more than 50 shapes. Some examples: glow, pulse, rings, explosion, diamond, star, laser, comet,
    sweep, split, wipe, zigzag, waves, bounce, rain, sparkles, confetti, fireworks, meteors, radar, spiral, snake,
    pinwheel, corners, heart, lightning, glitch, tunnel, plasma, equalizer and scanner. New are orbit, fountain, helix,
    digital rain, echo, shutters, flames and dissolve.
  - **Kleur** (*colour*): one colour, a gradient, rainbow, flowing rainbow, random or next colour on every press.
  - **Richting** (*direction*):
    - *Vanaf de pad* (*from the pad*) works from **every** pad: a pad in the middle sends the effect to **both sides**
      (a rainbow sweep goes left and right at once), a pad on the edge goes to the opposite side, a corner goes diagonally.
    - Fixed directions: up, down, left, right, the 4 diagonals, **both sides horizontal**, **both sides vertical** and **all sides**.
  - **Snelheid** (*speed*), **grootte** (*size*) and **helderheid** (*brightness*).
  - **Duur** (*duration*): Normaal (one animation) up to 60 seconds. A long effect keeps going cleanly
    while the song plays.
    - Equalizer, plasma, fire, radar, waves and the like keep moving.
    - Ripples, sweeps, rain and the like repeat.
    - At the end the effect fades out smoothly.
    - Pressing the same pad again **extends** a running long effect instead of stacking a second one on
      top, so it stays clean.
    - When many effects run at once, the one closest to ending makes room first, so long effects are not
      cut off.
  - **Neon**: a bright, fully saturated colour with a slightly white core and a wider glow.
- **Presets**: **10,000 patterns** that each move differently, with a moving preview, in 12 categories
  (waves, turning, strokes, paths, mosaic, orbits, fireworks, laser lines, flow, rhythm, pictures, games).
  The more than 2,000 classic presets are still there under *Klassiek* (*classic*).
  Search by shape, colour or movement (e.g. *spiraal blauw*, *hart*, *snel*). The dice button shows the list in
  another order. Click a preset to put it on the selected pads, or **drag it onto any pad**.
- **Right-click a pad** for a quick menu. If the pad is part of the selection, the menu works on all selected
  pads. The menu has categories you can fold open and closed.
  - **Kleur** (*colour*): 16 colours plus 8 neon colours. A neon colour also switches neon on. Pad and light
    effect take the colour together.
  - **Elke pad een andere kleur** (*every pad a different colour*): a rainbow across the selection, or across
    the whole page if you picked one pad. **Verrassing** (*surprise*) gives random colours.
  - **Lichteffect** (*light effect*): neon on/off, one click for glow, ripple, explosion, sweep, equalizer,
    plasma, flames, sparkle, rain or tunnel, your own presets, and a button for the light designer.
  - **Hoe lang het licht doorgaat** (*how long the light lasts*): Normaal, 2, 4, 8, 10 or 16 seconds, or type
    your own value (a comma or a dot both work, e.g. `2,5`).
  - **Vaker op deze pad drukken** (*press this pad more often*):
    - *Doorgaan* (*continue*) +1, +2, +4, your own number, or "to the end of the section" puts the next pieces
      of the song on this pad too. Press it a few times and the song simply continues, without repeating the
      same piece.
    - *Tikken* (*taps*) chops every piece of the pad into taps: per beat, per ½ beat, per ¼ beat, every 2
      beats, or every number of beats you type (`0,333` gives triplets).
  - Preview, copy, paste and remove effect.
  - Everything can be undone with Ctrl+Z.
- **Licht-ontwerper** (*light designer*, button above the presets, in the quick menu or under *Eigen preset*):
  build your own effect and save it as a preset. A large live preview (click a pad in it to start the effect
  there; also shown on the real Launchpad), and every setting in its own category:
  - **Vorm** and **Beweging**: all shapes, direction, speed and size.
  - **Kleuren**: every colour mode, plus your own colour list with up to 16 colours. Use it as a gradient across
    the shape, flowing, fading from colour to colour over time, or the next colour on every press. Soft or hard
    transitions, colour speed, reorder, reverse, and quick sets (sunset, ocean, fire, ice, neon, forest, candy,
    rainbow).
  - **Timing**: duration, wait before starting, fade in and fade out.
  - **Helderheid** (*brightness*): brightness, pulsing (rate and depth), flicker and neon.
  - **Kleurtoon** (*tone*): saturation and hue drift (degrees per second).
  - Saved presets show up under **Van mij** (*mine*) and in the quick menu. You can also put the effect straight on
    the pads you had selected.
- **Randlicht** (*edge light*): the on-screen Launchpad looks like the Mini MK3, with the arrows,
  Session/Drums/Keys/User on top, the arrow buttons and Stop Solo Mute on the right, and the logo. Like on the
  device, those buttons light up along their edge and printing rather than as a full square. Click one in the
  Studio (Ctrl+click for more) to give it its own light. The button keeps doing its job; only its lamp changes.
  - **Presets**: white, breathing blue, on the beat, heartbeat, on the bar, disco, police, rainbow, rainbow wave,
    chase, neon chase, ocean, sunset, fire, stars, volume, section colour, on press.
  - **Animatie**: steady, breathe, on the beat, on the bar, blink, colour per beat, colour flow, rainbow, wave,
    chase, sparkle, volume, section colour, on press. Everything follows the tempo of the song.
  - **Kleuren**: your own colour list (up to 16), soft or hard transitions.
  - **Tempo en helderheid**: speed, brightness, lowest level and offset (comma or dot).
  - **Op meer knoppen**: copy to the whole top row, the right column or every edge button, or make them follow
    one another.
  - **Hele rand**: let the pad light effects continue over the edge buttons and the logo, or clear all edge light.
  - Edge light is saved with the song and its versions, and also shows in Play mode and on the real Launchpad.
- **Copy a style**: drag one pad onto another to copy its **colour and light effect** together, or use the copy/paste
  buttons (Ctrl+C / Ctrl+V). The style also goes onto the Windows clipboard, so you can paste it into another song.
- **Eigen preset** (*own preset*) puts your current effect under **Van mij** (*mine*), next to your drawings. Right-click there to rename it.
- **Ook gebruiken op** (*also use on*) copies the effect, or colour + effect, to this page, to every pad of the same section, or to all pads.
- **Kleuren** (*colours*, palette button above the grid):
  - **Alles één kleur** (*everything one colour*) makes every pad of the song the same colour in one click.
  - **Alle lichteffecten weg** (*remove all light effects*) leaves only the pad colours.
  - Colour themes: Standaard, Neon, Zonsondergang, Oceaan, Vuur, IJs, Bos, Snoep and Cyber. Each section keeps its
    own colour within the theme.
  - Undo works.
- An empty Launchpad (new cover) starts in one calm colour and without light effects.

### Indeling (*Layout*)

- **Timeline**: scroll with the wheel, zoom with Ctrl+wheel, drag a cut point (snaps to beats; Alt = free),
  right-click to cut, merge, or give a piece its own pad.
- **Pads**: drag a pad to another spot, click to hear it, **Koppelen** (*Link*) a piece to a pad.
- **Kleuren per deel** (*colours per section*): one colour for every chorus, verse and so on.
- **Tempo**: ×2, ÷2, shift the bar line, or nudge all beats by ±10 ms.
- **Automatisch** goes back to the automatic layout; your saved versions stay.

### Opnemen (*Record*)

Make your own choreography live: the song plays and you press pads on the Launchpad (or with the mouse).
Every press becomes a cut point on that pad. The right-hand buttons switch pages while recording.
Count-in, quantise (off / ½ beat / beat), metronome, start from any section, redo, apply as layout — and undo.

**Wrong pad while recording?** Press **Vorige druk weg** (*remove last press*), **Backspace**, **Ctrl+Z** or
**←** (third button on the top row of the Launchpad). The last press is removed, and the song jumps back to
about two beats before it, but never before the press you kept before that. You then press the right pad
straight away and keep recording. Press it again to go back one more press. The ← button glows orange while
there is something to remove.
Started from **+ → Leeg inspelen**, the recording starts on an empty Launchpad from the beginning and becomes a new version.

**Andere hand opnemen** (*record your other hand*): play one hand first, then the other one over it.
The song starts again and the pads of your first hand light up as they play; pages change by themselves.
- With **Start bij eerste pad** the song waits: the pads your first hand plays there blink, and your first press starts the
  song. Click the waveform to start somewhere else.
- What you press at (almost) the same time is joined. The rest becomes a press of its own.
- The slider **Samen binnen** (*together within*, 0.05–0.30 s) sets how far apart the two hands may be. You see the result
  right away, for example "38 samen · 5 los", with both hands below each other on the timeline.
- **Klinkt alleen samen** (*only sounds together*, on by default): joined pads only play when you press them all within
  0.3 s. One pad alone stays silent.
- It also works on a cover you already have, and you can add a third layer. Remove the last hand without losing the first.

**Nieuwe pads** (*new pads*) decides what newly pressed pads look like:
- **Rustig** (*plain*, default): one calm colour and no light effects, so you colour them yourself.
- **Eigen kleur** (*own colour*): every new pad gets the colour you pick.
- **Per deel** (*per section*): every section of the song gets its own colour (automatic).
- **Lichteffecten** (*light effects*): off by default; turn it on to give every new pad a light effect right away.

Nothing is filled in for you: what comes before your first press and after you stop stays "not on a pad yet" (grey),
plays by itself, and can be placed later.

### Drums

See *Play the drums yourself* and *Drumkit* above.

Everything is saved automatically, per song and per version.

## Beat maken and Piano (archived)

*Beat maken* (step sequencer) and *Piano* were taken out of the app on 2026-12-05. Their code (including
the SoundFont download for GeneralUser GS, MIDI export and MIDI-keyboard support) is kept in
[`archief/beat-en-piano`](archief/beat-en-piano/LEESMIJ.md), with steps to put them back.

<!-- Old description of the piano, kept for when it comes back (the Beat maken text is in git history):

## Piano

A virtual piano you play with the computer keyboard, the mouse, a USB MIDI keyboard or the Launchpad.

- **Computer keyboard**, with the same layout as online virtual pianos:
  - The white keys are `1 2 3 4 5 6 7 8 9 0 q w e r t y u i o p a s d f g h j k l z x c v b n m`,
    from low to high (starting at C2).
  - **Shift** plus a key plays the black key just to the right of it, so `!` (Shift+1) is C#.
  - Keys go by their place on the keyboard, not by the letter your layout prints, so the layout works on
    AZERTY and QWERTZ keyboards too.
  - **Space** is the sustain pedal (hold it down).
  - **↑ / ↓** change the octave and **← / →** transpose by a semitone.
- **Mouse:** click a key, or drag over the keys for a glissando. A click lower on a key plays louder.
- **MIDI keyboard (plug and play):** plug it in by USB and it works within a second or two. Unplugging and
  plugging back in works too. All channels count. The sustain pedal, pitch bend and the modulation wheel work.
  The Launchpad itself is skipped. A dot shows which keyboard is connected, and a switch turns MIDI input off.
- **Sounds:**
  - every SoundFont instrument, ordered in 16 families (pianos, organs, guitars, strings, brass…) plus drum
    kits, with a search box;
  - or the built-in synths, which need no download.
- **Options:** key labels (letters, note names or none), 61 or 88 keys, velocity, volume, and the effects from
  *Beat maken* (reverb, echo, tone and so on).
- **Opnemen / afspelen** (*record / play back*): recording starts at your first note and keeps the pedal too.
  While it plays back, the keys light up in blue. Export the take as **MIDI** or as **WAV**.
- **On the Launchpad:**
  - the grid is a keyboard in fourths, like the Launchpad's own note mode;
  - the top row has octave down, octave up, sustain, record and play.

-->

## Projecten (*Launchpad projects*)

Play existing Launchpad projects without Ableton or Max for Live: **download, import, connect, play.**

- **Import**: drag a project ZIP or a `.als` Live Set into the window, or use **Project importeren** (*Import project*). Apollo Studio projects (`.approj`, `.aptrk`) are imported too; they contain light only (no audio), converted per button into RGB light clips. UniPacks (UniPad: a folder, `.zip` or `.uni` with `info` and `keySound`) are imported with sounds, `keyLED` light files, chains as pages and `autoPlay` as the Autoplay timeline.
  - PadPlay unpacks it safely and converts it to its own format.
  - The samples are copied into its own library (`%APPDATA%\PadPlay\projects`).
  - After that, the original download is no longer needed.
- **What gets converted**:
  - pages and page buttons;
  - every pad's sample (start/end, volume, pan, fades, choke groups);
  - the **original light files** in the project's own palette;
  - automatic page switches (Auto-Page);
  - the tutorial;
  - the arrangement, for autoplay.
- **Modes** (all three use the same engine):
  - **Spelen** (*Play*): play the project yourself.
  - **Leren** (*Learn*): the pads you should press light up, following the tutorial.
  - **Automatisch** (*Autoplay*): PadPlay plays the project for you, page changes included.
- **Your own order**: favourites, folders and your own names for projects, just like covers.
- **Compatibility**: every project gets an honest status, from *Volledig ondersteund* (*fully supported*) and *Speelbaar* (*playable*) to *Ongeldig project* (*invalid project*).
  - **Diagnose** shows the report: which devices are reproduced, approximated or not supported, and which files are missing.
  - Lights are never silently replaced by generated ones.
- **Hardwaretest** (*Hardware test*): press every button once and check the palette on the device itself.
- Max for Live devices are **never executed**; PadPlay only reads their saved settings.

Details, test results and what is not (yet) supported: [docs/projecten-speler.md](docs/projecten-speler.md).

## Settings

One category at a time, short rows with a switch or a choice; hover a label for its explanation.

- **Launchpad → Kleuren** (*colours*): how bright and pure the pads are on an RGB Launchpad. **Fel** (*vivid*, the default) lifts weak
  light and removes the pale mix that LEDs add, **Extra fel** goes further, **Precies** (*exact*) sends the colours as they were made.
  The screen does not change.
- **Launchpad**: connection, test lights/text, brightness, model, MIDI ports if auto-detection fails.
- **Licht** (*Light*): music bars and the idle animation.
- **Indeling** (*Layout*): piece length, automatic layout style and what the Launchpad shows.
- **Spelen** and **Knoppen** (*Play*, *Buttons*): only when the Play tab is on.
- **Geluid** (*Sound*): output device, volume and test sound.
- **Weergave** (*Appearance*): theme — **Systeem** (follows Windows), **Licht** (light) or **Donker** (dark) —, album covers, and the switch for the Play tab.
- **Sneltoetsen** (*Shortcuts*): every keyboard shortcut at a glance (also with **F1**).
- **Opslag** (*Storage*): every split song and project by name, with its size and a button to remove it. Songs and covers
  stay; splitting again is always possible. Also the data folder and clearing the analysis.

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
the pad layouts, drum separation and the kit, the looper, recording, the button map and all play modes,
and the project importer (safe unpacking and XML, conversion, Max for Live adapters) and project player.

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

## License

Copyright (C) 2026 ONCExDEV

Licensed under the [GNU Affero General Public License v3.0](LICENSE). You may use, change and share it, but anything you distribute or offer over a network that is based on it must also be released under the AGPL-3.0 with its source code.
