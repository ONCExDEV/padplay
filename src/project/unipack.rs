//! Een UniPack (het projectformaat van UniPad) omzetten naar het eigen model.
//!
//! Een UniPack is een map (meestal als ZIP) met tekstbestanden:
//! - `info`: `sleutel=waarde` (title, producerName, buttonX, buttonY, chain).
//! - `keySound`: per regel `chain x y bestand [loop] [wormhole]`; meerdere regels voor dezelfde knop
//!   wisselen per druk.
//! - `keyLED/`: één bestand per lichteffect, naam `chain x y [loop] [letter]`, inhoud regels als
//!   `o x y RRGGBB`, `o x y a 5`, `f x y`, `d 100`. Meerdere bestanden voor dezelfde knop wisselen
//!   per druk (op naam gesorteerd).
//! - `autoPlay`: `o/f/t x y`, `c n`, `d ms` – de opgenomen uitvoering.
//! - `sounds/`: de audiobestanden.
//!
//! Coördinaten: x is de rij vanaf boven, y de kolom vanaf links (beide vanaf 1). Ronde knoppen
//! heten `mc 1..32`, met de klok mee vanaf linksboven. Ketens (chains) worden pagina's; keten n
//! wordt gekozen met ronde knop `mc 8+n` (de rechterkolom voor 1–8).
//!
//! PadPlay leest alleen tekst en kopieert audio; er wordt niets uitgevoerd.

use super::ableton::{Asset, Converted};
use super::layout::pad_to_note;
use super::limits::Limits;
use super::model::*;
use crate::device::Pad;
use anyhow::{Context, bail};
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};

/// Tijdbasis: 60 BPM en 1000 tikken per tel, dus één tik is één milliseconde.
const BPM: f64 = 60.0;
const TPB: u16 = 1000;
/// Eindeloze lichteffecten (loop 0) worden tot zo lang uitgeschreven en stoppen bij loslaten.
/// Grens per lichtclip en het aantal varianten per knop (zie `Project::validate`).
const MAX_EVENTS: usize = 200_000;
const MAX_VARIANTS: usize = 64;
const MAX_CHAINS: usize = 24;
/// Duur van een korte aanslag in autoPlay (`t`, of `o` zonder `f`), in tellen (= seconden).
const TAP: f64 = 0.05;

pub struct UniConverted {
    pub conv: Converted,
    /// Hash van alle gelezen tekst plus naam en grootte van de gebruikte audiobestanden.
    pub identity: u64,
}

/// De map van een UniPack: de minst diep geneste map met een `info`- en `keySound`-bestand.
pub fn find(base: &Path) -> Option<PathBuf> {
    let mut best: Option<(usize, PathBuf)> = None;
    for e in walkdir::WalkDir::new(base).max_depth(5).follow_links(false).into_iter().filter_map(|e| e.ok()).take(50_000) {
        if !e.file_type().is_file() || !e.file_name().eq_ignore_ascii_case("keysound") {
            continue;
        }
        let Some(dir) = e.path().parent() else { continue };
        if dir.components().any(|c| c.as_os_str().eq_ignore_ascii_case("__macosx")) || child(dir, "info").is_none() {
            continue;
        }
        if best.as_ref().is_none_or(|(d, _)| e.depth() < *d) {
            best = Some((e.depth(), dir.to_path_buf()));
        }
    }
    best.map(|b| b.1)
}

/// Bestand of map `name` direct in `dir`, hoofdletterongevoelig.
fn child(dir: &Path, name: &str) -> Option<PathBuf> {
    std::fs::read_dir(dir).ok()?.filter_map(|e| e.ok()).find(|e| e.file_name().to_string_lossy().eq_ignore_ascii_case(name)).map(|e| e.path())
}

/// Tekst met of zonder BOM (UTF-8, UTF-16). Geeft ook terug of er tekens onleesbaar waren.
fn decode_text(b: &[u8]) -> (String, bool) {
    let utf16 = |rest: &[u8], le: bool| -> String {
        let units: Vec<u16> = rest.as_chunks::<2>().0.iter().map(|&c| if le { u16::from_le_bytes(c) } else { u16::from_be_bytes(c) }).collect();
        String::from_utf16_lossy(&units)
    };
    let s = if let Some(r) = b.strip_prefix(&[0xEF, 0xBB, 0xBF]) {
        String::from_utf8_lossy(r).into_owned()
    } else if let Some(r) = b.strip_prefix(&[0xFF, 0xFE]) {
        utf16(r, true)
    } else if let Some(r) = b.strip_prefix(&[0xFE, 0xFF]) {
        utf16(r, false)
    } else {
        String::from_utf8_lossy(b).into_owned()
    };
    let bad = s.contains('\u{FFFD}');
    (s, bad)
}

