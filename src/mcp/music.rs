//! Klanken, Looper-sessies, sampleborden, projecten, splitsen, onderdelen en bestanden maken.

use super::covers;
use super::friendly::{pad_text, parse_color, parse_grid_pad};
use super::tools::{Args, Out, State, choose};
use crate::analysis::key::SongKey;
use crate::analysis::split;
use crate::analysis::stems::DrumKind;
use crate::analysis::{self, Analysis};
use crate::audio::instruments::{Sound, SoundBank, Synth, drum_at};
use crate::config::Config;
use crate::download::{self, Extra, fmt_size};
use crate::mix::render::{Options, Renderer, Setup};
use crate::mix::source::{Grid, Source};
use crate::mix::{self, BAR, BPM_RANGE, Clip, Content, Lane, MAX_LANES, Note, Pattern, SLOTS, Session};
use crate::project::{importer, store};
use crate::samples::lay::{self, Area, Cat, Cats, Cut, EVERYTHING, Wish};
use crate::samples::rhythm;
use crate::samples::{self, Board, PadMode, SamplePad};
use crate::song::map::CoverFile;
use crate::song::parts::{self, Part};
use crate::song::versions::display_name;
use crate::video::{self, paint::Format};
use anyhow::{Context, bail, ensure};
use serde_json::Value;
use std::fmt::Write;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use std::time::Duration;

const PARTS: [(&str, Part); 4] = [("Drums", Part::Drums), ("Bass", Part::Bass), ("Vocals", Part::Vocals), ("Rest", Part::Rest)];
const RATE: u32 = 44_100;

/// Eén uit een lijst op nummer of naam (ook een deel van de naam, als er maar één past).
fn one_of<T>(what: &str, given: &str, all: Vec<T>, id: impl Fn(&T) -> String, name: impl Fn(&T) -> String) -> anyhow::Result<T> {
    let low = given.trim().to_lowercase();
    let exact = |x: &T| id(x) == given.trim() || name(x).to_lowercase() == low;
    let hits: Vec<usize> = match all.iter().position(exact) {
        Some(i) => vec![i],
        None => all.iter().enumerate().filter(|(_, x)| name(x).to_lowercase().contains(&low)).map(|x| x.0).collect(),
    };
    let some = |l: Vec<&T>| l.iter().take(15).map(|x| format!("{} = {}", id(x), name(x))).collect::<Vec<_>>().join("; ");
    match hits[..] {
        [i] => Ok(all.into_iter().nth(i).context("list")?),
        [] => bail!("{what} '{given}' does not exist. There are: {}", some(all.iter().collect())),
        _ => bail!("more than one {what} matches '{given}': {}", some(hits.iter().map(|&i| &all[i]).collect())),
    }
}

pub fn session(q: &str) -> anyhow::Result<Session> {
    one_of("session", q, mix::list(), |s| s.id.clone(), |s| s.name.clone())
}

pub fn board(q: &str) -> anyhow::Result<Board> {
    let b = one_of("board", q, samples::list(), |s| s.id.clone(), |s| s.name.clone())?;
    // Zoals de app hem opent.
    Ok(samples::load(&b.id).unwrap_or(b))
}

pub fn project(q: &str) -> anyhow::Result<store::Summary> {
    one_of("project", q, store::list(), |s| s.id.clone(), |s| s.meta.title.clone())
}

pub fn store_session(st: &State, label: &str, s: &mut Session) -> anyhow::Result<()> {
    let _g = st.write(&format!("{label}: {}", s.name), &[mix::dir().join(format!("{}.json", s.id))])?;
    s.modified = mix::now_secs();
    mix::save(s)
}

pub fn store_board(st: &State, label: &str, b: &mut Board) -> anyhow::Result<()> {
    let _g = st.write(&format!("{label}: {}", b.name), &[samples::dir().join(format!("{}.json", b.id))])?;
    b.modified = mix::now_secs();
    samples::save(b)
}

// ---------- klanken ----------

/// De SoundFont, als die er is (één keer inlezen).
fn bank() -> Option<Arc<SoundBank>> {
    static BANK: Mutex<Option<Arc<SoundBank>>> = Mutex::new(None);
    let mut g = BANK.lock().unwrap_or_else(|e| e.into_inner());
    if g.is_none() && Extra::Instruments.ready() {
        *g = SoundBank::load(&Extra::Instruments.file(0)).ok().map(Arc::new);
    }
    g.clone()
}

/// Namen van drums in een beat, met hun noot.
const DRUMS: [(&str, u8); 22] = [
    ("kick", 36),
    ("kick808", 35),
    ("kickhard", 65),
    ("snare", 38),
    ("snaretight", 40),
    ("clap", 39),
    ("rim", 37),
    ("snap", 58),
    ("hat", 42),
    ("pedalhat", 44),
    ("openhat", 46),
    ("shaker", 69),
    ("tambourine", 54),
    ("lowtom", 43),
    ("midtom", 47),
    ("hightom", 48),
    ("conga", 62),
    ("clave", 75),
    ("cowbell", 56),
    ("crash", 49),
    ("ride", 51),
    ("zap", 66),
];

pub fn find_sounds(a: &Args) -> anyhow::Result<Out> {
    let q = a.text("query").unwrap_or_default().to_lowercase();
    let mut rows = vec!["Drums | built-in drum kit".to_string()];
    rows.extend(Synth::ALL.iter().map(|s| format!("{s:?} | built-in synth, {}", s.name())));
    rows.extend(samples::list().iter().map(|b| format!("board:{} | sample board '{}', {} pads", b.id, b.name, b.pads.len())));
    let mut o = String::new();
    match bank() {
        Some(b) => rows.extend(b.presets.iter().map(|p| format!("font:{}:{} | {}{}", p.bank, p.patch, p.name, if p.is_kit() { " (drum kit)" } else { "" }))),
        None => o += "More instruments (piano, strings, real drum kits) are available after install_component Instruments.\n",
    }
    let words: Vec<&str> = q.split_whitespace().collect();
    rows.retain(|r| words.iter().all(|w| r.to_lowercase().contains(w)));
    let n = a.count("limit", 40).clamp(1, 300);
    let _ = writeln!(o, "{} sounds. Use the part before | as 'sound'.\n{}", rows.len(), rows.iter().take(n).cloned().collect::<Vec<_>>().join("\n"));
    if rows.len() > n {
        let _ = writeln!(o, "… {} more; search with a word", rows.len() - n);
    }
    let _ = write!(o, "Drum names for a beat: {}", DRUMS.iter().map(|d| d.0).collect::<Vec<_>>().join(", "));
    Ok(Out::text(o))
}

