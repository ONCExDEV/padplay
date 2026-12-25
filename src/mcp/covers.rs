//! Liedjes en covers: zoeken, bekijken, maken en veranderen.

use super::friendly::{hex, pad_text, parse_color, parse_grid_pad, parse_pad};
use super::lights;
use super::tools::{Args, Out, State, choose};
use crate::analysis::stems::{self, DrumHit, DrumKind};
use crate::analysis::{self, Analysis};
use crate::audio::SongBuffer;
use crate::config::Config;
use crate::device::{Pad, Rgb};
use crate::game::loader::LoadedSong;
use crate::lights::autoshow::{self, Mood, Plan};
use crate::lights::edge;
use crate::samples::lay::Heard;
use crate::song::kit::{self, Kit, Zone};
use crate::song::library::{Library, Track};
use crate::song::map::{self, Difficulty, LayoutStyle, MAX_PAGES, MIN_PART, PressLight, SongMap};
use crate::song::parts;
use crate::song::versions::{Versions, display_name};
use anyhow::{Context, bail, ensure};
use std::fmt::Write;

/// Kleurstellingen van de lichtshow, zoals in `autoshow::SCHEMES`.
pub const SCHEMES: &[&str] = &["Kleuren van de cover", "Neon", "Vuur", "Oceaan", "Zonsondergang", "Noorderlicht", "Regenboog"];

pub fn song(a: &Args) -> anyhow::Result<Track> {
    let q = a.need("song")?;
    let mut lib = Library::load();
    let low = q.to_lowercase();
    let exact: Vec<usize> = lib.tracks.iter().enumerate().filter(|(_, t)| t.key() == low || t.title.to_lowercase() == low || t.display().to_lowercase() == low).map(|x| x.0).collect();
    let hits = if exact.is_empty() { lib.search(&q.replace(['–', '-'], " ")) } else { exact };
    match hits[..] {
        [i] => Ok(lib.tracks.swap_remove(i)),
        [] => bail!("no song matches '{q}'. Search with find_songs"),
        _ => bail!("{} songs match '{q}': {}. Use the id", hits.len(), hits.iter().take(8).map(|&i| format!("{} = {}", lib.tracks[i].key(), lib.tracks[i].display())).collect::<Vec<_>>().join("; ")),
    }
}

/// Tempo, maten en delen; de eerste keer wordt het liedje daarvoor beluisterd.
pub fn analysis(t: &Track) -> anyhow::Result<Analysis> {
    match analysis::load_cached(&t.key()) {
        Some(a) => Ok(a),
        None => Ok(analysis::analyze_file(&t.path).with_context(|| format!("{} cannot be read", t.path.display()))?.1),
    }
}

/// Liedje, al zijn covers en de gekozen cover.
pub fn pick(a: &Args) -> anyhow::Result<(Track, Versions, usize)> {
    let t = song(a)?;
    let v = Versions::load(&t.key());
    ensure!(!v.list.is_empty(), "'{}' has no covers yet. Make one with new_cover", t.display());
    let i = match a.text("cover") {
        None => v.active.unwrap_or(v.list.len() - 1),
        Some(c) => {
            let named = v.list.iter().position(|x| display_name(&x.name).eq_ignore_ascii_case(&c));
            let nr = c.parse::<usize>().ok().and_then(|n| n.checked_sub(1)).filter(|&n| n < v.list.len());
            named.or(nr).with_context(|| format!("cover '{c}' does not exist. There are: {}", names(&v)))?
        }
    };
    Ok((t, v, i))
}

fn names(v: &Versions) -> String {
    v.list.iter().enumerate().map(|(i, x)| format!("{} = {}", i + 1, display_name(&x.name))).collect::<Vec<_>>().join(", ")
}

pub fn store(st: &State, label: &str, t: &Track, v: &Versions) -> anyhow::Result<()> {
    let p = Versions::path(&t.key());
    let _g = st.write(&format!("{label}: {}", t.title), std::slice::from_ref(&p))?;
    crate::util::save_json(&p, v)
}

fn clock(t: f64) -> String {
    format!("{}:{:04.1}", (t / 60.0) as u32, t % 60.0)
}