/// Rasterknop: x = rij vanaf boven, y = kolom vanaf links (1..=8).
fn grid_pad(x: i64, y: i64) -> Option<Pad> {
    ((1..=8).contains(&x) && (1..=8).contains(&y)).then(|| Pad::grid((y - 1) as u8, (x - 1) as u8))
}

/// Ronde knop `mc n`: 1–8 boven (links → rechts), 9–16 rechts (boven → onder),
/// 17–24 onder (rechts → links), 25–32 links (onder → boven).
fn mc_pad(n: i64) -> Option<Pad> {
    let n = u8::try_from(n).ok()?;
    match n {
        1..=8 => Some(Pad::new(n, 9)),
        9..=16 => Some(Pad::new(9, 17 - n)),
        17..=24 => Some(Pad::new(25 - n, 0)),
        25..=32 => Some(Pad::new(0, n - 24)),
        _ => None,
    }
}

/// Paginaknop voor keten `chain` (vanaf 0).
fn chain_note(chain: usize) -> Option<u8> {
    mc_pad(chain as i64 + 9).and_then(pad_to_note)
}

fn int(s: &str) -> Option<i64> {
    s.trim().parse().ok()
}

/// Een doel in een lichtbestand of autoPlay: `x y`, `mc n` of `l` (logo). Geeft de pad en het
/// aantal gebruikte woorden; `None` als de plek op deze Launchpad niet bestaat.
fn target(t: &[&str]) -> (Option<Pad>, usize) {
    match t {
        [m, n, ..] if m.eq_ignore_ascii_case("mc") => (int(n).and_then(mc_pad), 2),
        [l, ..] if l.eq_ignore_ascii_case("l") => (None, 1),
        [x, y, ..] => (int(x).zip(int(y)).and_then(|(x, y)| grid_pad(x, y)), 2),
        _ => (None, t.len()),
    }
}

/// Kleur na het doel: `a 5` / `auto 5` (palet), `RRGGBB` (eventueel gevolgd door een paletnummer),
/// of een los paletnummer.
fn color(t: &[&str]) -> Option<(u8, Option<[u8; 3]>)> {
    let vel = |s: &str| int(s).filter(|v| (0..=127).contains(v)).map(|v| v as u8);
    match t {
        [a, v, ..] if a.eq_ignore_ascii_case("a") || a.eq_ignore_ascii_case("auto") => vel(v).map(|v| (v, None)),
        [hex, rest @ ..] if hex.len() == 6 && hex.chars().all(|c| c.is_ascii_hexdigit()) => {
            let h = u32::from_str_radix(hex, 16).ok()?;
            let rgb8 = [(h >> 16) as u8, (h >> 8) as u8, h as u8];
            if rgb8 == [0, 0, 0] {
                return Some((0, None));
            }
            let rgb = rgb8.map(|c| (c as u32 * 63 / 255) as u8);
            let pal = rest.first().and_then(|v| vel(v)).filter(|&v| v > 0).unwrap_or_else(|| nearest(rgb8));
            Some((pal, Some(rgb)))
        }
        [v, ..] => vel(v).map(|v| (v, None)),
        [] => None,
    }
}

/// Dichtstbijzijnde paletkleur voor een 8-bits kleur.
fn nearest(c: [u8; 3]) -> u8 {
    use crate::device::palette::palette_rgb;
    (1..=127u8)
        .min_by_key(|&i| {
            let p = palette_rgb(i);
            let d = |a: u8, b: u8| (a as i32 - b as i32).pow(2);
            d(p.r, c[0]) + d(p.g, c[1]) + d(p.b, c[2])
        })
        .unwrap_or(3)
}

/// Eén lichtgebeurtenis in ms.
#[derive(Clone, Copy)]
struct Ev {
    ms: u64,
    note: u8,
    color: u8,
    rgb: Option<[u8; 3]>,
}

#[derive(Default)]
struct Counts {
    unplaced: usize,
    unknown: usize,
    led_chain_cmds: usize,
}

