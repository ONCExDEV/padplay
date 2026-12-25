# PadPlay

**English** · [Nederlands](README.nl.md)

Play your own music on a **Novation Launchpad**. PadPlay listens to a song, finds the tempo, the bars and the
sections, cuts it into pieces, puts them on the pads and adds a light show to match. You play it, change it, record
your own version, or save it as a video.

It is a Windows app: one file, no installation, no account. Everything runs on your own computer.

Made for the **Launchpad Mini MK3**, and it also knows the MK1, S, Mini, MK2, Pro, X and Pro MK3. No Launchpad at
hand? Use the mouse or the keyboard.

## What it does

- **Covers from any song.** Drop in an mp3, flac, wav, ogg, m4a or aiff and get a playable layout with lights.
- **Your own version.** Move pads, pick colours, draw lights, and record your own order. Everything saves itself, and
  you can undo it.
- **The drums are yours.** Take the kick, snare or hi-hat out of a song and play them yourself. Your pad gives back the
  real hit from the song.
- **Samples.** Cut a song into drums, bass, melody and vocals, and play them in time.
- **Projects made by others.** Open Launchpad projects from Ableton Live, UniPad and Apollo Studio, without those
  programs.
- **Stage.** Full screen, just your Launchpad. Record yourself and save it as a video for YouTube, TikTok or Reels.
- **Your look.** Six themes: Night, Graphite, Ocean, Ember, Daylight and Sand. PadPlay can also follow Windows.
- **English and Dutch.** Switch whenever you like in Settings; your data stays the same.

## Getting started

1. Download PadPlay from the [releases page](https://github.com/ONCExDEV/padplay/releases) and start `padplay.exe`.
2. Plug in your Launchpad. PadPlay finds it by itself.
3. Choose your music folder in **Music**, or drop a song on the window.
4. Double-click a song to listen to it. Open it in the **Studio** to change it, or on **Stage** to play.

Launchpad not responding? Close Ableton and other music programs first: Windows lets only one program use it at a time.

## Finding your way

The screens are on the left.

| Screen | What it is for |
|---|---|
| **Home** | Pick up where you left off |
| **Music** | Your songs, favourites and playlists. PadPlay follows one folder and never changes your files. |
| **Covers** | All your own covers, in folders |
| **Studio** | Make a cover: Lights, Layout, Record and Drums |
| **Samples** | Play sounds cut from your songs |
| **Stage** | Perform, full screen |
| **Projects** | Play Launchpad projects made by others |

Settings and the state of your Launchpad are always within reach. **Ctrl + K** finds any song, cover, project or
setting, and **F1** shows all shortcuts.

### Studio

- **Lights**: a colour and light effect for every pad, up to four layers at once. Choose from 10,000 patterns, draw your
  own, or let PadPlay light the whole song in one go.
- **Layout**: which piece of the song is on which pad, and how long the pieces are.
- **Drums**: choose which drums you want to play and which pads they are on.
- **Record**: the one place to record. Play the pads and the drums together, listen to the result, and put it
  *In time with the song* if you like. Then choose **Save** or **Start over**. You can record your other hand on top.

### Samples

Every song has its own board, so nothing gets in the way of anything else. Click a song and its sounds are there: kick,
snare, hi-hat, whole beats, bass, melody and vocals. Take a beat apart, or make your own.

### Projects

Choose **Import**, or drop files on the window. PadPlay opens:

| From | Files |
|---|---|
| Ableton Live | `.als`, a project folder or a ZIP, including Kaskobi projects |
| UniPad (UniPack) | a folder, `.zip` or `.uni` |
| Apollo Studio | `.approj` and `.aptrk` (lights only) |

Sounds, pages, lights and the tutorial come along. Play it yourself, learn it step by step, or let it play by itself.
PadPlay only reads projects: devices and scripts inside them are never run.
More in [docs/projecten-speler.md](docs/projecten-speler.md) (Dutch).

## Good to know

- **Your data** is in `%APPDATA%\PadPlay`. Settings → **Backup** puts everything in one file; there is also a daily
  backup.
- **Optional downloads** in Settings: a model that splits songs cleanly into vocals, bass, melody and separate drums
  (288 MB), and a set of instruments (32 MB). PadPlay works without them.
- **Looper and game modes** are switched off at first. Turn them on in Settings.
- **For other programs**: PadPlay has a built-in MCP server (`padplay.exe --mcp`). It works in its own copy of your data;
  nothing changes for you until you accept it in Settings.

## Building from source

You need Windows and [Rust](https://rustup.rs).

```powershell
cargo build --release
cargo test
```

The result is `target\release\padplay.exe`, one standalone file. To see the analysis of a song in the terminal:

```powershell
.\target\release\padplay.exe --analyze "song.mp3"
```

The code is explained in [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md), and the screens in [docs/UI.md](docs/UI.md)
(Dutch). Third-party licences are in [docs/THIRD_PARTY_LICENSES.md](docs/THIRD_PARTY_LICENSES.md).

## Licence

Copyright (C) 2026 ONCExDEV

[GNU Affero General Public License v3.0](LICENSE). You may use, change and share PadPlay. If you distribute something
based on it, or offer it over a network, you must release its source code under the same licence.