pub fn find_songs(a: &Args) -> anyhow::Result<Out> {
    let lib = Library::load();
    let only = a.flag("only_with_covers", false);
    let rows: Vec<String> = lib
        .search(&a.text("query").unwrap_or_default())
        .into_iter()
        .filter_map(|i| {
            let t = &lib.tracks[i];
            let key = t.key();
            let n = if Versions::path(&key).is_file() { Versions::load(&key).list.len() } else { 0 };
            (!only || n > 0).then(|| {
                format!(
                    "{key} | {} | {} | {}{n} cover(s){}",
                    t.display(),
                    clock(t.duration),
                    t.bpm.map_or(String::new(), |b| format!("{b:.0} bpm | ")),
                    if parts::exists(&key) { " | split" } else { "" }
                )
            })
        })
        .collect();
    let (from, n) = (a.count("offset", 0), a.count("limit", 25).clamp(1, 100));
    if rows.is_empty() {
        return Ok(Out::text(format!("No songs found. The library has {} songs.", lib.tracks.len())));
    }
    let shown: Vec<&String> = rows.iter().skip(from).take(n).collect();
    let more = if from + shown.len() < rows.len() { format!("\n… {} more, use offset {}", rows.len() - from - shown.len(), from + shown.len()) } else { String::new() };
    Ok(Out::text(format!("{} songs. id | title | length | …\n{}{more}", rows.len(), shown.iter().map(|s| s.as_str()).collect::<Vec<_>>().join("\n"))))
}

pub fn get_song(a: &Args) -> anyhow::Result<Out> {
    let t = song(a)?;
    let an = analysis(&t)?;
    let key = t.key();
    let mut o =
        format!("{}\nid: {key}\nfile: {}\nlength {} ({:.1} s), {:.1} bpm, {} bars, {} beats\n", t.display(), t.path.display(), clock(an.duration), an.duration, an.bpm, an.bars.len(), an.beats.len());
    match parts::info(&key) {
        Some(i) => {
            let _ = writeln!(o, "Split into Drums, Bass, Vocals and Rest. Key: {}. {} drum hits found.", i.key.map_or("unknown".into(), |k| k.name()), i.hits.len());
        }
        None => o += "Not split into parts yet (see split_song).\n",
    }
    o += "Sections (start - end, energy):\n";
    for s in &an.sections {
        let from = an.bars.get(s.start_bar).copied().unwrap_or(0.0);
        let _ = writeln!(
            o,
            "- {}: {} - {} ({from:.2} s to {:.2} s), bars {}-{}, energy {:.0}%",
            s.name,
            clock(from),
            clock(an.bar_end(s.end_bar.saturating_sub(1))),
            an.bar_end(s.end_bar.saturating_sub(1)),
            s.start_bar + 1,
            s.end_bar,
            s.energy * 100.0
        );
    }
    let v = Versions::load(&key);
    if v.list.is_empty() {
        o += "No covers yet. Make one with new_cover.";
    }
    for (i, x) in v.list.iter().enumerate() {
        let m = &x.map;
        let _ = writeln!(
            o,
            "Cover {}: '{}'{} – {:?}, {} page(s), {} pads, {} presses, {} pads with light{}",
            i + 1,
            display_name(&x.name),
            if v.active == Some(i) { " (active)" } else { "" },
            m.difficulty,
            m.pages,
            m.groups.iter().filter(|g| g.placed()).count(),
            m.slices.len(),
            m.groups.iter().filter(|g| g.placed() && !g.lights.is_empty()).count(),
            if m.kit.is_some() { ", with drums" } else { "" }
        );
    }
    if !v.trash.is_empty() {
        let _ = writeln!(o, "In the trash can: {}", v.trash.iter().map(|x| display_name(&x.name)).collect::<Vec<_>>().join(", "));
    }
    Ok(Out::text(o))
}