fn sound(q: &str) -> anyhow::Result<Sound> {
    if q.eq_ignore_ascii_case("drums") {
        return Ok(Sound::Drums);
    }
    if let Some(s) = Synth::ALL.iter().find(|s| format!("{s:?}").eq_ignore_ascii_case(q) || s.name().eq_ignore_ascii_case(q)) {
        return Ok(Sound::Synth(*s));
    }
    if let Some(id) = q.strip_prefix("board:") {
        let b = board(id)?;
        return Ok(Sound::Board { id: b.id, name: b.name });
    }
    let b = bank().with_context(|| format!("unknown sound '{q}'. Built-in: Drums, {}. More after install_component Instruments", Synth::ALL.map(|s| format!("{s:?}")).join(", ")))?;
    let numbers = q.strip_prefix("font:").and_then(|r| r.split_once(':')).and_then(|(a, b)| Some((a.parse::<u16>().ok()?, b.parse::<u8>().ok()?)));
    let p = b.presets.iter().find(|p| numbers.map_or_else(|| p.name.eq_ignore_ascii_case(q), |n| n == (p.bank, p.patch)));
    let p = p.with_context(|| format!("unknown sound '{q}'. Search with find_sounds"))?;
    Ok(Sound::Font { bank: p.bank, patch: p.patch, name: p.name.clone() })
}

// ---------- looper ----------

const NOTES: [(&str, i32); 7] = [("c", 0), ("d", 2), ("e", 4), ("f", 5), ("g", 7), ("a", 9), ("b", 11)];

/// "C4", "F#2", "Bb3" of een nummer.
fn note(s: &str) -> anyhow::Result<u8> {
    let bad = || format!("'{s}' is not a note. Use C4, F#2, Bb3 or a number 0-127 (C4 = 60)");
    let t = s.trim().to_lowercase();
    if let Ok(n) = t.parse::<u8>() {
        ensure!(n < 128, bad());
        return Ok(n);
    }
    let base = NOTES.iter().find(|n| t.starts_with(n.0)).with_context(bad)?.1;
    let rest = &t[1..];
    let (shift, rest) = match rest.chars().next() {
        Some('#') => (1, &rest[1..]),
        Some('b') => (-1, &rest[1..]),
        _ => (0, rest),
    };
    let octave: i32 = rest.parse().ok().with_context(bad)?;
    u8::try_from((octave + 1) * 12 + base + shift).ok().filter(|n| *n < 128).with_context(bad)
}

fn key(s: &str) -> anyhow::Result<SongKey> {
    let low = s.trim().to_lowercase();
    let mut w = low.split_whitespace();
    let tonic = note(&format!("{}4", w.next().unwrap_or_default())).ok().with_context(|| format!("'{s}' is not a key. Use for example 'A minor' or 'F# major'"))? % 12;
    let minor = match w.next() {
        None | Some("major" | "majeur") => false,
        Some("minor" | "mineur") => true,
        _ => bail!("'{s}' is not a key. Use for example 'A minor' or 'F# major'"),
    };
    Ok(SongKey { tonic, minor })
}

fn lane(s: &Session, q: &str) -> anyhow::Result<usize> {
    let by_name = s.lanes.iter().position(|l| l.name.eq_ignore_ascii_case(q));
    let by_nr = q.parse::<usize>().ok().and_then(|n| n.checked_sub(1)).filter(|&n| n < s.lanes.len());
    by_name.or(by_nr).with_context(|| format!("track '{q}' does not exist. There are: {}", s.lanes.iter().enumerate().map(|(i, l)| format!("{} = {}", i + 1, l.name)).collect::<Vec<_>>().join(", ")))
}

/// Stappen als "x...X..." naar noten in tellen.
fn steps(o: &Value) -> anyhow::Result<(f64, Vec<Note>)> {
    let o = o.as_object().filter(|o| !o.is_empty()).context("steps is an object like {\"kick\":\"x...x...x...x...\"}")?;
    let (mut notes, mut long) = (Vec::new(), 0usize);
    for (name, line) in o {
        let key = match DRUMS.iter().find(|d| d.0.eq_ignore_ascii_case(name)) {
            Some(d) => d.1,
            None => name.parse::<u8>().ok().filter(|n| drum_at(*n).is_some()).with_context(|| format!("unknown drum '{name}'. Choose from: {}", DRUMS.map(|d| d.0).join(", ")))?,
        };
        let line: Vec<char> = line.as_str().context("a line of steps is a text like \"x...x...\"")?.chars().filter(|c| !c.is_whitespace() && *c != '|').collect();
        ensure!((1..=256).contains(&line.len()), "a line has 1 to 256 steps");
        long = long.max(line.len());
        for (i, c) in line.iter().enumerate() {
            let vel = match c {
                'X' => 127,
                'x' | 'o' => 96,
                '-' | '.' | '_' | '0' => continue,
                _ => bail!("'{c}' is not a step. Use x (hit), X (accent) and . (rest)"),
            };
            notes.push(Note { at: i as f64 / 4.0, len: 0.25, key, vel, ch: 0 });
        }
    }
    // Hele maten: anders loopt de herhaling uit de pas.
    let period = ((long as f64 / 4.0) / BAR).ceil() * BAR;
    notes.sort_by(|a, b| a.at.total_cmp(&b.at));
    Ok((period, notes))
}

fn melody(a: &Args) -> anyhow::Result<(f64, Vec<Note>)> {
    let mut out = Vec::new();
    for v in a.list("notes") {
        let n = Args(v);
        let at = n.number("at").context("each note needs at (in beats, 0 = start)")?;
        let len = n.number("length").unwrap_or(0.5);
        ensure!((0.0..4096.0).contains(&at) && len > 0.0 && len <= 1024.0, "a note lies between 0 and 4096 beats and has a length above 0");
        let vel = n.number("velocity").unwrap_or(100.0).clamp(1.0, 127.0) as u8;
        // Een akkoord mag als "C4 E4 G4".
        for k in n.need("note")?.split([' ', ',']).filter(|s| !s.is_empty()) {
            out.push(Note { at, len, key: note(k)?, vel, ch: 0 });
        }
    }
    ensure!(!out.is_empty(), "notes is empty");
    let end = out.iter().map(|n| n.at + n.len).fold(0.0, f64::max);
    let period = a.number("pattern_bars").map_or_else(|| (end / BAR - 1e-6).ceil().max(1.0) * BAR, |b| b.clamp(0.25, 1024.0) * BAR);
    ensure!(out.iter().all(|n| n.at < period), "there are notes after the end of the pattern ({period} beats); raise pattern_bars");
    out.sort_by(|a, b| a.at.total_cmp(&b.at));
    Ok((period, out))
}