/// De inhoud van één keyLED-bestand: gebeurtenissen en de totale duur.
fn parse_led(text: &str, n: &mut Counts) -> (Vec<Ev>, u64) {
    let mut t = 0u64;
    let mut out = Vec::new();
    for line in text.lines() {
        let w: Vec<&str> = line.split_whitespace().collect();
        let Some(cmd) = w.first().map(|c| c.to_ascii_lowercase()) else { continue };
        match cmd.as_str() {
            "o" | "on" => {
                let (pad, used) = target(&w[1..]);
                let col = color(w.get(1 + used..).unwrap_or(&[]));
                match (pad.and_then(pad_to_note), col) {
                    (Some(note), Some((color, rgb))) => out.push(Ev { ms: t, note, color, rgb }),
                    (None, _) => n.unplaced += 1,
                    _ => n.unknown += 1,
                }
            }
            "f" | "off" => match target(&w[1..]).0.and_then(pad_to_note) {
                Some(note) => out.push(Ev { ms: t, note, color: 0, rgb: None }),
                None => n.unplaced += 1,
            },
            "d" | "delay" => match w.get(1).and_then(|s| int(s)) {
                Some(ms) if ms >= 0 => t = t.saturating_add(ms as u64),
                _ => n.unknown += 1,
            },
            "c" | "chain" => n.led_chain_cmds += 1,
            c if c.starts_with("//") || c.starts_with('#') => {}
            _ => n.unknown += 1,
        }
    }
    (out, t)
}

/// Schrijf eenmalige en eindige clips uit. Bij 0 bewaart de runtime één cyclus.
fn unroll(evs: &[Ev], len: u64, repeats: u64) -> (Vec<LightEvent>, bool) {
    let times = if len == 0 { 1 } else { repeats.clamp(1, 10_000) };
    let mut out = Vec::new();
    let mut cut = false;
    'outer: for k in 0..times {
        for e in evs {
            if out.len() >= MAX_EVENTS {
                cut = true;
                break 'outer;
            }
            let ms = (k * len).saturating_add(e.ms).min(u32::MAX as u64) as u32;
            out.push(LightEvent { tick: ms, note: e.note, color: e.color, rgb: e.rgb, ..Default::default() });
        }
    }
    (out, cut)
}

fn read_limited(path: &Path, limits: &Limits) -> anyhow::Result<Vec<u8>> {
    if std::fs::metadata(path)?.len() > limits.max_midi_bytes {
        bail!(tf!("{} is te groot", "{} is too large", path.display()));
    }
    std::fs::read(path).with_context(|| tf!("kan {} niet lezen", "cannot read {}", path.display()))
}

/// Alle bestanden onder `dir` op relatief pad in kleine letters ("a/b.wav").
fn index_files(dir: &Path) -> HashMap<String, PathBuf> {
    let mut m = HashMap::new();
    for e in walkdir::WalkDir::new(dir).max_depth(4).follow_links(false).into_iter().filter_map(|e| e.ok()).take(50_000) {
        if e.file_type().is_file()
            && let Ok(rel) = e.path().strip_prefix(dir)
        {
            let key = rel.to_string_lossy().replace('\\', "/").to_lowercase();
            m.entry(key).or_insert_with(|| e.path().to_path_buf());
        }
    }
    m
}

/// Wat er op één knop (pagina, noot) gebeurt.
#[derive(Default)]
struct Knob {
    sounds: Vec<Vec<Action>>,
    lights: Vec<usize>,
}