pub fn get_cover(st: &State, a: &Args) -> anyhow::Result<Out> {
    let _ = st;
    let (t, v, i) = pick(a)?;
    let m = &v.list[i].map;
    let page = a.count("page", 1).clamp(1, MAX_PAGES as usize) as u8 - 1;
    let mut o = format!("Cover {} '{}' of {}: {:?}, layout {:?}, {} page(s). Showing page {}.\n", i + 1, display_name(&v.list[i].name), t.display(), m.difficulty, m.style, m.pages, page + 1);
    if let Some((x, y)) = m.part {
        let _ = writeln!(o, "Plays only {x:.2} s to {y:.2} s.");
    }
    if !m.edge.is_empty() {
        let _ = writeln!(
            o,
            "Edge buttons: {}{}",
            m.edge.looks.iter().map(|(p, l)| format!("{} {:?}", pad_text(*p), l.anim)).collect::<Vec<_>>().join(", "),
            if m.edge.spill { "; pad lights run on over the edge" } else { "" }
        );
    }
    if let Some(k) = &m.kit {
        let _ = writeln!(
            o,
            "Drums ({:?}): {}",
            k.zone,
            k.pads
                .iter()
                .enumerate()
                .map(|(i, p)| {
                    let set = k.sets.get(p.set).map_or(String::new(), |s| format!(", {} from {:.2} s to {:.2} s", s.name, s.from, s.to));
                    format!("{} {} ({} hits{set})", pad_text(p.pad), p.name, k.hits.iter().filter(|h| h.pad == i).count())
                })
                .collect::<Vec<_>>()
                .join(", ")
        );
    }
    let loose = m.unplaced_count();
    if loose > 0 {
        let _ = writeln!(o, "{loose} piece(s) are not on a pad yet.");
    }
    o += "pad | color | plays at (s) | light\n";
    let mut here: Vec<(usize, Pad)> = m.groups_on_page(page).map(|(g, x)| (g, x.pad)).collect();
    here.sort_by_key(|(_, p)| p.grid_pos().map(|(c, r)| (r, c)));
    for (g, pad) in here {
        let grp = &m.groups[g];
        let presses = m.presses_of(g);
        let times = presses.iter().take(5).map(|&i| format!("{:.2}", m.slices[i].start)).collect::<Vec<_>>().join(", ");
        let more = if presses.len() > 5 { format!(" … {}x", presses.len()) } else { String::new() };
        let own = presses.iter().filter(|&&i| m.has_press_light(i, g)).count();
        let _ = writeln!(
            o,
            "{} | {} | {times}{more} | {}{}",
            pad_text(pad),
            hex(grp.color),
            lights::describe(&grp.lights, grp.light_order),
            if own > 0 { format!(" ({own} presses have their own light)") } else { String::new() }
        );
    }
    if a.flag("timeline", false) || a.get("from").is_some() {
        let (from, to) = (a.number("from").unwrap_or(0.0), a.number("to").unwrap_or(f64::MAX));
        let all: Vec<usize> = (0..m.slices.len()).filter(|&i| m.slices[i].start >= from && m.slices[i].start < to).collect();
        o += "Presses in order (start-end: page pad):\n";
        for &i in all.iter().take(120) {
            let s = &m.slices[i];
            let pads = s.groups().filter_map(|g| m.groups.get(g)).filter(|g| g.placed()).map(|g| format!("p{} {}", g.page + 1, pad_text(g.pad))).collect::<Vec<_>>().join(" + ");
            let _ = writeln!(o, "{:.2}-{:.2}: {}", s.start, s.end, if pads.is_empty() { "not placed" } else { &pads });
        }
        if all.len() > 120 {
            let _ = writeln!(o, "… {} more; use from and to", all.len() - 120);
        }
    }
    Ok(Out::text(o))
}

fn plan(mood: &str, colors: Option<String>, a: &Args) -> anyhow::Result<Plan> {
    let mood = choose("mood", mood, &[("Calm", Mood::Calm), ("Lively", Mood::Lively), ("Party", Mood::Party)])?;
    let scheme = match colors {
        Some(c) => choose("colors", &c, &SCHEMES.iter().enumerate().map(|(i, s)| (*s, i)).collect::<Vec<_>>())?,
        None => 0,
    };
    Ok(Plan { mood, scheme, edge: a.flag("edge", true), seed: a.number("seed").map_or(1, |s| s.abs() as u64) })
}