/// Een clip op de tijdlijn (`bar`) of in een vakje (`slot`).
fn put(s: &mut Session, l: usize, a: &Args, mut c: Clip) -> anyhow::Result<String> {
    if let Some(n) = a.number("slot") {
        ensure!((1.0..=SLOTS as f64).contains(&n), "slot is 1 to {SLOTS}");
        c.start = 0.0;
        c.len = c.period().max(1.0);
        s.set_slot(l, n as usize - 1, Some(c));
        return Ok(format!("in loop slot {n} of {}", s.lanes[l].name));
    }
    let bar = a.number("bar").unwrap_or(1.0);
    ensure!((1.0..=2000.0).contains(&bar), "bar is 1 or higher");
    c.start = (bar - 1.0) * BAR;
    if let Some(n) = a.number("bars") {
        ensure!(n > 0.0 && n <= 2000.0, "bars is above 0");
        c.len = n * BAR;
    }
    let len = c.len / BAR;
    let id = s.place(l, c);
    Ok(format!("clip {id} on {} from bar {bar} for {len} bar(s)", s.lanes[l].name))
}

fn apply(s: &mut Session, a: &Args) -> anyhow::Result<String> {
    let what = a.need("do")?;
    let track = |s: &Session| a.need("track").and_then(|t| lane(s, &t));
    Ok(match what.as_str() {
        "tempo" => {
            let b = a.number("bpm").context("bpm is missing")?;
            ensure!(BPM_RANGE.contains(&b), "bpm is {} to {}", BPM_RANGE.start(), BPM_RANGE.end());
            s.bpm = b;
            format!("tempo {b}")
        }
        "key" => {
            let k = key(&a.need("key")?)?;
            s.key = Some(k);
            format!("key {}", k.name())
        }
        "rename" => {
            s.name = a.need("name")?;
            format!("renamed to '{}'", s.name)
        }
        "add_track" => {
            ensure!(s.lanes.len() < MAX_LANES, "a session has at most {MAX_LANES} tracks");
            let snd = sound(&a.text("sound").unwrap_or_else(|| "Piano".into()))?;
            let name = a.text("name").unwrap_or_else(|| snd.name());
            ensure!(lane(s, &name).is_err(), "there already is a track '{name}'");
            s.add_lane(name.clone(), snd);
            format!("track '{name}' added")
        }
        "remove_track" => {
            let l = track(s)?;
            format!("track '{}' removed", s.lanes.remove(l).name)
        }
        "track" => {
            let l = track(s)?;
            let snd = a.text("sound").map(|q| sound(&q)).transpose()?;
            let t: &mut Lane = &mut s.lanes[l];
            if let Some(x) = snd {
                t.sound = x;
            }
            if let Some(n) = a.text("name") {
                t.name = n;
            }
            t.mute = a.flag("mute", t.mute);
            t.solo = a.flag("solo", t.solo);
            let set = |k: &str, to: &mut f32, lo: f64, hi: f64| {
                if let Some(x) = a.number(k) {
                    *to = x.clamp(lo, hi) as f32;
                }
            };
            set("volume", &mut t.gain, 0.0, 2.0);
            set("pan", &mut t.fx.pan, -1.0, 1.0);
            set("reverb", &mut t.fx.reverb, 0.0, 1.0);
            set("delay", &mut t.fx.delay, 0.0, 1.0);
            set("drive", &mut t.fx.drive, 0.0, 1.0);
            set("tone", &mut t.fx.tone, 0.0, 1.0);
            set("lowcut", &mut t.fx.lowcut, 0.0, 1.0);
            format!("track '{}' set", t.name)
        }
        "beat" | "notes" => {
            let l = track(s)?;
            let (period, notes) = if what == "beat" {
                ensure!(s.lanes[l].sound.is_drum(), "'{}' is not a drum track. Use notes, or change its sound to Drums", s.lanes[l].name);
                steps(a.get("steps").context("steps is missing")?)?
            } else {
                melody(a)?
            };
            let n = notes.len();
            let c = Clip::new(a.text("name").unwrap_or_else(|| s.lanes[l].name.clone()), 0.0, period, Content::Notes(Pattern { period, notes, voices: Vec::new() }));
            format!("{n} notes, {}", put(s, l, a, c)?)
        }
        "song" => {
            let t = covers::song(a)?;
            let k = t.key();
            let an = covers::analysis(&t)?;
            let list: Vec<Part> = a.texts("parts").iter().map(|p| choose("part", p, &PARTS)).collect::<Result<_, _>>()?;
            ensure!(list.is_empty() || parts::exists(&k), "'{}' is not split into parts yet. Use split_song first, or leave out parts for the whole song", t.display());
            let grid = Grid::of(&an);
            let key = parts::info(&k).and_then(|i| i.key);
            let mut c = s.song_clip(&t.title, Source::song(&k, &t.path, &list), grid.as_ref(), key, an.duration);
            if let Some(b) = a.number("from_bar") {
                let skip = (b - 1.0).max(0.0) * BAR;
                ensure!(skip < c.len, "the song has only {:.0} bars", c.len / BAR);
                c.offset += skip;
                c.len -= skip;
            }
            if let Some(n) = a.number("bars") {
                ensure!(n > 0.0, "bars is above 0");
                c.len = c.len.min(n * BAR);
            }
            let l = match a.text("track") {
                Some(q) => lane(s, &q)?,
                None => {
                    ensure!(s.lanes.len() < MAX_LANES, "a session has at most {MAX_LANES} tracks");
                    let base = if list.is_empty() { t.title.clone() } else { format!("{} {}", t.title, a.texts("parts").join("+")) };
                    s.add_lane(base, Sound::Synth(Synth::Piano))
                }
            };
            ensure!(a.get("slot").is_none(), "a song goes on the timeline; use bar");
            // De lengte is al bepaald; `bars` mag hem niet langer maken dan het liedje.
            let bar = Args(serde_json::json!({"bar": a.number("bar").unwrap_or(1.0)}));
            format!("{}, {}", t.display(), put(s, l, &bar, c)?)
        }
        "remove_clip" => {
            if let Some(n) = a.number("slot") {
                let l = track(s)?;
                ensure!(s.lanes[l].slot((n as usize).wrapping_sub(1)).is_some(), "slot {n} is already empty");
                s.set_slot(l, n as usize - 1, None);
                format!("slot {n} is empty")
            } else {
                let id = a.number("clip").context("clip is missing (the number from get_session)")? as u32;
                ensure!(s.find(id).is_some(), "clip {id} does not exist");
                s.remove(&[id]);
                format!("clip {id} removed")
            }
        }
        _ => bail!("unknown action '{what}'. Use tempo, key, rename, add_track, remove_track, track, beat, notes, song or remove_clip"),
    })
}