pub fn convert(dir: &Path, limits: &Limits) -> anyhow::Result<UniConverted> {
    let mut r = Report::default();
    let mut ident: Vec<u8> = Vec::new();
    let mut garbled = false;
    let mut read_text = |path: &Path, ident: &mut Vec<u8>| -> anyhow::Result<String> {
        let b = read_limited(path, limits)?;
        ident.extend_from_slice(&b);
        ident.push(0);
        let (s, bad) = decode_text(&b);
        garbled |= bad;
        Ok(s)
    };

    // ---- info ----
    let info_path = child(dir, "info").context(t!("geen info-bestand in de UniPack", "no info file in the UniPack"))?;
    let info_text = read_text(&info_path, &mut ident)?;
    let mut info: HashMap<String, String> = HashMap::new();
    for line in info_text.lines() {
        if let Some((k, v)) = line.split_once('=') {
            info.insert(k.trim().to_ascii_lowercase(), v.trim().to_string());
        }
    }
    let get_n = |k: &str| info.get(k).and_then(|v| int(v));
    let (bx, by) = (get_n("buttonx").unwrap_or(8), get_n("buttony").unwrap_or(8));
    if (bx, by) != (8, 8) {
        r.issue(Severity::Warning, format!("Gemaakt voor een raster van {bx}×{by}; PadPlay speelt alleen het 8×8-deel"));
    }
    let mut chains = get_n("chain").unwrap_or(1).clamp(1, MAX_CHAINS as i64) as usize;

    let sound_dir = child(dir, "sounds");
    let sound_files = sound_dir.as_deref().map(index_files).unwrap_or_default();
    let mut pads: BTreeMap<(usize, u8), Knob> = BTreeMap::new();
    let mut project = Project { format_version: FORMAT_VERSION, bpm: BPM, ..Default::default() };
    let mut assets: Vec<Asset> = Vec::new();
    let mut asset_of: HashMap<PathBuf, String> = HashMap::new();
    let mut sample_of: HashMap<(String, bool), usize> = HashMap::new();
    let mut n = Counts::default();
    let (mut sound_lines, mut looped_sounds, mut repeat_sounds, mut wormholes, mut bad_lines) = (0usize, 0usize, 0usize, 0usize, 0usize);

    // ---- keySound ----
    let key_sound = child(dir, "keysound").context(t!("geen keySound-bestand in de UniPack", "no keySound file in the UniPack"))?;
    let ks = read_text(&key_sound, &mut ident)?;
    for line in ks.lines() {
        let w: Vec<&str> = line.split_whitespace().collect();
        if w.is_empty() {
            continue;
        }
        let (Some(c), Some(x), Some(y), Some(file)) = (w.first().and_then(|s| int(s)), w.get(1).and_then(|s| int(s)), w.get(2).and_then(|s| int(s)), w.get(3)) else {
            bad_lines += 1;
            continue;
        };
        if !(1..=MAX_CHAINS as i64).contains(&c) {
            bad_lines += 1;
            continue;
        }
        let page = c as usize - 1;
        chains = chains.max(page + 1);
        let Some(note) = grid_pad(x, y).and_then(pad_to_note) else {
            n.unplaced += 1;
            continue;
        };
        sound_lines += 1;
        let repeat = w.get(4).and_then(|s| int(s)).unwrap_or(1);
        let looped = repeat == 0;
        if looped {
            looped_sounds += 1;
        } else if repeat > 1 {
            repeat_sounds += 1;
        }
        let mut actions = Vec::new();
        let key = file.replace('\\', "/").to_lowercase();
        match sound_files.get(&key) {
            Some(src) => {
                let dest = match asset_of.get(src) {
                    Some(d) => d.clone(),
                    None => {
                        let clean: Vec<String> = key.split('/').filter(|p| !p.is_empty() && *p != "." && *p != "..").map(crate::ui::safe_file_name).collect();
                        let mut dest = format!("assets/sounds/{}", clean.join("/"));
                        let mut k = 1;
                        while asset_of.values().any(|v| v.eq_ignore_ascii_case(&dest)) {
                            k += 1;
                            dest = format!("assets/sounds/{k}/{}", clean.join("/"));
                        }
                        let size = std::fs::metadata(src).map(|m| m.len()).unwrap_or(0);
                        ident.extend_from_slice(dest.as_bytes());
                        ident.extend_from_slice(&size.to_le_bytes());
                        asset_of.insert(src.clone(), dest.clone());
                        assets.push(Asset { source: src.clone(), dest: dest.clone() });
                        dest
                    }
                };
                let i = *sample_of.entry((dest.clone(), looped)).or_insert_with(|| {
                    project.samples.push(Sample {
                        file: dest,
                        start: 0,
                        end: u64::MAX,
                        source_rate: 44_100,
                        gain: 1.0,
                        pan: 0.0,
                        transpose: 0.0,
                        vel_to_vol: 0.0,
                        fade_in_ms: 0.0,
                        fade_out_ms: if looped { 10.0 } else { 0.0 },
                        gate: looped,
                        looped,
                        eq: Vec::new(),
                        reverb: Vec::new(),
                        fx: Vec::new(),
                        render: None,
                    });
                    project.samples.len() - 1
                });
                actions.push(Action::PlaySample { sample: i });
            }
            None => {
                let shown = format!("sounds/{file}");
                if !r.missing_files.contains(&shown) {
                    r.missing_files.push(shown);
                }
            }
        }
        if let Some(wh) = w.get(5).and_then(|s| int(s)).filter(|v| (1..=MAX_CHAINS as i64).contains(v)) {
            wormholes += 1;
            chains = chains.max(wh as usize);
            actions.push(Action::SetPage { page: wh as usize - 1, delay: Delay::Ms(100.0) });
        }
        if !actions.is_empty() {
            pads.entry((page, note)).or_default().sounds.push(actions);
        }
    }

    // ---- keyLED ----
    let (mut led_files, mut endless_files, mut repeat_files, mut cut_clips, mut bad_names) = (0usize, 0usize, 0usize, 0usize, 0usize);
    if let Some(led_dir) = child(dir, "keyled").filter(|p| p.is_dir()) {
        let mut files: Vec<(String, PathBuf)> =
            std::fs::read_dir(&led_dir)?.filter_map(|e| e.ok()).filter(|e| e.path().is_file()).map(|e| (e.file_name().to_string_lossy().to_lowercase(), e.path())).collect();
        files.sort();
        if files.len() > limits.max_light_clips {
            bail!(tf!("te veel lichtbestanden ({})", "too many light files ({})", files.len()));
        }
        for (name, path) in files {
            let w: Vec<&str> = name.split_whitespace().collect();
            let (Some(c), Some(x), Some(y)) = (w.first().and_then(|s| int(s)), w.get(1).and_then(|s| int(s)), w.get(2).and_then(|s| int(s))) else {
                bad_names += 1;
                continue;
            };
            if !(1..=MAX_CHAINS as i64).contains(&c) {
                bad_names += 1;
                continue;
            }
            let page = c as usize - 1;
            let Some(note) = grid_pad(x, y).and_then(pad_to_note) else {
                n.unplaced += 1;
                continue;
            };
            chains = chains.max(page + 1);
            let repeats = w.get(3).and_then(|s| int(s)).unwrap_or(1).max(0) as u64;
            let text = read_text(&path, &mut ident)?;
            let (evs, len) = parse_led(&text, &mut n);
            if evs.is_empty() {
                continue;
            }
            let (events, cut) = unroll(&evs, len, repeats);
            cut_clips += cut as usize;
            led_files += 1;
            let repeat_ticks = (repeats == 0 && len > 0).then_some(len.min(u64::from(u32::MAX)) as u32);
            project.lights.push(LightClip { name: path.file_name().map(|f| f.to_string_lossy().into_owned()).unwrap_or_default(), ticks_per_beat: TPB, events, repeat_ticks, ..LightClip::default() });
            let clip = project.lights.len() - 1;
            let p = pads.entry((page, note)).or_default();
            p.lights.push(clip);
            if repeat_ticks.is_some() {
                endless_files += 1;
            } else if repeats > 1 {
                repeat_files += 1;
            }
        }
    }

    // ---- knoppen ----
    let mut capped = 0usize;
    for ((page, note), mut p) in pads {
        if p.sounds.len() > MAX_VARIANTS || p.lights.len() > MAX_VARIANTS {
            capped += 1;
            p.sounds.truncate(MAX_VARIANTS);
            p.lights.truncate(MAX_VARIANTS);
        }
        let mut press = match p.sounds.len() {
            0 => Vec::new(),
            1 => p.sounds.pop().unwrap_or_default(),
            _ => vec![Action::Cycle { variants: p.sounds }],
        };
        match p.lights.as_slice() {
            [] => {}
            [clip] => press.push(Action::StartLight { clip: *clip }),
            many => press.push(Action::Cycle { variants: many.iter().map(|&clip| vec![Action::StartLight { clip }]).collect() }),
        }
        project.bindings.push(Binding { page, note, choke: 0, press, release: Vec::new() });
    }
    if project.bindings.len() > limits.max_bindings {
        bail!(tf!("te veel knoppen ({})", "too many buttons ({})", project.bindings.len()));
    }

    // ---- pagina's ----
    project.pages = (1..=chains).map(|c| Page { name: format!("Keten {c}") }).collect();
    if chains > 1 {
        project.page_buttons = (0..chains).filter_map(|c| chain_note(c).map(|note| PageButton { note, page: c })).collect();
    }

    // ---- autoPlay ----
    let mut auto_lines = 0usize;
    if let Some(ap) = child(dir, "autoplay").filter(|p| p.is_file()) {
        let text = read_text(&ap, &mut ident)?;
        let mut t = 0u64;
        let mut chain = 0usize;
        let mut notes: Vec<TimelineNote> = Vec::new();
        let mut open: HashMap<u8, usize> = HashMap::new();
        let beat = |ms: u64| ms as f64 / 1000.0;
        for line in text.lines() {
            let w: Vec<&str> = line.split_whitespace().collect();
            let Some(cmd) = w.first().map(|c| c.to_ascii_lowercase()) else { continue };
            match cmd.as_str() {
                "o" | "on" | "t" | "touch" | "f" | "off" => {
                    let Some(note) = target(&w[1..]).0.and_then(pad_to_note) else {
                        n.unplaced += 1;
                        continue;
                    };
                    auto_lines += 1;
                    if cmd.starts_with('f') || cmd == "off" {
                        if let Some(i) = open.remove(&note) {
                            notes[i].len = (beat(t) - notes[i].beat).max(0.01);
                        }
                        continue;
                    }
                    if let Some(i) = open.remove(&note) {
                        notes[i].len = (beat(t) - notes[i].beat).clamp(0.01, TAP);
                    }
                    notes.push(TimelineNote { beat: beat(t), len: TAP, note, velocity: 127 });
                    if cmd.starts_with('o') {
                        open.insert(note, notes.len() - 1);
                    }
                }
                "c" | "chain" => match w.get(1).and_then(|s| int(s)) {
                    Some(c) if (1..=chains as i64).contains(&c) => {
                        let c = c as usize - 1;
                        if c != chain {
                            if let Some(note) = chain_note(c) {
                                notes.push(TimelineNote { beat: beat(t), len: TAP, note, velocity: 127 });
                            }
                            chain = c;
                        }
                    }
                    _ => n.unknown += 1,
                },
                "d" | "delay" => match w.get(1).and_then(|s| int(s)) {
                    Some(ms) if ms >= 0 => t = t.saturating_add(ms as u64),
                    _ => n.unknown += 1,
                },
                c if c.starts_with("//") || c.starts_with('#') => {}
                _ => n.unknown += 1,
            }
        }
        if !notes.is_empty() {
            project.timelines.push(Timeline {
                name: "autoPlay".into(),
                kind: TimelineKind::Performance,
                origin: Origin::Original,
                start_page: 0,
                notes,
                audio: Vec::new(),
                guide_color: None,
                page_changes: Vec::new(),
                tempo: Vec::new(),
            });
        }
    }

    // ---- rapport ----
    let title = info.get("title").filter(|s| !s.is_empty()).cloned().unwrap_or_else(|| dir.file_name().map(|f| f.to_string_lossy().into_owned()).unwrap_or_default());
    project.meta = Meta { title, author: info.get("producername").cloned().unwrap_or_default(), source: "UniPack (UniPad)".into(), source_format: SourceFormat::UniPack, ..Default::default() };

    if sound_lines > 0 {
        r.device("keySound", Support::Native, "klank per knop; meerdere regels wisselen per druk");
    }
    if looped_sounds > 0 {
        r.device("keySound herhalen tijdens vasthouden (loop 0)", Support::Native, "herhaalt tot loslaten");
    }
    if repeat_sounds > 0 {
        r.device("keySound meermaals afspelen (loop > 1)", Support::Approximated, "speelt één keer");
    }
    if wormholes > 0 {
        r.device("Wormhole (ketenwissel na een druk)", Support::Native, "wisselt 100 ms na de druk van keten");
    }
    if led_files > 0 {
        r.device("keyLED", Support::Native, "RGB- en paletkleuren; meerdere bestanden wisselen per druk");
    }
    if repeat_files > 0 {
        r.device("keyLED herhalen (loop > 1)", Support::Native, "uitgeschreven herhalingen");
    }
    if endless_files > 0 {
        r.device("keyLED eindeloos (loop 0)", Support::Native, "één cyclus wordt herhaald tot loslaten");
    }
    if auto_lines > 0 {
        r.device("autoPlay", Support::Native, "opgenomen uitvoering, inclusief ketenwissels");
    }
    if garbled {
        r.issue(Severity::Warning, "Een tekstbestand is geen UTF-8 (waarschijnlijk Koreaans CP949); namen met zulke tekens kunnen niet gevonden worden");
    }
    if bad_lines > 0 {
        r.issue(Severity::Warning, format!("{bad_lines} regel(s) in keySound zijn onleesbaar en overgeslagen"));
    }
    if bad_names > 0 {
        r.issue(Severity::Warning, format!("{bad_names} bestand(en) in keyLED hebben geen geldige naam (keten x y) en zijn overgeslagen"));
    }
    if n.unplaced > 0 {
        r.issue(Severity::Info, format!("{} verwijzing(en) naar plekken die deze Launchpad niet heeft (logo of buiten 8×8) worden niet gebruikt", n.unplaced));
    }
    if n.unknown > 0 {
        r.issue(Severity::Warning, format!("{} onbekende of onleesbare opdracht(en) in keyLED/autoPlay overgeslagen", n.unknown));
    }
    if n.led_chain_cmds > 0 {
        r.issue(Severity::Info, format!("{} ketenopdracht(en) binnen keyLED-bestanden worden genegeerd", n.led_chain_cmds));
    }
    if cut_clips > 0 {
        r.issue(Severity::Warning, format!("{cut_clips} lichteffect(en) hebben meer dan {MAX_EVENTS} gebeurtenissen; de rest is afgekapt"));
    }
    if capped > 0 {
        r.issue(Severity::Warning, format!("{capped} knop(pen) hebben meer dan {MAX_VARIANTS} klanken of lichteffecten; alleen de eerste {MAX_VARIANTS} worden gebruikt"));
    }
    let sound_pads = project.bindings.iter().filter(|b| b.press_actions().any(|a| matches!(a, Action::PlaySample { .. }))).count();
    let audio = if sound_lines == 0 {
        Level::Absent
    } else if project.samples.is_empty() {
        Level::None
    } else if !r.missing_files.is_empty() || repeat_sounds > 0 {
        Level::Partial
    } else {
        Level::Full
    };
    r.area(AREA_AUDIO, audio, format!("{} klanken op {sound_pads} knoppen", project.samples.len()));
    r.area(AREA_PADS, if project.bindings.is_empty() { Level::None } else { Level::Full }, format!("{} knoppen", project.bindings.len()));
    r.area(AREA_PAGES, Level::Full, format!("{chains} keten(s)"));
    let events: usize = project.lights.iter().map(|c| c.events.len()).sum();
    r.area(
        AREA_LIGHTS,
        if led_files == 0 {
            Level::Absent
        } else if cut_clips > 0 {
            Level::Partial
        } else {
            Level::Full
        },
        format!("{led_files} lichteffecten, {events} gebeurtenissen"),
    );
    r.area(AREA_TUTORIAL, Level::Absent, "UniPack heeft geen aparte tutorial; Leren gebruikt autoPlay als die er is");
    if project.timelines.is_empty() {
        r.area(AREA_AUTOPLAY, Level::Absent, "Geen autoPlay-bestand");
    } else {
        r.area(AREA_AUTOPLAY, Level::Full, format!("{auto_lines} knopdrukken uit autoPlay"));
    }
    r.missing_files.sort();
    r.finish();
    project.report = r;
    let identity = crate::util::fnv1a(&ident);
    Ok(UniConverted { conv: Converted { project, assets }, identity })
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// Schrijft een UniPack in `dir` uit (relatief pad, inhoud).
    pub(crate) fn write_pack(dir: &Path, files: &[(&str, &[u8])]) {
        for (rel, bytes) in files {
            let p = dir.join(rel);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, bytes).unwrap();
        }
    }

    pub(crate) fn sample_pack(dir: &Path) {
        write_pack(
            dir,
            &[
                ("Info", b"title=Test Pack\nproducerName=Tester\nbuttonX=8\nbuttonY=8\nchain=2\nsquareButton=true\n"),
                // Knop rij 1 kolom 1 (linksboven): twee klanken die wisselen; tweede met wormhole naar keten 2.
                ("keySound", b"1 1 1 a.wav\n1 1 1 b.wav 1 2\n1 8 8 a.wav 0\n2 4 5 missing.wav\nzomaar tekst\n"),
                ("sounds/a.wav", b"RIFF"),
                ("sounds/B.WAV", b"RIFF"),
                // Twee lichtbestanden voor dezelfde knop (wisselen), één eindeloos.
                ("keyLED/1 1 1 1 a", b"o 1 1 FF0000\nd 100\nf 1 1\no mc 1 a 5\nd 50\nf mc 1\n"),
                ("keyLED/1 1 1 0 b", b"on 2 2 auto 21\ndelay 200\noff 2 2\n"),
                ("keyLED/1 8 8 3", b"o 8 8 00ff00 13\nd 10\nf 8 8\n"),
                ("autoPlay", b"o 1 1\nd 500\nf 1 1\nc 2\nd 100\nt 4 5\nl\n"),
            ],
        );
    }

    #[test]
    fn coordinates_follow_unipad() {
        // x = rij vanaf boven, y = kolom vanaf links.
        assert_eq!(grid_pad(1, 1), Some(Pad::new(1, 8)));
        assert_eq!(grid_pad(8, 8), Some(Pad::new(8, 1)));
        assert_eq!(grid_pad(1, 8), Some(Pad::new(8, 8)));
        assert_eq!(grid_pad(0, 1), None);
        // Ronde knoppen met de klok mee vanaf linksboven.
        assert_eq!(mc_pad(1), Some(Pad::new(1, 9)));
        assert_eq!(mc_pad(9), Some(Pad::new(9, 8)));
        assert_eq!(mc_pad(16), Some(Pad::new(9, 1)));
        assert_eq!(mc_pad(17), Some(Pad::new(8, 0)));
        assert_eq!(mc_pad(25), Some(Pad::new(0, 1)));
        assert_eq!(mc_pad(32), Some(Pad::new(0, 8)));
        assert_eq!(mc_pad(33), None);
        // Keten 1 = rechterkolom bovenaan (interne noot 100).
        assert_eq!(chain_note(0), Some(100));
        assert!((0..24).all(|c| chain_note(c).is_some()));
    }

    #[test]
    fn colors_and_text() {
        assert_eq!(color(&["a", "5"]), Some((5, None)));
        assert_eq!(color(&["auto", "200"]), None);
        assert_eq!(color(&["FF0000"]).map(|c| c.1), Some(Some([63, 0, 0])));
        assert_eq!(color(&["00ff00", "13"]), Some((13, Some([0, 63, 0]))));
        assert_eq!(color(&["000000"]), Some((0, None)));
        assert_eq!(color(&["7"]), Some((7, None)));
        assert_eq!(decode_text(b"\xEF\xBB\xBFtitle=x").0, "title=x");
        assert_eq!(decode_text(b"\xFF\xFEt\x00=\x00").0, "t=");
        assert!(decode_text(b"\xB0\xA1").1, "CP949 wordt gemeld");
    }

    #[test]
    fn converts_a_pack() {
        let dir = std::env::temp_dir().join(format!("padplay-uni-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        sample_pack(&dir.join("Pack"));
        assert_eq!(find(&dir), Some(dir.join("Pack")));
        let u = convert(&dir.join("Pack"), &Limits::default()).unwrap();
        let p = &u.conv.project;
        p.validate().unwrap();
        assert_eq!(p.meta.title, "Test Pack");
        assert_eq!(p.meta.author, "Tester");
        assert_eq!(p.pages.len(), 2);
        assert_eq!(p.page_buttons, vec![PageButton { note: 100, page: 0 }, PageButton { note: 101, page: 1 }]);
        assert_eq!(u.conv.assets.len(), 2);
        assert_eq!(p.report.missing_files, vec!["sounds/missing.wav".to_string()]);
        assert_eq!(p.report.status, Compat::MissingAssets);

        let n11 = pad_to_note(Pad::new(1, 8)).unwrap();
        let b = p.binding(0, n11).unwrap();
        let [Action::Cycle { variants: sounds }, Action::Cycle { variants: lights }] = b.press.as_slice() else { panic!("{:?}", b.press) };
        assert_eq!(sounds.len(), 2);
        assert!(matches!(sounds[1].as_slice(), [Action::PlaySample { .. }, Action::SetPage { page: 1, delay: Delay::Ms(d) }] if *d == 100.0));
        assert_eq!(lights.len(), 2);
        // Eerste bestand (gesorteerd op naam: "1 1 1 0 b" vóór "1 1 1 1 a") is eindeloos: stopt bij loslaten.
        let Action::StartLight { clip: endless } = lights[0][0] else { panic!() };
        assert!(b.release.is_empty());
        assert_eq!(p.lights[endless].repeat_ticks, Some(200));
        assert_eq!(p.lights[endless].events.len(), 2);
        let Action::StartLight { clip: once } = lights[1][0] else { panic!() };
        let ev = &p.lights[once].events;
        assert_eq!(ev[0], LightEvent { tick: 0, note: n11, color: ev[0].color, rgb: Some([63, 0, 0]), ..Default::default() });
        assert_eq!(ev[1].tick, 100);
        assert_eq!(ev[2], LightEvent { tick: 100, note: 28, color: 5, rgb: None, ..Default::default() });
        assert_eq!(ev[3].tick, 150);

        // Lus-klank (loop 0): gate en herhalen; lichtbestand 3× uitgeschreven.
        let n88 = pad_to_note(Pad::new(8, 1)).unwrap();
        let b88 = p.binding(0, n88).unwrap();
        let Action::PlaySample { sample } = b88.press[0] else { panic!() };
        assert!(p.samples[sample].looped && p.samples[sample].gate);
        let Action::StartLight { clip } = b88.press[1] else { panic!() };
        assert_eq!(p.lights[clip].events.iter().map(|e| e.tick).collect::<Vec<_>>(), vec![0, 10, 10, 20, 20, 30]);

        // autoPlay: druk 0,5 s, ketenknop, korte aanslag op keten 2.
        let t = p.timeline(TimelineKind::Performance).unwrap();
        let n45 = pad_to_note(Pad::new(5, 5)).unwrap();
        assert_eq!(t.notes.iter().map(|n| (n.beat, n.note)).collect::<Vec<_>>(), vec![(0.0, n11), (0.5, 101), (0.6, n45)]);
        assert!((t.notes[0].len - 0.5).abs() < 1e-9);
        assert!(p.report.issues.iter().any(|i| i.text.contains("onleesbaar")));
        // Zelfde inhoud = zelfde identiteit; andere tekst = andere.
        assert_eq!(convert(&dir.join("Pack"), &Limits::default()).unwrap().identity, u.identity);
        std::fs::write(dir.join("Pack/autoPlay"), b"t 1 1\n").unwrap();
        assert_ne!(convert(&dir.join("Pack"), &Limits::default()).unwrap().identity, u.identity);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