pub fn new_cover(st: &State, a: &Args) -> anyhow::Result<Out> {
    let t = song(a)?;
    let an = analysis(&t)?;
    let cfg = Config::load();
    let level = match a.text("difficulty") {
        Some(d) => choose("difficulty", &d, &Difficulty::ALL.map(|d| (level_name(d), d)))?,
        None => cfg.difficulty,
    };
    let style = match a.text("layout") {
        Some(s) => choose("layout", &s, &[("Patterns", LayoutStyle::Patterns), ("Halves", LayoutStyle::Halves), ("Rows", LayoutStyle::Rows), ("Scatter", LayoutStyle::Scatter)])?,
        None => cfg.layout_style,
    };
    let mut m = if a.flag("empty", false) {
        SongMap::blank(&an, level)
    } else {
        let mut m = map::generate_with(&an, level, style, None);
        match a.text("mood").unwrap_or_else(|| "Lively".into()).as_str() {
            "None" => m.clear_all_lights(),
            mood => autoshow::make(&mut m, &an, plan(mood, a.text("colors"), a)?),
        }
        m
    };
    ensure!(!m.slices.is_empty(), "this song could not be cut into pieces");
    m.edited = true;
    let mut v = Versions::load(&t.key());
    let name = a.text("name").unwrap_or_else(|| v.next_name());
    ensure!(!v.list.iter().any(|x| display_name(&x.name).eq_ignore_ascii_case(&name)), "there already is a cover called '{name}'");
    let i = v.add(name.clone(), m);
    store(st, "new cover", &t, &v)?;
    let m = &v.list[i].map;
    Ok(Out::text(format!(
        "Made cover {} '{name}' of {}: {:?}, {} page(s), {} pads, {} presses. It is now the active cover. See it with get_cover or preview_cover.",
        i + 1,
        t.display(),
        m.difficulty,
        m.pages,
        m.groups.iter().filter(|g| g.placed()).count(),
        m.slices.len()
    )))
}

fn level_name(d: Difficulty) -> &'static str {
    match d {
        Difficulty::Easy => "Easy",
        Difficulty::Normal => "Normal",
        Difficulty::Hard => "Hard",
        Difficulty::Expert => "Expert",
    }
}

/// De groepen op de genoemde pads.
fn groups(m: &SongMap, a: &Args) -> anyhow::Result<Vec<usize>> {
    let page = a.number("page").map(|p| (p.clamp(1.0, 8.0) as u8) - 1);
    let mut given = a.texts("pads");
    given.extend(a.texts("pad"));
    ensure!(!given.is_empty(), "pads is missing: a list like [\"r1c1\",\"r2c3\"] or \"all\"");
    if given.iter().any(|p| p.eq_ignore_ascii_case("all")) {
        return Ok((0..m.groups.len()).filter(|&g| m.groups[g].placed() && page.is_none_or(|p| m.groups[g].page == p)).collect());
    }
    let page = page.unwrap_or(0);
    given.iter().map(|p| m.group_at(page, parse_grid_pad(p)?).with_context(|| format!("there is nothing on {p} of page {}. See get_cover", page + 1))).collect()
}