/// Kloppen deze acties op een nieuwe sessie?
#[cfg(test)]
pub fn try_actions(l: &Value) -> anyhow::Result<()> {
    let mut s = Session::fresh("test");
    l.as_array().context("list")?.iter().try_for_each(|x| apply(&mut s, &Args(x.clone())).map(drop))
}

pub fn edit_session(st: &State, a: &Args) -> anyhow::Result<Out> {
    let (q, actions) = (a.need("session")?, a.list("actions"));
    let known = mix::list().iter().any(|s| s.id == q || s.name.to_lowercase().contains(&q.to_lowercase()));
    let mut s = if known { session(&q)? } else { Session::fresh(q.clone()) };
    let mut done = Vec::new();
    for (k, x) in actions.iter().enumerate() {
        done.push(apply(&mut s, &Args(x.clone())).with_context(|| format!("action {} failed and nothing was changed", k + 1))?);
    }
    store_session(st, if known { "edit session" } else { "new session" }, &mut s)?;
    Ok(Out::text(format!("{} session '{}' (id {}). {}\n{}", if known { "Changed" } else { "Made" }, s.name, s.id, done.join("; "), about(&s))))
}

fn about(s: &Session) -> String {
    let mut o = format!("{} bpm, key {}, {:.1} bars on the timeline\n", s.bpm, s.key.map_or("not set".into(), |k| k.name()), s.length() / BAR);
    for (i, l) in s.lanes.iter().enumerate() {
        let _ = writeln!(o, "Track {} '{}' – {}, volume {:.0}%{}{}", i + 1, l.name, l.about(), l.gain * 100.0, if l.mute { ", muted" } else { "" }, if l.solo { ", solo" } else { "" });
        let clip = |c: &Clip| match &c.content {
            Content::Notes(p) => format!("{} notes, repeats every {} bar(s)", p.notes.len(), p.period / BAR),
            Content::Audio(x) => match &x.source {
                Source::Song { parts, .. } if !parts.is_empty() => format!("song, only {parts:?}"),
                Source::Song { .. } => "song".into(),
                Source::File { .. } => "recording".into(),
            },
        };
        for c in &l.clips {
            let _ = writeln!(o, "  clip {} '{}' bar {:.2} for {:.2} bars: {}", c.id, c.name, c.start / BAR + 1.0, c.len / BAR, clip(c));
        }
        for (k, c) in l.slots.iter().enumerate().filter_map(|(k, c)| Some((k, c.as_ref()?))) {
            let _ = writeln!(o, "  loop slot {} '{}': {}", k + 1, c.name, clip(c));
        }
    }
    o
}

pub fn get_session(a: &Args) -> anyhow::Result<Out> {
    let Some(q) = a.text("session") else {
        let l = mix::list();
        return Ok(Out::text(if l.is_empty() {
            "There are no sessions yet. Make one with edit_session and a new name.".into()
        } else {
            l.iter().map(|s| format!("{} | {} | {} bpm | {} tracks | {:.0} bars", s.id, s.name, s.bpm, s.lanes.len(), s.length() / BAR)).collect::<Vec<_>>().join("\n")
        }));
    };
    let s = session(&q)?;
    Ok(Out::text(format!("Session '{}' (id {})\n{}", s.name, s.id, about(&s))))
}

// ---------- samples ----------

pub fn samples(st: &State, a: &Args) -> anyhow::Result<Out> {
    let action = a.need("action")?;
    let show = |b: &Board| {
        let mut pads: Vec<&SamplePad> = b.pads.iter().collect();
        pads.sort_by_key(|p| p.pad.grid_pos().map(|(c, r)| (r, c)));
        format!(
            "Board '{}' (id {}), {} pads\n{}",
            b.name,
            b.id,
            b.pads.len(),
            pads.iter()
                .map(|p| {
                    let own = if p.beat.is_some() { " | own beat, made by the user" } else { "" };
                    let often = if p.times.len() > 1 { format!(" | heard {} times", p.times.len()) } else { String::new() };
                    format!("{} | {} | {:.2}-{:.2} s | {:?}{often}{own}", pad_text(p.pad), p.name, p.start, p.end, p.mode)
                })
                .collect::<Vec<_>>()
                .join("\n")
        )
    };
    if action == "list" {
        let l = samples::list();
        return Ok(Out::text(if l.is_empty() {
            "There are no sample boards yet. Make one with from_song.".into()
        } else {
            l.iter().map(|b| format!("{} | {} | {} pads", b.id, b.name, b.pads.len())).collect::<Vec<_>>().join("\n")
        }));
    }
    if action == "from_song" {
        let t = covers::song(a)?;
        let k = t.key();
        let info = parts::info(&k).filter(|_| parts::exists(&k)).with_context(|| format!("'{}' is not split yet. Use split_song first", t.display()))?;
        let an = covers::analysis(&t)?;
        let wish = Wish {
            cats: sounds_of(&a.texts("sounds"))?,
            cut: a.text("cut").map(|c| choose("cut", &c, &[("Sounds", Cut::Sounds), ("Order", Cut::Order)])).transpose()?.unwrap_or_default(),
            area: a.text("area").map(|c| choose("area", &c, &Area::ALL.map(|x| (area_name(x), x)))).transpose()?.unwrap_or_default(),
            range: piece_of(a, &an)?.map(|p| p.1),
            one: false,
        };
        let pads = lay::lay(&lay::Song { key: &k, path: &t.path, info: &info, analysis: &an }, &wish);
        ensure!(!pads.is_empty(), "none of these sounds are in this piece. Look with rhythm where they are");
        // Op een bestaand bord blijft staan wat buiten het vlak ligt.
        let mut b = match a.text("board") {
            Some(q) => board(&q)?,
            None => Board::fresh(a.text("name").unwrap_or_else(|| t.title.clone())),
        };
        b.song = Some((k.clone(), t.path.clone(), t.title.clone()));
        b.lay(wish.area, pads);
        store_board(st, "board from song", &mut b)?;
        return Ok(Out::text(format!("Made. On the whole Launchpad every kind has its own row; on a half, kinds can share a row. Tell the user the places from this list.\n{}", show(&b))));
    }
    let q = a.need("board")?;
    let new = action == "set_pad" && !samples::list().iter().any(|b| b.id == q || b.name.to_lowercase().contains(&q.to_lowercase()));
    let mut b = if new { Board::fresh(q) } else { board(&q)? };
    match action.as_str() {
        "get" => return Ok(Out::text(show(&b))),
        "delete" => {
            let _g = st.write(&format!("delete board: {}", b.name), &[samples::dir().join(format!("{}.json", b.id))])?;
            samples::trash(&b.id);
            return Ok(Out::text(format!("Board '{}' is deleted. Use undo to get it back.", b.name)));
        }
        "rename" => b.name = a.need("name")?,
        "remove_pad" => {
            let p = parse_grid_pad(&a.need("pad")?)?;
            let i = b.at(p).with_context(|| format!("there is nothing on {}", pad_text(p)))?;
            b.pads.remove(i);
        }
        _ => {
            let pad = match a.text("pad") {
                Some(p) => parse_grid_pad(&p)?,
                None => b.free().context("the board is full")?,
            };
            let old = b.at(pad).map(|i| b.pads[i].clone());
            let part = a.text("part").map(|p| choose("part", &p, &PARTS)).transpose()?;
            let source = match (a.get("song"), &old) {
                (Some(_), _) => {
                    let t = covers::song(a)?;
                    ensure!(part.is_none() || parts::exists(&t.key()), "'{}' is not split yet. Use split_song first, or leave out part", t.display());
                    Source::song(&t.key(), &t.path, part.as_slice())
                }
                (None, Some(o)) => o.source.clone(),
                _ => bail!("song is missing"),
            };
            let (start, end) = (
                a.number("start").or(old.as_ref().map(|o| o.start)).context("start is missing (seconds)")?.max(0.0),
                a.number("end").or(old.as_ref().map(|o| o.end)).context("end is missing (seconds)")?,
            );
            ensure!(end > start && end - start <= samples::MAX_SECS, "a pad plays more than 0 and at most {} seconds", samples::MAX_SECS);
            let color = match a.text("color") {
                Some(c) => parse_color(&c)?,
                None => old.as_ref().map_or_else(|| samples::part_color(part.unwrap_or(Part::Rest)), |o| o.color),
            };
            let mode = match a.text("mode") {
                Some(m) => choose("mode", &m, &[("Once", PadMode::Once), ("Hold", PadMode::Hold), ("Loop", PadMode::Loop)])?,
                None => old.as_ref().map_or(PadMode::Once, |o| o.mode),
            };
            let old_pitch = old.as_ref().map_or(0.0, |o| o.pitch);
            // Alleen de naam, kleur of zo veranderen laat een zelfgemaakte beat heel.
            let keep = old.as_ref().filter(|o| o.source == source && o.start == start && o.end == end);
            let (set, beat, cat, times) = keep.map_or((0, None, None, Vec::new()), |o| (o.set, o.beat.clone(), o.cat, o.times.clone()));
            b.put(SamplePad {
                pad,
                name: a.text("name").or(old.as_ref().map(|o| o.name.clone())).unwrap_or_else(|| pad_text(pad)),
                color,
                source,
                start,
                end,
                gain: old.as_ref().map_or(1.0, |o| o.gain),
                pitch: a.number("pitch").map_or(old_pitch, |p| p.clamp(-24.0, 24.0) as f32),
                mode,
                choke: old.as_ref().map_or(0, |o| o.choke),
                reverse: a.flag("reverse", old.as_ref().is_some_and(|o| o.reverse)),
                cat,
                times,
                set,
                beat,
            });
        }
    }
    store_board(st, &format!("{action} board"), &mut b)?;
    Ok(Out::text(show(&b)))
}

// ---------- ritme ----------

fn area_name(a: Area) -> &'static str {
    match a {
        Area::Whole => "Whole",
        Area::Left => "Left",
        Area::Right => "Right",
        Area::Bottom => "Bottom",
        Area::Top => "Top",
    }
}

/// Namen van klanken; "Drums" is alles wat bij de drums hoort. Niets genoemd = alles.
fn sounds_of(names: &[String]) -> anyhow::Result<Cats> {
    let one = |c: Cat| c.bit();
    let all: [(&str, Cats); 9] = [
        ("Drums", lay::DRUMS),
        ("Kick", one(Cat::Kick)),
        ("Snare", one(Cat::Snare)),
        ("HiHat", one(Cat::HiHat)),
        ("Perc", one(Cat::Perc)),
        ("Beat", one(Cat::Beat)),
        ("Bass", one(Cat::Bass)),
        ("Melody", one(Cat::Melody)),
        ("Vocals", one(Cat::Vocals)),
    ];
    let c = names.iter().map(|n| choose("sound", n, &all)).try_fold(0, |x, c| Ok::<_, anyhow::Error>(x | c?))?;
    Ok(if c == 0 { EVERYTHING } else { c })
}

/// Het genoemde stuk van een liedje: een deel (section), maten of seconden. Geeft ook hoe het heet.
fn piece_of(a: &Args, an: &Analysis) -> anyhow::Result<Option<(String, (f64, f64))>> {
    let range = |name: String, x: f64, y: f64| {
        let (x, y) = (x.max(0.0), y.min(an.duration));
        ensure!(y - x > 0.05, "this piece is empty or outside the song ({:.1} s long)", an.duration);
        Ok(Some((name, (x, y))))
    };
    if let Some(q) = a.text("section") {
        let low = q.trim().to_lowercase();
        let i = an.sections.iter().position(|s| s.name.to_lowercase() == low).or_else(|| an.sections.iter().position(|s| s.name.to_lowercase().contains(&low)));
        let s = i.map(|i| &an.sections[i]).with_context(|| format!("there is no section '{q}'. Sections: {}", an.sections.iter().map(|s| s.name.as_str()).collect::<Vec<_>>().join(", ")))?;
        return range(s.name.clone(), an.bars.get(s.start_bar).copied().unwrap_or(0.0), an.bar_end(s.end_bar.saturating_sub(1)));
    }
    if let Some(from) = a.number("from_bar") {
        let g = Grid::of(an).context("the tempo of this song is unknown; use start and end in seconds")?;
        let (from, n) = (from.floor().max(1.0), a.number("bars").unwrap_or(4.0).floor().max(1.0));
        return range(format!("bars {from:.0}-{:.0}", from + n - 1.0), g.time((from - 1.0) * 4.0), g.time((from - 1.0 + n) * 4.0));
    }
    match (a.number("start"), a.number("end")) {
        (Some(x), Some(y)) => range(format!("{x:.1}-{y:.1} s"), x, y),
        (None, None) => Ok(None),
        _ => bail!("give start and end together"),
    }
}

/// Letters achter elkaar, korter geschreven: "A x4, B x2".
fn runs(of: &[Option<usize>]) -> String {
    let name = |x: Option<usize>| x.map_or("no drums".to_string(), rhythm::letter);
    of.chunk_by(|x, y| x == y).map(|c| if c.len() > 1 { format!("{} x{}", name(c[0]), c.len()) } else { name(c[0]) }).collect::<Vec<_>>().join(", ")
}