/// Eén actie; geeft wat er gebeurde.
fn apply(st: &State, m: &mut SongMap, an: &Analysis, a: &Args) -> anyhow::Result<String> {
    let what = a.need("do")?;
    Ok(match what.as_str() {
        "light" => {
            let (list, look) = (groups(m, a)?, lights::from_args(st, a)?);
            let press = a.number("press").map(|p| p as usize);
            for &g in &list {
                let mut layers = look.on(m.groups[g].color);
                if a.flag("add", false) {
                    layers.splice(0..0, m.groups[g].lights.iter().copied());
                }
                match press {
                    Some(n) => {
                        let i = *m.presses_of(g).get(n.wrapping_sub(1)).with_context(|| format!("{} is pressed {} times, not {n}", pad_text(m.groups[g].pad), m.presses_of(g).len()))?;
                        m.slices[i].own.retain(|o| o.group != g);
                        m.slices[i].own.push(PressLight { group: g, lights: layers, order: look.order });
                    }
                    None => (m.groups[g].lights, m.groups[g].light_order) = (layers, look.order),
                }
            }
            format!("light '{}' on {} pad(s)", look.name, list.len())
        }
        "clear_light" => {
            let list = groups(m, a)?;
            for &g in &list {
                m.groups[g].lights.clear();
                m.slices.iter_mut().for_each(|s| s.own.retain(|o| o.group != g));
            }
            format!("lights removed from {} pad(s)", list.len())
        }
        "color" => {
            let (list, c) = (groups(m, a)?, parse_color(&a.need("color")?)?);
            list.iter().for_each(|&g| m.set_group_color(g, c));
            format!("{} pad(s) are now {}", list.len(), hex(c))
        }
        "color_theme" => {
            let c: Vec<Rgb> = a.texts("colors").iter().map(|c| parse_color(c)).collect::<Result<_, _>>()?;
            ensure!(!c.is_empty(), "colors is missing");
            m.apply_color_theme(&c);
            format!("color theme with {} color(s)", c.len())
        }
        "auto_lights" => {
            let mood = a.text("mood").unwrap_or_else(|| "Lively".into());
            autoshow::make(m, an, plan(&mood, a.text("colors"), a)?);
            format!("automatic light show ({mood})")
        }
        "edge" => {
            let names = a.texts("buttons");
            let pads: Vec<Pad> = if names.is_empty() || names.iter().any(|n| n.eq_ignore_ascii_case("all")) {
                edge::all().to_vec()
            } else {
                names
                    .iter()
                    .map(|n| parse_pad(n).and_then(|p| if edge::is_edge(p) { Ok(p) } else { bail!("'{n}' is not an edge button; use top1-top8, right1-right8 or logo") }))
                    .collect::<Result<_, _>>()?
            };
            let look = a.need("look")?;
            let looks = edge::presets();
            let found = match look.to_lowercase().as_str() {
                "none" | "off" => None,
                l => Some(
                    looks.iter().find(|x| x.0.to_lowercase() == l).with_context(|| format!("unknown look '{look}'. Choose none or: {}", looks.iter().map(|x| x.0).collect::<Vec<_>>().join(", ")))?.1,
                ),
            };
            pads.iter().for_each(|&p| m.edge.set(p, found));
            format!("{} edge button(s): {look}", pads.len())
        }
        "spill" => {
            m.edge.spill = a.flag("on", true);
            format!("lights run on over the edge buttons: {}", m.edge.spill)
        }
        "move" => {
            let page = (a.number("page").unwrap_or(1.0).clamp(1.0, 8.0) as u8) - 1;
            let to_page = a.number("to_page").map_or(page, |p| (p.clamp(1.0, 8.0) as u8) - 1);
            let (from, to) = (parse_grid_pad(&a.need("pad")?)?, parse_grid_pad(&a.need("to")?)?);
            ensure!(!m.in_kit_zone(to), "{} belongs to the drums", pad_text(to));
            let g = m.group_at(page, from).with_context(|| format!("there is nothing on {} of page {}", pad_text(from), page + 1))?;
            m.move_group(g, to_page, to);
            format!("{} moved to {} on page {}", pad_text(from), pad_text(to), to_page + 1)
        }
        "shuffle" => {
            m.shuffle_pads(a.number("seed").map_or_else(crate::mix::now_secs, |s| s.abs() as u64));
            "pads shuffled".into()
        }
        "part" => {
            if a.flag("whole", false) {
                m.part = None;
                "plays the whole song".into()
            } else {
                let (x, y) = (a.number("from").context("from is missing (seconds)")?.max(0.0), a.number("to").context("to is missing (seconds)")?.min(an.duration));
                ensure!(y - x >= MIN_PART, "a part is at least {MIN_PART} second long and lies within the song ({:.1} s)", an.duration);
                m.part = Some((x, y));
                format!("plays {x:.2} s to {y:.2} s")
            }
        }
        "split" | "merge" => {
            let t = a.number("at").context("at is missing (seconds)")?;
            let i = m.slice_at_time(t).with_context(|| format!("there is no piece at {t} s"))?;
            let ok = if what == "split" { m.split_slice(i, t) } else { m.merge_with_next(i) };
            ensure!(ok, "the piece at {t} s cannot be {what} there");
            format!("{what} at {t:.2} s")
        }
        _ => bail!("unknown action '{what}'. Use light, clear_light, color, color_theme, auto_lights, edge, spill, move, shuffle, part, split or merge"),
    })
}