/// De beat van een liedje in tekst, zodat een model hem kan "zien".
pub fn beat(a: &Args) -> anyhow::Result<Out> {
    let t = covers::song(a)?;
    let an = covers::analysis(&t)?;
    let g = Grid::of(&an).context("the tempo of this song could not be found")?;
    let hits = covers::hits(&t)?;
    let piece = piece_of(a, &an)?;
    Ok(Out::text(describe_beat(&t.display(), &an, &g, &hits, piece, parts::exists(&t.key()))))
}

fn describe_beat(title: &str, an: &Analysis, g: &Grid, hits: &[analysis::stems::DrumHit], piece: Option<(String, (f64, f64))>, split: bool) -> String {
    let bar = |t: f64| (g.beat(t) / 4.0).round().max(0.0) as i64;
    let last = (g.beat(an.duration) / 4.0).ceil().max(1.0) as i64;
    let all = rhythm::patterns(&rhythm::bars(hits, g, 0, last));
    let mut o = format!("THE BEAT OF {title}\n{:.0} bpm, 4 beats per bar. Bar 1 starts at {:.2} s and one bar lasts {:.2} s.\n", g.bpm, g.time(0.0), 240.0 / g.bpm);
    if !split {
        o += "This song is not split yet, so the drums below are a rough guess. split_song makes them reliable, and is needed to put them on pads.\n";
    }
    if let Some(s) = rhythm::swing(hits, g) {
        let word = if s > 0.6 {
            "strong swing: the off-beats come late"
        } else if s > 0.545 {
            "a light swing"
        } else {
            "straight, no swing"
        };
        let _ = writeln!(o, "Feel between the beats: {word} ({:.0}%).", s * 100.0);
    }
    o += "\nSONG SHAPE (same letter = the same beat)\n";
    for s in &an.sections {
        let (x, y) = (an.bars.get(s.start_bar).copied().unwrap_or(0.0), an.bar_end(s.end_bar.saturating_sub(1)));
        let (i, j) = (bar(x).min(last), bar(y).min(last));
        let _ = writeln!(o, "- {}: bars {}-{}, {x:.1}-{y:.1} s, energy {:.0}%, beat {}", s.name, i + 1, j.max(i + 1), s.energy * 100.0, runs(&all.of[i as usize..j.max(i) as usize]));
    }
    let (from, to, name) = match &piece {
        Some((n, (x, y))) => (bar(*x).min(last - 1), bar(*y).clamp(bar(*x).min(last - 1) + 1, last), n.clone()),
        None => (0, last, "the whole song".to_string()),
    };
    let of = &all.of[from as usize..to as usize];
    let mut used: Vec<(usize, usize)> = (0..all.beats.len()).map(|i| (i, of.iter().filter(|x| **x == Some(i)).count())).filter(|x| x.1 > 0).collect();
    used.sort_by_key(|x| std::cmp::Reverse(x.1));
    let _ = writeln!(o, "\nBEATS IN {} (one bar, 16 steps, a space after every beat; X = hard, x = hit, . = nothing)", name.to_uppercase());
    if used.is_empty() {
        o += "There are no drums here.\n";
    }
    let more = used.len().saturating_sub(6);
    for (i, n) in used.into_iter().take(6) {
        let b = &all.beats[i];
        let at = from + of.iter().position(|x| *x == Some(i)).unwrap_or(0) as i64;
        let _ = writeln!(o, "Beat {} - {n} bar(s), first in bar {}", rhythm::letter(i), at + 1);
        for k in DrumKind::ALL.into_iter().filter(|k| b.count(*k) > 0) {
            let _ = writeln!(o, "  {:<6}{}", covers::kind_name(k), b.text(k));
        }
        let feel = rhythm::feel(b);
        if !feel.is_empty() {
            let _ = writeln!(o, "  = {}", feel.into_iter().map(rhythm::Feel::english).collect::<Vec<_>>().join("; "));
        }
    }
    if more > 0 {
        let _ = writeln!(o, "And {more} more that are rarely used; ask for a section to see them.");
    }
    o + "\nNEXT: tell the user in plain words what the beat does, then ask what they want before you build (guide topic rhythm has the questions)."
}

// ---------- projecten ----------

pub fn projects(st: &State, a: &Args) -> anyhow::Result<Out> {
    match a.need("action")?.as_str() {
        "list" => {
            let q = a.text("query").unwrap_or_default().to_lowercase();
            let l: Vec<String> = store::list()
                .iter()
                .filter(|p| q.split_whitespace().all(|w| format!("{} {}", p.meta.title, p.meta.author).to_lowercase().contains(w)))
                .map(|p| format!("{} | {} | {} | {} page(s), {} pads, {} lights | {:?}", p.id, p.meta.title, p.meta.author, p.pages, p.pads, p.lights, p.status))
                .collect();
            Ok(Out::text(if l.is_empty() { "No projects found.".into() } else { format!("id | title | author | contents | status\n{}", l.join("\n")) }))
        }
        "get" => {
            let s = project(&a.need("project")?)?;
            let p = store::load(&s.id)?;
            let mut o = format!("{} by {} ({})\nid {}, {} bpm, status {:?}\n", p.meta.title, p.meta.author, p.meta.source, p.id, p.bpm, s.status);
            for (i, page) in p.pages.iter().enumerate() {
                let on: Vec<String> = p.bindings.iter().filter(|b| b.page == i).filter_map(|b| crate::project::layout::note_to_pad(b.note)).map(pad_text).collect();
                let _ = writeln!(o, "Page {} '{}': {} pads: {}", i + 1, page.name, on.len(), on.join(" "));
            }
            let _ = writeln!(o, "{} sounds, {} light clips, {} timelines (tutorial: {}, autoplay: {}).", p.samples.len(), p.lights.len(), p.timelines.len(), s.has_tutorial, s.has_autoplay);
            let _ = write!(o, "Its lights: find_lights with source 'projects'. Every detail: read_data what=project id={}. To play it: window_open, then Projecten.", p.id);
            Ok(Out::text(o))
        }
        _ => {
            let f = super::friendly::local_file(&a.need("file")?)?;
            let _g = st.write("import project", &[])?;
            let (tx, rx) = crossbeam_channel::unbounded();
            // De voortgang hoeft niemand te zien, maar moet wel opgehaald worden.
            std::thread::spawn(move || rx.iter().for_each(drop));
            let r = importer::run(&f, &store::root(), &Default::default(), &std::sync::atomic::AtomicBool::new(false), &tx)?;
            st.forget_lights();
            Ok(Out::text(format!(
                "{} '{}' (id {}), status {:?}.{}",
                if r.already { "Already imported:" } else { "Imported" },
                r.title,
                r.id,
                r.status,
                if r.kept_previous.is_empty() { String::new() } else { format!(" The earlier version was kept, because files are missing: {}", r.kept_previous.join(", ")) }
            )))
        }
    }
}

// ---------- AI en onderdelen ----------

pub fn split(st: &State, a: &Args) -> anyhow::Result<Out> {
    let t = covers::song(a)?;
    let k = t.key();
    if parts::exists(&k) && !parts::dated(&k) {
        return Ok(Out::text(format!("'{}' is already split into Drums, Bass, Vocals and Rest, and the drums into kick, snare, hi-hats and toms.", t.display())));
    }
    ensure!(Extra::Split.ready(), "the splitting AI is not installed yet ({} download). Ask the user, then use install_component", fmt_size(Extra::Split.size()));
    st.jobs.run(format!("split {}", t.display()), move |j| {
        let p = Arc::new(split::Progress::default());
        // Doorgeven hoever het is en of het moet stoppen.
        let done = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let r = std::thread::scope(|s| {
            let (p2, d2) = (p.clone(), done.clone());
            s.spawn(move || {
                while !d2.load(Ordering::Relaxed) {
                    if !j.tell(p2.permille.load(Ordering::Relaxed) as f32 / 1000.0) {
                        p2.cancel.store(true, Ordering::Relaxed);
                    }
                    std::thread::sleep(Duration::from_millis(200));
                }
            });
            let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| split::split_file(&t.path, &p)));
            done.store(true, Ordering::Relaxed);
            r.unwrap_or_else(|_| bail!("unexpected problem while splitting"))
        })?;
        let i = parts::save(&k, &t.title, &r)?;
        Ok(Out::text(format!(
            "'{}' is split into Drums, Bass, Vocals and Rest, and the drums into kick, snare, hi-hats and toms. Key: {}. {} drum hits found.",
            t.display(),
            i.key.map_or("unknown".into(), |k| k.name()),
            i.hits.len()
        )))
    })
}

pub fn install(st: &State, a: &Args) -> anyhow::Result<Out> {
    let line = |x: Extra| format!("{x:?}: {} {} – {}, from {}", x.what(), if x.ready() { "Installed" } else { "Not installed" }, fmt_size(x.size()), x.origin());
    let Some(c) = a.text("component") else { return Ok(Out::text(Extra::ALL.map(line).join("\n"))) };
    let x = choose("component", &c, &[("Split", Extra::Split), ("Instruments", Extra::Instruments)])?;
    if x.ready() {
        return Ok(Out::text(format!("{c} is already installed.")));
    }
    ensure!(a.flag("user_agreed", false), "this downloads {} from the internet ({}). Ask the user first, then use user_agreed: true", fmt_size(x.size()), x.origin());
    st.jobs.run(format!("download {c}"), move |j| {
        let d = download::Job::start(x, || {});
        loop {
            if let Some(r) = d.poll() {
                r?;
                return Ok(Out::text(format!("{x:?} is installed.")));
            }
            if !j.tell(d.fraction()) {
                d.cancel();
            }
            std::thread::sleep(Duration::from_millis(150));
        }
    })
}

// ---------- bestanden ----------

/// De tijdlijn van een sessie uitrekenen tot geluid.
fn bounce(s: &Session, tell: &mut dyn FnMut(f32) -> bool) -> anyhow::Result<Vec<f32>> {
    ensure!(s.length() > 0.0, "the timeline of '{}' is empty; put clips on it with bar", s.name);
    let setup = Setup { rate: RATE, bank: bank() };
    let mut r = Renderer::new(Default::default(), || {});
    let mut errors = Vec::new();
    loop {
        errors.extend(r.poll());
        if r.complete(s, &setup) {
            break;
        }
        ensure!(tell(0.1), "stopped");
        std::thread::sleep(Duration::from_millis(20));
    }
    ensure!(errors.is_empty(), "{}", errors.join("; "));
    if let Some(l) = s.lanes.iter().find(|l| l.sound.needs_font() && setup.bank.is_none() && l.clips.iter().any(|c| c.notes().is_some())) {
        bail!("track '{}' needs install_component Instruments", l.name);
    }
    let score = r.compile(s, &setup, &Options { arrangement: true, ..Default::default() });
    let frames = (s.length() * 60.0 / s.bpm * f64::from(RATE)) as u64;
    crate::mix::render::bounce(&score, RATE, frames, |f| tell(0.1 + 0.8 * f)).context("stopped")
}

/// Hoe hard en hoe vol het klinkt, per vier maten: horen kan een taalmodel het niet.
fn loudness(x: &[f32], bpm: f64) -> String {
    let db = |v: f32| 20.0 * v.max(1e-5).log10();
    let rms = |v: &[f32]| (v.iter().map(|s| s * s).sum::<f32>() / v.len().max(1) as f32).sqrt();
    let step = ((BAR * 4.0 * 60.0 / bpm * f64::from(RATE)) as usize * 2).max(2);
    let peak = x.iter().fold(0.0f32, |m, s| m.max(s.abs()));
    format!(
        "{:.1} s, peak {:.1} dB, average {:.1} dB. Loudness per 4 bars: {}",
        x.len() as f64 / 2.0 / f64::from(RATE),
        db(peak),
        db(rms(x)),
        x.chunks(step).take(64).map(|c| format!("{:.0}", db(rms(c)))).collect::<Vec<_>>().join(" ")
    )
}