pub fn edit(st: &State, a: &Args) -> anyhow::Result<Out> {
    let (t, mut v, i) = pick(a)?;
    let an = analysis(&t)?;
    let actions = a.list("actions");
    ensure!(!actions.is_empty(), "actions is empty");
    let m = &mut v.list[i].map;
    let mut done = Vec::new();
    for (k, x) in actions.iter().enumerate() {
        done.push(apply(st, m, &an, &Args(x.clone())).with_context(|| format!("action {} failed and nothing was changed", k + 1))?);
    }
    m.edited = true;
    let notes = m.sanitize();
    m.keep_drawings(&Config::load().drawings);
    let name = display_name(&v.list[i].name);
    store(st, "edit cover", &t, &v)?;
    Ok(Out::text(format!("Cover '{name}' of {} changed: {}.{}", t.display(), done.join("; "), if notes.is_empty() { String::new() } else { format!(" PadPlay corrected: {}.", notes.join("; ")) })))
}

pub fn manage(st: &State, a: &Args) -> anyhow::Result<Out> {
    let action = a.need("action")?;
    if action == "restore" {
        let t = song(a)?;
        let mut v = Versions::load(&t.key());
        let i = match a.text("cover") {
            Some(c) => v.trash.iter().position(|x| display_name(&x.name).eq_ignore_ascii_case(&c)),
            None => (!v.trash.is_empty()).then_some(0),
        }
        .with_context(|| format!("not in the trash can. There is: {}", v.trash.iter().map(|x| display_name(&x.name)).collect::<Vec<_>>().join(", ")))?;
        v.restore(i);
        store(st, "restore cover", &t, &v)?;
        return Ok(Out::text(format!("Restored. Covers now: {}", names(&v))));
    }
    let (t, mut v, i) = pick(a)?;
    let name = display_name(&v.list[i].name);
    let text = match action.as_str() {
        "rename" => {
            let new = a.need("name")?;
            v.rename(i, &new);
            format!("'{name}' is now called '{new}'")
        }
        "duplicate" => {
            v.duplicate(i);
            format!("Copied '{name}'")
        }
        "activate" => {
            v.active = Some(i);
            format!("'{name}' is now the active cover")
        }
        "delete" => {
            v.discard(i);
            format!("'{name}' is in the trash can; restore brings it back")
        }
        _ => bail!("unknown action"),
    };
    store(st, &format!("{action} cover"), &t, &v)?;
    Ok(Out::text(format!("{text}. Covers now: {}", if v.list.is_empty() { "none".into() } else { names(&v) })))
}

pub fn preview(st: &State, a: &Args) -> anyhow::Result<Out> {
    let (t, v, i) = pick(a)?;
    let an = analysis(&t)?;
    let mut map = v.list[i].map.clone();
    let _ = map.sanitize();
    let first = map.slices.get(map.played().start).map_or(0.0, |s| s.start);
    let from = a.number("from").unwrap_or(first).clamp(0.0, an.duration);
    let secs = a.number("seconds").unwrap_or(8.0).clamp(1.0, 30.0).min((an.duration - from).max(1.0));
    // Alleen het beeld telt hier: stilte van de juiste lengte is genoeg.
    let rate = 1000;
    let buffer = SongBuffer::new(vec![0.0; (an.duration.max(1.0) * f64::from(rate)) as usize * 2]);
    let presses = map.slices.iter().filter(|s| s.start >= from && s.start < from + secs).count();
    let song = LoadedSong { key: t.key(), track: t.clone(), analysis: an, map, buffer, rate, stems: None, samples: Vec::new(), cuts: Vec::new() };
    let frames = crate::video::watch(&song, from, secs, 30.0);
    lights::report(
        st,
        &format!("Cover '{}' of {} from {from:.2} s, {secs:.1} s, {presses} presses, played perfectly.", display_name(&v.list[i].name), t.display()),
        &frames,
        30.0,
        a.flag("picture", true),
    )
}