pub fn export(st: &State, a: &Args) -> anyhow::Result<Out> {
    match a.need("what")?.as_str() {
        "session_audio" => {
            let s = session(&a.need("session")?)?;
            st.jobs.run(format!("make sound of session {}", s.name), move |j| {
                let x = bounce(&s, &mut |f| j.tell(f))?;
                let to = super::free_export(&format!("{}.wav", s.name));
                crate::audio::engine::write_wav(&to, RATE, &x)?;
                Ok(Out::text(format!("Saved as {}\n{}", to.display(), loudness(&x, s.bpm))))
            })
        }
        "cover_file" => {
            let (t, v, i) = covers::pick(a)?;
            let name = crate::ui::safe_file_name(&format!("{} - {}", t.display(), display_name(&v.list[i].name)));
            let to = super::free_export(&format!("{name}.zip"));
            CoverFile { app: "PadPlay".into(), title: t.title.clone(), artist: t.artist.clone(), duration: t.duration, map: v.list[i].map.clone() }.save_with_audio(&to, &name, &t.path)?;
            Ok(Out::text(format!("Saved as {}. The user can drag it onto PadPlay.", to.display())))
        }
        _ => {
            let (t, _, i) = covers::pick(a)?;
            let (from, to) = (a.number("from"), a.number("to"));
            let format = match a.text("format") {
                Some(f) => choose("format", &f, &[("Portrait", Format::Portrait), ("Square", Format::Square), ("Wide", Format::Wide)])?,
                None => Format::Portrait,
            };
            let title = a.flag("title", true).then(|| (t.title.clone(), t.artist.clone()));
            let fresh = format!("video of {} cover {} {from:?} {to:?} {format:?}", t.display(), i + 1);
            st.jobs.run(fresh, move |j| {
                let cfg = Config::load();
                j.tell(0.02);
                let song = crate::game::loader::load_cover(&t, RATE, cfg.difficulty, cfg.layout_style, i)?;
                let (a0, b0) = song.map.played_span(song.analysis.duration);
                let (from, to) = (from.unwrap_or(a0).max(0.0), to.unwrap_or(b0).min(song.analysis.duration));
                ensure!(to - from >= 1.0, "the video would be shorter than a second");
                let path = super::free_export(&format!("{}.mp4", t.display()));
                let v = video::Job::start(video::Wish { what: video::What::Cover(Box::new(song), from, to), format, title, fonts: crate::ui::theme::fonts(), path: path.clone() }, || {});
                loop {
                    if let Some(r) = v.poll() {
                        r?;
                        return Ok(Out::text(format!("Saved as {} ({:.0} s, {format:?})", path.display(), to - from)));
                    }
                    if !j.tell(0.05 + 0.95 * v.progress()) {
                        v.cancel();
                    }
                    std::thread::sleep(Duration::from_millis(100));
                }
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::drums::DrumSound;
    use serde_json::json;

    #[test]
    fn notes_keys_and_beats_are_read_the_way_musicians_write_them() {
        assert_eq!([note("C4").unwrap(), note("f#2").unwrap(), note("Bb3").unwrap(), note("60").unwrap()], [60, 42, 58, 60]);
        assert!(note("H2").is_err() && note("C99").is_err() && note("").is_err());
        assert_eq!(key("A minor").unwrap(), SongKey { tonic: 9, minor: true });
        assert_eq!(key("F#").unwrap(), SongKey { tonic: 6, minor: false });
        let (p, n) = steps(&json!({"kick": "x...x...x...X...", "hat": "x."})).unwrap();
        assert_eq!((p, n.len(), n.last().unwrap().vel), (4.0, 5, 127));
        assert_eq!(steps(&json!({"kick": "x...x...x...x...x"})).unwrap().0, 8.0);
        assert!(steps(&json!({"gong": "x"})).unwrap_err().to_string().contains("cowbell"));
        // Elke naam hoort bij een klank, en elke klank heeft een naam.
        let known: std::collections::HashSet<_> = DRUMS.iter().map(|d| format!("{:?}", drum_at(d.1).unwrap().0)).collect();
        assert_eq!(known.len(), DrumSound::ALL.len());
    }

    #[test]
    fn a_beat_with_a_bass_line_makes_sound() {
        let mut s = Session::fresh("test");
        for a in [
            json!({"do":"tempo","bpm":120}),
            json!({"do":"beat","track":"Drums","bar":1,"bars":2,"steps":{"kick":"x...x...x...x..."}}),
            json!({"do":"notes","track":"Bas","bar":1,"bars":2,"notes":[{"note":"C2","at":0,"length":1},{"note":"C2 G2","at":2}]}),
            json!({"do":"beat","track":"Drums","slot":1,"steps":{"snare":"....x..."}}),
            json!({"do":"track","track":"Bas","volume":0.5,"reverb":3}),
        ] {
            apply(&mut s, &Args(a)).unwrap();
        }
        assert_eq!((s.length(), s.lanes[1].gain, s.lanes[1].fx.reverb), (8.0, 0.5, 1.0));
        assert!(s.lanes[0].slot(0).is_some());
        let x = bounce(&s, &mut |_| true).unwrap();
        assert!(x.iter().any(|v| v.abs() > 0.05));
        assert!(loudness(&x, 120.0).contains("peak"));
        assert!(apply(&mut s, &Args(json!({"do":"beat","track":"Piano","steps":{"kick":"x"}}))).is_err());
    }
}

#[cfg(test)]
mod beat_tests {
    use super::*;
    use crate::analysis::Section;
    use crate::samples::rhythm::tests::house;
    use serde_json::json;

    fn song() -> Analysis {
        let part = |name: &str, start_bar, end_bar| Section { start_bar, end_bar, label: 0, energy: 0.5, name: name.into() };
        Analysis {
            beats: (0..64).map(|i| f64::from(i) * 0.5).collect(),
            bars: (0..16).map(|i| f64::from(i) * 2.0).collect(),
            sections: vec![part("Intro", 0, 4), part("Refrein", 4, 16)],
            bpm: 120.0,
            duration: 32.0,
            ..Default::default()
        }
    }

    #[test]
    fn a_model_can_read_the_beat_as_text() {
        let an = song();
        let g = Grid::of(&an).unwrap();
        let hits = house(8.0, 8);
        let text = |piece| describe_beat("Test", &an, &g, &hits, piece, true);
        let all = text(None);
        assert!(all.contains("- Intro: bars 1-4") && all.contains("no drums x4") && all.contains("beat A x8, no drums x4"), "{all}");
        assert!(all.contains("Kick  X... X... X... X...") && all.contains("four on the floor") && all.contains("straight"), "{all}");
        let intro = text(piece_of(&Args(json!({"section": "intro"})), &an).unwrap());
        assert!(intro.contains("BEATS IN INTRO") && intro.contains("There are no drums here"), "{intro}");
    }

    #[test]
    fn a_piece_is_a_section_bars_or_seconds() {
        let an = song();
        let of = |v: Value| piece_of(&Args(v), &an);
        assert_eq!(of(json!({"section": "refr"})).unwrap().unwrap().1, (8.0, 32.0));
        let (_, (a, b)) = of(json!({"from_bar": 5, "bars": 2})).unwrap().unwrap();
        assert!((a - 8.0).abs() < 1e-6 && (b - 12.0).abs() < 1e-6);
        assert_eq!(of(json!({"start": 1, "end": 99})).unwrap().unwrap().1, (1.0, 32.0));
        assert!(of(json!({})).unwrap().is_none());
        assert!(of(json!({"section": "Solo"})).unwrap_err().to_string().contains("Intro, Refrein"));
        assert!(of(json!({"from_bar": 500})).is_err() && of(json!({"start": 1})).is_err());
        assert_eq!(sounds_of(&[]).unwrap(), EVERYTHING);
        assert_eq!(sounds_of(&["drums".into(), "Bass".into()]).unwrap(), lay::DRUMS | Cat::Bass.bit());
        assert!(sounds_of(&["fluit".into()]).is_err());
    }
}