/// De drumslagen van een liedje: van de losse drums als het gesplitst is, anders zo goed als het gaat.
/// Alle drumklappen; zonder splitsen worden ze ter plekke gezocht (minder zuiver).
pub(super) fn hits(t: &Track) -> anyhow::Result<Vec<DrumHit>> {
    if let Some(i) = parts::info(&t.key()) {
        return Ok(i.hits);
    }
    let a = crate::audio::decode_file(&t.path)?;
    Ok(stems::separate(&a.samples, a.sample_rate).hits)
}

pub fn add_drums(st: &State, a: &Args) -> anyhow::Result<Out> {
    let (t, mut v, i) = pick(a)?;
    let m = &mut v.list[i].map;
    let mode = a.need("mode")?;
    let text = match mode.as_str() {
        "remove" => {
            ensure!(m.kit.is_some(), "this cover has no drums");
            m.set_kit(None);
            "The drums are gone".to_string()
        }
        "own" => {
            let kinds: Vec<DrumKind> = match a.texts("drums") {
                l if l.is_empty() => vec![DrumKind::Kick, DrumKind::Snare, DrumKind::HiHat],
                l => l.iter().map(|k| choose("drum", k, &DrumKind::ALL.map(|k| (kind_name(k), k)))).collect::<Result<_, _>>()?,
            };
            let (found, an) = (hits(&t)?, analysis(&t)?);
            let info = parts::info(&t.key());
            let heard = info.as_ref().map_or_else(|| Heard::mixed(&found, &[], an.duration), Heard::of);
            m.set_kit(Some(Kit { zone: Zone::Free, rest: true, ..Kit::default() }));
            let mut spots = m.drum_spots(kinds.len());
            spots.sort_by_key(|p| (p.y, p.x));
            for (k, pad) in kinds.iter().zip(spots) {
                if let Some(kit) = &mut m.kit {
                    let voice = heard.main_voice(*k);
                    kit.add_drum(*k, pad, voice.as_ref(), &found);
                }
                m.make_room(pad, None);
            }
            "The user plays these drums of the song themselves".into()
        }
        _ => {
            let zone = match a.text("zone") {
                Some(z) => choose("zone", &z, &[("BottomLeft", Zone::BottomLeft), ("BottomRight", Zone::BottomRight), ("LeftHalf", Zone::LeftHalf), ("RightHalf", Zone::RightHalf)])?,
                None => Config::load().kit_zone,
            };
            let mut k = kit::build_kit(&hits(&t)?, zone);
            k.guide_hits = !k.hits.is_empty();
            m.set_kit(Some(k));
            "Drum kit added".into()
        }
    };
    m.edited = true;
    let _ = m.sanitize();
    let list = m.kit.as_ref().map_or(String::new(), |k| {
        format!(": {}", k.pads.iter().enumerate().map(|(i, p)| format!("{} on {} ({} hits)", p.name, pad_text(p.pad), k.hits.iter().filter(|h| h.pad == i).count())).collect::<Vec<_>>().join(", "))
    });
    store(st, "drums", &t, &v)?;
    let tip = if mode == "own" && !parts::exists(&t.key()) { " The song is not split; split_song first gives cleaner drums." } else { "" };
    Ok(Out::text(format!("{text}{list}.{tip}")))
}

pub fn kind_name(k: DrumKind) -> &'static str {
    match k {
        DrumKind::Kick => "Kick",
        DrumKind::Snare => "Snare",
        DrumKind::HiHat => "HiHat",
        DrumKind::Perc => "Perc",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_color_schemes_have_the_names_of_the_app() {
        assert_eq!(SCHEMES, autoshow::SCHEMES.map(|s| s.0));
    }

    #[test]
    fn times_are_readable() {
        assert_eq!((clock(65.25).as_str(), clock(5.0).as_str()), ("1:05.2", "0:05.0"));
    }
}
